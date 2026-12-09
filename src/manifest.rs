//! Manifest loader for bundled `modrinth-scan-report.csv` and user-imported CSV/JSON files.

use crate::model::ModManifestEntry;
use anyhow::{Context, Result};
use std::path::Path;

/// Bundled 128-release Modrinth audit manifest.
pub const BUNDLED_MANIFEST_CSV: &str = include_str!("../data/modrinth-scan-report.csv");

/// Parse the bundled 128-release CSV manifest.
pub fn load_bundled_manifest() -> Result<Vec<ModManifestEntry>> {
    parse_manifest_csv(BUNDLED_MANIFEST_CSV)
}

/// Load a manifest from a `.csv` or `.json` file on disk.
pub fn load_manifest_from_path(path: &Path) -> Result<Vec<ModManifestEntry>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read manifest at {}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ext == "json" {
        parse_manifest_json(&text)
    } else {
        parse_manifest_csv(&text)
    }
}

/// Parse a Modrinth audit manifest CSV with flexible column headers.
pub fn parse_manifest_csv(csv_text: &str) -> Result<Vec<ModManifestEntry>> {
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(csv_text.as_bytes());

    let headers: Vec<String> = rdr
        .headers()
        .context("manifest CSV is missing header row")?
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();

    let col = |names: &[&str]| -> Option<usize> {
        names
            .iter()
            .find_map(|name| headers.iter().position(|h| h == name))
    };

    let idx_project_id = col(&["project_id", "projectid", "id"]);
    let idx_version_id = col(&["version_id", "versionid", "release_id"]);
    let idx_slug = col(&["slug", "mod_slug", "project_slug"]);
    let idx_title = col(&["title", "name", "mod_name"]);
    let idx_loader = col(&["loader", "mod_loader"]);
    let idx_version_num = col(&["version_number", "version", "release_version"]);
    let idx_sha1 = col(&["sha1", "expected_sha1", "input_sha1", "hash_sha1"]);
    let idx_license = col(&["license", "spdx", "license_id"]);
    let idx_modrinth_url = col(&["modrinth_url", "project_url", "url"]);
    let idx_release_url = col(&["release_url", "version_url"]);
    let idx_source_url = col(&["source_url", "repo_url", "repository"]);
    let idx_api_url = col(&["api_version_url", "api_url"]);
    let idx_download_url = col(&["download_url", "file_url", "jar_url"]);

    let get = |rec: &csv::StringRecord, idx: Option<usize>| -> String {
        idx.and_then(|i| rec.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };

    let mut entries = Vec::new();
    for row in rdr.records() {
        let rec = row.context("failed to parse CSV manifest row")?;
        let slug = get(&rec, idx_slug);
        let project_id = get(&rec, idx_project_id);
        let title = get(&rec, idx_title);
        if slug.is_empty() && project_id.is_empty() && title.is_empty() {
            continue;
        }
        let slug = if slug.is_empty() {
            project_id.clone()
        } else {
            slug
        };
        let title = if title.is_empty() {
            slug.clone()
        } else {
            title
        };
        entries.push(ModManifestEntry {
            project_id,
            version_id: get(&rec, idx_version_id),
            slug,
            title,
            loader: get(&rec, idx_loader),
            version_number: get(&rec, idx_version_num),
            sha1: get(&rec, idx_sha1),
            license: get(&rec, idx_license),
            modrinth_url: get(&rec, idx_modrinth_url),
            release_url: get(&rec, idx_release_url),
            source_url: get(&rec, idx_source_url),
            api_version_url: get(&rec, idx_api_url),
            download_url: get(&rec, idx_download_url),
        });
    }

    Ok(entries)
}

/// Parse a JSON array of [`ModManifestEntry`].
pub fn parse_manifest_json(json_text: &str) -> Result<Vec<ModManifestEntry>> {
    serde_json::from_str(json_text).context("failed to parse JSON manifest")
}
