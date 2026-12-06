/* html.rs — HTML 元标签提取（<title>，零依赖）
 *
 * 读前 64KB，大小写不敏感定位 <title>...</title>，解码常见实体
 */

use renamer_core::meta::{MetaCategory, MetaTag, MetaValue, MetaValues};
use std::path::Path;

pub fn extract_html(path: &Path, values: &mut MetaValues) {
    let Ok(data) = std::fs::read(path) else { return };
    let head = &data[..data.len().min(65_536)];
    let text = String::from_utf8_lossy(head);

    let lower = text.to_ascii_lowercase();
    let Some(mut start) = lower.find("<title") else { return };
    // 跳过 <title ...> 的属性到 '>'
    let Some(gt) = lower[start..].find('>') else { return };
    start += gt + 1;
    let Some(end) = lower[start..].find("</title") else { return };
    let title = text[start..start + end].trim();
    if title.is_empty() {
        return;
    }
    values.push((
        MetaTag { category: MetaCategory::Html, name: "Title".into() },
        MetaValue::Text(decode_entities(title)),
    ));
}

/// 解码常见 HTML 实体
fn decode_entities(s: &str) -> String {
    const MAP: [(&str, &str); 7] = [
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&apos;", "'"),
        ("&nbsp;", " "),
    ];
    let mut out = s.to_string();
    for (from, to) in MAP {
        out = out.replace(from, to);
    }
    // 数字实体 &#NN; / &#xHH;
    let mut result = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(i) = rest.find("&#") {
        result.push_str(&rest[..i]);
        rest = &rest[i + 2..];
        let parsed = if let Some(hex) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
            hex.find(';').and_then(|end| {
                u32::from_str_radix(&hex[..end], 16).ok().map(|n| (n, end + 1))
            })
        } else {
            rest.find(';').and_then(|end| {
                rest[..end].parse::<u32>().ok().map(|n| (n, end + 1))
            })
        };
        let Some((code, consumed)) = parsed else { break };
        if let Some(c) = char::from_u32(code) {
            result.push(c);
        }
        rest = &rest[consumed..];
    }
    result.push_str(rest);
    result
}
