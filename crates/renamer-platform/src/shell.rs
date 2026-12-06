/* shell.rs — Shell 集成（版本信息、回收站、资源管理器定位、终端） */

use windows::core::PCWSTR;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 获取文件的版本信息
pub fn get_version_info(path: &str) -> Option<VersionInfo> {
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };

    let pc = PCWSTR(wide(path).as_ptr());
    let sz = unsafe { GetFileVersionInfoSizeW(pc, None) };
    if sz == 0 {
        return None;
    }
    let mut buffer = vec![0u8; sz as usize];
    let ok = unsafe { GetFileVersionInfoW(pc, None, sz, buffer.as_mut_ptr() as *mut _) };
    if ok.is_err() {
        return None;
    }

    let mut result = VersionInfo::default();
    for (key, field) in [
        ("FileVersion", &mut result.file_version),
        ("ProductVersion", &mut result.product_version),
        ("ProductName", &mut result.product_name),
        ("CompanyName", &mut result.company_name),
        ("FileDescription", &mut result.description),
        ("LegalCopyright", &mut result.copyright),
    ] {
        let key_ptr = wide(key);
        let mut ptr: *mut u16 = std::ptr::null_mut();
        let mut len: u32 = 0;
        let val_ok = unsafe {
            VerQueryValueW(
                buffer.as_ptr() as *const _,
                PCWSTR(key_ptr.as_ptr()),
                &mut ptr as *mut *mut u16 as *mut *mut core::ffi::c_void,
                &mut len,
            )
        };
        if val_ok.as_bool() && !ptr.is_null() {
            let mut s = String::new();
            for i in 0..len as usize {
                let c = unsafe { *ptr.add(i) };
                if c == 0 {
                    break;
                }
                if let Some(ch) = char::from_u32(c as u32) {
                    s.push(ch);
                }
            }
            *field = s;
        }
    }
    Some(result)
}

#[derive(Debug, Default, Clone)]
pub struct VersionInfo {
    pub file_version: String,
    pub product_version: String,
    pub product_name: String,
    pub company_name: String,
    pub description: String,
    pub copyright: String,
}

/// 删除到回收站
pub fn delete_to_recycle_bin(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    // SHFileOperationW 的 pFrom 要求双 NUL 结尾的多字符串
    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        wide_list.extend(p.encode_utf16());
        wide_list.push(0);
    }
    wide_list.push(0);

    use windows::Win32::UI::Shell::{
        SHFileOperationW, FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT,
        SHFILEOPSTRUCTW,
    };

    let mut op = SHFILEOPSTRUCTW {
        hwnd: windows::Win32::Foundation::HWND::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(wide_list.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0) as u16,
        fAnyOperationsAborted: windows::core::BOOL::default(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 {
        return Err(format!("SHFileOperation 错误码: {r}"));
    }
    Ok(())
}

/// 在资源管理器中打开文件夹并选中文件
pub fn open_folder_and_select(path: &str) -> Result<(), String> {
    let verb = wide("open");
    let exe = wide("explorer.exe");
    let args = wide(&format!("/select,\"{path}\""));
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(exe.as_ptr()),
            PCWSTR(args.as_ptr()),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
    Ok(())
}

/// 打开终端到指定目录
pub fn open_terminal(dir: &str) -> Result<(), String> {
    let verb = wide("open");
    let exe = wide("cmd.exe");
    let args = wide(&format!("/k cd /d \"{dir}\""));
    let cwd = wide(dir);
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(exe.as_ptr()),
            PCWSTR(args.as_ptr()),
            PCWSTR(cwd.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
    Ok(())
}

/// 获取下载目录
pub fn downloads_dir() -> Result<String, String> {
    let profile =
        std::env::var("USERPROFILE").map_err(|_| "无法获取用户主目录".to_string())?;
    Ok(format!("{profile}\\Downloads"))
}
