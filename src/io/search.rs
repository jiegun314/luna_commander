use crate::io::platform;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

const BATCH_SIZE: usize = 64;
const BATCH_INTERVAL: Duration = Duration::from_millis(50);

/// Parameters for a background recursive directory search.
#[derive(Debug, Clone)]
pub struct SearchParams {
    pub root_dir: PathBuf,
    pub query: String,
    pub case_sensitive: bool,
    pub include_hidden: bool,
    pub max_results: usize,
}

/// Single matched entry emitted by background search.
#[derive(Debug, Clone)]
pub struct SearchResultItem {
    pub name: String,
    pub path: PathBuf,
    #[allow(dead_code)]
    pub relative_path: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
}

/// Summary emitted when a search finishes, hits limit, or is cancelled.
#[derive(Debug, Clone)]
pub struct SearchSummary {
    pub scanned_count: usize,
    #[allow(dead_code)]
    pub matched_count: usize,
    pub hit_limit: bool,
    pub cancelled: bool,
}

/// Runs a non-blocking recursive search under `params.root_dir`, streaming
/// batches via `on_batch` and returning final summary statistics.
///
/// Never follows directory symlinks and skips unreadable entries/directories.
pub fn run_search<F>(
    params: &SearchParams,
    cancel_flag: &AtomicBool,
    mut on_batch: F,
) -> SearchSummary
where
    F: FnMut(Vec<SearchResultItem>, usize),
{
    let needle = if params.case_sensitive {
        params.query.trim().to_string()
    } else {
        params.query.trim().to_lowercase()
    };

    if needle.is_empty() || params.max_results == 0 {
        return SearchSummary {
            scanned_count: 0,
            matched_count: 0,
            hit_limit: false,
            cancelled: false,
        };
    }

    let has_wildcard = needle.contains('*') || needle.contains('?');
    let mut stack = vec![params.root_dir.clone()];
    let mut batch: Vec<SearchResultItem> = Vec::with_capacity(BATCH_SIZE);
    let mut last_emit = Instant::now();
    let mut scanned_count = 0usize;
    let mut matched_count = 0usize;
    let mut hit_limit = false;
    let mut cancelled = false;

    while let Some(dir) = stack.pop() {
        if cancel_flag.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }

        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            // Skip permission-denied or unreadable directories without aborting.
            continue;
        };

        for item in read_dir {
            if cancel_flag.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }

            let Ok(entry) = item else {
                continue;
            };
            let entry_path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if !params.include_hidden && platform::is_hidden(&entry_path, &name) {
                continue;
            }

            let Ok(meta) = std::fs::symlink_metadata(&entry_path) else {
                // Skip broken symlinks or entries whose metadata fails.
                continue;
            };

            scanned_count += 1;

            let is_symlink = meta.file_type().is_symlink();
            let is_dir = meta.is_dir();

            // Never follow directory symlinks to prevent infinite cycles.
            if is_dir && !is_symlink {
                stack.push(entry_path.clone());
            }

            let matches = if params.case_sensitive {
                matches_query(&name, &needle, has_wildcard)
            } else {
                matches_query(&name.to_lowercase(), &needle, has_wildcard)
            };

            if matches {
                let relative_path = entry_path
                    .strip_prefix(&params.root_dir)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| entry_path.to_string_lossy().into_owned());

                batch.push(SearchResultItem {
                    name,
                    path: entry_path,
                    relative_path,
                    is_dir,
                    size: if is_dir { None } else { Some(meta.len()) },
                    modified: meta.modified().ok(),
                });
                matched_count += 1;

                if matched_count >= params.max_results {
                    hit_limit = true;
                    break;
                }

                if batch.len() >= BATCH_SIZE || last_emit.elapsed() >= BATCH_INTERVAL {
                    let to_send = std::mem::take(&mut batch);
                    on_batch(to_send, scanned_count);
                    last_emit = Instant::now();
                }
            } else if last_emit.elapsed() >= BATCH_INTERVAL && !batch.is_empty() {
                let to_send = std::mem::take(&mut batch);
                on_batch(to_send, scanned_count);
                last_emit = Instant::now();
            }
        }

        if cancelled || hit_limit {
            break;
        }
    }

    if !batch.is_empty() {
        on_batch(batch, scanned_count);
    }

    SearchSummary {
        scanned_count,
        matched_count,
        hit_limit,
        cancelled,
    }
}

/// Computes `(target_dir, pending_focus_path)` when jumping to a search result.
pub fn compute_jump_target(item: &SearchResultItem) -> (PathBuf, Option<PathBuf>) {
    if let Some(parent) = item.path.parent()
        && !parent.as_os_str().is_empty()
    {
        return (parent.to_path_buf(), Some(item.path.clone()));
    }
    (item.path.clone(), None)
}

fn matches_query(haystack: &str, needle: &str, has_wildcard: bool) -> bool {
    if !has_wildcard {
        return haystack.contains(needle);
    }
    wildcard_match(needle.as_bytes(), haystack.as_bytes())
}

fn wildcard_match(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while t < text.len() {
        if p < pattern.len() && (pattern[p] == b'?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == b'*' {
            star_idx = Some(p);
            match_idx = t;
            p += 1;
        } else if let Some(star) = star_idx {
            p = star + 1;
            match_idx += 1;
            t = match_idx;
        } else {
            return false;
        }
    }

    while p < pattern.len() && pattern[p] == b'*' {
        p += 1;
    }
    p == pattern.len()
}

/// Formats `Path` display safely for UI hints.
#[allow(dead_code)]
pub fn path_display(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Arc;
    use tempfile::TempDir;

    #[test]
    fn recursive_search_respects_case_hidden_and_max_results() {
        let root = TempDir::new().expect("tempdir");
        fs::create_dir_all(root.path().join("a/b")).unwrap();
        fs::create_dir_all(root.path().join(".hidden_dir")).unwrap();
        fs::write(root.path().join("Report_1.txt"), b"1").unwrap();
        fs::write(root.path().join("a/report_2.txt"), b"2").unwrap();
        fs::write(root.path().join("a/b/REPORT_3.md"), b"3").unwrap();
        fs::write(root.path().join(".hidden_dir/report_hidden.txt"), b"4").unwrap();

        let cancel = AtomicBool::new(false);

        // Case-insensitive, excluding hidden
        let mut results = Vec::new();
        let summary = run_search(
            &SearchParams {
                root_dir: root.path().to_path_buf(),
                query: "report".to_string(),
                case_sensitive: false,
                include_hidden: false,
                max_results: 5000,
            },
            &cancel,
            |batch, _| results.extend(batch),
        );
        assert!(!summary.hit_limit);
        assert_eq!(results.len(), 3);

        // Case-sensitive
        let mut cs_results = Vec::new();
        run_search(
            &SearchParams {
                root_dir: root.path().to_path_buf(),
                query: "Report".to_string(),
                case_sensitive: true,
                include_hidden: false,
                max_results: 5000,
            },
            &cancel,
            |batch, _| cs_results.extend(batch),
        );
        assert_eq!(cs_results.len(), 1);
        assert_eq!(cs_results[0].name, "Report_1.txt");

        // Include hidden + max_results = 2
        let mut limited = Vec::new();
        let lim_summary = run_search(
            &SearchParams {
                root_dir: root.path().to_path_buf(),
                query: "report".to_string(),
                case_sensitive: false,
                include_hidden: true,
                max_results: 2,
            },
            &cancel,
            |batch, _| limited.extend(batch),
        );
        assert!(lim_summary.hit_limit);
        assert_eq!(limited.len(), 2);
    }

    #[test]
    fn search_cancellation_stops_promptly() {
        let root = TempDir::new().expect("tempdir");
        for i in 0..10 {
            fs::write(root.path().join(format!("item_{i}.txt")), b"x").unwrap();
        }

        let cancel = Arc::new(AtomicBool::new(true));
        let mut collected = Vec::new();
        let summary = run_search(
            &SearchParams {
                root_dir: root.path().to_path_buf(),
                query: "item".to_string(),
                case_sensitive: false,
                include_hidden: false,
                max_results: 5000,
            },
            &cancel,
            |batch, _| collected.extend(batch),
        );
        assert!(summary.cancelled);
        assert!(collected.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn search_skips_broken_symlinks_and_symlink_loops() {
        use std::os::unix::fs::symlink;

        let root = TempDir::new().expect("tempdir");
        let sub = root.path().join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("target.txt"), b"ok").unwrap();
        symlink(root.path().join("missing"), root.path().join("broken")).unwrap();
        // Directory symlink loop: sub/loop -> root
        symlink(root.path(), sub.join("loop")).unwrap();

        let cancel = AtomicBool::new(false);
        let mut results = Vec::new();
        let summary = run_search(
            &SearchParams {
                root_dir: root.path().to_path_buf(),
                query: "target".to_string(),
                case_sensitive: false,
                include_hidden: false,
                max_results: 5000,
            },
            &cancel,
            |batch, _| results.extend(batch),
        );

        assert!(!summary.cancelled);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "target.txt");
    }

    #[test]
    fn compute_jump_target_handles_files_and_dirs() {
        let file_item = SearchResultItem {
            name: "doc.txt".to_string(),
            path: PathBuf::from("/tmp/a/b/doc.txt"),
            relative_path: "a/b/doc.txt".to_string(),
            is_dir: false,
            size: Some(10),
            modified: None,
        };
        let (dir, focus) = compute_jump_target(&file_item);
        assert_eq!(dir, PathBuf::from("/tmp/a/b"));
        assert_eq!(focus, Some(PathBuf::from("/tmp/a/b/doc.txt")));

        let dir_item = SearchResultItem {
            name: "b".to_string(),
            path: PathBuf::from("/tmp/a/b"),
            relative_path: "a/b".to_string(),
            is_dir: true,
            size: None,
            modified: None,
        };
        let (dir2, focus2) = compute_jump_target(&dir_item);
        assert_eq!(dir2, PathBuf::from("/tmp/a"));
        assert_eq!(focus2, Some(PathBuf::from("/tmp/a/b")));
    }
}
