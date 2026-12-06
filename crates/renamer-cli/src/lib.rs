/* renamer-cli — CLI 子命令实现（引擎管线端到端）
 *
 * 用法:
 *   renamer preview <dir> [--preset f.ron] [--recursive]   预览重命名
 *   renamer rename <dir> [--preset f.ron] [--recursive]    执行重命名（写撤销日志）
 *   renamer undo                                           撤销最近一次
 *   renamer /list <dir>                                    列出文件
 *   renamer --version
 */

use renamer_core::engine::{EngineContext, ScriptExecutor};
use renamer_core::meta::{MetaCategory, MetaTag, MetaValue, MetaValues};
use renamer_core::model::{FileEntry, RuleNode, Severity};
use renamer_script::ScriptEngine;
use std::path::Path;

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
        "preview" | "rename" => {
            let execute = args[1] == "rename";
            let rest = &args[2..];
            let dir = rest
                .iter()
                .find(|a| !a.starts_with('-'))
                .map(|s| s.as_str())
                .unwrap_or(".");
            let preset = flag_value(rest, &["--preset", "/preset"]);
            let recursive = rest.iter().any(|a| a == "--recursive" || a == "/recursive");
            let include = flag_value(rest, &["--include", "/include"]);
            let exclude = flag_value(rest, &["--exclude", "/exclude"]);
            cli_pipeline(dir, preset.as_deref(), recursive, execute, include.as_deref(), exclude.as_deref())
        }
        "undo" => cli_undo(),
        "/export" => {
            // /export <dir> <out.csv> [--preset f.ron] [--recursive] [--include/--exclude]
            let rest = &args[2..];
            let non_flag: Vec<&String> =
                rest.iter().filter(|a| !a.starts_with('-')).collect();
            let dir = non_flag.first().map(|s| s.as_str()).unwrap_or(".");
            let out = non_flag.get(1).map(|s| s.as_str()).unwrap_or("renamer-list.csv");
            let preset = flag_value(rest, &["--preset", "/preset"]);
            let recursive = rest.iter().any(|a| a == "--recursive" || a == "/recursive");
            let include = flag_value(rest, &["--include", "/include"]);
            let exclude = flag_value(rest, &["--exclude", "/exclude"]);
            cli_export(dir, out, preset.as_deref(), recursive, include.as_deref(), exclude.as_deref())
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
    println!("  renamer preview <dir> [--preset f.ron] [--recursive] [--include 通配] [--exclude 通配]  预览");
    println!("  renamer rename  <dir> [--preset f.ron] [--recursive] [--include 通配] [--exclude 通配]  执行");
    println!("  renamer undo                                          撤销最近一次");
    println!("  renamer /list <dir>                                   列出文件");
    println!("  renamer /export <dir> <out.csv> [--preset f.ron]      导出列表 CSV");
    println!("  renamer --version");
}

fn flag_value(args: &[String], flags: &[&str]) -> Option<String> {
    for (i, a) in args.iter().enumerate() {
        if flags.contains(&a.as_str()) {
            return args.get(i + 1).cloned();
        }
    }
    None
}

const META_CATEGORIES: &[MetaCategory] = &[
    MetaCategory::File,
    MetaCategory::Date,
    MetaCategory::Image,
    MetaCategory::Exif,
    MetaCategory::Audio,
    MetaCategory::VersionInfo,
];

fn meta_fn(e: &FileEntry) -> MetaValues {
    let mut v =
        renamer_meta::extract::extract(e.path.as_std_path(), e.is_dir, META_CATEGORIES);
    // 版本信息（cli 需要时走 platform）
    if META_CATEGORIES.contains(&MetaCategory::VersionInfo)
        && !e.is_dir
        && e.path
            .extension()
            .map(|x| ["exe", "dll"].contains(&x.to_lowercase().as_str()))
            .unwrap_or(false)
    {
        if let Some(info) = renamer_platform::shell::get_version_info(e.path.as_str()) {
            for (name, val) in [
                ("FileVersion", info.file_version),
                ("ProductVersion", info.product_version),
                ("ProductName", info.product_name),
            ] {
                if !val.is_empty() {
                    v.push((
                        MetaTag { category: MetaCategory::VersionInfo, name: name.into() },
                        MetaValue::Text(val),
                    ));
                }
            }
        }
    }
    v
}

fn scan_dir_filtered(
    dir: &str,
    recursive: bool,
    include: Option<&str>,
    exclude: Option<&str>,
) -> (Vec<FileEntry>, u64) {
    let parse = |s: Option<&str>| -> Vec<String> {
        match s {
            Some(x) => x
                .split([';', ','])
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
            None => Vec::new(),
        }
    };
    let include_pats = {
        let p = parse(include);
        if p.is_empty() { vec!["*".into()] } else { p }  // 空 include = 匹配全部
    };
    let filters = renamer_services::scan::ScanFilters {
        include: include_pats,
        exclude: parse(exclude),
        recursive,
        include_folders: true,
        include_hidden: false,
        include_system: false,
        include_root: false,
    };
    let result = renamer_services::scan::scan_directory(
        &camino::Utf8PathBuf::from(dir),
        &filters,
        1,
    );
    if std::env::var("RENAMER_DEBUG").is_ok() {
        eprintln!(
            "SCAN filters.include={:?} exclude={:?} recursive={} -> {} entries",
            filters.include, filters.exclude, filters.recursive, result.entries.len()
        );
    }
    (result.entries, result.next_id)
}

fn cli_pipeline(
    dir: &str,
    preset: Option<&str>,
    recursive: bool,
    execute: bool,
    include: Option<&str>,
    exclude: Option<&str>,
) -> i32 {
    // 1. 规则
    let rules: Vec<RuleNode> = match preset {
        Some(p) => match renamer_services::preset::load_preset(Path::new(p)) {
            Ok(pf) => pf
                .rules
                .into_iter()
                .map(|e| RuleNode {
                    rule: e.rule,
                    enabled: e.enabled,
                    comment: e.comment,
                    scope: e.scope,
                })
                .collect(),
            Err(e) => {
                eprintln!("预设加载失败: {e}");
                return 1;
            }
        },
        None => Vec::new(),
    };
    if rules.is_empty() && execute {
        eprintln!("未加载任何规则（--preset <file.ron>），无操作");
        return 1;
    }

    // 2. 扫描（支持 --include/--exclude 过滤）
    let (entries, _next_id) = scan_dir_filtered(dir, recursive, include, exclude);
    if std::env::var("RENAMER_DEBUG").is_ok() {
        eprintln!(
            "DEBUG dir={dir} recursive={recursive} include={include:?} exclude={exclude:?} entries={}",
            entries.len()
        );
    }
    if entries.is_empty() {
        println!("目录为空: {dir}");
        return 0;
    }

    // 3. 预览（含元标签与脚本）
    let mut engine = ScriptEngine::new(false);
    let mut ctx = EngineContext {
        meta: Some(&meta_fn),
        script: Some(&mut engine as &mut dyn ScriptExecutor),
        clipboard_lines: Vec::new(),
    };
    let (mut previews, mut diags) =
        renamer_core::engine::preview_entries(&entries, &rules, &mut ctx);
    diags.extend(renamer_core::engine::validate_previews(&previews));

    let changed_n = previews.iter().filter(|p| p.changed).count();
    println!("{} {}（{} 条规则，{} 项变化）:",
        if execute { "执行" } else { "预览" }, dir, rules.len(), changed_n);
    for p in &previews {
        if !p.changed { continue; }
        let old = p
            .old_path
            .file_name()
            .map(|n| n.to_string())
            .unwrap_or_default();
        let new = p.final_path.file_name().map(|n| n.to_string()).unwrap_or_default();
        println!("  {old}  ->  {new}");
    }
    for d in &diags {
        let tag = if d.severity == Severity::Error { "错误" } else { "警告" };
        println!("  [{tag}] {}", d.message);
    }

    if !execute {
        println!("（预览 {} 项，无操作）", changed_n);
        return if diags.iter().any(|d| d.severity == Severity::Error) { 1 } else { 0 };
    }

    // 4. 执行前校验
    if diags.iter().any(|d| d.severity == Severity::Error) {
        eprintln!("存在阻断错误，已取消执行");
        return 1;
    }

    // 5. 修冲突 → 计划 → 执行 → 撤销日志
    renamer_core::engine::fix_conflicts(&mut previews);
    let plan = renamer_core::engine::build_rename_plan(&previews);
    let (ok, fail, log) = renamer_core::engine::execute_plan(&plan);
    let log_path = renamer_services::undo::undo_log_path();
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent.as_std_path());
    }
    match renamer_services::undo::save_undo_log(log_path.as_std_path(), &log) {
        Ok(_) => println!("完成: 成功 {ok}，失败 {fail}（撤销日志: {}）", log_path),
        Err(e) => println!("完成: 成功 {ok}，失败 {fail}（撤销日志保存失败: {e}）"),
    }
    if fail > 0 { 1 } else { 0 }
}

fn cli_export(
    dir: &str,
    out: &str,
    preset: Option<&str>,
    recursive: bool,
    include: Option<&str>,
    exclude: Option<&str>,
) -> i32 {
    let rules: Vec<RuleNode> = match preset {
        Some(p) => match renamer_services::preset::load_preset(Path::new(p)) {
            Ok(pf) => pf
                .rules
                .into_iter()
                .map(|e| RuleNode {
                    rule: e.rule,
                    enabled: e.enabled,
                    comment: e.comment,
                    scope: e.scope,
                })
                .collect(),
            Err(e) => {
                eprintln!("预设加载失败: {e}");
                return 1;
            }
        },
        None => Vec::new(),
    };
    let (entries, _) = scan_dir_filtered(dir, recursive, include, exclude);
    if entries.is_empty() {
        println!("目录为空: {dir}");
        return 0;
    }
    let mut engine = ScriptEngine::new(false);
    let mut ctx = EngineContext {
        meta: Some(&meta_fn),
        script: Some(&mut engine as &mut dyn ScriptExecutor),
        clipboard_lines: Vec::new(),
    };
    let (previews, _) = renamer_core::engine::preview_entries(&entries, &rules, &mut ctx);
    let rows: Vec<renamer_services::csv::CsvRow> = previews
        .iter()
        .map(|p| renamer_services::csv::CsvRow {
            name: p.old_path.to_string(),
            new_name: p.final_path.to_string(),
            size_bytes: entries
                .iter()
                .find(|e| e.id == p.id)
                .map(|e| e.props.size)
                .unwrap_or(0),
            is_dir: p.is_dir,
        })
        .collect();
    match renamer_services::csv::export_csv(Path::new(out), &rows) {
        Ok(_) => {
            println!("已导出 {} 项 -> {out}", rows.len());
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn cli_undo() -> i32 {    let dir = renamer_services::undo::undo_dir();
    let mut latest: Option<std::path::PathBuf> = None;
    if let Ok(rd) = std::fs::read_dir(dir.as_std_path()) {
        for entry in rd.filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.extension().map(|e| e == "ron").unwrap_or(false) {
                latest = Some(p); // 目录名是时间戳，顺序即时间序
            }
        }
    }
    // 取文件名（时间戳）最大的
    let mut names: Vec<_> = latest.into_iter().collect();
    names.sort();
    let Some(path) = names.pop() else {
        eprintln!("没有找到撤销日志");
        return 1;
    };
    match renamer_services::undo::load_undo_log(&path) {
        Ok(mut log) => {
            let (restored, failed) = renamer_core::engine::undo_log(&mut log);
            let _ = renamer_services::undo::save_undo_log(&path, &log);
            println!("撤销: 恢复 {restored}，失败 {failed}（{}）", path.display());
            if failed > 0 { 1 } else { 0 }
        }
        Err(e) => {
            eprintln!("读取撤销日志失败: {e}");
            1
        }
    }
}

struct FileItem {
    name: String,
    size: u64,
    is_dir: bool,
}

fn list_files(dir: &str) -> Vec<FileItem> {
    let mut result = Vec::new();
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return result,
    };
    let mut items: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    items.sort_by_key(|e| e.file_name());
    for item in items {
        let name = item.file_name().to_string_lossy().into_owned();
        let is_dir = item.path().is_dir();
        let size = if is_dir { 0 } else { item.metadata().map(|m| m.len()).unwrap_or(0) };
        result.push(FileItem { name, size, is_dir });
    }
    result
}

fn cli_list(path: &str) -> i32 {
    let entries = list_files(path);
    println!("{:<60} {:>10}  {}", "PATH", "SIZE", "TYPE");
    for e in &entries {
        println!(
            "{:<60} {:>10}  {}",
            e.name,
            e.size,
            if e.is_dir { "dir" } else { "file" }
        );
    }
    println!("共 {} 项", entries.len());
    0
}
