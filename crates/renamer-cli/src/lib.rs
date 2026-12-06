/* renamer-cli — CLI 子命令实现 */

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
        "preview" => cli_preview(args.get(2).map(|s| s.as_str()).unwrap_or(".")),
        "rename" => cli_rename(args.get(2).map(|s| s.as_str()).unwrap_or(".")),
        _ => {
            eprintln!("未知命令: {}", args[1]);
            print_usage();
            1
        }
    }
}

fn print_usage() {
    println!("用法:");
    println!("  renamer /list <dir>              列出进程");
    println!("  renamer preview <dir> [preset]   预览重命名");
    println!("  renamer rename <dir> [preset]    执行重命名");
}

fn cli_list(path: &str) -> i32 {
    let entries = list_entries(path);
    println!("{:<50} {:<12} {:<6}", "PATH", "SIZE", "TYPE");
    for (path, size, is_dir) in &entries {
        println!(
            "{:<50} {:<12} {:<6}",
            path,
            format!("{size}B"),
            if *is_dir { "dir" } else { "file" }
        );
    }
    println!("共 {} 项", entries.len());
    0
}

fn list_entries(path: &str) -> Vec<(String, u64, bool)> {
    let mut result = Vec::new();
    if let Ok(rd) = std::fs::read_dir(path) {
        let mut items: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        items.sort_by_key(|e| e.file_name());
        for item in items {
            let name = item.file_name().to_string_lossy().into_owned();
            let is_dir = item.path().is_dir();
            let size = if is_dir { 0 } else { item.metadata().map(|m| m.len()).unwrap_or(0) };
            result.push((name, size, is_dir));
        }
    }
    result
}

fn cli_preview(path: &str) -> i32 {
    println!("预览 {path}:");
    let entries = list_entries(path);
    for (name, size, is_dir) in &entries {
        println!(
            "  {name:<40} {size:>10}B  {}",
            if *is_dir { "[目录]" } else { "" }
        );
    }
    println!("（共 {} 项，预览功能开发中）", entries.len());
    0
}

fn cli_rename(path: &str) -> i32 {
    println!("重命名 {path}: 功能开发中");
    0
}
