use image::imageops::FilterType;
use image::{ImageFormat, ImageReader, Limits};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

pub const DEFAULT_PREVIEW_MAX_BYTES: usize = 256 * 1024;
pub const DEFAULT_PREVIEW_MAX_LINES: usize = 2_000;
pub const DEFAULT_IMAGE_MAX_BYTES: u64 = 25 * 1024 * 1024;
pub const DEFAULT_IMAGE_MAX_DIMENSION: u32 = 2_048;
const MAX_DECODED_IMAGE_ALLOC_BYTES: u64 = 128 * 1024 * 1024;
const BINARY_SAMPLE_BYTES: usize = 8 * 1024;
const HEX_DUMP_BYTES: usize = 256;

/// Returns `true` if `path` has a supported image file extension for built-in preview.
pub fn is_supported_image_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico"
    )
}

/// Structured result of loading a file/directory preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewContent {
    Empty,
    Directory {
        name: String,
        total_entries: Option<usize>,
    },
    Text {
        lines: Vec<String>,
        truncated: bool,
        total_bytes: u64,
        line_count: usize,
    },
    Image {
        width: u32,
        height: u32,
        original_width: u32,
        original_height: u32,
        file_size: u64,
        scaled_down: bool,
        rgba: Vec<u8>,
    },
    Binary {
        file_size: u64,
        header_hex_dump: String,
    },
    Error(String),
}

/// Safely loads a bounded preview of `path` without ever reading an entire large file.
pub fn load_preview(path: &Path, max_bytes: usize, max_lines: usize) -> PreviewContent {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            return PreviewContent::Error(format!("Cannot preview '{}': {e}", path.display()));
        }
    };

    if meta.is_dir() {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let total_entries = std::fs::read_dir(path).ok().map(|rd| rd.count());
        return PreviewContent::Directory {
            name,
            total_entries,
        };
    }

    if is_supported_image_extension(path) {
        return load_image_preview(
            path,
            meta.len(),
            DEFAULT_IMAGE_MAX_BYTES,
            DEFAULT_IMAGE_MAX_DIMENSION,
        );
    }

    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            return PreviewContent::Error(format!("Cannot open '{}': {e}", path.display()));
        }
    };

    let total_bytes = meta.len();
    let read_cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity(max_bytes.min(64 * 1024));
    if let Err(e) = file.take(read_cap).read_to_end(&mut buf) {
        return PreviewContent::Error(format!("Read error on '{}': {e}", path.display()));
    }

    let truncated_by_bytes = buf.len() > max_bytes || total_bytes > max_bytes as u64;
    if buf.len() > max_bytes {
        buf.truncate(max_bytes);
    }

    if is_likely_binary(&buf[..buf.len().min(BINARY_SAMPLE_BYTES)]) {
        let hex = format_hex_dump(&buf[..buf.len().min(HEX_DUMP_BYTES)]);
        return PreviewContent::Binary {
            file_size: total_bytes,
            header_hex_dump: hex,
        };
    }

    let normalized = String::from_utf8_lossy(&buf).replace("\r\n", "\n");
    let mut lines = Vec::new();
    let mut truncated_by_lines = false;
    for (idx, line) in normalized.split('\n').enumerate() {
        if idx >= max_lines {
            truncated_by_lines = true;
            break;
        }
        lines.push(line.to_string());
    }

    let line_count = lines.len();
    PreviewContent::Text {
        lines,
        truncated: truncated_by_bytes || truncated_by_lines,
        total_bytes,
        line_count,
    }
}

/// Safely loads and decodes an image within `max_bytes` and `max_dimension` bounds.
pub fn load_image_preview(
    path: &Path,
    file_size: u64,
    max_bytes: u64,
    max_dimension: u32,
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

    let decoded = match reader.decode() {
        Ok(img) => img,
        Err(e) => {
            return PreviewContent::Error(format!(
                "Failed to decode image '{}': {e}",
                path.display()
            ));
        }
    };

    let original_width = decoded.width();
    let original_height = decoded.height();
    if original_width == 0 || original_height == 0 {
        return PreviewContent::Error(format!("Image '{}' has zero dimensions.", path.display()));
    }

    let max_dim = max_dimension.max(1);
    let (rgba_img, scaled_down) = if original_width > max_dim || original_height > max_dim {
        (decoded.resize(max_dim, max_dim, FilterType::Triangle).to_rgba8(), true)
    } else {
        (decoded.to_rgba8(), false)
    };

    PreviewContent::Image {
        width: rgba_img.width(),
        height: rgba_img.height(),
        original_width,
        original_height,
        file_size,
        scaled_down,
        rgba: rgba_img.into_raw(),
    }
}

fn is_likely_binary(sample: &[u8]) -> bool {
    if sample.is_empty() {
        return false;
    }
    if sample.contains(&0x00) {
        return true;
    }

    let control_count = sample
        .iter()
        .filter(|&&b| (b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t' | 0x0C)) || b == 0x7F)
        .count();
    if control_count * 100 > sample.len() * 5 {
        return true;
    }

    let lossy = String::from_utf8_lossy(sample);
    let total_chars = lossy.chars().count().max(1);
    let replacement_count = lossy.chars().filter(|&c| c == '\u{FFFD}').count();
    replacement_count * 100 > total_chars * 15
}

fn format_hex_dump(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (offset, chunk) in bytes.chunks(16).enumerate() {
        let _ = write!(out, "{:04x}: ", offset * 16);
        for (i, b) in chunk.iter().enumerate() {
            if i == 8 {
                out.push(' ');
            }
            let _ = write!(out, "{b:02x} ");
        }
        for i in chunk.len()..16 {
            if i == 8 {
                out.push(' ');
            }
            out.push_str("   ");
        }
        out.push(' ');
        for &b in chunk {
            let ch = if b.is_ascii_graphic() || b == b' ' {
                b as char
            } else {
                '.'
            };
            out.push(ch);
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn loads_utf8_cjk_multiline_text() {
        let dir = TempDir::new().expect("tempdir");
        let file = dir.path().join("notes.txt");
        fs::write(&file, "第一行：你好\r\n第二行：世界\n第三行").unwrap();

        match load_preview(&file, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Text {
                lines,
                truncated,
                line_count,
                ..
            } => {
                assert!(!truncated);
                assert_eq!(line_count, 3);
                assert_eq!(lines, vec!["第一行：你好", "第二行：世界", "第三行"]);
            }
            other => panic!("expected Text preview, got {other:?}"),
        }
    }

    #[test]
    fn large_text_file_is_truncated_at_max_bytes() {
        let dir = TempDir::new().expect("tempdir");
        let file = dir.path().join("big.log");
        let one_mb = vec![b'a'; 1024 * 1024];
        fs::write(&file, &one_mb).unwrap();

        match load_preview(&file, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Text {
                lines,
                truncated,
                total_bytes,
                ..
            } => {
                assert!(truncated);
                assert_eq!(total_bytes, 1024 * 1024);
                let total_chars: usize = lines.iter().map(|l| l.len()).sum();
                assert_eq!(total_chars, DEFAULT_PREVIEW_MAX_BYTES);
            }
            other => panic!("expected truncated Text preview, got {other:?}"),
        }
    }

    #[test]
    fn binary_file_with_nul_bytes_is_detected() {
        let dir = TempDir::new().expect("tempdir");
        let file = dir.path().join("data.bin");
        fs::write(&file, b"PNG\x00\x01\x02\x03\x00payload").unwrap();

        match load_preview(&file, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Binary {
                file_size,
                header_hex_dump,
            } => {
                assert_eq!(file_size, 15);
                assert!(header_hex_dump.contains("0000:"));
                assert!(header_hex_dump.contains("PNG"));
            }
            other => panic!("expected Binary preview, got {other:?}"),
        }
    }

    #[test]
    fn nonexistent_path_returns_structured_error() {
        let dir = TempDir::new().expect("tempdir");
        let missing = dir.path().join("does_not_exist.txt");

        match load_preview(&missing, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Error(msg) => {
                assert!(msg.contains("Cannot preview"));
            }
            other => panic!("expected Error preview, got {other:?}"),
        }
    }

    #[test]
    fn supported_image_extensions_are_detected_case_insensitively() {
        for name in [
            "a.png", "b.JPG", "c.jpeg", "d.Gif", "e.webp", "f.bmp", "g.ico",
        ] {
            assert!(
                is_supported_image_extension(Path::new(name)),
                "expected {name} to be supported"
            );
        }
        for name in ["readme.md", "archive.zip", "noext", "video.mp4"] {
            assert!(
                !is_supported_image_extension(Path::new(name)),
                "expected {name} not to be supported"
            );
        }
    }

    #[test]
    fn valid_temp_png_and_bmp_decode_and_scale_down_when_oversized() {
        let dir = TempDir::new().expect("tempdir");

        let png_path = dir.path().join("sample.png");
        let img = image::RgbaImage::from_pixel(32, 20, image::Rgba([10, 120, 220, 255]));
        img.save(&png_path).expect("save temp png");

        match load_preview(&png_path, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Image {
                width,
                height,
                original_width,
                original_height,
                scaled_down,
                rgba,
                ..
            } => {
                assert_eq!((width, height), (32, 20));
                assert_eq!((original_width, original_height), (32, 20));
                assert!(!scaled_down);
                assert_eq!(rgba.len(), 32 * 20 * 4);
            }
            other => panic!("expected Image preview, got {other:?}"),
        }

        let bmp_path = dir.path().join("large.bmp");
        let big = image::RgbaImage::from_pixel(40, 20, image::Rgba([255, 0, 0, 255]));
        big.save(&bmp_path).expect("save temp bmp");
        let meta_len = fs::metadata(&bmp_path).unwrap().len();
        match load_image_preview(&bmp_path, meta_len, DEFAULT_IMAGE_MAX_BYTES, 16) {
            PreviewContent::Image {
                width,
                height,
                original_width,
                original_height,
                scaled_down,
                ..
            } => {
                assert_eq!((original_width, original_height), (40, 20));
                assert!(scaled_down);
                assert!(width <= 16 && height <= 16);
            }
            other => panic!("expected scaled Image preview, got {other:?}"),
        }
    }

    #[test]
    fn corrupt_or_oversized_image_returns_structured_error_without_panic() {
        let dir = TempDir::new().expect("tempdir");

        let corrupt = dir.path().join("broken.png");
        fs::write(&corrupt, b"not-a-valid-png-payload").unwrap();
        match load_preview(&corrupt, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Error(msg) => {
                assert!(msg.contains("Failed to decode image"));
            }
            other => panic!("expected Error for corrupt image, got {other:?}"),
        }

        let valid = dir.path().join("small.png");
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 255, 0, 255]));
        img.save(&valid).expect("save small png");
        let file_len = fs::metadata(&valid).unwrap().len();
        match load_image_preview(&valid, file_len, 16, DEFAULT_IMAGE_MAX_DIMENSION) {
            PreviewContent::Error(msg) => {
                assert!(msg.contains("exceeds preview limit"));
            }
            other => panic!("expected Error for oversized image, got {other:?}"),
        }
    }
}
