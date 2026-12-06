/* undo.rs — 撤销日志读写 */

use camino::Utf8PathBuf;
use renamer_core::model::UndoLog;
use std::path::Path;

/// 保存撤销日志
pub fn save_undo_log(path: &Path, log: &UndoLog) -> Result<(), String> {
    let content = ron::ser::to_string_pretty(log, ron::ser::PrettyConfig::default())
        .map_err(|e| format!("RON 序列化失败: {e}"))?;
    std::fs::write(path, content).map_err(|e| format!("写入失败: {e}"))
}

/// 加载撤销日志
pub fn load_undo_log(path: &Path) -> Result<UndoLog, String> {
    let content = std::fs::read_to_string(path).map_err(|e| format!("读取失败: {e}"))?;
    ron::de::from_str(&content).map_err(|e| format!("RON 反序列化失败: {e}"))
}

/// 默认撤销日志目录
pub fn undo_dir() -> Utf8PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    Utf8PathBuf::from_path_buf(dir.join("undo")).unwrap_or_default()
}

/// 生成带时间戳的日志文件名
pub fn undo_log_path() -> Utf8PathBuf {
    let dir = undo_dir();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    dir.join(format!("{now}.ron"))
}
