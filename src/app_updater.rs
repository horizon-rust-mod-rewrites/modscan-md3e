//! Self-updater that checks, downloads, verifies (SHA-256), extracts, and installs builds
//! published to GitHub Releases by GitHub Actions (`.github/workflows/ci.yml`).

use crate::gpu::auto_set_gpu_env_vars;
use crate::storage::AppPaths;
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use flate2::read::GzDecoder;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use tar::Archive;
use zip::ZipArchive;

pub const GITHUB_REPO_OWNER: &str = "horizon-rust-mod-rewrites";
pub const GITHUB_REPO_NAME: &str = "modscan-md3e";
pub const GITHUB_RELEASES_API_URL: &str =
    "https://api.github.com/repos/horizon-rust-mod-rewrites/modscan-md3e/releases?per_page=10";
pub const GITHUB_RELEASES_WEB_URL: &str =
    "https://github.com/horizon-rust-mod-rewrites/modscan-md3e/releases";
const USER_AGENT: &str = "horizon-rust-mod-rewrites/modscan-md3e (https://github.com/horizon-rust-mod-rewrites/modscan-md3e)";
const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);
const TIMESTAMP_SKEW_SECS: i64 = 60;

/// Metadata embedded at compile time by `build.rs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildInfo {
    pub pkg_version: String,
    pub commit_sha: String,
    pub short_sha: String,
    pub build_ref: String,
    pub commit_timestamp: Option<DateTime<Utc>>,
}

impl BuildInfo {
    pub fn current() -> Self {
        let pkg_version = env!("CARGO_PKG_VERSION").to_string();
        let commit_sha = env!("MODSCAN_BUILD_SHA").to_string();
        let short_sha = env!("MODSCAN_BUILD_SHORT_SHA").to_string();
        let build_ref = env!("MODSCAN_BUILD_REF").to_string();
        let raw_ts = env!("MODSCAN_BUILD_TIMESTAMP");
        let commit_timestamp = raw_ts
            .parse::<i64>()
            .ok()
            .and_then(|secs| DateTime::<Utc>::from_timestamp(secs, 0));

        Self {
            pkg_version,
            commit_sha,
            short_sha,
            build_ref,
            commit_timestamp,
        }
    }

    pub fn display_label(&self) -> String {
        if self.short_sha != "unknown" && !self.short_sha.is_empty() {
            if self.build_ref.is_empty() {
                format!("v{} ({})", self.pkg_version, self.short_sha)
            } else {
                format!(
                    "v{} ({}, {})",
                    self.pkg_version, self.short_sha, self.build_ref
                )
            }
        } else {
            format!("v{}", self.pkg_version)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveKind {
    TarGz,
    Zip,
}

/// Maps a target OS/architecture to the matching CI release artifact in `.github/workflows/ci.yml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformTarget {
    pub target_name: &'static str,
    pub archive_name: &'static str,
    pub checksum_name: &'static str,
    pub bin_name: &'static str,
    pub archive_kind: ArchiveKind,
}

pub fn platform_target_for(os: &str, arch: &str) -> Option<PlatformTarget> {
    match (os, arch) {
        ("linux", "x86_64") => Some(PlatformTarget {
            target_name: "linux-x86_64",
            archive_name: "modscan-md3e-linux-x86_64.tar.gz",
            checksum_name: "modscan-md3e-linux-x86_64.tar.gz.sha256",
            bin_name: "modscan-md3e",
            archive_kind: ArchiveKind::TarGz,
        }),
        ("windows", "x86_64") => Some(PlatformTarget {
            target_name: "windows-x86_64",
            archive_name: "modscan-md3e-windows-x86_64.zip",
            checksum_name: "modscan-md3e-windows-x86_64.zip.sha256",
            bin_name: "modscan-md3e.exe",
            archive_kind: ArchiveKind::Zip,
        }),
        ("macos", "aarch64") => Some(PlatformTarget {
            target_name: "macos-arm64",
            archive_name: "modscan-md3e-macos-arm64.tar.gz",
            checksum_name: "modscan-md3e-macos-arm64.tar.gz.sha256",
            bin_name: "modscan-md3e",
            archive_kind: ArchiveKind::TarGz,
        }),
        _ => None,
    }
}

pub fn current_platform_target() -> Option<PlatformTarget> {
    platform_target_for(std::env::consts::OS, std::env::consts::ARCH)
}

#[derive(Clone, Debug, Deserialize)]
pub struct GitHubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    pub html_url: String,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub assets: Vec<GitHubReleaseAsset>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GitHubReleaseAsset {
    pub name: String,
    pub size: u64,
    pub browser_download_url: String,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteAppBuild {
    pub tag_name: String,
    pub release_name: String,
    pub commit_sha: Option<String>,
    pub short_sha: Option<String>,
    pub prerelease: bool,
    pub html_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub asset_updated_at: Option<DateTime<Utc>>,
    pub checksum_url: Option<String>,
    pub asset_digest_sha256: Option<String>,
}

impl RemoteAppBuild {
    pub fn display_label(&self) -> String {
        if let Some(short) = &self.short_sha {
            if self.tag_name.eq_ignore_ascii_case("nightly") {
                format!("Nightly ({short})")
            } else {
                format!("{} ({short})", self.tag_name)
            }
        } else if !self.release_name.trim().is_empty() {
            self.release_name.trim().to_string()
        } else {
            self.tag_name.clone()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateAvailability {
    UpdateAvailable,
    UpToDate,
    LocalAhead,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateCheckResult {
    pub current: BuildInfo,
    pub target: PlatformTarget,
    pub remote: RemoteAppBuild,
    pub availability: UpdateAvailability,
}

/// Progress messages streamed from the background app updater thread to the UI.
#[derive(Clone, Debug)]
pub enum AppUpdateProgress {
    Stage(String),
    Downloading {
        downloaded: u64,
        total: u64,
    },
    Verifying,
    Installing,
    Installed {
        executable_path: PathBuf,
        target_label: String,
    },
    Cancelled,
    Failed(String),
}

fn is_hex_sha(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Extracts the commit SHA from release titles like `"Nightly (abfc47171f98f5d776a2ba9b5b3e11b41f8f1942)"`.
pub fn parse_commit_sha_from_release_name(name: &str) -> Option<String> {
    let mut rest = name;
    while let Some(open) = rest.find('(') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            break;
        };
        let token = after_open[..close].trim();
        if is_hex_sha(token) {
            return Some(token.to_ascii_lowercase());
        }
        rest = &after_open[close + 1..];
    }
    None
}

/// Parses a SHA-256 hex digest from GitHub's `asset.digest` field (`"sha256:<hex>"`).
pub fn parse_asset_digest_sha256(digest: Option<&str>) -> Option<String> {
    let raw = digest?.trim();
    let hex = raw
        .strip_prefix("sha256:")
        .or_else(|| raw.strip_prefix("SHA256:"))?;
    if is_sha256_hex(hex) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

/// Extracts the SHA-256 hex checksum for `asset_name` from a `.sha256` file or `SHA256SUMS.txt`.
pub fn parse_sha256_for_asset(text: &str, asset_name: &str) -> Option<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }

    if lines.len() == 1 && is_sha256_hex(lines[0]) {
        return Some(lines[0].to_ascii_lowercase());
    }

    for line in &lines {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        if !is_sha256_hex(hash) {
            continue;
        }
        let Some(raw_filename) = parts.next() else {
            continue;
        };
        let filename = raw_filename.trim_start_matches('*');
        if filename == asset_name
            || filename
                .strip_suffix(asset_name)
                .is_some_and(|prefix| prefix.ends_with('/') || prefix.ends_with('\\'))
        {
            return Some(hash.to_ascii_lowercase());
        }
    }

    None
}

/// Selects the newest non-draft GitHub Release containing the matching artifact for `target`.
///
/// Ranks by `asset.updated_at.or(release.published_at)` because `softprops/action-gh-release@v2`
/// preserves the original `published_at` timestamp when replacing assets on the rolling `nightly` tag.
pub fn select_latest_release_for_target(
    releases: &[GitHubRelease],
    target: &PlatformTarget,
) -> Option<RemoteAppBuild> {
    releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|release| {
            let asset = release
                .assets
                .iter()
                .find(|a| a.name == target.archive_name)?;
            let checksum_url = release
                .assets
                .iter()
                .find(|a| a.name == target.checksum_name)
                .or_else(|| release.assets.iter().find(|a| a.name == "SHA256SUMS.txt"))
                .map(|a| a.browser_download_url.clone());
            let commit_sha = parse_commit_sha_from_release_name(&release.name);
            let short_sha = commit_sha
                .as_deref()
                .map(|s| s.chars().take(7).collect::<String>());
            let timestamp = asset.updated_at.or(release.published_at);

            Some((
                timestamp,
                RemoteAppBuild {
                    tag_name: release.tag_name.clone(),
                    release_name: release.name.clone(),
                    commit_sha,
                    short_sha,
                    prerelease: release.prerelease,
                    html_url: release.html_url.clone(),
                    asset_name: asset.name.clone(),
                    asset_url: asset.browser_download_url.clone(),
                    asset_size: asset.size,
                    asset_updated_at: timestamp,
                    checksum_url,
                    asset_digest_sha256: parse_asset_digest_sha256(asset.digest.as_deref()),
                },
            ))
        })
        .max_by_key(|(ts, _)| *ts)
        .map(|(_, build)| build)
}

/// Compares the running build against the selected remote GitHub Actions release.
pub fn evaluate_update_availability(
    current: &BuildInfo,
    remote: &RemoteAppBuild,
) -> UpdateAvailability {
    if is_hex_sha(&current.commit_sha)
        && let Some(remote_sha) = remote.commit_sha.as_deref().filter(|s| is_hex_sha(s))
    {
        let cur = current.commit_sha.to_ascii_lowercase();
        let rem = remote_sha.to_ascii_lowercase();
        if cur.starts_with(&rem) || rem.starts_with(&cur) {
            return UpdateAvailability::UpToDate;
        }
        if let (Some(cur_ts), Some(rem_ts)) = (current.commit_timestamp, remote.asset_updated_at)
            && cur_ts > rem_ts + chrono::Duration::seconds(TIMESTAMP_SKEW_SECS)
        {
            return UpdateAvailability::LocalAhead;
        }
        return UpdateAvailability::UpdateAvailable;
    }

    if let (Ok(cur_ver), Ok(rem_ver)) = (
        Version::parse(current.pkg_version.trim_start_matches('v')),
        Version::parse(remote.tag_name.trim_start_matches('v')),
    ) {
        return match rem_ver.cmp(&cur_ver) {
            std::cmp::Ordering::Greater => UpdateAvailability::UpdateAvailable,
            std::cmp::Ordering::Less => UpdateAvailability::LocalAhead,
            std::cmp::Ordering::Equal => {
                if current.build_ref == remote.tag_name {
                    UpdateAvailability::UpToDate
                } else if current
                    .commit_timestamp
                    .zip(remote.asset_updated_at)
                    .is_some_and(|(c, r)| r > c + chrono::Duration::seconds(TIMESTAMP_SKEW_SECS))
                {
                    UpdateAvailability::UpdateAvailable
                } else {
                    UpdateAvailability::UpToDate
                }
            }
        };
    }

    UpdateAvailability::UpdateAvailable
}

/// Computes lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Extracts the matching regular file `bin_name` from a `.tar.gz` archive into `dest_path`.
/// Rejects path-traversal entries (`..`) and matches on file name to support `./<bin>` entries
/// created by `tar -czf ... -C dist .`.
pub fn extract_binary_from_tar_gz(
    archive_path: &Path,
    bin_name: &str,
    dest_path: &Path,
) -> Result<()> {
    let file = File::open(archive_path)
        .with_context(|| format!("failed to open archive {}", archive_path.display()))?;
    let decoder = GzDecoder::new(file);
    let mut archive = Archive::new(decoder);

    for entry in archive
        .entries()
        .context("failed to read tar archive entries")?
    {
        let mut entry = entry.context("corrupt tar entry")?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().context("invalid path in tar archive")?;
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            bail!("refusing unsafe path traversal entry in tar archive: {}", path.display());
        }
        let matches_bin = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name == bin_name);
        if matches_bin {
            if let Some(parent) = dest_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(dest_path)
                .with_context(|| format!("failed to create {}", dest_path.display()))?;
            io::copy(&mut entry, &mut out)
                .with_context(|| format!("failed to extract {bin_name} from tar.gz"))?;
            out.flush()?;
            return Ok(());
        }
    }

    bail!(
        "executable `{bin_name}` not found inside {}",
        archive_path.display()
    )
}

/// Extracts the matching file `bin_name` from a `.zip` archive into `dest_path`.
/// Uses `enclosed_name()` to reject zip-slip path traversal entries.
pub fn extract_binary_from_zip(
    archive_path: &Path,
    bin_name: &str,
    dest_path: &Path,
) -> Result<()> {
    let file = File::open(archive_path)
        .with_context(|| format!("failed to open archive {}", archive_path.display()))?;
    let mut archive = ZipArchive::new(file).context("failed to read zip archive")?;

    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx).context("corrupt zip entry")?;
        if entry.is_dir() {
            continue;
        }
        let Some(safe_path) = entry.enclosed_name() else {
            bail!("refusing unsafe path traversal entry in zip archive: {}", entry.name());
        };
        let matches_bin = safe_path.file_name().and_then(|n| n.to_str()).is_some_and(
            |name| {
                #[cfg(target_os = "windows")]
                {
                    name.eq_ignore_ascii_case(bin_name)
                }
                #[cfg(not(target_os = "windows"))]
                {
                    name == bin_name
                }
            },
        );
        if matches_bin {
            if let Some(parent) = dest_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(dest_path)
                .with_context(|| format!("failed to create {}", dest_path.display()))?;
            io::copy(&mut entry, &mut out)
                .with_context(|| format!("failed to extract {bin_name} from zip"))?;
            out.flush()?;
            return Ok(());
        }
    }

    bail!(
        "executable `{bin_name}` not found inside {}",
        archive_path.display()
    )
}

/// Appends `suffix` directly to a path's filename (e.g., `app.exe` -> `app.exe.old`).
pub fn sibling_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut raw: OsString = path.as_os_str().to_os_string();
    raw.push(suffix);
    PathBuf::from(raw)
}

/// Atomically replaces `target_exe` with `staged_new` (preserving executable bits on Unix and
/// using the Windows rename-aside `.old` dance so a running `.exe` can be updated in place).
pub fn replace_executable(staged_new: &Path, target_exe: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let base_mode = fs::metadata(target_exe)
            .map(|m| m.permissions().mode())
            .unwrap_or(0o755);
        let mode = (base_mode & 0o777) | 0o755;
        fs::set_permissions(staged_new, fs::Permissions::from_mode(mode))
            .with_context(|| format!("failed to set executable permissions on {}", staged_new.display()))?;
        fs::rename(staged_new, target_exe).with_context(|| {
            format!(
                "failed to replace {} with {}",
                target_exe.display(),
                staged_new.display()
            )
        })?;
        Ok(())
    }

    #[cfg(windows)]
    {
        let old_backup = sibling_with_suffix(target_exe, ".old");
        if old_backup.exists() {
            if let Err(err) = fs::remove_file(&old_backup)
                && err.kind() != io::ErrorKind::NotFound
            {
                return Err(err).with_context(|| {
                    format!(
                        "failed to remove previous backup {}",
                        old_backup.display()
                    )
                });
            }
        }
        fs::rename(target_exe, &old_backup).with_context(|| {
            format!(
                "failed to move current executable aside to {}",
                old_backup.display()
            )
        })?;
        if let Err(err) = fs::rename(staged_new, target_exe) {
            let _ = fs::rename(&old_backup, target_exe);
            return Err(err).with_context(|| {
                format!(
                    "failed to move new executable into place at {} (rolled back)",
                    target_exe.display()
                )
            });
        }
        Ok(())
    }
}

/// Resolves the canonical path to the currently running executable.
pub fn resolve_current_executable() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("failed to determine current executable path")?;
    Ok(fs::canonicalize(&exe).unwrap_or(exe))
}

/// Removes leftover `<exe>.old` and `<exe>.new` files created by a previous in-place update.
pub fn cleanup_stale_update_artifacts() {
    let Ok(exe) = resolve_current_executable() else {
        return;
    };
    for suffix in [".old", ".new"] {
        let stale = sibling_with_suffix(&exe, suffix);
        let _ = fs::remove_file(stale);
    }
}

/// Launches the updated executable with the original arguments, clearing GPU env vars that
/// this process set automatically so the new binary re-runs fresh integrated-GPU detection.
pub fn spawn_restarted_executable(exe_path: &Path) -> Result<()> {
    let mut cmd = Command::new(exe_path);
    cmd.args(std::env::args_os().skip(1));
    for key in auto_set_gpu_env_vars() {
        cmd.env_remove(key);
    }
    cmd.spawn()
        .with_context(|| format!("failed to launch updated executable {}", exe_path.display()))?;
    Ok(())
}

fn build_github_client(timeout: Duration) -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .timeout(timeout)
        .build()
        .context("failed to build HTTP client")
}

fn add_optional_github_auth(req: reqwest::blocking::RequestBuilder) -> reqwest::blocking::RequestBuilder {
    let req = req
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");

    let token = std::env::var("GITHUB_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("GH_TOKEN")
                .ok()
                .filter(|s| !s.trim().is_empty())
        });

    if let Some(tok) = token {
        req.bearer_auth(tok.trim())
    } else {
        req
    }
}

/// Queries GitHub Releases published by GitHub Actions for the newest build matching this platform.
pub fn check_for_app_update() -> Result<UpdateCheckResult> {
    let target = current_platform_target().with_context(|| {
        format!(
            "No prebuilt GitHub Actions artifact is configured for {}/{}. Download manually from {GITHUB_RELEASES_WEB_URL}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;

    let client = build_github_client(Duration::from_secs(30))?;
    let resp = add_optional_github_auth(client.get(GITHUB_RELEASES_API_URL))
        .send()
        .context("failed to reach GitHub Releases API")?;

    let status = resp.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        bail!(
            "GitHub API rate limit reached (HTTP {status}). Wait a few minutes, set GITHUB_TOKEN, or open {GITHUB_RELEASES_WEB_URL}."
        );
    }
    if !status.is_success() {
        bail!("GitHub Releases API returned HTTP {status}");
    }

    let releases: Vec<GitHubRelease> = resp
        .json()
        .context("failed to parse GitHub Releases API response")?;
    let remote = select_latest_release_for_target(&releases, &target).with_context(|| {
        format!(
            "No GitHub Actions release asset named `{}` was found. Check {GITHUB_RELEASES_WEB_URL}",
            target.archive_name
        )
    })?;

    let current = BuildInfo::current();
    let availability = evaluate_update_availability(&current, &remote);
    Ok(UpdateCheckResult {
        current,
        target,
        remote,
        availability,
    })
}

fn check_cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        bail!("App update cancelled");
    }
    Ok(())
}

/// Downloads, SHA-256-verifies, extracts, and atomically installs `remote` on a background thread.
pub fn run_app_update_install(
    paths: AppPaths,
    remote: RemoteAppBuild,
    target: PlatformTarget,
    cancel: Arc<AtomicBool>,
    tx: Sender<AppUpdateProgress>,
) {
    let result = run_install_inner(&paths, &remote, &target, &cancel, &tx);
    match result {
        Ok(exe_path) => {
            let _ = tx.send(AppUpdateProgress::Installed {
                executable_path: exe_path,
                target_label: remote.display_label(),
            });
        }
        Err(err) => {
            if cancel.load(Ordering::Relaxed) {
                let _ = tx.send(AppUpdateProgress::Cancelled);
            } else {
                let _ = tx.send(AppUpdateProgress::Failed(format!("{err:#}")));
            }
        }
    }
}

fn run_install_inner(
    paths: &AppPaths,
    remote: &RemoteAppBuild,
    target: &PlatformTarget,
    cancel: &AtomicBool,
    tx: &Sender<AppUpdateProgress>,
) -> Result<PathBuf> {
    let updates_dir = paths.updates_dir();
    fs::create_dir_all(&updates_dir)
        .with_context(|| format!("failed to create {}", updates_dir.display()))?;
    let part_path = updates_dir.join(format!("{}.part", remote.asset_name));
    let _ = fs::remove_file(&part_path);

    let outcome = (|| -> Result<PathBuf> {
        check_cancelled(cancel)?;
        let _ = tx.send(AppUpdateProgress::Stage(format!(
            "Connecting to download {}...",
            remote.asset_name
        )));

        let client = build_github_client(Duration::from_secs(300))?;
        let mut resp = client
            .get(&remote.asset_url)
            .send()
            .with_context(|| format!("failed to download {}", remote.asset_url))?;
        let status = resp.status();
        if !status.is_success() {
            bail!("Download failed with HTTP {status}");
        }

        let total = resp.content_length().unwrap_or(remote.asset_size);
        let mut downloaded = 0u64;
        let mut hasher = Sha256::new();
        let mut out_file = File::create(&part_path)
            .with_context(|| format!("failed to create {}", part_path.display()))?;
        let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];
        let mut last_emit = Instant::now();
        let _ = tx.send(AppUpdateProgress::Downloading { downloaded, total });

        loop {
            check_cancelled(cancel)?;
            let read = resp
                .read(&mut buf)
                .context("failed while reading update download stream")?;
            if read == 0 {
                break;
            }
            out_file
                .write_all(&buf[..read])
                .context("failed to write update archive to disk")?;
            hasher.update(&buf[..read]);
            downloaded += read as u64;

            if last_emit.elapsed() >= PROGRESS_INTERVAL || (total > 0 && downloaded >= total) {
                let _ = tx.send(AppUpdateProgress::Downloading { downloaded, total });
                last_emit = Instant::now();
            }
        }
        out_file.flush()?;
        drop(out_file);

        let actual_sha256 = hex::encode(hasher.finalize());
        check_cancelled(cancel)?;
        let _ = tx.send(AppUpdateProgress::Verifying);

        let expected_sha256 = resolve_expected_sha256(&client, remote)?;
        if !actual_sha256.eq_ignore_ascii_case(&expected_sha256) {
            bail!(
                "SHA-256 verification failed for {} (expected {expected_sha256}, got {actual_sha256})",
                remote.asset_name
            );
        }

        check_cancelled(cancel)?;
        let _ = tx.send(AppUpdateProgress::Installing);

        let target_exe = resolve_current_executable()?;
        let staged_new = sibling_with_suffix(&target_exe, ".new");
        let _ = fs::remove_file(&staged_new);

        let extract_res = match target.archive_kind {
            ArchiveKind::TarGz => {
                extract_binary_from_tar_gz(&part_path, target.bin_name, &staged_new)
            }
            ArchiveKind::Zip => extract_binary_from_zip(&part_path, target.bin_name, &staged_new),
        };
        if let Err(err) = extract_res {
            let _ = fs::remove_file(&staged_new);
            return Err(err);
        }

        if let Err(err) = replace_executable(&staged_new, &target_exe) {
            let _ = fs::remove_file(&staged_new);
            return Err(err);
        }

        Ok(target_exe)
    })();

    let _ = fs::remove_file(&part_path);
    outcome
}

fn resolve_expected_sha256(
    client: &reqwest::blocking::Client,
    remote: &RemoteAppBuild,
) -> Result<String> {
    if let Some(checksum_url) = &remote.checksum_url
        && let Ok(resp) = client.get(checksum_url).send()
        && resp.status().is_success()
        && let Ok(body) = resp.text()
        && let Some(parsed) = parse_sha256_for_asset(&body, &remote.asset_name)
    {
        return Ok(parsed);
    }

    if let Some(digest) = &remote.asset_digest_sha256 {
        return Ok(digest.clone());
    }

    bail!(
        "No SHA-256 checksum was published for {}; refusing unverified install",
        remote.asset_name
    )
}
