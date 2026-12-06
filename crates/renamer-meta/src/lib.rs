/* renamer-meta — 元标签提取（EXIF / 图像 / 哈希 / 音频 / 视频 / Torrent / Html / 版本信息） */

pub mod extract;
pub mod video;
pub mod torrent;
pub mod html;
pub mod document;
pub mod mkv;

pub use extract::*;
