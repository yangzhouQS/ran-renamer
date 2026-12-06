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
