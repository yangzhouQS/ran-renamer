/* csv.rs — CSV 导入导出（手写解析，零依赖）
 *
 * 导出：UTF-8 with BOM（Excel 直开友好），列：Name,NewName,SizeBytes,Type
 * 导入：每行取 Name 列（或第一列）作为文件路径，跳过表头
 */

use std::io::Write;
use std::path::Path;

/// 一行导出记录
#[derive(Debug, Clone)]
pub struct CsvRow {
    pub name: String,
    pub new_name: String,
    pub size_bytes: u64,
    pub is_dir: bool,
}

/// CSV 转义：含逗号/引号/换行时加引号，内部引号翻倍
pub fn escape_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// 解析一行 CSV（支持引号转义）
pub fn parse_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            fields.push(cur.clone());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

/// 导出条目列表为 CSV（UTF-8 BOM，Excel 兼容）
pub fn export_csv(path: &Path, rows: &[CsvRow]) -> Result<(), String> {
    let mut out: Vec<u8> = vec![0xEF, 0xBB, 0xBF]; // BOM
    let mut f = || {
        let _ = out.write_all(b"Name,NewName,SizeBytes,Type\r\n");
        for r in rows {
            let line = format!(
                "{},{},{},{}\r\n",
                escape_field(&r.name),
                escape_field(&r.new_name),
                r.size_bytes,
                if r.is_dir { "Folder" } else { "File" }
            );
            let _ = out.write_all(line.as_bytes());
        }
    };
    f();
    std::fs::write(path, out).map_err(|e| format!("写入失败: {e}"))
}

/// 导入文件列表：返回每行的 Name 字段（作为待添加路径）。
/// 跳过表头行（若第一行是 "Name"）；支持 BOM。
pub fn import_paths(path: &Path) -> Result<Vec<String>, String> {
    let content = std::fs::read_to_string(path).map_err(|e| format!("读取失败: {e}"))?;
    let content = content.strip_prefix('\u{FEFF}').unwrap_or(&content);
    let mut out = Vec::new();
    for (i, line) in content.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields = parse_line(line);
        let first = fields.first().cloned().unwrap_or_default();
        if i == 0 && first.eq_ignore_ascii_case("Name") {
            continue; // 表头
        }
        if !first.is_empty() {
            out.push(first);
        }
    }
    Ok(out)
}
