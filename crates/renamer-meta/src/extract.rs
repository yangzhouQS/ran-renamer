/* extract.rs — 元标签提取实现
 *
 * 支持：Date / File / Hash / Image / Exif / Audio / Video / Avi / Torrent / Html / VersionInfo
 */

use md5::Md5;
use lofty::prelude::*;
use renamer_core::meta::{MetaCategory, MetaTag, MetaValue, MetaValues};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::path::Path;

/// 视频类扩展名（Video 与 Avi 类别的自动识别依据）
fn is_video_ext(path: &Path) -> (bool, bool) {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mp4_like = matches!(ext.as_str(), "mp4" | "mov" | "m4v" | "m4a");
    let avi_like = ext == "avi";
    (mp4_like, avi_like)
}

pub fn extract(path: &Path, _is_dir: bool, requested: &[MetaCategory]) -> MetaValues {
    let mut values = MetaValues::new();
    // 视频扩展名自动识别：请求 Video/Avi 时按扩展名分流
    let (mp4_like, avi_like) = is_video_ext(path);
    for cat in requested {
        match cat {
            MetaCategory::Date => extract_date(path, &mut values),
            MetaCategory::File => extract_file(path, &mut values),
            MetaCategory::Hash => extract_hash(path, &mut values),
            MetaCategory::Image => extract_image(path, &mut values),
            MetaCategory::Exif => extract_exif(path, &mut values),
            MetaCategory::Audio => extract_audio(path, &mut values),
            MetaCategory::Video => {
                if mp4_like {
                    crate::video::extract_video(path, &mut values);
                }
            }
            MetaCategory::Avi => {
                if avi_like {
                    crate::video::extract_avi(path, &mut values);
                }
            }
            MetaCategory::Torrent => crate::torrent::extract_torrent(path, &mut values),
            MetaCategory::Html => crate::html::extract_html(path, &mut values),
            _ => {}
        }
    }
    values
}

fn extract_date(path: &Path, values: &mut MetaValues) {
    if let Ok(meta) = std::fs::metadata(path) {
        if let Ok(modified) = meta.modified() {
            let dt = chrono::DateTime::<chrono::Local>::from(modified);
            values.push((
                MetaTag { category: MetaCategory::Date, name: "DateModified".into() },
                MetaValue::Date(dt.format("%Y-%m-%d %H:%M:%S").to_string()),
            ));
        }
        if let Ok(created) = meta.created() {
            let dt = chrono::DateTime::<chrono::Local>::from(created);
            values.push((
                MetaTag { category: MetaCategory::Date, name: "DateCreated".into() },
                MetaValue::Date(dt.format("%Y-%m-%d %H:%M:%S").to_string()),
            ));
        }
    }
}

fn extract_file(path: &Path, values: &mut MetaValues) {
    if let Some(name) = path.file_name() {
        values.push((
            MetaTag { category: MetaCategory::File, name: "FileName".into() },
            MetaValue::Text(name.to_string_lossy().into_owned()),
        ));
    }
    if let Ok(meta) = std::fs::metadata(path) {
        values.push((
            MetaTag { category: MetaCategory::File, name: "Size".into() },
            MetaValue::Number(meta.len() as f64),
        ));
    }
}

fn extract_hash(path: &Path, values: &mut MetaValues) {
    if let Ok(data) = std::fs::read(path) {
        let sha256: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        values.push((
            MetaTag { category: MetaCategory::Hash, name: "SHA256".into() },
            MetaValue::Text(sha256),
        ));
        let md5: String = Md5::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        values.push((
            MetaTag { category: MetaCategory::Hash, name: "MD5".into() },
            MetaValue::Text(md5),
        ));
        let crc = crc32fast::hash(&data);
        values.push((
            MetaTag { category: MetaCategory::Hash, name: "CRC32".into() },
            MetaValue::Text(format!("{crc:08X}")),
        ));
        let sha1: String = Sha1::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        values.push((
            MetaTag { category: MetaCategory::Hash, name: "SHA1".into() },
            MetaValue::Text(sha1),
        ));
    }
}

fn extract_image(path: &Path, values: &mut MetaValues) {
    if let Ok((width, height)) = image::image_dimensions(path) {
        values.push((
            MetaTag { category: MetaCategory::Image, name: "Width".into() },
            MetaValue::Number(width as f64),
        ));
        values.push((
            MetaTag { category: MetaCategory::Image, name: "Height".into() },
            MetaValue::Number(height as f64),
        ));
        values.push((
            MetaTag { category: MetaCategory::Image, name: "WidthAndHeight".into() },
            MetaValue::Text(format!("{width}x{height}")),
        ));
    }
}

fn extract_exif(path: &Path, values: &mut MetaValues) {
    if let Ok(file) = std::fs::File::open(path) {
        let mut bufreader = std::io::BufReader::new(&file);
        if let Ok(exifdata) = exif::Reader::new().read_from_container(&mut bufreader) {
            for field_name in ["DateTimeOriginal", "Model", "Make"] {
                let tag_enum = match field_name {
                    "DateTimeOriginal" => exif::Tag::DateTimeOriginal,
                    "Model" => exif::Tag::Model,
                    "Make" => exif::Tag::Make,
                    _ => continue,
                };
                if let Some(tag) = exifdata.get_field(tag_enum, exif::In::PRIMARY) {
                    values.push((
                        MetaTag { category: MetaCategory::Exif, name: field_name.into() },
                        MetaValue::Text(tag.display_value().to_string()),
                    ));
                }
            }
        }
    }
}

fn extract_audio(path: &Path, values: &mut MetaValues) {
    if let Ok(tagged) = lofty::read_from_path(path) {
        // 提取属性
        let props = tagged.properties();
        values.push((
            MetaTag { category: MetaCategory::Audio, name: "DurationSecs".into() },
            MetaValue::Number(props.duration().as_secs_f64()),
        ));

        // 提取标签
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            use lofty::tag::Accessor;
            for (key, name) in [
                (&lofty::tag::ItemKey::TrackTitle, "Title"),
                (&lofty::tag::ItemKey::TrackArtist, "Artist"),
                (&lofty::tag::ItemKey::AlbumTitle, "Album"),
                (&lofty::tag::ItemKey::Year, "Year"),
                (&lofty::tag::ItemKey::Genre, "Genre"),
                (&lofty::tag::ItemKey::TrackNumber, "TrackNo"),
            ] {
                if let Some(v) = tag.get_string(*key) {
                    values.push((
                        MetaTag { category: MetaCategory::Audio, name: name.into() },
                        MetaValue::Text(v.to_string()),
                    ));
                }
            }
        }
    }
}

pub fn get_value<'a>(
    values: &'a MetaValues,
    category: &MetaCategory,
    name: &str,
) -> Option<&'a MetaValue> {
    values
        .iter()
        .find(|(tag, _)| tag.category == *category && tag.name == name)
        .map(|(_, v)| v)
}
