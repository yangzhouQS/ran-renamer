/* video.rs — 视频元标签提取（MP4/MOV 与 AVI，手写解析，零外部依赖）
 *
 * MP4/MOV：遍历 box 树
 *   - moov/mvhd：timescale + duration → 时长（version 0/1 布局不同）
 *   - moov/trak/tkhd：末尾 width/height（16.16 定点 u32）→ 分辨率
 * AVI：RIFF 'AVI ' → LIST hdrl/avih：
 *   - dwMicroSecPerFrame + dwTotalFrames → 时长；dwWidth/dwHeight → 分辨率
 */

use renamer_core::meta::{MetaTag, MetaCategory, MetaValue, MetaValues};
use std::path::Path;

pub fn extract_video(path: &Path, values: &mut MetaValues) {
    let Ok(data) = std::fs::read(path) else { return };
    // 前缀判断：MP4/MOV 以 ftyp 开头（offset 4）；AVI 是 RIFF....AVI
    if data.len() > 12 && &data[4..8] == b"ftyp" {
        extract_mp4(&data, values);
    }
}

pub fn extract_avi(path: &Path, values: &mut MetaValues) {
    let Ok(data) = std::fs::read(path) else { return };
    if data.len() < 48 || &data[0..4] != b"RIFF" || &data[8..12] != b"AVI " {
        return;
    }
    // 找 LIST hdrl 下的 avih（payload 至少 40 字节）
    let Some(avih) = find_avih(&data) else { return };
    if avih.len() < 40 { return; }
    let le = |b: &[u8]| -> u32 { u32::from_le_bytes(b.try_into().unwrap()) };
    let micro_per_frame = le(&avih[0..4]);
    let total_frames = le(&avih[16..20]);
    let width = le(&avih[32..36]);
    let height = le(&avih[36..40]);
    let vals = make_tagvals(micro_per_frame, total_frames, width, height);
    push_common(vals, values, MetaCategory::Avi);
}

fn find_avih(data: &[u8]) -> Option<&[u8]> {
    // 简单线性扫描 'avih' fourcc，返回其 payload
    let mut i = 12;
    while i + 8 <= data.len() {
        if &data[i..i + 4] == b"avih" {
            let size = u32::from_le_bytes(data[i + 4..i + 8].try_into().ok()?) as usize;
            let start = i + 8;
            if start + size <= data.len() && size >= 40 {
                return Some(&data[start..start + size]);
            }
            return None;
        }
        i += 2; // RIFF 四字节对齐不严格，步进 2 兜底（不会跳过 fourcc 的稳定命中）
    }
    None
}

fn extract_mp4(data: &[u8], values: &mut MetaValues) {
    let mut timescale: Option<u64> = None;
    let mut duration: Option<u64> = None;
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;

    // 容器 box 递归下钻（moov/trak/mdia/minf/stbl），叶子解析 mvhd/tkhd
    fn scan(
        data: &[u8],
        start: usize,
        end: usize,
        st: &mut (Option<u64>, Option<u64>, Option<u32>, Option<u32>),
    ) {
        let mut i = start;
        while i + 8 <= end {
            let size = u32::from_be_bytes(data[i..i + 4].try_into().unwrap()) as usize;
            let box_type = &data[i + 4..i + 8];
            let (hdr, body_off) = if size == 1 {
                if i + 16 > end { break; }
                let ls = u64::from_be_bytes(data[i + 8..i + 16].try_into().unwrap()) as usize;
                (ls, i + 16)
            } else if size == 0 {
                (end - i, i + 8)
            } else {
                (size, i + 8)
            };
            if hdr < 8 || body_off > end {
                break;
            }
            let body_end = (i + hdr).min(end);
            let body_len = body_end - body_off;
            if body_len < 0 { break; }

            match box_type {
                b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => {
                    scan(data, body_off, body_end, st);
                }
                b"mvhd" => {
                    let v = data[body_off];
                    if v == 0 && body_len >= 20 {
                        st.0 = Some(u32::from_be_bytes(
                            data[body_off + 12..body_off + 16].try_into().unwrap(),
                        ) as u64);
                        st.1 = Some(u32::from_be_bytes(
                            data[body_off + 16..body_off + 20].try_into().unwrap(),
                        ) as u64);
                    } else if v == 1 && body_len >= 32 {
                        st.0 = Some(u32::from_be_bytes(
                            data[body_off + 20..body_off + 24].try_into().unwrap(),
                        ) as u64);
                        st.1 = Some(u64::from_be_bytes(
                            data[body_off + 24..body_off + 32].try_into().unwrap(),
                        ));
                    }
                }
                b"tkhd" => {
                    if st.2.is_none() && body_len >= 84 {
                        let tail = body_off + body_len;
                        let w = u32::from_be_bytes(data[tail - 8..tail - 4].try_into().unwrap()) >> 16;
                        let h = u32::from_be_bytes(data[tail - 4..tail].try_into().unwrap()) >> 16;
                        if w > 0 && h > 0 {
                            st.2 = Some(w);
                            st.3 = Some(h);
                        }
                    }
                }
                _ => {}
            }
            i = body_end;
        }
    }

    let mut st = (None, None, None, None); // (timescale, duration, width, height)
    scan(data, 0, data.len(), &mut st);
    let (timescale, duration, width, height) = st;

    if let Some(vals) = make_mp4_vals(timescale, duration, width, height) {
        push_common(vals, values, MetaCategory::Video);
    }
}

fn make_mp4_vals(
    timescale: Option<u64>,
    duration: Option<u64>,
    width: Option<u32>,
    height: Option<u32>,
) -> Option<Vec<(String, MetaValue)>> {
    let mut v = Vec::new();
    if let (Some(ts), Some(d)) = (timescale, duration) {
        if ts > 0 {
            v.push(("DurationSecs".into(), MetaValue::Number(d as f64 / ts as f64)));
        }
    }
    if let (Some(w), Some(h)) = (width, height) {
        v.push(("Width".into(), MetaValue::Number(w as f64)));
        v.push(("Height".into(), MetaValue::Number(h as f64)));
        v.push(("WidthAndHeight".into(), MetaValue::Text(format!("{w}x{h}"))));
    }
    if v.is_empty() { None } else { Some(v) }
}

fn make_tagvals(
    micro_per_frame: u32,
    total_frames: u32,
    width: u32,
    height: u32,
) -> Vec<(String, MetaValue)> {
    let mut v = Vec::new();
    if micro_per_frame > 0 {
        let secs = (micro_per_frame as f64 * total_frames as f64) / 1_000_000.0;
        v.push(("DurationSecs".into(), MetaValue::Number(secs)));
    }
    if width > 0 && height > 0 {
        v.push(("Width".into(), MetaValue::Number(width as f64)));
        v.push(("Height".into(), MetaValue::Number(height as f64)));
        v.push(("WidthAndHeight".into(), MetaValue::Text(format!("{width}x{height}"))));
    }
    v
}

fn push_common(
    vals: Vec<(String, MetaValue)>,
    values: &mut MetaValues,
    category: MetaCategory,
) {
    for (name, val) in vals {
        values.push((
            MetaTag { category: category.clone(), name },
            val,
        ));
    }
}
