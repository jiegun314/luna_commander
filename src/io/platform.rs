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
    pub badge: String,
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
            badge: "H".to_string(),
            path: home.clone(),
        },
        SidebarEntry {
            label: "此电脑".to_string(),
            badge: "/".to_string(),
            path: root_path,
        },
    ];

    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut favorites = vec![
        SidebarEntry {
            label: "桌面".to_string(),
            badge: "D".to_string(),
            path: home.join("Desktop"),
        },
        SidebarEntry {
            label: "文稿".to_string(),
            badge: "F".to_string(),
            path: home.join("Documents"),
        },
        SidebarEntry {
            label: "下载".to_string(),
            badge: "↓".to_string(),
            path: home.join("Downloads"),
        },
    ];

    #[cfg(target_os = "macos")]
    {
        favorites.push(SidebarEntry {
            label: "iCloud 云盘".to_string(),
            badge: "C".to_string(),
            path: home.join("Library/Mobile Documents/com~apple~CloudDocs"),
        });
    }

    let mut locations = Vec::new();
    #[cfg(target_os = "macos")]
    {
        locations.push(SidebarEntry {
            label: "应用程序".to_string(),
            badge: "A".to_string(),
            path: PathBuf::from("/Applications"),
        });
        locations.push(SidebarEntry {
            label: "外接卷".to_string(),
            badge: "V".to_string(),
            path: PathBuf::from("/Volumes"),
        });
    }
    #[cfg(target_os = "windows")]
    {
        locations.push(SidebarEntry {
            label: "应用程序".to_string(),
            badge: "A".to_string(),
            path: PathBuf::from(r"C:\Program Files"),
        });
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        locations.push(SidebarEntry {
            label: "应用程序".to_string(),
            badge: "A".to_string(),
            path: PathBuf::from("/usr/bin"),
        });
        locations.push(SidebarEntry {
            label: "挂载点".to_string(),
            badge: "V".to_string(),
            path: PathBuf::from("/mnt"),
        });
    }

    if let Some(proj) = directories::ProjectDirs::from("com", "lunacommander", "LunaCommander") {
        locations.push(SidebarEntry {
            label: "应用数据".to_string(),
            badge: "⚙".to_string(),
            path: proj.config_dir().to_path_buf(),
        });
    }

    SidebarSections {
        quick_access,
        favorites,
        locations,
    }
}

/// Opens a file path or URL on Windows via `ShellExecuteW` so no console/PowerShell/Terminal
/// window ever flashes on launch (unlike spawning `cmd.exe /C start`).
#[cfg(target_os = "windows")]
fn shell_execute_open(target: &std::ffi::OsStr) -> Result<(), String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    const SW_SHOWNORMAL: i32 = 1;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }

    let op: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let file: Vec<u16> = target.encode_wide().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW failed with code {result}"))
    }
}

/// Opens a file using the operating system's default application handler.
pub fn open_with_system(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open '{}': {e}", path.display()))
    }

    #[cfg(target_os = "windows")]
    {
        shell_execute_open(path.as_os_str())
            .map_err(|e| format!("Failed to open '{}': {e}", path.display()))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open '{}': {e}", path.display()))
    }
}

/// Opens an OS terminal emulator rooted at `dir`.
pub fn open_terminal_in_dir(dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("目录不存在: '{}'", dir.display()));
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .args(["-a", "Terminal"])
            .arg(dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("无法打开 Terminal: {e}"))
    }

    #[cfg(target_os = "windows")]
    {
        if std::process::Command::new("wt.exe")
            .arg("-d")
            .arg(dir)
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
        std::process::Command::new("cmd.exe")
            .args(["/C", "start", "cmd.exe", "/K", "cd", "/D"])
            .arg(dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("无法打开命令提示符: {e}"))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dir_str = dir.to_string_lossy().into_owned();
        let candidates: [(&str, Vec<String>); 6] = [
            ("x-terminal-emulator", vec![]),
            (
                "gnome-terminal",
                vec![format!("--working-directory={dir_str}")],
            ),
            ("konsole", vec!["--workdir".to_string(), dir_str.clone()]),
            (
                "xfce4-terminal",
                vec![format!("--working-directory={dir_str}")],
            ),
            ("kitty", vec!["--directory".to_string(), dir_str.clone()]),
            (
                "alacritty",
                vec!["--working-directory".to_string(), dir_str],
            ),
        ];
        for (bin, args) in candidates {
            let mut cmd = std::process::Command::new(bin);
            cmd.current_dir(dir);
            for arg in args {
                cmd.arg(arg);
            }
            if cmd.spawn().is_ok() {
                return Ok(());
            }
        }
        Err("未找到可用的系统终端程序".to_string())
    }
}

/// Opens an HTTP/HTTPS URL in the operating system's default web browser.
pub fn open_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(format!("Unsupported URL scheme: '{url}'"));
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open URL '{url}': {e}"))
    }

    #[cfg(target_os = "windows")]
    {
        shell_execute_open(std::ffi::OsStr::new(url))
            .map_err(|e| format!("Failed to open URL '{url}': {e}"))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open URL '{url}': {e}"))
    }
}

/// Returns the user's Downloads directory (falling back to temp dir if unavailable).
pub fn default_downloads_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(Path::to_path_buf))
        .unwrap_or_else(std::env::temp_dir)
}

/// Capacity snapshot (in bytes) for the volume containing a given path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpaceInfo {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
}

impl DiskSpaceInfo {
    /// Clamped disk occupancy ratio in `0.0..=1.0`.
    pub fn usage_ratio(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.used_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
        }
    }
}

/// Queries total, used, and available disk space (in bytes) for the volume containing `path`.
pub fn disk_space_info(path: &Path) -> Option<DiskSpaceInfo> {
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
        #[allow(clippy::unnecessary_cast)]
        let total_bytes = (stat.f_blocks as u64).saturating_mul(block_size);
        if total_bytes == 0 {
            return None;
        }
        #[allow(clippy::unnecessary_cast)]
        let available_bytes = (stat.f_bavail as u64)
            .saturating_mul(block_size)
            .min(total_bytes);
        let used_bytes = total_bytes.saturating_sub(available_bytes);
        Some(DiskSpaceInfo {
            total_bytes,
            used_bytes,
            available_bytes,
        })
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
        let mut total_bytes: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_available,
                &mut total_bytes,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 && total_bytes > 0 {
            let available_bytes = free_available.min(total_bytes);
            let used_bytes = total_bytes.saturating_sub(available_bytes);
            Some(DiskSpaceInfo {
                total_bytes,
                used_bytes,
                available_bytes,
            })
        } else {
            None
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

/// Snapshot of active local network interface details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkInfo {
    pub ip_address: String,
    pub subnet_mask: String,
    pub gateway: String,
    pub dns: String,
}

impl Default for NetworkInfo {
    fn default() -> Self {
        Self {
            ip_address: "-".to_string(),
            subnet_mask: "-".to_string(),
            gateway: "-".to_string(),
            dns: "-".to_string(),
        }
    }
}

/// Queries the current device's IPv4 address, subnet mask, default gateway, and DNS servers.
pub fn read_network_info() -> NetworkInfo {
    #[cfg(target_os = "macos")]
    {
        let mut info = NetworkInfo::default();
        let route_out = std::process::Command::new("route")
            .args(["-n", "get", "default"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .unwrap_or_default();
        let (iface, gw) = parse_macos_route(&route_out);
        if let Some(gw) = gw {
            info.gateway = gw;
        }

        let candidates: Vec<String> = match iface {
            Some(i) => vec![i],
            None => vec!["en0".to_string(), "en1".to_string()],
        };
        for dev in candidates {
            if let Ok(out) = std::process::Command::new("ifconfig").arg(&dev).output()
                && let Ok(text) = String::from_utf8(out.stdout)
            {
                let (ip, mask) = parse_macos_ifconfig_inet(&text);
                if let Some(ip) = ip {
                    info.ip_address = ip;
                    if let Some(mask) = mask {
                        info.subnet_mask = mask;
                    }
                    break;
                }
            }
        }

        let mut dns_list = std::process::Command::new("scutil")
            .arg("--dns")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| parse_scutil_dns(&s))
            .unwrap_or_default();
        if dns_list.is_empty()
            && let Ok(resolv) = std::fs::read_to_string("/etc/resolv.conf")
        {
            dns_list = parse_resolv_conf_dns(&resolv);
        }
        if !dns_list.is_empty() {
            info.dns = dns_list.into_iter().take(2).collect::<Vec<_>>().join(", ");
        }
        info
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Force UTF-8 output (code page 65001) so localized labels such as Chinese
        // `子网掩码` / `默认网关` / `DNS 服务器` are not garbled by CP936/GBK bytes.
        let out = std::process::Command::new("cmd")
            .args(["/d", "/s", "/c", "chcp 65001 >nul && ipconfig /all"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .or_else(|_| {
                std::process::Command::new("ipconfig")
                    .arg("/all")
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
            });
        match out {
            Ok(o) => {
                let text = String::from_utf8_lossy(&o.stdout);
                parse_windows_ipconfig(&text)
            }
            Err(_) => NetworkInfo::default(),
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut info = NetworkInfo::default();
        let route_out = std::process::Command::new("ip")
            .args(["route", "show", "default"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .unwrap_or_default();
        let (gw, iface) = parse_linux_ip_route(&route_out);
        if let Some(gw) = gw {
            info.gateway = gw;
        }
        if let Some(dev) = iface
            && let Ok(out) = std::process::Command::new("ip")
                .args(["-4", "addr", "show", "dev", &dev])
                .output()
            && let Ok(text) = String::from_utf8(out.stdout)
        {
            let (ip, mask) = parse_linux_ip_addr(&text);
            if let Some(ip) = ip {
                info.ip_address = ip;
            }
            if let Some(mask) = mask {
                info.subnet_mask = mask;
            }
        }
        if let Ok(resolv) = std::fs::read_to_string("/etc/resolv.conf") {
            let dns_list = parse_resolv_conf_dns(&resolv);
            if !dns_list.is_empty() {
                info.dns = dns_list.into_iter().take(2).collect::<Vec<_>>().join(", ");
            }
        }
        info
    }

    #[cfg(not(any(unix, windows)))]
    {
        NetworkInfo::default()
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn hex_mask_to_dotted(hex: &str) -> Option<String> {
    let trimmed = hex.trim().strip_prefix("0x").or_else(|| hex.trim().strip_prefix("0X")).unwrap_or(hex.trim());
    let val = u32::from_str_radix(trimmed, 16).ok()?;
    let [a, b, c, d] = val.to_be_bytes();
    Some(format!("{a}.{b}.{c}.{d}"))
}

#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn cidr_prefix_to_mask(prefix: u32) -> Option<String> {
    if prefix > 32 {
        return None;
    }
    let val: u32 = if prefix == 0 { 0 } else { !0u32 << (32 - prefix) };
    let [a, b, c, d] = val.to_be_bytes();
    Some(format!("{a}.{b}.{c}.{d}"))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_macos_route(output: &str) -> (Option<String>, Option<String>) {
    let mut iface = None;
    let mut gateway = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("interface:") {
            let val = rest.trim();
            if !val.is_empty() {
                iface = Some(val.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("gateway:") {
            let val = rest.trim();
            if !val.is_empty() {
                gateway = Some(val.to_string());
            }
        }
    }
    (iface, gateway)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_macos_ifconfig_inet(output: &str) -> (Option<String>, Option<String>) {
    for line in output.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.first() == Some(&"inet")
            && let Some(ip) = parts.get(1)
            && *ip != "127.0.0.1"
        {
            let mask = parts
                .windows(2)
                .find(|w| w[0] == "netmask")
                .and_then(|w| hex_mask_to_dotted(w[1]));
            return (Some((*ip).to_string()), mask);
        }
    }
    (None, None)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_scutil_dns(output: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_resolver_1 = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("resolver #") {
            in_resolver_1 = trimmed == "resolver #1";
            continue;
        }
        if in_resolver_1
            && let Some(rest) = trimmed.strip_prefix("nameserver[")
            && let Some((_, addr)) = rest.split_once(':')
        {
            let ip = addr.trim().to_string();
            if !ip.is_empty() && !out.contains(&ip) {
                out.push(ip);
            }
        }
    }
    if out.is_empty() {
        for line in output.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("nameserver[")
                && let Some((_, addr)) = rest.split_once(':')
            {
                let ip = addr.trim().to_string();
                if !ip.is_empty() && !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
    }
    out
}

#[cfg_attr(not(unix), allow(dead_code))]
fn parse_resolv_conf_dns(output: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        if parts.next() == Some("nameserver")
            && let Some(ip) = parts.next()
        {
            let s = ip.to_string();
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn parse_linux_ip_route(output: &str) -> (Option<String>, Option<String>) {
    let line = output.lines().next().unwrap_or("");
    let parts: Vec<&str> = line.split_whitespace().collect();
    let gw = parts
        .windows(2)
        .find(|w| w[0] == "via")
        .map(|w| w[1].to_string());
    let dev = parts
        .windows(2)
        .find(|w| w[0] == "dev")
        .map(|w| w[1].to_string());
    (gw, dev)
}

#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn parse_linux_ip_addr(output: &str) -> (Option<String>, Option<String>) {
    for line in output.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.first() == Some(&"inet")
            && let Some(cidr) = parts.get(1)
            && let Some((ip, prefix)) = cidr.split_once('/')
            && ip != "127.0.0.1"
        {
            let mask = prefix.parse::<u32>().ok().and_then(cidr_prefix_to_mask);
            return (Some(ip.to_string()), mask);
        }
    }
    (None, None)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn extract_ipv4_token(text: &str) -> Option<String> {
    for raw in text.split_whitespace() {
        let cleaned = raw
            .trim_end_matches("(Preferred)")
            .trim_end_matches("(首选)")
            .trim_matches(|c: char| !c.is_ascii_digit() && c != '.');
        let octets: Vec<&str> = cleaned.split('.').collect();
        if octets.len() == 4 && octets.iter().all(|o| o.parse::<u8>().is_ok()) {
            return Some(cleaned.to_string());
        }
    }
    None
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_windows_ipconfig(output: &str) -> NetworkInfo {
    let mut best: Option<NetworkInfo> = None;
    let mut cur = NetworkInfo::default();
    let mut has_ip = false;
    let mut in_dns = false;
    let mut in_gateway = false;
    let mut dns_list: Vec<String> = Vec::new();

    let flush = |best: &mut Option<NetworkInfo>, cur: &mut NetworkInfo, has_ip: bool, dns_list: &mut Vec<String>| {
        if has_ip {
            if !dns_list.is_empty() {
                cur.dns = dns_list.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
            }
            let cur_has_gw = cur.gateway != "-";
            let replace = match best {
                None => true,
                Some(prev) => prev.gateway == "-" && cur_has_gw,
            };
            if replace {
                *best = Some(cur.clone());
            }
        }
        *cur = NetworkInfo::default();
        dns_list.clear();
    };

    for line in output.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') && !line.trim().is_empty() {
            flush(&mut best, &mut cur, has_ip, &mut dns_list);
            has_ip = false;
            in_dns = false;
            in_gateway = false;
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            in_dns = false;
            in_gateway = false;
            continue;
        }
        if let Some((key, val)) = trimmed.split_once(':') {
            in_dns = false;
            in_gateway = false;
            let k = key.trim();
            if k.contains("IPv4") {
                if let Some(ip) = extract_ipv4_token(val) {
                    cur.ip_address = ip;
                    has_ip = true;
                }
            } else if k.contains("Subnet Mask") || k.contains("子网掩码") {
                if let Some(mask) = extract_ipv4_token(val) {
                    cur.subnet_mask = mask;
                }
            } else if k.contains("Default Gateway") || k.contains("默认网关") {
                in_gateway = true;
                if let Some(gw) = extract_ipv4_token(val) {
                    cur.gateway = gw;
                }
            } else if k.contains("DNS Servers")
                || k.contains("DNS 服务器")
                || (k.contains("DNS")
                    && !k.contains("Suffix")
                    && !k.contains("后缀")
                    && !k.contains("Dynamic")
                    && !k.contains("动态"))
            {
                in_dns = true;
                if let Some(dns) = extract_ipv4_token(val)
                    && !dns_list.contains(&dns)
                {
                    dns_list.push(dns);
                }
            }
        } else if in_gateway && cur.gateway == "-" {
            if let Some(gw) = extract_ipv4_token(trimmed) {
                cur.gateway = gw;
            }
        } else if in_dns
            && let Some(dns) = extract_ipv4_token(trimmed)
            && !dns_list.contains(&dns)
        {
            dns_list.push(dns);
        }
    }
    flush(&mut best, &mut cur, has_ip, &mut dns_list);
    best.unwrap_or_default()
}

/// Outcome of attempting to start a native OS drag-out session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeDragOutcome {
    Started,
    Unsupported,
    Failed(String),
}

#[cfg(target_os = "macos")]
mod native_drag {
    use super::NativeDragOutcome;
    use objc2::encode::{Encode, Encoding, RefEncode};
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, define_class, msg_send, MainThreadMarker, MainThreadOnly};
    use objc2_foundation::{NSObject, NSString};
    use raw_window_handle::RawWindowHandle;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    const NS_DRAG_OPERATION_COPY: usize = 1;
    const NS_DRAG_OPERATION_MOVE: usize = 16;

    static NATIVE_DRAG_MOVED: AtomicBool = AtomicBool::new(false);
    static DRAG_REPAINT_CTX: OnceLock<egui::Context> = OnceLock::new();

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSRect {
        origin: NSPoint,
        size: NSSize,
    }

    unsafe impl Encode for NSPoint {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }
    unsafe impl RefEncode for NSPoint {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }
    unsafe impl Encode for NSSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }
    unsafe impl RefEncode for NSSize {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }
    unsafe impl Encode for NSRect {
        const ENCODING: Encoding =
            Encoding::Struct("CGRect", &[NSPoint::ENCODING, NSSize::ENCODING]);
    }
    unsafe impl RefEncode for NSRect {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "LunaNativeDragSource"]
        struct NativeDragSource;

        impl NativeDragSource {
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn source_operation_mask(&self, _session: &AnyObject, _context: isize) -> usize {
                NS_DRAG_OPERATION_COPY | NS_DRAG_OPERATION_MOVE
            }

            #[unsafe(method(draggingSession:endedAtPoint:operation:))]
            fn ended_at_point(&self, _session: &AnyObject, _point: NSPoint, operation: usize) {
                if (operation & NS_DRAG_OPERATION_MOVE) != 0 {
                    NATIVE_DRAG_MOVED.store(true, Ordering::Release);
                    if let Some(ctx) = DRAG_REPAINT_CTX.get() {
                        ctx.request_repaint();
                    }
                }
            }
        }
    );

    impl NativeDragSource {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            unsafe { msg_send![Self::alloc(mtm), init] }
        }
    }

    pub fn take_moved_flag() -> bool {
        NATIVE_DRAG_MOVED.swap(false, Ordering::AcqRel)
    }

    pub fn start_file_drag(
        ctx: &egui::Context,
        raw_handle: RawWindowHandle,
        paths: &[PathBuf],
    ) -> NativeDragOutcome {
        if paths.is_empty() {
            return NativeDragOutcome::Failed("没有可拖出的文件".to_string());
        }
        let RawWindowHandle::AppKit(handle) = raw_handle else {
            return NativeDragOutcome::Unsupported;
        };
        let Some(mtm) = MainThreadMarker::new() else {
            return NativeDragOutcome::Failed("必须在主线程发起系统拖放".to_string());
        };
        let _ = DRAG_REPAINT_CTX.set(ctx.clone());

        unsafe {
            let ns_view: *mut AnyObject = handle.ns_view.as_ptr().cast();
            if ns_view.is_null() {
                return NativeDragOutcome::Failed("无法获取原生窗口视图".to_string());
            }
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let event: *mut AnyObject = msg_send![app, currentEvent];
            if event.is_null() {
                return NativeDragOutcome::Failed("无法获取当前鼠标拖拽事件".to_string());
            }

            let win_loc: NSPoint = msg_send![event, locationInWindow];
            let null_view: *const AnyObject = std::ptr::null();
            let view_loc: NSPoint = msg_send![ns_view, convertPoint: win_loc, fromView: null_view];

            let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let arr: *mut AnyObject = msg_send![class!(NSMutableArray), arrayWithCapacity: paths.len()];

            for (idx, path) in paths.iter().enumerate() {
                let ns_path = NSString::from_str(&path.to_string_lossy());
                let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: &*ns_path];
                if url.is_null() {
                    continue;
                }
                let item_alloc: *mut AnyObject = msg_send![class!(NSDraggingItem), alloc];
                let item: *mut AnyObject = msg_send![item_alloc, initWithPasteboardWriter: url];
                if item.is_null() {
                    continue;
                }
                let icon: *mut AnyObject = msg_send![ws, iconForFile: &*ns_path];
                let offset = (idx.min(4) as f64) * 5.0;
                let drag_rect = NSRect {
                    origin: NSPoint {
                        x: view_loc.x - 16.0 + offset,
                        y: view_loc.y - 16.0 - offset,
                    },
                    size: NSSize {
                        width: 32.0,
                        height: 32.0,
                    },
                };
                let _: () = msg_send![item, setDraggingFrame: drag_rect, contents: icon];
                let _: () = msg_send![arr, addObject: item];
            }

            let count: usize = msg_send![arr, count];
            if count == 0 {
                return NativeDragOutcome::Failed("未能构建拖放文件项".to_string());
            }

            // Retain drag source across the AppKit session lifetime.
            let source = NativeDragSource::new(mtm);
            let source_ptr: *const AnyObject = Retained::as_ptr(&source).cast();
            let session: *mut AnyObject = msg_send![
                ns_view,
                beginDraggingSessionWithItems: arr,
                event: event,
                source: source_ptr
            ];
            if session.is_null() {
                return NativeDragOutcome::Failed("系统拖放会话启动失败".to_string());
            }
            // Keep source object alive for the active macOS dragging session.
            let _ = Retained::into_raw(source);
            NativeDragOutcome::Started
        }
    }
}

#[cfg(target_os = "windows")]
mod native_drag_windows {
    use super::NativeDragOutcome;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    static NATIVE_DRAG_MOVED: AtomicBool = AtomicBool::new(false);

    type HRESULT = i32;
    const S_OK: HRESULT = 0;
    const S_FALSE: HRESULT = 1;
    const E_NOTIMPL: HRESULT = 0x8000_4001u32 as i32;
    const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;
    const E_POINTER: HRESULT = 0x8000_4003u32 as i32;
    const E_OUTOFMEMORY: HRESULT = 0x8007_000Eu32 as i32;
    const DV_E_FORMATETC: HRESULT = 0x8004_0064u32 as i32;
    const OLE_E_ADVISENOTSUPPORTED: HRESULT = 0x8004_0003u32 as i32;
    const DATA_S_SAMEFORMATETC: HRESULT = 0x0004_0130;
    const DRAGDROP_S_DROP: HRESULT = 0x0004_0100;
    const DRAGDROP_S_CANCEL: HRESULT = 0x0004_0101;
    const DRAGDROP_S_USEDEFAULTCURSORS: HRESULT = 0x0004_0102;

    const CF_HDROP: u16 = 15;
    const DVASPECT_CONTENT: u32 = 1;
    const TYMED_HGLOBAL: u32 = 1;
    const DATADIR_GET: u32 = 1;
    const GMEM_MOVEABLE_ZERO: u32 = 0x0042;
    const DROPEFFECT_COPY: u32 = 1;
    const DROPEFFECT_MOVE: u32 = 2;
    const MK_LBUTTON: u32 = 0x0001;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct GUID {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const IID_IUNKNOWN: GUID = GUID {
        data1: 0x0000_0000,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IDATAOBJECT: GUID = GUID {
        data1: 0x0000_010E,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IDROPSOURCE: GUID = GUID {
        data1: 0x0000_0121,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    #[repr(C)]
    struct DROPFILES {
        p_files: u32,
        pt_x: i32,
        pt_y: i32,
        f_nc: i32,
        f_wide: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FORMATETC {
        cf_format: u16,
        ptd: *mut c_void,
        dw_aspect: u32,
        lindex: i32,
        tymed: u32,
    }

    #[repr(C)]
    struct STGMEDIUM {
        tymed: u32,
        h_global: *mut c_void,
        p_unk_for_release: *mut c_void,
    }

    #[repr(C)]
    struct DropSourceVtbl {
        query_interface:
            unsafe extern "system" fn(*mut DropSource, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut DropSource) -> u32,
        release: unsafe extern "system" fn(*mut DropSource) -> u32,
        query_continue_drag: unsafe extern "system" fn(*mut DropSource, i32, u32) -> HRESULT,
        give_feedback: unsafe extern "system" fn(*mut DropSource, u32) -> HRESULT,
    }

    #[repr(C)]
    struct DropSource {
        vtbl: *const DropSourceVtbl,
        refs: AtomicU32,
    }

    #[repr(C)]
    struct DataObjectVtbl {
        query_interface:
            unsafe extern "system" fn(*mut DataObject, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut DataObject) -> u32,
        release: unsafe extern "system" fn(*mut DataObject) -> u32,
        get_data:
            unsafe extern "system" fn(*mut DataObject, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
        get_data_here:
            unsafe extern "system" fn(*mut DataObject, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
        query_get_data: unsafe extern "system" fn(*mut DataObject, *const FORMATETC) -> HRESULT,
        get_canonical_format_etc:
            unsafe extern "system" fn(*mut DataObject, *const FORMATETC, *mut FORMATETC) -> HRESULT,
        set_data: unsafe extern "system" fn(
            *mut DataObject,
            *const FORMATETC,
            *const STGMEDIUM,
            i32,
        ) -> HRESULT,
        enum_format_etc:
            unsafe extern "system" fn(*mut DataObject, u32, *mut *mut c_void) -> HRESULT,
        d_advise: unsafe extern "system" fn(
            *mut DataObject,
            *const FORMATETC,
            u32,
            *mut c_void,
            *mut u32,
        ) -> HRESULT,
        d_unadvise: unsafe extern "system" fn(*mut DataObject, u32) -> HRESULT,
        enum_d_advise: unsafe extern "system" fn(*mut DataObject, *mut *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    struct DataObject {
        vtbl: *const DataObjectVtbl,
        refs: AtomicU32,
        payload: Vec<u8>,
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn OleInitialize(pv_reserved: *mut c_void) -> HRESULT;
        fn OleUninitialize();
        fn DoDragDrop(
            p_data_obj: *mut c_void,
            p_drop_source: *mut c_void,
            dw_ok_effects: u32,
            pdw_effect: *mut u32,
        ) -> HRESULT;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
        fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(h_mem: *mut c_void) -> i32;
        fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHCreateStdEnumFmtEtc(
            cfmt: u32,
            afmt: *const FORMATETC,
            ppenum_format_etc: *mut *mut c_void,
        ) -> HRESULT;
    }

    fn hdrop_formatetc() -> FORMATETC {
        FORMATETC {
            cf_format: CF_HDROP,
            ptd: std::ptr::null_mut(),
            dw_aspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL,
        }
    }

    fn build_dropfiles_payload(paths: &[PathBuf]) -> Vec<u8> {
        let header = DROPFILES {
            p_files: size_of::<DROPFILES>() as u32,
            pt_x: 0,
            pt_y: 0,
            f_nc: 0,
            f_wide: 1,
        };
        let mut bytes = Vec::with_capacity(size_of::<DROPFILES>() + paths.len() * 64 + 2);
        let header_bytes = unsafe {
            std::slice::from_raw_parts(
                (&header as *const DROPFILES).cast::<u8>(),
                size_of::<DROPFILES>(),
            )
        };
        bytes.extend_from_slice(header_bytes);
        for p in paths {
            for unit in p.as_os_str().encode_wide() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes.extend_from_slice(&0u16.to_le_bytes());
        }
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes
    }

    fn alloc_hglobal_copy(data: &[u8]) -> *mut c_void {
        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE_ZERO, data.len());
            if hmem.is_null() {
                return std::ptr::null_mut();
            }
            let ptr = GlobalLock(hmem);
            if ptr.is_null() {
                GlobalFree(hmem);
                return std::ptr::null_mut();
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), ptr.cast::<u8>(), data.len());
            GlobalUnlock(hmem);
            hmem
        }
    }

    unsafe extern "system" fn ds_qi(
        this: *mut DropSource,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() || riid.is_null() {
            return E_POINTER;
        }
        let iid = unsafe { *riid };
        if iid == IID_IUNKNOWN || iid == IID_IDROPSOURCE {
            unsafe {
                *ppv = this.cast::<c_void>();
                (*this).refs.fetch_add(1, Ordering::AcqRel);
            }
            S_OK
        } else {
            unsafe {
                *ppv = std::ptr::null_mut();
            }
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn ds_add_ref(this: *mut DropSource) -> u32 {
        unsafe { (*this).refs.fetch_add(1, Ordering::AcqRel) + 1 }
    }

    unsafe extern "system" fn ds_release(this: *mut DropSource) -> u32 {
        unsafe {
            let prev = (*this).refs.fetch_sub(1, Ordering::AcqRel);
            if prev == 1 {
                drop(Box::from_raw(this));
            }
            prev.saturating_sub(1)
        }
    }

    unsafe extern "system" fn ds_query_continue(
        _this: *mut DropSource,
        f_escape_pressed: i32,
        grf_key_state: u32,
    ) -> HRESULT {
        if f_escape_pressed != 0 {
            DRAGDROP_S_CANCEL
        } else if (grf_key_state & MK_LBUTTON) == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    unsafe extern "system" fn ds_give_feedback(_this: *mut DropSource, _dw_effect: u32) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }

    static DROP_SOURCE_VTBL: DropSourceVtbl = DropSourceVtbl {
        query_interface: ds_qi,
        add_ref: ds_add_ref,
        release: ds_release,
        query_continue_drag: ds_query_continue,
        give_feedback: ds_give_feedback,
    };

    unsafe extern "system" fn do_qi(
        this: *mut DataObject,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() || riid.is_null() {
            return E_POINTER;
        }
        let iid = unsafe { *riid };
        if iid == IID_IUNKNOWN || iid == IID_IDATAOBJECT {
            unsafe {
                *ppv = this.cast::<c_void>();
                (*this).refs.fetch_add(1, Ordering::AcqRel);
            }
            S_OK
        } else {
            unsafe {
                *ppv = std::ptr::null_mut();
            }
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn do_add_ref(this: *mut DataObject) -> u32 {
        unsafe { (*this).refs.fetch_add(1, Ordering::AcqRel) + 1 }
    }

    unsafe extern "system" fn do_release(this: *mut DataObject) -> u32 {
        unsafe {
            let prev = (*this).refs.fetch_sub(1, Ordering::AcqRel);
            if prev == 1 {
                drop(Box::from_raw(this));
            }
            prev.saturating_sub(1)
        }
    }

    fn matches_hdrop(fmt: &FORMATETC) -> bool {
        fmt.cf_format == CF_HDROP
            && fmt.dw_aspect == DVASPECT_CONTENT
            && (fmt.tymed & TYMED_HGLOBAL) != 0
    }

    unsafe extern "system" fn do_get_data(
        this: *mut DataObject,
        pformatetc_in: *const FORMATETC,
        pmedium: *mut STGMEDIUM,
    ) -> HRESULT {
        if pformatetc_in.is_null() || pmedium.is_null() {
            return E_POINTER;
        }
        let fmt = unsafe { &*pformatetc_in };
        if !matches_hdrop(fmt) {
            return DV_E_FORMATETC;
        }
        let hmem = unsafe { alloc_hglobal_copy(&(*this).payload) };
        if hmem.is_null() {
            return E_OUTOFMEMORY;
        }
        unsafe {
            *pmedium = STGMEDIUM {
                tymed: TYMED_HGLOBAL,
                h_global: hmem,
                p_unk_for_release: std::ptr::null_mut(),
            };
        }
        S_OK
    }

    unsafe extern "system" fn do_get_data_here(
        _this: *mut DataObject,
        _pformatetc: *const FORMATETC,
        _pmedium: *mut STGMEDIUM,
    ) -> HRESULT {
        E_NOTIMPL
    }

    unsafe extern "system" fn do_query_get_data(
        _this: *mut DataObject,
        pformatetc: *const FORMATETC,
    ) -> HRESULT {
        if pformatetc.is_null() {
            return E_POINTER;
        }
        if matches_hdrop(unsafe { &*pformatetc }) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    unsafe extern "system" fn do_get_canonical_format_etc(
        _this: *mut DataObject,
        _pformatetc_in: *const FORMATETC,
        pformatetc_out: *mut FORMATETC,
    ) -> HRESULT {
        if !pformatetc_out.is_null() {
            unsafe {
                (*pformatetc_out).ptd = std::ptr::null_mut();
            }
        }
        DATA_S_SAMEFORMATETC
    }

    unsafe extern "system" fn do_set_data(
        _this: *mut DataObject,
        _pformatetc: *const FORMATETC,
        _pmedium: *const STGMEDIUM,
        _f_release: i32,
    ) -> HRESULT {
        E_NOTIMPL
    }

    unsafe extern "system" fn do_enum_format_etc(
        _this: *mut DataObject,
        dw_direction: u32,
        ppenum: *mut *mut c_void,
    ) -> HRESULT {
        if ppenum.is_null() {
            return E_POINTER;
        }
        if dw_direction != DATADIR_GET {
            unsafe {
                *ppenum = std::ptr::null_mut();
            }
            return E_NOTIMPL;
        }
        let fmt = hdrop_formatetc();
        unsafe { SHCreateStdEnumFmtEtc(1, &fmt, ppenum) }
    }

    unsafe extern "system" fn do_d_advise(
        _this: *mut DataObject,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _p_adv_sink: *mut c_void,
        _pdw_connection: *mut u32,
    ) -> HRESULT {
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe extern "system" fn do_d_unadvise(_this: *mut DataObject, _dw_conn: u32) -> HRESULT {
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe extern "system" fn do_enum_d_advise(
        _this: *mut DataObject,
        _ppenum: *mut *mut c_void,
    ) -> HRESULT {
        OLE_E_ADVISENOTSUPPORTED
    }

    static DATA_OBJECT_VTBL: DataObjectVtbl = DataObjectVtbl {
        query_interface: do_qi,
        add_ref: do_add_ref,
        release: do_release,
        get_data: do_get_data,
        get_data_here: do_get_data_here,
        query_get_data: do_query_get_data,
        get_canonical_format_etc: do_get_canonical_format_etc,
        set_data: do_set_data,
        enum_format_etc: do_enum_format_etc,
        d_advise: do_d_advise,
        d_unadvise: do_d_unadvise,
        enum_d_advise: do_enum_d_advise,
    };

    pub fn take_moved_flag() -> bool {
        NATIVE_DRAG_MOVED.swap(false, Ordering::AcqRel)
    }

    pub fn start_file_drag(ctx: &egui::Context, paths: &[PathBuf]) -> NativeDragOutcome {
        if paths.is_empty() {
            return NativeDragOutcome::Failed("没有可拖出的文件".to_string());
        }
        let payload = build_dropfiles_payload(paths);
        let data_obj = Box::into_raw(Box::new(DataObject {
            vtbl: &DATA_OBJECT_VTBL,
            refs: AtomicU32::new(1),
            payload,
        }));
        let drop_src = Box::into_raw(Box::new(DropSource {
            vtbl: &DROP_SOURCE_VTBL,
            refs: AtomicU32::new(1),
        }));

        let outcome = unsafe {
            let init_hr = OleInitialize(std::ptr::null_mut());
            let should_uninit = init_hr == S_OK || init_hr == S_FALSE;
            let mut effect: u32 = 0;
            let hr = DoDragDrop(
                data_obj.cast::<c_void>(),
                drop_src.cast::<c_void>(),
                DROPEFFECT_COPY | DROPEFFECT_MOVE,
                &mut effect,
            );
            do_release(data_obj);
            ds_release(drop_src);
            if should_uninit {
                OleUninitialize();
            }
            if hr == DRAGDROP_S_DROP && (effect & DROPEFFECT_MOVE) != 0 {
                NATIVE_DRAG_MOVED.store(true, Ordering::Release);
                ctx.request_repaint();
            }
            if hr == DRAGDROP_S_DROP || hr == DRAGDROP_S_CANCEL {
                NativeDragOutcome::Started
            } else {
                NativeDragOutcome::Failed(format!("DoDragDrop HRESULT 0x{:08X}", hr as u32))
            }
        };
        outcome
    }
}

/// Starts a native OS file drag-out session so files can be dragged out of the app window.
pub fn start_native_file_drag(
    ctx: &egui::Context,
    raw_handle: raw_window_handle::RawWindowHandle,
    paths: &[PathBuf],
) -> NativeDragOutcome {
    #[cfg(target_os = "macos")]
    {
        native_drag::start_file_drag(ctx, raw_handle, paths)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = raw_handle;
        native_drag_windows::start_file_drag(ctx, paths)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (ctx, raw_handle, paths);
        NativeDragOutcome::Unsupported
    }
}

/// Returns `true` once if the last completed native OS drag-out session performed a Move.
pub fn take_native_drag_moved_flag() -> bool {
    #[cfg(target_os = "macos")]
    {
        native_drag::take_moved_flag()
    }
    #[cfg(target_os = "windows")]
    {
        native_drag_windows::take_moved_flag()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

/// Writes file paths as native OS file objects onto the system clipboard (macOS `NSPasteboard`).
/// Returns `Ok(Some(change_count))` on macOS so callers can detect later external clipboard writes,
/// or `Ok(None)` on platforms using the internal app clipboard fallback.
pub fn write_files_to_os_clipboard(paths: &[PathBuf]) -> Result<Option<isize>, String> {
    if paths.is_empty() {
        return Ok(None);
    }
    #[cfg(target_os = "macos")]
    {
        use objc2::rc::autoreleasepool;
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        use objc2_foundation::NSString;

        autoreleasepool(|_| unsafe {
            let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            if pb.is_null() {
                return Err("无法访问系统剪贴板".to_string());
            }
            let arr: *mut AnyObject =
                msg_send![class!(NSMutableArray), arrayWithCapacity: paths.len()];
            for path in paths {
                let ns_path = NSString::from_str(&path.to_string_lossy());
                let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: &*ns_path];
                if !url.is_null() {
                    let _: () = msg_send![arr, addObject: url];
                }
            }
            let count: usize = msg_send![arr, count];
            if count == 0 {
                return Ok(None);
            }
            let _: isize = msg_send![pb, clearContents];
            let ok: bool = msg_send![pb, writeObjects: arr];
            if ok {
                let change_count: isize = msg_send![pb, changeCount];
                Ok(Some(change_count))
            } else {
                Err("写入系统文件剪贴板失败".to_string())
            }
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = paths;
        Ok(None)
    }
}

/// Returns the OS pasteboard `changeCount` on macOS (`None` on other platforms).
pub fn os_clipboard_change_count() -> Option<isize> {
    #[cfg(target_os = "macos")]
    {
        use objc2::rc::autoreleasepool;
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};

        autoreleasepool(|_| unsafe {
            let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            if pb.is_null() {
                return None;
            }
            let count: isize = msg_send![pb, changeCount];
            Some(count)
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Reads file paths from the native OS clipboard (macOS `NSPasteboard` file URLs), if present.
pub fn read_files_from_os_clipboard() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        use objc2::rc::autoreleasepool;
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        use objc2_foundation::NSString;

        autoreleasepool(|_| {
            let mut out = Vec::new();
            unsafe {
                let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
                if pb.is_null() {
                    return out;
                }
                let url_cls: *const AnyObject = class!(NSURL) as *const _ as *const AnyObject;
                let classes: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: url_cls];
                let yes_num: *mut AnyObject = msg_send![class!(NSNumber), numberWithBool: true];
                let opts: *mut AnyObject = msg_send![
                    class!(NSDictionary),
                    dictionaryWithObject: yes_num,
                    forKey: &*NSString::from_str("NSPasteboardURLReadingFileURLsOnlyKey")
                ];
                let objs: *mut AnyObject =
                    msg_send![pb, readObjectsForClasses: classes, options: opts];
                if objs.is_null() {
                    return out;
                }
                let count: usize = msg_send![objs, count];
                for idx in 0..count {
                    let url: *mut AnyObject = msg_send![objs, objectAtIndex: idx];
                    if url.is_null() {
                        continue;
                    }
                    let is_url: bool = msg_send![url, isKindOfClass: url_cls];
                    if !is_url {
                        continue;
                    }
                    let is_file: bool = msg_send![url, isFileURL];
                    if !is_file {
                        continue;
                    }
                    let path_ns: *mut NSString = msg_send![url, path];
                    if !path_ns.is_null() {
                        let s = (*path_ns).to_string();
                        if !s.is_empty() {
                            out.push(PathBuf::from(s));
                        }
                    }
                }
            }
            out
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

/// Decoded RGBA bitmap for a native application/file icon.
#[derive(Debug, Clone)]
pub struct AppIconRgba {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Extracts the OS-native icon for `path` (e.g., macOS `.app` bundle icon via `NSWorkspace`)
/// scaled to `target_px × target_px` as unpremultiplied RGBA bytes.
/// Intended to be called on a background worker thread.
pub fn extract_app_icon_rgba(path: &Path, target_px: u32) -> Option<AppIconRgba> {
    if target_px == 0 || !path.exists() {
        return None;
    }

    #[cfg(target_os = "macos")]
    {
        use objc2::encode::{Encode, Encoding, RefEncode};
        use objc2::rc::autoreleasepool;
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        use objc2_foundation::NSString;

        #[repr(C)]
        #[derive(Clone, Copy)]
        struct NSPoint {
            x: f64,
            y: f64,
        }
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct NSSize {
            width: f64,
            height: f64,
        }
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct NSRect {
            origin: NSPoint,
            size: NSSize,
        }

        unsafe impl Encode for NSPoint {
            const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
        }
        unsafe impl RefEncode for NSPoint {
            const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
        }
        unsafe impl Encode for NSSize {
            const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
        }
        unsafe impl RefEncode for NSSize {
            const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
        }
        unsafe impl Encode for NSRect {
            const ENCODING: Encoding =
                Encoding::Struct("CGRect", &[NSPoint::ENCODING, NSSize::ENCODING]);
        }
        unsafe impl RefEncode for NSRect {
            const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
        }

        const NS_COMPOSITE_COPY: usize = 1;
        const NS_BITMAP_IMAGE_FILE_TYPE_PNG: usize = 4;

        let png_bytes: Option<Vec<u8>> = autoreleasepool(|_| unsafe {
            let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            if ws.is_null() {
                return None;
            }
            let ns_path = NSString::from_str(&path.to_string_lossy());
            let image: *mut AnyObject = msg_send![ws, iconForFile: &*ns_path];
            if image.is_null() {
                return None;
            }

            let size = target_px as isize;
            let color_space = NSString::from_str("NSCalibratedRGBColorSpace");
            let rep_alloc: *mut AnyObject = msg_send![class!(NSBitmapImageRep), alloc];
            let null_planes: *mut *mut u8 = std::ptr::null_mut();
            let rep: *mut AnyObject = msg_send![
                rep_alloc,
                initWithBitmapDataPlanes: null_planes,
                pixelsWide: size,
                pixelsHigh: size,
                bitsPerSample: 8isize,
                samplesPerPixel: 4isize,
                hasAlpha: true,
                isPlanar: false,
                colorSpaceName: &*color_space,
                bytesPerRow: 0isize,
                bitsPerPixel: 0isize
            ];
            if rep.is_null() {
                return None;
            }

            let rep_size = NSSize {
                width: target_px as f64,
                height: target_px as f64,
            };
            let _: () = msg_send![rep, setSize: rep_size];

            let prev_ctx: *mut AnyObject = msg_send![class!(NSGraphicsContext), currentContext];
            let gfx_ctx: *mut AnyObject =
                msg_send![class!(NSGraphicsContext), graphicsContextWithBitmapImageRep: rep];
            if gfx_ctx.is_null() {
                let _: () = msg_send![rep, release];
                return None;
            }
            let _: () = msg_send![class!(NSGraphicsContext), saveGraphicsState];
            let _: () = msg_send![class!(NSGraphicsContext), setCurrentContext: gfx_ctx];

            let dst_rect = NSRect {
                origin: NSPoint { x: 0.0, y: 0.0 },
                size: rep_size,
            };
            let zero_rect = NSRect {
                origin: NSPoint { x: 0.0, y: 0.0 },
                size: NSSize {
                    width: 0.0,
                    height: 0.0,
                },
            };
            let _: () = msg_send![
                image,
                drawInRect: dst_rect,
                fromRect: zero_rect,
                operation: NS_COMPOSITE_COPY,
                fraction: 1.0f64
            ];

            let _: () = msg_send![gfx_ctx, flushGraphics];
            let _: () = msg_send![class!(NSGraphicsContext), setCurrentContext: prev_ctx];
            let _: () = msg_send![class!(NSGraphicsContext), restoreGraphicsState];

            let empty_dict: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
            let data: *mut AnyObject = msg_send![
                rep,
                representationUsingType: NS_BITMAP_IMAGE_FILE_TYPE_PNG,
                properties: empty_dict
            ];
            let result = if data.is_null() {
                None
            } else {
                let len: usize = msg_send![data, length];
                let ptr: *const std::ffi::c_void = msg_send![data, bytes];
                if ptr.is_null() || len == 0 {
                    None
                } else {
                    Some(std::slice::from_raw_parts(ptr.cast::<u8>(), len).to_vec())
                }
            };
            let _: () = msg_send![rep, release];
            result
        });

        let bytes = png_bytes?;
        let decoded = image::load_from_memory(&bytes).ok()?.to_rgba8();
        let (w, h) = (decoded.width() as usize, decoded.height() as usize);
        if w == 0 || h == 0 {
            return None;
        }
        Some(AppIconRgba {
            width: w,
            height: h,
            rgba: decoded.into_raw(),
        })
    }

    #[cfg(target_os = "windows")]
    {
        use std::ffi::c_void;
        use std::mem::{size_of, zeroed};
        use std::os::windows::ffi::OsStrExt;

        const SHGFI_ICON: u32 = 0x0000_0100;
        const SHGFI_LARGEICON: u32 = 0x0000_0000;
        const DIB_RGB_COLORS: u32 = 0;
        const BI_RGB: u32 = 0;
        const MAX_PATH: usize = 260;

        #[repr(C)]
        struct SHFILEINFOW {
            h_icon: *mut c_void,
            i_icon: i32,
            dw_attributes: u32,
            sz_display_name: [u16; MAX_PATH],
            sz_type_name: [u16; 80],
        }

        #[repr(C)]
        struct ICONINFO {
            f_icon: i32,
            x_hotspot: u32,
            y_hotspot: u32,
            hbm_mask: *mut c_void,
            hbm_color: *mut c_void,
        }

        #[repr(C)]
        struct BITMAP {
            bm_type: i32,
            bm_width: i32,
            bm_height: i32,
            bm_width_bytes: i32,
            bm_planes: u16,
            bm_bits_pixel: u16,
            bm_bits: *mut c_void,
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        struct BITMAPINFOHEADER {
            bi_size: u32,
            bi_width: i32,
            bi_height: i32,
            bi_planes: u16,
            bi_bit_count: u16,
            bi_compression: u32,
            bi_size_image: u32,
            bi_x_pels_per_meter: i32,
            bi_y_pels_per_meter: i32,
            bi_clr_used: u32,
            bi_clr_important: u32,
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        struct RGBQUAD {
            rgb_blue: u8,
            rgb_green: u8,
            rgb_red: u8,
            rgb_reserved: u8,
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        struct BITMAPINFO {
            bmi_header: BITMAPINFOHEADER,
            bmi_colors: [RGBQUAD; 1],
        }

        #[link(name = "ole32")]
        unsafe extern "system" {
            fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
            fn CoUninitialize();
        }
        const COINIT_APARTMENTTHREADED: u32 = 0x2;
        const S_OK: i32 = 0;
        const S_FALSE: i32 = 1;
        const SHGFI_USEFILEATTRIBUTES: u32 = 0x0000_0010;
        const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;

        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SHGetFileInfoW(
                psz_path: *const u16,
                dw_file_attributes: u32,
                psfi: *mut SHFILEINFOW,
                cb_file_info: u32,
                u_flags: u32,
            ) -> usize;
        }

        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetIconInfo(h_icon: *mut c_void, piconinfo: *mut ICONINFO) -> i32;
            fn DestroyIcon(h_icon: *mut c_void) -> i32;
            fn GetDC(h_wnd: *mut c_void) -> *mut c_void;
            fn ReleaseDC(h_wnd: *mut c_void, h_dc: *mut c_void) -> i32;
        }

        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn GetObjectW(h: *mut c_void, c: i32, pv: *mut c_void) -> i32;
            fn DeleteObject(ho: *mut c_void) -> i32;
            fn GetDIBits(
                hdc: *mut c_void,
                hbm: *mut c_void,
                start: u32,
                c_lines: u32,
                lpv_bits: *mut c_void,
                lpbmi: *mut BITMAPINFO,
                usage: u32,
            ) -> i32;
        }

        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let (src_w, src_h, mut rgba) = unsafe {
            // Microsoft requires STA COM initialization on worker threads calling SHGetFileInfoW;
            // omitting it causes intermittent NULL hIcon failures on Windows.
            let co_hr = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
            let should_uninit = co_hr == S_OK || co_hr == S_FALSE;
            struct ComGuard(bool);
            impl Drop for ComGuard {
                fn drop(&mut self) {
                    if self.0 {
                        unsafe { CoUninitialize() };
                    }
                }
            }
            let _com_guard = ComGuard(should_uninit);

            let mut shfi: SHFILEINFOW = zeroed();
            let mut res = SHGetFileInfoW(
                wide.as_ptr(),
                0,
                &mut shfi,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if res == 0 || shfi.h_icon.is_null() {
                shfi = zeroed();
                res = SHGetFileInfoW(
                    wide.as_ptr(),
                    FILE_ATTRIBUTE_NORMAL,
                    &mut shfi,
                    size_of::<SHFILEINFOW>() as u32,
                    SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
                );
            }
            if res == 0 || shfi.h_icon.is_null() {
                return None;
            }
            let h_icon = shfi.h_icon;

            let mut icon_info: ICONINFO = zeroed();
            if GetIconInfo(h_icon, &mut icon_info) == 0 {
                DestroyIcon(h_icon);
                return None;
            }

            let extracted = if icon_info.hbm_color.is_null() {
                None
            } else {
                let mut bmp: BITMAP = zeroed();
                let got_obj = GetObjectW(
                    icon_info.hbm_color,
                    size_of::<BITMAP>() as i32,
                    (&mut bmp as *mut BITMAP).cast::<c_void>(),
                );
                if got_obj == 0 || bmp.bm_width <= 0 || bmp.bm_height <= 0 {
                    None
                } else {
                    let w = bmp.bm_width as usize;
                    let h = bmp.bm_height as usize;
                    let hdc = GetDC(std::ptr::null_mut());
                    if hdc.is_null() {
                        None
                    } else {
                        let mut bmi: BITMAPINFO = zeroed();
                        bmi.bmi_header.bi_size = size_of::<BITMAPINFOHEADER>() as u32;
                        bmi.bmi_header.bi_width = w as i32;
                        // Negative height requests a top-down DIB.
                        bmi.bmi_header.bi_height = -(h as i32);
                        bmi.bmi_header.bi_planes = 1;
                        bmi.bmi_header.bi_bit_count = 32;
                        bmi.bmi_header.bi_compression = BI_RGB;

                        let mut buf = vec![0u8; w.saturating_mul(h).saturating_mul(4)];
                        let lines = GetDIBits(
                            hdc,
                            icon_info.hbm_color,
                            0,
                            h as u32,
                            buf.as_mut_ptr().cast::<c_void>(),
                            &mut bmi,
                            DIB_RGB_COLORS,
                        );
                        if lines > 0 {
                            let mut any_alpha = false;
                            for px in buf.chunks_exact_mut(4) {
                                px.swap(0, 2); // BGRA -> RGBA
                                if px[3] != 0 {
                                    any_alpha = true;
                                }
                            }
                            // Legacy icons store transparency solely in `hbm_mask`.
                            if !any_alpha && !icon_info.hbm_mask.is_null() {
                                let mut mask_bmp: BITMAP = zeroed();
                                let mask_h = if GetObjectW(
                                    icon_info.hbm_mask,
                                    size_of::<BITMAP>() as i32,
                                    (&mut mask_bmp as *mut BITMAP).cast::<c_void>(),
                                ) > 0
                                    && mask_bmp.bm_height > 0
                                {
                                    mask_bmp.bm_height as usize
                                } else {
                                    h
                                };
                                let mut mask_bmi = bmi;
                                mask_bmi.bmi_header.bi_height = -(mask_h as i32);
                                let mut mask_buf =
                                    vec![0u8; w.saturating_mul(mask_h).saturating_mul(4)];
                                let mask_lines = GetDIBits(
                                    hdc,
                                    icon_info.hbm_mask,
                                    0,
                                    mask_h.min(h) as u32,
                                    mask_buf.as_mut_ptr().cast::<c_void>(),
                                    &mut mask_bmi,
                                    DIB_RGB_COLORS,
                                );
                                if mask_lines > 0 {
                                    for (px, mpx) in
                                        buf.chunks_exact_mut(4).zip(mask_buf.chunks_exact(4))
                                    {
                                        // White mask bit means transparent; black means opaque.
                                        px[3] = if mpx[0] == 0 && mpx[1] == 0 && mpx[2] == 0 {
                                            255
                                        } else {
                                            0
                                        };
                                    }
                                }
                            }
                            ReleaseDC(std::ptr::null_mut(), hdc);
                            Some((w as u32, h as u32, buf))
                        } else {
                            ReleaseDC(std::ptr::null_mut(), hdc);
                            None
                        }
                    }
                }
            };

            if !icon_info.hbm_color.is_null() {
                DeleteObject(icon_info.hbm_color);
            }
            if !icon_info.hbm_mask.is_null() {
                DeleteObject(icon_info.hbm_mask);
            }
            DestroyIcon(h_icon);
            extracted?
        };

        if src_w != target_px || src_h != target_px {
            if let Some(img) = image::RgbaImage::from_raw(src_w, src_h, rgba) {
                let resized = image::imageops::resize(
                    &img,
                    target_px,
                    target_px,
                    image::imageops::FilterType::Lanczos3,
                );
                rgba = resized.into_raw();
                return Some(AppIconRgba {
                    width: target_px as usize,
                    height: target_px as usize,
                    rgba,
                });
            }
            return None;
        }

        Some(AppIconRgba {
            width: src_w as usize,
            height: src_h as usize,
            rgba,
        })
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (path, target_px);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{
        cidr_prefix_to_mask, disk_space_info, hex_mask_to_dotted, parse_linux_ip_addr,
        parse_linux_ip_route, parse_macos_ifconfig_inet, parse_macos_route, parse_scutil_dns,
        parse_windows_ipconfig, DiskSpaceInfo,
    };

    #[test]
    fn disk_space_info_returns_consistent_totals_and_ratio_for_temp_dir() {
        let dir = std::env::temp_dir();
        let info = disk_space_info(&dir).expect("temp dir should reside on a valid volume");
        assert!(info.total_bytes > 0);
        assert_eq!(info.used_bytes + info.available_bytes, info.total_bytes);
        let ratio = info.usage_ratio();
        assert!((0.0..=1.0).contains(&ratio));

        let zero = DiskSpaceInfo {
            total_bytes: 0,
            used_bytes: 0,
            available_bytes: 0,
        };
        assert_eq!(zero.usage_ratio(), 0.0);

        let over = DiskSpaceInfo {
            total_bytes: 100,
            used_bytes: 150,
            available_bytes: 0,
        };
        assert_eq!(over.usage_ratio(), 1.0);
    }

    #[test]
    fn network_parsers_extract_ip_mask_gateway_and_dns() {
        assert_eq!(hex_mask_to_dotted("0xffffff00").as_deref(), Some("255.255.255.0"));
        assert_eq!(cidr_prefix_to_mask(24).as_deref(), Some("255.255.255.0"));

        let (iface, gw) = parse_macos_route("   route to: default\n   gateway: 192.168.1.1\n interface: en0\n");
        assert_eq!(iface.as_deref(), Some("en0"));
        assert_eq!(gw.as_deref(), Some("192.168.1.1"));

        let (ip, mask) = parse_macos_ifconfig_inet("\tinet 192.168.1.42 netmask 0xffffff00 broadcast 192.168.1.255\n");
        assert_eq!(ip.as_deref(), Some("192.168.1.42"));
        assert_eq!(mask.as_deref(), Some("255.255.255.0"));

        let dns = parse_scutil_dns("resolver #1\n  nameserver[0] : 192.168.1.1\n  nameserver[1] : 8.8.8.8\n");
        assert_eq!(dns, vec!["192.168.1.1", "8.8.8.8"]);

        let (lgw, ldev) = parse_linux_ip_route("default via 10.0.0.1 dev eth0 proto dhcp");
        assert_eq!(lgw.as_deref(), Some("10.0.0.1"));
        assert_eq!(ldev.as_deref(), Some("eth0"));

        let (lip, lmask) = parse_linux_ip_addr("    inet 10.0.0.25/24 brd 10.0.0.255 scope global eth0");
        assert_eq!(lip.as_deref(), Some("10.0.0.25"));
        assert_eq!(lmask.as_deref(), Some("255.255.255.0"));

        let win = parse_windows_ipconfig(
            "Ethernet adapter Ethernet:\n   IPv4 地址 . . . . . . . . . . . . : 172.16.1.10(首选)\n   子网掩码  . . . . . . . . . . . . : 255.255.0.0\n   默认网关. . . . . . . . . . . . . : 172.16.0.1\n   DNS 服务器  . . . . . . . . . . . : 172.16.0.1\n                                       1.1.1.1\n",
        );
        assert_eq!(win.ip_address, "172.16.1.10");
        assert_eq!(win.subnet_mask, "255.255.0.0");
        assert_eq!(win.gateway, "172.16.0.1");
        assert_eq!(win.dns, "172.16.0.1, 1.1.1.1");
    }

    #[test]
    fn extract_app_icon_rgba_handles_missing_and_real_macos_app() {
        let missing = std::path::Path::new("/nonexistent/does_not_exist_12345.app");
        assert!(super::extract_app_icon_rgba(missing, 64).is_none());

        #[cfg(target_os = "macos")]
        {
            let candidates = [
                "/System/Applications/Calculator.app",
                "/System/Library/CoreServices/Finder.app",
            ];
            if let Some(app_path) = candidates
                .iter()
                .map(std::path::Path::new)
                .find(|p| p.exists())
            {
                let icon = super::extract_app_icon_rgba(app_path, 64)
                    .expect("expected native icon for macOS system app");
                assert_eq!(icon.width, 64);
                assert_eq!(icon.height, 64);
                assert_eq!(icon.rgba.len(), 64 * 64 * 4);
                assert!(icon.rgba.chunks(4).any(|px| px[3] > 0));
            }
        }
    }
}
