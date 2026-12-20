use crate::io::{ConflictResolution, FileConflict, TransferMode};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const COPY_BUF_SIZE: usize = 128 * 1024;
const PROGRESS_THROTTLE: Duration = Duration::from_millis(65);

/// Summary of a background Trash operation.
#[derive(Debug, Clone)]
pub struct TrashSummary {
    pub succeeded: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
    pub cancelled: bool,
}

/// Summary of a background Copy or Move operation.
#[derive(Debug, Clone)]
pub struct TransferSummary {
    pub mode: TransferMode,
    pub succeeded: Vec<PathBuf>,
    pub skipped: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
    pub cancelled: bool,
}

/// Progress snapshot emitted during Copy/Move operations.
#[derive(Debug, Clone)]
pub struct TransferProgress {
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current_item: Option<String>,
}

/// Abstraction over OS trash deletion so unit tests never pollute the real Trash.
pub trait TrashBackend {
    fn move_to_trash(&mut self, path: &Path) -> Result<(), String>;
}

/// Default backend delegating to the OS Trash / Recycle Bin via `trash`.
pub struct SystemTrashBackend;

impl TrashBackend for SystemTrashBackend {
    fn move_to_trash(&mut self, path: &Path) -> Result<(), String> {
        trash::delete(path).map_err(|e| format!("Failed to move '{}' to Trash: {e}", path.display()))
    }
}

/// Filters out invalid, empty, or parent (`..` / `.`) paths before trashing.
pub fn filter_trash_targets(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .filter(|p| {
            if p.as_os_str().is_empty() {
                return false;
            }
            let Some(last) = p.components().next_back() else {
                return false;
            };
            !matches!(last, Component::ParentDir | Component::CurDir | Component::RootDir)
        })
        .cloned()
        .collect()
}

/// Moves `paths` to the Trash via `backend`, checking `cancel_flag` before each item.
/// Never falls back to permanent deletion on failure.
pub fn trash_entries_with_backend<B, F>(
    paths: &[PathBuf],
    cancel_flag: &AtomicBool,
    backend: &mut B,
    mut on_progress: F,
) -> TrashSummary
where
    B: TrashBackend,
    F: FnMut(usize, usize, Option<String>),
{
    let targets = filter_trash_targets(paths);
    let total = targets.len();
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut cancelled = false;

    for (idx, path) in targets.iter().enumerate() {
        if cancel_flag.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }

        let display_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        on_progress(idx, total, Some(display_name));

        match backend.move_to_trash(path) {
            Ok(()) => succeeded.push(path.clone()),
            Err(reason) => failed.push((path.clone(), reason)),
        }
    }

    TrashSummary {
        succeeded,
        failed,
        cancelled,
    }
}

/// Validates source paths and destination directory before starting Copy/Move.
///
/// Rejects empty source lists, same-directory transfers, and self-containment
/// (copying or moving a directory into itself or any of its subdirectories).
pub fn validate_transfer_paths(
    sources: &[PathBuf],
    target_dir: &Path,
    is_move: bool,
) -> Result<(), String> {
    if sources.is_empty() {
        return Err("No items selected.".to_string());
    }

    let canon_target = std::fs::canonicalize(target_dir).ok();
    let verb = if is_move { "move" } else { "copy" };

    for src in sources {
        if src.parent() == Some(target_dir) {
            return Err(format!(
                "Cannot {verb} '{}' into the same directory.",
                src.display()
            ));
        }

        if let (Some(src_parent), Some(ct)) = (
            src.parent().and_then(|p| std::fs::canonicalize(p).ok()),
            canon_target.as_ref(),
        ) && &src_parent == ct
        {
            return Err(format!(
                "Cannot {verb} '{}' into the same directory.",
                src.display()
            ));
        }

        if target_dir == src || target_dir.starts_with(src) {
            return Err(format!(
                "Cannot {verb} '{}' into itself or its subdirectory.",
                src.display()
            ));
        }

        if let (Ok(cs), Some(ct)) = (std::fs::canonicalize(src), canon_target.as_ref())
            && (ct == &cs || ct.starts_with(&cs))
        {
            return Err(format!(
                "Cannot {verb} '{}' into itself or its subdirectory.",
                src.display()
            ));
        }
    }

    Ok(())
}

/// Generates a non-colliding sibling name such as `file (1).txt` or `folder (1)`.
pub fn suggest_non_conflicting_name(target_path: &Path, is_dir: bool) -> String {
    let parent = target_path.parent().unwrap_or_else(|| Path::new(""));
    let orig_name = target_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".to_string());

    let (stem, ext) = if is_dir {
        (orig_name.as_str(), "")
    } else if let Some(dot) = orig_name.rfind('.')
        && dot > 0
    {
        (&orig_name[..dot], &orig_name[dot..])
    } else {
        (orig_name.as_str(), "")
    };

    for idx in 1..=9999 {
        let candidate = format!("{stem} ({idx}){ext}");
        if std::fs::symlink_metadata(parent.join(&candidate)).is_err() {
            return candidate;
        }
    }

    format!("{stem} (copy){ext}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverwritePolicy {
    OverwriteAll,
    SkipAll,
}

#[derive(Debug)]
enum ConflictOutcome {
    Proceed(PathBuf),
    Skip,
    Cancel,
}

struct TransferCtx<'a, FProg, FConf>
where
    FProg: FnMut(TransferProgress),
    FConf: FnMut(FileConflict) -> ConflictResolution,
{
    mode: TransferMode,
    cancel_flag: &'a AtomicBool,
    policy: Option<OverwritePolicy>,
    files_done: usize,
    files_total: usize,
    bytes_done: u64,
    bytes_total: u64,
    last_emit: Instant,
    on_progress: FProg,
    on_conflict: FConf,
    force_cross_device_fallback: bool,
}

impl<'a, FProg, FConf> TransferCtx<'a, FProg, FConf>
where
    FProg: FnMut(TransferProgress),
    FConf: FnMut(FileConflict) -> ConflictResolution,
{
    fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::Relaxed)
    }

    fn emit_progress(&mut self, current_item: Option<String>, force: bool) {
        let now = Instant::now();
        if force || now.duration_since(self.last_emit) >= PROGRESS_THROTTLE {
            self.last_emit = now;
            (self.on_progress)(TransferProgress {
                files_done: self.files_done,
                files_total: self.files_total,
                bytes_done: self.bytes_done,
                bytes_total: self.bytes_total,
                current_item,
            });
        }
    }

    fn resolve_destination(
        &mut self,
        src: &Path,
        initial_dst: PathBuf,
        src_is_dir: bool,
    ) -> ConflictOutcome {
        let mut dst = initial_dst;
        while std::fs::symlink_metadata(&dst).is_ok() {
            match self.policy {
                Some(OverwritePolicy::OverwriteAll) => return ConflictOutcome::Proceed(dst),
                Some(OverwritePolicy::SkipAll) => return ConflictOutcome::Skip,
                None => {}
            }

            let src_meta = std::fs::metadata(src).ok();
            let dst_meta = std::fs::metadata(&dst).ok();
            let dst_is_dir = dst_meta.as_ref().is_some_and(|m| m.is_dir());
            let conflict = FileConflict {
                source_path: src.to_path_buf(),
                target_path: dst.clone(),
                is_dir: src_is_dir || dst_is_dir,
                source_size: src_meta.as_ref().filter(|m| !m.is_dir()).map(|m| m.len()),
                source_modified: src_meta.and_then(|m| m.modified().ok()),
                target_size: dst_meta.as_ref().filter(|m| !m.is_dir()).map(|m| m.len()),
                target_modified: dst_meta.and_then(|m| m.modified().ok()),
                suggested_name: suggest_non_conflicting_name(&dst, dst_is_dir),
            };

            match (self.on_conflict)(conflict) {
                ConflictResolution::Overwrite => return ConflictOutcome::Proceed(dst),
                ConflictResolution::OverwriteAll => {
                    self.policy = Some(OverwritePolicy::OverwriteAll);
                    return ConflictOutcome::Proceed(dst);
                }
                ConflictResolution::Skip => return ConflictOutcome::Skip,
                ConflictResolution::SkipAll => {
                    self.policy = Some(OverwritePolicy::SkipAll);
                    return ConflictOutcome::Skip;
                }
                ConflictResolution::Rename(new_name) => {
                    if let Ok(valid) = validate_entry_name(&new_name)
                        && let Some(parent) = dst.parent()
                    {
                        dst = parent.join(valid);
                    }
                }
                ConflictResolution::CancelTask => {
                    self.cancel_flag.store(true, Ordering::Relaxed);
                    return ConflictOutcome::Cancel;
                }
            }
        }
        ConflictOutcome::Proceed(dst)
    }
}

/// Executes Copy or Move for `sources` into `target_dir` with conflict handling,
/// throttled progress, cooperative cancellation, and cross-device move fallback.
pub fn transfer_entries<FProg, FConf>(
    mode: TransferMode,
    sources: &[PathBuf],
    target_dir: &Path,
    cancel_flag: &AtomicBool,
    on_progress: FProg,
    on_conflict: FConf,
) -> TransferSummary
where
    FProg: FnMut(TransferProgress),
    FConf: FnMut(FileConflict) -> ConflictResolution,
{
    transfer_entries_inner(
        mode,
        sources,
        target_dir,
        cancel_flag,
        on_progress,
        on_conflict,
        false,
    )
}

/// Same as `transfer_entries`, but forces the cross-device copy-verify-remove
/// fallback for Move (useful for deterministic testing on a single filesystem).
#[allow(dead_code)]
pub fn transfer_entries_force_cross_device<FProg, FConf>(
    mode: TransferMode,
    sources: &[PathBuf],
    target_dir: &Path,
    cancel_flag: &AtomicBool,
    on_progress: FProg,
    on_conflict: FConf,
) -> TransferSummary
where
    FProg: FnMut(TransferProgress),
    FConf: FnMut(FileConflict) -> ConflictResolution,
{
    transfer_entries_inner(
        mode,
        sources,
        target_dir,
        cancel_flag,
        on_progress,
        on_conflict,
        true,
    )
}

fn transfer_entries_inner<FProg, FConf>(
    mode: TransferMode,
    sources: &[PathBuf],
    target_dir: &Path,
    cancel_flag: &AtomicBool,
    on_progress: FProg,
    on_conflict: FConf,
    force_cross_device_fallback: bool,
) -> TransferSummary
where
    FProg: FnMut(TransferProgress),
    FConf: FnMut(FileConflict) -> ConflictResolution,
{
    let mut summary = TransferSummary {
        mode,
        succeeded: Vec::new(),
        skipped: Vec::new(),
        failed: Vec::new(),
        cancelled: false,
    };

    if let Err(err) = validate_transfer_paths(sources, target_dir, mode == TransferMode::Move) {
        if let Some(first) = sources.first() {
            summary.failed.push((first.clone(), err));
        }
        return summary;
    }

    let (files_total, bytes_total) = scan_totals(sources, cancel_flag);
    if cancel_flag.load(Ordering::Relaxed) {
        summary.cancelled = true;
        return summary;
    }

    let mut ctx = TransferCtx {
        mode,
        cancel_flag,
        policy: None,
        files_done: 0,
        files_total: files_total.max(sources.len()),
        bytes_done: 0,
        bytes_total,
        last_emit: Instant::now() - PROGRESS_THROTTLE,
        on_progress,
        on_conflict,
        force_cross_device_fallback,
    };

    for src in sources {
        if ctx.is_cancelled() {
            summary.cancelled = true;
            break;
        }
        let Some(name) = src.file_name() else {
            summary
                .failed
                .push((src.clone(), "Invalid source path.".to_string()));
            continue;
        };
        let dst = target_dir.join(name);
        match process_entry(&mut ctx, src, dst) {
            EntryOutcome::Done => summary.succeeded.push(src.clone()),
            EntryOutcome::PartialWithSkipsOrErrors { skipped, failed } => {
                summary.skipped.extend(skipped);
                summary.failed.extend(failed);
            }
            EntryOutcome::Skipped => summary.skipped.push(src.clone()),
            EntryOutcome::Failed(err) => summary.failed.push((src.clone(), err)),
            EntryOutcome::Cancelled => {
                summary.cancelled = true;
                break;
            }
        }
    }

    ctx.emit_progress(None, true);
    summary
}

enum EntryOutcome {
    Done,
    PartialWithSkipsOrErrors {
        skipped: Vec<PathBuf>,
        failed: Vec<(PathBuf, String)>,
    },
    Skipped,
    Failed(String),
    Cancelled,
}

fn process_entry<FProg, FConf>(
    ctx: &mut TransferCtx<'_, FProg, FConf>,
    src: &Path,
    initial_dst: PathBuf,
) -> EntryOutcome
where
    FProg: FnMut(TransferProgress),
    FConf: FnMut(FileConflict) -> ConflictResolution,
{
    if ctx.is_cancelled() {
        return EntryOutcome::Cancelled;
    }

    let meta = match std::fs::symlink_metadata(src) {
        Ok(m) => m,
        Err(e) => return EntryOutcome::Failed(format!("Cannot stat '{}': {e}", src.display())),
    };
    let src_is_dir = meta.is_dir();

    let dst = match ctx.resolve_destination(src, initial_dst, src_is_dir) {
        ConflictOutcome::Proceed(p) => p,
        ConflictOutcome::Skip => return EntryOutcome::Skipped,
        ConflictOutcome::Cancel => return EntryOutcome::Cancelled,
    };

    let dst_meta = std::fs::symlink_metadata(&dst).ok();
    if let Some(ref dm) = dst_meta
        && dm.is_dir() != src_is_dir
    {
        return EntryOutcome::Failed(format!(
            "Type mismatch at '{}': cannot overwrite {} with {}.",
            dst.display(),
            if dm.is_dir() { "directory" } else { "file" },
            if src_is_dir { "directory" } else { "file" }
        ));
    }

    // Fast path for Move when destination does not exist (or overwriting a file)
    if ctx.mode == TransferMode::Move && !ctx.force_cross_device_fallback && !dm_is_dir(&dst_meta) {
        let label = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        ctx.emit_progress(label, false);

        match std::fs::rename(src, &dst) {
            Ok(()) => {
                let (f_count, b_count) = scan_totals(std::slice::from_ref(&dst), ctx.cancel_flag);
                ctx.files_done = ctx.files_done.saturating_add(f_count.max(1));
                ctx.bytes_done = ctx.bytes_done.saturating_add(b_count);
                ctx.emit_progress(None, false);
                return EntryOutcome::Done;
            }
            Err(err) if is_cross_device_error(&err) => {
                // Fall through to safe copy-verify-remove below.
            }
            Err(err) => {
                return EntryOutcome::Failed(format!("Failed to move '{}': {err}", src.display()));
            }
        }
    }

    if src_is_dir {
        process_directory(ctx, src, &dst)
    } else {
        process_file(ctx, src, &dst)
    }
}

fn dm_is_dir(meta: &Option<std::fs::Metadata>) -> bool {
    meta.as_ref().is_some_and(|m| m.is_dir())
}

fn process_file<FProg, FConf>(
    ctx: &mut TransferCtx<'_, FProg, FConf>,
    src: &Path,
    dst: &Path,
) -> EntryOutcome
where
    FProg: FnMut(TransferProgress),
    FConf: FnMut(FileConflict) -> ConflictResolution,
{
    let label = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned());
    ctx.emit_progress(label.clone(), false);

    match copy_file_chunked(ctx, src, dst, label) {
        Ok(expected_len) => {
            if ctx.mode == TransferMode::Move {
                let dst_len = std::fs::metadata(dst).map(|m| m.len()).ok();
                if dst_len != Some(expected_len) {
                    return EntryOutcome::Failed(format!(
                        "Verification failed after copying '{}' (size mismatch); source preserved.",
                        src.display()
                    ));
                }
                if let Err(e) = std::fs::remove_file(src) {
                    return EntryOutcome::Failed(format!(
                        "Copied '{}' but failed to remove source: {e}",
                        src.display()
                    ));
                }
            }
            ctx.files_done += 1;
            ctx.emit_progress(None, false);
            EntryOutcome::Done
        }
        Err(CopyError::Cancelled) => EntryOutcome::Cancelled,
        Err(CopyError::Io(msg)) => EntryOutcome::Failed(msg),
    }
}

fn process_directory<FProg, FConf>(
    ctx: &mut TransferCtx<'_, FProg, FConf>,
    src_dir: &Path,
    dst_dir: &Path,
) -> EntryOutcome
where
    FProg: FnMut(TransferProgress),
    FConf: FnMut(FileConflict) -> ConflictResolution,
{
    if std::fs::symlink_metadata(dst_dir).is_err()
        && let Err(e) = std::fs::create_dir(dst_dir)
    {
        return EntryOutcome::Failed(format!(
            "Failed to create directory '{}': {e}",
            dst_dir.display()
        ));
    }

    let read_dir = match std::fs::read_dir(src_dir) {
        Ok(rd) => rd,
        Err(e) => {
            return EntryOutcome::Failed(format!(
                "Failed to read directory '{}': {e}",
                src_dir.display()
            ));
        }
    };

    let mut skipped = Vec::new();
    let mut failed = Vec::new();

    for item in read_dir {
        if ctx.is_cancelled() {
            return EntryOutcome::Cancelled;
        }
        let child = match item {
            Ok(entry) => entry.path(),
            Err(e) => {
                failed.push((src_dir.to_path_buf(), e.to_string()));
                continue;
            }
        };
        let Some(name) = child.file_name() else {
            continue;
        };
        let child_dst = dst_dir.join(name);
        match process_entry(ctx, &child, child_dst) {
            EntryOutcome::Done => {}
            EntryOutcome::PartialWithSkipsOrErrors {
                skipped: sub_s,
                failed: sub_f,
            } => {
                skipped.extend(sub_s);
                failed.extend(sub_f);
            }
            EntryOutcome::Skipped => skipped.push(child),
            EntryOutcome::Failed(msg) => failed.push((child, msg)),
            EntryOutcome::Cancelled => return EntryOutcome::Cancelled,
        }
    }

    if ctx.mode == TransferMode::Move && skipped.is_empty() && failed.is_empty() {
        // Only remove source directory if empty (never remove_dir_all).
        if let Err(e) = std::fs::remove_dir(src_dir) {
            failed.push((
                src_dir.to_path_buf(),
                format!("Moved contents but failed to remove '{}': {e}", src_dir.display()),
            ));
        }
    }

    if skipped.is_empty() && failed.is_empty() {
        EntryOutcome::Done
    } else {
        EntryOutcome::PartialWithSkipsOrErrors { skipped, failed }
    }
}

enum CopyError {
    Cancelled,
    Io(String),
}

fn copy_file_chunked<FProg, FConf>(
    ctx: &mut TransferCtx<'_, FProg, FConf>,
    src: &Path,
    dst: &Path,
    label: Option<String>,
) -> Result<u64, CopyError>
where
    FProg: FnMut(TransferProgress),
    FConf: FnMut(FileConflict) -> ConflictResolution,
{
    let mut reader = File::open(src)
        .map_err(|e| CopyError::Io(format!("Failed to open '{}': {e}", src.display())))?;
    let expected_len = reader
        .metadata()
        .map(|m| m.len())
        .map_err(|e| CopyError::Io(format!("Failed to stat '{}': {e}", src.display())))?;

    let mut writer = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(dst)
        .map_err(|e| CopyError::Io(format!("Failed to create '{}': {e}", dst.display())))?;

    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut copied: u64 = 0;

    loop {
        if ctx.is_cancelled() {
            drop(writer);
            let _ = std::fs::remove_file(dst);
            return Err(CopyError::Cancelled);
        }

        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(writer);
                let _ = std::fs::remove_file(dst);
                return Err(CopyError::Io(format!(
                    "Read error on '{}': {e}",
                    src.display()
                )));
            }
        };

        if let Err(e) = writer.write_all(&buf[..n]) {
            drop(writer);
            let _ = std::fs::remove_file(dst);
            return Err(CopyError::Io(format!(
                "Write error on '{}': {e}",
                dst.display()
            )));
        }

        copied += n as u64;
        ctx.bytes_done = ctx.bytes_done.saturating_add(n as u64);
        ctx.emit_progress(label.clone(), false);
    }

    writer
        .flush()
        .map_err(|e| CopyError::Io(format!("Flush error on '{}': {e}", dst.display())))?;

    if copied != expected_len {
        return Err(CopyError::Io(format!(
            "Incomplete copy for '{}': expected {expected_len} bytes, copied {copied}",
            src.display()
        )));
    }

    Ok(copied)
}

fn scan_totals(sources: &[PathBuf], cancel_flag: &AtomicBool) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut stack: Vec<PathBuf> = sources.to_vec();

    while let Some(path) = stack.pop() {
        if cancel_flag.load(Ordering::Relaxed) {
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&path) {
                for entry in rd.flatten() {
                    stack.push(entry.path());
                }
            }
        } else {
            files += 1;
            bytes = bytes.saturating_add(meta.len());
        }
    }

    (files, bytes)
}

fn is_cross_device_error(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::CrossesDevices {
        return true;
    }
    #[cfg(unix)]
    if err.raw_os_error() == Some(18) {
        return true;
    }
    #[cfg(windows)]
    if err.raw_os_error() == Some(17) {
        return true;
    }
    false
}

/// Validates a single directory or file name (no path separators or traversal).
pub fn validate_entry_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Name cannot be empty or whitespace only.".to_string());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return Err("Name cannot contain path separators ('/' or '\\').".to_string());
    }
    if trimmed == "." || trimmed == ".." {
        return Err("Name cannot be '.' or '..'.".to_string());
    }
    Ok(trimmed)
}

/// Creates a new directory inside `parent_dir` without overwriting existing entries.
pub fn create_dir(parent_dir: &Path, name: &str) -> Result<PathBuf, String> {
    let valid_name = validate_entry_name(name)?;
    let target = parent_dir.join(valid_name);

    if std::fs::symlink_metadata(&target).is_ok() {
        return Err(format!("'{}' already exists.", valid_name));
    }

    std::fs::create_dir(&target)
        .map_err(|e| format!("Failed to create folder '{}': {e}", valid_name))?;
    Ok(target)
}

/// Creates a new empty file inside `parent_dir`, refusing to overwrite any existing entry.
pub fn create_empty_file(parent_dir: &Path, name: &str) -> Result<PathBuf, String> {
    let valid_name = validate_entry_name(name)?;
    let target = parent_dir.join(valid_name);

    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                format!("'{valid_name}' already exists.")
            } else {
                format!("Failed to create file '{valid_name}': {e}")
            }
        })?;
    Ok(target)
}

/// Permanently deletes `paths` (bypassing OS Trash / Recycle Bin) with cooperative cancellation.
/// Callers MUST gate this behind an explicit user confirmation modal.
pub fn permanent_delete_entries<F>(
    paths: &[PathBuf],
    cancel: &AtomicBool,
    mut on_progress: F,
) -> TrashSummary
where
    F: FnMut(usize, usize, Option<&str>),
{
    let targets = filter_trash_targets(paths);
    let total = targets.len();
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut cancelled = false;

    for (idx, path) in targets.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        let item_label = path.file_name().map(|n| n.to_string_lossy().into_owned());
        on_progress(idx, total, item_label.as_deref());

        let result = match fs::symlink_metadata(path) {
            Ok(meta) => {
                if meta.file_type().is_dir() {
                    fs::remove_dir_all(path)
                } else {
                    fs::remove_file(path)
                }
            }
            Err(e) => Err(e),
        };
        match result {
            Ok(()) => succeeded.push(path.clone()),
            Err(e) => failed.push((path.clone(), e.to_string())),
        }
        on_progress(idx + 1, total, item_label.as_deref());
    }

    TrashSummary {
        succeeded,
        failed,
        cancelled,
    }
}

/// Renames `from` to `new_name` within the same parent directory, refusing collisions.
pub fn rename_entry(from: &Path, new_name: &str) -> Result<PathBuf, String> {
    let valid_name = validate_entry_name(new_name)?;
    let parent = from
        .parent()
        .ok_or_else(|| "Cannot determine parent directory.".to_string())?;
    let target = parent.join(valid_name);

    if target == from {
        return Err("New name is the same as the current name.".to_string());
    }
    if std::fs::symlink_metadata(&target).is_ok() {
        return Err(format!("'{}' already exists.", valid_name));
    }

    std::fs::rename(from, &target)
        .map_err(|e| format!("Failed to rename '{}': {e}", from.display()))?;
    Ok(target)
}

/// Detailed filesystem metadata snapshot shown in the Properties modal (`Alt+Enter`).
#[derive(Debug, Clone)]
pub struct EntryProperties {
    pub is_dir: bool,
    pub is_symlink: bool,
    pub symlink_target: Option<PathBuf>,
    pub total_bytes: u64,
    pub file_count: usize,
    pub dir_count: usize,
    pub modified: Option<std::time::SystemTime>,
    pub created: Option<std::time::SystemTime>,
    pub permissions_text: String,
}

fn format_permissions_text(meta: &fs::Metadata) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        let flag = |bit: u32, ch: char| if mode & bit != 0 { ch } else { '-' };
        format!(
            "{:04o} ({}{}{}{}{}{}{}{}{})",
            mode,
            flag(0o400, 'r'),
            flag(0o200, 'w'),
            flag(0o100, 'x'),
            flag(0o040, 'r'),
            flag(0o020, 'w'),
            flag(0o010, 'x'),
            flag(0o004, 'r'),
            flag(0o002, 'w'),
            flag(0o001, 'x'),
        )
    }
    #[cfg(not(unix))]
    {
        if meta.permissions().readonly() {
            "只读".to_string()
        } else {
            "可读写".to_string()
        }
    }
}

/// Recursively computes `(total_bytes, file_count, dir_count, cancelled)` for `dir`,
/// skipping symlinks to avoid infinite loops and honoring cooperative cancellation.
pub fn compute_dir_stats(dir: &Path, cancel: &AtomicBool) -> (u64, usize, usize, bool) {
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    let mut dir_count = 0usize;
    let mut stack = vec![dir.to_path_buf()];

    while let Some(cur) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return (total_bytes, file_count, dir_count, true);
        }
        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            if cancel.load(Ordering::Relaxed) {
                return (total_bytes, file_count, dir_count, true);
            }
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_symlink() {
                file_count += 1;
                total_bytes = total_bytes.saturating_add(meta.len());
            } else if ft.is_dir() {
                dir_count += 1;
                stack.push(p);
            } else {
                file_count += 1;
                total_bytes = total_bytes.saturating_add(meta.len());
            }
        }
    }

    (total_bytes, file_count, dir_count, false)
}

/// Recursively computes the total byte size of `dir`.
pub fn compute_dir_size(dir: &Path, cancel: &AtomicBool) -> (u64, bool) {
    let (bytes, _, _, cancelled) = compute_dir_stats(dir, cancel);
    (bytes, cancelled)
}

/// Collects full properties for a file, directory, or symlink.
pub fn compute_entry_properties(
    path: &Path,
    cancel: &AtomicBool,
) -> Result<EntryProperties, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("无法读取属性 '{}': {e}", path.display()))?;
    let is_symlink = meta.file_type().is_symlink();
    let symlink_target = if is_symlink {
        fs::read_link(path).ok()
    } else {
        None
    };
    let is_dir = meta.file_type().is_dir();
    let (total_bytes, file_count, dir_count, _cancelled) = if is_dir {
        compute_dir_stats(path, cancel)
    } else {
        (meta.len(), 1, 0, false)
    };

    Ok(EntryProperties {
        is_dir,
        is_symlink,
        symlink_target,
        total_bytes,
        file_count,
        dir_count,
        modified: meta.modified().ok(),
        created: meta.created().ok(),
        permissions_text: format_permissions_text(&meta),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn create_dir_succeeds_and_rejects_duplicate() {
        let dir = TempDir::new().expect("tempdir");

        let created = create_dir(dir.path(), "projects").expect("create_dir");
        assert!(created.is_dir());

        let err = create_dir(dir.path(), "projects").expect_err("duplicate should fail");
        assert!(err.contains("already exists"));
    }

    #[test]
    fn create_dir_rejects_invalid_names() {
        let dir = TempDir::new().expect("tempdir");

        for bad in ["", "   ", "a/b", "a\\b", ".", ".."] {
            assert!(
                create_dir(dir.path(), bad).is_err(),
                "expected '{bad}' to be rejected"
            );
        }
    }

    #[test]
    fn rename_file_and_dir_succeeds() {
        let dir = TempDir::new().expect("tempdir");
        let file_path = dir.path().join("old.txt");
        let sub_path = dir.path().join("old_dir");
        fs::write(&file_path, b"hello").expect("write");
        fs::create_dir(&sub_path).expect("mkdir");

        let new_file = rename_entry(&file_path, "new.txt").expect("rename file");
        assert!(!file_path.exists());
        assert!(new_file.is_file());
        assert_eq!(fs::read(&new_file).expect("read"), b"hello");

        let new_dir = rename_entry(&sub_path, "new_dir").expect("rename dir");
        assert!(!sub_path.exists());
        assert!(new_dir.is_dir());
    }

    #[test]
    fn rename_rejects_existing_target_and_invalid_names_preserving_original() {
        let dir = TempDir::new().expect("tempdir");
        let file_a = dir.path().join("a.txt");
        let file_b = dir.path().join("b.txt");
        fs::write(&file_a, b"alpha").expect("write a");
        fs::write(&file_b, b"beta").expect("write b");

        // Collision with existing file
        let err = rename_entry(&file_a, "b.txt").expect_err("collision should fail");
        assert!(err.contains("already exists"));
        assert_eq!(fs::read(&file_a).expect("read a"), b"alpha");
        assert_eq!(fs::read(&file_b).expect("read b"), b"beta");

        // Invalid names
        for bad in ["", "   ", "sub/a.txt", "sub\\a.txt", ".."] {
            assert!(
                rename_entry(&file_a, bad).is_err(),
                "expected '{bad}' to be rejected"
            );
            assert!(file_a.exists());
        }
    }

    #[test]
    fn unicode_cjk_create_and_rename() {
        let dir = TempDir::new().expect("tempdir");

        let cjk_dir = create_dir(dir.path(), "测试文件夹_日本語").expect("create CJK dir");
        assert!(cjk_dir.is_dir());

        let renamed_dir = rename_entry(&cjk_dir, "新文件夹_한국어").expect("rename CJK dir");
        assert!(!cjk_dir.exists());
        assert!(renamed_dir.is_dir());

        let cjk_file = renamed_dir.join("文档.txt");
        fs::write(&cjk_file, b"content").expect("write CJK file");
        let renamed_file = rename_entry(&cjk_file, "报告_最终版.txt").expect("rename CJK file");
        assert!(!cjk_file.exists());
        assert!(renamed_file.is_file());
    }

    struct MockTrashBackend {
        fail_on: Option<PathBuf>,
        cancel_after: Option<usize>,
        cancel_flag: Option<std::sync::Arc<AtomicBool>>,
        processed: Vec<PathBuf>,
    }

    impl TrashBackend for MockTrashBackend {
        fn move_to_trash(&mut self, path: &Path) -> Result<(), String> {
            self.processed.push(path.to_path_buf());
            if let (Some(limit), Some(flag)) = (self.cancel_after, &self.cancel_flag)
                && self.processed.len() >= limit
            {
                flag.store(true, Ordering::Relaxed);
            }
            if self.fail_on.as_deref() == Some(path) {
                return Err("Permission denied (mock)".to_string());
            }
            if path.is_dir() {
                fs::remove_dir_all(path).map_err(|e| e.to_string())
            } else {
                fs::remove_file(path).map_err(|e| e.to_string())
            }
        }
    }

    #[test]
    fn filter_trash_targets_excludes_parent_and_empty() {
        let filtered = filter_trash_targets(&[
            PathBuf::from(""),
            PathBuf::from("."),
            PathBuf::from(".."),
            PathBuf::from("/tmp/.."),
            PathBuf::from("/tmp/valid.txt"),
        ]);
        assert_eq!(filtered, vec![PathBuf::from("/tmp/valid.txt")]);
    }

    #[test]
    fn trash_cancellation_stops_before_remaining_items() {
        let dir = TempDir::new().expect("tempdir");
        let f1 = dir.path().join("one.txt");
        let f2 = dir.path().join("two.txt");
        let f3 = dir.path().join("three.txt");
        fs::write(&f1, b"1").unwrap();
        fs::write(&f2, b"2").unwrap();
        fs::write(&f3, b"3").unwrap();

        let cancel_flag = std::sync::Arc::new(AtomicBool::new(false));
        let mut backend = MockTrashBackend {
            fail_on: None,
            cancel_after: Some(1),
            cancel_flag: Some(std::sync::Arc::clone(&cancel_flag)),
            processed: Vec::new(),
        };

        let summary = trash_entries_with_backend(
            &[f1.clone(), f2.clone(), f3.clone()],
            &cancel_flag,
            &mut backend,
            |_, _, _| {},
        );

        assert!(summary.cancelled);
        assert_eq!(summary.succeeded, vec![f1.clone()]);
        assert!(summary.failed.is_empty());
        assert!(!f1.exists());
        assert!(f2.exists());
        assert!(f3.exists());
    }

    #[test]
    fn trash_failure_collects_error_without_permanent_delete() {
        let dir = TempDir::new().expect("tempdir");
        let ok_file = dir.path().join("ok.txt");
        let locked_file = dir.path().join("locked.txt");
        fs::write(&ok_file, b"ok").unwrap();
        fs::write(&locked_file, b"keep me").unwrap();

        let cancel_flag = AtomicBool::new(false);
        let mut backend = MockTrashBackend {
            fail_on: Some(locked_file.clone()),
            cancel_after: None,
            cancel_flag: None,
            processed: Vec::new(),
        };

        let summary = trash_entries_with_backend(
            &[ok_file.clone(), locked_file.clone()],
            &cancel_flag,
            &mut backend,
            |_, _, _| {},
        );

        assert!(!summary.cancelled);
        assert_eq!(summary.succeeded, vec![ok_file.clone()]);
        assert_eq!(summary.failed.len(), 1);
        assert_eq!(summary.failed[0].0, locked_file);
        assert!(summary.failed[0].1.contains("Permission denied"));
        // Failed file must still exist on disk (no silent permanent deletion)
        assert!(locked_file.exists());
        assert_eq!(fs::read(&locked_file).unwrap(), b"keep me");
    }

    #[test]
    fn copy_nested_directory_tree_preserves_sources() {
        let root = TempDir::new().expect("tempdir");
        let src_root = root.path().join("src");
        let dst_root = root.path().join("dst");
        fs::create_dir_all(src_root.join("tree/sub")).unwrap();
        fs::create_dir_all(&dst_root).unwrap();
        fs::write(src_root.join("tree/a.txt"), b"alpha").unwrap();
        fs::write(src_root.join("tree/sub/b.txt"), b"beta").unwrap();

        let cancel = AtomicBool::new(false);
        let summary = transfer_entries(
            TransferMode::Copy,
            &[src_root.join("tree")],
            &dst_root,
            &cancel,
            |_| {},
            |_| unreachable!("no conflicts expected"),
        );

        assert!(!summary.cancelled);
        assert!(summary.failed.is_empty());
        assert_eq!(summary.succeeded.len(), 1);
        assert_eq!(fs::read(dst_root.join("tree/a.txt")).unwrap(), b"alpha");
        assert_eq!(fs::read(dst_root.join("tree/sub/b.txt")).unwrap(), b"beta");
        // Source remains intact
        assert!(src_root.join("tree/a.txt").exists());
        assert!(src_root.join("tree/sub/b.txt").exists());
    }

    #[test]
    fn move_and_cross_device_fallback_remove_source_cleanly() {
        let root = TempDir::new().expect("tempdir");
        let src_root = root.path().join("src");
        let dst_root = root.path().join("dst");
        fs::create_dir_all(src_root.join("dir_fast")).unwrap();
        fs::create_dir_all(src_root.join("dir_xdev/nested")).unwrap();
        fs::create_dir_all(&dst_root).unwrap();
        fs::write(src_root.join("dir_fast/one.txt"), b"111").unwrap();
        fs::write(src_root.join("dir_xdev/nested/two.txt"), b"2222").unwrap();

        let cancel = AtomicBool::new(false);
        // Fast move
        let fast_summary = transfer_entries(
            TransferMode::Move,
            &[src_root.join("dir_fast")],
            &dst_root,
            &cancel,
            |_| {},
            |_| unreachable!("no conflicts"),
        );
        assert!(fast_summary.failed.is_empty());
        assert!(!src_root.join("dir_fast").exists());
        assert_eq!(fs::read(dst_root.join("dir_fast/one.txt")).unwrap(), b"111");

        // Forced cross-device copy-verify-remove fallback
        let xdev_summary = transfer_entries_force_cross_device(
            TransferMode::Move,
            &[src_root.join("dir_xdev")],
            &dst_root,
            &cancel,
            |_| {},
            |_| unreachable!("no conflicts"),
        );
        assert!(xdev_summary.failed.is_empty());
        assert!(!src_root.join("dir_xdev").exists());
        assert_eq!(
            fs::read(dst_root.join("dir_xdev/nested/two.txt")).unwrap(),
            b"2222"
        );
    }

    #[test]
    fn validate_transfer_paths_blocks_self_containment_and_same_dir() {
        let root = TempDir::new().expect("tempdir");
        let parent = root.path().join("parent");
        let child = parent.join("child");
        fs::create_dir_all(&child).unwrap();
        fs::write(parent.join("file.txt"), b"x").unwrap();

        // Self-containment: parent -> parent/child
        let err = validate_transfer_paths(std::slice::from_ref(&parent), &child, false)
            .expect_err("copying parent into child must be blocked");
        assert!(err.contains("itself or its subdirectory"));

        // Same directory: parent/file.txt -> parent
        let err_same = validate_transfer_paths(&[parent.join("file.txt")], &parent, true)
            .expect_err("moving into same directory must be blocked");
        assert!(err_same.contains("same directory"));
    }

    #[test]
    fn conflict_overwrite_and_overwrite_all_update_targets() {
        let root = TempDir::new().expect("tempdir");
        let src = root.path().join("src");
        let dst = root.path().join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();

        fs::write(src.join("a.txt"), b"new_a").unwrap();
        fs::write(src.join("b.txt"), b"new_b").unwrap();
        fs::write(dst.join("a.txt"), b"old_a").unwrap();
        fs::write(dst.join("b.txt"), b"old_b").unwrap();

        let cancel = AtomicBool::new(false);
        let mut prompts = 0usize;
        let summary = transfer_entries(
            TransferMode::Copy,
            &[src.join("a.txt"), src.join("b.txt")],
            &dst,
            &cancel,
            |_| {},
            |_| {
                prompts += 1;
                ConflictResolution::OverwriteAll
            },
        );
        assert_eq!(prompts, 1);
        assert!(summary.failed.is_empty());
        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"new_a");
        assert_eq!(fs::read(dst.join("b.txt")).unwrap(), b"new_b");
    }

    #[test]
    fn conflict_skip_and_skip_all_preserve_target_and_move_source() {
        let root = TempDir::new().expect("tempdir");
        let src = root.path().join("src");
        let dst = root.path().join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();

        fs::write(src.join("a.txt"), b"new_a").unwrap();
        fs::write(src.join("b.txt"), b"new_b").unwrap();
        fs::write(dst.join("a.txt"), b"old_a").unwrap();
        fs::write(dst.join("b.txt"), b"old_b").unwrap();

        let cancel = AtomicBool::new(false);
        let mut prompts = 0usize;
        let summary = transfer_entries(
            TransferMode::Move,
            &[src.join("a.txt"), src.join("b.txt")],
            &dst,
            &cancel,
            |_| {},
            |_| {
                prompts += 1;
                ConflictResolution::SkipAll
            },
        );
        assert_eq!(prompts, 1);
        assert_eq!(summary.skipped.len(), 2);
        // Target unchanged, and Move sources preserved!
        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"old_a");
        assert_eq!(fs::read(dst.join("b.txt")).unwrap(), b"old_b");
        assert_eq!(fs::read(src.join("a.txt")).unwrap(), b"new_a");
        assert_eq!(fs::read(src.join("b.txt")).unwrap(), b"new_b");
    }

    #[test]
    fn conflict_rename_and_cancel_task() {
        let root = TempDir::new().expect("tempdir");
        let src = root.path().join("src");
        let dst = root.path().join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();

        fs::write(src.join("a.txt"), b"new_a").unwrap();
        fs::write(src.join("b.txt"), b"new_b").unwrap();
        fs::write(src.join("c.txt"), b"new_c").unwrap();
        fs::write(dst.join("a.txt"), b"old_a").unwrap();
        fs::write(dst.join("b.txt"), b"old_b").unwrap();

        let cancel = AtomicBool::new(false);
        let summary = transfer_entries(
            TransferMode::Copy,
            &[src.join("a.txt"), src.join("b.txt"), src.join("c.txt")],
            &dst,
            &cancel,
            |_| {},
            |conflict| {
                if conflict.source_path.ends_with("a.txt") {
                    ConflictResolution::Rename("a (1).txt".to_string())
                } else {
                    ConflictResolution::CancelTask
                }
            },
        );

        assert!(summary.cancelled);
        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"old_a");
        assert_eq!(fs::read(dst.join("a (1).txt")).unwrap(), b"new_a");
        assert_eq!(fs::read(dst.join("b.txt")).unwrap(), b"old_b");
        assert!(!dst.join("c.txt").exists());
    }

    #[test]
    fn compute_entry_properties_and_dir_size_sum_nested_tree_and_respect_cancel() {
        let dir = TempDir::new().expect("tempdir");
        let root = dir.path().join("folder");
        let sub = root.join("sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(root.join("a.bin"), vec![0u8; 120]).unwrap();
        fs::write(sub.join("b.bin"), vec![1u8; 80]).unwrap();

        let cancel = AtomicBool::new(false);
        let (bytes, cancelled) = compute_dir_size(&root, &cancel);
        assert!(!cancelled);
        assert_eq!(bytes, 200);

        let props = compute_entry_properties(&root, &cancel).unwrap();
        assert!(props.is_dir);
        assert_eq!(props.total_bytes, 200);
        assert_eq!(props.file_count, 2);
        assert_eq!(props.dir_count, 1);
        assert!(!props.permissions_text.is_empty());

        cancel.store(true, Ordering::Relaxed);
        let (_, was_cancelled) = compute_dir_size(&root, &cancel);
        assert!(was_cancelled);
    }

    #[test]
    fn create_empty_file_refuses_overwrite_and_invalid_names() {
        let dir = TempDir::new().expect("tempdir");
        let created = create_empty_file(dir.path(), "notes.md").unwrap();
        assert!(created.is_file());
        assert_eq!(fs::read(&created).unwrap(), b"");

        assert!(create_empty_file(dir.path(), "notes.md").is_err());
        assert!(create_empty_file(dir.path(), "../escape.txt").is_err());
        assert!(create_empty_file(dir.path(), "   ").is_err());
    }

    #[test]
    fn permanent_delete_entries_removes_files_dirs_and_honors_cancel() {
        let dir = TempDir::new().expect("tempdir");
        let f1 = dir.path().join("a.txt");
        let f2 = dir.path().join("b.txt");
        let sub = dir.path().join("nested");
        fs::write(&f1, b"1").unwrap();
        fs::write(&f2, b"2").unwrap();
        fs::create_dir_all(sub.join("deep")).unwrap();
        fs::write(sub.join("deep/x.txt"), b"x").unwrap();

        let cancel = AtomicBool::new(false);
        let summary = permanent_delete_entries(&[f1.clone(), sub.clone()], &cancel, |_, _, _| {});
        assert!(!summary.cancelled);
        assert!(summary.failed.is_empty());
        assert!(!f1.exists());
        assert!(!sub.exists());
        assert!(f2.exists());

        cancel.store(true, Ordering::Relaxed);
        let cancelled_summary = permanent_delete_entries(std::slice::from_ref(&f2), &cancel, |_, _, _| {});
        assert!(cancelled_summary.cancelled);
        assert!(f2.exists());
    }
}
