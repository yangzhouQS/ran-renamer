/* torrent.rs — .torrent 元标签提取（手写 bencode 解码，零依赖）
 *
 * 标签：Name(info.name) / Tracker(announce) / NumFiles / TotalSize /
 *       PieceLength / CreatedBy / CreationDate
 */

use renamer_core::meta::{MetaCategory, MetaTag, MetaValue, MetaValues};
use std::path::Path;

/// bencode 值
#[derive(Debug, Clone)]
enum BValue {
    Int(i64),
    Str(Vec<u8>),
    List(Vec<BValue>),
    Dict(Vec<(Vec<u8>, BValue)>),
}

pub fn extract_torrent(path: &Path, values: &mut MetaValues) {
    let Ok(data) = std::fs::read(path) else { return };
    let Some(root) = decode(&data, &mut 0) else { return };
    let BValue::Dict(d) = root else { return };

    fn get<'a>(dict: &'a [(Vec<u8>, BValue)], key: &[u8]) -> Option<&'a BValue> {
        dict.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    let as_str = |v: &BValue| -> Option<String> {
        match v {
            BValue::Str(b) => Some(String::from_utf8_lossy(b).into_owned()),
            _ => None,
        }
    };
    let as_int = |v: &BValue| -> Option<i64> {
        match v {
            BValue::Int(i) => Some(*i),
            _ => None,
        }
    };

    let push = |values: &mut MetaValues, name: &str, v: MetaValue| {
        values.push((
            MetaTag { category: MetaCategory::Torrent, name: name.into() },
            v,
        ));
    };

    if let Some(name) = get(&d, b"info").and_then(get_info_name) {
        push(values, "Name", MetaValue::Text(name));
    }
    if let Some(v) = get(&d, b"announce") {
        if let Some(s) = as_str(v) {
            push(values, "Tracker", MetaValue::Text(s));
        }
    }
    if let Some(v) = get(&d, b"created by").and_then(|x| as_str(x)) {
        push(values, "CreatedBy", MetaValue::Text(v));
    }
    if let Some(v) = get(&d, b"creation date").and_then(|x| as_int(x)) {
        push(values, "CreationDate", MetaValue::Number(v as f64));
    }
    if let Some(info) = get(&d, b"info") {
        let BValue::Dict(info_d) = info else { return };
        if let Some(v) = get(info_d, b"piece length").and_then(|x| as_int(x)) {
            push(values, "PieceLength", MetaValue::Number(v as f64));
        }
        // 单文件：length；多文件：files[].length 求和
        match get(info_d, b"length") {
            Some(v) => {
                if let Some(n) = as_int(v) {
                    push(values, "NumFiles", MetaValue::Number(1.0));
                    push(values, "TotalSize", MetaValue::Number(n as f64));
                }
            }
            None => {
                if let Some(files) = get(info_d, b"files") {
                    let BValue::List(items) = files else { return };
                    let mut total: i64 = 0;
                    for it in items {
                        if let BValue::Dict(fd) = it {
                            if let Some(l) = get(fd, b"length").and_then(|x| as_int(x)) {
                                total += l;
                            }
                        }
                    }
                    push(values, "NumFiles", MetaValue::Number(items.len() as f64));
                    push(values, "TotalSize", MetaValue::Number(total as f64));
                }
            }
        }
    }
}

/// info.name（Torrent 主名）
fn get_info_name(info: &BValue) -> Option<String> {
    let BValue::Dict(d) = info else { return None };
    d.iter()
        .find(|(k, _)| k == b"name")
        .and_then(|(_, v)| match v {
            BValue::Str(b) => Some(String::from_utf8_lossy(b).into_owned()),
            _ => None,
        })
}

/// bencode 解码：从 pos 开始解析一个值，推进 pos
fn decode(data: &[u8], pos: &mut usize) -> Option<BValue> {
    if *pos >= data.len() {
        return None;
    }
    match data[*pos] {
        b'i' => {
            let end = memchr(data, b'e', *pos + 1)?;
            let n: i64 = std::str::from_utf8(&data[*pos + 1..end]).ok()?.parse().ok()?;
            *pos = end + 1;
            Some(BValue::Int(n))
        }
        b'0'..=b'9' => {
            let colon = memchr(data, b':', *pos)?;
            let len: usize = std::str::from_utf8(&data[*pos..colon]).ok()?.parse().ok()?;
            let start = colon + 1;
            if start + len > data.len() {
                return None;
            }
            let s = data[start..start + len].to_vec();
            *pos = start + len;
            Some(BValue::Str(s))
        }
        b'l' => {
            *pos += 1;
            let mut items = Vec::new();
            while data.get(*pos) != Some(&b'e') {
                items.push(decode(data, pos)?);
            }
            *pos += 1;
            Some(BValue::List(items))
        }
        b'd' => {
            *pos += 1;
            let mut pairs = Vec::new();
            while data.get(*pos) != Some(&b'e') {
                let key = decode(data, pos)?;
                let val = decode(data, pos)?;
                let BValue::Str(k) = key else { return None };
                pairs.push((k, val));
            }
            *pos += 1;
            Some(BValue::Dict(pairs))
        }
        _ => None,
    }
}

fn memchr(data: &[u8], needle: u8, from: usize) -> Option<usize> {
    (from..data.len()).find(|&i| data[i] == needle)
}
