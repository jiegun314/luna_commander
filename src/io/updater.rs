use serde_json::Value;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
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
        "windows" => pick(&|n| n.contains("windows") && (n.contains("x86_64") || n.contains("x64")))
            .or_else(|| pick(&|n| n.contains("windows") || n.ends_with(".exe"))),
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
pub fn parse_github_release_json(json_str: &str, os: &str, arch: &str) -> Result<ReleaseInfo, String> {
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
    let download_url =
        format!("https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases/download/{tag_name}/{name}");
    Some(ReleaseAsset {
        name,
        download_url,
        size: 0,
    })
}

/// Checks GitHub for a newer release using REST API with a redirect-header fallback.
pub fn check_for_updates(mirror_prefix: Option<&str>) -> Result<Option<ReleaseInfo>, String> {
    let api_url = format!("https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/latest");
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
#[derive(Debug, Clone)]
pub struct PreparedUpdate {
    pub version: String,
    pub archive_path: PathBuf,
    pub staged_payload: PathBuf,
}

/// Returns the cache directory used to store silent update downloads and extracted payloads.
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

/// Safely extracts a `.zip` archive into `dest_dir`, blocking Zip-Slip traversal paths.
pub fn extract_zip_safely(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("无法打开更新压缩包: {e}"))?;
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
        if rel.as_os_str().is_empty() {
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
            let mut out = std::fs::File::create(&target)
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

/// Locates the extracted platform payload (`.app` on macOS, `.exe` on Windows).
pub fn find_staged_payload(staged_dir: &Path, os: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(staged_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if os == "macos" && path.is_dir() && name.ends_with(".app") {
            return Some(path);
        }
        if os == "windows" && path.is_file() && name.ends_with(".exe") {
            return Some(path);
        }
    }
    None
}

/// Checks for updates, downloads the platform `.zip`, and extracts it for silent installation.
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
    if !asset.name.to_lowercase().ends_with(".zip") {
        return Ok(None);
    }

    let version_dir = default_update_cache_dir().join(format!("v{}", info.version));
    let archive_path = version_dir.join(&asset.name);
    let staged_dir = version_dir.join("staged");

    if !archive_path.is_file() {
        download_release_asset(
            &asset.download_url,
            mirror_prefix,
            &version_dir,
            &asset.name,
            cancel,
            |_, _| {},
        )?;
    }

    if cancel.load(Ordering::Relaxed) {
        return Err("静默更新已取消".to_string());
    }

    let staged_payload = match find_staged_payload(&staged_dir, std::env::consts::OS) {
        Some(existing) => existing,
        None => {
            extract_zip_safely(&archive_path, &staged_dir)?;
            find_staged_payload(&staged_dir, std::env::consts::OS)
                .ok_or_else(|| "更新包中未找到当前平台的可执行程序".to_string())?
        }
    };

    Ok(Some(PreparedUpdate {
        version: info.version,
        archive_path,
        staged_payload,
    }))
}

/// Returns the writable installation target for self-replacement (`.app` on macOS, `.exe` on Windows),
/// or `None` when running unbundled (`cargo run`) or in a read-only/translocated location.
pub fn detect_install_target() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;

    #[cfg(target_os = "macos")]
    {
        // Expected layout: .../Luna Commander.app/Contents/MacOS/tc-egui
        let macos_dir = exe.parent()?;
        let contents_dir = macos_dir.parent()?;
        let app_dir = contents_dir.parent()?;
        let is_app_bundle = macos_dir.file_name().is_some_and(|n| n == "MacOS")
            && contents_dir.file_name().is_some_and(|n| n == "Contents")
            && app_dir
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("app"));
        if !is_app_bundle {
            return None;
        }
        let app_str = app_dir.to_string_lossy();
        if app_str.contains("/AppTranslocation/") {
            return None;
        }
        let parent = app_dir.parent()?;
        if !is_dir_writable(parent) {
            return None;
        }
        Some(app_dir.to_path_buf())
    }

    #[cfg(target_os = "windows")]
    {
        let parent = exe.parent()?;
        if !is_dir_writable(parent) {
            return None;
        }
        Some(exe)
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = exe;
        None
    }
}

/// Applies a staged update onto `target_path`, optionally relaunching the new version.
pub fn apply_staged_update(
    staged_payload: &Path,
    target_path: &Path,
    relaunch: bool,
) -> Result<(), String> {
    if !staged_payload.exists() {
        return Err("暂存的更新文件不存在".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        let pid = std::process::id();
        let staged_esc = shell_single_quote(&staged_payload.to_string_lossy());
        let target_esc = shell_single_quote(&target_path.to_string_lossy());
        let backup_esc = shell_single_quote(&format!("{}.update_bak", target_path.display()));
        let relaunch_cmd = if relaunch {
            format!("open -n {target_esc}")
        } else {
            String::new()
        };
        let script = format!(
            "i=0; while kill -0 {pid} 2>/dev/null && [ $i -lt 150 ]; do sleep 0.1; i=$((i+1)); done; \
             rm -rf {backup_esc}; \
             if mv {target_esc} {backup_esc}; then \
               if ditto {staged_esc} {target_esc}; then \
                 rm -rf {backup_esc}; \
                 xattr -dr com.apple.quarantine {target_esc} 2>/dev/null || true; \
                 {relaunch_cmd}; \
               else \
                 mv {backup_esc} {target_esc} 2>/dev/null || true; \
               fi; \
             fi"
        );
        std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("启动更新替换脚本失败: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let old_path = PathBuf::from(format!("{}.old", target_path.display()));
        let _ = std::fs::remove_file(&old_path);
        std::fs::rename(target_path, &old_path)
            .map_err(|e| format!("重命名旧版程序失败: {e}"))?;
        if let Err(e) = std::fs::copy(staged_payload, target_path) {
            let _ = std::fs::rename(&old_path, target_path);
            return Err(format!("写入新版程序失败: {e}"));
        }
        if relaunch {
            std::process::Command::new(target_path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("重启新版程序失败: {e}"))?;
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (staged_payload, target_path, relaunch);
        Err("当前平台暂不支持静默自更新".to_string())
    }
}

#[cfg(target_os = "macos")]
fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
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
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == current_tag || name.starts_with("v") && parse_semver(&name) <= parse_semver(CURRENT_VERSION) {
                let _ = std::fs::remove_dir_all(entry.path());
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
        assert_eq!(parse_redirect_location_tag(loc), Some("v0.3.1".to_string()));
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
            zw.add_directory("Luna Commander.app/Contents/MacOS/", opts)
                .unwrap();
            zw.start_file("Luna Commander.app/Contents/MacOS/tc-egui", opts)
                .unwrap();
            zw.write_all(b"binary").unwrap();
            zw.finish().unwrap();
        }
        let staged = dir.path().join("staged");
        extract_zip_safely(&zip_path, &staged).unwrap();
        let found = find_staged_payload(&staged, "macos").unwrap();
        assert!(found.ends_with("Luna Commander.app"));
        assert!(found.join("Contents/MacOS/tc-egui").is_file());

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
}
