/* v0.2/v0.3 功能集成测试：视频/Torrent/Html 元标签 + CSV + 转写表 */

use renamer_core::meta::MetaCategory;
use renamer_core::translit_tables::{builtin_tables, table_by_name};
use renamer_core::rules::apply_translit;
use renamer_meta::{extract, torrent, video, html};
use renamer_services::csv::{export_csv, import_paths, parse_line, CsvRow};
use std::io::Write;

// ------------------------------------------------------------- 视频

/// 构造最小 MP4 字节流：moov/mvhd(v0) + moov/trak/tkhd(v0)
fn make_mini_mp4(timescale: u32, duration: u32, w: u16, h: u16) -> Vec<u8> {
    // tkhd v0 payload = 84 字节：version/flags(4) + 固定字段(72) + width(4,16.16) + height(4)
    let mut tkhd = Vec::new();
    tkhd.extend_from_slice(&[0, 0, 0, 0]);
    tkhd.extend_from_slice(&[0u8; 72]);
    tkhd.extend_from_slice(&((w as u32) << 16).to_be_bytes());
    tkhd.extend_from_slice(&((h as u32) << 16).to_be_bytes());
    let tkhd_box = box_of(b"tkhd", &tkhd);

    // mvhd v0 payload = 28 字节：version/flags(4) + c/m(8) + timescale(4) + duration(4) + rate/volume(8)
    let mut mvhd = Vec::new();
    mvhd.extend_from_slice(&[0, 0, 0, 0]);
    mvhd.extend_from_slice(&[0u8; 8]);
    mvhd.extend_from_slice(&timescale.to_be_bytes());
    mvhd.extend_from_slice(&duration.to_be_bytes());
    mvhd.extend_from_slice(&[0u8; 8]);
    let mvhd_box = box_of(b"mvhd", &mvhd);

    let trak = box_of(b"trak", &tkhd_box);
    let moov = box_of(b"moov", &[&mvhd_box[..], &trak[..]].concat());
    // ftyp box：size(12) + type + brand
    let mut out = 12u32.to_be_bytes().to_vec();
    out.extend_from_slice(b"ftypisom");
    out.extend_from_slice(&moov);
    out
}

fn box_of(t: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(t);
    v.extend_from_slice(payload);
    v
}

#[test]
fn mp4_duration_and_resolution() {
    let tmp = std::env::temp_dir().join("rn_meta_test.mp4");
    std::fs::write(&tmp, make_mini_mp4(1000, 65000, 1920, 1080)).unwrap();
    let vals = extract(&tmp, false, &[MetaCategory::Video]);
    std::fs::remove_file(&tmp).ok();
    let get = |n: &str| {
        vals.iter()
            .find(|(t, _)| t.name == n)
            .map(|(_, v)| v.as_display_string())
    };
    assert_eq!(get("DurationSecs").as_deref(), Some("65"), "{vals:?}");
    assert_eq!(get("Width").as_deref(), Some("1920"));
    assert_eq!(get("Height").as_deref(), Some("1080"));
    assert_eq!(get("WidthAndHeight").as_deref(), Some("1920x1080"));
}

#[test]
fn avi_duration_and_resolution() {
    // 构造 RIFF AVI：avih payload 恰好 40 字节
    let mut avih = Vec::new();
    avih.extend_from_slice(&33333u32.to_le_bytes()); // @0  dwMicroSecPerFrame
    avih.extend_from_slice(&[0u8; 12]); // @4   MaxBytesPerSec/Padding/Flags
    avih.extend_from_slice(&30u32.to_le_bytes()); // @16  dwTotalFrames
    avih.extend_from_slice(&[0u8; 12]); // @20  InitialFrames/Streams/SuggestedBufferSize
    avih.extend_from_slice(&640u32.to_le_bytes()); // @32  dwWidth
    avih.extend_from_slice(&480u32.to_le_bytes()); // @36  dwHeight
    avih.extend_from_slice(&[0u8; 4]); // @40  reserved，凑足 40+
    let avih_box = {
        // RIFF chunk：fourcc(4) + size(4, payload 长度) + payload
        let mut v = Vec::new();
        v.extend_from_slice(b"avih");
        v.extend_from_slice(&(avih.len() as u32).to_le_bytes());
        v.extend_from_slice(&avih);
        v
    };
    let mut riff = Vec::new();
    riff.extend_from_slice(b"RIFF");
    let body_len = (12 + avih_box.len() + 4) as u32;
    riff.extend_from_slice(&body_len.to_le_bytes());
    riff.extend_from_slice(b"AVI ");
    riff.extend_from_slice(b"LIST");
    riff.extend_from_slice(&(avih_box.len() as u32 + 4).to_le_bytes());
    riff.extend_from_slice(b"hdrl");
    riff.extend_from_slice(&avih_box);

    let tmp = std::env::temp_dir().join("rn_meta_test.avi");
    std::fs::write(&tmp, &riff).unwrap();
    let vals = extract(&tmp, false, &[MetaCategory::Avi]);
    std::fs::remove_file(&tmp).ok();
    let get = |n: &str| {
        vals.iter()
            .find(|(t, _)| t.name == n)
            .map(|(_, v)| v.as_display_string())
    };
    assert_eq!(get("DurationSecs").as_deref(), Some("0.99999"), "{vals:?}");
    assert_eq!(get("WidthAndHeight").as_deref(), Some("640x480"));
}

// ------------------------------------------------------------- Torrent

fn bencode_str(s: &str) -> Vec<u8> {
    let mut v = format!("{}:", s.len()).into_bytes();
    v.extend_from_slice(s.as_bytes());
    v
}

fn make_torrent() -> Vec<u8> {
    let mut info = Vec::new();
    info.extend_from_slice(b"d");
    info.extend_from_slice(b"4:name");
    info.extend_from_slice(&bencode_str("我的资源合集"));
    info.extend_from_slice(b"6:lengthi1048576e");
    info.extend_from_slice(b"12:piece lengthi16384e");
    info.extend_from_slice(b"e");
    let mut out = Vec::new();
    out.extend_from_slice(b"d");
    out.extend_from_slice(b"8:announce");
    out.extend_from_slice(&bencode_str("https://tracker.example.com/announce"));
    out.extend_from_slice(b"10:created by");
    out.extend_from_slice(&bencode_str("ReNamer/0.2"));
    out.extend_from_slice(b"13:creation datei1700000000e");
    out.extend_from_slice(b"4:info");
    out.extend_from_slice(&info);
    out.extend_from_slice(b"e");
    out
}

#[test]
fn torrent_bencode_fields() {
    let tmp = std::env::temp_dir().join("rn_meta_test.torrent");
    std::fs::write(&tmp, make_torrent()).unwrap();
    let vals = extract(&tmp, false, &[MetaCategory::Torrent]);
    std::fs::remove_file(&tmp).ok();
    let get = |n: &str| {
        vals.iter()
            .find(|(t, _)| t.name == n)
            .map(|(_, v)| v.as_display_string())
    };
    assert_eq!(get("Name").as_deref(), Some("我的资源合集"), "{vals:?}");
    assert_eq!(
        get("Tracker").as_deref(),
        Some("https://tracker.example.com/announce")
    );
    assert_eq!(get("NumFiles").as_deref(), Some("1"));
    assert_eq!(get("TotalSize").as_deref(), Some("1048576"));
    assert_eq!(get("PieceLength").as_deref(), Some("16384"));
    assert_eq!(get("CreatedBy").as_deref(), Some("ReNamer/0.2"));
}

// ------------------------------------------------------------- Html

#[test]
fn html_title_and_entities() {
    let tmp = std::env::temp_dir().join("rn_meta_test.html");
    std::fs::write(
        &tmp,
        "<html><head><TITLE>My &amp; Your &#65;<b>Test</b></TITLE></head></html>",
    )
    .unwrap();
    let vals = extract(&tmp, false, &[MetaCategory::Html]);
    std::fs::remove_file(&tmp).ok();
    let get = |n: &str| {
        vals.iter()
            .find(|(t, _)| t.name == n)
            .map(|(_, v)| v.as_display_string())
    };
    assert_eq!(get("Title").as_deref(), Some("My & Your A<b>Test</b>"), "{vals:?}");
}

// ------------------------------------------------------------- CSV

#[test]
fn csv_roundtrip_with_escapes() {
    let rows = vec![
        CsvRow {
            name: "C:\\tmp\\a,b\"c.mp4".into(),
            new_name: "新名字.mp4".into(),
            size_bytes: 123,
            is_dir: false,
        },
        CsvRow { name: "C:\\tmp\\sub".into(), new_name: String::new(), size_bytes: 0, is_dir: true },
    ];
    let tmp = std::env::temp_dir().join("rn_csv_test.csv");
    export_csv(&tmp, &rows).unwrap();
    let paths = import_paths(&tmp).unwrap();
    std::fs::remove_file(&tmp).ok();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0], "C:\\tmp\\a,b\"c.mp4");
    assert_eq!(paths[1], "C:\\tmp\\sub");
    // 表头解析
    assert_eq!(parse_line(r#"a,"b,x",c"#), vec!["a", "b,x", "c"]);
}

// ------------------------------------------------------------- Translit

#[test]
fn builtin_tables_apply() {
    // 全角→半角
    let t = table_by_name("全角→半角").unwrap();
    assert_eq!(apply_translit("ＡＢＣ１２３", &t, false), "ABC123");
    // 俄语→拉丁
    let t = table_by_name("俄语→拉丁 (ISO 9)").unwrap();
    assert_eq!(apply_translit("Привет", &t, false), "Privet");
    // 内置表数量与名称唯一
    let names: Vec<_> = builtin_tables().iter().map(|(n, _, _)| *n).collect();
    let uniq: std::collections::HashSet<_> = names.iter().collect();
    assert_eq!(names.len(), uniq.len());
    assert_eq!(names.len(), 4);
}

// ------------------------------------------------------------- 视频解析内部

#[test]
fn mp4_non_video_file_clean_skip() {
    let tmp = std::env::temp_dir().join("rn_meta_fake.mp4");
    std::fs::write(&tmp, b"not a video").unwrap();
    let vals = extract(&tmp, false, &[MetaCategory::Video]);
    std::fs::remove_file(&tmp).ok();
    assert!(vals.is_empty(), "非视频应返回空: {vals:?}");
}
