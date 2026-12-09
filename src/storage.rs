//! OS app data directory layout, SHA-1 hashing, and atomic scan cache persistence.

use crate::model::{ScanCache, TargetKind};
use anyhow::{Context, Result};
use sha1::{Digest, Sha1};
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

    /// Directory for exported CSV summaries.
    pub fn exports_dir(&self) -> PathBuf {
        self.root.join("exports")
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
