/* 音频标签提取集成测试：用系统 wav 验证 lofty 读取路径畅通 */

use renamer_core::meta::MetaCategory;
use renamer_meta::extract::extract;
use std::path::Path;

#[test]
fn wav_duration_extracted() {
    let candidates = [
        r"C:\Windows\Media\dm\Windows Background.wav",
        r"C:\Windows\Media\Windows Notify.wav",
        r"C:\Windows\Media\chimes.wav",
    ];
    let found = candidates.iter().map(Path::new).find(|p| p.exists());
    let Some(p) = found else { return }; // 无样本则跳过
    let v = extract(p, false, &[MetaCategory::Audio]);
    assert!(
        v.iter().any(|(t, _)| t.name == "DurationSecs"),
        "wav 应能提取 DurationSecs，实际: {v:?}"
    );
}

#[test]
fn mp3_without_tags_does_not_panic() {
    // 伪 mp3：空文件不应 panic，返回空集
    let tmp = std::env::temp_dir().join("renamer_meta_test_fake.mp3");
    std::fs::write(&tmp, b"").unwrap();
    let v = extract(&tmp, false, &[MetaCategory::Audio]);
    assert!(v.is_empty());
    std::fs::remove_file(&tmp).ok();
}
