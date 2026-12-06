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
fn is_video_ext(path: &Path) -> (bool, bool, bool) {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mp4_like = matches!(ext.as_str(), "mp4" | "mov" | "m4v" | "m4a");
    let avi_like = ext == "avi";
    let mkv_like = ext == "mkv" || ext == "webm";
    (mp4_like, avi_like, mkv_like)
}

pub fn extract(path: &Path, _is_dir: bool, requested: &[MetaCategory]) -> MetaValues {
    let mut values = MetaValues::new();
    // 视频扩展名自动识别：请求 Video/Avi 时按扩展名分流
    let (mp4_like, avi_like, mkv_like) = is_video_ext(path);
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
                } else if mkv_like {
                    crate::mkv::extract_mkv(path, &mut values);
                }
            }
            MetaCategory::Avi => {
                if avi_like {
                    crate::video::extract_avi(path, &mut values);
                }
            }
            MetaCategory::Torrent => crate::torrent::extract_torrent(path, &mut values),
            MetaCategory::Html => crate::html::extract_html(path, &mut values),
            MetaCategory::Document => {
                if crate::document::is_office_doc(path) {
                    crate::document::extract_document(path, &mut values);
                }
            }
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
    // 流式计算（8KB 块）：大文件（视频等）不整读内存
    let Ok(file) = std::fs::File::open(path) else { return };
    let mut reader = std::io::BufReader::with_capacity(8 * 1024, file);
    let mut sha256 = Sha256::default();
    let mut md5 = Md5::default();
    let mut sha1 = Sha1::default();
    let mut crc = crc32fast::Hasher::new();
    let mut buf = vec![0u8; 8 * 1024];
    loop {
        use std::io::Read;
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => return,
        };
        sha256.update(&buf[..n]);
        md5.update(&buf[..n]);
        sha1.update(&buf[..n]);
        crc.update(&buf[..n]);
    }
    values.push((
        MetaTag { category: MetaCategory::Hash, name: "SHA256".into() },
        MetaValue::Text(sha256.finalize().iter().map(|b| format!("{b:02x}")).collect()),
    ));
    values.push((
        MetaTag { category: MetaCategory::Hash, name: "MD5".into() },
        MetaValue::Text(md5.finalize().iter().map(|b| format!("{b:02x}")).collect()),
    ));
    values.push((
        MetaTag { category: MetaCategory::Hash, name: "CRC32".into() },
        MetaValue::Text(format!("{:08X}", crc.finalize())),
    ));
    values.push((
        MetaTag { category: MetaCategory::Hash, name: "SHA1".into() },
        MetaValue::Text(sha1.finalize().iter().map(|b| format!("{b:02x}")).collect()),
    ));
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
            // 文本类标签
            for (field_name, tag_enum) in [
                ("DateTimeOriginal", exif::Tag::DateTimeOriginal),
                ("Model", exif::Tag::Model),
                ("Make", exif::Tag::Make),
                ("LensModel", exif::Tag::LensModel),
                ("Software", exif::Tag::Software),
                ("Artist", exif::Tag::Artist),
            ] {
                if let Some(tag) = exifdata.get_field(tag_enum, exif::In::PRIMARY) {
                    let s = tag.display_value().to_string();
                    if !s.is_empty() {
                        values.push((
                            MetaTag { category: MetaCategory::Exif, name: field_name.into() },
                            MetaValue::Text(s),
                        ));
                    }
                }
            }
            // 数值类标签（ISO/光圈/快门/焦距/曝光补偿/测距）
            let num_field = |tag_enum: exif::Tag| -> Option<String> {
                exifdata
                    .get_field(tag_enum, exif::In::PRIMARY)
                    .map(|f| f.display_value().to_string())
                    .filter(|s| !s.is_empty())
            };
            for (name, tag) in [
                ("ISO", exif::Tag::ISOSpeed),
                ("FNumber", exif::Tag::FNumber),
                ("ExposureTime", exif::Tag::ExposureTime),
                ("FocalLength", exif::Tag::FocalLength),
                ("FocalLength35mm", exif::Tag::FocalLengthIn35mmFilm),
                ("ExposureBias", exif::Tag::ExposureBiasValue),
                ("MaxAperture", exif::Tag::MaxApertureValue),
                ("SubjectDistance", exif::Tag::SubjectDistance),
                ("MeteringMode", exif::Tag::MeteringMode),
                ("Flash", exif::Tag::Flash),
                ("WhiteBalance", exif::Tag::WhiteBalance),
                ("Orientation", exif::Tag::Orientation),
            ] {
                if let Some(s) = num_field(tag) {
                    values.push((
                        MetaTag { category: MetaCategory::Exif, name: name.into() },
                        MetaValue::Text(s),
                    ));
                }
            }
            // GPS（度分秒 → 十进制度）
            if let Some(lat) = gps_coord(&exifdata, exif::Tag::GPSLatitude, exif::Tag::GPSLatitudeRef) {
                values.push((
                    MetaTag { category: MetaCategory::Exif, name: "GPSLatitude".into() },
                    MetaValue::Number(lat),
                ));
            }
            if let Some(lon) = gps_coord(&exifdata, exif::Tag::GPSLongitude, exif::Tag::GPSLongitudeRef) {
                values.push((
                    MetaTag { category: MetaCategory::Exif, name: "GPSLongitude".into() },
                    MetaValue::Number(lon),
                ));
            }
            if let Some(alt) = exifdata
                .get_field(exif::Tag::GPSAltitude, exif::In::PRIMARY)
                .and_then(|f| match &f.value {
                    exif::Value::Rational(r) => r.first().copied(),
                    _ => None,
                })
            {
                values.push((
                    MetaTag { category: MetaCategory::Exif, name: "GPSAltitude".into() },
                    MetaValue::Number(alt.to_f64()),
                ));
            }
        }
    }
}

/// GPS 坐标：3 个 rational（度/分/秒）+ 参考方向 → 十进制度（带符号）
fn gps_coord(
    exifdata: &exif::Exif,
    coord_tag: exif::Tag,
    ref_tag: exif::Tag,
) -> Option<f64> {
    let field = exifdata.get_field(coord_tag, exif::In::PRIMARY)?;
    let rat = match &field.value {
        exif::Value::Rational(r) if r.len() >= 3 => r,
        _ => return None,
    };
    let deg = rat[0].to_f64();
    let min = rat[1].to_f64();
    let sec = rat[2].to_f64();
    let mut v = deg + min / 60.0 + sec / 3600.0;
    // 参考方向：S/W 取负
    if let Some(rf) = exifdata.get_field(ref_tag, exif::In::PRIMARY) {
        let s = rf.display_value().to_string();
        if s.contains('S') || s.contains('W') {
            v = -v;
        }
    }
    Some(v)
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
