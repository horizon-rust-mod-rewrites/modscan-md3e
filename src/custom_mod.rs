//! Adding custom user mods from Modrinth (slug/ID/URL), a direct `.jar` URL, or one or more local `.jar` files.

use crate::model::{ModManifestEntry, ModScanRecord, ModSide, Sha1Integrity};
use crate::scanner::scan_jar_both_targets;
use crate::storage::{AppPaths, load_user_manifest, save_user_manifest_atomic, sha1_hex};
use crate::updater::sync_hopper_repo;
use anyhow::{Context, Result, bail};
use hopper_core::library::Library;
use rayon::prelude::*;
use serde::Deserialize;
use std::path::PathBuf;
use std::time::Duration;

const USER_AGENT: &str = "horizon-rust-mod-rewrites/modscan-md3e (https://github.com/horizon-rust-mod-rewrites/modscan-md3e)";

/// Source specification for adding a custom mod to the compatibility ledger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomModSource {
    /// Modrinth project slug, project ID, version ID, or Modrinth web URL.
    Modrinth {
        input: String,
        preferred_loader: Option<String>,
    },
    /// Direct HTTP(S) download URL to a `.jar` file.
    DirectUrl {
        url: String,
        title: Option<String>,
        license: Option<String>,
    },
    /// Local `.jar` file on disk.
    LocalJar {
        path: PathBuf,
        title: Option<String>,
        license: Option<String>,
    },
    /// Multiple local `.jar` files scanned in one batch.
    LocalJars {
        paths: Vec<PathBuf>,
        license: Option<String>,
    },
}

/// Result of adding and scanning a single custom mod across both Horizon and Sunrise.
#[derive(Clone, Debug)]
pub struct AddedModResult {
    pub manifest: ModManifestEntry,
    pub horizon: ModScanRecord,
    pub sunrise: ModScanRecord,
    pub hopper_commit: Option<(String, String)>,
    pub library_entry_count: usize,
}

/// Result of adding and scanning a batch of one or more custom mods.
#[derive(Clone, Debug)]
pub struct BatchAddResult {
    pub added: Vec<AddedModResult>,
    pub errors: Vec<(String, String)>,
    pub hopper_commit: Option<(String, String)>,
    pub library_entry_count: usize,
}

/// Parsed Modrinth identifier: `(project_slug_or_id, optional_version_id)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedModrinthRef {
    pub project_or_id: String,
    pub version_id: Option<String>,
}

/// Parse one or more local JAR paths separated by newlines or `;`.
pub fn parse_jar_paths_input(raw: &str) -> Vec<PathBuf> {
    raw.split(['\n', '\r', ';'])
        .map(|s| s.trim().trim_matches('"').trim_matches('\''))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Parse a Modrinth URL, slug, project ID, or version URL into its project/version components.
pub fn parse_modrinth_input(raw: &str) -> Result<ParsedModrinthRef> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        bail!("Enter a Modrinth URL, project slug, or project ID.");
    }

    // Strip query string and fragment if present
    let without_query = trimmed
        .split(['?', '#'])
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches('/');

    if let Some(after_host) = without_query
        .strip_prefix("https://modrinth.com/")
        .or_else(|| without_query.strip_prefix("http://modrinth.com/"))
        .or_else(|| without_query.strip_prefix("https://www.modrinth.com/"))
        .or_else(|| without_query.strip_prefix("modrinth.com/"))
    {
        let parts: Vec<&str> = after_host.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() >= 2 {
            let project = parts[1].to_string();
            let version_id = if parts.len() >= 4 && parts[2].eq_ignore_ascii_case("version") {
                Some(parts[3].to_string())
            } else {
                None
            };
            return Ok(ParsedModrinthRef {
                project_or_id: project,
                version_id,
            });
        }
        bail!("Unrecognized Modrinth URL format: {raw}");
    }

    if without_query.contains("://") {
        bail!("That URL is not on modrinth.com. Switch to Direct URL mode for external links.");
    }

    if without_query.chars().any(char::is_whitespace) {
        bail!("Modrinth slug or ID cannot contain spaces.");
    }

    Ok(ParsedModrinthRef {
        project_or_id: without_query.to_string(),
        version_id: None,
    })
}

#[derive(Debug, Deserialize)]
struct ModrinthProject {
    id: String,
    slug: String,
    title: String,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    license: Option<ModrinthLicense>,
    #[serde(default)]
    client_side: String,
    #[serde(default)]
    server_side: String,
}

#[derive(Debug, Deserialize)]
struct ModrinthLicense {
    #[serde(default)]
    id: String,
}

#[derive(Debug, Deserialize)]
struct ModrinthVersion {
    id: String,
    project_id: String,
    version_number: String,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    files: Vec<ModrinthFile>,
}

#[derive(Debug, Deserialize)]
struct ModrinthFile {
    url: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    hashes: ModrinthHashes,
}

#[derive(Debug, Default, Deserialize)]
struct ModrinthHashes {
    #[serde(default)]
    sha1: String,
}

/// Resolve, cache, persist, and dual-target scan one or more custom mods using `hopper-core`.
pub fn add_and_scan_custom_batch(
    paths: &AppPaths,
    source: CustomModSource,
) -> Result<BatchAddResult> {
    match source {
        CustomModSource::LocalJars {
            paths: jar_paths,
            license,
        } => add_and_scan_local_jars(paths, &jar_paths, license.as_deref()),
        single => {
            let added = add_and_scan_custom_mod(paths, single)?;
            let hopper_commit = added.hopper_commit.clone();
            let library_entry_count = added.library_entry_count;
            Ok(BatchAddResult {
                added: vec![added],
                errors: Vec::new(),
                hopper_commit,
                library_entry_count,
            })
        }
    }
}

/// Resolve, cache, persist, and dual-target scan multiple local `.jar` files in parallel.
pub fn add_and_scan_local_jars(
    paths: &AppPaths,
    jar_paths: &[PathBuf],
    license: Option<&str>,
) -> Result<BatchAddResult> {
    if jar_paths.is_empty() {
        bail!("Select at least one local .jar file.");
    }
    paths.ensure_dirs()?;

    let mut hopper_commit = None;
    if !paths.hopper_library_dir().exists() {
        let (sha, date) = sync_hopper_repo(&paths.hopper_repo_dir())
            .context("failed to initialize Hopper mapping library")?;
        hopper_commit = Some((sha, date));
    }

    let library = Library::load(&paths.hopper_library_dir())
        .map_err(|e| anyhow::anyhow!("failed to load Hopper library: {e}"))?;
    let library_entry_count = library.entries.len();

    let outcomes: Vec<Result<AddedModResult, (String, String)>> = jar_paths
        .par_iter()
        .map(|jar_path| {
            let label = jar_path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string)
                .unwrap_or_else(|| jar_path.display().to_string());
            let (mut entry, bytes, sha1_info) =
                load_from_local_jar(paths, jar_path, None, license)
                    .map_err(|e| (label.clone(), format!("{e:#}")))?;

            let (mut horizon, mut sunrise) =
                scan_jar_both_targets(&entry, &bytes, &library, sha1_info);

            enrich_entry_from_scan(&mut entry, &mut horizon, &mut sunrise);

            Ok(AddedModResult {
                manifest: entry,
                horizon,
                sunrise,
                hopper_commit: None,
                library_entry_count,
            })
        })
        .collect();

    let mut added = Vec::new();
    let mut errors = Vec::new();
    for outcome in outcomes {
        match outcome {
            Ok(item) => added.push(item),
            Err(err) => errors.push(err),
        }
    }

    if added.is_empty() {
        let first = errors
            .first()
            .map(|(name, msg)| format!("{name}: {msg}"))
            .unwrap_or_else(|| "No valid JARs could be scanned.".into());
        bail!("Failed to scan selected JARs ({first})");
    }

    // Persist all added entries atomically to user-manifest.json
    let user_manifest_path = paths.user_manifest_path();
    let mut user_entries = load_user_manifest(&user_manifest_path).unwrap_or_default();
    for item in &added {
        if let Some(existing) = user_entries
            .iter_mut()
            .find(|e| e.slug == item.manifest.slug)
        {
            *existing = item.manifest.clone();
        } else {
            user_entries.push(item.manifest.clone());
        }
    }
    save_user_manifest_atomic(&user_manifest_path, &user_entries)?;

    Ok(BatchAddResult {
        added,
        errors,
        hopper_commit,
        library_entry_count,
    })
}

/// Resolve, cache, persist, and dual-target scan a single custom mod using `hopper-core`.
pub fn add_and_scan_custom_mod(
    paths: &AppPaths,
    source: CustomModSource,
) -> Result<AddedModResult> {
    paths.ensure_dirs()?;

    // Ensure Hopper library is loaded (auto-clone if never initialized yet)
    let mut hopper_commit = None;
    if !paths.hopper_library_dir().exists() {
        let (sha, date) = sync_hopper_repo(&paths.hopper_repo_dir())
            .context("failed to initialize Hopper mapping library")?;
        hopper_commit = Some((sha, date));
    }

    let library = Library::load(&paths.hopper_library_dir())
        .map_err(|e| anyhow::anyhow!("failed to load Hopper library: {e}"))?;
    let library_entry_count = library.entries.len();

    let (mut entry, bytes, sha1_info) = match source {
        CustomModSource::Modrinth {
            input,
            preferred_loader,
        } => fetch_from_modrinth(paths, &input, preferred_loader.as_deref())?,
        CustomModSource::DirectUrl {
            url,
            title,
            license,
        } => fetch_from_direct_url(paths, &url, title.as_deref(), license.as_deref())?,
        CustomModSource::LocalJar {
            path,
            title,
            license,
        } => load_from_local_jar(paths, &path, title.as_deref(), license.as_deref())?,
        CustomModSource::LocalJars { paths: list, license } => {
            let first = list
                .first()
                .ok_or_else(|| anyhow::anyhow!("Select at least one local .jar file."))?;
            load_from_local_jar(paths, first, None, license.as_deref())?
        }
    };

    // Scan in-process for both Horizon and Sunrise
    let (mut horizon, mut sunrise) = scan_jar_both_targets(&entry, &bytes, &library, sha1_info);

    if entry.project_id.is_empty() {
        enrich_entry_from_scan(&mut entry, &mut horizon, &mut sunrise);
    }

    // Persist to user-manifest.json (upsert by slug)
    let user_manifest_path = paths.user_manifest_path();
    let mut user_entries = load_user_manifest(&user_manifest_path).unwrap_or_default();
    if let Some(existing) = user_entries.iter_mut().find(|e| e.slug == entry.slug) {
        *existing = entry.clone();
    } else {
        user_entries.push(entry.clone());
    }
    save_user_manifest_atomic(&user_manifest_path, &user_entries)?;

    Ok(AddedModResult {
        manifest: entry,
        horizon,
        sunrise,
        hopper_commit,
        library_entry_count,
    })
}

fn enrich_entry_from_scan(
    entry: &mut ModManifestEntry,
    horizon: &mut ModScanRecord,
    sunrise: &mut ModScanRecord,
) {
    if entry.title.is_empty() && !horizon.name.is_empty() {
        entry.title = horizon.name.clone();
    }
    if entry.loader == "unknown" && !horizon.loader.is_empty() {
        entry.loader = horizon.loader.to_ascii_lowercase();
    }
    if entry.version_number.is_empty() && !horizon.version.is_empty() {
        entry.version_number = horizon.version.clone();
    }
    if entry.side_hint.is_empty() {
        entry.side_hint = ModSide::from_env(&horizon.environment).id().to_string();
    }
    horizon.manifest = entry.clone();
    sunrise.manifest = entry.clone();
}

/// Remove a previously user-added mod from `user-manifest.json`.
pub fn remove_user_mod(paths: &AppPaths, slug: &str) -> Result<bool> {
    let path = paths.user_manifest_path();
    let mut entries = load_user_manifest(&path).unwrap_or_default();
    let before = entries.len();
    entries.retain(|e| e.slug != slug);
    if entries.len() != before {
        save_user_manifest_atomic(&path, &entries)?;
        return Ok(true);
    }
    Ok(false)
}

/// Remove all user-added mods from `user-manifest.json` and return how many were removed.
pub fn clear_user_mods(paths: &AppPaths) -> Result<usize> {
    let path = paths.user_manifest_path();
    let entries = load_user_manifest(&path).unwrap_or_default();
    let count = entries.len();
    save_user_manifest_atomic(&path, &[])?;
    Ok(count)
}

fn build_http_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(45))
        .build()
        .context("failed to build HTTP client")
}

fn validate_jar_bytes(bytes: &[u8], label: &str) -> Result<()> {
    if bytes.len() < 4 || &bytes[0..2] != b"PK" {
        bail!("{label} does not appear to be a valid .jar / ZIP archive.");
    }
    Ok(())
}

fn slugify(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "custom-mod".into()
    } else {
        trimmed
    }
}

fn fetch_from_modrinth(
    paths: &AppPaths,
    raw_input: &str,
    preferred_loader: Option<&str>,
) -> Result<(ModManifestEntry, Vec<u8>, Sha1Integrity)> {
    let parsed = parse_modrinth_input(raw_input)?;
    let client = build_http_client()?;

    // Try fetching project first; if 404 and no explicit version_id, try treating input as a version ID
    let (project, version): (ModrinthProject, ModrinthVersion) =
        if let Some(ver_id) = parsed.version_id {
            let proj: ModrinthProject = client
                .get(format!(
                    "https://api.modrinth.com/v2/project/{}",
                    parsed.project_or_id
                ))
                .send()
                .context("Modrinth project request failed")?
                .error_for_status()
                .with_context(|| format!("Modrinth project '{}' not found", parsed.project_or_id))?
                .json()
                .context("failed to parse Modrinth project response")?;

            let ver: ModrinthVersion = client
                .get(format!("https://api.modrinth.com/v2/version/{ver_id}"))
                .send()
                .context("Modrinth version request failed")?
                .error_for_status()
                .with_context(|| format!("Modrinth version '{ver_id}' not found"))?
                .json()
                .context("failed to parse Modrinth version response")?;

            (proj, ver)
        } else {
            let proj_resp = client
                .get(format!(
                    "https://api.modrinth.com/v2/project/{}",
                    parsed.project_or_id
                ))
                .send()
                .context("Modrinth project request failed")?;

            if proj_resp.status().is_success() {
                let proj: ModrinthProject = proj_resp
                    .json()
                    .context("failed to parse Modrinth project response")?;
                let versions: Vec<ModrinthVersion> = client
                    .get(format!(
                        "https://api.modrinth.com/v2/project/{}/version",
                        proj.id
                    ))
                    .send()
                    .context("Modrinth versions list request failed")?
                    .error_for_status()
                    .context("failed to list versions for Modrinth project")?
                    .json()
                    .context("failed to parse Modrinth versions list")?;

                let ver = select_best_version(versions, preferred_loader).ok_or_else(|| {
                    anyhow::anyhow!("No downloadable versions found for '{}'", proj.title)
                })?;
                (proj, ver)
            } else {
                // Fallback: maybe user pasted a bare Modrinth version ID
                let ver: ModrinthVersion = client
                    .get(format!(
                        "https://api.modrinth.com/v2/version/{}",
                        parsed.project_or_id
                    ))
                    .send()
                    .context("Modrinth lookup failed")?
                    .error_for_status()
                    .with_context(|| {
                        format!(
                            "Could not find Modrinth project or version '{}'",
                            parsed.project_or_id
                        )
                    })?
                    .json()
                    .context("failed to parse Modrinth version response")?;

                let proj: ModrinthProject = client
                    .get(format!(
                        "https://api.modrinth.com/v2/project/{}",
                        ver.project_id
                    ))
                    .send()
                    .context("Modrinth parent project request failed")?
                    .error_for_status()
                    .context("failed to load parent project from Modrinth")?
                    .json()
                    .context("failed to parse Modrinth parent project")?;
                (proj, ver)
            }
        };

    let file = version
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| version.files.first())
        .ok_or_else(|| anyhow::anyhow!("Modrinth version {} has no files", version.id))?;

    let expected_sha1 = file.hashes.sha1.clone();
    let cache_key = if !expected_sha1.is_empty() {
        expected_sha1.clone()
    } else {
        version.id.clone()
    };
    let jar_path = paths.jar_path(&cache_key);

    let bytes = if jar_path.exists() {
        std::fs::read(&jar_path).context("failed to read cached JAR")?
    } else {
        let downloaded = client
            .get(&file.url)
            .send()
            .with_context(|| format!("failed to download {}", file.url))?
            .error_for_status()
            .with_context(|| format!("HTTP error downloading {}", file.url))?
            .bytes()
            .context("failed to read JAR response bytes")?
            .to_vec();
        validate_jar_bytes(&downloaded, &project.title)?;
        let computed = sha1_hex(&downloaded);
        if !expected_sha1.is_empty() && !computed.eq_ignore_ascii_case(&expected_sha1) {
            bail!(
                "SHA-1 mismatch for '{}': expected {}, got {}",
                project.title,
                expected_sha1,
                computed
            );
        }
        std::fs::write(&jar_path, &downloaded).context("failed to cache downloaded JAR")?;
        downloaded
    };

    let computed = sha1_hex(&bytes);
    let loader = pick_loader_label(&version.loaders, preferred_loader);
    let license = project
        .license
        .map(|l| l.id)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown".into());
    let side_hint = if !project.client_side.is_empty() || !project.server_side.is_empty() {
        ModSide::from_modrinth_sides(&project.client_side, &project.server_side)
            .id()
            .to_string()
    } else {
        String::new()
    };

    let entry = ModManifestEntry {
        project_id: project.id.clone(),
        version_id: version.id.clone(),
        slug: project.slug.clone(),
        title: project.title,
        loader,
        version_number: version.version_number,
        sha1: if !expected_sha1.is_empty() {
            expected_sha1.clone()
        } else {
            computed.clone()
        },
        license,
        source_url: project.source_url.unwrap_or_default(),
        download_url: file.url.clone(),
        modrinth_url: format!("https://modrinth.com/mod/{}", project.slug),
        release_url: format!(
            "https://modrinth.com/mod/{}/version/{}",
            project.slug, version.id
        ),
        api_version_url: format!("https://api.modrinth.com/v2/version/{}", version.id),
        side_hint,
    };

    let sha1_info = Sha1Integrity {
        input_sha1: entry.sha1.clone(),
        modrinth_sha1: if expected_sha1.is_empty() {
            None
        } else {
            Some(expected_sha1)
        },
        scanned_sha1: Some(computed),
    };

    Ok((entry, bytes, sha1_info))
}

fn select_best_version(
    versions: Vec<ModrinthVersion>,
    preferred_loader: Option<&str>,
) -> Option<ModrinthVersion> {
    if let Some(pref) = preferred_loader.filter(|s| !s.trim().is_empty())
        && let Some(found) = versions
            .iter()
            .position(|v| v.loaders.iter().any(|l| l.eq_ignore_ascii_case(pref)))
    {
        return Some(versions.into_iter().nth(found).unwrap());
    }
    if let Some(found) = versions.iter().position(|v| {
        v.loaders
            .iter()
            .any(|l| l.eq_ignore_ascii_case("fabric") || l.eq_ignore_ascii_case("neoforge"))
    }) {
        return Some(versions.into_iter().nth(found).unwrap());
    }
    versions.into_iter().next()
}

fn pick_loader_label(loaders: &[String], preferred: Option<&str>) -> String {
    if let Some(pref) = preferred.filter(|s| !s.trim().is_empty())
        && let Some(m) = loaders.iter().find(|l| l.eq_ignore_ascii_case(pref))
    {
        return m.to_ascii_lowercase();
    }
    if let Some(m) = loaders
        .iter()
        .find(|l| l.eq_ignore_ascii_case("fabric") || l.eq_ignore_ascii_case("neoforge"))
    {
        return m.to_ascii_lowercase();
    }
    loaders
        .first()
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "unknown".into())
}

fn fetch_from_direct_url(
    paths: &AppPaths,
    raw_url: &str,
    custom_title: Option<&str>,
    custom_license: Option<&str>,
) -> Result<(ModManifestEntry, Vec<u8>, Sha1Integrity)> {
    let url = raw_url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        bail!("Direct URL must start with https:// or http://");
    }

    let client = build_http_client()?;
    let bytes = client
        .get(url)
        .send()
        .with_context(|| format!("failed to download {url}"))?
        .error_for_status()
        .with_context(|| format!("HTTP error downloading {url}"))?
        .bytes()
        .context("failed to read response bytes")?
        .to_vec();

    validate_jar_bytes(&bytes, url)?;

    let computed = sha1_hex(&bytes);
    let jar_path = paths.jar_path(&computed);
    std::fs::write(&jar_path, &bytes).context("failed to cache downloaded JAR")?;

    let file_stem = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .next()
        .unwrap_or("custom-mod")
        .trim_end_matches(".jar")
        .to_string();

    let title = custom_title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| file_stem.clone());
    let slug = format!("url-{}", slugify(&title));

    let entry = ModManifestEntry {
        project_id: String::new(),
        version_id: String::new(),
        slug,
        title,
        loader: "unknown".into(),
        version_number: String::new(),
        sha1: computed.clone(),
        license: custom_license
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown")
            .to_string(),
        source_url: url.to_string(),
        download_url: url.to_string(),
        modrinth_url: String::new(),
        release_url: String::new(),
        api_version_url: String::new(),
        side_hint: String::new(),
    };

    let sha1_info = Sha1Integrity {
        input_sha1: computed.clone(),
        modrinth_sha1: None,
        scanned_sha1: Some(computed),
    };

    Ok((entry, bytes, sha1_info))
}

fn load_from_local_jar(
    paths: &AppPaths,
    jar_src: &std::path::Path,
    custom_title: Option<&str>,
    custom_license: Option<&str>,
) -> Result<(ModManifestEntry, Vec<u8>, Sha1Integrity)> {
    if !jar_src.exists() {
        bail!("Local JAR file not found: {}", jar_src.display());
    }
    let bytes = std::fs::read(jar_src)
        .with_context(|| format!("failed to read local JAR {}", jar_src.display()))?;
    validate_jar_bytes(&bytes, &jar_src.display().to_string())?;

    let computed = sha1_hex(&bytes);
    let cached_path = paths.jar_path(&computed);
    if !cached_path.exists() {
        std::fs::write(&cached_path, &bytes).context("failed to copy local JAR into cache")?;
    }

    let file_stem = jar_src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("local-mod")
        .to_string();

    let title = custom_title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| file_stem.clone());
    let slug = format!("local-{}", slugify(&title));

    let entry = ModManifestEntry {
        project_id: String::new(),
        version_id: String::new(),
        slug,
        title,
        loader: "unknown".into(),
        version_number: String::new(),
        sha1: computed.clone(),
        license: custom_license
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown")
            .to_string(),
        source_url: String::new(),
        download_url: String::new(),
        modrinth_url: String::new(),
        release_url: String::new(),
        api_version_url: String::new(),
        side_hint: String::new(),
    };

    let sha1_info = Sha1Integrity {
        input_sha1: computed.clone(),
        modrinth_sha1: None,
        scanned_sha1: Some(computed),
    };

    Ok((entry, bytes, sha1_info))
}
