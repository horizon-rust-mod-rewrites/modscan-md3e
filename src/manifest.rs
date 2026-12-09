//! Manifest loader for user-imported CSV/JSON files (including Modrinth side-audit CSVs).

use crate::model::{ModManifestEntry, ModSide};
use anyhow::{Context, Result};
use std::path::Path;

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

/// Pick the best primary loader from a potentially multi-valued loader string (e.g. `"fabric; quilt"`).
fn normalize_loader(raw: &str, filename_hint: &str) -> String {
    let tokens: Vec<String> = raw
        .split([';', ',', '/'])
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    if tokens.is_empty() {
        return String::new();
    }
    if tokens.len() == 1 {
        return tokens[0].clone();
    }

    let hint = filename_hint.to_ascii_lowercase();
    if hint.contains("neoforge") && tokens.iter().any(|t| t == "neoforge") {
        return "neoforge".into();
    }
    if hint.contains("fabric") && tokens.iter().any(|t| t == "fabric") {
        return "fabric".into();
    }
    if tokens.iter().any(|t| t == "neoforge") {
        return "neoforge".into();
    }
    if tokens.iter().any(|t| t == "fabric") {
        return "fabric".into();
    }
    tokens[0].clone()
}

/// Normalize a raw side/environment CSV column into a [`ModSide`] id if known.
fn normalize_side_hint(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.is_empty()
        || lower == "unknown"
        || lower == "either/unspecified"
        || lower.starts_with("unknown ")
    {
        return String::new();
    }
    ModSide::from_env(trimmed).id().to_string()
}

/// Parse a Modrinth audit or side-audit manifest CSV with flexible column headers.
pub fn parse_manifest_csv(csv_text: &str) -> Result<Vec<ModManifestEntry>> {
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(csv_text.as_bytes());

    let headers: Vec<String> = rdr
        .headers()
        .context("manifest CSV is missing header row")?
        .iter()
        .map(|h| h.trim().trim_start_matches('\u{feff}').to_ascii_lowercase())
        .collect();

    let col = |names: &[&str]| -> Option<usize> {
        names
            .iter()
            .find_map(|name| headers.iter().position(|h| h == name))
    };

    let idx_project_id = col(&["project_id", "projectid", "id"]);
    let idx_version_id = col(&["version_id", "versionid", "release_id"]);
    let idx_slug = col(&["slug", "mod_slug", "project_slug"]);
    let idx_title = col(&[
        "title",
        "name",
        "mod_name",
        "modrinth_project_title",
        "fallback_source_title",
    ]);
    let idx_filename = col(&["filename", "file_name", "path"]);
    let idx_loader = col(&["loader", "mod_loader", "loaders"]);
    let idx_version_num = col(&[
        "version_number",
        "version",
        "release_version",
        "version_name",
    ]);
    let idx_sha1 = col(&[
        "sha1",
        "expected_sha1",
        "input_sha1",
        "hash_sha1",
        "matched_file_sha1",
        "modrinth_file_sha1",
        "local_sha1",
    ]);
    let idx_license = col(&["license", "spdx", "license_id"]);
    let idx_modrinth_url = col(&["modrinth_url", "project_url", "modrinth_project_url", "url"]);
    let idx_release_url = col(&["release_url", "version_url", "modrinth_version_url"]);
    let idx_source_url = col(&[
        "source_url",
        "repo_url",
        "repository",
        "source_code_url",
        "modrinth_source_url",
        "fallback_source_url",
    ]);
    let idx_api_url = col(&["api_version_url", "api_url", "api_evidence_url"]);
    let idx_download_url = col(&["download_url", "file_url", "jar_url"]);
    let idx_side = col(&[
        "side",
        "side_hint",
        "modrinth_environment",
        "environment",
        "side_classification",
        "static_side_classification",
    ]);
    let idx_side_fallback = col(&["side_classification", "static_side_classification"]);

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
        let filename = get(&rec, idx_filename);
        let title_raw = get(&rec, idx_title);
        let title = if !title_raw.is_empty() {
            title_raw
        } else if !filename.is_empty() {
            Path::new(&filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&filename)
                .to_string()
        } else {
            String::new()
        };

        if slug.is_empty() && project_id.is_empty() && title.is_empty() {
            continue;
        }
        let modrinth_url = get(&rec, idx_modrinth_url);
        let slug = if !slug.is_empty() {
            slug
        } else if let Some(url_slug) = extract_modrinth_slug(&modrinth_url) {
            url_slug
        } else if !project_id.is_empty() {
            project_id.clone()
        } else {
            title
                .to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
                .trim_matches('-')
                .to_string()
        };
        let title = if title.is_empty() {
            slug.clone()
        } else {
            title
        };

        let raw_side = get(&rec, idx_side);
        let mut side_hint = normalize_side_hint(&raw_side);
        if side_hint.is_empty() {
            side_hint = normalize_side_hint(&get(&rec, idx_side_fallback));
        }

        let loader = normalize_loader(&get(&rec, idx_loader), &filename);

        entries.push(ModManifestEntry {
            project_id,
            version_id: get(&rec, idx_version_id),
            slug,
            title,
            loader,
            version_number: get(&rec, idx_version_num),
            sha1: get(&rec, idx_sha1),
            license: get(&rec, idx_license),
            modrinth_url,
            release_url: get(&rec, idx_release_url),
            source_url: get(&rec, idx_source_url),
            api_version_url: get(&rec, idx_api_url),
            download_url: get(&rec, idx_download_url),
            side_hint,
        });
    }

    Ok(entries)
}

/// Parse a JSON array of [`ModManifestEntry`].
pub fn parse_manifest_json(json_text: &str) -> Result<Vec<ModManifestEntry>> {
    serde_json::from_str(json_text).context("failed to parse JSON manifest")
}

fn extract_modrinth_slug(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    let after_host = trimmed
        .strip_prefix("https://modrinth.com/")
        .or_else(|| trimmed.strip_prefix("http://modrinth.com/"))
        .or_else(|| trimmed.strip_prefix("https://www.modrinth.com/"))?;
    let mut parts = after_host.split('/');
    let kind = parts.next()?;
    if !matches!(kind, "mod" | "plugin" | "project" | "datapack") {
        return None;
    }
    let slug = parts.next()?.split(['?', '#']).next()?.trim();
    if slug.is_empty() {
        None
    } else {
        Some(slug.to_string())
    }
}
