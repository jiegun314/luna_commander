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
}
