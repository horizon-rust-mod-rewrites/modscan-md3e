//! CSV exporter for the active target's full compatibility summary table.

use crate::model::{ModScanRecord, TargetKind};
use anyhow::{Context, Result};
use std::path::Path;

/// Export the active target's summary table to a CSV file.
pub fn export_summary_csv(
    path: &Path,
    target: TargetKind,
    mods: &[ModScanRecord],
) -> Result<usize> {
    if let Some(parent) = path.parent() {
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
