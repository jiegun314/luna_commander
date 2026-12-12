use std::path::{Path, PathBuf};

/// Returns default initial directories for the left and right panes.
/// Starts in the user's home directory to avoid triggering macOS TCC
/// permission prompts on `~/Desktop` or `~/Documents` at launch.
pub fn default_start_dirs() -> (PathBuf, PathBuf) {
    if let Some(user_dirs) = directories::UserDirs::new() {
        let home = user_dirs.home_dir().to_path_buf();
        return (home.clone(), home);
    }

    let fallback = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    (fallback.clone(), fallback)
}

/// Determines whether a directory entry should be treated as hidden on the current OS.
pub fn is_hidden(path: &Path, name: &str) -> bool {
    #[cfg(unix)]
    {
        let _ = path;
        name.starts_with('.')
    }

    #[cfg(windows)]
    {
        if name.starts_with('.') {
            return true;
        }
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        if let Ok(meta) = std::fs::symlink_metadata(path) {
            return (meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0;
        }
        false
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        name.starts_with('.')
    }
}

/// Single navigation shortcut item displayed in the left sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarEntry {
    pub label: String,
    pub badge: &'static str,
    pub path: PathBuf,
}

/// Grouped sidebar navigation entries for the current OS.
#[derive(Debug, Clone)]
pub struct SidebarSections {
    pub quick_access: Vec<SidebarEntry>,
    pub favorites: Vec<SidebarEntry>,
    pub locations: Vec<SidebarEntry>,
}

/// Builds platform-appropriate sidebar navigation paths without probing
/// TCC-protected directories on disk at startup.
pub fn build_sidebar_sections() -> SidebarSections {
    let home = directories::UserDirs::new()
        .map(|u| u.home_dir().to_path_buf())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"));

    #[cfg(target_os = "windows")]
    let root_path = PathBuf::from(r"C:\");
    #[cfg(not(target_os = "windows"))]
    let root_path = PathBuf::from("/");

    let quick_access = vec![
        SidebarEntry {
            label: "主页".to_string(),
            badge: "H",
            path: home.clone(),
        },
        SidebarEntry {
            label: "此电脑".to_string(),
            badge: "/",
            path: root_path,
        },
    ];

    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut favorites = vec![
        SidebarEntry {
            label: "桌面".to_string(),
            badge: "D",
            path: home.join("Desktop"),
        },
        SidebarEntry {
            label: "文稿".to_string(),
            badge: "F",
            path: home.join("Documents"),
        },
        SidebarEntry {
            label: "下载".to_string(),
            badge: "↓",
            path: home.join("Downloads"),
        },
    ];

    #[cfg(target_os = "macos")]
    {
        favorites.push(SidebarEntry {
            label: "iCloud 云盘".to_string(),
            badge: "C",
            path: home.join("Library/Mobile Documents/com~apple~CloudDocs"),
        });
    }

    let mut locations = Vec::new();
    #[cfg(target_os = "macos")]
    {
        locations.push(SidebarEntry {
            label: "应用程序".to_string(),
            badge: "A",
            path: PathBuf::from("/Applications"),
        });
        locations.push(SidebarEntry {
            label: "外接卷".to_string(),
            badge: "V",
            path: PathBuf::from("/Volumes"),
        });
    }
    #[cfg(target_os = "windows")]
    {
        locations.push(SidebarEntry {
            label: "应用程序".to_string(),
            badge: "A",
            path: PathBuf::from(r"C:\Program Files"),
        });
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        locations.push(SidebarEntry {
            label: "应用程序".to_string(),
            badge: "A",
            path: PathBuf::from("/usr/bin"),
        });
        locations.push(SidebarEntry {
            label: "挂载点".to_string(),
            badge: "V",
            path: PathBuf::from("/mnt"),
        });
    }

    if let Some(proj) = directories::ProjectDirs::from("com", "lunacommander", "LunaCommander") {
        locations.push(SidebarEntry {
            label: "应用数据".to_string(),
            badge: "⚙",
            path: proj.config_dir().to_path_buf(),
        });
    }

    SidebarSections {
        quick_access,
        favorites,
        locations,
    }
}

/// Opens a file using the operating system's default application handler.
pub fn open_with_system(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("/usr/bin/open")
        .arg(path)
        .spawn();

    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("cmd")
        .args(["/C", "start", ""])
        .arg(path)
        .spawn();

    #[cfg(all(unix, not(target_os = "macos")))]
    let status = std::process::Command::new("xdg-open").arg(path).spawn();

    status
        .map(|_| ())
        .map_err(|e| format!("Failed to open '{}': {e}", path.display()))
}

/// Opens an HTTP/HTTPS URL in the operating system's default web browser.
pub fn open_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(format!("Unsupported URL scheme: '{url}'"));
    }

    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("/usr/bin/open")
        .arg(url)
        .spawn();

    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("cmd")
        .args(["/C", "start", ""])
        .arg(url)
        .spawn();

    #[cfg(all(unix, not(target_os = "macos")))]
    let status = std::process::Command::new("xdg-open").arg(url).spawn();

    status
        .map(|_| ())
        .map_err(|e| format!("Failed to open URL '{url}': {e}"))
}

/// Returns the user's Downloads directory (falling back to temp dir if unavailable).
pub fn default_downloads_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(Path::to_path_buf))
        .unwrap_or_else(std::env::temp_dir)
}

/// Returns available disk space (in bytes) for the volume containing `path`.
pub fn disk_available_bytes(path: &Path) -> Option<u64> {
    let mut probe = path;
    while !probe.exists() {
        probe = probe.parent()?;
    }

    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let c_path = CString::new(probe.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        if rc != 0 {
            return None;
        }
        let block_size = if stat.f_frsize > 0 {
            stat.f_frsize as u64
        } else {
            stat.f_bsize as u64
        };
        Some((stat.f_bavail as u64).saturating_mul(block_size))
    }

    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(
                lp_directory_name: *const u16,
                lp_free_bytes_available_to_caller: *mut u64,
                lp_total_number_of_bytes: *mut u64,
                lp_total_number_of_free_bytes: *mut u64,
            ) -> i32;
        }

        let wide: Vec<u16> = probe
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_available: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok != 0 {
            Some(free_available)
        } else {
            None
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::disk_available_bytes;

    #[test]
    fn disk_available_bytes_returns_value_for_temp_dir() {
        let dir = std::env::temp_dir();
        let free = disk_available_bytes(&dir);
        assert!(free.is_some());
    }
}
