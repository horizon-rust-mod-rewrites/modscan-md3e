//! In-process JAR scanning via `hopper-core` with dual Horizon / Sunrise target evaluation.

use crate::model::{
    LicenseInfo, MappedApi, MappingStatus, ModManifestEntry, ModScanRecord, ModVerdict,
    Sha1Integrity, TargetKind, UnknownClass, for_target_text, judge_scan, loader_name,
};
use hopper_core::library::{Entry, Library};
use std::collections::BTreeMap;

/// Evaluate a single `hopper_core::Scan` against `target` (`Horizon` or `Sunrise`) using
/// `Entry::on(target)` and Hopper's `Horizon` -> `Sunrise` text substitution.
pub fn evaluate_scan_for_target(
    manifest: ModManifestEntry,
    scan: &hopper_core::Scan,
    library: &Library,
    sha1: Sha1Integrity,
    target: TargetKind,
) -> ModScanRecord {
    let entries: BTreeMap<&str, &Entry> = library
        .entries
        .iter()
        .map(|e| (e.id.as_str(), e))
        .collect();

    let mut mapped: Vec<MappedApi> = scan
        .mapped
        .iter()
        .map(|m| {
            let (shown, notes, status) = match entries.get(m.entry.as_str()) {
                Some(entry) => {
                    let on = entry.on(target.as_hopper());
                    (
                        for_target_text(&on.shown, target),
                        for_target_text(on.notes, target),
                        MappingStatus::from(on.status),
                    )
                }
                None => (
                    for_target_text(&m.horizon, target),
                    for_target_text(&m.notes, target),
                    MappingStatus::from(m.status),
                ),
            };
            let (fabric_class, fabric_member) = match m.fabric.split_once('#') {
                Some((c, mem)) => (c.to_string(), Some(mem.to_string())),
                None => (m.fabric.clone(), None),
            };
            MappedApi {
                entry_id: m.entry.clone(),
                fabric_class,
                fabric_member,
                via: m.via.to_string(),
                status,
                shown,
                notes,
            }
        })
        .collect();

    // Sort: Missing first, then Partial, then Direct, then by symbol name.
    mapped.sort_by(|a, b| {
        a.status
            .cmp(&b.status)
            .then_with(|| a.fabric_class.cmp(&b.fabric_class))
            .then_with(|| a.fabric_member.cmp(&b.fabric_member))
    });

    let direct = mapped
        .iter()
        .filter(|m| m.status == MappingStatus::Direct)
        .count();
    let partial = mapped
        .iter()
        .filter(|m| m.status == MappingStatus::Partial)
        .count();
    let missing = mapped
        .iter()
        .filter(|m| m.status == MappingStatus::Missing)
        .count();

    let unknown: Vec<UnknownClass> = scan
        .unknown
        .iter()
        .map(|u| UnknownClass {
            class: u.class.clone(),
            members: u.members.clone(),
        })
        .collect();

    let (verdict, summary) = judge_scan(
        scan.obfuscated,
        direct,
        partial,
        missing,
        unknown.len(),
        scan.unknown_mixins.len(),
        scan.compat_mixins.len(),
        target,
    );

    let license = LicenseInfo::from_spdx(&manifest.license);
    let name = if scan.name.trim().is_empty() {
        manifest.title.clone()
    } else {
        scan.name.clone()
    };
    let version = if scan.version.trim().is_empty() {
        manifest.version_number.clone()
    } else {
        scan.version.clone()
    };
    let mod_id = if scan.mod_id.trim().is_empty() {
        manifest.slug.clone()
    } else {
        scan.mod_id.clone()
    };

    ModScanRecord {
        manifest,
        target,
        loader: loader_name(scan.loader).to_string(),
        mod_id,
        name,
        version,
        environment: scan.environment.clone(),
        classes: scan.classes,
        mixins: scan.mixins,
        bundled: scan.bundled.clone(),
        obfuscated: scan.obfuscated,
        verdict,
        summary,
        unsupported_reason: None,
        license,
        sha1,
        mapped,
        unknown,
        unknown_mixins: scan.unknown_mixins.clone(),
        compat_mixins: scan.compat_mixins.clone(),
    }
}

/// Scan a JAR in-process using `hopper_core::scan` and return paired `(Horizon, Sunrise)` records.
///
/// Scan-only audit behavior is preserved: even ARR / custom-licensed mods are scanned so all
/// scannable mods can be inspected alongside their license badge and warning. Unsupported
/// non-Fabric/NeoForge JARs are retained in the ledger with `ModVerdict::Unsupported`.
pub fn scan_jar_both_targets(
    manifest: &ModManifestEntry,
    jar_bytes: &[u8],
    library: &Library,
    sha1: Sha1Integrity,
) -> (ModScanRecord, ModScanRecord) {
    match hopper_core::scan(library, jar_bytes) {
        Ok(scan) => {
            let horizon = evaluate_scan_for_target(
                manifest.clone(),
                &scan,
                library,
                sha1.clone(),
                TargetKind::Horizon,
            );
            let sunrise = evaluate_scan_for_target(
                manifest.clone(),
                &scan,
                library,
                sha1,
                TargetKind::Sunrise,
            );
            (horizon, sunrise)
        }
        Err(err) => {
            let reason = err.0;
            let make_unsupported = |target: TargetKind| ModScanRecord {
                manifest: manifest.clone(),
                target,
                loader: manifest.loader.clone(),
                mod_id: manifest.slug.clone(),
                name: manifest.title.clone(),
                version: manifest.version_number.clone(),
                environment: "*".into(),
                classes: 0,
                mixins: 0,
                bundled: Vec::new(),
                obfuscated: false,
                verdict: ModVerdict::Unsupported,
                summary: format!("Unsupported JAR format or loader: {reason}"),
                unsupported_reason: Some(reason.clone()),
                license: LicenseInfo::from_spdx(&manifest.license),
                sha1: sha1.clone(),
                mapped: Vec::new(),
                unknown: Vec::new(),
                unknown_mixins: Vec::new(),
                compat_mixins: Vec::new(),
            };
            (
                make_unsupported(TargetKind::Horizon),
                make_unsupported(TargetKind::Sunrise),
            )
        }
    }
}
