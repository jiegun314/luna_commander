use super::{MAX_DECODED_IMAGE_ALLOC_BYTES, PreviewContent};
use image::{ImageReader, Limits};
use serde::Deserialize;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_VIDEO_PREVIEW_MAX_WIDTH: u32 = 640;

/// Latest decoded RGBA video frame shared between the streaming worker and UI thread.
#[derive(Debug, Clone)]
pub struct VideoStreamFrame {
    pub session_id: u64,
    pub width: u32,
    pub height: u32,
    pub pts_ms: u64,
    pub rgba: Vec<u8>,
}

/// Single-slot buffer holding only the newest video frame to prevent queue backlog.
pub type VideoFrameSlot = Arc<Mutex<Option<VideoStreamFrame>>>;

/// Parameters for launching an `ffmpeg` streaming preview session.
#[derive(Debug, Clone)]
pub struct VideoPlaybackParams {
    pub session_id: u64,
    pub path: PathBuf,
    pub start_ms: u64,
    pub src_width: u32,
    pub src_height: u32,
    pub max_width: u32,
    pub target_fps: u32,
    pub custom_ffmpeg_dir: String,
}

/// Structured container, video stream, and audio stream metadata extracted via `ffprobe`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VideoMetadata {
    pub container: Option<String>,
    pub duration_ms: Option<u64>,
    pub overall_bitrate_kbps: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    pub fps_tenths: Option<u32>,
    pub pixel_format: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_sample_rate_hz: Option<u32>,
    pub audio_channels: Option<u8>,
    pub title: Option<String>,
}

/// Decoded poster thumbnail frame for a video file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoPoster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Returns `true` if `path` has an unambiguous video extension (excludes `.ts` which overlaps TypeScript).
pub fn is_unambiguous_video_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp4"
            | "mkv"
            | "mov"
            | "avi"
            | "webm"
            | "m4v"
            | "flv"
            | "wmv"
            | "mpg"
            | "mpeg"
            | "mts"
            | "m2ts"
            | "3gp"
            | "ogv"
    )
}

/// Determines whether `path` should be routed to video preview, disambiguating MPEG-TS `.ts` from TypeScript `.ts`.
pub fn is_video_file(path: &Path) -> bool {
    if is_unambiguous_video_extension(path) {
        return true;
    }
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ts"))
    {
        return is_mpeg_ts_stream(path);
    }
    false
}

/// Checks whether a `.ts` file starts with MPEG-2 Transport Stream 188-byte sync packets (`0x47`).
fn is_mpeg_ts_stream(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut header = Vec::with_capacity(377);
    if file.take(377).read_to_end(&mut header).is_err() || header.len() < 189 {
        return false;
    }
    // Standard 188-byte TS or 192-byte M2TS timecode-prefixed sync bytes.
    (header[0] == 0x47 && header[188] == 0x47)
        || (header.len() >= 197 && header[4] == 0x47 && header[196] == 0x47)
}

/// Computes even `(width, height)` scaled down so BOTH edges fit within `max_dimension` while preserving aspect ratio.
pub fn compute_playback_dimensions(src_w: u32, src_h: u32, max_dimension: u32) -> (u32, u32) {
    let sw = src_w.max(2);
    let sh = src_h.max(2);
    let cap = max_dimension.max(64);
    let (target_w, target_h) = if sw >= sh {
        let tw = sw.min(cap);
        let th = ((sh as u64 * tw as u64) / sw as u64).max(2) as u32;
        (tw, th)
    } else {
        let th = sh.min(cap);
        let tw = ((sw as u64 * th as u64) / sh as u64).max(2) as u32;
        (tw, th)
    };
    let even_w = (target_w & !1).max(2);
    let even_h = (target_h & !1).max(2);
    (even_w, even_h)
}

/// Locates an external media CLI binary (`ffmpeg` or `ffprobe`), checking `custom_dir` first if provided.
pub fn find_media_tool_in(tool_name: &str, custom_dir: &str) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let candidates = [format!("{tool_name}.exe"), tool_name.to_string()];
    #[cfg(not(target_os = "windows"))]
    let candidates = [tool_name.to_string()];

    let trimmed = custom_dir.trim();
    if !trimmed.is_empty() {
        let base = Path::new(trimmed);
        // Allow either a directory containing ffmpeg/ffprobe OR a direct path to one of the binaries' parent dir.
        let search_dir = if base.is_file() {
            base.parent().unwrap_or(base)
        } else {
            base
        };
        for bin in &candidates {
            let full = search_dir.join(bin);
            if full.is_file() {
                return Some(full);
            }
        }
    }

    if let Some(path_os) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_os) {
            for bin in &candidates {
                let full = dir.join(bin);
                if full.is_file() {
                    return Some(full);
                }
            }
        }
    }

    #[cfg(unix)]
    {
        for fallback_dir in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
            let full = Path::new(fallback_dir).join(tool_name);
            if full.is_file() {
                return Some(full);
            }
        }
    }

    None
}

/// Formats a human-readable detection summary for `ffmpeg` and `ffprobe` (used when opening the Settings dialog).
pub fn probe_ffmpeg_status(custom_dir: &str) -> String {
    let ffmpeg = find_media_tool_in("ffmpeg", custom_dir);
    let ffprobe = find_media_tool_in("ffprobe", custom_dir);
    match (ffmpeg, ffprobe) {
        (Some(f), Some(_)) => format!("已检测到 ffmpeg / ffprobe ({})", f.display()),
        (Some(f), None) => format!("仅检测到 ffmpeg ({})，缺少 ffprobe", f.display()),
        (None, Some(p)) => format!("仅检测到 ffprobe ({})，缺少 ffmpeg", p.display()),
        (None, None) => "未检测到 ffmpeg / ffprobe（请安装或指定目录）".to_string(),
    }
}

fn configure_background_command(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd;
}

/// Loads video metadata via `ffprobe` and optional poster frame via `ffmpeg`, degrading gracefully if absent.
pub fn load_video_preview_with_options(
    path: &Path,
    file_size: u64,
    extract_poster: bool,
    max_dimension: u32,
    custom_ffmpeg_dir: &str,
) -> PreviewContent {
    let ffprobe_bin = find_media_tool_in("ffprobe", custom_ffmpeg_dir);
    let ffmpeg_bin = find_media_tool_in("ffmpeg", custom_ffmpeg_dir);

    let ext_container = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_uppercase());

    if ffprobe_bin.is_none() && ffmpeg_bin.is_none() {
        return PreviewContent::Video {
            file_size,
            ffmpeg_available: false,
            metadata: VideoMetadata {
                container: ext_container,
                ..Default::default()
            },
            poster: None,
            note: Some(
                "未检测到 ffmpeg / ffprobe — 可在「选项 → 预览与媒体模块设置」中指定目录或安装 ffmpeg。"
                    .to_string(),
            ),
        };
    }

    let mut metadata = VideoMetadata {
        container: ext_container.clone(),
        ..Default::default()
    };
    let mut note: Option<String> = None;

    if let Some(ref probe_exe) = ffprobe_bin {
        match run_ffprobe(probe_exe, path) {
            Ok(mut parsed) => {
                if parsed.container.is_none() {
                    parsed.container = ext_container;
                }
                metadata = parsed;
            }
            Err(err) => {
                note = Some(err);
            }
        }
    }

    let mut poster = None;
    if let Some(ref ffmpeg_exe) = ffmpeg_bin {
        if extract_poster {
            let seek_sec = if metadata.duration_ms.unwrap_or(0) >= 4_000 {
                "1.0"
            } else {
                "0.0"
            };
            let cap = max_dimension.clamp(160, 1_920);
            poster = extract_video_poster(ffmpeg_exe, path, seek_sec, cap);
            if poster.is_none() && seek_sec != "0.0" {
                poster = extract_video_poster(ffmpeg_exe, path, "0.0", cap);
            }
            if let Some(ref p) = poster
                && (metadata.width.is_none() || metadata.height.is_none())
            {
                metadata.width = Some(p.width);
                metadata.height = Some(p.height);
            }
        }
    } else if note.is_none() {
        note = Some("未检测到 ffmpeg — 仅展示元信息，安装 ffmpeg 后可启用画面预览。".to_string());
    }

    PreviewContent::Video {
        file_size,
        ffmpeg_available: ffmpeg_bin.is_some(),
        metadata,
        poster,
        note,
    }
}

fn run_ffprobe(probe_exe: &Path, video_path: &Path) -> Result<VideoMetadata, String> {
    let mut cmd = Command::new(probe_exe);
    configure_background_command(&mut cmd);
    let output = cmd
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(video_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to run ffprobe: {e}"))?;

    if !output.status.success() {
        return Err("ffprobe failed to inspect media container.".to_string());
    }

    let json_str = String::from_utf8_lossy(&output.stdout);
    parse_ffprobe_json(&json_str)
}

#[derive(Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    tags: Option<FfprobeStreamTags>,
    #[serde(default)]
    side_data_list: Vec<FfprobeSideData>,
}

#[derive(Deserialize)]
struct FfprobeStreamTags {
    rotate: Option<String>,
}

#[derive(Deserialize)]
struct FfprobeSideData {
    rotation: Option<f64>,
}

#[derive(Deserialize)]
struct FfprobeFormat {
    format_name: Option<String>,
    duration: Option<String>,
    bit_rate: Option<String>,
    tags: Option<FfprobeTags>,
}

#[derive(Deserialize)]
struct FfprobeTags {
    title: Option<String>,
    #[serde(rename = "TITLE")]
    title_upper: Option<String>,
}

/// Parses `ffprobe` JSON output into structured `VideoMetadata` (including display rotation swap).
pub fn parse_ffprobe_json(json_str: &str) -> Result<VideoMetadata, String> {
    let parsed: FfprobeOutput =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid ffprobe JSON: {e}"))?;

    let mut meta = VideoMetadata::default();

    if let Some(fmt) = parsed.format {
        meta.container = fmt
            .format_name
            .as_deref()
            .and_then(|s| s.split(',').next())
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty());

        meta.duration_ms = fmt
            .duration
            .as_deref()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|&d| d.is_finite() && d >= 0.0)
            .map(|d| (d * 1000.0).round() as u64);

        meta.overall_bitrate_kbps = fmt
            .bit_rate
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .map(|bps| (bps / 1000) as u32)
            .filter(|&kbps| kbps > 0);

        if let Some(tags) = fmt.tags {
            meta.title = tags
                .title
                .or(tags.title_upper)
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty());
        }
    }

    for stream in &parsed.streams {
        match stream.codec_type.as_deref() {
            Some("video") if meta.video_codec.is_none() => {
                meta.video_codec = stream
                    .codec_name
                    .as_deref()
                    .map(|c| c.to_ascii_uppercase())
                    .filter(|c| !c.is_empty());
                let mut w = stream.width.filter(|&v| v > 0);
                let mut h = stream.height.filter(|&v| v > 0);
                if stream_has_quarter_turn_rotation(stream) {
                    std::mem::swap(&mut w, &mut h);
                }
                meta.width = w;
                meta.height = h;
                meta.pixel_format = stream.pix_fmt.clone().filter(|p| !p.is_empty());
                meta.fps_tenths = stream
                    .avg_frame_rate
                    .as_deref()
                    .and_then(parse_frame_rate_tenths)
                    .or_else(|| {
                        stream
                            .r_frame_rate
                            .as_deref()
                            .and_then(parse_frame_rate_tenths)
                    });
            }
            Some("audio") if meta.audio_codec.is_none() => {
                meta.audio_codec = stream
                    .codec_name
                    .as_deref()
                    .map(|c| c.to_ascii_uppercase())
                    .filter(|c| !c.is_empty());
                meta.audio_sample_rate_hz = stream
                    .sample_rate
                    .as_deref()
                    .and_then(|s| s.parse::<u32>().ok())
                    .filter(|&hz| hz > 0);
                meta.audio_channels = stream
                    .channels
                    .and_then(|c| u8::try_from(c).ok())
                    .filter(|&c| c > 0);
            }
            _ => {}
        }
    }

    Ok(meta)
}

fn stream_has_quarter_turn_rotation(stream: &FfprobeStream) -> bool {
    if let Some(rot_str) = stream.tags.as_ref().and_then(|t| t.rotate.as_deref())
        && let Ok(deg) = rot_str.trim().parse::<i32>()
        && deg.rem_euclid(180) == 90
    {
        return true;
    }
    for sd in &stream.side_data_list {
        if let Some(rot) = sd.rotation
            && rot.is_finite()
        {
            let deg = (rot.round() as i32).rem_euclid(180);
            if deg == 90 {
                return true;
            }
        }
    }
    false
}

fn parse_frame_rate_tenths(rate: &str) -> Option<u32> {
    let trimmed = rate.trim();
    if let Some((num_s, den_s)) = trimmed.split_once('/') {
        let num: f64 = num_s.parse().ok()?;
        let den: f64 = den_s.parse().ok()?;
        if den <= 0.0 || num <= 0.0 {
            return None;
        }
        let fps = num / den;
        if !fps.is_finite() || fps <= 0.0 || fps > 1000.0 {
            return None;
        }
        Some((fps * 10.0).round() as u32)
    } else {
        let fps: f64 = trimmed.parse().ok()?;
        if !fps.is_finite() || fps <= 0.0 || fps > 1000.0 {
            return None;
        }
        Some((fps * 10.0).round() as u32)
    }
}

/// Extracts a single poster thumbnail frame for a video file using `ffmpeg` (returns `None` if absent/corrupt).
pub fn load_video_thumbnail(
    path: &Path,
    max_dim: u32,
    custom_ffmpeg_dir: &str,
) -> Option<(u32, u32, Vec<u8>)> {
    let ffmpeg_exe = find_media_tool_in("ffmpeg", custom_ffmpeg_dir)?;
    let cap = max_dim.clamp(64, 256);
    let poster = extract_video_poster(&ffmpeg_exe, path, "1.0", cap)
        .or_else(|| extract_video_poster(&ffmpeg_exe, path, "0.0", cap))?;
    if poster.width > 0 && poster.height > 0 && !poster.rgba.is_empty() {
        Some((poster.width, poster.height, poster.rgba))
    } else {
        None
    }
}

fn extract_video_poster(
    ffmpeg_exe: &Path,
    video_path: &Path,
    seek_sec: &str,
    max_dim: u32,
) -> Option<VideoPoster> {
    let vf = format!(
        "scale='min({max_dim},iw)':'min({max_dim},ih)':force_original_aspect_ratio=decrease"
    );
    let mut cmd = Command::new(ffmpeg_exe);
    configure_background_command(&mut cmd);
    let output = cmd
        .args(["-nostdin", "-v", "error", "-ss", seek_sec, "-i"])
        .arg(video_path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &vf,
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-",
        ])
        .stdin(Stdio::null())
        .output()
        .ok()?;

    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }

    let mut reader = ImageReader::new(Cursor::new(&output.stdout))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODED_IMAGE_ALLOC_BYTES);
    reader.limits(limits);

    let decoded = reader.decode().ok()?;
    if decoded.width() == 0 || decoded.height() == 0 {
        return None;
    }
    let rgba = decoded.to_rgba8();
    Some(VideoPoster {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// Streams scaled raw RGBA frames from `ffmpeg` into `frame_slot` at real-time wall-clock pacing.
/// Immediately terminates and reaps the `ffmpeg` child process when `cancel_flag` is set.
pub fn run_video_stream<F>(
    params: &VideoPlaybackParams,
    cancel_flag: &AtomicBool,
    frame_slot: &VideoFrameSlot,
    mut on_frame: F,
) -> Result<(), String>
where
    F: FnMut(),
{
    if cancel_flag.load(Ordering::Relaxed) {
        return Ok(());
    }

    let Some(ffmpeg_exe) = find_media_tool_in("ffmpeg", &params.custom_ffmpeg_dir) else {
        return Err("ffmpeg binary not found.".to_string());
    };

    let (out_w, out_h) =
        compute_playback_dimensions(params.src_width, params.src_height, params.max_width);
    let fps = params.target_fps.clamp(8, 30);
    let start_sec = format!("{:.3}", params.start_ms as f64 / 1000.0);
    let vf_arg = format!("fps={fps},scale={out_w}:{out_h}:flags=fast_bilinear");

    let mut cmd = Command::new(ffmpeg_exe);
    configure_background_command(&mut cmd);
    let mut child = cmd
        .args(["-nostdin", "-v", "error", "-ss", &start_sec, "-i"])
        .arg(&params.path)
        .args([
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &vf_arg,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to start ffmpeg playback: {e}"))?;

    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Failed to capture ffmpeg stdout.".to_string());
    };

    let frame_byte_len = (out_w as usize) * (out_h as usize) * 4;
    let mut frame_buf = vec![0u8; frame_byte_len];
    let stream_start = Instant::now();
    let mut frame_index: u64 = 0;

    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }

        match read_exact_or_eof(&mut stdout, &mut frame_buf) {
            Ok(true) => {}
            Ok(false) => {
                let _ = child.wait();
                return Ok(());
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Video stream read error: {e}"));
            }
        }

        if cancel_flag.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }

        let pts_ms = params.start_ms + (frame_index * 1000) / (fps as u64);
        if let Ok(mut slot) = frame_slot.lock() {
            *slot = Some(VideoStreamFrame {
                session_id: params.session_id,
                width: out_w,
                height: out_h,
                pts_ms,
                rgba: frame_buf.clone(),
            });
        }
        on_frame();

        frame_index += 1;
        let target_elapsed = Duration::from_millis((frame_index * 1000) / (fps as u64));
        loop {
            if cancel_flag.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(());
            }
            let elapsed = stream_start.elapsed();
            if elapsed >= target_elapsed {
                break;
            }
            let rem = target_elapsed - elapsed;
            std::thread::sleep(rem.min(Duration::from_millis(20)));
        }
    }
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> std::io::Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => {
                if filled == 0 {
                    return Ok(false);
                }
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "partial video frame before EOF",
                ));
            }
            Ok(n) => filled += n,
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}
