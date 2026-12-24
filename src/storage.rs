//! OS app data directory layout, SHA-1 hashing, and atomic scan cache persistence.

use crate::model::{ModManifestEntry, ScanCache, TargetKind};
use anyhow::{Context, Result};
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Managed local cache paths inside the OS app data directory.
#[derive(Clone, Debug)]
pub struct AppPaths {
    pub root: PathBuf,
}

impl AppPaths {
    /// Resolve the default OS app data directory (`modscan-md3e`).
    pub fn default_app_data() -> Self {
        let base = dirs::data_local_dir()
            .or_else(dirs::data_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            root: base.join("modscan-md3e"),
        }
    }

    pub fn from_root(root: PathBuf) -> Self {
        Self { root }
    }

    /// Managed shallow clone of `https://github.com/hopper-rust/hopper`.
    pub fn hopper_repo_dir(&self) -> PathBuf {
        self.root.join("hopper")
    }

    /// Path to Hopper's TOML mapping library (`hopper/library`).
    pub fn hopper_library_dir(&self) -> PathBuf {
        self.hopper_repo_dir().join("library")
    }

    /// Path to Hopper's finished ports/rewrites directory (`hopper/ports`).
    pub fn hopper_ports_dir(&self) -> PathBuf {
        self.hopper_repo_dir().join("ports")
    }

    /// Directory holding locally cached release JARs (`jars/`).
    pub fn jars_dir(&self) -> PathBuf {
        self.root.join("jars")
    }

    /// Exact path for a cached JAR (`jars/<sha1>.jar`).
    pub fn jar_path(&self, key: &str) -> PathBuf {
        self.jars_dir().join(format!("{key}.jar"))
    }

    /// Path to `scans-horizon.json` or `scans-sunrise.json`.
    pub fn scan_cache_path(&self, target: TargetKind) -> PathBuf {
        self.root.join(format!("scans-{}.json", target.id()))
    }

    /// Path to persisted user-added mod manifest entries (`user-manifest.json`).
    pub fn user_manifest_path(&self) -> PathBuf {
        self.root.join("user-manifest.json")
    }

    /// Directory for exported CSV summaries.
    pub fn exports_dir(&self) -> PathBuf {
        self.root.join("exports")
    }

    /// Directory for staged application update archives (`updates/`).
    pub fn updates_dir(&self) -> PathBuf {
        self.root.join("updates")
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        std::fs::create_dir_all(&self.root)?;
        std::fs::create_dir_all(self.jars_dir())?;
        std::fs::create_dir_all(self.exports_dir())?;
        Ok(())
    }
}

/// Compute lowercase hex SHA-1 digest of `bytes`.
pub fn sha1_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Atomically serialize a [`ScanCache`] to disk via temporary file + rename.
pub fn save_scan_cache_atomic(path: &Path, cache: &ScanCache) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create parent directory {}", parent.display()))?;
    }
    let tmp_path = path.with_extension("json.tmp");
    let payload =
        serde_json::to_vec_pretty(cache).context("failed to serialize scan cache to JSON")?;
    std::fs::write(&tmp_path, payload)
        .with_context(|| format!("failed to write temporary cache {}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, path)
        .with_context(|| format!("failed to atomically replace {}", path.display()))?;
    Ok(())
}

/// Load a [`ScanCache`] from disk if it exists and is valid JSON.
pub fn load_scan_cache(path: &Path) -> Result<Option<ScanCache>> {
    if !path.exists() {
        return Ok(None);
    }
    let bytes = std::fs::read(path)
        .with_context(|| format!("failed to read scan cache {}", path.display()))?;
    let cache: ScanCache = serde_json::from_slice(&bytes)
        .with_context(|| format!("failed to deserialize scan cache {}", path.display()))?;
    Ok(Some(cache))
}

/// Load persisted user-added mods from `user-manifest.json` (empty if absent).
pub fn load_user_manifest(path: &Path) -> Result<Vec<ModManifestEntry>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let bytes = std::fs::read(path)
        .with_context(|| format!("failed to read user manifest {}", path.display()))?;
    let entries: Vec<ModManifestEntry> = serde_json::from_slice(&bytes)
        .with_context(|| format!("failed to deserialize user manifest {}", path.display()))?;
    Ok(entries)
}

/// Atomically save user-added mods to `user-manifest.json`.
pub fn save_user_manifest_atomic(path: &Path, entries: &[ModManifestEntry]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create parent directory {}", parent.display()))?;
    }
    let tmp_path = path.with_extension("json.tmp");
    let payload =
        serde_json::to_vec_pretty(entries).context("failed to serialize user manifest to JSON")?;
    std::fs::write(&tmp_path, payload)
        .with_context(|| format!("failed to write temporary user manifest {}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, path)
        .with_context(|| format!("failed to atomically replace {}", path.display()))?;
    Ok(())
}

/// Merge bundled and user-added manifests, deduplicating by slug (user entries override/append).
pub fn merge_manifests(
    bundled: Vec<ModManifestEntry>,
    custom: Vec<ModManifestEntry>,
) -> Vec<ModManifestEntry> {
    let custom_slugs: HashSet<String> = custom.iter().map(|e| e.slug.clone()).collect();
    let mut merged: Vec<ModManifestEntry> = bundled
        .into_iter()
        .filter(|e| !custom_slugs.contains(&e.slug))
        .collect();
    merged.extend(custom);
    merged
}
