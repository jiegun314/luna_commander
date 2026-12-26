use super::{MAX_DECODED_IMAGE_ALLOC_BYTES, PreviewContent};
use exif::{In, Tag, Value};
use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, DynamicImage, ImageFormat, ImageReader, Limits};
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

const MAX_ANIMATION_FRAMES: usize = 120;
const MAX_ANIMATION_DIMENSION: u32 = 1_024;

/// A single decoded frame of an animated GIF or WebP image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimationFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub delay_ms: u32,
}

/// Structured image format & EXIF metadata extracted for preview display.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImageMetadata {
    pub format: Option<String>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub exposure_time: Option<String>,
    pub f_number: Option<String>,
    pub iso: Option<String>,
    pub focal_length: Option<String>,
    pub date_taken: Option<String>,
    pub orientation: Option<u32>,
}

impl ImageMetadata {
    /// Returns formatted metadata tokens suitable for compact badge/strip display.
    pub fn summary_parts(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if let Some(fmt) = &self.format {
            parts.push(fmt.clone());
        }
        if let Some(cam) = &self.camera {
            parts.push(cam.clone());
        }
        if let Some(lens) = &self.lens {
            parts.push(lens.clone());
        }
        if let Some(focal) = &self.focal_length {
            parts.push(focal.clone());
        }
        if let Some(fnum) = &self.f_number {
            parts.push(fnum.clone());
        }
        if let Some(exp) = &self.exposure_time {
            parts.push(exp.clone());
        }
        if let Some(iso) = &self.iso {
            parts.push(iso.clone());
        }
        if let Some(dt) = &self.date_taken {
            parts.push(dt.clone());
        }
        parts
    }

    pub fn is_empty(&self) -> bool {
        self.format.is_none()
            && self.camera.is_none()
            && self.lens.is_none()
            && self.exposure_time.is_none()
            && self.f_number.is_none()
            && self.iso.is_none()
            && self.focal_length.is_none()
            && self.date_taken.is_none()
    }
}

/// Returns `true` if `path` has a supported image file extension for built-in preview.
pub fn is_supported_image_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        // Pure-Rust cross-platform decoded by `image` crate
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "ico"
            | "tga"
            | "ppm"
            | "pgm"
            | "pbm"
            | "pnm"
            | "hdr"
            // System-decoded formats (macOS native `sips`, Windows/Linux `magick` fallback)
            | "heic"
            | "heif"
            | "avif"
            | "tif"
            | "tiff"
            | "psd"
            | "dng"
            | "cr2"
            | "nef"
            | "arw"
    )
}

fn is_system_decoded_image_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "heic" | "heif" | "avif" | "tif" | "tiff" | "psd" | "dng" | "cr2" | "nef" | "arw"
    )
}

struct ImageStageTempDir(std::path::PathBuf);
impl ImageStageTempDir {
    fn create() -> std::io::Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "luna_img_stage_{}_{}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for ImageStageTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn decode_via_system_tool(
    path: &Path,
    max_dimension: u32,
) -> Result<(image::DynamicImage, bool), String> {
    let stage =
        ImageStageTempDir::create().map_err(|e| format!("无法创建图片解码临时目录: {e}"))?;
    let out_png = stage.path().join("decoded.png");
    let max_dim_str = max_dimension.clamp(256, 4_096).to_string();

    #[cfg(target_os = "macos")]
    {
        let sips = if Path::new("/usr/bin/sips").is_file() {
            "/usr/bin/sips"
        } else {
            "sips"
        };
        let output = std::process::Command::new(sips)
            .args(["-s", "format", "png", "-Z", &max_dim_str, "--out"])
            .arg(&out_png)
            .arg(path)
            .output()
            .map_err(|e| format!("无法调用系统 sips 解码图片: {e}"))?;
        if !output.status.success() || !out_png.is_file() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                format!("系统无法解码图片 '{}'", path.display())
            } else {
                format!("系统解码图片失败: {stderr}")
            });
        }
        let img = image::open(&out_png).map_err(|e| format!("读取解码结果失败: {e}"))?;
        Ok((img, true))
    }

    #[cfg(not(target_os = "macos"))]
    {
        let mut cmd = std::process::Command::new("magick");
        cmd.arg(path)
            .args([
                "-auto-orient",
                "-resize",
                &format!("{max_dim_str}x{max_dim_str}>"),
            ])
            .arg(&out_png);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let output = cmd.output().map_err(|_| {
            "当前系统未安装 HEIC/RAW 解码工具（可安装 ImageMagick 后内嵌预览，或使用系统默认程序打开）".to_string()
        })?;
        if !output.status.success() || !out_png.is_file() {
            return Err(format!(
                "无法解码图片 '{}'（可安装 ImageMagick 或使用系统默认程序打开）",
                path.display()
            ));
        }
        let img = image::open(&out_png).map_err(|e| format!("读取解码结果失败: {e}"))?;
        Ok((img, true))
    }
}

#[cfg(test)]
pub fn load_image_preview(
    path: &Path,
    file_size: u64,
    max_bytes: u64,
    max_dimension: u32,
) -> PreviewContent {
    load_image_preview_with_options(path, file_size, max_bytes, max_dimension, true, true)
}

/// Safely loads and decodes an image with configurable EXIF extraction and orientation handling.
pub fn load_image_preview_with_options(
    path: &Path,
    file_size: u64,
    max_bytes: u64,
    max_dimension: u32,
    auto_orient: bool,
    show_exif: bool,
) -> PreviewContent {
    if file_size > max_bytes {
        return PreviewContent::Error(format!(
            "Image file exceeds preview limit ({} bytes > {} bytes).",
            file_size, max_bytes
        ));
    }

    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            return PreviewContent::Error(format!("Cannot open image '{}': {e}", path.display()));
        }
    };

    let read_cap = max_bytes.saturating_add(1);
    let mut buf = Vec::with_capacity((file_size as usize).min(1024 * 1024));
    if let Err(e) = file.take(read_cap).read_to_end(&mut buf) {
        return PreviewContent::Error(format!("Read error on image '{}': {e}", path.display()));
    }
    if buf.len() as u64 > max_bytes {
        return PreviewContent::Error(format!(
            "Image file exceeds preview limit (> {} bytes).",
            max_bytes
        ));
    }

    let use_system_decoder = is_system_decoded_image_extension(path);
    let (decoded, already_oriented) = if use_system_decoder {
        match decode_via_system_tool(path, max_dimension) {
            Ok(pair) => pair,
            Err(msg) => return PreviewContent::Error(msg),
        }
    } else {
        let mut reader = match ImageReader::new(Cursor::new(&buf)).with_guessed_format() {
            Ok(r) => r,
            Err(e) => {
                return PreviewContent::Error(format!(
                    "Cannot detect image format '{}': {e}",
                    path.display()
                ));
            }
        };

        if reader.format().is_none()
            && let Ok(fmt) = ImageFormat::from_path(path)
        {
            reader.set_format(fmt);
        }

        let mut limits = Limits::default();
        limits.max_alloc = Some(MAX_DECODED_IMAGE_ALLOC_BYTES);
        reader.limits(limits);

        let img = match reader.decode() {
            Ok(img) => img,
            Err(e) => {
                return PreviewContent::Error(format!(
                    "Failed to decode image '{}': {e}",
                    path.display()
                ));
            }
        };
        (img, false)
    };

    let detected_format = if use_system_decoder {
        None
    } else {
        ImageReader::new(Cursor::new(&buf))
            .with_guessed_format()
            .ok()
            .and_then(|r| r.format())
    };
    let parsed_meta = if auto_orient || show_exif {
        let mut meta = extract_image_metadata(&buf, detected_format);
        if meta.is_none()
            && let Some(ext) = path.extension().and_then(|e| e.to_str())
        {
            meta = Some(ImageMetadata {
                format: Some(ext.to_ascii_uppercase()),
                ..Default::default()
            });
        }
        meta
    } else {
        None
    };

    let oriented = if auto_orient && !already_oriented {
        let orientation = parsed_meta.as_ref().and_then(|m| m.orientation);
        apply_exif_orientation(decoded, orientation)
    } else {
        decoded
    };

    let original_width = oriented.width();
    let original_height = oriented.height();
    if original_width == 0 || original_height == 0 {
        return PreviewContent::Error(format!("Image '{}' has zero dimensions.", path.display()));
    }

    let max_dim = max_dimension.max(1);
    let (rgba_img, static_scaled_down) = if original_width > max_dim || original_height > max_dim {
        (
            oriented
                .resize(max_dim, max_dim, FilterType::Triangle)
                .to_rgba8(),
            true,
        )
    } else {
        (oriented.to_rgba8(), false)
    };

    let frames = decode_animation_frames(&buf, detected_format, max_dim);
    let (width, height, scaled_down) = if let Some(first) = frames.first() {
        let anim_scaled = first.width != original_width || first.height != original_height;
        (first.width, first.height, static_scaled_down || anim_scaled)
    } else {
        (rgba_img.width(), rgba_img.height(), static_scaled_down)
    };

    let metadata = if show_exif {
        parsed_meta.filter(|m| !m.is_empty())
    } else {
        None
    };

    PreviewContent::Image {
        width,
        height,
        original_width,
        original_height,
        file_size,
        scaled_down,
        rgba: rgba_img.into_raw(),
        frames,
        metadata,
    }
}

fn decode_animation_frames(
    bytes: &[u8],
    format: Option<ImageFormat>,
    max_dimension: u32,
) -> Vec<AnimationFrame> {
    let raw_frames = match format {
        Some(ImageFormat::Gif) => {
            let Ok(decoder) = GifDecoder::new(Cursor::new(bytes)) else {
                return Vec::new();
            };
            decoder
                .into_frames()
                .take(MAX_ANIMATION_FRAMES)
                .collect::<Result<Vec<_>, _>>()
        }
        Some(ImageFormat::WebP) => {
            let Ok(decoder) = WebPDecoder::new(Cursor::new(bytes)) else {
                return Vec::new();
            };
            if !decoder.has_animation() {
                return Vec::new();
            }
            decoder
                .into_frames()
                .take(MAX_ANIMATION_FRAMES)
                .collect::<Result<Vec<_>, _>>()
        }
        _ => return Vec::new(),
    };

    let Ok(frames) = raw_frames else {
        return Vec::new();
    };
    if frames.len() <= 1 {
        return Vec::new();
    }

    let anim_cap = max_dimension.clamp(1, MAX_ANIMATION_DIMENSION);
    frames
        .into_iter()
        .map(|frame| {
            let (num, den) = frame.delay().numer_denom_ms();
            let raw_ms = (num as f32 / den.max(1) as f32).round() as u32;
            let delay_ms = if raw_ms < 20 { 100 } else { raw_ms };
            let buffer = frame.into_buffer();
            let (w, h) = (buffer.width(), buffer.height());
            let resized = if w > anim_cap || h > anim_cap {
                DynamicImage::ImageRgba8(buffer)
                    .resize(anim_cap, anim_cap, FilterType::Triangle)
                    .to_rgba8()
            } else {
                buffer
            };
            AnimationFrame {
                width: resized.width(),
                height: resized.height(),
                rgba: resized.into_raw(),
                delay_ms,
            }
        })
        .collect()
}

fn format_label(fmt: ImageFormat) -> String {
    match fmt {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Gif => "GIF",
        ImageFormat::WebP => "WebP",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Ico => "ICO",
        other => return format!("{other:?}").to_uppercase(),
    }
    .to_string()
}

fn extract_image_metadata(bytes: &[u8], format: Option<ImageFormat>) -> Option<ImageMetadata> {
    let mut meta = ImageMetadata {
        format: format.map(format_label),
        ..Default::default()
    };

    let Ok(exif_data) = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)) else {
        return Some(meta);
    };

    let make = get_exif_ascii(&exif_data, Tag::Make);
    let model = get_exif_ascii(&exif_data, Tag::Model);
    meta.camera = match (make, model) {
        (Some(mk), Some(md)) => {
            if md.to_lowercase().starts_with(&mk.to_lowercase()) {
                Some(md)
            } else {
                Some(format!("{mk} {md}"))
            }
        }
        (None, Some(md)) => Some(md),
        (Some(mk), None) => Some(mk),
        (None, None) => None,
    };

    meta.lens = get_exif_ascii(&exif_data, Tag::LensModel);
    meta.date_taken = get_exif_ascii(&exif_data, Tag::DateTimeOriginal)
        .or_else(|| get_exif_ascii(&exif_data, Tag::DateTime));
    meta.exposure_time = exif_data
        .get_field(Tag::ExposureTime, In::PRIMARY)
        .map(|f| f.display_value().with_unit(f).to_string());
    meta.f_number = exif_data
        .get_field(Tag::FNumber, In::PRIMARY)
        .map(|f| match f.value {
            Value::Rational(ref v) if !v.is_empty() && v[0].denom != 0 => {
                let val = v[0].num as f64 / v[0].denom as f64;
                if (val - val.round()).abs() < 0.05 {
                    format!("f/{:.0}", val)
                } else {
                    format!("f/{:.1}", val)
                }
            }
            _ => f.display_value().to_string(),
        });
    meta.iso = exif_data
        .get_field(Tag::PhotographicSensitivity, In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .map(|v| format!("ISO {v}"));
    meta.focal_length = exif_data
        .get_field(Tag::FocalLength, In::PRIMARY)
        .map(|f| match f.value {
            Value::Rational(ref v) if !v.is_empty() && v[0].denom != 0 => {
                let val = v[0].num as f64 / v[0].denom as f64;
                if (val - val.round()).abs() < 0.05 {
                    format!("{:.0}mm", val)
                } else {
                    format!("{:.1}mm", val)
                }
            }
            _ => f.display_value().with_unit(f).to_string(),
        });
    meta.orientation = exif_data
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|f| f.value.get_uint(0));

    Some(meta)
}

fn get_exif_ascii(exif_data: &exif::Exif, tag: Tag) -> Option<String> {
    let field = exif_data.get_field(tag, In::PRIMARY)?;
    let raw = match &field.value {
        Value::Ascii(vecs) => vecs
            .iter()
            .filter_map(|v| std::str::from_utf8(v).ok())
            .collect::<Vec<_>>()
            .join(" "),
        _ => field.display_value().to_string(),
    };
    let trimmed = raw.trim().trim_matches('\0').trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn apply_exif_orientation(img: DynamicImage, orientation: Option<u32>) -> DynamicImage {
    match orientation {
        Some(2) => img.fliph(),
        Some(3) => img.rotate180(),
        Some(4) => img.flipv(),
        Some(5) => img.rotate90().fliph(),
        Some(6) => img.rotate90(),
        Some(7) => img.rotate270().fliph(),
        Some(8) => img.rotate270(),
        _ => img,
    }
}
