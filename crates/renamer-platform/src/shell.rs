/* shell.rs — Shell 集成（最小版） */

/// 打开文件夹
pub fn open_folder(path: &str) -> Result<(), String> {
    let _ = path;
    Ok(())
}

/// 在资源管理器中打开文件夹并选中文件
pub fn open_folder_and_select(path: &str) -> Result<(), String> {
    let _ = path;
    Ok(())
}

/// 打开终端到指定目录
pub fn open_terminal(dir: &str) -> Result<(), String> {
    let _ = dir;
    Ok(())
}

/// 智能重启
pub fn smart_restart(path: &str, cmdline: &str) -> Result<(), String> {
    let _ = (path, cmdline);
    Ok(())
}

/// 获取下载目录
pub fn downloads_dir() -> Result<String, String> {
    let profile = std::env::var("USERPROFILE").map_err(|_| "err".to_string())?;
    Ok(format!("{profile}\\Downloads"))
}
