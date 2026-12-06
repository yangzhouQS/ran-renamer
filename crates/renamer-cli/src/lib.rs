/* renamer-cli — CLI 子命令实现（端到端） */

use renamer_core::model::{EntryKind, FileProps};
use std::path::Path;

/// CLI 入口，返回退出码
pub fn run(args: &[String]) -> i32 {
    if args.len() < 2 {
        print_usage();
        return 0;
    }
    match args[1].as_str() {
        "--version" | "/version" => {
            println!("{} v{}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
            0
        }
        "/list" => cli_list(args.get(2).map(|s| s.as_str()).unwrap_or(".")),
        "preview" => {
            let dir = args.get(2).map(|s| s.as_str()).unwrap_or(".");
            let ext = args.get(3).map(|s| s.as_str()).unwrap_or("");
            cli_preview(dir, ext);
            0
        }
        "rename" => {
            let dir = args.get(2).map(|s| s.as_str()).unwrap_or(".");
            let ext = args.get(3).map(|s| s.as_str()).unwrap_or("");
            cli_rename(dir, ext);
            0
        }
        _ => {
            eprintln!("未知命令: {}", args[1]);
            print_usage();
            1
        }
    }
}

fn print_usage() {
    println!("用法:");
    println!("  renamer preview <dir> [ext]   预览重命名");
    println!("  renamer rename <dir> [ext]    执行重命名");
    println!("  renamer /list <dir>           列出文件");
}

/// 简易文件条目
struct FileItem {
    name: String,
    size: u64,
    is_dir: bool,
}

fn list_files(dir: &str, ext: &str) -> Vec<FileItem> {
    let mut result = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut items: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        items.sort_by_key(|e| e.file_name());
        for item in items {
            let name = item.file_name().to_string_lossy().into_owned();
            let is_dir = item.path().is_dir();
            let size = if is_dir { 0 } else { item.metadata().map(|m| m.len()).unwrap_or(0) };
            if !ext.is_empty() && !ext.eq_ignore_ascii_case(&ext_from_name(&name)) {
                continue;
            }
            result.push(FileItem { name, size, is_dir });
        }
    }
    result
}

fn ext_from_name(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| format!(".{e}"))
        .unwrap_or_default()
}

fn cli_list(path: &str) -> i32 {
    let entries = list_files(path, "");
    println!("{:<60} {:>10}  {}", "PATH", "SIZE", "TYPE");
    for e in &entries {
        println!("{:<60} {:>10}  {}", e.name, e.size, if e.is_dir { "dir" } else { "file" });
    }
    println!("共 {} 项", entries.len());
    0
}

fn cli_preview(dir: &str, ext_filter: &str) {
    println!("预览 {dir}（筛选: {ext_filter}）:");
    let files = list_files(dir, ext_filter);
    if files.is_empty() {
        println!("  (空)");
        return;
    }
    for f in &files {
        let new_stem = clean_name(&f.name);
        let new_name = format!("{new_stem}{}", ext_from_name(&f.name));
        if new_name != f.name {
            println!("  {}  ->  {}", f.name, new_name);
        } else {
            println!("  {}  (无变化)", f.name);
        }
    }
    println!("（共 {} 项）", files.len());
}

fn cli_rename(dir: &str, ext_filter: &str) {
    let files = list_files(dir, ext_filter);
    let mut renamed = 0;
    let mut failed = 0;
    for f in &files {
        let new_stem = clean_name(&f.name);
        let new_name = format!("{new_stem}{}", ext_from_name(&f.name));
        if new_name != f.name {
            let old_path = Path::new(dir).join(&f.name);
            let new_path = Path::new(dir).join(&new_name);
            match std::fs::rename(&old_path, &new_path) {
                Ok(_) => {
                    renamed += 1;
                    println!("  {} -> {}", f.name, new_name);
                }
                Err(e) => {
                    failed += 1;
                    eprintln!("  FAIL {}: {e}", f.name);
                }
            }
        }
    }
    println!("重命名完成: 成功 {renamed}，失败 {failed}");
}

fn clean_name(stem: &str) -> String {
    let ads = [
        "[防断更威khxy798]",
        "[天下无鱼][shikey.com]",
        "【海量资源：666java.com】",
        "[+www.52download.cn]",
    ];
    let mut s = stem.to_string();
    for ad in &ads {
        s = s.replace(ad, "");
    }
    s.trim().to_string()
}
