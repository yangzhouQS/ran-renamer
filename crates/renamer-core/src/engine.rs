/* engine.rs — 重命名引擎
 *
 * ADR-8 两阶段预览（双累积器） | ADR-9 作用域 | ADR-10 有状态规则按条目序 | ADR-5 撤销日志
 * 元标签桥：<Name> → MetaValues 替换（ADR-7）
 * 脚本规则通过 ScriptExecutor trait 注入（core 不依赖 Lua，ADR-3）
 */

use crate::meta::MetaValues;
use crate::model::{
    Diagnostic, DiagnosticKind, EntryId, FileEntry, LogStatus, Operation, RenamePlan,
    RuleNode, Severity, StepResult, UndoLog, UndoStep,
};
use crate::rules::{self, Rule, SerializePosition};
use camino::Utf8PathBuf;
use std::collections::HashMap;

// =====================================================================
// 单规则应用（无状态规则）
// =====================================================================

/// 应用单条规则到 stem。
/// 有状态规则（Serialize/UserInput/Script）不在此处理——它们需要跨条目状态，
/// 由 [`preview_entries`] 特判。Script 因需要 executor 注入同样走 preview_entries。
pub fn apply_one_rule(stem: &str, rule: &crate::rules::Rule) -> String {
    use crate::rules::Rule;
    match rule {
        Rule::Insert(r) => rules::apply_insert(stem, r),
        Rule::Delete(r) => rules::apply_delete(stem, r),
        Rule::Remove(r) => rules::apply_remove(stem, r),
        Rule::Replace(r) => rules::apply_replace(stem, r),
        Rule::Regex(r) => apply_regex(stem, r),
        Rule::Strip(r) => rules::apply_strip(stem, r),
        Rule::Case(r) => rules::apply_case(stem, r),
        Rule::CleanUp(r) => rules::apply_clean_up(stem, r),
        Rule::Padding(r) => rules::apply_padding(stem, r),
        Rule::Randomize(r) => {
            let mut rng = make_rng();
            rules::apply_randomize(stem, r, &mut rng)
        }
        Rule::Rearrange(r) => rules::apply_rearrange(stem, r),
        Rule::Translit(r) => rules::apply_translit(stem, &r.table, r.reverse),
        Rule::ReformatDate(r) => rules::apply_reformat_date(stem, &r.find_formats, &r.to_format),
        // 以下规则需要条目上下文或跨条目状态，由 preview_entries 特判；
        // 独立调用时保持原样。
        Rule::Serialize(_) | Rule::Extension(_) | Rule::UserInput(_) | Rule::Script(_) => {
            stem.to_string()
        }
    }
}

/// 正则替换：fancy-regex + backtrack_limit（ADR-4/V4/V15：超限降级为"不匹配"）
pub fn apply_regex(stem: &str, r: &crate::rules::RegexRule) -> String {
    let built = fancy_regex::RegexBuilder::new(&r.pattern)
        .case_insensitive(!r.case_sensitive)
        .backtrack_limit(1_000_000)
        .build();
    match built {
        Err(_) => stem.to_string(), // 编译失败：降级为原文
        // V15：回溯超限时 replace_all 静默返回原串（无 Err 形态），无需显式检测
        Ok(re) => re.replace_all(stem, &r.replacement).into_owned(),
    }
}

/// 简单 LCG 随机数（无外部依赖）
fn make_rng() -> impl FnMut(usize) -> usize {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos() as u64
        ^ 0x9E37_79B9_7F4A_7C15;
    move |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as usize) % n.max(1)
    }
}

fn insert_by_position(stem: &str, text: &str, pos: &SerializePosition) -> String {
    match pos {
        SerializePosition::Prefix => format!("{text}{stem}"),
        SerializePosition::Suffix => format!("{stem}{text}"),
        SerializePosition::At(p) => {
            // 字符索引安全切割（多字节字符不 panic）
            let (a, b) = crate::rules::split_at_char(stem, *p);
            format!("{a}{text}{b}")
        }
        SerializePosition::ReplaceName => text.to_string(),
    }
}

// =====================================================================
// 元标签桥（ADR-7）
// =====================================================================

/// 把文本中的 `<Name>` 标记替换为 MetaValues 中的显示值。
/// 未匹配到的标签保留原样；`<` 转义为 `<<` 可输出字面 `<`。
pub fn substitute_meta(text: &str, values: &MetaValues) -> String {
    if !text.contains('<') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            if i + 1 < chars.len() && chars[i + 1] == '<' {
                out.push('<');
                i += 2;
                continue;
            }
            if let Some(close) = chars[i + 1..].iter().position(|&c| c == '>') {
                let name: String = chars[i + 1..i + 1 + close].iter().collect();
                if let Some(v) = lookup_meta(values, &name) {
                    out.push_str(&v);
                    i += close + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn lookup_meta(values: &MetaValues, name: &str) -> Option<String> {
    values
        .iter()
        .find(|(tag, _)| tag.name == name || tag.full_name() == name)
        .map(|(_, v)| v.as_display_string())
}

/// 规则中所有用户文本字段做元标签替换（返回新规则）
fn resolve_rule_meta(rule: &Rule, values: &MetaValues) -> Rule {
    let sub = |s: &str| substitute_meta(s, values);
    match rule {
        Rule::Insert(r) => {
            let mut r2 = r.clone();
            r2.text = sub(&r.text);
            Rule::Insert(r2)
        }
        Rule::Replace(r) => {
            let mut r2 = r.clone();
            r2.find = sub(&r.find);
            r2.replace_with = sub(&r.replace_with);
            Rule::Replace(r2)
        }
        Rule::Remove(r) => {
            let mut r2 = r.clone();
            r2.text = sub(&r.text);
            Rule::Remove(r2)
        }
        Rule::Regex(r) => {
            let mut r2 = r.clone();
            r2.pattern = sub(&r.pattern);
            r2.replacement = sub(&r.replacement);
            Rule::Regex(r2)
        }
        other => other.clone(),
    }
}

// =====================================================================
// 脚本执行器注入（ADR-3：core 不依赖 Lua）
// =====================================================================

/// 脚本执行器：由 renamer-script 的 Lua 引擎实现，由调用方注入
pub trait ScriptExecutor {
    /// 执行脚本，输入 stem，返回新 stem。trusted=false 时受沙箱预算约束。
    fn run(&mut self, stem: &str, source: &str, trusted: bool) -> Result<String, String>;
}

/// 预览上下文：注入元解析与脚本执行
pub struct EngineContext<'a> {
    /// 元标签解析：按条目提取 MetaValues（GUI/CLI 用 renamer-meta::extract 实现）
    pub meta: Option<&'a dyn Fn(&FileEntry) -> MetaValues>,
    /// Lua 脚本执行器（常驻状态，单线程内复用，ADR-3/V9）
    pub script: Option<&'a mut dyn ScriptExecutor>,
    /// UserInput FromClipboard 的行列表（按条目序逐行消费）
    pub clipboard_lines: Vec<String>,
}

impl<'a> Default for EngineContext<'a> {
    fn default() -> Self {
        Self { meta: None, script: None, clipboard_lines: Vec::new() }
    }
}

// =====================================================================
// 排序
// =====================================================================

pub fn post_order_sort(entries: &mut [FileEntry]) {
    entries.sort_by(|a, b| {
        b.depth
            .cmp(&a.depth)
            .then_with(|| a.is_dir.cmp(&b.is_dir))
            .then_with(|| a.path.cmp(&b.path))
    });
}

// =====================================================================
// 阶段二：双累积器路径组装（ADR-8/V2）
// =====================================================================

pub type DirRewrites = HashMap<Utf8PathBuf, Utf8PathBuf>;

pub fn assemble_final(
    old_path: &Utf8PathBuf,
    new_stem: &str,
    is_dir: bool,
    rewrites: &DirRewrites,
) -> Utf8PathBuf {
    let comps: Vec<_> = old_path.components().collect();
    let mut old_acc = Utf8PathBuf::new();
    let mut new_acc = Utf8PathBuf::new();
    let n = comps.len();
    for (i, c) in comps.iter().enumerate() {
        let component = c.as_str();
        old_acc.push(component);
        if i + 1 == n {
            let mut name = new_stem.to_string();
            if !is_dir {
                if let Some(e) = old_path.extension() {
                    name.push('.');
                    name.push_str(&e.to_string());
                }
            }
            new_acc.push(&name);
        } else {
            match rewrites.get(&old_acc) {
                Some(new_dir) => new_acc.push(new_dir.as_str()),
                None => new_acc.push(component),
            }
        }
    }
    new_acc
}

pub fn make_exec_target(old_path: &Utf8PathBuf, new_stem: &str, is_dir: bool) -> Utf8PathBuf {
    let parent = old_path.parent().unwrap_or(old_path);
    let mut name = new_stem.to_string();
    if !is_dir {
        if let Some(e) = old_path.extension() {
            name.push('.');
            name.push_str(&e.to_string());
        }
    }
    parent.join(&name)
}

// =====================================================================
// 保留名和非法字符校验
// =====================================================================

const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL",
    "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const INVALID_CHARS: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

pub fn validate_name(name: &str) -> Vec<(DiagnosticKind, String)> {
    let mut issues = Vec::new();
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    let stem_upper = stem.to_uppercase();
    if RESERVED_NAMES.contains(&stem_upper.as_str()) {
        issues.push((DiagnosticKind::ReservedName, format!("'{}' 是保留名称", stem_no_ext(name))));
    }
    for c in INVALID_CHARS {
        if name.contains(c) {
            issues.push((DiagnosticKind::InvalidCharacter, format!("包含非法字符 '{c}'")));
            break;
        }
    }
    if name.chars().any(|c| c.is_control()) {
        issues.push((DiagnosticKind::InvalidCharacter, "包含控制字符".into()));
    }
    if name.ends_with(' ') || name.ends_with('.') {
        issues.push((DiagnosticKind::InvalidCharacter, "不能以空格或点结尾".into()));
    }
    if stem.len() > 260 {
        issues.push((DiagnosticKind::PathTooLong, "名称过长".into()));
    }
    issues
}

fn stem_no_ext(s: &str) -> &str {
    s.rsplit_once('.').map(|(a, _)| a).unwrap_or(s)
}

// =====================================================================
// 完整管线
// =====================================================================

/// 单个条目的预览结果
#[derive(Debug, Clone)]
pub struct PreviewEntry {
    pub id: EntryId,
    pub old_path: Utf8PathBuf,
    pub new_stem: String,
    pub final_path: Utf8PathBuf,
    pub exec_from: Utf8PathBuf,
    pub exec_to: Utf8PathBuf,
    pub is_dir: bool,
    pub changed: bool,
}

/// 应用规则栈到所有条目，生成预览结果（两阶段，ADR-8）。
///
/// 有状态规则按条目处理序推进计数器（ADR-10）：
/// - Serialize：每规则独立计数（start/step/repeat）
/// - UserInput：FromFile 按行 / FromClipboard 按 clipboard_lines 逐行消费
/// - Script：通过 [`EngineContext.script`] 执行，错误记入诊断，该条目保持原 stem
///
/// 返回（预览结果，诊断）。
pub fn preview_entries(
    entries: &[FileEntry],
    rules: &[RuleNode],
    ctx: &mut EngineContext,
) -> (Vec<PreviewEntry>, Vec<Diagnostic>) {
    let mut diags: Vec<Diagnostic> = Vec::new();

    // 有状态规则计数器：规则索引 → (当前值, 本值已用次数, 自重置起条目数, 上个父目录)
    let mut ser_counters: HashMap<usize, (i64, u32, usize, Option<String>)> = HashMap::new();
    let mut user_lines: Vec<String> = Vec::new();
    for (ri, node) in rules.iter().enumerate() {
        if !node.enabled { continue; }
        if let Rule::UserInput(r) = &node.rule {
            match &r.source {
                crate::rules::UserInputSource::FromFile(p) => {
                    match std::fs::read_to_string(p) {
                        Ok(s) => user_lines.extend(s.lines().map(|l| l.trim().to_string())),
                        Err(e) => diags.push(Diagnostic {
                            id: None,
                            severity: Severity::Warning,
                            kind: DiagnosticKind::ScriptError,
                            message: format!("UserInput 文件读取失败: {e}"),
                        }),
                    }
                }
                crate::rules::UserInputSource::FromClipboard => {
                    user_lines.extend(ctx.clipboard_lines.iter().cloned());
                }
            }
            let _ = ri; // UserInput 消费共享行队列
            break; // 只支持一条 UserInput 规则（多条会共享队列，行为未定义）
        }
    }
    let mut user_idx = 0usize;

    // 阶段一：逐条目独立变换 stem
    let mut stems: Vec<(EntryId, String)> = Vec::with_capacity(entries.len());
    for e in entries {
        let values: MetaValues = match ctx.meta {
            Some(f) => f(e),
            None => Vec::new(),
        };
        let mut stem = e.stem();
        for (ri, node) in rules.iter().enumerate() {
            if !node.enabled { continue; }
            if !node.scope.includes(&e.kind()) { continue; }
            let resolved = resolve_rule_meta(&node.rule, &values);
            match resolved {
                Rule::Serialize(r) => {
                    // 状态：(当前值, 本值已用次数, 自上次重置起已输出条数, 上一个条目的父目录)
                    let entry = ser_counters
                        .entry(ri)
                        .or_insert((r.start, 0, 0usize, None));
                    // reset_on_folder_change：父目录变化时重置到起始值
                    if r.reset_on_folder_change {
                        let cur_parent = e.path.parent().map(|p| p.to_string());
                        if entry.3.is_some() && entry.3 != cur_parent {
                            *entry = (r.start, 0, 0, cur_parent);
                        } else if entry.3.is_none() {
                            entry.3 = cur_parent;
                        }
                    }
                    let n = entry.0;
                    entry.1 += 1;
                    if entry.1 >= r.repeat.max(1) {
                        entry.0 += r.step;
                        entry.1 = 0;
                    }
                    // 取值输出后检查 reset_every（先输出第 n 个，再重置）
                    if let Some(n_every) = r.reset_every.filter(|n| *n > 0) {
                        entry.2 += 1;
                        if entry.2 >= n_every as usize {
                            *entry = (r.start, 0, 0, entry.3.clone());
                        }
                    }
                    let text = rules::number_to_system(n, &r.number_system);
                    let text = match r.pad_to {
                        Some(w) if text.len() < w => format!("{}{text}", "0".repeat(w - text.len())),
                        _ => text,
                    };
                    stem = insert_by_position(&stem, &text, &r.position);
                }
                Rule::Extension(r) => {
                    stem = rules::apply_extension_rule(&stem, &e.ext(), &r);
                }
                Rule::UserInput(r) => {
                    let line = user_lines.get(user_idx).cloned().unwrap_or_default();
                    user_idx += 1;
                    stem = insert_by_position(&stem, &line, &r.position);
                }
                Rule::Script(r) => match &mut ctx.script {
                    Some(ex) => match ex.run(&stem, &r.source, r.trusted) {
                        Ok(s) => stem = s,
                        Err(msg) => {
                            diags.push(Diagnostic {
                                id: Some(e.id),
                                severity: Severity::Error,
                                kind: DiagnosticKind::ScriptError,
                                message: format!("脚本错误: {msg}"),
                            });
                        }
                    },
                    None => {
                        diags.push(Diagnostic {
                            id: Some(e.id),
                            severity: Severity::Warning,
                            kind: DiagnosticKind::ScriptError,
                            message: "脚本执行器未注入，规则被跳过".into(),
                        });
                    }
                },
                other => stem = apply_one_rule(&stem, &other),
            }
        }
        stems.push((e.id, stem));
    }

    // 构建文件夹改写表（按深度升序，父先于子）
    let mut dir_rewrites: DirRewrites = HashMap::new();
    {
        let mut dirs: Vec<(usize, &FileEntry)> =
            entries.iter().enumerate().filter(|(_, e)| e.is_dir).collect();
        dirs.sort_by_key(|(_, e)| e.depth);
        for (_, e) in dirs {
            let new_stem = stems
                .iter()
                .find(|(id, _)| *id == e.id)
                .map(|(_, s)| s.clone())
                .unwrap_or_else(|| e.stem());
            let final_path = assemble_final(&e.path, &new_stem, true, &dir_rewrites);
            dir_rewrites.insert(e.path.clone(), final_path);
        }
    }

    // 阶段二：组装最终路径
    let mut results = Vec::with_capacity(entries.len());
    for e in entries.iter() {
        let new_stem = stems
            .iter()
            .find(|(id, _)| *id == e.id)
            .map(|(_, s)| s.clone())
            .unwrap_or_else(|| e.stem());
        let final_path = assemble_final(&e.path, &new_stem, e.is_dir, &dir_rewrites);
        let exec_target = make_exec_target(&e.path, &new_stem, e.is_dir);
        let old_name = e.file_name();
        let new_name =
            final_path.file_name().map(|n| n.to_string()).unwrap_or_default();
        results.push(PreviewEntry {
            id: e.id,
            old_path: e.path.clone(),
            new_stem,
            final_path: final_path.clone(),
            exec_from: e.path.clone(),
            exec_to: exec_target,
            is_dir: e.is_dir,
            changed: old_name != new_name,
        });
    }
    (results, diags)
}

/// 校验预览结果（重复、非法字符、保留名、长度）
pub fn validate_previews(previews: &[PreviewEntry]) -> Vec<Diagnostic> {
    let mut diags = Vec::new();

    // 重复检测（大小写不敏感）
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for p in previews {
        let lower = p.final_path.to_string().to_lowercase();
        if !seen.insert(lower) {
            diags.push(Diagnostic {
                id: Some(p.id),
                severity: Severity::Error,
                kind: DiagnosticKind::DuplicateInPlan,
                message: format!("重复: {}", p.final_path),
            });
        }
    }

    // 名称合法性
    for p in previews {
        let name = p.final_path.file_name().map(|n| n.to_string()).unwrap_or_default();
        for (kind, msg) in validate_name(&name) {
            diags.push(Diagnostic {
                id: Some(p.id),
                severity: Severity::Error,
                kind,
                message: msg,
            });
        }
    }

    // D2：文件夹移动阻断（exec_to 的父目录必须等于 exec_from 的父目录）
    for p in previews {
        if p.is_dir {
            let from_parent = p.exec_from.parent().map(|x| x.to_path_buf()).unwrap_or_default();
            let to_parent = p.exec_to.parent().map(|x| x.to_path_buf()).unwrap_or_default();
            if from_parent != to_parent {
                diags.push(Diagnostic {
                    id: Some(p.id),
                    severity: Severity::Error,
                    kind: DiagnosticKind::FolderMoveBlocked,
                    message: format!("文件夹不能移动位置: {}", p.exec_from),
                });
            }
        }
    }

    diags
}

/// 修正冲突：追加序号
pub fn fix_conflicts(previews: &mut [PreviewEntry]) {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for p in previews.iter_mut() {
        let lower = p.final_path.to_string().to_lowercase();
        match seen.get_mut(&lower) {
            Some(count) => {
                *count += 1;
                let name =
                    p.final_path.file_name().map(|n| n.to_string()).unwrap_or_default();
                let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
                let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
                let parent =
                    p.final_path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                let new_name = format!("{stem} ({count}).{ext}");
                p.final_path = parent.join(&new_name);
            }
            None => {
                seen.insert(lower, 0);
            }
        }
    }
}

/// 构建重命名计划。
/// 操作按"后序"排序（ADR-10：深的条目先执行，父文件夹最后改，
/// 这样子条目改名时父目录仍是旧名）。
pub fn build_rename_plan(previews: &[PreviewEntry]) -> RenamePlan {
    let mut changed: Vec<&PreviewEntry> = previews.iter().filter(|p| p.changed).collect();
    // 后序：路径深度降序（深=子先改），同深度文件先于文件夹（D4），再按路径
    changed.sort_by(|a, b| {
        let da = a.old_path.components().count();
        let db = b.old_path.components().count();
        db.cmp(&da)
            .then_with(|| a.is_dir.cmp(&b.is_dir))
            .then_with(|| a.old_path.cmp(&b.old_path))
    });
    let operations: Vec<Operation> = changed
        .into_iter()
        .map(|p| Operation::Rename {
            id: p.id,
            from: p.exec_from.clone(),
            to: p.exec_to.clone(),
        })
        .collect();
    RenamePlan {
        operations,
        diagnostics: Vec::new(),
        has_blocking: false,
        unlisted_affected: 0,
    }
}

/// 执行重命名计划并产出撤销日志（ADR-5）。
/// 返回（成功数, 失败数, 撤销日志）。
pub fn execute_plan(plan: &RenamePlan) -> (usize, usize, UndoLog) {
    let mut ok = 0;
    let mut fail = 0;
    let mut steps: Vec<UndoStep> = Vec::with_capacity(plan.operations.len());
    for op in &plan.operations {
        if let Operation::Rename { id: _, from, to } = op {
            let result = match std::fs::rename(from.as_std_path(), to.as_std_path()) {
                Ok(_) => {
                    ok += 1;
                    StepResult::Success
                }
                Err(e) => {
                    fail += 1;
                    StepResult::Failed(e.to_string())
                }
            };
            steps.push(UndoStep {
                exec_from: from.clone(),
                exec_to: to.clone(),
                result,
            });
        }
    }
    let mut log = UndoLog::new(steps);
    log.status = if fail == 0 { LogStatus::Completed } else { LogStatus::Partial };
    (ok, fail, log)
}

/// 撤销一份日志：逆序恢复（V1 实测：同序撤销 FAIL，逆序 PASS）。
/// 返回（恢复数, 失败数）。日志状态写回 RolledBack。
pub fn undo_log(log: &mut UndoLog) -> (usize, usize) {
    if log.status == LogStatus::RolledBack {
        return (0, 0);
    }
    let mut ok = 0;
    let mut fail = 0;
    for step in log.steps.iter_mut().rev() {
        if step.result != StepResult::Success {
            continue;
        }
        match std::fs::rename(step.exec_to.as_std_path(), step.exec_from.as_std_path()) {
            Ok(_) => {
                ok += 1;
                step.result = StepResult::Skipped; // 已撤销
            }
            Err(e) => {
                fail += 1;
                step.result = StepResult::Failed(format!("撤销失败: {e}"));
            }
        }
    }
    log.status = LogStatus::RolledBack;
    (ok, fail)
}

// =====================================================================
// 便捷封装：给 GUI/CLI 的单入口
// =====================================================================

/// 规则静态校验：正则编译失败等用户可修正的错误 → 诊断（Warning 级）
pub fn validate_rules(rules: &[RuleNode]) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for (i, node) in rules.iter().enumerate() {
        if !node.enabled {
            continue;
        }
        if let Rule::Regex(r) = &node.rule {
            match fancy_regex::RegexBuilder::new(&r.pattern)
                .case_insensitive(!r.case_sensitive)
                .backtrack_limit(1_000_000)
                .build()
            {
                Ok(_) => {}
                Err(e) => diags.push(Diagnostic {
                    id: None,
                    severity: Severity::Error,
                    kind: DiagnosticKind::ScriptError,
                    message: format!("规则 {}（正则）编译失败: {e}", i + 1),
                }),
            }
        }
        if let Rule::UserInput(r) = &node.rule {
            if let crate::rules::UserInputSource::FromFile(p) = &r.source {
                if !p.is_empty() && !std::path::Path::new(p).exists() {
                    diags.push(Diagnostic {
                        id: None,
                        severity: Severity::Warning,
                        kind: DiagnosticKind::ScriptError,
                        message: format!("规则 {}（用户输入）文件不存在: {p}", i + 1),
                    });
                }
            }
        }
    }
    diags
}

/// 便捷封装：预览 → 校验 → 修冲突。返回（预览, 诊断[规则+脚本+校验]）。
pub fn preview_and_validate(
    entries: &[FileEntry],
    rules: &[RuleNode],
    ctx: &mut EngineContext,
) -> (Vec<PreviewEntry>, Vec<Diagnostic>) {
    let (mut previews, mut diags) = preview_entries(entries, rules, ctx);
    diags.extend(validate_rules(rules));
    let mut vd = validate_previews(&previews);
    fix_conflicts(&mut previews);
    // 冲突修复后可能引入新重复（如目标已存在于磁盘）——再校验一次（只追加）
    vd.extend(validate_previews(&previews));
    diags.extend(vd);
    (previews, diags)
}
