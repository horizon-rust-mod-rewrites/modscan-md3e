//! Background "Update Hopper" pipeline: git sync, Library::load, Modrinth JAR download + SHA-1,
//! parallel Horizon/Sunrise re-scan via `rayon`, and atomic cache persistence.

use crate::model::{
    ModManifestEntry, ModScanRecord, ScanCache, Sha1Integrity, TargetKind, UpdateDiffSummary,
};
use crate::scanner::scan_jar_both_targets;
use crate::storage::{AppPaths, save_scan_cache_atomic, sha1_hex};
use anyhow::{Context, Result, bail};
use chrono::Utc;
use hopper_core::library::Library;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

pub const HOPPER_REPO_URL: &str = "https://github.com/hopper-rust/hopper.git";
const USER_AGENT: &str = "horizon-rust-mod-rewrites/modscan-md3e (https://github.com/horizon-rust-mod-rewrites/modscan-md3e)";

/// Progress updates streamed from the background updater thread to the UI.
#[derive(Clone, Debug)]
pub enum UpdateProgress {
    Stage {
        label: String,
        fraction: Option<f32>,
    },
    Downloading {
        done: usize,
        total: usize,
        current_mod: String,
    },
    Scanning {
        done: usize,
        total: usize,
        current_mod: String,
    },
    Completed {
        horizon: Box<ScanCache>,
        sunrise: Box<ScanCache>,
        diff: UpdateDiffSummary,
    },
    Cancelled,
    Failed(String),
}

#[derive(Debug, Deserialize)]
struct ModrinthVersionResponse {
    files: Vec<ModrinthFile>,
}

#[derive(Debug, Deserialize)]
struct ModrinthFile {
    url: String,
    #[serde(default)]
    primary: bool,
    hashes: ModrinthHashes,
}

#[derive(Debug, Deserialize)]
struct ModrinthHashes {
    #[serde(default)]
    sha1: String,
}

/// Run the complete Update Hopper workflow on a background thread.
pub fn run_update_pipeline(
    paths: AppPaths,
    manifest: Vec<ModManifestEntry>,
    prev_horizon: Option<ScanCache>,
    prev_sunrise: Option<ScanCache>,
    cancel: Arc<AtomicBool>,
    tx: Sender<UpdateProgress>,
) {
    let result = run_update_inner(
        &paths,
        &manifest,
        prev_horizon.as_ref(),
        prev_sunrise.as_ref(),
        &cancel,
        &tx,
    );
    match result {
        Ok((horizon, sunrise, diff)) => {
            let _ = tx.send(UpdateProgress::Completed {
                horizon: Box::new(horizon),
                sunrise: Box::new(sunrise),
                diff,
            });
        }
        Err(err) => {
            if cancel.load(Ordering::Relaxed) {
                let _ = tx.send(UpdateProgress::Cancelled);
            } else {
                let _ = tx.send(UpdateProgress::Failed(format!("{err:#}")));
            }
        }
    }
}

fn check_cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        bail!("Update cancelled by user");
    }
    Ok(())
}

fn run_update_inner(
    paths: &AppPaths,
    manifest: &[ModManifestEntry],
    prev_horizon: Option<&ScanCache>,
    prev_sunrise: Option<&ScanCache>,
    cancel: &AtomicBool,
    tx: &Sender<UpdateProgress>,
) -> Result<(ScanCache, ScanCache, UpdateDiffSummary)> {
    paths.ensure_dirs()?;
    check_cancelled(cancel)?;

    let _ = tx.send(UpdateProgress::Stage {
        label: "Syncing Hopper mapping library...".into(),
        fraction: None,
    });
    let (commit_sha, commit_date) = sync_hopper_repo(&paths.hopper_repo_dir())?;
    check_cancelled(cancel)?;

    let _ = tx.send(UpdateProgress::Stage {
        label: format!("Loading Hopper library ({commit_sha})..."),
        fraction: None,
    });
    let library = Library::load(&paths.hopper_library_dir())
        .map_err(|e| anyhow::anyhow!("failed to load Hopper library: {e}"))?;
    let total_mappings = library.entries.len();
    check_cancelled(cancel)?;

    // Ensure all JARs exist in `jars/<sha1>.jar`
    let client = reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(30))
        .build()
        .context("failed to build HTTP client")?;

    let total_mods = manifest.len();
    let mut jar_inputs: Vec<(ModManifestEntry, Option<Vec<u8>>, Sha1Integrity)> =
        Vec::with_capacity(total_mods);
    let mut jars_downloaded = 0usize;

    for (idx, entry) in manifest.iter().enumerate() {
        check_cancelled(cancel)?;
        let _ = tx.send(UpdateProgress::Downloading {
            done: idx,
            total: total_mods,
            current_mod: entry.title.clone(),
        });

        let cache_key = if !entry.sha1.is_empty() {
            entry.sha1.clone()
        } else if !entry.version_id.is_empty() {
            entry.version_id.clone()
        } else {
            entry.slug.clone()
        };
        let jar_file = paths.jar_path(&cache_key);

        let (bytes_opt, sha1_info) = if jar_file.exists() {
            match std::fs::read(&jar_file) {
                Ok(bytes) => {
                    let computed = sha1_hex(&bytes);
                    let integrity = Sha1Integrity {
                        input_sha1: entry.sha1.clone(),
                        modrinth_sha1: if !entry.sha1.is_empty() {
                            Some(entry.sha1.clone())
                        } else {
                            None
                        },
                        scanned_sha1: Some(computed),
                    };
                    (Some(bytes), integrity)
                }
                Err(_) => download_and_cache_jar(&client, entry, &jar_file, &mut jars_downloaded),
            }
        } else {
            download_and_cache_jar(&client, entry, &jar_file, &mut jars_downloaded)
        };

        jar_inputs.push((entry.clone(), bytes_opt, sha1_info));
    }

    check_cancelled(cancel)?;

    // Parallel re-scan across all JARs using rayon
    let scanned_counter = AtomicUsize::new(0);
    let pairs: Vec<(ModScanRecord, ModScanRecord)> = jar_inputs
        .into_par_iter()
        .map(|(entry, bytes_opt, sha1_info)| {
            let done = scanned_counter.fetch_add(1, Ordering::Relaxed) + 1;
            let _ = tx.send(UpdateProgress::Scanning {
                done,
                total: total_mods,
                current_mod: entry.title.clone(),
            });

            if cancel.load(Ordering::Relaxed) {
                return (
                    ModScanRecord::pending(entry.clone(), TargetKind::Horizon),
                    ModScanRecord::pending(entry, TargetKind::Sunrise),
                );
            }

            match bytes_opt {
                Some(bytes) => scan_jar_both_targets(&entry, &bytes, &library, sha1_info),
                None => {
                    let mut h = ModScanRecord::pending(entry.clone(), TargetKind::Horizon);
                    h.summary = "Failed to download JAR from Modrinth.".into();
                    h.sha1 = sha1_info.clone();
                    let mut s = ModScanRecord::pending(entry, TargetKind::Sunrise);
                    s.summary = "Failed to download JAR from Modrinth.".into();
                    s.sha1 = sha1_info;
                    (h, s)
                }
            }
        })
        .collect();

    check_cancelled(cancel)?;

    let mut horizon_mods = Vec::with_capacity(pairs.len());
    let mut sunrise_mods = Vec::with_capacity(pairs.len());
    for (h, s) in pairs {
        horizon_mods.push(h);
        sunrise_mods.push(s);
    }

    let now = Utc::now();
    let horizon_cache = ScanCache {
        schema_version: ScanCache::SCHEMA_VERSION,
        target: TargetKind::Horizon,
        hopper_commit: commit_sha.clone(),
        hopper_commit_date: commit_date.clone(),
        library_entry_count: total_mappings,
        updated_at: now,
        mods: horizon_mods,
    };
    let sunrise_cache = ScanCache {
        schema_version: ScanCache::SCHEMA_VERSION,
        target: TargetKind::Sunrise,
        hopper_commit: commit_sha.clone(),
        hopper_commit_date: commit_date.clone(),
        library_entry_count: total_mappings,
        updated_at: now,
        mods: sunrise_mods,
    };

    let _ = tx.send(UpdateProgress::Stage {
        label: "Saving scan caches...".into(),
        fraction: Some(0.98),
    });
    save_scan_cache_atomic(&paths.scan_cache_path(TargetKind::Horizon), &horizon_cache)?;
    save_scan_cache_atomic(&paths.scan_cache_path(TargetKind::Sunrise), &sunrise_cache)?;

    let diff = UpdateDiffSummary {
        commit_sha,
        commit_date,
        total_mappings,
        horizon_changed: count_changed_mods(prev_horizon, &horizon_cache),
        sunrise_changed: count_changed_mods(prev_sunrise, &sunrise_cache),
        jars_downloaded,
    };

    Ok((horizon_cache, sunrise_cache, diff))
}

fn download_and_cache_jar(
    client: &reqwest::blocking::Client,
    entry: &ModManifestEntry,
    dest: &Path,
    jars_downloaded: &mut usize,
) -> (Option<Vec<u8>>, Sha1Integrity) {
    let mut download_url = entry.download_url.clone();
    let mut modrinth_sha1 = if !entry.sha1.is_empty() {
        Some(entry.sha1.clone())
    } else {
        None
    };

    if download_url.is_empty() && !entry.version_id.is_empty() {
        let api_url = entry.effective_api_version_url();
        if let Ok(resp) = client.get(&api_url).send()
            && resp.status().is_success()
            && let Ok(ver) = resp.json::<ModrinthVersionResponse>()
            && let Some(file) = ver.files.iter().find(|f| f.primary).or(ver.files.first())
        {
            download_url = file.url.clone();
            if !file.hashes.sha1.is_empty() {
                modrinth_sha1 = Some(file.hashes.sha1.clone());
            }
        }
    }

    if download_url.is_empty() {
        return (
            None,
            Sha1Integrity {
                input_sha1: entry.sha1.clone(),
                modrinth_sha1,
                scanned_sha1: None,
            },
        );
    }

    match client.get(&download_url).send() {
        Ok(resp) if resp.status().is_success() => match resp.bytes() {
            Ok(bytes) => {
                let vec = bytes.to_vec();
                let computed = sha1_hex(&vec);
                let integrity = Sha1Integrity {
                    input_sha1: entry.sha1.clone(),
                    modrinth_sha1,
                    scanned_sha1: Some(computed),
                };
                if integrity.is_verified() || entry.sha1.is_empty() {
                    let _ = std::fs::write(dest, &vec);
                    *jars_downloaded += 1;
                }
                (Some(vec), integrity)
            }
            Err(_) => (
                None,
                Sha1Integrity {
                    input_sha1: entry.sha1.clone(),
                    modrinth_sha1,
                    scanned_sha1: None,
                },
            ),
        },
        _ => (
            None,
            Sha1Integrity {
                input_sha1: entry.sha1.clone(),
                modrinth_sha1,
                scanned_sha1: None,
            },
        ),
    }
}

/// Clone `hopper-rust/hopper` shallowly if absent, or fetch + hard-reset to `origin/HEAD`.
pub fn sync_hopper_repo(repo_dir: &Path) -> Result<(String, String)> {
    if !repo_dir.join(".git").exists() {
        if let Some(parent) = repo_dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let status = Command::new("git")
            .args(["clone", "--depth", "1", HOPPER_REPO_URL])
            .arg(repo_dir)
            .status()
            .context("failed to execute `git clone` (is git installed?)")?;
        if !status.success() {
            bail!("git clone of Hopper failed with status {status}");
        }
    } else {
        let fetch = Command::new("git")
            .current_dir(repo_dir)
            .args(["fetch", "--depth", "1", "origin"])
            .status()
            .context("failed to execute `git fetch`")?;
        if !fetch.success() {
            bail!("git fetch failed with status {fetch}");
        }
        let reset = Command::new("git")
            .current_dir(repo_dir)
            .args(["reset", "--hard", "origin/HEAD"])
            .status()
            .context("failed to execute `git reset --hard origin/HEAD`")?;
        if !reset.success() {
            bail!("git reset failed with status {reset}");
        }
    }

    let sha_out = Command::new("git")
        .current_dir(repo_dir)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .context("failed to read Hopper commit SHA")?;
    let commit_sha = String::from_utf8_lossy(&sha_out.stdout).trim().to_string();

    let date_out = Command::new("git")
        .current_dir(repo_dir)
        .args(["log", "-1", "--format=%cs"])
        .output()
        .context("failed to read Hopper commit date")?;
    let commit_date = String::from_utf8_lossy(&date_out.stdout).trim().to_string();

    Ok((commit_sha, commit_date))
}

/// Count how many mods changed verdict or direct/partial/missing counts vs. previous scan.
pub fn count_changed_mods(prev: Option<&ScanCache>, next: &ScanCache) -> usize {
    let Some(prev) = prev else {
        return next.mods.len();
    };
    let prev_map: HashMap<&str, &ModScanRecord> = prev
        .mods
        .iter()
        .map(|m| (m.manifest.slug.as_str(), m))
        .collect();
    next.mods
        .iter()
        .filter(|m| {
            prev_map
                .get(m.manifest.slug.as_str())
                .is_none_or(|old| m.differs_from(old))
        })
        .count()
}
