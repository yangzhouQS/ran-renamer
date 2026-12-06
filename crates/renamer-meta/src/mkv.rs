/* mkv.rs — MKV/WebM 元标签提取（手写 EBML 最小解析，零依赖）
 *
 * 只取：Duration（Segment/Info/Duration float × TimestampScale）与分辨率
 * （Segment/Tracks/TrackEntry/Video/PixelWidth|PixelHeight）
 *
 * EBML 要素：
 *   - 变长 ID：首字节前导 1 的个数 = ID 总字节数（去掉前导位后为 ID 值）
 *   - 变长 size：同规则，全 1 表示"未知大小"（流式，需按子元素边界处理——本解析器
 *     遇到未知大小时按嵌套递归尝试，失败则放弃该分支）
 */

use renamer_core::meta::{MetaCategory, MetaTag, MetaValue, MetaValues};
use std::path::Path;

const MAX_DEPTH: u32 = 8;

pub fn extract_mkv(path: &Path, values: &mut MetaValues) {
    let Ok(data) = std::fs::read(path) else { return };
    // EBML 头 0x1A45DFA3
    if data.len() < 4 || data[0..4] != [0x1A, 0x45, 0xDF, 0xA3] {
        return;
    }
    let mut st = MkvState::default();
    scan(&data, 0, data.len(), 0, &mut st);
    let mut pushed = false;
    if let Some(d) = st.duration {
        values.push((
            MetaTag { category: MetaCategory::Video, name: "DurationSecs".into() },
            MetaValue::Number(d),
        ));
        pushed = true;
    }
    if let (Some(w), Some(h)) = (st.width, st.height) {
        values.push((
            MetaTag { category: MetaCategory::Video, name: "Width".into() },
            MetaValue::Number(w as f64),
        ));
        values.push((
            MetaTag { category: MetaCategory::Video, name: "Height".into() },
            MetaValue::Number(h as f64),
        ));
        values.push((
            MetaTag { category: MetaCategory::Video, name: "WidthAndHeight".into() },
            MetaValue::Text(format!("{w}x{h}")),
        ));
        pushed = true;
    }
    let _ = pushed;
}

#[derive(Default)]
struct MkvState {
    duration: Option<f64>,
    timestamp_scale: Option<f64>, // 纳秒，默认 1e9
    width: Option<u32>,
    height: Option<u32>,
}

/// 读一个 EBML 元素头（ID + size），返回 (id, payload_start, payload_end)
/// 长度规则：首字节前导零数 N → 元素头长 N+1 字节（0x1A→4B，0x2A→3B，0x4F→1B）
fn read_element(data: &[u8], pos: usize, end: usize) -> Option<(u64, usize, usize)> {
    if pos >= end || pos + 2 > end {
        return None;
    }
    let first = data[pos];
    let id_len = first.leading_zeros() as usize + 1;
    if id_len > 8 || pos + id_len > end {
        return None;
    }
    // ID 值 = N 字节直接拼接（含长度前缀位，与规范 ID 常量一致）
    let mut id: u64 = first as u64;
    for k in 1..id_len {
        id = (id << 8) | data[pos + k] as u64;
    }
    // size
    let size_pos = pos + id_len;
    if size_pos >= end {
        return None;
    }
    let sfirst = data[size_pos];
    let size_len = sfirst.leading_zeros() as usize + 1;
    if size_len > 8 || size_pos + size_len > end {
        return None;
    }
    // size 值：去掉首字节的前缀标记位（前导 1）
    let mut size_val: u64 = (sfirst & (0xFF >> size_len)) as u64;
    for k in 1..size_len {
        size_val = (size_val << 8) | data[size_pos + k] as u64;
    }
    let payload_start = size_pos + size_len;
    // 全 1 = 未知大小：取到父边界
    let unknown = size_val == (1u64 << (7 * size_len)) - 1;
    let payload_end = if unknown {
        end
    } else {
        let e = payload_start as u64 + size_val;
        if e > end as u64 {
            return None;
        }
        e as usize
    };
    Some((id, payload_start, payload_end))
}

fn scan(data: &[u8], start: usize, end: usize, depth: u32, st: &mut MkvState) {
    if depth > MAX_DEPTH {
        return;
    }
    let mut pos = start;
    while pos < end {
        let Some((id, ps, pe)) = read_element(data, pos, end) else { return };
        match id {
            0x1853_8067 => {
                // Segment（未知大小时 end 已是父边界）
                scan(data, ps, pe, depth + 1, st);
            }
            0x1549_A966 => {
                // Info
                scan_info(data, ps, pe, st);
            }
            0x1654_AE6B => {
                // Tracks
                scan_tracks(data, ps, pe, depth + 1, st);
            }
            0xAE => {
                // TrackEntry
                scan_track_entry(data, ps, pe, depth + 1, st);
            }
            0xE0 => {
                // Video
                scan_video(data, ps, pe, st);
            }
            _ => {}
        }
        pos = pe;
    }
}

fn scan_info(data: &[u8], start: usize, end: usize, st: &mut MkvState) {
    let mut pos = start;
    while pos < end {
        let Some((id, ps, pe)) = read_element(data, pos, end) else { return };
        match id {
            0x2AD7_B1 => {
                // TimestampScale（默认 1_000_000 纳秒）
                st.timestamp_scale = Some(read_uint(data, ps, pe) as f64);
            }
            0x4489 => {
                // Duration（float，8/4/2 字节）
                if let Some(d) = read_float(data, ps, pe) {
                    let ts = st.timestamp_scale.unwrap_or(1_000_000.0);
                    st.duration = Some(d * ts / 1e9);
                }
            }
            _ => {}
        }
        pos = pe;
    }
}

fn scan_tracks(data: &[u8], start: usize, end: usize, depth: u32, st: &mut MkvState) {
    // 只扫一层 TrackEntry
    let mut pos = start;
    while pos < end {
        let Some((id, ps, pe)) = read_element(data, pos, end) else { return };
        if id == 0xAE {
            scan(data, ps, pe, depth, st); // 复用主扫描（内含 Video 分支）
        }
        pos = pe;
    }
}

fn scan_track_entry(data: &[u8], start: usize, end: usize, depth: u32, st: &mut MkvState) {
    let mut pos = start;
    while pos < end {
        let Some((id, ps, pe)) = read_element(data, pos, end) else { return };
        if id == 0xE0 && st.width.is_none() {
            scan(data, ps, pe, depth, st);
        }
        pos = pe;
    }
}

fn scan_video(data: &[u8], start: usize, end: usize, st: &mut MkvState) {
    let mut pos = start;
    while pos < end {
        let Some((id, ps, pe)) = read_element(data, pos, end) else { return };
        match id {
            0xB0 => {
                if st.width.is_none() {
                    st.width = Some(read_uint(data, ps, pe) as u32);
                }
            }
            0xBA => {
                if st.height.is_none() {
                    st.height = Some(read_uint(data, ps, pe) as u32);
                }
            }
            _ => {}
        }
        pos = pe;
    }
}

fn read_uint(data: &[u8], ps: usize, pe: usize) -> u64 {
    let mut v: u64 = 0;
    for &b in &data[ps..pe.min(data.len())] {
        v = (v << 8) | b as u64;
    }
    v
}

fn read_float(data: &[u8], ps: usize, pe: usize) -> Option<f64> {
    match pe - ps {
        4 => Some(f32::from_be_bytes(data[ps..pe].try_into().ok()?) as f64),
        8 => Some(f64::from_be_bytes(data[ps..pe].try_into().ok()?)),
        _ => None,
    }
}
