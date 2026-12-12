use crate::io::{platform, DirEntryInfo};
use crate::state::pane::SortColumn;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// Expands `~` (using `home_dir`) and resolves a user-entered path into
/// `(target_dir, optional_focus_file)` on a background thread.
pub fn resolve_user_path_input(
    raw: &str,
    home_dir: Option<&Path>,
) -> Result<(PathBuf, Option<PathBuf>), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Path cannot be empty.".to_string());
    }

    let expanded = if trimmed == "~" {
        home_dir
            .map(|h| h.to_path_buf())
            .ok_or_else(|| "Cannot resolve home directory '~'.".to_string())?
    } else if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        let home = home_dir.ok_or_else(|| "Cannot resolve home directory '~'.".to_string())?;
        home.join(rest)
    } else {
        PathBuf::from(trimmed)
    };

    match std::fs::metadata(&expanded) {
        Ok(meta) => {
            if meta.is_dir() {
                Ok((expanded, None))
            } else if let Some(parent) = expanded.parent()
                && !parent.as_os_str().is_empty()
            {
                Ok((parent.to_path_buf(), Some(expanded)))
            } else {
                Err(format!("'{}' is not a directory.", expanded.display()))
            }
        }
        Err(err) => Err(format_read_dir_error(&expanded, &err)),
    }
}

/// Reads entries of `path` without aborting if individual entry metadata fails.
pub fn read_dir_entries(path: &Path) -> Result<Vec<DirEntryInfo>, String> {
    read_dir_entries_with(path, |p| std::fs::symlink_metadata(p), |p| std::fs::metadata(p))
}

fn format_read_dir_error(path: &Path, err: &std::io::Error) -> String {
    if err.kind() == std::io::ErrorKind::PermissionDenied {
        #[cfg(target_os = "macos")]
        {
            return format!(
                "Permission denied for '{}' ({err}). Check System Settings -> Privacy & Security -> Files and Folders.",
                path.display()
            );
        }
        #[cfg(not(target_os = "macos"))]
        {
            return format!("Permission denied for '{}': {err}", path.display());
        }
    }
    format!("Cannot read '{}': {err}", path.display())
}

fn read_dir_entries_with<FSym, FMeta>(
    path: &Path,
    mut get_sym_meta: FSym,
    mut get_target_meta: FMeta,
) -> Result<Vec<DirEntryInfo>, String>
where
    FSym: FnMut(&Path) -> std::io::Result<std::fs::Metadata>,
    FMeta: FnMut(&Path) -> std::io::Result<std::fs::Metadata>,
{
    let read_dir = std::fs::read_dir(path).map_err(|e| format_read_dir_error(path, &e))?;

    let mut entries = Vec::new();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        entries.push(DirEntryInfo {
            name: "..".to_string(),
            path: parent.to_path_buf(),
            is_dir: true,
            is_symlink: false,
            is_hidden: false,
            size: None,
            modified: None,
            metadata_error: None,
        });
    }
    for item in read_dir {
        let dir_entry = match item {
            Ok(entry) => entry,
            Err(err) => {
                entries.push(DirEntryInfo {
                    name: "<unreadable entry>".to_string(),
                    path: path.to_path_buf(),
                    is_dir: false,
                    is_symlink: false,
                    is_hidden: false,
                    size: None,
                    modified: None,
                    metadata_error: Some(err.to_string()),
                });
                continue;
            }
        };

        let entry_path = dir_entry.path();
        let name = dir_entry.file_name().to_string_lossy().into_owned();
        let is_hidden = platform::is_hidden(&entry_path, &name);

        let sym_meta = get_sym_meta(&entry_path);
        match sym_meta {
            Ok(meta) => {
                let is_symlink = meta.file_type().is_symlink();
                // Follow symlinks when deciding whether target is a directory;
                // if the symlink is broken, keep the entry with a warning.
                let (is_dir, size, modified, metadata_error) = if is_symlink {
                    match get_target_meta(&entry_path) {
                        Ok(target_meta) => {
                            let dir = target_meta.is_dir();
                            (
                                dir,
                                if dir { None } else { Some(target_meta.len()) },
                                target_meta.modified().ok(),
                                None,
                            )
                        }
                        Err(err) => (false, None, meta.modified().ok(), Some(err.to_string())),
                    }
                } else {
                    let dir = meta.is_dir();
                    (
                        dir,
                        if dir { None } else { Some(meta.len()) },
                        meta.modified().ok(),
                        None,
                    )
                };

                entries.push(DirEntryInfo {
                    name,
                    path: entry_path,
                    is_dir,
                    is_symlink,
                    is_hidden,
                    size,
                    modified,
                    metadata_error,
                });
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                // Transient temp file disappeared between read_dir() and metadata(); skip cleanly.
                continue;
            }
            Err(err) => {
                entries.push(DirEntryInfo {
                    name,
                    path: entry_path,
                    is_dir: false,
                    is_symlink: false,
                    is_hidden,
                    size: None,
                    modified: None,
                    metadata_error: Some(err.to_string()),
                });
            }
        }
    }

    Ok(entries)
}

/// Extracts the display/sort extension for a file entry (empty for directories or dotfiles without an extra dot).
pub fn entry_extension(entry: &DirEntryInfo) -> &str {
    if entry.is_dir {
        return "";
    }
    Path::new(&entry.name)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
}

/// Sorts directory entries with directories grouped before files.
pub fn sort_entries(entries: &mut [DirEntryInfo], column: SortColumn, ascending: bool) {
    entries.sort_by(|a, b| {
        // Always keep parent navigation entry ".." pinned at the very top.
        match (a.name == "..", b.name == "..") {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (true, true) => return Ordering::Equal,
            (false, false) => {}
        }

        // Always keep directories before files regardless of sort direction.
        match (a.is_dir, b.is_dir) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            _ => {}
        }

        let cmp = match column {
            SortColumn::Name => cmp_name(&a.name, &b.name),
            SortColumn::Extension => {
                cmp_name(entry_extension(a), entry_extension(b)).then_with(|| cmp_name(&a.name, &b.name))
            }
            SortColumn::Size => a.size.cmp(&b.size).then_with(|| cmp_name(&a.name, &b.name)),
            SortColumn::Modified => a
                .modified
                .cmp(&b.modified)
                .then_with(|| cmp_name(&a.name, &b.name)),
        };

        if ascending {
            cmp
        } else {
            cmp.reverse()
        }
    });
}

fn cmp_name(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn read_dir_collects_files_and_dirs() {
        let dir = TempDir::new().expect("tempdir");
        fs::create_dir(dir.path().join("subdir")).expect("mkdir");
        fs::write(dir.path().join("hello.txt"), b"world").expect("write");

        let mut entries = read_dir_entries(dir.path()).expect("read_dir_entries");
        sort_entries(&mut entries, SortColumn::Name, true);

        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].name, "..");
        assert!(entries[0].is_dir);
        assert_eq!(entries[1].name, "subdir");
        assert!(entries[1].is_dir);
        assert_eq!(entries[2].name, "hello.txt");
        assert!(!entries[2].is_dir);
        assert_eq!(entries[2].size, Some(5));
    }

    #[cfg(unix)]
    #[test]
    fn broken_symlink_does_not_abort_directory_read() {
        use std::os::unix::fs::symlink;

        let dir = TempDir::new().expect("tempdir");
        fs::write(dir.path().join("valid.txt"), b"ok").expect("write");
        symlink(
            dir.path().join("nonexistent_target"),
            dir.path().join("broken_link"),
        )
        .expect("symlink");

        let entries = read_dir_entries(dir.path()).expect("read_dir_entries");
        assert_eq!(entries.len(), 3);

        let broken = entries
            .iter()
            .find(|e| e.name == "broken_link")
            .expect("broken link entry");
        assert!(broken.is_symlink);
        assert!(broken.metadata_error.is_some());
    }

    #[test]
    fn sort_keeps_directories_first_even_descending() {
        let dir = TempDir::new().expect("tempdir");
        fs::create_dir(dir.path().join("alpha_dir")).expect("mkdir");
        fs::write(dir.path().join("zeta.txt"), b"12345").expect("write");
        fs::write(dir.path().join("beta.txt"), b"1").expect("write");

        let mut entries = read_dir_entries(dir.path()).expect("read_dir_entries");
        sort_entries(&mut entries, SortColumn::Name, false);

        assert_eq!(entries[0].name, "..");
        assert_eq!(entries[1].name, "alpha_dir");
        assert_eq!(entries[2].name, "zeta.txt");
        assert_eq!(entries[3].name, "beta.txt");
    }

    #[test]
    fn transient_not_found_is_skipped_and_permission_denied_is_recorded() {
        let dir = TempDir::new().expect("tempdir");
        let ok_path = dir.path().join("ok.txt");
        let transient_path = dir.path().join("vanished.tmp");
        let denied_path = dir.path().join("secret.txt");
        fs::write(&ok_path, b"ok").unwrap();
        fs::write(&transient_path, b"tmp").unwrap();
        fs::write(&denied_path, b"secret").unwrap();

        let entries = read_dir_entries_with(
            dir.path(),
            |p| {
                if p == transient_path {
                    Err(std::io::Error::from(std::io::ErrorKind::NotFound))
                } else if p == denied_path {
                    Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
                } else {
                    std::fs::symlink_metadata(p)
                }
            },
            |p| std::fs::metadata(p),
        )
        .expect("read_dir_entries_with");

        assert!(entries.iter().any(|e| e.name == "ok.txt"));
        assert!(
            !entries.iter().any(|e| e.name == "vanished.tmp"),
            "transient NotFound entry should be skipped"
        );
        let denied = entries
            .iter()
            .find(|e| e.name == "secret.txt")
            .expect("PermissionDenied entry should still be listed with warning");
        assert!(denied.metadata_error.is_some());
    }

    #[test]
    fn resolve_user_path_input_handles_dir_file_tilde_and_missing() {
        let home = TempDir::new().expect("tempdir");
        let docs = home.path().join("docs");
        let file = docs.join("readme.md");
        fs::create_dir_all(&docs).unwrap();
        fs::write(&file, b"hi").unwrap();

        // Directory path
        let (dir_res, focus) =
            resolve_user_path_input(&docs.to_string_lossy(), Some(home.path())).unwrap();
        assert_eq!(dir_res, docs);
        assert!(focus.is_none());

        // File path -> resolves to parent dir + focus file
        let (file_dir, file_focus) =
            resolve_user_path_input(&file.to_string_lossy(), Some(home.path())).unwrap();
        assert_eq!(file_dir, docs);
        assert_eq!(file_focus, Some(file));

        // Tilde expansion
        let (tilde_res, _) = resolve_user_path_input("~/docs", Some(home.path())).unwrap();
        assert_eq!(tilde_res, docs);

        // Missing path -> clear error
        assert!(resolve_user_path_input("~/does_not_exist", Some(home.path())).is_err());
    }

    #[test]
    fn resolve_user_path_input_trims_whitespace_and_handles_deep_cjk_spaces() {
        let root = TempDir::new().expect("tempdir");
        let deep_dir = root.path().join("level 1").join("中文 目录 [v2]");
        let deep_file = deep_dir.join("notes (final) #1.txt");
        fs::create_dir_all(&deep_dir).unwrap();
        fs::write(&deep_file, b"ok").unwrap();

        let padded_dir = format!("   {}   ", deep_dir.display());
        let (resolved_dir, focus) = resolve_user_path_input(&padded_dir, Some(root.path())).unwrap();
        assert_eq!(resolved_dir, deep_dir);
        assert!(focus.is_none());

        let (resolved_parent, focus_file) =
            resolve_user_path_input("  ~/level 1/中文 目录 [v2]/notes (final) #1.txt  ", Some(root.path()))
                .unwrap();
        assert_eq!(resolved_parent, deep_dir);
        assert_eq!(focus_file, Some(deep_file));

        assert!(resolve_user_path_input("   ", Some(root.path())).is_err());
    }

    #[test]
    fn entry_extension_and_extension_sort_handle_dirs_dotfiles_and_files() {
        let dir = DirEntryInfo {
            name: "folder.localized".to_string(),
            path: PathBuf::from("/tmp/folder.localized"),
            is_dir: true,
            is_symlink: false,
            is_hidden: false,
            size: None,
            modified: None,
            metadata_error: None,
        };
        let dotfile = DirEntryInfo {
            name: ".gitignore".to_string(),
            path: PathBuf::from("/tmp/.gitignore"),
            is_dir: false,
            is_symlink: false,
            is_hidden: true,
            size: Some(10),
            modified: None,
            metadata_error: None,
        };
        let zip = DirEntryInfo {
            name: "archive.zip".to_string(),
            path: PathBuf::from("/tmp/archive.zip"),
            is_dir: false,
            is_symlink: false,
            is_hidden: false,
            size: Some(200),
            modified: None,
            metadata_error: None,
        };
        let mov = DirEntryInfo {
            name: "clip.MOV".to_string(),
            path: PathBuf::from("/tmp/clip.MOV"),
            is_dir: false,
            is_symlink: false,
            is_hidden: false,
            size: Some(300),
            modified: None,
            metadata_error: None,
        };

        assert_eq!(entry_extension(&dir), "");
        assert_eq!(entry_extension(&dotfile), "");
        assert_eq!(entry_extension(&zip), "zip");
        assert_eq!(entry_extension(&mov), "MOV");

        let mut entries = vec![zip, dir, mov, dotfile];
        sort_entries(&mut entries, SortColumn::Extension, true);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["folder.localized", ".gitignore", "clip.MOV", "archive.zip"]
        );
    }
}
