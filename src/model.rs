//! Domain models for ModScan / Hopper compatibility ledger, verdicts, and caches.

use chrono::{DateTime, Utc};
use hopper_core::builds::Target;
use hopper_core::library::Status;
use hopper_core::license::Verdict as HopperLicenseVerdict;
use hopper_core::meta::Loader;
use serde::{Deserialize, Serialize};

/// Target engine evaluated by Hopper (`Horizon` or `Sunrise`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetKind {
    #[default]
    Horizon,
    Sunrise,
}

impl TargetKind {
    pub fn as_hopper(self) -> Target {
        match self {
            TargetKind::Horizon => Target::Horizon,
            TargetKind::Sunrise => Target::Sunrise,
        }
    }

    pub fn other(self) -> Self {
        match self {
            TargetKind::Horizon => TargetKind::Sunrise,
            TargetKind::Sunrise => TargetKind::Horizon,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TargetKind::Horizon => "Horizon",
            TargetKind::Sunrise => "Sunrise",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            TargetKind::Horizon => "horizon",
            TargetKind::Sunrise => "sunrise",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "sunrise" => TargetKind::Sunrise,
            _ => TargetKind::Horizon,
        }
    }
}

/// Overall compatibility verdict for a mod on a specific target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModVerdict {
    Easy,
    Partial,
    NeedsAPerson,
    CantPort,
    Unsupported,
    Pending,
}

impl ModVerdict {
    pub fn label(self) -> &'static str {
        match self {
            ModVerdict::Easy => "Easy",
            ModVerdict::Partial => "Partial",
            ModVerdict::NeedsAPerson => "Needs a person",
            ModVerdict::CantPort => "Can't port",
            ModVerdict::Unsupported => "Unsupported",
            ModVerdict::Pending => "Not scanned",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            ModVerdict::Easy => "easy",
            ModVerdict::Partial => "partial",
            ModVerdict::NeedsAPerson => "needs_a_person",
            ModVerdict::CantPort => "cant_port",
            ModVerdict::Unsupported => "unsupported",
            ModVerdict::Pending => "pending",
        }
    }
}

/// License audit verdict from `hopper_core::license::check`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LicenseVerdict {
    Ok,
    Careful,
    Stop,
}

impl From<HopperLicenseVerdict> for LicenseVerdict {
    fn from(v: HopperLicenseVerdict) -> Self {
        match v {
            HopperLicenseVerdict::Ok => LicenseVerdict::Ok,
            HopperLicenseVerdict::Careful => LicenseVerdict::Careful,
            HopperLicenseVerdict::Stop => LicenseVerdict::Stop,
        }
    }
}

impl LicenseVerdict {
    pub fn label(self) -> &'static str {
        match self {
            LicenseVerdict::Ok => "OK",
            LicenseVerdict::Careful => "Careful",
            LicenseVerdict::Stop => "Stop",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicenseInfo {
    pub spdx_id: String,
    pub verdict: LicenseVerdict,
    pub reason: String,
    #[serde(default)]
    pub private_allowed: bool,
}

impl LicenseInfo {
    pub fn from_spdx(spdx_id: &str) -> Self {
        let checked = hopper_core::license::check(spdx_id);
        Self {
            spdx_id: checked.id,
            verdict: checked.verdict.into(),
            reason: checked.reason,
            private_allowed: checked.private,
        }
    }
}

/// Mapping status for an individual API symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MappingStatus {
    Missing,
    Partial,
    Direct,
}

impl From<Status> for MappingStatus {
    fn from(status: Status) -> Self {
        match status {
            Status::Direct => MappingStatus::Direct,
            Status::Partial => MappingStatus::Partial,
            Status::Missing => MappingStatus::Missing,
        }
    }
}

impl MappingStatus {
    pub fn label(self) -> &'static str {
        match self {
            MappingStatus::Direct => "Direct",
            MappingStatus::Partial => "Partial",
            MappingStatus::Missing => "Missing",
        }
    }
}

/// A single mapped Fabric / NeoForge / Minecraft API usage in a mod.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MappedApi {
    pub entry_id: String,
    pub fabric_class: String,
    pub fabric_member: Option<String>,
    /// `"call"` or `"mixin"`.
    pub via: String,
    pub status: MappingStatus,
    /// Target mapping display text (`hook ...`, `host...`, `api...`, `plain Rust: ...`, or `no ... API yet`).
    pub shown: String,
    pub notes: String,
}

impl MappedApi {
    pub fn display_symbol(&self) -> String {
        match &self.fabric_member {
            Some(member) if !member.is_empty() => format!("{}#{member}", self.fabric_class),
            _ => self.fabric_class.clone(),
        }
    }
}

/// An unmapped class referenced by the mod, with accessed members.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownClass {
    pub class: String,
    pub members: Vec<String>,
}

/// SHA-1 verification ledger for a mod release.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sha1Integrity {
    pub input_sha1: String,
    pub modrinth_sha1: Option<String>,
    pub scanned_sha1: Option<String>,
}

impl Sha1Integrity {
    pub fn is_verified(&self) -> bool {
        let Some(scanned) = &self.scanned_sha1 else {
            return false;
        };
        if self.input_sha1.is_empty() {
            return self
                .modrinth_sha1
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case(scanned));
        }
        let matches_input = self.input_sha1.eq_ignore_ascii_case(scanned);
        let matches_modrinth = self
            .modrinth_sha1
            .as_deref()
            .is_none_or(|m| m.eq_ignore_ascii_case(scanned));
        matches_input && matches_modrinth
    }

    pub fn status_label(&self) -> &'static str {
        if self.scanned_sha1.is_none() {
            "Not downloaded"
        } else if self.is_verified() {
            "SHA-1 Verified"
        } else {
            "SHA-1 Mismatch"
        }
    }
}

/// Input manifest entry for one Modrinth release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModManifestEntry {
    pub project_id: String,
    pub version_id: String,
    pub slug: String,
    pub title: String,
    pub loader: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub modrinth_url: String,
    #[serde(default)]
    pub release_url: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub api_version_url: String,
    #[serde(default)]
    pub download_url: String,
    /// Optional normalized side hint (`"client"`, `"server"`, `"both"`, `"either"`).
    #[serde(default)]
    pub side_hint: String,
}

impl ModManifestEntry {
    pub fn effective_modrinth_url(&self) -> String {
        if !self.modrinth_url.is_empty() {
            self.modrinth_url.clone()
        } else if !self.project_id.is_empty() && !self.slug.is_empty() {
            format!("https://modrinth.com/mod/{}", self.slug)
        } else {
            String::new()
        }
    }

    pub fn effective_release_url(&self) -> String {
        if !self.release_url.is_empty() {
            self.release_url.clone()
        } else if !self.version_id.is_empty() && !self.slug.is_empty() {
            format!(
                "https://modrinth.com/mod/{}/version/{}",
                self.slug, self.version_id
            )
        } else {
            self.effective_modrinth_url()
        }
    }

    pub fn effective_api_version_url(&self) -> String {
        if !self.api_version_url.is_empty() {
            self.api_version_url.clone()
        } else if !self.version_id.is_empty() {
            format!("https://api.modrinth.com/v2/version/{}", self.version_id)
        } else if !self.project_id.is_empty() {
            format!("https://api.modrinth.com/v2/project/{}", self.project_id)
        } else {
            String::new()
        }
    }
}

/// Full structured scan record for a single mod on a single target (`Horizon` or `Sunrise`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModScanRecord {
    pub manifest: ModManifestEntry,
    pub target: TargetKind,
    /// Detected loader (`fabric`, `neoforge`, or unsupported loader name).
    pub loader: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub environment: String,
    pub classes: usize,
    pub mixins: usize,
    pub bundled: Vec<String>,
    pub obfuscated: bool,
    pub verdict: ModVerdict,
    pub summary: String,
    pub unsupported_reason: Option<String>,
    pub license: LicenseInfo,
    pub sha1: Sha1Integrity,
    pub mapped: Vec<MappedApi>,
    pub unknown: Vec<UnknownClass>,
    pub unknown_mixins: Vec<String>,
    pub compat_mixins: Vec<String>,
}

impl ModScanRecord {
    pub fn pending(manifest: ModManifestEntry, target: TargetKind) -> Self {
        let license = LicenseInfo::from_spdx(&manifest.license);
        let sha1 = Sha1Integrity {
            input_sha1: manifest.sha1.clone(),
            modrinth_sha1: None,
            scanned_sha1: None,
        };
        let loader = manifest.loader.clone();
        let name = manifest.title.clone();
        let version = manifest.version_number.clone();
        let mod_id = manifest.slug.clone();
        Self {
            manifest,
            target,
            loader,
            mod_id,
            name,
            version,
            environment: "*".into(),
            classes: 0,
            mixins: 0,
            bundled: Vec::new(),
            obfuscated: false,
            verdict: ModVerdict::Pending,
            summary: "Click Update Hopper to download and scan this release.".into(),
            unsupported_reason: None,
            license,
            sha1,
            mapped: Vec::new(),
            unknown: Vec::new(),
            unknown_mixins: Vec::new(),
            compat_mixins: Vec::new(),
        }
    }

    pub fn direct_count(&self) -> usize {
        self.mapped
            .iter()
            .filter(|m| m.status == MappingStatus::Direct)
            .count()
    }

    pub fn partial_count(&self) -> usize {
        self.mapped
            .iter()
            .filter(|m| m.status == MappingStatus::Partial)
            .count()
    }

    pub fn missing_count(&self) -> usize {
        self.mapped
            .iter()
            .filter(|m| m.status == MappingStatus::Missing)
            .count()
    }

    pub fn unknown_total(&self) -> usize {
        self.unknown.len() + self.unknown_mixins.len()
    }

    pub fn total_counted(&self) -> usize {
        self.direct_count() + self.partial_count() + self.missing_count() + self.unknown_total()
    }

    /// Coverage percentage: `(direct + partial) / total_counted * 100.0`.
    pub fn coverage_pct(&self) -> f32 {
        let total = self.total_counted();
        if total == 0 {
            return 0.0;
        }
        let known = self.direct_count() + self.partial_count();
        (known as f32 / total as f32) * 100.0
    }

    pub fn normalized_loader(&self) -> &'static str {
        match self.loader.trim().to_ascii_lowercase().as_str() {
            "fabric" => "Fabric",
            "neoforge" => "NeoForge",
            _ => "Other",
        }
    }

    pub fn differs_from(&self, other: &ModScanRecord) -> bool {
        self.verdict != other.verdict
            || self.direct_count() != other.direct_count()
            || self.partial_count() != other.partial_count()
            || self.missing_count() != other.missing_count()
    }
}

/// Top-level JSON cache persisted to `scans-horizon.json` and `scans-sunrise.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanCache {
    pub schema_version: u32,
    pub target: TargetKind,
    pub hopper_commit: String,
    pub hopper_commit_date: String,
    pub library_entry_count: usize,
    pub updated_at: DateTime<Utc>,
    pub mods: Vec<ModScanRecord>,
}

impl ScanCache {
    pub const SCHEMA_VERSION: u32 = 1;

    pub fn from_manifest(entries: &[ModManifestEntry], target: TargetKind) -> Self {
        Self {
            schema_version: Self::SCHEMA_VERSION,
            target,
            hopper_commit: "uninitialized".into(),
            hopper_commit_date: "never".into(),
            library_entry_count: 0,
            updated_at: Utc::now(),
            mods: entries
                .iter()
                .cloned()
                .map(|m| ModScanRecord::pending(m, target))
                .collect(),
        }
    }
}

/// Aggregate summary metrics computed for the currently active target.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AggregateStats {
    pub total_mods: usize,
    pub scanned_mods: usize,
    pub easy: usize,
    pub partial: usize,
    pub needs_a_person: usize,
    pub cant_port: usize,
    pub unsupported: usize,
    pub total_direct: usize,
    pub total_partial: usize,
    pub total_missing: usize,
    pub total_unknown_classes: usize,
    pub total_unknown_mixins: usize,
}

impl AggregateStats {
    pub fn compute(mods: &[ModScanRecord]) -> Self {
        let mut stats = Self {
            total_mods: mods.len(),
            ..Default::default()
        };
        for m in mods {
            match m.verdict {
                ModVerdict::Easy => {
                    stats.scanned_mods += 1;
                    stats.easy += 1;
                }
                ModVerdict::Partial => {
                    stats.scanned_mods += 1;
                    stats.partial += 1;
                }
                ModVerdict::NeedsAPerson => {
                    stats.scanned_mods += 1;
                    stats.needs_a_person += 1;
                }
                ModVerdict::CantPort => {
                    stats.scanned_mods += 1;
                    stats.cant_port += 1;
                }
                ModVerdict::Unsupported => {
                    stats.unsupported += 1;
                }
                ModVerdict::Pending => {}
            }
            stats.total_direct += m.direct_count();
            stats.total_partial += m.partial_count();
            stats.total_missing += m.missing_count();
            stats.total_unknown_classes += m.unknown.len();
            stats.total_unknown_mixins += m.unknown_mixins.len();
        }
        stats
    }
}

/// Summary of what changed after running the **Update Hopper** workflow.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateDiffSummary {
    pub commit_sha: String,
    pub commit_date: String,
    pub total_mappings: usize,
    pub horizon_changed: usize,
    pub sunrise_changed: usize,
    pub jars_downloaded: usize,
}

/// Apply Hopper's `Horizon` -> `Sunrise` text substitution for non-overridden library text.
pub fn for_target_text(text: &str, target: TargetKind) -> String {
    match target {
        TargetKind::Horizon => text.to_string(),
        TargetKind::Sunrise => text
            .replace("#[mod_api::horizon_mod]", "#[mod_api::sunrise_mod]")
            .replace("Horizon", "Sunrise"),
    }
}

/// Format `hopper_core::meta::Loader` as a lowercase string.
pub fn loader_name(loader: Loader) -> &'static str {
    match loader {
        Loader::Fabric => "fabric",
        Loader::NeoForge => "neoforge",
    }
}

/// Hopper's exact `judge()` rules, parameterized by target name (`Horizon` or `Sunrise`).
///
/// Rules:
/// - `obfuscated` -> `ModVerdict::CantPort`
/// - `total == 0` or `missing > 0` -> `ModVerdict::NeedsAPerson`
/// - `known * 10 >= total * 9` -> `ModVerdict::Easy`
/// - `known * 10 >= total * 6` -> `ModVerdict::Partial`
/// - otherwise -> `ModVerdict::NeedsAPerson`
#[allow(clippy::too_many_arguments)]
pub fn judge_scan(
    obfuscated: bool,
    direct: usize,
    partial: usize,
    missing: usize,
    unknown_classes: usize,
    unknown_mixins: usize,
    compat_mixins: usize,
    target: TargetKind,
) -> (ModVerdict, String) {
    if obfuscated {
        return (
            ModVerdict::CantPort,
            "Most of this mod's classes have one- or two-letter names: it is obfuscated, so Hopper doesn't port it."
                .into(),
        );
    }
    let unknown = unknown_classes + unknown_mixins;
    let known = direct + partial;
    let total = known + missing + unknown;
    let mut summary = format!(
        "{direct} direct, {partial} partial and {missing} missing mappings; {unknown_classes} classes and {unknown_mixins} mixin targets the library doesn't know yet."
    );
    if compat_mixins > 0 {
        summary += &format!(
            " {compat_mixins} mixins patch other mods (for when those are installed too); they aren't counted."
        );
    }
    let verdict = if total == 0 {
        summary = "This mod uses nothing Hopper maps: it may not need Minecraft at all, or it only bundles other mods.".into();
        ModVerdict::NeedsAPerson
    } else if missing > 0 {
        summary += &format!(" Something it does has no {} API yet.", target.label());
        ModVerdict::NeedsAPerson
    } else if known * 10 >= total * 9 {
        ModVerdict::Easy
    } else if known * 10 >= total * 6 {
        ModVerdict::Partial
    } else {
        ModVerdict::NeedsAPerson
    };
    (verdict, summary)
}


/// Execution side on which a mod runs (`client`, `server`, `both`, or `either one`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModSide {
    Client,
    Server,
    Both,
    Either,
}

impl ModSide {
    pub fn label(self) -> &'static str {
        match self {
            ModSide::Client => "Client",
            ModSide::Server => "Server",
            ModSide::Both => "Both",
            ModSide::Either => "Either one",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            ModSide::Client => "client",
            ModSide::Server => "server",
            ModSide::Both => "both",
            ModSide::Either => "either",
        }
    }

    /// Deterministic sort rank (`Client` -> `Server` -> `Both` -> `Either one`).
    pub fn sort_rank(self) -> u8 {
        match self {
            ModSide::Client => 0,
            ModSide::Server => 1,
            ModSide::Both => 2,
            ModSide::Either => 3,
        }
    }

    /// Parse a side from JAR `environment`, Modrinth environment strings, or audit CSV classifications.
    pub fn from_env(env: &str) -> Self {
        let lower = env.trim().to_ascii_lowercase();
        match lower.as_str() {
            "client"
            | "client_only"
            | "client-only"
            | "client only"
            | "client-side only"
            | "client_only_server_optional"
            | "client required; server optional" => ModSide::Client,
            "server"
            | "server_only"
            | "server-only"
            | "server only"
            | "server-side only"
            | "dedicated_server"
            | "server_only_client_optional"
            | "server required; client optional"
            | "server only; also works in singleplayer" => ModSide::Server,
            "both" | "both required" | "client_and_server" | "required" => ModSide::Both,
            _ if lower.starts_with("client only") || lower.starts_with("client required") => {
                ModSide::Client
            }
            _ if lower.starts_with("server only") || lower.starts_with("server required") => {
                ModSide::Server
            }
            _ if lower.starts_with("both required") => ModSide::Both,
            _ => ModSide::Either,
        }
    }

    /// Classify a Modrinth project's `client_side` / `server_side` fields
    /// (`"required"`, `"optional"`, `"unsupported"`).
    pub fn from_modrinth_sides(client_side: &str, server_side: &str) -> Self {
        let c = client_side.trim().to_ascii_lowercase();
        let s = server_side.trim().to_ascii_lowercase();
        let c_unsup = c == "unsupported";
        let s_unsup = s == "unsupported";
        if !c_unsup && s_unsup {
            ModSide::Client
        } else if c_unsup && !s_unsup {
            ModSide::Server
        } else if c == "required" && s == "required" {
            ModSide::Both
        } else {
            ModSide::Either
        }
    }
}

impl ModScanRecord {
    /// Resolved side on which this mod runs, preferring Modrinth side metadata when present.
    pub fn side(&self) -> ModSide {
        if !self.manifest.side_hint.trim().is_empty() {
            ModSide::from_env(&self.manifest.side_hint)
        } else {
            ModSide::from_env(&self.environment)
        }
    }
}

/// An existing finished rewrite/port listed in Hopper's `ports/` directory (matching `usehopper.dev`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExistingRewrite {
    pub id: String,
    pub original_modrinth: String,
    pub original_name: String,
    pub registry: String,
    pub name: String,
    pub builds: String,
    pub ported_by: String,
    pub tested: String,
    pub notes: String,
}

impl ExistingRewrite {
    /// Display name for the finished Horizon rewrite.
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() {
            &self.registry
        } else {
            &self.name
        }
    }

    /// Direct URL to the Horizon mod registry entry (matching `usehopper.dev`).
    pub fn registry_url(&self) -> String {
        format!(
            "https://gitlab.com/horizon-rust/horizon-mods/-/blob/main/mods/{}.toml",
            self.registry
        )
    }
}

/// Load all finished Horizon ports/rewrites from Hopper's `ports/` directory.
pub fn load_existing_rewrites(ports_dir: &std::path::Path) -> Vec<ExistingRewrite> {
    let Ok(ports) = hopper_core::ports::Ports::load(ports_dir) else {
        return Vec::new();
    };
    ports
        .ports
        .into_iter()
        .map(|p| ExistingRewrite {
            id: p.id,
            original_modrinth: p.original.modrinth,
            original_name: p.original.name,
            registry: p.horizon.registry,
            name: p.horizon.name,
            builds: p.horizon.builds,
            ported_by: p.info.ported_by,
            tested: p.info.tested,
            notes: p.info.notes,
        })
        .collect()
}

/// Find any existing Horizon rewrites matching a scanned mod (by Modrinth slug, mod ID, or name).
pub fn find_existing_rewrites<'a>(
    rewrites: &'a [ExistingRewrite],
    record: &ModScanRecord,
) -> Vec<&'a ExistingRewrite> {
    rewrites
        .iter()
        .filter(|r| {
            let slug_match = !record.manifest.slug.is_empty()
                && r.original_modrinth.eq_ignore_ascii_case(&record.manifest.slug);
            let id_match = !record.mod_id.is_empty()
                && r.original_modrinth.eq_ignore_ascii_case(&record.mod_id);
            let name_match = !r.original_name.is_empty()
                && !record.name.is_empty()
                && r.original_name.eq_ignore_ascii_case(&record.name);
            slug_match || id_match || name_match
        })
        .collect()
}

/// Deadzone radius in pixels around the middle-click origin before auto-scroll engages.
pub const AUTOSCROLL_DEADZONE_PX: f32 = 10.0;

/// Compute the per-tick scroll delta (in pixels) for a cursor offset from the middle-click origin.
///
/// Returns `0.0` inside the deadzone (`|delta_px| <= AUTOSCROLL_DEADZONE_PX`) and applies a smooth
/// linear + quadratic ramp clamped to `[-80.0, 80.0]` pixels per 16ms frame.
pub fn compute_autoscroll_step(delta_px: f32) -> f32 {
    let abs = delta_px.abs();
    if abs <= AUTOSCROLL_DEADZONE_PX {
        return 0.0;
    }
    let effective = abs - AUTOSCROLL_DEADZONE_PX;
    let speed = (effective * 0.22 + effective * effective * 0.0018).min(80.0);
    delta_px.signum() * speed
}

/// Classification status for a deduplicated symbol collected across all scanned mods.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CatalogStatus {
    Direct,
    Partial,
    Missing,
    Unknown,
}

impl CatalogStatus {
    pub fn label(self) -> &'static str {
        match self {
            CatalogStatus::Direct => "Direct",
            CatalogStatus::Partial => "Partial",
            CatalogStatus::Missing => "Missing",
            CatalogStatus::Unknown => "Unknown",
        }
    }

    pub fn sort_rank(self) -> u8 {
        match self {
            CatalogStatus::Direct => 0,
            CatalogStatus::Partial => 1,
            CatalogStatus::Missing => 2,
            CatalogStatus::Unknown => 3,
        }
    }
}

impl From<MappingStatus> for CatalogStatus {
    fn from(status: MappingStatus) -> Self {
        match status {
            MappingStatus::Direct => CatalogStatus::Direct,
            MappingStatus::Partial => CatalogStatus::Partial,
            MappingStatus::Missing => CatalogStatus::Missing,
        }
    }
}

/// Whether a deduplicated symbol is a class/API call or a mixin target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SymbolKind {
    Class,
    Mixin,
}

impl SymbolKind {
    pub fn label(self) -> &'static str {
        match self {
            SymbolKind::Class => "Class / API",
            SymbolKind::Mixin => "Mixin",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            SymbolKind::Class => "class",
            SymbolKind::Mixin => "mixin",
        }
    }
}

/// Unique key identifying a deduplicated symbol in the cross-mod catalog.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CatalogSymbolKey {
    pub status: CatalogStatus,
    pub kind: SymbolKind,
    pub symbol: String,
}

/// A single deduplicated class/API or mixin collected across every mod in a target cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeduplicatedSymbol {
    pub symbol: String,
    pub status: CatalogStatus,
    pub kind: SymbolKind,
    /// Target mapping display text (for `Direct`, `Partial`, `Missing`; empty for `Unknown`).
    pub shown: String,
    /// Mapping notes (for `Direct`, `Partial`, `Missing`; empty for `Unknown`).
    pub notes: String,
    /// Deduplicated, sorted accessed member names for unknown classes.
    pub members: Vec<String>,
    /// Deduplicated, sorted `(slug, name)` pairs of mods referencing this symbol.
    pub mods: Vec<(String, String)>,
}

impl DeduplicatedSymbol {
    pub fn key(&self) -> CatalogSymbolKey {
        CatalogSymbolKey {
            status: self.status,
            kind: self.kind,
            symbol: self.symbol.clone(),
        }
    }
}

/// Aggregate unique-symbol counts across all mods for the active target.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogSummary {
    pub total: usize,
    pub direct: usize,
    pub partial: usize,
    pub missing: usize,
    pub unknown: usize,
    pub classes: usize,
    pub mixins: usize,
    pub unknown_classes: usize,
    pub unknown_mixins: usize,
}

impl CatalogSummary {
    pub fn compute(symbols: &[DeduplicatedSymbol]) -> Self {
        let mut summary = Self {
            total: symbols.len(),
            ..Default::default()
        };
        for sym in symbols {
            match sym.status {
                CatalogStatus::Direct => summary.direct += 1,
                CatalogStatus::Partial => summary.partial += 1,
                CatalogStatus::Missing => summary.missing += 1,
                CatalogStatus::Unknown => {
                    summary.unknown += 1;
                    match sym.kind {
                        SymbolKind::Class => summary.unknown_classes += 1,
                        SymbolKind::Mixin => summary.unknown_mixins += 1,
                    }
                }
            }
            match sym.kind {
                SymbolKind::Class => summary.classes += 1,
                SymbolKind::Mixin => summary.mixins += 1,
            }
        }
        summary
    }
}

/// Collect every `Direct`, `Partial`, `Missing`, and `Unknown` class/API and mixin across all mods
/// and deduplicate them by `(status, kind, symbol)`.
///
/// For each unique symbol:
/// - Referencing mods are deduplicated by slug and sorted alphabetically by display name.
/// - Unknown class `members` are merged, deduplicated, and sorted alphabetically.
/// - Output is sorted by referencing mod count descending, then status rank, then symbol name.
pub fn collect_deduplicated_symbols(mods: &[ModScanRecord]) -> Vec<DeduplicatedSymbol> {
    use std::collections::{BTreeMap, BTreeSet};

    struct Acc {
        shown: String,
        notes: String,
        members: BTreeSet<String>,
        mods: BTreeMap<String, String>,
    }

    let mut map: BTreeMap<CatalogSymbolKey, Acc> = BTreeMap::new();

    for record in mods {
        let slug = if !record.manifest.slug.is_empty() {
            record.manifest.slug.clone()
        } else {
            record.mod_id.clone()
        };
        let mod_name = if !record.name.is_empty() {
            record.name.clone()
        } else {
            slug.clone()
        };

        for api in &record.mapped {
            let kind = if api.via.eq_ignore_ascii_case("mixin") {
                SymbolKind::Mixin
            } else {
                SymbolKind::Class
            };
            let key = CatalogSymbolKey {
                status: api.status.into(),
                kind,
                symbol: api.display_symbol(),
            };
            let acc = map.entry(key).or_insert_with(|| Acc {
                shown: api.shown.clone(),
                notes: api.notes.clone(),
                members: BTreeSet::new(),
                mods: BTreeMap::new(),
            });
            if acc.shown.is_empty() && !api.shown.is_empty() {
                acc.shown = api.shown.clone();
            }
            if acc.notes.is_empty() && !api.notes.is_empty() {
                acc.notes = api.notes.clone();
            }
            acc.mods.entry(slug.clone()).or_insert_with(|| mod_name.clone());
        }

        for unk in &record.unknown {
            let key = CatalogSymbolKey {
                status: CatalogStatus::Unknown,
                kind: SymbolKind::Class,
                symbol: unk.class.clone(),
            };
            let acc = map.entry(key).or_insert_with(|| Acc {
                shown: String::new(),
                notes: String::new(),
                members: BTreeSet::new(),
                mods: BTreeMap::new(),
            });
            for member in &unk.members {
                if !member.is_empty() {
                    acc.members.insert(member.clone());
                }
            }
            acc.mods.entry(slug.clone()).or_insert_with(|| mod_name.clone());
        }

        for mixin_target in &record.unknown_mixins {
            let key = CatalogSymbolKey {
                status: CatalogStatus::Unknown,
                kind: SymbolKind::Mixin,
                symbol: mixin_target.clone(),
            };
            let acc = map.entry(key).or_insert_with(|| Acc {
                shown: String::new(),
                notes: String::new(),
                members: BTreeSet::new(),
                mods: BTreeMap::new(),
            });
            acc.mods.entry(slug.clone()).or_insert_with(|| mod_name.clone());
        }
    }

    let mut result: Vec<DeduplicatedSymbol> = map
        .into_iter()
        .map(|(key, acc)| {
            let mut mods_vec: Vec<(String, String)> = acc.mods.into_iter().collect();
            mods_vec.sort_by(|a, b| {
                a.1.to_ascii_lowercase()
                    .cmp(&b.1.to_ascii_lowercase())
                    .then_with(|| a.0.cmp(&b.0))
            });
            DeduplicatedSymbol {
                symbol: key.symbol,
                status: key.status,
                kind: key.kind,
                shown: acc.shown,
                notes: acc.notes,
                members: acc.members.into_iter().collect(),
                mods: mods_vec,
            }
        })
        .collect();

    result.sort_by(|a, b| {
        b.mods
            .len()
            .cmp(&a.mods.len())
            .then_with(|| a.status.sort_rank().cmp(&b.status.sort_rank()))
            .then_with(|| a.symbol.to_ascii_lowercase().cmp(&b.symbol.to_ascii_lowercase()))
    });

    result
}
