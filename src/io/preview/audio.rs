use super::{MAX_DECODED_IMAGE_ALLOC_BYTES, PreviewContent};
use image::imageops::FilterType;
use image::{ImageReader, Limits};
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::picture::{Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::Accessor;
use std::io::Cursor;
use std::path::Path;

/// Structured audio tag & stream properties extracted for preview display.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioMetadata {
    pub format: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<u32>,
    pub track: Option<u32>,
    pub genre: Option<String>,
    pub duration_ms: Option<u64>,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub channels: Option<u8>,
    pub bit_depth: Option<u8>,
}

/// Decoded embedded album cover art for an audio file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioCover {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Returns `true` if `path` has a supported audio file extension.
pub fn is_supported_audio_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3"
            | "flac"
            | "wav"
            | "ogg"
            | "oga"
            | "opus"
            | "m4a"
            | "aac"
            | "aiff"
            | "aif"
            | "wma"
            | "wv"
            | "mpc"
            | "ape"
            | "spx"
    )
}

/// Loads audio metadata and optional embedded cover art using `lofty`.
pub fn load_audio_preview_with_options(
    path: &Path,
    file_size: u64,
    show_cover: bool,
    cover_max_dimension: u32,
) -> PreviewContent {
    let probed = match Probe::open(path) {
        Ok(p) => match p.guess_file_type() {
            Ok(p) => p,
            Err(e) => {
                return PreviewContent::Error(format!(
                    "Cannot detect audio format '{}': {e}",
                    path.display()
                ));
            }
        },
        Err(e) => {
            return PreviewContent::Error(format!(
                "Cannot open audio '{}': {e}",
                path.display()
            ));
        }
    };

    let tagged = match probed.read() {
        Ok(t) => t,
        Err(e) => {
            return PreviewContent::Error(format!(
                "Failed to read audio metadata '{}': {e}",
                path.display()
            ));
        }
    };

    let props = tagged.properties();
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

    let duration_ms = {
        let d = props.duration();
        if d.is_zero() {
            None
        } else {
            Some((d.as_millis() as u64).max(1))
        }
    };

    let metadata = AudioMetadata {
        format: format_file_type(tagged.file_type()),
        title: tag
            .and_then(|t| t.title())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        artist: tag
            .and_then(|t| t.artist())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        album: tag
            .and_then(|t| t.album())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        year: tag.and_then(|t| t.date()).map(|d| d.year as u32),
        track: tag.and_then(|t| t.track()),
        genre: tag
            .and_then(|t| t.genre())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        duration_ms,
        bitrate_kbps: props.audio_bitrate().or_else(|| props.overall_bitrate()),
        sample_rate_hz: props.sample_rate(),
        channels: props.channels(),
        bit_depth: props.bit_depth(),
    };

    let cover = if show_cover {
        tag.and_then(|t| {
            t.pictures()
                .iter()
                .find(|p| p.pic_type() == PictureType::CoverFront)
                .or_else(|| t.pictures().first())
        })
        .and_then(|pic| decode_cover_picture(pic, cover_max_dimension.max(64)))
    } else {
        None
    };

    PreviewContent::Audio {
        file_size,
        metadata,
        cover,
    }
}

fn format_file_type(ft: FileType) -> String {
    match ft {
        FileType::Mpeg => "MP3",
        FileType::Flac => "FLAC",
        FileType::Wav => "WAV",
        FileType::Vorbis => "OGG Vorbis",
        FileType::Opus => "Opus",
        FileType::Mp4 => "MP4 / M4A",
        FileType::Aac => "AAC",
        FileType::Aiff => "AIFF",
        FileType::WavPack => "WavPack",
        FileType::Ape => "APE",
        FileType::Mpc => "Musepack",
        FileType::Speex => "Speex",
        other => return format!("{other:?}").to_uppercase(),
    }
    .to_string()
}

fn decode_cover_picture(picture: &Picture, max_dim: u32) -> Option<AudioCover> {
    let mut reader = ImageReader::new(Cursor::new(picture.data()))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODED_IMAGE_ALLOC_BYTES);
    reader.limits(limits);

    let decoded = reader.decode().ok()?;
    if decoded.width() == 0 || decoded.height() == 0 {
        return None;
    }

    let rgba_img = if decoded.width() > max_dim || decoded.height() > max_dim {
        decoded
            .resize(max_dim, max_dim, FilterType::Triangle)
            .to_rgba8()
    } else {
        decoded.to_rgba8()
    };

    Some(AudioCover {
        width: rgba_img.width(),
        height: rgba_img.height(),
        rgba: rgba_img.into_raw(),
    })
}

/// Formats seconds as `m:ss` or `h:mm:ss`.
pub fn format_duration(secs: u64) -> String {
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    let rem_secs = secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{rem_secs:02}")
    } else {
        format!("{mins}:{rem_secs:02}")
    }
}

/// Formats milliseconds accurately for both sub-second / short clips (`0.4 s`) and long tracks (`3:42`).
pub fn format_duration_ms(ms: u64) -> String {
    if ms < 10_000 && !ms.is_multiple_of(1_000) {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else if ms < 1_000 {
        format!("{:.2} s", ms as f64 / 1000.0)
    } else {
        format_duration(ms / 1000)
    }
}
