pub mod audio;
pub mod image;
pub mod markdown;
pub mod pdf;
pub mod video;

pub use audio::{
    AudioCover, AudioMetadata, format_duration, format_duration_ms, is_supported_audio_extension,
    load_audio_preview_with_options,
};
pub use image::{
    AnimationFrame, ImageMetadata, is_supported_image_extension, load_image_preview_with_options,
};
pub use markdown::{is_supported_markdown_extension, load_markdown_preview};
pub use pdf::{is_supported_pdf_extension, load_pdf_preview};
pub use video::{
    DEFAULT_VIDEO_PREVIEW_MAX_WIDTH, VideoFrameSlot, VideoMetadata, VideoPlaybackParams,
    VideoPoster, is_video_file, load_video_preview_with_options, load_video_thumbnail,
    probe_ffmpeg_status, run_video_stream,
};

use crate::state::persist::PreviewSettings;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

#[cfg(test)]
pub const DEFAULT_PREVIEW_MAX_BYTES: usize = 256 * 1024;
#[cfg(test)]
pub const DEFAULT_PREVIEW_MAX_LINES: usize = 2_000;
#[cfg(test)]
pub const DEFAULT_IMAGE_MAX_BYTES: u64 = 25 * 1024 * 1024;
#[cfg(test)]
pub const DEFAULT_IMAGE_MAX_DIMENSION: u32 = 2_048;
pub(crate) const MAX_DECODED_IMAGE_ALLOC_BYTES: u64 = 128 * 1024 * 1024;
pub(crate) const BINARY_SAMPLE_BYTES: usize = 8 * 1024;
pub(crate) const HEX_DUMP_BYTES: usize = 256;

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
    Markdown {
        raw: String,
        lines: Vec<String>,
        truncated: bool,
        total_bytes: u64,
        line_count: usize,
        base_dir: Option<PathBuf>,
    },
    Image {
        width: u32,
        height: u32,
        original_width: u32,
        original_height: u32,
        file_size: u64,
        scaled_down: bool,
        rgba: Vec<u8>,
        frames: Vec<AnimationFrame>,
        metadata: Option<ImageMetadata>,
    },
    Audio {
        file_size: u64,
        metadata: AudioMetadata,
        cover: Option<AudioCover>,
    },
    Video {
        file_size: u64,
        ffmpeg_available: bool,
        metadata: VideoMetadata,
        poster: Option<VideoPoster>,
        note: Option<String>,
    },
    Pdf {
        file_size: u64,
        page: usize,
        page_count: usize,
        width: u32,
        height: u32,
        page_width_pt: u32,
        page_height_pt: u32,
        rgba: Vec<u8>,
        note: Option<String>,
    },
    Archive {
        archive_path: PathBuf,
        inner_dir: String,
        file_size: u64,
        entries: Vec<crate::io::DirEntryInfo>,
    },
    Binary {
        file_size: u64,
        header_hex_dump: String,
    },
    Error(String),
}

/// Safely loads a bounded preview of `path` using default module settings.
#[cfg(test)]
pub fn load_preview(path: &Path, max_bytes: usize, max_lines: usize) -> PreviewContent {
    load_preview_impl(path, max_bytes, max_lines, &PreviewSettings::default())
}

/// Safely loads one directory level inside a `.zip` / `.tar.gz` / `.tgz` archive for preview.
pub fn load_archive_preview_dir(path: &Path, inner_dir: &str, file_size: u64) -> PreviewContent {
    match crate::io::archive::read_archive_dir(path, inner_dir) {
        Ok(entries) => PreviewContent::Archive {
            archive_path: path.to_path_buf(),
            inner_dir: inner_dir.to_string(),
            file_size,
            entries,
        },
        Err(err) => PreviewContent::Error(err),
    }
}

/// Safely loads a bounded preview of `path` honoring user-configured `PreviewSettings`.
pub fn load_preview_with_settings(path: &Path, settings: &PreviewSettings) -> PreviewContent {
    load_preview_impl(
        path,
        settings.text_max_bytes(),
        settings.text_max_lines.clamp(200, 10_000) as usize,
        settings,
    )
}

fn load_preview_impl(
    path: &Path,
    max_bytes: usize,
    max_lines: usize,
    settings: &PreviewSettings,
) -> PreviewContent {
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

    if settings.image_enabled && is_supported_image_extension(path) {
        return load_image_preview_with_options(
            path,
            meta.len(),
            settings.image_max_bytes(),
            settings.image_max_dimension.clamp(512, 4_096),
            settings.image_exif_auto_orient,
            settings.image_show_exif,
        );
    }

    if settings.audio_enabled && is_supported_audio_extension(path) {
        return load_audio_preview_with_options(
            path,
            meta.len(),
            settings.audio_show_cover,
            settings.audio_cover_max_dimension.clamp(128, 1_024),
        );
    }

    if settings.video_enabled && is_video_file(path) {
        return load_video_preview_with_options(
            path,
            meta.len(),
            settings.video_extract_poster,
            settings.video_max_dimension.clamp(320, 1_280),
            &settings.ffmpeg_custom_dir,
        );
    }

    if settings.pdf_enabled && is_supported_pdf_extension(path) {
        return load_pdf_preview(
            path,
            meta.len(),
            1,
            settings.pdf_max_dimension.clamp(512, 2_048),
        );
    }

    if settings.archive_enabled && crate::io::archive::is_supported_archive(path) {
        return load_archive_preview_dir(path, "", meta.len());
    }

    if settings.markdown_enabled && is_supported_markdown_extension(path) {
        return load_markdown_preview(path, meta.len(), max_bytes, max_lines);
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
        truncate_utf8_boundary(&mut buf, max_bytes);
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

/// Truncates `buf` to at most `max_bytes` without slicing through the middle of a multi-byte UTF-8 scalar.
pub(crate) fn truncate_utf8_boundary(buf: &mut Vec<u8>, max_bytes: usize) {
    if buf.len() <= max_bytes {
        return;
    }
    buf.truncate(max_bytes);
    let len = buf.len();
    let mut lead_idx = len;
    for back in 1..=len.min(4) {
        let idx = len - back;
        let b = buf[idx];
        if (b & 0b1100_0000) != 0b1000_0000 {
            lead_idx = idx;
            break;
        }
    }
    if lead_idx < len {
        let expected_char_len = match buf[lead_idx] {
            0x00..=0x7F => 1,
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => 1,
        };
        if len - lead_idx < expected_char_len {
            buf.truncate(lead_idx);
        }
    }
}

pub(crate) fn is_likely_binary(sample: &[u8]) -> bool {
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

pub(crate) fn format_hex_dump(bytes: &[u8]) -> String {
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
    use super::image::load_image_preview;
    use super::video::is_unambiguous_video_extension;
    use ::image::ImageEncoder;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn loads_utf8_cjk_multiline_text_and_truncates_cleanly_on_char_boundary() {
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

        // Truncating at 5 bytes into "你好世界" (each char is 3 bytes) should keep "你" (3 bytes) without U+FFFD.
        let cjk_file = dir.path().join("cut.txt");
        fs::write(&cjk_file, "你好世界").unwrap();
        match load_preview(&cjk_file, 5, 100) {
            PreviewContent::Text {
                lines, truncated, ..
            } => {
                assert!(truncated);
                assert_eq!(lines, vec!["你"]);
            }
            other => panic!("expected Text preview, got {other:?}"),
        }
    }

    #[test]
    fn loads_markdown_preview_and_respects_module_toggle() {
        let dir = TempDir::new().expect("tempdir");
        let file = dir.path().join("README.md");
        fs::write(&file, "# 标题\r\n\r\n- 项目一\n- 项目二").unwrap();

        match load_preview(&file, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Markdown {
                raw,
                lines,
                truncated,
                line_count,
                base_dir,
                ..
            } => {
                assert!(!truncated);
                assert_eq!(line_count, 4);
                assert_eq!(lines, vec!["# 标题", "", "- 项目一", "- 项目二"]);
                assert_eq!(raw, "# 标题\n\n- 项目一\n- 项目二");
                assert_eq!(base_dir.as_deref(), Some(dir.path()));
            }
            other => panic!("expected Markdown preview, got {other:?}"),
        }

        // Disabling markdown_enabled falls back to plain Text preview.
        let disabled = PreviewSettings {
            markdown_enabled: false,
            ..Default::default()
        };
        assert!(matches!(
            load_preview_with_settings(&file, &disabled),
            PreviewContent::Text { .. }
        ));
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
    fn supported_image_and_markdown_extensions_are_detected_case_insensitively() {
        for name in [
            "a.png", "b.JPG", "c.jpeg", "d.Gif", "e.webp", "f.bmp", "g.ico",
        ] {
            assert!(
                is_supported_image_extension(Path::new(name)),
                "expected {name} to be supported"
            );
        }
        for name in ["readme.md", "CHANGELOG.MARKDOWN"] {
            assert!(
                is_supported_markdown_extension(Path::new(name)),
                "expected {name} to be supported markdown"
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
        let img = ::image::RgbaImage::from_pixel(32, 20, ::image::Rgba([10, 120, 220, 255]));
        img.save(&png_path).expect("save temp png");

        match load_preview(&png_path, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Image {
                width,
                height,
                original_width,
                original_height,
                scaled_down,
                rgba,
                metadata,
                ..
            } => {
                assert_eq!((width, height), (32, 20));
                assert_eq!((original_width, original_height), (32, 20));
                assert!(!scaled_down);
                assert_eq!(rgba.len(), 32 * 20 * 4);
                assert_eq!(metadata.and_then(|m| m.format).as_deref(), Some("PNG"));
            }
            other => panic!("expected Image preview, got {other:?}"),
        }

        let bmp_path = dir.path().join("large.bmp");
        let big = ::image::RgbaImage::from_pixel(40, 20, ::image::Rgba([255, 0, 0, 255]));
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
    fn jpeg_with_exif_orientation_rotates_and_respects_exif_settings() {
        let dir = TempDir::new().expect("tempdir");
        let jpg_path = dir.path().join("photo.jpg");

        let img = ::image::RgbImage::from_pixel(16, 8, ::image::Rgb([200, 100, 50]));
        let mut raw_jpg = Vec::new();
        ::image::codecs::jpeg::JpegEncoder::new(&mut raw_jpg)
            .write_image(img.as_raw(), 16, 8, ::image::ExtendedColorType::Rgb8)
            .expect("encode jpeg");

        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&0x010Fu16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&6u32.to_le_bytes());
        tiff.extend_from_slice(&38u32.to_le_bytes());
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&6u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(b"Canon\0");

        let mut app1 = Vec::new();
        app1.extend_from_slice(&[0xFF, 0xE1]);
        let app1_len = (2 + 6 + tiff.len()) as u16;
        app1.extend_from_slice(&app1_len.to_be_bytes());
        app1.extend_from_slice(b"Exif\0\0");
        app1.extend_from_slice(&tiff);

        let mut with_exif = Vec::new();
        with_exif.extend_from_slice(&raw_jpg[..2]);
        with_exif.extend_from_slice(&app1);
        with_exif.extend_from_slice(&raw_jpg[2..]);
        fs::write(&jpg_path, &with_exif).unwrap();

        match load_preview(&jpg_path, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Image {
                original_width,
                original_height,
                metadata,
                ..
            } => {
                assert_eq!((original_width, original_height), (8, 16));
                let meta = metadata.expect("expected EXIF metadata");
                assert_eq!(meta.format.as_deref(), Some("JPEG"));
                assert_eq!(meta.camera.as_deref(), Some("Canon"));
                assert_eq!(meta.orientation, Some(6));
            }
            other => panic!("expected Image preview, got {other:?}"),
        }

        // Turning off image_exif_auto_orient and image_show_exif keeps raw 16x8 dimensions and hides metadata.
        let no_exif_settings = PreviewSettings {
            image_exif_auto_orient: false,
            image_show_exif: false,
            ..Default::default()
        };
        match load_preview_with_settings(&jpg_path, &no_exif_settings) {
            PreviewContent::Image {
                original_width,
                original_height,
                metadata,
                ..
            } => {
                assert_eq!((original_width, original_height), (16, 8));
                assert!(metadata.is_none());
            }
            other => panic!("expected Image preview, got {other:?}"),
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
        let img = ::image::RgbaImage::from_pixel(8, 8, ::image::Rgba([0, 255, 0, 255]));
        img.save(&valid).expect("save small png");
        let file_len = fs::metadata(&valid).unwrap().len();
        match load_image_preview(&valid, file_len, 16, DEFAULT_IMAGE_MAX_DIMENSION) {
            PreviewContent::Error(msg) => {
                assert!(msg.contains("exceeds preview limit"));
            }
            other => panic!("expected Error for oversized image, got {other:?}"),
        }
    }

    #[test]
    fn supported_audio_extensions_and_subsecond_wav_metadata_extraction_work() {
        for name in ["song.mp3", "track.FLAC", "clip.wav", "voice.m4a", "note.ogg"] {
            assert!(
                is_supported_audio_extension(Path::new(name)),
                "expected {name} to be supported audio"
            );
        }
        assert_eq!(format_duration(65), "1:05");
        assert_eq!(format_duration(3661), "1:01:01");
        assert_eq!(format_duration_ms(400), "0.4 s");
        assert_eq!(format_duration_ms(65_000), "1:05");

        // Build a 400ms (3,200 samples @ 8kHz) mono 16-bit PCM WAV file in TempDir.
        let dir = TempDir::new().expect("tempdir");
        let wav_path = dir.path().join("sfx.wav");
        let sample_rate: u32 = 8_000;
        let channels: u16 = 1;
        let bits_per_sample: u16 = 16;
        let num_samples: u32 = 3_200;
        let data_size = num_samples * (channels as u32) * (bits_per_sample as u32 / 8);
        let byte_rate = sample_rate * (channels as u32) * (bits_per_sample as u32 / 8);
        let block_align = channels * (bits_per_sample / 8);

        let mut wav = Vec::with_capacity(44 + data_size as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_size).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&bits_per_sample.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_size.to_le_bytes());
        wav.resize(44 + data_size as usize, 0);
        fs::write(&wav_path, &wav).unwrap();

        match load_preview(&wav_path, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Audio {
                file_size,
                metadata,
                cover,
            } => {
                assert_eq!(file_size, wav.len() as u64);
                assert_eq!(metadata.format, "WAV");
                assert_eq!(metadata.sample_rate_hz, Some(8_000));
                assert_eq!(metadata.channels, Some(1));
                assert_eq!(metadata.bit_depth, Some(16));
                assert_eq!(metadata.duration_ms, Some(400));
                assert!(cover.is_none());
            }
            other => panic!("expected Audio preview, got {other:?}"),
        }
    }

    #[test]
    fn animated_gif_decodes_multiple_frames_with_delays() {
        let dir = TempDir::new().expect("tempdir");
        let gif_path = dir.path().join("anim.gif");

        let f1 = ::image::Frame::from_parts(
            ::image::RgbaImage::from_pixel(12, 10, ::image::Rgba([255, 0, 0, 255])),
            0,
            0,
            ::image::Delay::from_numer_denom_ms(120, 1),
        );
        let f2 = ::image::Frame::from_parts(
            ::image::RgbaImage::from_pixel(12, 10, ::image::Rgba([0, 255, 0, 255])),
            0,
            0,
            ::image::Delay::from_numer_denom_ms(150, 1),
        );

        let file = std::fs::File::create(&gif_path).unwrap();
        let mut encoder = ::image::codecs::gif::GifEncoder::new(file);
        encoder.encode_frames(vec![f1, f2]).expect("encode gif");
        drop(encoder);

        match load_preview(&gif_path, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES) {
            PreviewContent::Image {
                frames, metadata, ..
            } => {
                assert_eq!(frames.len(), 2);
                assert_eq!(frames[0].width, 12);
                assert_eq!(frames[0].height, 10);
                assert_eq!(frames[0].delay_ms, 120);
                assert_eq!(frames[1].delay_ms, 150);
                assert_eq!(metadata.and_then(|m| m.format).as_deref(), Some("GIF"));
            }
            other => panic!("expected animated Image preview, got {other:?}"),
        }
    }

    #[test]
    fn video_ts_disambiguation_rotation_dimensions_and_ffprobe_parsing_work() {
        use super::video::{compute_playback_dimensions, parse_ffprobe_json};

        for name in ["clip.mp4", "movie.MKV", "screen.mov", "demo.webm", "tv.m2ts"] {
            assert!(
                is_unambiguous_video_extension(Path::new(name)),
                "expected {name} to be unambiguous video"
            );
        }

        // TypeScript .ts file must preview as Text, whereas MPEG-TS .ts stream (0x47 sync packets) routes to Video!
        let dir = TempDir::new().expect("tempdir");
        let ts_code = dir.path().join("component.ts");
        fs::write(&ts_code, "export interface User {\n  id: string;\n}\n").unwrap();
        assert!(!is_video_file(&ts_code));
        assert!(matches!(
            load_preview(&ts_code, DEFAULT_PREVIEW_MAX_BYTES, DEFAULT_PREVIEW_MAX_LINES),
            PreviewContent::Text { .. }
        ));

        let mpeg_ts = dir.path().join("broadcast.ts");
        let mut packets = vec![0u8; 376];
        packets[0] = 0x47;
        packets[188] = 0x47;
        fs::write(&mpeg_ts, &packets).unwrap();
        assert!(is_video_file(&mpeg_ts));

        // Bounding-box playback dimensions preserve aspect ratio for both landscape & portrait videos.
        assert_eq!(compute_playback_dimensions(1920, 1080, 640), (640, 360));
        assert_eq!(compute_playback_dimensions(1080, 1920, 640), (360, 640));
        assert_eq!(compute_playback_dimensions(321, 181, 640), (320, 180));

        // Portrait video with side_data rotation = -90 swaps 1920x1080 -> 1080x1920.
        let sample_json = r#"{
            "streams": [
                {
                    "codec_type": "video",
                    "codec_name": "hevc",
                    "width": 1920,
                    "height": 1080,
                    "pix_fmt": "yuv420p",
                    "avg_frame_rate": "30000/1001",
                    "side_data_list": [{ "rotation": -90 }]
                },
                {
                    "codec_type": "audio",
                    "codec_name": "aac",
                    "sample_rate": "48000",
                    "channels": 2
                }
            ],
            "format": {
                "format_name": "mov,mp4,m4a,3gp,3g2,mj2",
                "duration": "125.480000",
                "bit_rate": "4512300",
                "tags": {
                    "title": "Vertical Phone Clip"
                }
            }
        }"#;

        let meta = parse_ffprobe_json(sample_json).expect("parse ffprobe json");
        assert_eq!(meta.container.as_deref(), Some("MOV"));
        assert_eq!(meta.duration_ms, Some(125_480));
        assert_eq!(meta.overall_bitrate_kbps, Some(4512));
        assert_eq!(meta.width, Some(1080));
        assert_eq!(meta.height, Some(1920));
        assert_eq!(meta.video_codec.as_deref(), Some("HEVC"));
        assert_eq!(meta.fps_tenths, Some(300));
        assert_eq!(meta.pixel_format.as_deref(), Some("yuv420p"));
        assert_eq!(meta.audio_codec.as_deref(), Some("AAC"));
        assert_eq!(meta.audio_sample_rate_hz, Some(48_000));
        assert_eq!(meta.audio_channels, Some(2));
        assert_eq!(meta.title.as_deref(), Some("Vertical Phone Clip"));
    }
}
