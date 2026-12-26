use crate::io::DirEntryInfo;
use flate2::read::GzDecoder;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const COPY_BUF_SIZE: usize = 128 * 1024;
pub const MAX_EXTRACT_ENTRY_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_EXTRACT_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Location inside a read-only `.zip` or `.tar.gz`/`.tgz` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveLocation {
    pub archive_path: PathBuf,
    pub inner_dir: String,
}

/// Summary of a background archive extraction task.
#[derive(Debug, Clone)]
pub struct ExtractSummary {
    pub extracted_count: usize,
    pub rejected_unsafe: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub cancelled: bool,
}

/// Returns `true` if `path` has a supported `.zip`, `.tar.gz`, `.tgz`, or `.7z` extension.
pub fn is_supported_archive(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name.ends_with(".zip")
        || name.ends_with(".tar.gz")
        || name.ends_with(".tgz")
        || name.ends_with(".7z")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveKind {
    Zip,
    TarGz,
    SevenZ,
}

fn detect_archive_kind(path: &Path) -> Result<ArchiveKind, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.ends_with(".zip") {
        Ok(ArchiveKind::Zip)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Ok(ArchiveKind::TarGz)
    } else if name.ends_with(".7z") {
        Ok(ArchiveKind::SevenZ)
    } else {
        Err(format!("Unsupported archive format: '{}'", path.display()))
    }
}

/// Sanitizes an archive entry path against Zip Slip / path traversal attacks.
///
/// Rejects absolute paths, Windows drive prefixes, null bytes, and `..` segments.
pub fn sanitize_archive_rel_path(raw: &str) -> Result<PathBuf, String> {
    if raw.contains('\0') {
        return Err("Archive entry contains null byte.".to_string());
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("Absolute archive path rejected: '{raw}'"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!("Drive-prefixed archive path rejected: '{raw}'"));
    }

    let mut rel = PathBuf::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(format!("Path traversal '..' rejected: '{raw}'"));
        }
        rel.push(seg);
    }

    if rel.as_os_str().is_empty() {
        return Err(format!("Empty archive entry path rejected: '{raw}'"));
    }
    Ok(rel)
}

/// Verifies `dest_root.join(rel_path)` stays strictly inside `dest_root`.
pub fn resolve_safe_dest(dest_root: &Path, rel_path: &Path) -> Result<PathBuf, String> {
    for comp in rel_path.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(format!(
                "Unsafe path component in '{}'",
                rel_path.display()
            ));
        }
    }
    let dest = dest_root.join(rel_path);
    if !dest.starts_with(dest_root) || dest == dest_root {
        return Err(format!(
            "Destination '{}' escapes extraction root '{}'",
            dest.display(),
            dest_root.display()
        ));
    }
    Ok(dest)
}

/// Lists virtual entries at `inner_dir` inside a `.zip` or `.tar.gz`/`.tgz` archive,
/// synthesizing any missing implicit parent directories.
pub fn read_archive_dir(archive_path: &Path, inner_dir: &str) -> Result<Vec<DirEntryInfo>, String> {
    let kind = detect_archive_kind(archive_path)?;
    let prefix = inner_dir.trim_matches('/');

    let mut children: HashMap<String, DirEntryInfo> = HashMap::new();

    match kind {
        ArchiveKind::Zip => {
            let file = File::open(archive_path)
                .map_err(|e| format!("Cannot open archive '{}': {e}", archive_path.display()))?;
            let mut archive = zip::ZipArchive::new(file)
                .map_err(|e| format!("Invalid or corrupt ZIP '{}': {e}", archive_path.display()))?;

            for i in 0..archive.len() {
                let entry = archive.by_index(i).map_err(|e| {
                    format!("Corrupt or unsupported ZIP entry #{i}: {e}")
                })?;
                let raw_name = entry
                    .name()
                    .map(|c| c.into_owned())
                    .map_err(|e| format!("Invalid ZIP entry name #{i}: {e}"))?;
                let is_dir_entry = entry.is_dir() || raw_name.ends_with('/');
                let size = if is_dir_entry { None } else { Some(entry.size()) };
                let Ok(rel) = sanitize_archive_rel_path(&raw_name) else {
                    continue;
                };
                insert_virtual_child(&mut children, prefix, &rel, is_dir_entry, size, None);
            }
        }
        ArchiveKind::TarGz => {
            let file = File::open(archive_path)
                .map_err(|e| format!("Cannot open archive '{}': {e}", archive_path.display()))?;
            let decoder = GzDecoder::new(file);
            let mut archive = tar::Archive::new(decoder);
            let entries = archive.entries().map_err(|e| {
                format!("Invalid or corrupt tar.gz '{}': {e}", archive_path.display())
            })?;

            for item in entries {
                let entry = item.map_err(|e| {
                    format!("Corrupt tar.gz entry in '{}': {e}", archive_path.display())
                })?;
                let raw_path = entry
                    .path()
                    .map(|p| p.to_string_lossy().into_owned())
                    .map_err(|e| format!("Invalid tar entry path: {e}"))?;
                let is_dir_entry = entry.header().entry_type().is_dir();
                let size = if is_dir_entry {
                    None
                } else {
                    entry.header().size().ok()
                };
                let modified = entry
                    .header()
                    .mtime()
                    .ok()
                    .map(|secs| UNIX_EPOCH + Duration::from_secs(secs));
                let Ok(rel) = sanitize_archive_rel_path(&raw_path) else {
                    continue;
                };
                insert_virtual_child(&mut children, prefix, &rel, is_dir_entry, size, modified);
            }
        }
        ArchiveKind::SevenZ => {
            let entries = list_7z_entries(archive_path)?;
            for (is_dir_entry, size, raw_path) in entries {
                let Ok(rel) = sanitize_archive_rel_path(&raw_path) else {
                    continue;
                };
                insert_virtual_child(&mut children, prefix, &rel, is_dir_entry, size, None);
            }
        }
    }

    Ok(children.into_values().collect())
}

struct StageTempDir(PathBuf);
impl StageTempDir {
    fn create() -> std::io::Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "luna_7z_stage_{}_{}",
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
impl Drop for StageTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bsdtar_command() -> std::process::Command {
    #[cfg(target_os = "macos")]
    let bin = if Path::new("/usr/bin/bsdtar").is_file() {
        "/usr/bin/bsdtar"
    } else {
        "bsdtar"
    };
    #[cfg(target_os = "windows")]
    let bin = "tar";
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let bin = "bsdtar";

    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(bin);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Parses one line of `bsdtar -tvf` output into `(is_dir, size, raw_path)`.
pub(crate) fn parse_bsdtar_verbose_line(line: &str) -> Option<(bool, Option<u64>, String)> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return None;
    }
    let is_dir = trimmed.starts_with('d');
    // Format: `<mode> <links> <owner> <group> <size> <mon> <day> <time/year> <path...>`
    let mut rest = trimmed;
    let mut size: Option<u64> = None;
    for col in 0..8 {
        rest = rest.trim_start();
        let next_ws = rest.find(char::is_whitespace)?;
        let token = &rest[..next_ws];
        if col == 4 && !is_dir {
            size = token.parse::<u64>().ok();
        }
        rest = &rest[next_ws..];
    }
    let raw_path = rest.trim_start().to_string();
    if raw_path.is_empty() {
        return None;
    }
    Some((is_dir || raw_path.ends_with('/'), size, raw_path))
}

fn list_7z_entries(archive_path: &Path) -> Result<Vec<(bool, Option<u64>, String)>, String> {
    let output = bsdtar_command()
        .arg("-tvf")
        .arg(archive_path)
        .output()
        .map_err(|e| format!("无法调用 bsdtar/tar 读取 7z 压缩包（{}）: {e}", archive_path.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("无法解析 7z 文件 '{}'（可能已损坏或需要密码）", archive_path.display())
        } else {
            format!("读取 7z 失败: {stderr}")
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout.lines().filter_map(parse_bsdtar_verbose_line).collect())
}

fn insert_virtual_child(
    children: &mut HashMap<String, DirEntryInfo>,
    prefix: &str,
    rel: &Path,
    is_dir_entry: bool,
    size: Option<u64>,
    modified: Option<SystemTime>,
) {
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    let remainder = if prefix.is_empty() {
        rel_str.as_str()
    } else if let Some(rest) = rel_str.strip_prefix(prefix) {
        if let Some(stripped) = rest.strip_prefix('/') {
            stripped
        } else {
            return;
        }
    } else {
        return;
    };

    if remainder.is_empty() {
        return;
    }

    let mut parts = remainder.splitn(2, '/');
    let child_name = parts.next().unwrap_or("");
    if child_name.is_empty() {
        return;
    }
    let has_nested = parts.next().is_some();
    let child_is_dir = has_nested || is_dir_entry;

    let virtual_path = if prefix.is_empty() {
        PathBuf::from(child_name)
    } else {
        PathBuf::from(format!("{prefix}/{child_name}"))
    };

    children
        .entry(child_name.to_string())
        .and_modify(|existing| {
            if child_is_dir {
                existing.is_dir = true;
                existing.size = None;
            }
        })
        .or_insert_with(|| DirEntryInfo {
            name: child_name.to_string(),
            path: virtual_path,
            is_dir: child_is_dir,
            is_symlink: false,
            is_hidden: child_name.starts_with('.'),
            size: if child_is_dir { None } else { size },
            modified,
            metadata_error: None,
        });
}

/// Extracts selected archive entries (relative to `inner_dir`) into `dest_root`
/// with Zip Slip protection, size limits, and cooperative cancellation.
pub fn extract_archive_entries<F>(
    archive_path: &Path,
    inner_dir: &str,
    selected_inner_paths: &[String],
    dest_root: &Path,
    cancel_flag: &AtomicBool,
    mut on_progress: F,
) -> ExtractSummary
where
    F: FnMut(usize, usize, Option<String>),
{
    let kind = match detect_archive_kind(archive_path) {
        Ok(k) => k,
        Err(msg) => {
            return ExtractSummary {
                extracted_count: 0,
                rejected_unsafe: Vec::new(),
                failed: vec![(archive_path.to_string_lossy().into_owned(), msg)],
                cancelled: false,
            };
        }
    };

    let prefix = inner_dir.trim_matches('/');
    let mut summary = ExtractSummary {
        extracted_count: 0,
        rejected_unsafe: Vec::new(),
        failed: Vec::new(),
        cancelled: false,
    };
    let mut total_written: u64 = 0;

    match kind {
        ArchiveKind::Zip => {
            let file = match File::open(archive_path) {
                Ok(f) => f,
                Err(e) => {
                    summary.failed.push((
                        archive_path.to_string_lossy().into_owned(),
                        format!("Cannot open archive: {e}"),
                    ));
                    return summary;
                }
            };
            let mut archive = match zip::ZipArchive::new(file) {
                Ok(a) => a,
                Err(e) => {
                    summary.failed.push((
                        archive_path.to_string_lossy().into_owned(),
                        format!("Invalid ZIP: {e}"),
                    ));
                    return summary;
                }
            };

            let total = archive.len();
            for i in 0..total {
                if cancel_flag.load(Ordering::Relaxed) {
                    summary.cancelled = true;
                    break;
                }
                let mut entry = match archive.by_index(i) {
                    Ok(e) => e,
                    Err(e) => {
                        summary
                            .failed
                            .push((format!("entry#{i}"), format!("Read error: {e}")));
                        continue;
                    }
                };
                let raw_name = match entry.name() {
                    Ok(c) => c.into_owned(),
                    Err(e) => {
                        summary
                            .failed
                            .push((format!("entry#{i}"), format!("Invalid name: {e}")));
                        continue;
                    }
                };
                let is_dir_entry = entry.is_dir() || raw_name.ends_with('/');
                let sanitized = match sanitize_archive_rel_path(&raw_name) {
                    Ok(p) => p,
                    Err(reason) => {
                        summary.rejected_unsafe.push(reason);
                        continue;
                    }
                };

                let rel_str = sanitized.to_string_lossy().replace('\\', "/");
                if !matches_selection(&rel_str, selected_inner_paths) {
                    continue;
                }

                let dest_rel = strip_inner_prefix(&rel_str, prefix);
                if dest_rel.as_os_str().is_empty() {
                    continue;
                }
                let dest_path = match resolve_safe_dest(dest_root, &dest_rel) {
                    Ok(p) => p,
                    Err(reason) => {
                        summary.rejected_unsafe.push(reason);
                        continue;
                    }
                };

                on_progress(summary.extracted_count, total, Some(raw_name.clone()));

                if is_dir_entry {
                    if let Err(e) = std::fs::create_dir_all(&dest_path) {
                        summary
                            .failed
                            .push((raw_name, format!("mkdir failed: {e}")));
                    }
                } else {
                    match write_stream_bounded(
                        &mut entry,
                        &dest_path,
                        cancel_flag,
                        &mut total_written,
                    ) {
                        Ok(()) => summary.extracted_count += 1,
                        Err(StreamErr::Cancelled) => {
                            summary.cancelled = true;
                            break;
                        }
                        Err(StreamErr::Msg(msg)) => summary.failed.push((raw_name, msg)),
                    }
                }
            }
        }
        ArchiveKind::TarGz => {
            let file = match File::open(archive_path) {
                Ok(f) => f,
                Err(e) => {
                    summary.failed.push((
                        archive_path.to_string_lossy().into_owned(),
                        format!("Cannot open archive: {e}"),
                    ));
                    return summary;
                }
            };
            let decoder = GzDecoder::new(file);
            let mut archive = tar::Archive::new(decoder);
            let entries = match archive.entries() {
                Ok(e) => e,
                Err(e) => {
                    summary.failed.push((
                        archive_path.to_string_lossy().into_owned(),
                        format!("Invalid tar.gz: {e}"),
                    ));
                    return summary;
                }
            };

            for item in entries {
                if cancel_flag.load(Ordering::Relaxed) {
                    summary.cancelled = true;
                    break;
                }
                let mut entry = match item {
                    Ok(e) => e,
                    Err(e) => {
                        summary
                            .failed
                            .push(("tar_entry".to_string(), format!("Read error: {e}")));
                        continue;
                    }
                };
                let raw_name = match entry.path() {
                    Ok(p) => p.to_string_lossy().into_owned(),
                    Err(e) => {
                        summary
                            .failed
                            .push(("tar_entry".to_string(), format!("Invalid path: {e}")));
                        continue;
                    }
                };
                let is_dir_entry = entry.header().entry_type().is_dir();
                let sanitized = match sanitize_archive_rel_path(&raw_name) {
                    Ok(p) => p,
                    Err(reason) => {
                        summary.rejected_unsafe.push(reason);
                        continue;
                    }
                };

                let rel_str = sanitized.to_string_lossy().replace('\\', "/");
                if !matches_selection(&rel_str, selected_inner_paths) {
                    continue;
                }

                let dest_rel = strip_inner_prefix(&rel_str, prefix);
                if dest_rel.as_os_str().is_empty() {
                    continue;
                }
                let dest_path = match resolve_safe_dest(dest_root, &dest_rel) {
                    Ok(p) => p,
                    Err(reason) => {
                        summary.rejected_unsafe.push(reason);
                        continue;
                    }
                };

                on_progress(summary.extracted_count, 0, Some(raw_name.clone()));

                if is_dir_entry {
                    if let Err(e) = std::fs::create_dir_all(&dest_path) {
                        summary
                            .failed
                            .push((raw_name, format!("mkdir failed: {e}")));
                    }
                } else {
                    match write_stream_bounded(
                        &mut entry,
                        &dest_path,
                        cancel_flag,
                        &mut total_written,
                    ) {
                        Ok(()) => summary.extracted_count += 1,
                        Err(StreamErr::Cancelled) => {
                            summary.cancelled = true;
                            break;
                        }
                        Err(StreamErr::Msg(msg)) => summary.failed.push((raw_name, msg)),
                    }
                }
            }
        }
        ArchiveKind::SevenZ => {
            let entries = match list_7z_entries(archive_path) {
                Ok(e) => e,
                Err(msg) => {
                    summary.failed.push((archive_path.display().to_string(), msg));
                    return summary;
                }
            };
            let mut valid_entries: Vec<(bool, String, PathBuf)> = Vec::new();
            for (is_dir_entry, _size, raw_name) in entries {
                match sanitize_archive_rel_path(&raw_name) {
                    Ok(sanitized) => {
                        let rel_str = sanitized.to_string_lossy().replace('\\', "/");
                        if matches_selection(&rel_str, selected_inner_paths) {
                            let dest_rel = strip_inner_prefix(&rel_str, prefix);
                            if !dest_rel.as_os_str().is_empty() {
                                valid_entries.push((is_dir_entry, raw_name, dest_rel));
                            }
                        }
                    }
                    Err(reason) => summary.rejected_unsafe.push(reason),
                }
            }
            if cancel_flag.load(Ordering::Relaxed) {
                summary.cancelled = true;
                return summary;
            }
            let Ok(stage_dir) = StageTempDir::create() else {
                summary.failed.push((
                    archive_path.display().to_string(),
                    "Failed to create staging temp directory for 7z extraction.".to_string(),
                ));
                return summary;
            };
            let mut cmd = bsdtar_command();
            cmd.arg("-xf")
                .arg(archive_path)
                .arg("-C")
                .arg(stage_dir.path());
            let output = match cmd.output() {
                Ok(o) => o,
                Err(e) => {
                    summary.failed.push((
                        archive_path.display().to_string(),
                        format!("Failed to invoke bsdtar/tar for 7z extraction: {e}"),
                    ));
                    return summary;
                }
            };
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                summary.failed.push((
                    archive_path.display().to_string(),
                    if stderr.is_empty() {
                        "7z extraction failed (archive may be corrupt or encrypted).".to_string()
                    } else {
                        stderr
                    },
                ));
                return summary;
            }
            let total = valid_entries.len();
            for (is_dir_entry, raw_name, dest_rel) in valid_entries {
                if cancel_flag.load(Ordering::Relaxed) {
                    summary.cancelled = true;
                    break;
                }
                let src_path = stage_dir.path().join(&raw_name);
                let dest_path = match resolve_safe_dest(dest_root, &dest_rel) {
                    Ok(p) => p,
                    Err(reason) => {
                        summary.rejected_unsafe.push(reason);
                        continue;
                    }
                };
                on_progress(summary.extracted_count, total, Some(raw_name.clone()));
                if is_dir_entry {
                    if let Err(e) = std::fs::create_dir_all(&dest_path) {
                        summary.failed.push((raw_name, format!("mkdir failed: {e}")));
                    }
                } else {
                    if let Some(parent) = dest_path.parent()
                        && let Err(e) = std::fs::create_dir_all(parent)
                    {
                        summary.failed.push((raw_name, format!("mkdir failed: {e}")));
                        continue;
                    }
                    if src_path.is_file() {
                        match std::fs::copy(&src_path, &dest_path) {
                            Ok(_) => summary.extracted_count += 1,
                            Err(e) => {
                                summary.failed.push((raw_name, format!("copy failed: {e}")));
                            }
                        }
                    }
                }
            }
        }
    }

    summary
}

fn matches_selection(entry_rel: &str, selected: &[String]) -> bool {
    selected.iter().any(|sel| {
        let s = sel.trim_matches('/');
        entry_rel == s || entry_rel.starts_with(&format!("{s}/"))
    })
}

fn strip_inner_prefix(entry_rel: &str, prefix: &str) -> PathBuf {
    if prefix.is_empty() {
        return PathBuf::from(entry_rel);
    }
    if let Some(rest) = entry_rel.strip_prefix(prefix)
        && let Some(stripped) = rest.strip_prefix('/')
    {
        return PathBuf::from(stripped);
    }
    PathBuf::from(entry_rel)
}

enum StreamErr {
    Cancelled,
    Msg(String),
}

fn write_stream_bounded<R: Read>(
    reader: &mut R,
    dest_path: &Path,
    cancel_flag: &AtomicBool,
    total_written: &mut u64,
) -> Result<(), StreamErr> {
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| StreamErr::Msg(format!("mkdir failed: {e}")))?;
    }

    let mut out = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(dest_path)
        .map_err(|e| StreamErr::Msg(format!("create failed: {e}")))?;

    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut entry_written: u64 = 0;

    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(out);
            let _ = std::fs::remove_file(dest_path);
            return Err(StreamErr::Cancelled);
        }

        let n = reader
            .read(&mut buf)
            .map_err(|e| StreamErr::Msg(format!("decompress error: {e}")))?;
        if n == 0 {
            break;
        }

        entry_written = entry_written.saturating_add(n as u64);
        *total_written = total_written.saturating_add(n as u64);
        if entry_written > MAX_EXTRACT_ENTRY_BYTES || *total_written > MAX_EXTRACT_TOTAL_BYTES {
            drop(out);
            let _ = std::fs::remove_file(dest_path);
            return Err(StreamErr::Msg(
                "Extraction aborted: archive exceeds maximum size limit.".to_string(),
            ));
        }

        out.write_all(&buf[..n])
            .map_err(|e| StreamErr::Msg(format!("write failed: {e}")))?;
    }

    out.flush()
        .map_err(|e| StreamErr::Msg(format!("flush failed: {e}")))?;
    Ok(())
}

/// Supported output formats for creating new archives (`Alt+F5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    TarGz,
}

impl ArchiveFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => ".zip",
            Self::TarGz => ".tar.gz",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP (.zip)",
            Self::TarGz => "TAR.GZ (.tar.gz)",
        }
    }
}

/// Summary of a background archive creation task.
#[derive(Debug, Clone)]
pub struct CreateArchiveSummary {
    pub archived_count: usize,
    pub output_path: PathBuf,
    pub failed: Vec<(String, String)>,
    pub cancelled: bool,
}

fn collect_archive_sources(
    sources: &[PathBuf],
    cancel: &AtomicBool,
) -> (Vec<(PathBuf, String, bool)>, bool) {
    let mut items = Vec::new();
    for src in sources {
        if cancel.load(Ordering::Relaxed) {
            return (items, true);
        }
        let Ok(meta) = std::fs::symlink_metadata(src) else {
            continue;
        };
        let base_name = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "item".to_string());
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.file_type().is_dir() {
            let mut stack = vec![(src.clone(), base_name)];
            while let Some((dir, rel)) = stack.pop() {
                if cancel.load(Ordering::Relaxed) {
                    return (items, true);
                }
                items.push((dir.clone(), rel.clone(), true));
                let Ok(rd) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for entry in rd.flatten() {
                    if cancel.load(Ordering::Relaxed) {
                        return (items, true);
                    }
                    let p = entry.path();
                    let Ok(em) = std::fs::symlink_metadata(&p) else {
                        continue;
                    };
                    if em.file_type().is_symlink() {
                        continue;
                    }
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let child_rel = format!("{rel}/{name}");
                    if em.file_type().is_dir() {
                        stack.push((p, child_rel));
                    } else {
                        items.push((p, child_rel, false));
                    }
                }
            }
        } else {
            items.push((src.clone(), base_name, false));
        }
    }
    (items, false)
}

/// Compresses `sources` into `output_path` atomically (via a temporary `.part` file),
/// preserving directory structure and honoring cooperative cancellation.
pub fn create_archive<F>(
    sources: &[PathBuf],
    output_path: &Path,
    format: ArchiveFormat,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<CreateArchiveSummary, String>
where
    F: FnMut(usize, usize, Option<&str>),
{
    if sources.is_empty() {
        return Err("没有可打包的文件或目录".to_string());
    }
    if output_path.exists() {
        return Err(format!("目标压缩包已存在: {}", output_path.display()));
    }
    if let Some(parent) = output_path.parent() {
        for src in sources {
            if src.is_dir() && (parent == src || parent.starts_with(src)) {
                return Err("输出压缩包不能放在待压缩目录内部".to_string());
            }
        }
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建目标目录 '{}': {e}", parent.display()))?;
    }

    let (items, cancelled_scan) = collect_archive_sources(sources, cancel);
    if cancelled_scan {
        return Ok(CreateArchiveSummary {
            archived_count: 0,
            output_path: output_path.to_path_buf(),
            failed: Vec::new(),
            cancelled: true,
        });
    }
    if items.is_empty() {
        return Err("没有可打包的有效文件或目录（符号链接已跳过）".to_string());
    }

    let part_path = PathBuf::from(format!("{}.part", output_path.display()));
    let _ = std::fs::remove_file(&part_path);
    let total = items.len();
    let mut archived_count = 0usize;
    let mut failed = Vec::new();
    let mut cancelled = false;

    let result: Result<(), String> = (|| match format {
        ArchiveFormat::Zip => {
            let file = File::create(&part_path)
                .map_err(|e| format!("创建临时压缩包失败: {e}"))?;
            let mut zip = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            let mut buf = vec![0u8; COPY_BUF_SIZE];

            for (idx, (src, rel, is_dir)) in items.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }
                on_progress(idx, total, Some(rel.as_str()));
                if *is_dir {
                    let dir_name = format!("{}/", rel.trim_end_matches('/'));
                    if let Err(e) = zip.add_directory(&dir_name, opts) {
                        failed.push((rel.clone(), e.to_string()));
                    } else {
                        archived_count += 1;
                    }
                } else {
                    match File::open(src) {
                        Ok(mut reader) => {
                            if let Err(e) = zip.start_file(rel, opts) {
                                failed.push((rel.clone(), e.to_string()));
                                continue;
                            }
                            let mut copy_err = None;
                            loop {
                                if cancel.load(Ordering::Relaxed) {
                                    cancelled = true;
                                    break;
                                }
                                match reader.read(&mut buf) {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        if let Err(e) = zip.write_all(&buf[..n]) {
                                            copy_err = Some(e.to_string());
                                            break;
                                        }
                                    }
                                    Err(e) => {
                                        copy_err = Some(e.to_string());
                                        break;
                                    }
                                }
                            }
                            if cancelled {
                                break;
                            }
                            if let Some(e) = copy_err {
                                failed.push((rel.clone(), e));
                            } else {
                                archived_count += 1;
                            }
                        }
                        Err(e) => failed.push((rel.clone(), e.to_string())),
                    }
                }
                on_progress(idx + 1, total, Some(rel.as_str()));
            }
            if !cancelled {
                zip.finish().map_err(|e| format!("完成 ZIP 归档失败: {e}"))?;
            }
            Ok(())
        }
        ArchiveFormat::TarGz => {
            let file = File::create(&part_path)
                .map_err(|e| format!("创建临时压缩包失败: {e}"))?;
            let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let mut builder = tar::Builder::new(enc);

            for (idx, (src, rel, is_dir)) in items.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }
                on_progress(idx, total, Some(rel.as_str()));
                let res = if *is_dir {
                    builder.append_dir(rel, src)
                } else {
                    builder.append_path_with_name(src, rel)
                };
                match res {
                    Ok(()) => archived_count += 1,
                    Err(e) => failed.push((rel.clone(), e.to_string())),
                }
                on_progress(idx + 1, total, Some(rel.as_str()));
            }
            if !cancelled {
                let enc = builder
                    .into_inner()
                    .map_err(|e| format!("写入 TAR 归档失败: {e}"))?;
                enc.finish()
                    .map_err(|e| format!("完成 GZIP 压缩失败: {e}"))?;
            }
            Ok(())
        }
    })();

    if cancelled || result.is_err() {
        let _ = std::fs::remove_file(&part_path);
        result?;
    } else {
        std::fs::rename(&part_path, output_path).map_err(|e| {
            let _ = std::fs::remove_file(&part_path);
            format!("保存压缩包失败: {e}")
        })?;
    }

    Ok(CreateArchiveSummary {
        archived_count,
        output_path: output_path.to_path_buf(),
        failed,
        cancelled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::fs;
    use tempfile::TempDir;
    use zip::write::SimpleFileOptions;

    #[test]
    fn zip_and_targz_browse_synthesizes_implicit_parent_dirs() {
        let dir = TempDir::new().expect("tempdir");

        // Build ZIP with only a leaf entry "a/b/hello.txt" (no explicit "a/" or "a/b/")
        let zip_path = dir.path().join("sample.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("a/b/hello.txt", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"zip_hello").unwrap();
            zw.finish().unwrap();
        }

        let root_entries = read_archive_dir(&zip_path, "").expect("zip root");
        assert_eq!(root_entries.len(), 1);
        assert_eq!(root_entries[0].name, "a");
        assert!(root_entries[0].is_dir);

        let sub_entries = read_archive_dir(&zip_path, "a/b").expect("zip a/b");
        assert_eq!(sub_entries.len(), 1);
        assert_eq!(sub_entries[0].name, "hello.txt");
        assert!(!sub_entries[0].is_dir);

        // Build tar.gz with nested file
        let tgz_path = dir.path().join("sample.tar.gz");
        {
            let f = File::create(&tgz_path).unwrap();
            let enc = GzEncoder::new(f, Compression::default());
            let mut tw = tar::Builder::new(enc);
            let data = b"tgz_data";
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tw.append_data(&mut header, "dir1/sub1/file.txt", &data[..])
                .unwrap();
            tw.into_inner().unwrap().finish().unwrap();
        }

        let tgz_root = read_archive_dir(&tgz_path, "").expect("tgz root");
        assert_eq!(tgz_root.len(), 1);
        assert_eq!(tgz_root[0].name, "dir1");
        assert!(tgz_root[0].is_dir);
    }

    #[test]
    fn zip_slip_traversal_and_absolute_paths_are_blocked() {
        let root = TempDir::new().expect("tempdir");
        let zip_path = root.path().join("evil.zip");
        let dest_dir = root.path().join("extract_here");
        fs::create_dir_all(&dest_dir).unwrap();

        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("../../escaped.txt", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"evil1").unwrap();
            zw.start_file("/tmp/evil_abs.txt", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"evil2").unwrap();
            zw.start_file("safe/good.txt", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"good").unwrap();
            zw.finish().unwrap();
        }

        let cancel = AtomicBool::new(false);
        let summary = extract_archive_entries(
            &zip_path,
            "",
            &[
                "../../escaped.txt".to_string(),
                "/tmp/evil_abs.txt".to_string(),
                "safe/good.txt".to_string(),
            ],
            &dest_dir,
            &cancel,
            |_, _, _| {},
        );

        assert_eq!(summary.extracted_count, 1);
        assert_eq!(summary.rejected_unsafe.len(), 2);
        assert!(!root.path().join("escaped.txt").exists());
        assert_eq!(fs::read(dest_dir.join("safe/good.txt")).unwrap(), b"good");
    }

    #[test]
    fn archive_extraction_respects_cancellation() {
        let root = TempDir::new().expect("tempdir");
        let zip_path = root.path().join("multi.zip");
        let dest_dir = root.path().join("out");
        fs::create_dir_all(&dest_dir).unwrap();

        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            for i in 0..5 {
                zw.start_file(format!("f{i}.txt"), SimpleFileOptions::default())
                    .unwrap();
                zw.write_all(b"hello").unwrap();
            }
            zw.finish().unwrap();
        }

        let cancel = AtomicBool::new(true);
        let summary = extract_archive_entries(
            &zip_path,
            "",
            &["f0.txt".to_string(), "f1.txt".to_string()],
            &dest_dir,
            &cancel,
            |_, _, _| {},
        );
        assert!(summary.cancelled);
        assert_eq!(summary.extracted_count, 0);
        assert!(!dest_dir.join("f0.txt").exists());
    }

    #[test]
    fn sanitize_archive_rel_path_blocks_drive_prefix_backslash_and_traversal() {
        for unsafe_path in [
            "",
            "/",
            "/etc/passwd",
            r"C:\Windows\System32\evil.dll",
            r"..\..\escaped.txt",
            "foo/../../bar.txt",
            "bad\0name.txt",
        ] {
            assert!(
                sanitize_archive_rel_path(unsafe_path).is_err(),
                "expected '{unsafe_path}' to be rejected"
            );
        }
        assert_eq!(
            sanitize_archive_rel_path("dir/sub/file.txt").unwrap(),
            PathBuf::from("dir").join("sub").join("file.txt")
        );
    }

    #[test]
    fn create_archive_builds_readable_zip_and_targz_in_temp_dir() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let src_dir = dir.path().join("sample");
        std::fs::create_dir_all(src_dir.join("nested")).unwrap();
        std::fs::write(src_dir.join("hello.txt"), b"hello").unwrap();
        std::fs::write(src_dir.join("nested/data.bin"), b"123456").unwrap();

        let cancel = AtomicBool::new(false);
        for (name, fmt) in [
            ("out.zip", ArchiveFormat::Zip),
            ("out.tar.gz", ArchiveFormat::TarGz),
        ] {
            let out_path = dir.path().join(name);
            let summary =
                create_archive(std::slice::from_ref(&src_dir), &out_path, fmt, &cancel, |_, _, _| {})
                    .unwrap();
            assert!(!summary.cancelled);
            assert!(summary.failed.is_empty());
            assert!(out_path.is_file());
            assert!(!PathBuf::from(format!("{}.part", out_path.display())).exists());

            let top_entries = read_archive_dir(&out_path, "").unwrap();
            assert!(top_entries.iter().any(|e| e.name == "sample" && e.is_dir));
            let inner = read_archive_dir(&out_path, "sample").unwrap();
            assert!(inner.iter().any(|e| e.name == "hello.txt" && !e.is_dir));
            assert!(inner.iter().any(|e| e.name == "nested" && e.is_dir));
        }

        // Output archive placed inside source directory must be rejected.
        let nested_out = src_dir.join("self.zip");
        assert!(create_archive(
            std::slice::from_ref(&src_dir),
            &nested_out,
            ArchiveFormat::Zip,
            &cancel,
            |_, _, _| {}
        )
        .is_err());
    }
}
