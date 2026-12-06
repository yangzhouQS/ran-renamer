/* document.rs — Office 文档元标签（docx/xlsx/pptx：zip + docProps/core.xml）
 *
 * 提取：Title / Author / LastModifiedBy / Created / Modified
 * XML 用简单标签扫描（零 XML 依赖）
 */

use renamer_core::meta::{MetaCategory, MetaTag, MetaValue, MetaValues};
use std::path::Path;

const DOC_EXTS: [&str; 6] = ["docx", "xlsx", "pptx", "docm", "xlsm", "pptm"];

pub fn is_office_doc(path: &Path) -> bool {
    path.extension()
        .map(|e| DOC_EXTS.contains(&e.to_string_lossy().to_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn extract_document(path: &Path, values: &mut MetaValues) {
    let Ok(file) = std::fs::File::open(path) else { return };
    let mut archive = match zip::ZipArchive::new(file) {
        Ok(a) => a,
        Err(_) => return,
    };
    let Ok(mut entry) = archive.by_name("docProps/core.xml") else { return };
    let mut xml = String::new();
    if std::io::Read::read_to_string(&mut entry, &mut xml).is_err() {
        return;
    }

    let push = |values: &mut MetaValues, name: &str, v: String| {
        if !v.is_empty() {
            values.push((
                MetaTag { category: MetaCategory::Document, name: name.into() },
                MetaValue::Text(v),
            ));
        }
    };
    // core.xml 命名空间：dc: / dcterms: / cp:
    push(values, "Title", extract_xml_tag(&xml, "dc:title"));
    push(values, "Author", extract_xml_tag(&xml, "dc:creator"));
    push(values, "LastModifiedBy", extract_xml_tag(&xml, "cp:lastModifiedBy"));
    push(values, "Created", extract_xml_tag(&xml, "dcterms:created"));
    push(values, "Modified", extract_xml_tag(&xml, "dcterms:modified"));
    push(values, "Keywords", extract_xml_tag(&xml, "cp:keywords"));
    push(values, "Category", extract_xml_tag(&xml, "cp:category"));
}

/// 从 XML 文本中提取 <tag>…</tag> 的内容（大小写敏感，core.xml 固定小写）
fn extract_xml_tag(xml: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let Some(start) = xml.find(&open) else { return String::new() };
    // 跳过可能的属性到 '>'
    let rest = &xml[start..];
    let Some(gt) = rest.find('>') else { return String::new() };
    // 自闭合 <tag/> 无内容
    if rest[..gt].ends_with('/') {
        return String::new();
    }
    let content_start = &rest[gt + 1..];
    let close = format!("</{tag}>");
    let Some(end) = content_start.find(&close) else { return String::new() };
    content_start[..end]
        .trim()
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}
