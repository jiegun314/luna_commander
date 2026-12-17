use serde_json::Value;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const GITHUB_OWNER: &str = "jiegun314";
pub const GITHUB_REPO: &str = "luna_commander";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const API_READ_TIMEOUT: Duration = Duration::from_secs(12);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(45);
const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;
const MAX_UPDATE_ASSET_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub html_url: String,
    pub notes: String,
    pub asset: Option<ReleaseAsset>,
}

/// Classification of the current running installation target for self-update capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallTarget {
    /// Target directory & bundle are directly writable without elevation.
    Writable(PathBuf),
    /// Target exists (e.g. `/Applications` or `C:\Program Files`) and requires OS elevation on interactive install.
    NeedsElevation(PathBuf),
    /// Running inside macOS Gatekeeper `/AppTranslocation/` read-only random mount.
    Translocated(PathBuf),
    /// Unbundled development binary (`cargo run`) or platform without self-replace support.
    Unsupported(String),
}

impl InstallTarget {
    /// Returns `true` if in-place update + restart is supported (directly or via OS elevation prompt).
    pub fn can_install_interactively(&self) -> bool {
        matches!(self, Self::Writable(_) | Self::NeedsElevation(_))
    }

    /// Returns `true` if silent non-interactive replacement on app exit (`on_exit`) is safe.
    pub fn can_install_silently_on_exit(&self) -> bool {
        matches!(self, Self::Writable(_))
    }
}

/// Parses a semver-like string such as `"v0.1.0"` or `"0.2.3-rc1"` into `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Returns `true` if `candidate` represents a strictly newer version than `current`.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

/// Selects the best matching release asset for `(os, arch)`.
pub fn select_platform_asset(
    assets: &[ReleaseAsset],
    os: &str,
    arch: &str,
) -> Option<ReleaseAsset> {
    let lower_names: Vec<(usize, String)> = assets
        .iter()
        .enumerate()
        .map(|(i, a)| (i, a.name.to_ascii_lowercase()))
        .collect();

    let pick = |predicate: &dyn Fn(&str) -> bool| -> Option<ReleaseAsset> {
        lower_names
            .iter()
            .find(|(_, name)| predicate(name))
            .map(|(i, _)| assets[*i].clone())
    };

    match os {
        "macos" => {
            if arch == "aarch64" {
                pick(&|n| n.contains("macos") && (n.contains("arm64") || n.contains("aarch64")))
                    .or_else(|| pick(&|n| n.contains("macos")))
            } else {
                pick(&|n| n.contains("macos") && (n.contains("x86_64") || n.contains("x64")))
                    .or_else(|| pick(&|n| n.contains("macos")))
            }
        }
        "windows" => {
            pick(&|n| n.contains("windows") && (n.contains("x86_64") || n.contains("x64")))
                .or_else(|| pick(&|n| n.contains("windows") || n.ends_with(".exe")))
        }
        "linux" => pick(&|n| n.contains("linux")),
        _ => None,
    }
}

fn build_http_agent(read_timeout: Duration, redirects: u32) -> ureq::Agent {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(CONNECT_TIMEOUT)
        .timeout_read(read_timeout)
        .redirects(redirects);

    for var in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty()
                && let Ok(proxy) = ureq::Proxy::new(trimmed)
            {
                builder = builder.proxy(proxy);
                break;
            }
        }
    }

    builder.build()
}

fn apply_mirror_url(url: &str, mirror_prefix: Option<&str>) -> String {
    let Some(prefix) = mirror_prefix.map(str::trim).filter(|s| !s.is_empty()) else {
        return url.to_string();
    };
    if prefix.ends_with('/') {
        format!("{prefix}{url}")
    } else {
        format!("{prefix}/{url}")
    }
}

/// Parses a GitHub `/releases/latest` JSON payload into `ReleaseInfo`.
pub fn parse_github_release_json(
    json_str: &str,
    os: &str,
    arch: &str,
) -> Result<ReleaseInfo, String> {
    let v: Value =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid GitHub JSON: {e}"))?;
    let tag_name = v
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing tag_name in release response".to_string())?
        .to_string();
    let version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let html_url = v
        .get("html_url")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            format!("https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases/tag/{tag_name}")
        });
    let notes = v
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut assets = Vec::new();
    if let Some(arr) = v.get("assets").and_then(Value::as_array) {
        for item in arr {
            if let (Some(name), Some(download_url)) = (
                item.get("name").and_then(Value::as_str),
                item.get("browser_download_url").and_then(Value::as_str),
            ) {
                let size = item.get("size").and_then(Value::as_u64).unwrap_or(0);
                assets.push(ReleaseAsset {
                    name: name.to_string(),
                    download_url: download_url.to_string(),
                    size,
                });
            }
        }
    }

    let asset = select_platform_asset(&assets, os, arch);
    Ok(ReleaseInfo {
        tag_name,
        version,
        html_url,
        notes,
        asset,
    })
}

/// Extracts a tag name from a GitHub `/releases/latest` redirect `Location` URL.
pub fn parse_redirect_location_tag(location: &str) -> Option<String> {
    let (_, tag) = location.rsplit_once("/releases/tag/")?;
    let clean = tag.split(['?', '#']).next()?.trim();
    if clean.is_empty() {
        None
    } else {
        Some(clean.to_string())
    }
}

fn default_asset_for_tag(tag_name: &str, os: &str, arch: &str) -> Option<ReleaseAsset> {
    let suffix = match (os, arch) {
        ("macos", "aarch64") => "macos-arm64.zip",
        ("macos", _) => "macos-x86_64.zip",
        ("windows", _) => "windows-x86_64.zip",
        _ => return None,
    };
    let name = format!("Luna-Commander-{tag_name}-{suffix}");
    let download_url = format!(
        "https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases/download/{tag_name}/{name}"
    );
    Some(ReleaseAsset {
        name,
        download_url,
        size: 0,
    })
}

/// Checks GitHub for a newer release using REST API with a redirect-header fallback.
pub fn check_for_updates(mirror_prefix: Option<&str>) -> Result<Option<ReleaseInfo>, String> {
    let api_url =
        format!("https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/latest");
    let user_agent = format!("Luna-Commander/{CURRENT_VERSION}");
    let agent = build_http_agent(API_READ_TIMEOUT, 5);

    let mut last_err = String::new();
    for attempt in 0..2 {
        match agent
            .get(&api_url)
            .set("User-Agent", &user_agent)
            .set("Accept", "application/vnd.github+json")
            .call()
        {
            Ok(resp) => {
                let body = resp
                    .into_string()
                    .map_err(|e| format!("Failed reading release info: {e}"))?;
                let info = parse_github_release_json(
                    &body,
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                )?;
                return Ok(is_newer_version(CURRENT_VERSION, &info.tag_name).then_some(info));
            }
            Err(e) => {
                last_err = format!("{e}");
                if attempt == 0 {
                    std::thread::sleep(Duration::from_millis(350));
                }
            }
        }
    }

    // Fallback: query the web /releases/latest redirect (bypasses GitHub API rate limits).
    let web_latest = format!("https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases/latest");
    let fallback_url = apply_mirror_url(&web_latest, mirror_prefix);
    let no_redirect_agent = build_http_agent(API_READ_TIMEOUT, 0);
    if let Ok(resp) = no_redirect_agent
        .get(&fallback_url)
        .set("User-Agent", &user_agent)
        .call()
        && let Some(loc) = resp.header("location")
        && let Some(tag_name) = parse_redirect_location_tag(loc)
    {
        if !is_newer_version(CURRENT_VERSION, &tag_name) {
            return Ok(None);
        }
        let version = tag_name.trim_start_matches(['v', 'V']).to_string();
        let html_url =
            format!("https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases/tag/{tag_name}");
        let asset = default_asset_for_tag(&tag_name, std::env::consts::OS, std::env::consts::ARCH);
        return Ok(Some(ReleaseInfo {
            tag_name,
            version,
            html_url,
            notes: String::new(),
            asset,
        }));
    }

    Err(format!("检查更新失败（请检查网络或代理设置）: {last_err}"))
}

fn sanitize_download_filename(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(format!("Invalid update filename: '{name}'"));
    }
    Ok(trimmed.to_string())
}

/// Downloads an update archive atomically via a `.part` temp file with cancellation & mirror fallback.
pub fn download_release_asset<F>(
    url: &str,
    mirror_prefix: Option<&str>,
    dest_dir: &Path,
    file_name: &str,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u64, Option<u64>),
{
    let safe_name = sanitize_download_filename(file_name)?;
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Cannot create download directory: {e}"))?;

    let final_path = dest_dir.join(&safe_name);
    let part_path = dest_dir.join(format!("{safe_name}.part"));
    let _ = std::fs::remove_file(&part_path);

    let agent = build_http_agent(DOWNLOAD_READ_TIMEOUT, 8);
    let user_agent = format!("Luna-Commander/{CURRENT_VERSION}");
    let mirrored = apply_mirror_url(url, mirror_prefix);
    let mut candidates = Vec::new();
    if mirror_prefix.is_some_and(|p| !p.trim().is_empty()) {
        candidates.push(mirrored);
    }
    candidates.push(url.to_string());

    let mut resp_opt = None;
    let mut last_err = String::new();
    for candidate_url in candidates {
        if cancel.load(Ordering::Relaxed) {
            return Err("下载已取消".to_string());
        }
        match agent
            .get(&candidate_url)
            .set("User-Agent", &user_agent)
            .call()
        {
            Ok(resp) => {
                resp_opt = Some(resp);
                break;
            }
            Err(e) => {
                last_err = format!("{e}");
            }
        }
    }

    let resp = resp_opt.ok_or_else(|| format!("下载更新包失败: {last_err}"))?;
    let total_bytes = resp
        .header("content-length")
        .and_then(|s| s.parse::<u64>().ok());
    if let Some(total) = total_bytes
        && total > MAX_UPDATE_ASSET_BYTES
    {
        return Err(format!("更新包体积异常过大 ({total} bytes)"));
    }

    let mut reader = resp.into_reader();
    let mut out = File::create(&part_path)
        .map_err(|e| format!("Cannot create '{}': {e}", part_path.display()))?;
    let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];
    let mut downloaded: u64 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = std::fs::remove_file(&part_path);
            return Err("下载已取消".to_string());
        }
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                downloaded = downloaded.saturating_add(n as u64);
                if downloaded > MAX_UPDATE_ASSET_BYTES {
                    drop(out);
                    let _ = std::fs::remove_file(&part_path);
                    return Err("更新包超出最大允许体积".to_string());
                }
                if let Err(e) = out.write_all(&buf[..n]) {
                    drop(out);
                    let _ = std::fs::remove_file(&part_path);
                    return Err(format!("写入更新包失败: {e}"));
                }
                on_progress(downloaded, total_bytes);
            }
            Err(e) => {
                drop(out);
                let _ = std::fs::remove_file(&part_path);
                return Err(format!("读取更新包数据失败: {e}"));
            }
        }
    }

    if let Err(e) = out.flush() {
        drop(out);
        let _ = std::fs::remove_file(&part_path);
        return Err(format!("刷新下载文件失败: {e}"));
    }
    drop(out);

    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&part_path, &final_path).map_err(|e| {
        let _ = std::fs::remove_file(&part_path);
        format!("保存更新包失败: {e}")
    })?;

    Ok(final_path)
}

/// A downloaded and extracted update payload ready to replace the current installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedUpdate {
    pub version: String,
    pub archive_path: PathBuf,
    pub staged_payload: PathBuf,
}

/// Returns the cache directory used to store silent update downloads, extracted payloads, and apply scripts.
pub fn default_update_cache_dir() -> PathBuf {
    if let Some(proj) = directories::ProjectDirs::from("com", "lunacommander", "LunaCommander") {
        return proj.cache_dir().join("updates");
    }
    std::env::temp_dir().join("luna_commander_updates")
}

/// Checks whether `dir` is writable by creating and removing a temporary probe file.
pub fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".luna_write_probe_{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Pre-validates all entry names inside `zip_path` to reject Zip-Slip (`..` / absolute paths)
/// before invoking any extractor (either pure-Rust `zip` or system `/usr/bin/ditto`).
pub fn validate_zip_paths(zip_path: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| format!("无法打开更新压缩包: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("无效的更新压缩包: {e}"))?;
    for i in 0..archive.len() {
        let entry = archive
            .by_index_raw(i)
            .map_err(|e| format!("读取压缩包条目失败: {e}"))?;
        let raw_name = entry
            .name()
            .map_err(|e| format!("读取压缩包路径失败: {e}"))?;
        let _ = crate::io::archive::sanitize_archive_rel_path(&raw_name)?;
    }
    Ok(())
}

/// Safely extracts a `.zip` archive into `dest_dir`, blocking Zip-Slip traversal paths.
pub fn extract_zip_safely(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    validate_zip_paths(zip_path)?;

    let file = File::open(zip_path).map_err(|e| format!("无法打开更新压缩包: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("无效的更新压缩包: {e}"))?;

    if dest_dir.exists() {
        let _ = std::fs::remove_dir_all(dest_dir);
    }
    std::fs::create_dir_all(dest_dir).map_err(|e| format!("创建暂存目录失败: {e}"))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包条目失败: {e}"))?;
        let raw_name = entry
            .name()
            .map_err(|e| format!("读取压缩包路径失败: {e}"))?
            .into_owned();
        let rel = crate::io::archive::sanitize_archive_rel_path(&raw_name)?;
        if rel.as_os_str().is_empty()
            || rel
                .components()
                .next()
                .is_some_and(|c| c.as_os_str() == "__MACOSX")
        {
            continue;
        }
        let target = dest_dir.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target)
                .map_err(|e| format!("创建目录失败 {}: {e}", target.display()))?;
        } else {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("创建父目录失败 {}: {e}", parent.display()))?;
            }
            let mut out = File::create(&target)
                .map_err(|e| format!("写入解压文件失败 {}: {e}", target.display()))?;
            std::io::copy(&mut entry, &mut out)
                .map_err(|e| format!("解压文件失败 {}: {e}", target.display()))?;
            #[cfg(unix)]
            if let Some(mode) = entry.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode));
            }
        }
    }
    Ok(())
}

/// Extracts `zip_path` into `dest_dir` using native `/usr/bin/ditto -x -k` on macOS (after Zip-Slip validation)
/// to preserve symlinks, permissions, and bundle metadata, falling back to pure-Rust `extract_zip_safely`.
fn extract_platform_archive(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    validate_zip_paths(zip_path)?;

    #[cfg(target_os = "macos")]
    {
        let ditto = Path::new("/usr/bin/ditto");
        if ditto.is_file() {
            if dest_dir.exists() {
                let _ = std::fs::remove_dir_all(dest_dir);
            }
            std::fs::create_dir_all(dest_dir).map_err(|e| format!("创建暂存目录失败: {e}"))?;
            let status = Command::new(ditto)
                .args(["-x", "-k"])
                .arg(zip_path)
                .arg(dest_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if status.is_ok_and(|s| s.success()) {
                return Ok(());
            }
        }
    }

    extract_zip_safely(zip_path, dest_dir)
}

/// Locates the extracted platform payload (`.app` on macOS, `.exe` on Windows), searching top-level
/// and one nested wrapper folder while ignoring `__MACOSX`.
pub fn find_staged_payload(staged_dir: &Path, os: &str) -> Option<PathBuf> {
    find_staged_payload_depth(staged_dir, os, 0)
}

fn find_staged_payload_depth(dir: &Path, os: &str, depth: usize) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let raw_name = entry.file_name();
        let name_lossy = raw_name.to_string_lossy();
        if name_lossy == "__MACOSX" || name_lossy.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let lower = name_lossy.to_lowercase();
        if os == "macos" && path.is_dir() && lower.ends_with(".app") {
            return Some(path);
        }
        if os == "windows" && path.is_file() && lower.ends_with(".exe") {
            return Some(path);
        }
        if depth == 0 && path.is_dir() {
            subdirs.push(path);
        }
    }
    if depth == 0 {
        for sub in subdirs {
            if let Some(found) = find_staged_payload_depth(&sub, os, 1) {
                return Some(found);
            }
        }
    }
    None
}

/// Normalizes permissions, clears quarantine xattrs, and ensures a valid Mach-O signature on macOS `.app` payloads.
fn prepare_extracted_payload(staged_payload: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;
        let macos_bin_dir = staged_payload.join("Contents").join("MacOS");
        if !macos_bin_dir.is_dir() {
            return Err("更新包中的 .app 缺少 Contents/MacOS 目录".to_string());
        }
        if let Ok(entries) = std::fs::read_dir(&macos_bin_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
                }
            }
        }
        let _ = Command::new("/usr/bin/xattr")
            .arg("-cr")
            .arg(staged_payload)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        // Verify signature; if invalid after extraction, apply ad-hoc signature so Apple Silicon won't SIGKILL on launch.
        let verify_ok = Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(staged_payload)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !verify_ok {
            let _ = Command::new("/usr/bin/codesign")
                .args(["--force", "--deep", "--sign", "-"])
                .arg(staged_payload)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = staged_payload;
    }
    Ok(())
}

/// Unified pipeline: downloads `url` into the versioned update cache (if not already cached),
/// extracts & verifies the platform payload (`.app` / `.exe`), and returns `PreparedUpdate`.
pub fn download_and_stage_release<F>(
    version: &str,
    url: &str,
    file_name: &str,
    mirror_prefix: Option<&str>,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<PreparedUpdate, String>
where
    F: FnMut(u64, Option<u64>),
{
    let clean_ver = version.trim().trim_start_matches(['v', 'V']);
    let version_dir = default_update_cache_dir().join(format!("v{clean_ver}"));
    let safe_name = sanitize_download_filename(file_name)?;
    let archive_path = version_dir.join(&safe_name);
    let staged_dir = version_dir.join("staged");

    let already_cached = archive_path
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0)
        && validate_zip_paths(&archive_path).is_ok();

    if !already_cached {
        download_release_asset(
            url,
            mirror_prefix,
            &version_dir,
            &safe_name,
            cancel,
            &mut on_progress,
        )?;
    }

    if cancel.load(Ordering::Relaxed) {
        return Err("更新已取消".to_string());
    }

    if !safe_name.to_ascii_lowercase().ends_with(".zip") {
        return Err(format!("不支持自动解压的安装包格式: {safe_name}"));
    }

    let staged_payload = match find_staged_payload(&staged_dir, std::env::consts::OS) {
        Some(existing) => existing,
        None => {
            extract_platform_archive(&archive_path, &staged_dir)?;
            find_staged_payload(&staged_dir, std::env::consts::OS)
                .ok_or_else(|| "更新包中未找到当前平台的可执行程序 (.app / .exe)".to_string())?
        }
    };

    prepare_extracted_payload(&staged_payload)?;

    Ok(PreparedUpdate {
        version: clean_ver.to_string(),
        archive_path,
        staged_payload,
    })
}

/// Checks for updates, downloads the platform `.zip`, and stages it for silent installation.
pub fn stage_silent_update(
    mirror_prefix: Option<&str>,
    cancel: &AtomicBool,
) -> Result<Option<PreparedUpdate>, String> {
    let Some(info) = check_for_updates(mirror_prefix)? else {
        return Ok(None);
    };
    let Some(asset) = info.asset else {
        return Ok(None);
    };
    if !asset.name.to_ascii_lowercase().ends_with(".zip") {
        return Ok(None);
    }

    let prepared = download_and_stage_release(
        &info.version,
        &asset.download_url,
        &asset.name,
        mirror_prefix,
        cancel,
        |_, _| {},
    )?;
    Ok(Some(prepared))
}

/// Evaluates the current executable path and returns detailed `InstallTarget` capability.
pub fn detect_install_target_status() -> InstallTarget {
    let Ok(exe) = std::env::current_exe() else {
        return InstallTarget::Unsupported("无法定位当前程序运行路径".to_string());
    };

    #[cfg(target_os = "macos")]
    {
        // Expected bundle layout: .../Luna Commander.app/Contents/MacOS/Luna-Commander
        let Some((macos_dir, contents_dir, app_dir)) = exe
            .parent()
            .and_then(|m| m.parent().and_then(|c| c.parent().map(|a| (m, c, a))))
        else {
            return InstallTarget::Unsupported("当前为未打包命令行二进制运行".to_string());
        };

        let is_app_bundle = macos_dir.file_name().is_some_and(|n| n == "MacOS")
            && contents_dir.file_name().is_some_and(|n| n == "Contents")
            && app_dir
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("app"));
        if !is_app_bundle {
            return InstallTarget::Unsupported("当前未作为 macOS .app 应用包运行".to_string());
        }

        let app_str = app_dir.to_string_lossy();
        if app_str.contains("/AppTranslocation/") {
            return InstallTarget::Translocated(app_dir.to_path_buf());
        }

        let Some(parent) = app_dir.parent() else {
            return InstallTarget::Unsupported("无法定位应用包父目录".to_string());
        };
        if is_dir_writable(parent) && is_dir_writable(app_dir) {
            InstallTarget::Writable(app_dir.to_path_buf())
        } else {
            InstallTarget::NeedsElevation(app_dir.to_path_buf())
        }
    }

    #[cfg(target_os = "windows")]
    {
        let Some(parent) = exe.parent() else {
            return InstallTarget::Unsupported("无法定位程序所在目录".to_string());
        };
        if is_dir_writable(parent) {
            InstallTarget::Writable(exe)
        } else {
            InstallTarget::NeedsElevation(exe)
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = exe;
        InstallTarget::Unsupported("当前系统平台暂不支持自动替换安装".to_string())
    }
}

#[cfg(any(target_os = "macos", test))]
fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Builds a standalone POSIX `/bin/sh` helper script for macOS `.app` bundle replacement.
/// Waits for `pid` to exit, replaces `target_app` atomically with rollback protection,
/// falls back to `osascript` administrator elevation when `allow_admin_prompt` is true,
/// and optionally relaunches the updated bundle.
#[cfg(any(target_os = "macos", test))]
pub fn build_macos_apply_script(
    pid: u32,
    staged_app: &Path,
    target_app: &Path,
    relaunch: bool,
    allow_admin_prompt: bool,
) -> String {
    let staged_q = shell_single_quote(&staged_app.to_string_lossy());
    let target_q = shell_single_quote(&target_app.to_string_lossy());
    let backup_q = shell_single_quote(&format!("{}.update_bak", target_app.display()));
    let relaunch_flag = if relaunch { "1" } else { "0" };
    let admin_flag = if allow_admin_prompt { "1" } else { "0" };

    format!(
        "#!/bin/sh\n\
set -u\n\
PID={pid}\n\
STAGED={staged_q}\n\
TARGET={target_q}\n\
BACKUP={backup_q}\n\
RELAUNCH={relaunch_flag}\n\
ALLOW_ADMIN={admin_flag}\n\
\n\
i=0\n\
while kill -0 \"$PID\" 2>/dev/null && [ \"$i\" -lt 150 ]; do\n\
    sleep 0.1\n\
    i=$((i + 1))\n\
done\n\
\n\
if kill -0 \"$PID\" 2>/dev/null; then\n\
    echo \"Timed out waiting for PID $PID to exit\"\n\
    exit 1\n\
fi\n\
\n\
do_direct_replace() {{\n\
    rm -rf \"$BACKUP\" 2>/dev/null || true\n\
    if [ -e \"$TARGET\" ]; then\n\
        mv \"$TARGET\" \"$BACKUP\" || return 1\n\
    fi\n\
    if /usr/bin/ditto \"$STAGED\" \"$TARGET\"; then\n\
        rm -rf \"$BACKUP\" 2>/dev/null || true\n\
        /usr/bin/xattr -cr \"$TARGET\" 2>/dev/null || true\n\
        return 0\n\
    else\n\
        rm -rf \"$TARGET\" 2>/dev/null || true\n\
        if [ -e \"$BACKUP\" ]; then\n\
            mv \"$BACKUP\" \"$TARGET\" 2>/dev/null || true\n\
        fi\n\
        return 1\n\
    fi\n\
}}\n\
\n\
replaced=0\n\
if do_direct_replace; then\n\
    replaced=1\n\
elif [ \"$ALLOW_ADMIN\" = \"1\" ]; then\n\
    /usr/bin/osascript - \"$STAGED\" \"$TARGET\" \"$BACKUP\" <<'APPLESCRIPT'\n\
on run argv\n\
    set stagedPath to item 1 of argv\n\
    set targetPath to item 2 of argv\n\
    set backupPath to item 3 of argv\n\
    set cmd to \"rm -rf \" & quoted form of backupPath & \"; \" & ¬\n\
        \"if [ -e \" & quoted form of targetPath & \" ]; then mv \" & quoted form of targetPath & \" \" & quoted form of backupPath & \"; fi; \" & ¬\n\
        \"if /usr/bin/ditto \" & quoted form of stagedPath & \" \" & quoted form of targetPath & \"; then \" & ¬\n\
        \"rm -rf \" & quoted form of backupPath & \"; /usr/bin/xattr -cr \" & quoted form of targetPath & \" 2>/dev/null || true; \" & ¬\n\
        \"else rm -rf \" & quoted form of targetPath & \" 2>/dev/null || true; \" & ¬\n\
        \"if [ -e \" & quoted form of backupPath & \" ]; then mv \" & quoted form of backupPath & \" \" & quoted form of targetPath & \"; fi; exit 1; fi\"\n\
    do shell script cmd with administrator privileges\n\
end run\n\
APPLESCRIPT\n\
    if [ $? -eq 0 ]; then\n\
        replaced=1\n\
    fi\n\
fi\n\
\n\
if [ \"$replaced\" != \"1\" ]; then\n\
    echo \"Failed to replace $TARGET\"\n\
    exit 1\n\
fi\n\
\n\
if [ \"$RELAUNCH\" = \"1\" ]; then\n\
    /usr/bin/open -n \"$TARGET\"\n\
fi\n\
exit 0\n"
    )
}

#[cfg(any(target_os = "windows", test))]
fn ps_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Builds a standalone PowerShell script for Windows `.exe` self-replacement after `pid` exits.
#[cfg(any(target_os = "windows", test))]
pub fn build_windows_apply_script(
    pid: u32,
    staged_exe: &Path,
    target_exe: &Path,
    relaunch: bool,
) -> String {
    let staged_q = ps_single_quote(&staged_exe.to_string_lossy());
    let target_q = ps_single_quote(&target_exe.to_string_lossy());
    let old_q = ps_single_quote(&format!("{}.old", target_exe.display()));
    let relaunch_bool = if relaunch { "$true" } else { "$false" };

    format!(
        "$ErrorActionPreference = 'Stop'\n\
$TargetPid = {pid}\n\
$Staged = {staged_q}\n\
$Target = {target_q}\n\
$Backup = {old_q}\n\
$Relaunch = {relaunch_bool}\n\
\n\
for ($i = 0; $i -lt 150; $i++) {{\n\
    if (-not (Get-Process -Id $TargetPid -ErrorAction SilentlyContinue)) {{ break }}\n\
    Start-Sleep -Milliseconds 100\n\
}}\n\
\n\
$replaced = $false\n\
for ($attempt = 0; $attempt -lt 12; $attempt++) {{\n\
    try {{\n\
        if (Test-Path -LiteralPath $Backup) {{\n\
            Remove-Item -LiteralPath $Backup -Force -ErrorAction SilentlyContinue\n\
        }}\n\
        if (Test-Path -LiteralPath $Target) {{\n\
            Move-Item -LiteralPath $Target -Destination $Backup -Force\n\
        }}\n\
        Copy-Item -LiteralPath $Staged -Destination $Target -Force\n\
        Remove-Item -LiteralPath $Backup -Force -ErrorAction SilentlyContinue\n\
        $replaced = $true\n\
        break\n\
    }} catch {{\n\
        if ((-not (Test-Path -LiteralPath $Target)) -and (Test-Path -LiteralPath $Backup)) {{\n\
            Move-Item -LiteralPath $Backup -Destination $Target -Force -ErrorAction SilentlyContinue\n\
        }}\n\
        Start-Sleep -Milliseconds 150\n\
    }}\n\
}}\n\
\n\
if (-not $replaced) {{ exit 1 }}\n\
if ($Relaunch) {{\n\
    Start-Process -FilePath $Target\n\
}}\n\
exit 0\n"
    )
}

/// Applies a staged update onto `install_target`, optionally relaunching the new version.
pub fn apply_staged_update(
    staged_payload: &Path,
    install_target: &InstallTarget,
    relaunch: bool,
) -> Result<(), String> {
    if !staged_payload.exists() {
        return Err("暂存的更新文件不存在，请重新检查更新".to_string());
    }

    let (target_path, needs_elevation) = match install_target {
        InstallTarget::Writable(p) => (p.as_path(), false),
        InstallTarget::NeedsElevation(p) => {
            if !relaunch {
                // Do not pop surprise elevation prompts during silent window close.
                return Err("目标目录需要管理员授权，请点击“立即重启更新”完成安装".to_string());
            }
            (p.as_path(), true)
        }
        InstallTarget::Translocated(_) => {
            return Err(
                "当前处于 macOS 临时隔离路径 (App Translocation)，请先将应用移入 /Applications"
                    .to_string(),
            );
        }
        InstallTarget::Unsupported(reason) => {
            return Err(reason.clone());
        }
    };

    let cache_dir = default_update_cache_dir();
    std::fs::create_dir_all(&cache_dir).map_err(|e| format!("创建更新脚本目录失败: {e}"))?;

    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::process::CommandExt;

        let _ = needs_elevation;
        let script_path = cache_dir.join("apply_update.sh");
        let log_path = cache_dir.join("last_update.log");
        let script = build_macos_apply_script(
            std::process::id(),
            staged_payload,
            target_path,
            relaunch,
            relaunch, // allow_admin_prompt only on interactive restart, never on silent exit
        );
        std::fs::write(&script_path, script)
            .map_err(|e| format!("写入更新脚本失败: {e}"))?;
        let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755));

        let log_out = File::create(&log_path)
            .map(Stdio::from)
            .unwrap_or_else(|_| Stdio::null());
        let log_err = File::options()
            .append(true)
            .open(&log_path)
            .map(Stdio::from)
            .unwrap_or_else(|_| Stdio::null());

        Command::new("/bin/sh")
            .arg(&script_path)
            .stdin(Stdio::null())
            .stdout(log_out)
            .stderr(log_err)
            .process_group(0)
            .spawn()
            .map_err(|e| format!("启动后台更新替换脚本失败: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let script_path = cache_dir.join("apply_update.ps1");
        let script =
            build_windows_apply_script(std::process::id(), staged_payload, target_path, relaunch);
        std::fs::write(&script_path, script)
            .map_err(|e| format!("写入 Windows 更新脚本失败: {e}"))?;

        let mut cmd = Command::new("powershell.exe");
        cmd.creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        if needs_elevation {
            let escaped = ps_single_quote(&script_path.to_string_lossy());
            let elevate_cmd = format!(
                "Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File',{escaped}"
            );
            cmd.args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &elevate_cmd,
            ]);
        } else {
            cmd.args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
            ])
            .arg(&script_path);
        }

        cmd.spawn()
            .map_err(|e| format!("启动 Windows 更新替换脚本失败: {e}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (target_path, needs_elevation);
        Err("当前平台暂不支持静默自更新".to_string())
    }
}

/// Cleans up leftover `.old` binaries on Windows and stale update cache folders on startup.
pub fn cleanup_stale_update_artifacts() {
    #[cfg(target_os = "windows")]
    if let Ok(exe) = std::env::current_exe() {
        let old_path = PathBuf::from(format!("{}.old", exe.display()));
        if old_path.exists() {
            let _ = std::fs::remove_file(old_path);
        }
    }

    let cache_dir = default_update_cache_dir();
    if let Ok(entries) = std::fs::read_dir(&cache_dir) {
        let current_tag = format!("v{CURRENT_VERSION}");
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == current_tag
                || (name.starts_with('v') && parse_semver(&name) <= parse_semver(CURRENT_VERSION))
            {
                let _ = std::fs::remove_dir_all(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison_handles_v_prefix_and_prerelease() {
        assert_eq!(parse_semver("v0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver("V1.2.3-beta.1"), Some((1, 2, 3)));
        assert!(parse_semver("invalid").is_none());

        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
    }

    #[test]
    fn select_platform_asset_picks_matching_os_and_arch() {
        let assets = vec![
            ReleaseAsset {
                name: "Luna-Commander-v0.2.0-macos-arm64.zip".to_string(),
                download_url: "https://example.com/mac-arm.zip".to_string(),
                size: 100,
            },
            ReleaseAsset {
                name: "Luna-Commander-v0.2.0-windows-x86_64.zip".to_string(),
                download_url: "https://example.com/win.zip".to_string(),
                size: 200,
            },
        ];

        assert_eq!(
            select_platform_asset(&assets, "macos", "aarch64")
                .unwrap()
                .name,
            "Luna-Commander-v0.2.0-macos-arm64.zip"
        );
        assert_eq!(
            select_platform_asset(&assets, "windows", "x86_64")
                .unwrap()
                .name,
            "Luna-Commander-v0.2.0-windows-x86_64.zip"
        );
    }

    #[test]
    fn parse_github_release_json_extracts_tag_url_notes_and_asset() {
        let payload = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/jiegun314/luna_commander/releases/tag/v0.2.0",
            "body": "Bug fixes and improvements",
            "assets": [
                {
                    "name": "Luna-Commander-v0.2.0-macos-arm64.zip",
                    "browser_download_url": "https://github.com/jiegun314/luna_commander/releases/download/v0.2.0/Luna-Commander-v0.2.0-macos-arm64.zip",
                    "size": 33401822
                }
            ]
        }"#;

        let info = parse_github_release_json(payload, "macos", "aarch64").unwrap();
        assert_eq!(info.tag_name, "v0.2.0");
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.notes, "Bug fixes and improvements");
        assert_eq!(
            info.asset.unwrap().name,
            "Luna-Commander-v0.2.0-macos-arm64.zip"
        );
    }

    #[test]
    fn parse_redirect_location_extracts_tag_for_fallback() {
        let loc = "https://github.com/jiegun314/luna_commander/releases/tag/v0.3.1";
        assert_eq!(
            parse_redirect_location_tag(loc),
            Some("v0.3.1".to_string())
        );
        assert_eq!(parse_redirect_location_tag("https://github.com/other"), None);
    }

    #[test]
    fn extract_zip_safely_extracts_valid_payload_and_blocks_zip_slip() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let zip_path = dir.path().join("update.zip");
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.add_directory("__MACOSX/", opts).unwrap();
            zw.add_directory("Luna Commander.app/Contents/MacOS/", opts)
                .unwrap();
            zw.start_file("Luna Commander.app/Contents/MacOS/Luna-Commander", opts)
                .unwrap();
            zw.write_all(b"binary").unwrap();
            zw.finish().unwrap();
        }
        let staged = dir.path().join("staged");
        extract_zip_safely(&zip_path, &staged).unwrap();
        let found = find_staged_payload(&staged, "macos").unwrap();
        assert!(found.ends_with("Luna Commander.app"));
        assert!(found.join("Contents/MacOS/Luna-Commander").is_file());
        assert!(!staged.join("__MACOSX").exists());

        // Nested wrapper folder (e.g. Windows staging/Luna-Commander.exe) is also discovered.
        let win_staged = dir.path().join("win_staged");
        std::fs::create_dir_all(win_staged.join("staging")).unwrap();
        std::fs::write(win_staged.join("staging/Luna-Commander.exe"), b"mz").unwrap();
        assert_eq!(
            find_staged_payload(&win_staged, "windows"),
            Some(win_staged.join("staging/Luna-Commander.exe"))
        );

        // Malicious Zip-Slip entry must be rejected
        let bad_zip = dir.path().join("bad.zip");
        {
            let f = std::fs::File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("../evil.exe", opts).unwrap();
            zw.write_all(b"evil").unwrap();
            zw.finish().unwrap();
        }
        assert!(extract_zip_safely(&bad_zip, &dir.path().join("bad_out")).is_err());
    }

    #[test]
    fn generated_macos_and_windows_apply_scripts_have_valid_syntax_for_all_modes() {
        let staged_mac = Path::new("/Users/test/Library/Caches/Luna Commander's.app");
        let target_mac = Path::new("/Applications/Luna Commander.app");

        for (relaunch, admin) in [(false, false), (true, true), (true, false)] {
            let sh = build_macos_apply_script(4242, staged_mac, target_mac, relaunch, admin);
            assert!(!sh.contains("; ;"), "script must never contain empty '; ;'");
            assert!(sh.contains("PID=4242"));

            #[cfg(unix)]
            {
                let dir = tempfile::TempDir::new().unwrap();
                let script_file = dir.path().join("check.sh");
                std::fs::write(&script_file, &sh).unwrap();
                let status = Command::new("/bin/sh")
                    .arg("-n")
                    .arg(&script_file)
                    .status()
                    .expect("run /bin/sh -n");
                assert!(
                    status.success(),
                    "POSIX /bin/sh -n failed for relaunch={relaunch}, admin={admin}:\n{sh}"
                );
            }
        }

        let ps = build_windows_apply_script(
            9001,
            Path::new(r"C:\Temp\Luna's\Luna-Commander.exe"),
            Path::new(r"C:\Program Files\Luna Commander\Luna-Commander.exe"),
            true,
        );
        assert!(ps.contains("$TargetPid = 9001"));
        assert!(ps.contains("Luna''s"));
        assert!(ps.contains("$Relaunch = $true"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_apply_script_replaces_app_bundle_atomically_in_temp_dir() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let staged_app = dir.path().join("staged").join("Luna Commander.app");
        let target_app = dir.path().join("install").join("Luna Commander.app");

        std::fs::create_dir_all(staged_app.join("Contents/MacOS")).unwrap();
        std::fs::write(staged_app.join("Contents/MacOS/Luna-Commander"), b"v0.2.0").unwrap();

        std::fs::create_dir_all(target_app.join("Contents/MacOS")).unwrap();
        std::fs::write(target_app.join("Contents/MacOS/Luna-Commander"), b"v0.1.0").unwrap();

        // Use a non-existent high PID so the wait loop finishes immediately without sleeping.
        let script = build_macos_apply_script(999_999, &staged_app, &target_app, false, false);
        let script_path = dir.path().join("apply.sh");
        std::fs::write(&script_path, script).unwrap();

        let status = Command::new("/bin/sh")
            .arg(&script_path)
            .status()
            .expect("run apply.sh");
        assert!(status.success());

        let updated_bytes =
            std::fs::read(target_app.join("Contents/MacOS/Luna-Commander")).unwrap();
        assert_eq!(updated_bytes, b"v0.2.0");
        assert!(!dir
            .path()
            .join("install")
            .join("Luna Commander.app.update_bak")
            .exists());
    }
}
