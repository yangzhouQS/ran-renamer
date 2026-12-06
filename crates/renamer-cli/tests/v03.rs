/* v0.3 功能集成测试：Office 文档 / MKV EBML / Serialize reset / UTF-8 已在 core 测 */

use renamer_core::engine::{preview_entries, EngineContext};
use renamer_core::meta::MetaCategory;
use renamer_core::model::{ApplyTo, FileEntry, FileProps, RuleNode, EntryState};
use renamer_core::rules::{Rule, SerializeRule, SerializePosition, NumberSystem};
use std::io::Write;

// ------------------------------------------------------------- Serialize reset

#[test]
fn serialize_reset_every() {
    let entries: Vec<FileEntry> = (0..6)
        .map(|i| FileEntry {
            id: i + 1,
            path: camino::Utf8PathBuf::from(format!("C:\\t\\f{i}.txt")),
            is_dir: false,
            depth: 0,
            parent_id: None,
            marked: true,
            props: FileProps { size: 0, created: None, modified: None },
            state: EntryState::Pending,
        })
        .collect();
    let rules = vec![RuleNode {
        rule: Rule::Serialize(SerializeRule {
            position: SerializePosition::Prefix,
            start: 1,
            step: 1,
            repeat: 1,
            reset_every: Some(3), // 每 3 条重置
            reset_on_folder_change: false,
            pad_to: None,
            number_system: NumberSystem::Decimal,
        }),
        enabled: true,
        comment: "序号".into(),
        scope: ApplyTo::Both,
    }];
    let mut ctx = EngineContext::default();
    let (previews, _) = preview_entries(&entries, &rules, &mut ctx);
    let stems: Vec<&str> = previews.iter().map(|p| p.new_stem.as_str()).collect();
    // 6 条目，每 3 重置：1,2,3,1,2,3
    assert_eq!(stems, vec!["1f0", "2f1", "3f2", "1f3", "2f4", "3f5"], "{stems:?}");
}

#[test]
fn serialize_reset_on_folder_change() {
    // 两个"文件夹"的子文件：目录切换时序号重置
    let mk = |p: &str, id: u64| FileEntry {
        id,
        path: camino::Utf8PathBuf::from(p),
        is_dir: false,
        depth: 1,
        parent_id: None,
        marked: true,
        props: FileProps { size: 0, created: None, modified: None },
        state: EntryState::Pending,
    };
    let entries = vec![
        mk("C:\\a\\x1.txt", 1),
        mk("C:\\a\\x2.txt", 2),
        mk("C:\\b\\y1.txt", 3),
        mk("C:\\b\\y2.txt", 4),
    ];
    let rules = vec![RuleNode {
        rule: Rule::Serialize(SerializeRule {
            position: SerializePosition::Suffix,
            start: 1,
            step: 1,
            repeat: 1,
            reset_every: None,
            reset_on_folder_change: true,
            pad_to: None,
            number_system: NumberSystem::Decimal,
        }),
        enabled: true,
        comment: "序号".into(),
        scope: ApplyTo::Both,
    }];
    let mut ctx = EngineContext::default();
    let (previews, _) = preview_entries(&entries, &rules, &mut ctx);
    let stems: Vec<&str> = previews.iter().map(|p| p.new_stem.as_str()).collect();
    assert_eq!(stems, vec!["x11", "x22", "y11", "y22"], "目录切换重置: {stems:?}");
}

// ------------------------------------------------------------- 正则诊断

#[test]
fn validate_rules_reports_bad_regex() {
    let rules = vec![RuleNode {
        rule: Rule::Regex(renamer_core::rules::RegexRule {
            pattern: "(unclosed".into(),
            replacement: String::new(),
            case_sensitive: false,
        }),
        enabled: true,
        comment: "坏正则".into(),
        scope: ApplyTo::Both,
    }];
    let diags = renamer_core::engine::validate_rules(&rules);
    assert!(
        diags.iter().any(|d| d.message.contains("编译失败")),
        "应报告正则编译失败: {diags:?}"
    );
    // 好正则不报
    let ok_rules = vec![RuleNode {
        rule: Rule::Regex(renamer_core::rules::RegexRule {
            pattern: "a+".into(),
            replacement: "b".into(),
            case_sensitive: false,
        }),
        enabled: true,
        comment: "好正则".into(),
        scope: ApplyTo::Both,
    }];
    assert!(renamer_core::engine::validate_rules(&ok_rules).is_empty());
}

// ------------------------------------------------------------- Office 文档

#[test]
fn office_docx_metadata() {
    // 构造最小 docx：zip 内 docProps/core.xml
    let tmp = std::env::temp_dir().join("rn_doc_test.docx");
    {
        let file = std::fs::File::create(&tmp).unwrap();
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("docProps/core.xml", opts).unwrap();
        let xml = r#"<?xml version="1.0"?>
<cp:coreProperties xmlns:cp="urn:d" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:title>年度报告 &amp; 总结</dc:title>
  <dc:creator>张三</dc:creator>
  <cp:lastModifiedBy>李四</cp:lastModifiedBy>
  <dcterms:created>2025-01-02T10:00:00Z</dcterms:created>
</cp:coreProperties>"#;
        zip.write_all(xml.as_bytes()).unwrap();
        zip.finish().unwrap();
    }
    let vals = renamer_meta::extract::extract(&tmp, false, &[MetaCategory::Document]);
    std::fs::remove_file(&tmp).ok();
    let get = |n: &str| {
        vals.iter().find(|(t, _)| t.name == n).map(|(_, v)| v.as_display_string())
    };
    assert_eq!(get("Title").as_deref(), Some("年度报告 & 总结"), "{vals:?}");
    assert_eq!(get("Author").as_deref(), Some("张三"));
    assert_eq!(get("LastModifiedBy").as_deref(), Some("李四"));
    assert_eq!(get("Created").as_deref(), Some("2025-01-02T10:00:00Z"));
}

// ------------------------------------------------------------- MKV EBML

/// 构造最小 MKV：EBML 头 + Segment(未知大小) > Info > TimestampScale + Duration
fn ebml_id(id: u64) -> Vec<u8> {
    // 编码 ID（标准 ID 已含前导位）
    let bytes = id.to_be_bytes();
    let skip = bytes.iter().take_while(|&b| *b == 0).count();
    bytes[skip..].to_vec()
}

fn ebml_element(id: u64, payload: &[u8]) -> Vec<u8> {
    let mut v = ebml_id(id);
    // size：vint 规则，1 字节 size 首字节须 1XXXXXXX（0x80 | len）
    assert!(payload.len() < 128);
    v.push(0x80 | payload.len() as u8);
    v.extend_from_slice(payload);
    v
}

fn mk_info(duration: f64, ts: u64) -> Vec<u8> {
    // Info(0x1549A966) > TimestampScale(0x2AD7B1) + Duration(0x4489, 4B float)
    let mut info = Vec::new();
    info.extend(ebml_element(0x2AD7_B1, &ts.to_be_bytes()));
    info.extend(ebml_element(0x4489, &(duration as f32).to_be_bytes()));
    ebml_element(0x1549_A966, &info)
}

fn mk_video(w: u64, h: u64) -> Vec<u8> {
    // Video(0xE0) > PixelWidth(0xB0) + PixelHeight(0xBA)
    let mut video = Vec::new();
    video.extend(ebml_element(0xB0, &w.to_be_bytes()));
    video.extend(ebml_element(0xBA, &h.to_be_bytes()));
    ebml_element(0xE0, &video)
}

#[test]
fn mkv_duration_and_resolution() {
    // 文件：EBML 头 + Segment(未知大小=占满) > Info + Tracks > TrackEntry > Video
    let mut file = Vec::new();
    file.extend(ebml_element(0x1A45_DFA3, b"\x01\x00\x00\x00\x00\x00\x00\x04")); // EBML 头
    let mut segment = Vec::new();
    segment.extend(mk_info(12.5, 1_000_000_000)); // Duration=12.5 × 1s scale = 12.5s
    let mut video_payload = Vec::new();
    video_payload.extend(ebml_element(0xB0, &1920u64.to_be_bytes()));
    video_payload.extend(ebml_element(0xBA, &1080u64.to_be_bytes()));
    let track = ebml_element(0xE0, &video_payload);
    // Tracks(0x1654AE6B) > TrackEntry(0xAE) > Video
    let mut track_entry_inner = track.clone();
    let mut tracks = Vec::new();
    tracks.extend(ebml_element(0xAE, &track_entry_inner));
    let tracks_box = ebml_element(0x1654_AE6B, &tracks);
    segment.extend(tracks_box);
    // Segment 未知大小：size 全 1（单字节 0xFF）
    let mut seg = ebml_id(0x1853_8067);
    seg.push(0xFF);
    seg.extend(&segment);
    file.extend(&seg);

    let tmp = std::env::temp_dir().join("rn_mkv_test.mkv");
    std::fs::write(&tmp, &file).unwrap();
    let vals = renamer_meta::extract::extract(&tmp, false, &[MetaCategory::Video]);
    std::fs::remove_file(&tmp).ok();
    let get = |n: &str| {
        vals.iter().find(|(t, _)| t.name == n).map(|(_, v)| v.as_display_string())
    };
    assert_eq!(get("DurationSecs").as_deref(), Some("12.5"), "{vals:?}");
    assert_eq!(get("WidthAndHeight").as_deref(), Some("1920x1080"));
}

#[test]
fn hash_streaming_matches_known_vector() {
    // "abc" 的 SHA256 = ba7816bf...
    let tmp = std::env::temp_dir().join("rn_hash_test.bin");
    std::fs::write(&tmp, b"abc").unwrap();
    let vals = renamer_meta::extract::extract(&tmp, false, &[MetaCategory::Hash]);
    std::fs::remove_file(&tmp).ok();
    let sha = vals
        .iter()
        .find(|(t, _)| t.name == "SHA256")
        .map(|(_, v)| v.as_display_string())
        .unwrap();
    assert_eq!(
        sha,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let md5 = vals
        .iter()
        .find(|(t, _)| t.name == "MD5")
        .map(|(_, v)| v.as_display_string())
        .unwrap();
    assert_eq!(md5, "900150983cd24fb0d6963f7d28e17f72");
}
