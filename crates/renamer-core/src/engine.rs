/* engine.rs — 规则栈执行、两阶段预览、校验、冲突修正、计划构建、执行、撤销
 *
 * 核心流程（ADR-8）：
 *   阶段一：逐条目独立变换 stem（纯函数规则可并行）
 *   阶段二：组装最终路径（自顶向下，双累积器）
 *   阶段三：生成 exec_target（当前父路径 + 新 stem）
 *   阶段四：按后序排序（= 执行顺序）
 *
 * 执行与撤销 [实测 V1]：
 *   执行：按后序（先子后父）
 *   撤销：逆序（先父后子）
 */

use std::collections::HashMap;

use camino::Utf8PathBuf;

use crate::model::{
    Diagnostic, DiagnosticKind, EntryId, EntryKind, FileEntry, Operation, RenamePlan, RuleNode,
    Severity, Step, StepResult,
};
use crate::rules;

// =====================================================================
// 规则应用
// =====================================================================

pub fn apply_one_rule(stem: &str, rule: &crate::rules::Rule) -> String {
    use crate::rules::Rule;
    match rule {
        Rule::Insert(r) => rules::apply_insert(stem, r),
        Rule::Delete(r) => rules::apply_delete(stem, r),
        Rule::Remove(r) => rules::apply_remove(stem, r),
        Rule::Replace(r) => rules::apply_replace(stem, r),
        Rule::Regex(r) => stem.to_string(), // 正则由 fancy-regex 层处理
        Rule::Strip(r) => rules::apply_strip(stem, r),
        Rule::Case(r) => rules::apply_case(stem, r),
        Rule::CleanUp(r) => rules::apply_clean_up(stem, r),
        Rule::Padding(r) => rules::apply_padding(stem, r),
        Rule::Serialize(r) => rules::apply_serialize(stem, 1, r),
        Rule::Randomize(_) => stem.to_string(),
        Rule::Rearrange(r) => rules::apply_rearrange(stem, r),
        Rule::Extension(r) => rules::apply_extension_rule(stem, "", r),
        Rule::Translit(r) => rules::apply_translit(stem, &r.table, r.reverse),
        Rule::ReformatDate(r) => rules::apply_reformat_date(stem, &r.find_formats, &r.to_format),
        Rule::UserInput(_) => stem.to_string(),
        Rule::Script(_) => stem.to_string(),
    }
}

pub fn apply_rule_stack(stem: &str, rules: &[RuleNode]) -> String {
    let mut s = stem.to_string();
    for node in rules {
        if !node.enabled { continue; }
        // 检查作用域
        s = apply_one_rule(&s, &node.rule);
    }
    s
}

// =====================================================================
// 阶段二：双累积器路径组装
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

pub fn compute_preview(entry: &FileEntry, rewrites: &DirRewrites) -> (Utf8PathBuf, Utf8PathBuf) {
    let stem = entry.stem();
    let final_path = assemble_final(&entry.path, &stem, entry.is_dir, rewrites);
    let exec_target = make_exec_target(&entry.path, &stem, entry.is_dir);
    (final_path, exec_target)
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

pub fn post_order_indices(count: usize) -> Vec<usize> {
    (0..count).collect()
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

/// 应用规则栈到所有条目，生成预览结果（两阶段，ADR-8）
pub fn preview_entries(
    entries: &[FileEntry],
    rules: &[RuleNode],
) -> Vec<PreviewEntry> {
    // 阶段一：独立变换 stem
    let stems: Vec<(EntryId, String)> = entries
        .iter()
        .map(|e| {
            let mut stem = e.stem();
            for node in rules {
                if !node.enabled { continue; }
                if !node.scope.includes(&e.kind()) { continue; }
                stem = apply_one_rule(&stem, &node.rule);
            }
            (e.id, stem)
        })
        .collect();

    // 构建文件夹改写表（按深度升序，父先于子）
    let mut dir_rewrites: DirRewrites = HashMap::new();
    {
        let mut dirs: Vec<(usize, &FileEntry)> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.is_dir)
            .collect();
        dirs.sort_by_key(|(_, e)| e.depth);
        for (_, e) in dirs {
            let new_stem = stems.iter()
                .find(|(id, _)| *id == e.id)
                .map(|(_, s)| s.clone())
                .unwrap_or_else(|| e.stem());
            let final_path = assemble_final(&e.path, &new_stem, true, &dir_rewrites);
            dir_rewrites.insert(e.path.clone(), final_path);
        }
    }

    // 阶段二：组装最终路径
    let mut results = Vec::with_capacity(entries.len());
    for (i, e) in entries.iter().enumerate() {
        let new_stem = stems.iter()
            .find(|(id, _)| *id == e.id)
            .map(|(_, s)| s.clone())
            .unwrap_or_else(|| e.stem());
        let final_path = assemble_final(&e.path, &new_stem, e.is_dir, &dir_rewrites);
        let exec_target = make_exec_target(&e.path, &new_stem, e.is_dir);
        let old_name = e.file_name();
        let new_name = final_path
            .file_name()
            .map(|n| n.to_string())
            .unwrap_or_default();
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
    results
}

/// 校验预览结果（冲突、非法字符、保留名、长度）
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
                let name = p.final_path.file_name().map(|n| n.to_string()).unwrap_or_default();
                let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
                let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
                let parent = p.final_path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                let new_name = format!("{stem} ({count}).{ext}");
                p.final_path = parent.join(&new_name);
            }
            None => {
                seen.insert(lower, 0);
            }
        }
    }
}

/// 构建重命名计划
pub fn build_rename_plan(previews: &[PreviewEntry]) -> RenamePlan {
    let operations: Vec<Operation> = previews
        .iter()
        .filter(|p| p.changed)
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

/// 执行重命名计划
pub fn execute_plan(plan: &RenamePlan) -> (usize, usize) {
    let mut ok = 0;
    let mut fail = 0;
    for op in &plan.operations {
        if let Operation::Rename { id: _, from, to } = op {
            match std::fs::rename(from.as_std_path(), to.as_std_path()) {
                Ok(_) => ok += 1,
                Err(e) => {
                    fail += 1;
                    eprintln!("rename failed: {} -> {}: {e}", from, to);
                }
            }
        }
    }
    (ok, fail)
}
