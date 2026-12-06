/* model.rs — 领域模型：FileEntry / RuleNode / Step / RenamePlan / 撤销日志 */

use camino::Utf8PathBuf;
use serde::{Deserialize, Serialize};

use crate::rules::Rule;

pub type EntryId = u64;

// ---------------------------------------------------------------- FileEntry

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryState {
    Pending,
    Previewed,
    Failed(String),
    Committed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileProps {
    pub size: u64,
    pub created: Option<std::time::SystemTime>,
    pub modified: Option<std::time::SystemTime>,
}

/// 工作列表中的一个待处理项。
/// `path` 是加入时的原始路径，永不改变。
/// `final_path` 与 `exec_target` 由预览阶段产出，存入 `state`。
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub id: EntryId,
    pub path: Utf8PathBuf,
    pub is_dir: bool,
    pub depth: u32,
    pub parent_id: Option<EntryId>,
    pub marked: bool,
    pub props: FileProps,
    pub state: EntryState,
}

impl FileEntry {
    pub fn kind(&self) -> EntryKind {
        if self.is_dir { EntryKind::Folder } else { EntryKind::File }
    }

    pub fn stem(&self) -> String {
        self.path
            .file_stem()
            .map(|s| s.to_string())
            .unwrap_or_default()
    }

    pub fn ext(&self) -> String {
        self.path
            .extension()
            .map(|s| format!(".{s}"))
            .unwrap_or_default()
    }

    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|s| s.to_string())
            .unwrap_or_default()
    }

    pub fn parent(&self) -> Utf8PathBuf {
        self.path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default()
    }
}

// ---------------------------------------------------------------- 规则节点

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApplyTo {
    Files,
    Folders,
    Both,
}

impl ApplyTo {
    pub fn includes(&self, kind: &EntryKind) -> bool {
        match self {
            ApplyTo::Files => *kind == EntryKind::File,
            ApplyTo::Folders => *kind == EntryKind::Folder,
            ApplyTo::Both => true,
        }
    }
}

/// 扩展名规则
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionRule {
    pub new_ext: String,
    pub append: bool,
    pub detect_binary_sign: bool,
}

pub struct RuleNode {
    pub rule: Rule,
    pub enabled: bool,
    pub comment: String,
    pub scope: ApplyTo,
}

// ---------------------------------------------------------------- 执行步骤

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub id: EntryId,
    /// 执行时 rename 的源（当时的实际路径）
    pub exec_from: Utf8PathBuf,
    /// 执行时 rename 的目标：条目当时的父路径 + 新 stem
    pub exec_to: Utf8PathBuf,
    /// 给用户看的最终路径（两阶段修正后）
    pub final_path: Utf8PathBuf,
    pub is_dir: bool,
}

// ---------------------------------------------------------------- 撤销日志

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepResult {
    Success,
    Failed(String),
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoStep {
    pub exec_from: Utf8PathBuf,
    pub exec_to: Utf8PathBuf,
    pub result: StepResult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogStatus {
    Planned,
    Partial,
    Completed,
    RolledBack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoLog {
    pub version: u32,
    pub created: std::time::SystemTime,
    pub status: LogStatus,
    pub steps: Vec<UndoStep>,
}

impl UndoLog {
    pub fn new(steps: Vec<UndoStep>) -> Self {
        Self {
            version: 1,
            created: std::time::SystemTime::now(),
            status: LogStatus::Planned,
            steps,
        }
    }
}

// ---------------------------------------------------------------- 重命名计划

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagnosticKind {
    InvalidCharacter,
    TargetExists,
    PathTooLong,
    DuplicateInPlan,
    ParentChangedAfterChild,
    Cyclic,
    ScriptError,
    FolderMoveBlocked,
    ReservedName,
    TrailingSpaceOrDot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub id: Option<EntryId>,
    pub severity: Severity,
    pub kind: DiagnosticKind,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    Rename { id: EntryId, from: Utf8PathBuf, to: Utf8PathBuf },
    Skip { id: EntryId, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamePlan {
    pub operations: Vec<Operation>,
    pub diagnostics: Vec<Diagnostic>,
    pub has_blocking: bool,
    pub unlisted_affected: usize,
}

impl RenamePlan {
    pub fn is_empty(&self) -> bool {
        self.operations.iter().all(|op| matches!(op, Operation::Skip { .. }))
    }
}
