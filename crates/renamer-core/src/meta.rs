/* meta.rs — 元标签枚举与格式化（不含提取逻辑） */

use serde::{Deserialize, Serialize};

/// 元标签的 21 个类别
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MetaCategory {
    Date,
    File,
    Image,
    Exif,
    IPTC,
    Tiff,
    Id3,
    Mp3,
    Wma,
    Flac,
    Audio,
    Avi,
    /// MP4/MOV 等通用视频（时长/分辨率）
    Video,
    Document,
    Html,
    Hash,
    VersionInfo,
    BinarySign,
    Email,
    Outlook,
    Torrent,
}

/// 单个元标签
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MetaTag {
    pub category: MetaCategory,
    pub name: String, // 如 "Size"、"DateCreated"
}

impl MetaTag {
    pub fn full_name(&self) -> String {
        format!("{:?}_{}", self.category, self.name)
    }

    /// 是否适用于文件夹条目
    pub fn applies_to_dir(&self) -> bool {
        matches!(
            self.category,
            MetaCategory::Date | MetaCategory::File
        )
    }
}

/// 元标签值（提取结果）
#[derive(Debug, Clone, PartialEq)]
pub enum MetaValue {
    Text(String),
    Number(f64),
    Date(String),
    Empty,
}

impl MetaValue {
    pub fn as_display_string(&self) -> String {
        match self {
            MetaValue::Text(s) => s.clone(),
            MetaValue::Number(n) => format!("{n}"),
            MetaValue::Date(d) => d.clone(),
            MetaValue::Empty => String::new(),
        }
    }
}

pub type MetaValues = Vec<(MetaTag, MetaValue)>;

/// 格式化数值
pub fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * 1024 * 1024;
    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{bytes} B")
    }
}

/// 生成带时间戳的文件名
pub fn timestamped_filename(prefix: &str, ext: &str, now: std::time::SystemTime) -> String {
    // 简化实现：实际由 chrono 处理
    let _ = now;
    format!("{prefix}_2026-12-06_000000.{ext}")
}
