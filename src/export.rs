//! Exporters for ModScan:
//! - CSV summary table for the active target (`export_summary_csv`)
//! - Rich deduplicated JSON export of unknown classes & unknown mixins with
//!   Hopper `classfile` bytecode context from cached JARs (`export_unknowns_json`).

use crate::model::{ModScanRecord, ScanCache, TargetKind};
use crate::storage::AppPaths;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

/// Export the active target's summary table to a CSV file.
pub fn export_summary_csv(
    path: &Path,
    target: TargetKind,
    mods: &[ModScanRecord],
) -> Result<usize> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create export dir {}", parent.display()))?;
    }
    let mut wtr = csv::Writer::from_path(path)
        .with_context(|| format!("failed to create CSV file {}", path.display()))?;

    wtr.write_record([
        "target",
        "project_id",
        "version_id",
        "slug",
        "title",
        "loader",
        "version",
        "environment",
        "verdict",
        "coverage_pct",
        "direct",
        "partial",
        "missing",
        "unknown_classes",
        "unknown_mixins",
        "compat_mixins",
        "classes",
        "mixins",
        "obfuscated",
        "license_spdx",
        "license_verdict",
        "sha1_status",
        "input_sha1",
        "scanned_sha1",
        "modrinth_url",
        "release_url",
        "source_url",
        "summary",
    ])?;

    for m in mods {
        wtr.write_record([
            target.id(),
            &m.manifest.project_id,
            &m.manifest.version_id,
            &m.manifest.slug,
            &m.name,
            &m.loader,
            &m.version,
            &m.environment,
            m.verdict.slug(),
            &format!("{:.1}", m.coverage_pct()),
            &m.direct_count().to_string(),
            &m.partial_count().to_string(),
            &m.missing_count().to_string(),
            &m.unknown.len().to_string(),
            &m.unknown_mixins.len().to_string(),
            &m.compat_mixins.len().to_string(),
            &m.classes.to_string(),
            &m.mixins.to_string(),
            &m.obfuscated.to_string(),
            &m.license.spdx_id,
            m.license.verdict.label(),
            m.sha1.status_label(),
            &m.sha1.input_sha1,
            m.sha1.scanned_sha1.as_deref().unwrap_or(""),
            &m.manifest.effective_modrinth_url(),
            &m.manifest.effective_release_url(),
            &m.manifest.source_url,
            &m.summary,
        ])?;
    }

    wtr.flush()?;
    Ok(mods.len())
}

/// Top-level JSON payload exported for agents working across Hopper, Horizon, and Sunrise
/// to author new library entries and reduce unknown classes and mixins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownsExport {
    pub schema_version: u32,
    pub exported_at: DateTime<Utc>,
    pub hopper_commit: String,
    pub hopper_commit_date: String,
    pub library_entry_count: usize,
    pub summary: UnknownsExportSummary,
    pub unknown_classes: Vec<UnknownClassExport>,
    pub unknown_mixins: Vec<UnknownMixinExport>,
}

impl UnknownsExport {
    pub const SCHEMA_VERSION: u32 = 1;
}

/// Aggregate counts for an [`UnknownsExport`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownsExportSummary {
    pub total_mods_in_cache: usize,
    pub scanned_mods_with_unknowns: usize,
    pub jars_inspected: usize,
    pub jars_missing: usize,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub scoped_mod: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub max_symbols: Option<usize>,
    pub total_unknown_classes_available: usize,
    pub total_unknown_mixins_available: usize,
    pub total_unknown_symbols_available: usize,
    pub unknown_classes: usize,
    pub unknown_class_members: usize,
    pub unknown_mixins: usize,
    pub total_unknown_symbols: usize,
}

/// A deduplicated unknown class across all scanned mods, ranked by `mod_count` descending.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownClassExport {
    pub class: String,
    pub package: String,
    pub mod_count: usize,
    pub loaders: Vec<String>,
    pub environments: Vec<String>,
    pub sides: Vec<String>,
    pub members: Vec<String>,
    pub member_usage: Vec<UnknownMemberUsage>,
    pub seen_in: Vec<String>,
    pub mods: Vec<UnknownClassModContext>,
}

/// Per-member frequency breakdown within an [`UnknownClassExport`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownMemberUsage {
    pub member: String,
    pub mod_count: usize,
    pub loaders: Vec<String>,
    pub mods: Vec<String>,
}

/// Provenance and bytecode reference context for one mod referencing an unknown class.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownClassModContext {
    pub slug: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub loader: String,
    pub environment: String,
    pub side: String,
    pub verdict: String,
    pub obfuscated: bool,
    pub classes: usize,
    pub mixins: usize,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub bundled: Vec<String>,
    pub license_spdx: String,
    pub license_verdict: String,
    pub private_allowed: bool,
    pub modrinth_url: String,
    pub release_url: String,
    pub source_url: String,
    pub sha1: Option<String>,
    pub jar_inspected: bool,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub neoforge_mod_dists: Vec<String>,
    pub members_used: Vec<String>,
    pub referencing_classes: Vec<ReferencingClassInfo>,
}

/// One `.class` inside a mod's cached JAR that references an unknown class (via `hopper_core::classfile`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferencingClassInfo {
    pub class_name: String,
    pub is_mixin: bool,
    pub class_ref_only: bool,
    pub members_referenced: Vec<String>,
}

/// A deduplicated unknown mixin target (`Class#method` or `Class`) across all scanned mods,
/// ranked by `mod_count` descending.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownMixinExport {
    pub target: String,
    pub class: String,
    pub method: Option<String>,
    pub package: String,
    pub mod_count: usize,
    pub loaders: Vec<String>,
    pub environments: Vec<String>,
    pub sides: Vec<String>,
    pub seen_in: Vec<String>,
    pub mods: Vec<UnknownMixinModContext>,
}

/// Provenance and `@Mixin` bytecode context for one mod targeting an unknown mixin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownMixinModContext {
    pub slug: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub loader: String,
    pub environment: String,
    pub side: String,
    pub verdict: String,
    pub obfuscated: bool,
    pub classes: usize,
    pub mixins: usize,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub bundled: Vec<String>,
    pub license_spdx: String,
    pub license_verdict: String,
    pub private_allowed: bool,
    pub modrinth_url: String,
    pub release_url: String,
    pub source_url: String,
    pub sha1: Option<String>,
    pub jar_inspected: bool,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub neoforge_mod_dists: Vec<String>,
    pub mixin_classes: Vec<MixinClassInfo>,
}

/// One `@Mixin` class inside a mod's cached JAR targeting an unknown mixin (via `hopper_core::classfile`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixinClassInfo {
    pub mixin_class: String,
    pub targets: Vec<String>,
    pub methods: Vec<String>,
}

#[derive(Default)]
struct JarBytecodeIndex {
    jar_inspected: bool,
    neoforge_mod_dists: Vec<String>,
    /// `unknown_class_name -> Vec<ReferencingClassInfo>`
    class_refs: BTreeMap<String, Vec<ReferencingClassInfo>>,
    /// `unknown_mixin_target -> Vec<MixinClassInfo>`
    mixin_refs: BTreeMap<String, Vec<MixinClassInfo>>,
}

/// Locate the locally cached JAR for a scanned mod record using the same key precedence as the updater.
fn resolve_cached_jar_path(paths: &AppPaths, record: &ModScanRecord) -> Option<PathBuf> {
    let candidates = [
        record.sha1.scanned_sha1.as_deref(),
        Some(record.manifest.sha1.as_str()),
        Some(record.sha1.input_sha1.as_str()),
        Some(record.manifest.version_id.as_str()),
        Some(record.manifest.slug.as_str()),
    ];
    for key in candidates.into_iter().flatten() {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            continue;
        }
        let candidate = paths.jar_path(trimmed);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Parse a cached JAR via `hopper_core::classfile::parse` to extract which mod `.class` files
/// and `@Mixin` classes reference each unknown class or unknown mixin target.
fn inspect_mod_jar(paths: &AppPaths, record: &ModScanRecord) -> JarBytecodeIndex {
    let Some(jar_path) = resolve_cached_jar_path(paths, record) else {
        return JarBytecodeIndex::default();
    };
    let Ok(bytes) = std::fs::read(&jar_path) else {
        return JarBytecodeIndex::default();
    };
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(&bytes)) else {
        return JarBytecodeIndex::default();
    };

    let wanted_classes: BTreeSet<&str> = record.unknown.iter().map(|u| u.class.as_str()).collect();
    let wanted_mixins: BTreeSet<&str> = record.unknown_mixins.iter().map(String::as_str).collect();

    #[derive(Default)]
    struct ClassRefAcc {
        is_mixin: bool,
        class_ref_only: bool,
        members: BTreeSet<String>,
    }

    // Per unknown class: `mod_class_name -> ClassRefAcc`
    let mut class_acc: BTreeMap<String, BTreeMap<String, ClassRefAcc>> = BTreeMap::new();
    // Per unknown mixin target: `mixin_class_name -> MixinClassInfo`
    let mut mixin_acc: BTreeMap<String, BTreeMap<String, MixinClassInfo>> = BTreeMap::new();
    let mut neoforge_dists: BTreeSet<String> = BTreeSet::new();

    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        let name = entry.name().to_string();
        if !name.ends_with(".class") || name.starts_with("META-INF/") {
            continue;
        }
        let mut data = Vec::with_capacity(entry.size() as usize);
        if entry.read_to_end(&mut data).is_err() {
            continue;
        }
        let Ok(parsed) = hopper_core::classfile::parse(&data) else {
            continue;
        };

        if let Some(dists) = &parsed.neoforge_mod {
            for d in dists {
                if !d.trim().is_empty() {
                    neoforge_dists.insert(d.clone());
                }
            }
        }

        let is_mixin = parsed.mixin.is_some();

        if !wanted_classes.is_empty() {
            for r in &parsed.refs {
                if !wanted_classes.contains(r.class.as_str()) {
                    continue;
                }
                let by_mod_class = class_acc.entry(r.class.clone()).or_default();
                let slot = by_mod_class.entry(parsed.name.clone()).or_default();
                slot.is_mixin |= is_mixin;
                match &r.member {
                    Some(mem) if !mem.is_empty() => {
                        slot.members.insert(mem.clone());
                    }
                    _ => {
                        slot.class_ref_only = true;
                    }
                }
            }
        }

        if !wanted_mixins.is_empty()
            && let Some(m) = &parsed.mixin
        {
            let mut sorted_targets: Vec<String> = m
                .targets
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            sorted_targets.sort();
            let mut sorted_methods: Vec<String> = m
                .methods
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            sorted_methods.sort();

            let mut matched_keys: BTreeSet<String> = BTreeSet::new();
            for t in &m.targets {
                if m.methods.is_empty() {
                    if wanted_mixins.contains(t.as_str()) {
                        matched_keys.insert(t.clone());
                    }
                } else {
                    if wanted_mixins.contains(t.as_str()) {
                        matched_keys.insert(t.clone());
                    }
                    for method in &m.methods {
                        let key = format!("{t}#{method}");
                        if wanted_mixins.contains(key.as_str()) {
                            matched_keys.insert(key);
                        }
                    }
                }
            }

            for key in matched_keys {
                mixin_acc.entry(key).or_default().insert(
                    parsed.name.clone(),
                    MixinClassInfo {
                        mixin_class: parsed.name.clone(),
                        targets: sorted_targets.clone(),
                        methods: sorted_methods.clone(),
                    },
                );
            }
        }
    }

    let class_refs = class_acc
        .into_iter()
        .map(|(unk_class, by_mod_class)| {
            let infos = by_mod_class
                .into_iter()
                .map(|(class_name, acc)| ReferencingClassInfo {
                    class_name,
                    is_mixin: acc.is_mixin,
                    class_ref_only: acc.class_ref_only && acc.members.is_empty(),
                    members_referenced: acc.members.into_iter().collect(),
                })
                .collect();
            (unk_class, infos)
        })
        .collect();

    let mixin_refs = mixin_acc
        .into_iter()
        .map(|(target, by_mixin_class)| (target, by_mixin_class.into_values().collect()))
        .collect();

    JarBytecodeIndex {
        jar_inspected: true,
        neoforge_mod_dists: neoforge_dists.into_iter().collect(),
        class_refs,
        mixin_refs,
    }
}

fn package_of(class_name: &str) -> String {
    match class_name.rsplit_once('.') {
        Some((pkg, _)) => pkg.to_string(),
        None => String::new(),
    }
}

fn effective_slug(record: &ModScanRecord) -> String {
    if !record.manifest.slug.is_empty() {
        record.manifest.slug.clone()
    } else {
        record.mod_id.clone()
    }
}

fn effective_name(record: &ModScanRecord) -> String {
    if !record.name.is_empty() {
        record.name.clone()
    } else {
        effective_slug(record)
    }
}

fn collect_seen_in(record: &ModScanRecord, seen_in: &mut BTreeSet<String>) {
    let modrinth = record.manifest.effective_modrinth_url();
    if !modrinth.is_empty() {
        seen_in.insert(modrinth);
    }
    let release = record.manifest.effective_release_url();
    if !release.is_empty() {
        seen_in.insert(release);
    }
    if !record.manifest.source_url.trim().is_empty() {
        seen_in.insert(record.manifest.source_url.trim().to_string());
    }
}

/// Build a deduplicated symbol-centric [`UnknownsExport`] across all scanned mods in `cache`,
/// enriched with bytecode-level references from locally cached JARs via `hopper_core::classfile`.
///
/// When `max_symbols` is `Some(limit)`, only the top `limit` unknown symbols overall (classes and
/// mixins ranked together by referencing mod count descending) are included, and only JARs
/// referencing those selected symbols are inspected.
pub fn build_unknowns_export(
    cache: &ScanCache,
    paths: &AppPaths,
    max_symbols: Option<usize>,
) -> UnknownsExport {
    let all_mods: Vec<&ModScanRecord> = cache.mods.iter().collect();
    build_unknowns_export_for_mods(cache, &all_mods, paths, max_symbols, None)
}

/// Build a single-mod [`UnknownsExport`] scoped to `record`, enriched with bytecode-level
/// references from its locally cached JAR via `hopper_core::classfile`.
pub fn build_mod_unknowns_export(
    cache: &ScanCache,
    record: &ModScanRecord,
    paths: &AppPaths,
) -> UnknownsExport {
    build_unknowns_export_for_mods(
        cache,
        &[record],
        paths,
        None,
        Some(effective_slug(record)),
    )
}

fn build_unknowns_export_for_mods(
    cache: &ScanCache,
    mods_scope: &[&ModScanRecord],
    paths: &AppPaths,
    max_symbols: Option<usize>,
    scoped_mod: Option<String>,
) -> UnknownsExport {
    let all_mods_with_unknowns: Vec<&ModScanRecord> = mods_scope
        .iter()
        .copied()
        .filter(|m| !m.unknown.is_empty() || !m.unknown_mixins.is_empty())
        .collect();

    // First pass (in-memory only): count deduplicated unknowns across all scanned mods so we can
    // apply `max_symbols` before doing any JAR bytecode inspection.
    struct ClassRank {
        slugs: BTreeSet<String>,
        members: BTreeSet<String>,
    }
    let mut class_ranks: BTreeMap<String, ClassRank> = BTreeMap::new();
    let mut mixin_ranks: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for record in &all_mods_with_unknowns {
        let slug = effective_slug(record);
        for unk in &record.unknown {
            let entry = class_ranks
                .entry(unk.class.clone())
                .or_insert_with(|| ClassRank {
                    slugs: BTreeSet::new(),
                    members: BTreeSet::new(),
                });
            entry.slugs.insert(slug.clone());
            for m in &unk.members {
                if !m.is_empty() {
                    entry.members.insert(m.clone());
                }
            }
        }
        for mixin_target in &record.unknown_mixins {
            mixin_ranks
                .entry(mixin_target.clone())
                .or_default()
                .insert(slug.clone());
        }
    }

    let total_unknown_classes_available = class_ranks.len();
    let total_unknown_mixins_available = mixin_ranks.len();
    let total_unknown_symbols_available =
        total_unknown_classes_available + total_unknown_mixins_available;

    let selected_filter: Option<(HashSet<String>, HashSet<String>)> = match max_symbols {
        Some(limit) if limit < total_unknown_symbols_available => {
            struct RankedSymbol {
                is_class: bool,
                mod_count: usize,
                member_count: usize,
                name: String,
            }
            let mut ranked: Vec<RankedSymbol> =
                Vec::with_capacity(total_unknown_symbols_available);
            for (name, r) in class_ranks {
                ranked.push(RankedSymbol {
                    is_class: true,
                    mod_count: r.slugs.len(),
                    member_count: r.members.len(),
                    name,
                });
            }
            for (name, slugs) in mixin_ranks {
                ranked.push(RankedSymbol {
                    is_class: false,
                    mod_count: slugs.len(),
                    member_count: 0,
                    name,
                });
            }
            ranked.sort_by(|a, b| {
                b.mod_count
                    .cmp(&a.mod_count)
                    .then_with(|| b.member_count.cmp(&a.member_count))
                    .then_with(|| b.is_class.cmp(&a.is_class))
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            });
            ranked.truncate(limit);

            let mut selected_classes = HashSet::new();
            let mut selected_mixins = HashSet::new();
            for item in ranked {
                if item.is_class {
                    selected_classes.insert(item.name);
                } else {
                    selected_mixins.insert(item.name);
                }
            }
            Some((selected_classes, selected_mixins))
        }
        _ => None,
    };

    let mods_with_unknowns: Vec<&ModScanRecord> = match &selected_filter {
        Some((selected_classes, selected_mixins)) => all_mods_with_unknowns
            .into_iter()
            .filter(|m| {
                m.unknown.iter().any(|u| selected_classes.contains(&u.class))
                    || m.unknown_mixins
                        .iter()
                        .any(|t| selected_mixins.contains(t))
            })
            .collect(),
        None => all_mods_with_unknowns,
    };

    // Inspect cached JARs in parallel only for mods referencing the selected unknown symbols.
    let bytecode_by_mod: Vec<JarBytecodeIndex> = mods_with_unknowns
        .par_iter()
        .map(|record| inspect_mod_jar(paths, record))
        .collect();

    let jars_inspected = bytecode_by_mod.iter().filter(|b| b.jar_inspected).count();
    let jars_missing = bytecode_by_mod.len().saturating_sub(jars_inspected);

    struct ClassAcc {
        loaders: BTreeSet<String>,
        environments: BTreeSet<String>,
        sides: BTreeSet<String>,
        members: BTreeSet<String>,
        /// `member_name -> (loaders, slugs)`
        member_mods: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
        seen_in: BTreeSet<String>,
        /// Deduplicated per mod by slug.
        mods: BTreeMap<String, UnknownClassModContext>,
    }

    struct MixinAcc {
        loaders: BTreeSet<String>,
        environments: BTreeSet<String>,
        sides: BTreeSet<String>,
        seen_in: BTreeSet<String>,
        /// Deduplicated per mod by slug.
        mods: BTreeMap<String, UnknownMixinModContext>,
    }

    let mut class_map: BTreeMap<String, ClassAcc> = BTreeMap::new();
    let mut mixin_map: BTreeMap<String, MixinAcc> = BTreeMap::new();

    for (record, bytecode) in mods_with_unknowns.iter().zip(bytecode_by_mod) {
        let slug = effective_slug(record);
        let name = effective_name(record);
        let loader = record.loader.trim().to_ascii_lowercase();
        let environment = record.environment.clone();
        let side = record.side().id().to_string();
        let modrinth_url = record.manifest.effective_modrinth_url();
        let release_url = record.manifest.effective_release_url();
        let source_url = record.manifest.source_url.trim().to_string();
        let sha1 = record
            .sha1
            .scanned_sha1
            .clone()
            .or_else(|| (!record.manifest.sha1.is_empty()).then(|| record.manifest.sha1.clone()))
            .or_else(|| {
                (!record.sha1.input_sha1.is_empty()).then(|| record.sha1.input_sha1.clone())
            });

        for unk in &record.unknown {
            if let Some((selected_classes, _)) = &selected_filter
                && !selected_classes.contains(&unk.class)
            {
                continue;
            }
            let acc = class_map.entry(unk.class.clone()).or_insert_with(|| ClassAcc {
                loaders: BTreeSet::new(),
                environments: BTreeSet::new(),
                sides: BTreeSet::new(),
                members: BTreeSet::new(),
                member_mods: BTreeMap::new(),
                seen_in: BTreeSet::new(),
                mods: BTreeMap::new(),
            });

            if !loader.is_empty() {
                acc.loaders.insert(loader.clone());
            }
            if !environment.is_empty() {
                acc.environments.insert(environment.clone());
            }
            acc.sides.insert(side.clone());
            collect_seen_in(record, &mut acc.seen_in);

            let mut members_used: Vec<String> = unk
                .members
                .iter()
                .filter(|m| !m.is_empty())
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            members_used.sort();

            for mem in &members_used {
                acc.members.insert(mem.clone());
                let entry = acc.member_mods.entry(mem.clone()).or_default();
                if !loader.is_empty() {
                    entry.0.insert(loader.clone());
                }
                entry.1.insert(slug.clone());
            }

            let referencing_classes = bytecode
                .class_refs
                .get(&unk.class)
                .cloned()
                .unwrap_or_default();

            acc.mods.entry(slug.clone()).or_insert_with(|| UnknownClassModContext {
                slug: slug.clone(),
                mod_id: record.mod_id.clone(),
                name: name.clone(),
                version: record.version.clone(),
                loader: loader.clone(),
                environment: environment.clone(),
                side: side.clone(),
                verdict: record.verdict.slug().to_string(),
                obfuscated: record.obfuscated,
                classes: record.classes,
                mixins: record.mixins,
                bundled: record.bundled.clone(),
                license_spdx: record.license.spdx_id.clone(),
                license_verdict: record.license.verdict.label().to_ascii_lowercase(),
                private_allowed: record.license.private_allowed,
                modrinth_url: modrinth_url.clone(),
                release_url: release_url.clone(),
                source_url: source_url.clone(),
                sha1: sha1.clone(),
                jar_inspected: bytecode.jar_inspected,
                neoforge_mod_dists: bytecode.neoforge_mod_dists.clone(),
                members_used,
                referencing_classes,
            });
        }

        for mixin_target in &record.unknown_mixins {
            if let Some((_, selected_mixins)) = &selected_filter
                && !selected_mixins.contains(mixin_target)
            {
                continue;
            }
            let acc = mixin_map
                .entry(mixin_target.clone())
                .or_insert_with(|| MixinAcc {
                    loaders: BTreeSet::new(),
                    environments: BTreeSet::new(),
                    sides: BTreeSet::new(),
                    seen_in: BTreeSet::new(),
                    mods: BTreeMap::new(),
                });

            if !loader.is_empty() {
                acc.loaders.insert(loader.clone());
            }
            if !environment.is_empty() {
                acc.environments.insert(environment.clone());
            }
            acc.sides.insert(side.clone());
            collect_seen_in(record, &mut acc.seen_in);

            let mixin_classes = bytecode
                .mixin_refs
                .get(mixin_target)
                .cloned()
                .unwrap_or_default();

            acc.mods.entry(slug.clone()).or_insert_with(|| UnknownMixinModContext {
                slug: slug.clone(),
                mod_id: record.mod_id.clone(),
                name: name.clone(),
                version: record.version.clone(),
                loader: loader.clone(),
                environment: environment.clone(),
                side: side.clone(),
                verdict: record.verdict.slug().to_string(),
                obfuscated: record.obfuscated,
                classes: record.classes,
                mixins: record.mixins,
                bundled: record.bundled.clone(),
                license_spdx: record.license.spdx_id.clone(),
                license_verdict: record.license.verdict.label().to_ascii_lowercase(),
                private_allowed: record.license.private_allowed,
                modrinth_url: modrinth_url.clone(),
                release_url: release_url.clone(),
                source_url: source_url.clone(),
                sha1: sha1.clone(),
                jar_inspected: bytecode.jar_inspected,
                neoforge_mod_dists: bytecode.neoforge_mod_dists.clone(),
                mixin_classes,
            });
        }
    }

    let mut unknown_classes: Vec<UnknownClassExport> = class_map
        .into_iter()
        .map(|(class, acc)| {
            let mut mods: Vec<UnknownClassModContext> = acc.mods.into_values().collect();
            mods.sort_by(|a, b| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
                    .then_with(|| a.slug.cmp(&b.slug))
            });

            let mut member_usage: Vec<UnknownMemberUsage> = acc
                .member_mods
                .into_iter()
                .map(|(member, (loaders, slugs))| UnknownMemberUsage {
                    member,
                    mod_count: slugs.len(),
                    loaders: loaders.into_iter().collect(),
                    mods: slugs.into_iter().collect(),
                })
                .collect();
            member_usage.sort_by(|a, b| {
                b.mod_count
                    .cmp(&a.mod_count)
                    .then_with(|| a.member.cmp(&b.member))
            });

            UnknownClassExport {
                package: package_of(&class),
                class,
                mod_count: mods.len(),
                loaders: acc.loaders.into_iter().collect(),
                environments: acc.environments.into_iter().collect(),
                sides: acc.sides.into_iter().collect(),
                members: acc.members.into_iter().collect(),
                member_usage,
                seen_in: acc.seen_in.into_iter().collect(),
                mods,
            }
        })
        .collect();

    unknown_classes.sort_by(|a, b| {
        b.mod_count
            .cmp(&a.mod_count)
            .then_with(|| b.members.len().cmp(&a.members.len()))
            .then_with(|| a.class.to_ascii_lowercase().cmp(&b.class.to_ascii_lowercase()))
    });

    let mut unknown_mixins: Vec<UnknownMixinExport> = mixin_map
        .into_iter()
        .map(|(target, acc)| {
            let (class, method) = match target.split_once('#') {
                Some((c, m)) if !m.is_empty() => (c.to_string(), Some(m.to_string())),
                Some((c, _)) => (c.to_string(), None),
                None => (target.clone(), None),
            };
            let mut mods: Vec<UnknownMixinModContext> = acc.mods.into_values().collect();
            mods.sort_by(|a, b| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
                    .then_with(|| a.slug.cmp(&b.slug))
            });
            UnknownMixinExport {
                package: package_of(&class),
                target,
                class,
                method,
                mod_count: mods.len(),
                loaders: acc.loaders.into_iter().collect(),
                environments: acc.environments.into_iter().collect(),
                sides: acc.sides.into_iter().collect(),
                seen_in: acc.seen_in.into_iter().collect(),
                mods,
            }
        })
        .collect();

    unknown_mixins.sort_by(|a, b| {
        b.mod_count
            .cmp(&a.mod_count)
            .then_with(|| a.target.to_ascii_lowercase().cmp(&b.target.to_ascii_lowercase()))
    });

    let unknown_class_members: usize = unknown_classes.iter().map(|c| c.members.len()).sum();
    let summary = UnknownsExportSummary {
        total_mods_in_cache: mods_scope.len(),
        scanned_mods_with_unknowns: mods_with_unknowns.len(),
        jars_inspected,
        jars_missing,
        scoped_mod,
        max_symbols,
        total_unknown_classes_available,
        total_unknown_mixins_available,
        total_unknown_symbols_available,
        unknown_classes: unknown_classes.len(),
        unknown_class_members,
        unknown_mixins: unknown_mixins.len(),
        total_unknown_symbols: unknown_classes.len() + unknown_mixins.len(),
    };

    UnknownsExport {
        schema_version: UnknownsExport::SCHEMA_VERSION,
        exported_at: Utc::now(),
        hopper_commit: cache.hopper_commit.clone(),
        hopper_commit_date: cache.hopper_commit_date.clone(),
        library_entry_count: cache.library_entry_count,
        summary,
        unknown_classes,
        unknown_mixins,
    }
}

/// Serialize the deduplicated unknowns report with cached JAR bytecode context to `path` atomically.
pub fn export_unknowns_json(
    path: &Path,
    cache: &ScanCache,
    paths: &AppPaths,
    max_symbols: Option<usize>,
) -> Result<UnknownsExportSummary> {
    let export = build_unknowns_export(cache, paths, max_symbols);
    write_unknowns_export_atomic(path, &export)
}

/// Serialize a single mod's unknowns report with cached JAR bytecode context to `path` atomically.
pub fn export_mod_unknowns_json(
    path: &Path,
    cache: &ScanCache,
    record: &ModScanRecord,
    paths: &AppPaths,
) -> Result<UnknownsExportSummary> {
    let export = build_mod_unknowns_export(cache, record, paths);
    write_unknowns_export_atomic(path, &export)
}

fn write_unknowns_export_atomic(
    path: &Path,
    export: &UnknownsExport,
) -> Result<UnknownsExportSummary> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create export dir {}", parent.display()))?;
    }

    let summary = export.summary.clone();

    let payload =
        serde_json::to_vec_pretty(export).context("failed to serialize unknowns JSON export")?;
    let mut tmp_name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "unknowns.json".into());
    tmp_name.push(".tmp");
    let tmp_path = path.with_file_name(tmp_name);

    std::fs::write(&tmp_path, payload)
        .with_context(|| format!("failed to write temporary JSON export {}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, path)
        .with_context(|| format!("failed to atomically save JSON export {}", path.display()))?;

    Ok(summary)
}
