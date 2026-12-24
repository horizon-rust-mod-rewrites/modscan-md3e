//! Root Material 3 Expressive GPUI application shell (`TopAppBar` + 3-column Filters | Mod List | Mod Detail + `Snackbar`).

mod add_mod_dialog;
mod app_update_dialog;
mod catalog;
mod detail;
mod mod_list;
mod overview;

use add_mod_dialog::AddModDialogState;
use app_update_dialog::AppUpdateDialogState;

use gpui::{
    App, Context, Entity, FontWeight, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PathPromptOptions, Pixels, Point, Render, ScrollHandle,
    ScrollEvent, SharedString, Styled, UniformListScrollHandle, Window, div, point,
    prelude::*, px,
};
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit_material::color::ColorRole;
use gpui_kit_material::color::themes::{Contrast, ThemeId, ThemeMode};
use gpui_kit_material::icons::Symbol;
use gpui_kit_material::{prelude::*, theme};
use modscan_md3e::custom_mod::clear_user_mods;
use modscan_md3e::export::{export_mod_unknowns_json, export_summary_csv, export_unknowns_json};
use modscan_md3e::manifest::load_manifest_from_path;
use modscan_md3e::model::{
    AUTOSCROLL_DEADZONE_PX, AggregateStats, CatalogStatus, CatalogSummary, CatalogSymbolKey,
    DeduplicatedSymbol, ExistingRewrite, LicenseVerdict, MappingStatus, ModManifestEntry,
    ModScanRecord, ModSide, ModVerdict, ScanCache, SymbolKind, TargetKind,
    collect_deduplicated_symbols, compute_autoscroll_step, load_existing_rewrites,
};
use modscan_md3e::storage::{
    AppPaths, load_scan_cache, merge_manifests, save_scan_cache_atomic, save_user_manifest_atomic,
};
use modscan_md3e::updater::{UpdateProgress, run_update_pipeline};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// Helper to create a Material Symbols `Icon` safely with fallback.
pub fn sym_icon(name: &str) -> Symbol {
    Symbol::named(name)
        .or_else(|| Symbol::named("apps"))
        .expect("fallback material symbol exists")
}

/// Discrete stops for the Unknowns JSON export limit slider (`None` = export all).
pub const EXPORT_LIMIT_STOPS: &[Option<usize>] = &[
    Some(10),
    Some(25),
    Some(50),
    Some(100),
    Some(250),
    Some(500),
    Some(1000),
    None,
];

/// Default slider stop index (`Some(100)` — keeps agent token usage and PR diffs manageable).
pub const DEFAULT_EXPORT_LIMIT_STOP: usize = 3;

pub fn export_limit_for_step(step: f32) -> Option<usize> {
    let idx = (step.round().max(0.0) as usize).min(EXPORT_LIMIT_STOPS.len() - 1);
    EXPORT_LIMIT_STOPS[idx]
}

pub fn format_export_limit_step(step: f32) -> SharedString {
    match export_limit_for_step(step) {
        Some(n) => format!("{n}").into(),
        None => "All".into(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerdictFilter {
    #[default]
    All,
    Easy,
    Partial,
    NeedsAPerson,
    Unsupported,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoaderFilter {
    #[default]
    All,
    Fabric,
    NeoForge,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LicenseFilter {
    #[default]
    All,
    Ok,
    Careful,
    Stop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SideFilter {
    #[default]
    All,
    Client,
    Server,
    Both,
    Either,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Coverage,
    Direct,
    Partial,
    Missing,
    Unknown,
    Side,
    Name,
}

impl SortBy {
    pub fn label(self) -> &'static str {
        match self {
            SortBy::Coverage => "Coverage %",
            SortBy::Direct => "Direct",
            SortBy::Partial => "Partial",
            SortBy::Missing => "Missing",
            SortBy::Unknown => "Unknown",
            SortBy::Side => "Side",
            SortBy::Name => "Name",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ApiStatusFilter {
    #[default]
    All,
    Direct,
    Partial,
    Missing,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppPage {
    #[default]
    Mods,
    Catalog,
}

impl AppPage {
    pub fn id(self) -> &'static str {
        match self {
            AppPage::Mods => "mods",
            AppPage::Catalog => "catalog",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "catalog" => AppPage::Catalog,
            _ => AppPage::Mods,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CatalogStatusFilter {
    #[default]
    All,
    Direct,
    Partial,
    Missing,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CatalogKindFilter {
    #[default]
    All,
    Class,
    Mixin,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CatalogSortBy {
    #[default]
    ModCount,
    Name,
    Status,
}

impl CatalogSortBy {
    pub fn label(self) -> &'static str {
        match self {
            CatalogSortBy::ModCount => "Most used",
            CatalogSortBy::Name => "Name",
            CatalogSortBy::Status => "Status",
        }
    }
}

#[derive(Clone)]
pub struct AutoScrollState {
    pub handle: ScrollHandle,
    pub origin: Point<Pixels>,
    pub cursor: Point<Pixels>,
    pub dragged_while_down: bool,
}

#[derive(Clone, Debug)]
pub struct UpdateBannerState {
    pub label: String,
    pub fraction: Option<f32>,
}

const SNACKBAR_DEFAULT_DURATION: Duration = Duration::from_secs(5);
const SNACKBAR_ACTION_DURATION: Duration = Duration::from_secs(8);

#[derive(Clone, Debug)]
pub struct SnackbarNotice {
    pub message: String,
    pub retry_update: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DetailAccordionState {
    pub unknown_classes: bool,
    pub unknown_mixins: bool,
    pub compat_mixins: bool,
    pub bundled_jars: bool,
}

pub struct ModScanApp {
    pub paths: AppPaths,
    pub manifest: Vec<ModManifestEntry>,
    pub active_target: TargetKind,
    pub dark_mode: bool,
    pub show_filters: bool,

    pub horizon_cache: ScanCache,
    pub sunrise_cache: ScanCache,
    pub existing_rewrites: Vec<ExistingRewrite>,

    pub navigator: Entity<PaneNavigator<String>>,
    pub selected_slug: Option<String>,

    pub mod_search_input: Entity<InputState>,
    pub symbol_search_input: Entity<InputState>,

    pub verdict_filter: VerdictFilter,
    pub loader_filter: LoaderFilter,
    pub license_filter: LicenseFilter,
    pub side_filter: SideFilter,
    pub diff_only: bool,
    pub sort_by: SortBy,
    pub sort_desc: bool,

    pub api_status_filter: ApiStatusFilter,
    pub accordion: DetailAccordionState,

    pub add_dialog: AddModDialogState,
    pub app_update: AppUpdateDialogState,
    pub confirm_delete_all: bool,

    pub updating: Option<UpdateBannerState>,
    pub exporting_unknowns: bool,
    pub export_limit_slider: Entity<SliderState>,
    pub cancel_flag: Option<Arc<AtomicBool>>,
    pub snackbar: Option<SnackbarNotice>,
    pub snackbar_generation: u64,

    pub active_page: AppPage,
    pub catalog_search_input: Entity<InputState>,
    pub catalog_status_filter: CatalogStatusFilter,
    pub catalog_kind_filter: CatalogKindFilter,
    pub catalog_sort_by: CatalogSortBy,
    pub catalog_sort_desc: bool,
    pub catalog_symbols: Vec<DeduplicatedSymbol>,
    pub catalog_summary: CatalogSummary,
    pub catalog_filtered: Vec<usize>,
    pub selected_catalog_key: Option<CatalogSymbolKey>,

    pub filters_scroll: ScrollHandle,
    pub mod_list_scroll: UniformListScrollHandle,
    pub detail_scroll: ScrollHandle,
    pub catalog_list_scroll: UniformListScrollHandle,
    pub catalog_detail_scroll: ScrollHandle,
    pub auto_scroll: Option<AutoScrollState>,

    pub filtered_indices: Vec<usize>,
    pub diff_slugs: HashMap<String, bool>,
}

/// Keeps a loaded scan cache aligned with the current user manifest so removed
/// or legacy example mods never linger, and newly added manifest entries appear immediately.
fn reconcile_cache(cache: &mut ScanCache, manifest: &[ModManifestEntry], target: TargetKind) {
    let manifest_map: HashMap<&str, &ModManifestEntry> =
        manifest.iter().map(|m| (m.slug.as_str(), m)).collect();
    cache
        .mods
        .retain(|m| manifest_map.contains_key(m.manifest.slug.as_str()));

    // Refresh manifest metadata (e.g., side_hint, URLs) on existing cached records
    for rec in &mut cache.mods {
        if let Some(entry) = manifest_map.get(rec.manifest.slug.as_str()) {
            rec.manifest = (*entry).clone();
        }
    }

    let existing: HashSet<String> = cache
        .mods
        .iter()
        .map(|m| m.manifest.slug.clone())
        .collect();
    for entry in manifest {
        if !existing.contains(&entry.slug) {
            cache
                .mods
                .push(ModScanRecord::pending(entry.clone(), target));
        }
    }
}

impl ModScanApp {
    pub fn new(
        paths: AppPaths,
        manifest: Vec<ModManifestEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut horizon_cache = load_scan_cache(&paths.scan_cache_path(TargetKind::Horizon))
            .ok()
            .flatten()
            .unwrap_or_else(|| ScanCache::from_manifest(&manifest, TargetKind::Horizon));
        let mut sunrise_cache = load_scan_cache(&paths.scan_cache_path(TargetKind::Sunrise))
            .ok()
            .flatten()
            .unwrap_or_else(|| ScanCache::from_manifest(&manifest, TargetKind::Sunrise));

        reconcile_cache(&mut horizon_cache, &manifest, TargetKind::Horizon);
        reconcile_cache(&mut sunrise_cache, &manifest, TargetKind::Sunrise);

        let existing_rewrites = load_existing_rewrites(&paths.hopper_ports_dir());

        let navigator = cx.new(|_| PaneNavigator::<String>::list_detail());
        let mod_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search mod name, slug, loader, side, or class...")
        });
        let symbol_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filter symbols in this mod...")
        });
        let catalog_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search deduplicated class, mixin, mapping, member, or mod...")
        });

        // Subscribe to search inputs so typing refreshes filtering live
        cx.subscribe(&mod_search_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.recompute_filtered(cx);
                cx.notify();
            }
        })
        .detach();

        cx.subscribe(&symbol_search_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        cx.subscribe(&catalog_search_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.recompute_catalog_filtered(cx);
                cx.notify();
            }
        })
        .detach();

        let export_limit_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max((EXPORT_LIMIT_STOPS.len() - 1) as f32)
                .step(1.0)
                .default_value(DEFAULT_EXPORT_LIMIT_STOP as f32)
        });
        cx.subscribe(&export_limit_slider, |_, _, event: &SliderEvent, cx| {
            if matches!(event, SliderEvent::Change(_) | SliderEvent::Release(_)) {
                cx.notify();
            }
        })
        .detach();

        let add_dialog = AddModDialogState::new(window, cx);
        let selected_slug = horizon_cache.mods.first().map(|m| m.manifest.slug.clone());

        let mut app = Self {
            paths,
            manifest,
            active_target: TargetKind::Horizon,
            dark_mode: true,
            show_filters: true,
            horizon_cache,
            sunrise_cache,
            existing_rewrites,
            navigator,
            selected_slug,
            mod_search_input,
            symbol_search_input,
            verdict_filter: VerdictFilter::All,
            loader_filter: LoaderFilter::All,
            license_filter: LicenseFilter::All,
            side_filter: SideFilter::All,
            diff_only: false,
            sort_by: SortBy::Coverage,
            sort_desc: true,
            api_status_filter: ApiStatusFilter::All,
            accordion: DetailAccordionState::default(),
            add_dialog,
            app_update: AppUpdateDialogState::default(),
            confirm_delete_all: false,
            updating: None,
            exporting_unknowns: false,
            export_limit_slider,
            cancel_flag: None,
            snackbar: None,
            snackbar_generation: 0,
            active_page: AppPage::Mods,
            catalog_search_input,
            catalog_status_filter: CatalogStatusFilter::All,
            catalog_kind_filter: CatalogKindFilter::All,
            catalog_sort_by: CatalogSortBy::ModCount,
            catalog_sort_desc: true,
            catalog_symbols: Vec::new(),
            catalog_summary: CatalogSummary::default(),
            catalog_filtered: Vec::new(),
            selected_catalog_key: None,
            filters_scroll: ScrollHandle::new(),
            mod_list_scroll: UniformListScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            catalog_list_scroll: UniformListScrollHandle::new(),
            catalog_detail_scroll: ScrollHandle::new(),
            auto_scroll: None,
            filtered_indices: Vec::new(),
            diff_slugs: HashMap::new(),
        };
        app.recompute_diffs();
        app.recompute_filtered(cx);
        app.recompute_catalog(cx);
        app.start_check_app_updates(false, cx);
        app
    }

    pub fn active_cache(&self) -> &ScanCache {
        match self.active_target {
            TargetKind::Horizon => &self.horizon_cache,
            TargetKind::Sunrise => &self.sunrise_cache,
        }
    }

    pub fn other_cache(&self) -> &ScanCache {
        match self.active_target {
            TargetKind::Horizon => &self.sunrise_cache,
            TargetKind::Sunrise => &self.horizon_cache,
        }
    }

    pub fn active_stats(&self) -> AggregateStats {
        AggregateStats::compute(&self.active_cache().mods)
    }

    pub fn selected_record(&self) -> Option<&ModScanRecord> {
        let slug = self.selected_slug.as_deref()?;
        self.active_cache()
            .mods
            .iter()
            .find(|m| m.manifest.slug == slug)
    }

    pub fn other_target_record(&self, slug: &str) -> Option<&ModScanRecord> {
        self.other_cache()
            .mods
            .iter()
            .find(|m| m.manifest.slug == slug)
    }

    pub fn recompute_diffs(&mut self) {
        let sunrise_map: HashMap<&str, &ModScanRecord> = self
            .sunrise_cache
            .mods
            .iter()
            .map(|m| (m.manifest.slug.as_str(), m))
            .collect();
        self.diff_slugs.clear();
        for h in &self.horizon_cache.mods {
            let differs = sunrise_map
                .get(h.manifest.slug.as_str())
                .is_some_and(|s| h.differs_from(s));
            self.diff_slugs.insert(h.manifest.slug.clone(), differs);
        }
    }

    pub fn recompute_filtered(&mut self, cx: &App) {
        let query = self
            .mod_search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let mods = &self.active_cache().mods;

        let mut indices: Vec<usize> = mods
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                let verdict_ok = match self.verdict_filter {
                    VerdictFilter::All => true,
                    VerdictFilter::Easy => m.verdict == ModVerdict::Easy,
                    VerdictFilter::Partial => m.verdict == ModVerdict::Partial,
                    VerdictFilter::NeedsAPerson => m.verdict == ModVerdict::NeedsAPerson,
                    VerdictFilter::Unsupported => {
                        matches!(m.verdict, ModVerdict::Unsupported | ModVerdict::CantPort)
                    }
                };
                if !verdict_ok {
                    return false;
                }

                let loader_ok = match self.loader_filter {
                    LoaderFilter::All => true,
                    LoaderFilter::Fabric => m.loader.eq_ignore_ascii_case("fabric"),
                    LoaderFilter::NeoForge => m.loader.eq_ignore_ascii_case("neoforge"),
                };
                if !loader_ok {
                    return false;
                }

                let license_ok = match self.license_filter {
                    LicenseFilter::All => true,
                    LicenseFilter::Ok => m.license.verdict == LicenseVerdict::Ok,
                    LicenseFilter::Careful => m.license.verdict == LicenseVerdict::Careful,
                    LicenseFilter::Stop => m.license.verdict == LicenseVerdict::Stop,
                };
                if !license_ok {
                    return false;
                }

                let side_ok = match self.side_filter {
                    SideFilter::All => true,
                    SideFilter::Client => m.side() == ModSide::Client,
                    SideFilter::Server => m.side() == ModSide::Server,
                    SideFilter::Both => m.side() == ModSide::Both,
                    SideFilter::Either => m.side() == ModSide::Either,
                };
                if !side_ok {
                    return false;
                }

                if self.diff_only
                    && !self
                        .diff_slugs
                        .get(&m.manifest.slug)
                        .copied()
                        .unwrap_or(false)
                {
                    return false;
                }

                if query.is_empty() {
                    return true;
                }

                m.name.to_ascii_lowercase().contains(&query)
                    || m.manifest.slug.to_ascii_lowercase().contains(&query)
                    || m.mod_id.to_ascii_lowercase().contains(&query)
                    || m.loader.to_ascii_lowercase().contains(&query)
                    || m.side().label().to_ascii_lowercase().contains(&query)
                    || m.mapped.iter().any(|api| {
                        api.fabric_class.to_ascii_lowercase().contains(&query)
                            || api
                                .fabric_member
                                .as_deref()
                                .is_some_and(|mem| mem.to_ascii_lowercase().contains(&query))
                            || api.shown.to_ascii_lowercase().contains(&query)
                    })
                    || m.unknown
                        .iter()
                        .any(|u| u.class.to_ascii_lowercase().contains(&query))
            })
            .map(|(i, _)| i)
            .collect();

        indices.sort_by(|&a_idx, &b_idx| {
            let a = &mods[a_idx];
            let b = &mods[b_idx];
            let ord = match self.sort_by {
                SortBy::Coverage => a
                    .coverage_pct()
                    .total_cmp(&b.coverage_pct())
                    .then_with(|| a.direct_count().cmp(&b.direct_count())),
                SortBy::Direct => a.direct_count().cmp(&b.direct_count()),
                SortBy::Partial => a.partial_count().cmp(&b.partial_count()),
                SortBy::Missing => a.missing_count().cmp(&b.missing_count()),
                SortBy::Unknown => a.unknown_total().cmp(&b.unknown_total()),
                SortBy::Side => a
                    .side()
                    .sort_rank()
                    .cmp(&b.side().sort_rank())
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
                SortBy::Name => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
            };
            if self.sort_desc { ord.reverse() } else { ord }
        });

        self.filtered_indices = indices;
    }

    pub fn set_target(&mut self, target: TargetKind, cx: &mut Context<Self>) {
        if self.active_target != target {
            self.active_target = target;
            self.recompute_filtered(cx);
            self.recompute_catalog(cx);
            cx.notify();
        }
    }

    pub fn set_page(&mut self, page: AppPage, cx: &mut Context<Self>) {
        if self.active_page != page {
            self.stop_autoscroll();
            self.active_page = page;
            if page == AppPage::Catalog {
                self.recompute_catalog(cx);
            }
            cx.notify();
        }
    }

    pub fn open_mod_from_catalog(&mut self, slug: String, cx: &mut Context<Self>) {
        self.stop_autoscroll();
        self.active_page = AppPage::Mods;
        self.select_mod(slug, cx);
    }

    pub fn recompute_catalog(&mut self, cx: &App) {
        self.catalog_symbols = collect_deduplicated_symbols(&self.active_cache().mods);
        self.catalog_summary = CatalogSummary::compute(&self.catalog_symbols);
        self.recompute_catalog_filtered(cx);
    }

    pub fn recompute_catalog_filtered(&mut self, cx: &App) {
        let query = self
            .catalog_search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();

        let mut indices: Vec<usize> = self
            .catalog_symbols
            .iter()
            .enumerate()
            .filter(|(_, sym)| {
                let status_ok = match self.catalog_status_filter {
                    CatalogStatusFilter::All => true,
                    CatalogStatusFilter::Direct => sym.status == CatalogStatus::Direct,
                    CatalogStatusFilter::Partial => sym.status == CatalogStatus::Partial,
                    CatalogStatusFilter::Missing => sym.status == CatalogStatus::Missing,
                    CatalogStatusFilter::Unknown => sym.status == CatalogStatus::Unknown,
                };
                if !status_ok {
                    return false;
                }

                let kind_ok = match self.catalog_kind_filter {
                    CatalogKindFilter::All => true,
                    CatalogKindFilter::Class => sym.kind == SymbolKind::Class,
                    CatalogKindFilter::Mixin => sym.kind == SymbolKind::Mixin,
                };
                if !kind_ok {
                    return false;
                }

                if query.is_empty() {
                    return true;
                }

                sym.symbol.to_ascii_lowercase().contains(&query)
                    || sym.shown.to_ascii_lowercase().contains(&query)
                    || sym.notes.to_ascii_lowercase().contains(&query)
                    || sym
                        .members
                        .iter()
                        .any(|m| m.to_ascii_lowercase().contains(&query))
                    || sym.mods.iter().any(|(slug, name)| {
                        slug.to_ascii_lowercase().contains(&query)
                            || name.to_ascii_lowercase().contains(&query)
                    })
            })
            .map(|(i, _)| i)
            .collect();

        indices.sort_by(|&a_idx, &b_idx| {
            let a = &self.catalog_symbols[a_idx];
            let b = &self.catalog_symbols[b_idx];
            let ord = match self.catalog_sort_by {
                CatalogSortBy::ModCount => a
                    .mods
                    .len()
                    .cmp(&b.mods.len())
                    .then_with(|| b.symbol.to_ascii_lowercase().cmp(&a.symbol.to_ascii_lowercase())),
                CatalogSortBy::Name => a
                    .symbol
                    .to_ascii_lowercase()
                    .cmp(&b.symbol.to_ascii_lowercase()),
                CatalogSortBy::Status => a
                    .status
                    .sort_rank()
                    .cmp(&b.status.sort_rank())
                    .then_with(|| a.symbol.to_ascii_lowercase().cmp(&b.symbol.to_ascii_lowercase())),
            };
            if self.catalog_sort_desc {
                ord.reverse()
            } else {
                ord
            }
        });

        self.catalog_filtered = indices;
    }

    /// Start middle-button auto-scroll on `handle` at `origin`, or cancel if already active.
    pub fn start_or_toggle_autoscroll(
        &mut self,
        handle: ScrollHandle,
        origin: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.auto_scroll.is_some() {
            self.auto_scroll = None;
            cx.notify();
            return;
        }
        self.auto_scroll = Some(AutoScrollState {
            handle,
            origin,
            cursor: origin,
            dragged_while_down: false,
        });
        cx.notify();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;

                let keep_going = this
                    .update(cx, |app, cx| {
                        let Some(state) = &app.auto_scroll else {
                            return false;
                        };
                        let dx_px: f32 = (state.cursor.x - state.origin.x).into();
                        let dy_px: f32 = (state.cursor.y - state.origin.y).into();
                        let step_x = compute_autoscroll_step(dx_px);
                        let step_y = compute_autoscroll_step(dy_px);
                        if step_x != 0.0 || step_y != 0.0 {
                            let cur = state.handle.offset();
                            let max = state.handle.max_offset();
                            let new_x = if max.x > px(0.0) {
                                (cur.x - px(step_x)).clamp(-max.x, px(0.0))
                            } else {
                                cur.x
                            };
                            let new_y = if max.y > px(0.0) {
                                (cur.y - px(step_y)).clamp(-max.y, px(0.0))
                            } else {
                                cur.y
                            };
                            let next = point(new_x, new_y);
                            if next != cur {
                                state.handle.set_offset(next);
                                cx.notify();
                            }
                        }
                        true
                    })
                    .unwrap_or(false);

                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn stop_autoscroll(&mut self) {
        self.auto_scroll = None;
    }

    fn render_autoscroll_indicator(&self) -> Option<impl IntoElement> {
        let state = self.auto_scroll.as_ref()?;
        let size = px(28.0);
        let half = px(14.0);
        Some(
            div()
                .absolute()
                .left(state.origin.x - half)
                .top(state.origin.y - half)
                .w(size)
                .h(size)
                .rounded_full()
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .border_2()
                .border_color(color(ColorRole::PRIMARY))
                .shadow_md()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(rem(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(ColorRole::PRIMARY))
                        .child("⇅"),
                ),
        )
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.dark_mode = !self.dark_mode;
        let mode = if self.dark_mode {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        let scheme = ThemeId::Ocean.scheme(mode, Contrast::Standard);
        theme::init_component_theme(scheme, 1.0, cx);
        cx.notify();
    }

    pub fn select_mod(&mut self, slug: String, cx: &mut Context<Self>) {
        self.selected_slug = Some(slug.clone());
        self.api_status_filter = ApiStatusFilter::All;
        self.accordion = DetailAccordionState::default();
        self.navigator.update(cx, |nav, cx| {
            nav.navigate_to(PaneRole::Primary, Some(slug));
            cx.notify();
        });
        cx.notify();
    }

    /// Delete a single mod from the ledger, scan caches, and `user-manifest.json`.
    pub fn delete_mod(&mut self, slug: &str, cx: &mut Context<Self>) {
        if self.updating.is_some() {
            return;
        }
        let mod_name = self
            .active_cache()
            .mods
            .iter()
            .find(|m| m.manifest.slug == slug)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| slug.to_string());

        // Pick a fallback selection from the currently visible filtered list before removing
        let next_selected = if self.selected_slug.as_deref() == Some(slug) {
            let mods = &self.active_cache().mods;
            let pos = self
                .filtered_indices
                .iter()
                .position(|&idx| mods.get(idx).is_some_and(|m| m.manifest.slug == slug));
            pos.and_then(|i| {
                self.filtered_indices
                    .get(i + 1)
                    .or_else(|| i.checked_sub(1).and_then(|prev| self.filtered_indices.get(prev)))
                    .and_then(|&idx| mods.get(idx))
                    .map(|m| m.manifest.slug.clone())
            })
        } else {
            self.selected_slug.clone()
        };

        let before = self.manifest.len();
        self.manifest.retain(|m| m.slug != slug);
        if self.manifest.len() == before {
            return;
        }

        if let Err(err) = save_user_manifest_atomic(&self.paths.user_manifest_path(), &self.manifest) {
            self.show_snackbar(
                format!("Failed to save manifest after deleting {mod_name}: {err:#}"),
                false,
                cx,
            );
            return;
        }

        reconcile_cache(&mut self.horizon_cache, &self.manifest, TargetKind::Horizon);
        reconcile_cache(&mut self.sunrise_cache, &self.manifest, TargetKind::Sunrise);
        let _ = save_scan_cache_atomic(
            &self.paths.scan_cache_path(TargetKind::Horizon),
            &self.horizon_cache,
        );
        let _ = save_scan_cache_atomic(
            &self.paths.scan_cache_path(TargetKind::Sunrise),
            &self.sunrise_cache,
        );

        self.selected_slug = next_selected.or_else(|| {
            self.active_cache()
                .mods
                .first()
                .map(|m| m.manifest.slug.clone())
        });
        self.api_status_filter = ApiStatusFilter::All;
        self.accordion = DetailAccordionState::default();
        self.recompute_diffs();
        self.recompute_filtered(cx);
        self.recompute_catalog(cx);
        self.show_snackbar(format!("Removed {mod_name}."), false, cx);
    }

    pub fn request_delete_all(&mut self, cx: &mut Context<Self>) {
        if self.updating.is_some() || self.manifest.is_empty() {
            return;
        }
        self.confirm_delete_all = true;
        cx.notify();
    }

    pub fn cancel_delete_all(&mut self, cx: &mut Context<Self>) {
        self.confirm_delete_all = false;
        cx.notify();
    }

    /// Delete every mod from the ledger, scan caches, and `user-manifest.json`.
    pub fn confirm_and_delete_all(&mut self, cx: &mut Context<Self>) {
        self.confirm_delete_all = false;
        if self.updating.is_some() {
            cx.notify();
            return;
        }
        let removed = self.manifest.len();
        if removed == 0 {
            cx.notify();
            return;
        }

        if let Err(err) = clear_user_mods(&self.paths) {
            self.show_snackbar(format!("Failed to clear mods: {err:#}"), false, cx);
            return;
        }

        self.manifest.clear();
        self.horizon_cache.mods.clear();
        self.sunrise_cache.mods.clear();
        let _ = save_scan_cache_atomic(
            &self.paths.scan_cache_path(TargetKind::Horizon),
            &self.horizon_cache,
        );
        let _ = save_scan_cache_atomic(
            &self.paths.scan_cache_path(TargetKind::Sunrise),
            &self.sunrise_cache,
        );

        self.selected_slug = None;
        self.filtered_indices.clear();
        self.diff_slugs.clear();
        self.selected_catalog_key = None;
        self.recompute_catalog(cx);
        self.api_status_filter = ApiStatusFilter::All;
        self.accordion = DetailAccordionState::default();
        self.show_snackbar(
            format!(
                "Removed all {removed} {}.",
                if removed == 1 { "mod" } else { "mods" }
            ),
            false,
            cx,
        );
    }

    fn render_delete_all_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.manifest.len();
        let dismiss_view = cx.entity();
        MaterialDialog::new("delete-all-mods-dialog")
            .modal(self.confirm_delete_all)
            .size(DialogSize::Small)
            .icon(sym_icon("delete_sweep"))
            .headline("Delete all mods?")
            .supporting_text(format!(
                "This will remove all {count} {} from your list and clear their scan results. You can add or import them again anytime.",
                if count == 1 { "mod" } else { "mods" }
            ))
            .action(
                material_button("delete-all-cancel", ButtonVariant::Text)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cancel_delete_all(cx);
                    }))
                    .child("Cancel"),
            )
            .action(
                material_button("delete-all-confirm", ButtonVariant::Filled)
                    .icon(sym_icon("delete_forever"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_and_delete_all(cx);
                    }))
                    .child("Delete all"),
            )
            .on_dismiss(move |_, cx| {
                dismiss_view.update(cx, |this, cx| {
                    this.cancel_delete_all(cx);
                });
            })
    }

    /// Open a native file picker to upload/import a `.csv` or `.json` manifest file.
    pub fn browse_and_import_manifest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select a CSV or JSON mod list / audit file to import".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = cx.update(|_, cx| {
                    let _ = this.update(cx, |app, cx| {
                        if let Err(err) = app.import_manifest_file(&path, cx) {
                            app.show_snackbar(format!("Import failed: {err:#}"), false, cx);
                        }
                    });
                });
            }
        })
        .detach();
    }

    /// Import entries from a CSV or JSON manifest file, persist them, and start scanning.
    pub fn import_manifest_file(
        &mut self,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<usize> {
        let imported = load_manifest_from_path(path)?;
        if imported.is_empty() {
            anyhow::bail!("No mod entries found in {}", path.display());
        }
        let imported_count = imported.len();
        let first_slug = imported.first().map(|m| m.slug.clone());

        self.manifest = merge_manifests(self.manifest.clone(), imported);
        save_user_manifest_atomic(&self.paths.user_manifest_path(), &self.manifest)?;

        reconcile_cache(&mut self.horizon_cache, &self.manifest, TargetKind::Horizon);
        reconcile_cache(&mut self.sunrise_cache, &self.manifest, TargetKind::Sunrise);

        let _ = save_scan_cache_atomic(
            &self.paths.scan_cache_path(TargetKind::Horizon),
            &self.horizon_cache,
        );
        let _ = save_scan_cache_atomic(
            &self.paths.scan_cache_path(TargetKind::Sunrise),
            &self.sunrise_cache,
        );

        if self.selected_slug.is_none() {
            self.selected_slug = first_slug;
        }
        self.recompute_diffs();
        self.recompute_filtered(cx);
        self.recompute_catalog(cx);

        let file_label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("manifest");
        self.show_snackbar(
            format!(
                "Imported {imported_count} mods from {file_label} — starting Hopper scan..."
            ),
            false,
            cx,
        );

        if self.updating.is_none() {
            self.start_update_hopper(cx);
        }
        Ok(imported_count)
    }

    pub fn start_update_hopper(&mut self, cx: &mut Context<Self>) {
        if self.updating.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flag = Some(cancel.clone());
        self.updating = Some(UpdateBannerState {
            label: "Starting Hopper update...".into(),
            fraction: None,
        });
        self.dismiss_snackbar(cx);

        let (tx, rx) = mpsc::channel::<UpdateProgress>();
        let paths = self.paths.clone();
        let manifest = self.manifest.clone();
        let prev_h = Some(self.horizon_cache.clone());
        let prev_s = Some(self.sunrise_cache.clone());

        std::thread::spawn(move || {
            run_update_pipeline(paths, manifest, prev_h, prev_s, cancel, tx);
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;

                let mut drained = Vec::new();
                while let Ok(msg) = rx.try_recv() {
                    drained.push(msg);
                }

                let mut finished = false;
                if !drained.is_empty() {
                    let _ = this.update(cx, |app, cx| {
                        for msg in drained {
                            match msg {
                                UpdateProgress::Stage { label, fraction } => {
                                    app.updating = Some(UpdateBannerState { label, fraction });
                                }
                                UpdateProgress::Downloading {
                                    done,
                                    total,
                                    current_mod,
                                } => {
                                    let frac = if total > 0 {
                                        Some((done as f32 / total as f32) * 0.45)
                                    } else {
                                        None
                                    };
                                    app.updating = Some(UpdateBannerState {
                                        label: format!(
                                            "Downloading JARs ({done}/{total}): {current_mod}"
                                        ),
                                        fraction: frac,
                                    });
                                }
                                UpdateProgress::Scanning {
                                    done,
                                    total,
                                    current_mod,
                                } => {
                                    let frac = if total > 0 {
                                        Some(0.45 + (done as f32 / total as f32) * 0.52)
                                    } else {
                                        None
                                    };
                                    app.updating = Some(UpdateBannerState {
                                        label: format!(
                                            "Scanning Horizon & Sunrise ({done}/{total}): {current_mod}"
                                        ),
                                        fraction: frac,
                                    });
                                }
                                UpdateProgress::Completed {
                                    horizon,
                                    sunrise,
                                    diff,
                                } => {
                                    app.horizon_cache = *horizon;
                                    app.sunrise_cache = *sunrise;
                                    app.existing_rewrites =
                                        load_existing_rewrites(&app.paths.hopper_ports_dir());
                                    app.updating = None;
                                    app.cancel_flag = None;
                                    app.recompute_diffs();
                                    app.recompute_filtered(cx);
                                    app.recompute_catalog(cx);
                                    app.show_snackbar(
                                        format!(
                                            "Hopper updated to {} ({} mappings) — {} Horizon / {} Sunrise mods changed",
                                            diff.commit_sha,
                                            diff.total_mappings,
                                            diff.horizon_changed,
                                            diff.sunrise_changed
                                        ),
                                        false,
                                        cx,
                                    );
                                    finished = true;
                                }
                                UpdateProgress::Cancelled => {
                                    app.updating = None;
                                    app.cancel_flag = None;
                                    app.show_snackbar(
                                        "Hopper update cancelled. Cached data preserved.",
                                        true,
                                        cx,
                                    );
                                    finished = true;
                                }
                                UpdateProgress::Failed(err) => {
                                    app.updating = None;
                                    app.cancel_flag = None;
                                    app.show_snackbar(
                                        format!("Update failed (cached data intact): {err}"),
                                        true,
                                        cx,
                                    );
                                    finished = true;
                                }
                            }
                        }
                        cx.notify();
                    });
                }

                if finished {
                    break;
                }
            }
        })
        .detach();

        cx.notify();
    }

    pub fn cancel_update(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = &self.cancel_flag {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(banner) = &mut self.updating {
            banner.label = "Cancelling update...".into();
        }
        cx.notify();
    }

    pub fn export_current_csv(&mut self, cx: &mut Context<Self>) {
        let target = self.active_target;
        let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let out_path = self
            .paths
            .exports_dir()
            .join(format!("modscan-{}-{ts}.csv", target.id()));
        match export_summary_csv(&out_path, target, &self.active_cache().mods) {
            Ok(count) => {
                self.show_snackbar(
                    format!(
                        "Exported {count} {} mods to {}",
                        target.label(),
                        out_path.display()
                    ),
                    false,
                    cx,
                );
            }
            Err(err) => {
                self.show_snackbar(format!("CSV export failed: {err:#}"), false, cx);
            }
        }
    }

    pub fn show_snackbar(
        &mut self,
        message: impl Into<String>,
        retry_update: bool,
        cx: &mut Context<Self>,
    ) {
        let duration = if retry_update {
            SNACKBAR_ACTION_DURATION
        } else {
            SNACKBAR_DEFAULT_DURATION
        };
        self.show_snackbar_with_duration(message, retry_update, Some(duration), cx);
    }

    pub fn show_snackbar_with_duration(
        &mut self,
        message: impl Into<String>,
        retry_update: bool,
        duration: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        self.snackbar_generation = self.snackbar_generation.wrapping_add(1);
        let generation = self.snackbar_generation;
        self.snackbar = Some(SnackbarNotice {
            message: message.into(),
            retry_update,
        });
        cx.notify();

        if let Some(delay) = duration {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |app, cx| {
                    if app.snackbar_generation == generation {
                        app.snackbar = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub fn dismiss_snackbar(&mut self, cx: &mut Context<Self>) {
        self.snackbar_generation = self.snackbar_generation.wrapping_add(1);
        self.snackbar = None;
        cx.notify();
    }

    /// Open a native Save File dialog and export a deduplicated symbol-centric JSON report of
    /// all unknown classes and unknown mixins across all scanned mods, enriched with bytecode
    /// reference context from locally cached JARs via `hopper_core::classfile`.
    pub fn selected_export_limit(&self, cx: &Context<Self>) -> Option<usize> {
        export_limit_for_step(self.export_limit_slider.read(cx).value().end())
    }

    pub fn browse_and_export_unknowns_json(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.exporting_unknowns {
            return;
        }
        let max_symbols = self.selected_export_limit(cx);
        let default_dir = self.paths.exports_dir();
        let _ = std::fs::create_dir_all(&default_dir);
        let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let scope_tag = match max_symbols {
            Some(n) => format!("top{n}"),
            None => "all".to_string(),
        };
        let suggested = format!("hopper-unknowns-{scope_tag}-{ts}.json");

        let picked = cx.prompt_for_new_path(&default_dir, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(out_path))) = picked.await else {
                return;
            };

            let maybe_inputs = cx
                .update(|_, cx| {
                    this.update(cx, |app, cx| {
                        app.exporting_unknowns = true;
                        let limit_note = match max_symbols {
                            Some(n) => format!("top {n} unknowns"),
                            None => "all unknowns".to_string(),
                        };
                        app.show_snackbar_with_duration(
                            format!("Inspecting cached JARs and exporting {limit_note} JSON..."),
                            false,
                            None,
                            cx,
                        );
                        (app.active_cache().clone(), app.paths.clone())
                    })
                    .ok()
                })
                .ok()
                .flatten();

            let Some((cache, paths)) = maybe_inputs else {
                return;
            };

            let path_for_task = out_path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    export_unknowns_json(&path_for_task, &cache, &paths, max_symbols)
                })
                .await;

            let _ = cx.update(|_, cx| {
                let _ = this.update(cx, |app, cx| {
                    app.exporting_unknowns = false;
                    let msg = match result {
                        Ok(summary) => {
                            let scope = if summary.total_unknown_symbols
                                < summary.total_unknown_symbols_available
                            {
                                format!(
                                    "{}/{}",
                                    summary.total_unknown_symbols,
                                    summary.total_unknown_symbols_available
                                )
                            } else {
                                summary.total_unknown_symbols.to_string()
                            };
                            format!(
                                "Exported {} unknowns ({} classes, {} mixins; {}/{} JARs inspected) to {}",
                                scope,
                                summary.unknown_classes,
                                summary.unknown_mixins,
                                summary.jars_inspected,
                                summary.scanned_mods_with_unknowns,
                                out_path.display()
                            )
                        }
                        Err(err) => format!("Unknowns JSON export failed: {err:#}"),
                    };
                    app.show_snackbar(msg, false, cx);
                });
            });
        })
        .detach();
    }

    /// Open a native Save File dialog and export the unknowns JSON report for a single mod,
    /// enriched with bytecode reference context from its cached JAR.
    pub fn browse_and_export_mod_unknowns_json(
        &mut self,
        slug: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.exporting_unknowns {
            return;
        }
        let Some(record) = self
            .active_cache()
            .mods
            .iter()
            .find(|m| m.manifest.slug == slug || m.mod_id == slug)
            .cloned()
        else {
            return;
        };

        let mod_name = if record.name.is_empty() {
            slug.to_string()
        } else {
            record.name.clone()
        };
        if record.unknown_total() == 0 {
            self.show_snackbar(
                format!("No unknown classes or mixins to export for {mod_name}."),
                false,
                cx,
            );
            return;
        }

        let default_dir = self.paths.exports_dir();
        let _ = std::fs::create_dir_all(&default_dir);
        let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let safe_slug: String = slug
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let safe_slug = if safe_slug.trim_matches('-').is_empty() {
            "mod".to_string()
        } else {
            safe_slug
        };
        let suggested = format!("hopper-unknowns-{safe_slug}-{ts}.json");

        let picked = cx.prompt_for_new_path(&default_dir, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(out_path))) = picked.await else {
                return;
            };

            let maybe_inputs = cx
                .update(|_, cx| {
                    this.update(cx, |app, cx| {
                        app.exporting_unknowns = true;
                        app.show_snackbar_with_duration(
                            format!(
                                "Inspecting cached JAR and exporting unknowns JSON for {mod_name}..."
                            ),
                            false,
                            None,
                            cx,
                        );
                        (app.active_cache().clone(), app.paths.clone())
                    })
                    .ok()
                })
                .ok()
                .flatten();

            let Some((cache, paths)) = maybe_inputs else {
                return;
            };

            let path_for_task = out_path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    export_mod_unknowns_json(&path_for_task, &cache, &record, &paths)
                })
                .await;

            let _ = cx.update(|_, cx| {
                let _ = this.update(cx, |app, cx| {
                    app.exporting_unknowns = false;
                    let msg = match result {
                        Ok(summary) => format!(
                            "Exported {} unknowns for {} ({} classes, {} mixins; JAR {}) to {}",
                            summary.total_unknown_symbols,
                            mod_name,
                            summary.unknown_classes,
                            summary.unknown_mixins,
                            if summary.jars_inspected > 0 {
                                "inspected"
                            } else {
                                "not cached"
                            },
                            out_path.display()
                        ),
                        Err(err) => {
                            format!("Unknowns JSON export for {mod_name} failed: {err:#}")
                        }
                    };
                    app.show_snackbar(msg, false, cx);
                });
            });
        })
        .detach();
    }

    fn render_top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let cache = self.active_cache();
        let commit_badge = format!(
            "Hopper {} ({})",
            cache.hopper_commit, cache.hopper_commit_date
        );
        let is_updating = self.updating.is_some();

        let selected_differs = self
            .selected_slug
            .as_deref()
            .and_then(|s| self.diff_slugs.get(s).copied())
            .unwrap_or(false);

        let filters_toggle_btn = IconButton::new(
            "toggle-filters-btn",
            sym_icon("filter_list"),
            "Toggle Overview & Filters sidebar",
        )
        .variant(if self.show_filters {
            IconButtonVariant::Tonal
        } else {
            IconButtonVariant::Standard
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.show_filters = !this.show_filters;
            cx.notify();
        }));

        let page_switch = ConnectedButtonGroup::new("page-segmented", "Page")
            .segmented()
            .options([("mods", "Mods"), ("catalog", "APIs & Mixins")])
            .selected(self.active_page.id())
            .on_change(cx.listener(|this, val: &SharedString, _, cx| {
                this.set_page(AppPage::from_id(val.as_ref()), cx);
            }));

        let target_switch = ConnectedButtonGroup::new("target-segmented", "Target engine")
            .segmented()
            .options([("horizon", "Horizon"), ("sunrise", "Sunrise")])
            .selected(self.active_target.id())
            .on_change(cx.listener(|this, val: &SharedString, _, cx| {
                this.set_target(TargetKind::from_id(val.as_ref()), cx);
            }));

        let add_mod_btn = material_button("add-mod-btn", ButtonVariant::Filled)
            .icon(sym_icon("add"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_add_mod_dialog(cx);
            }))
            .child("Add Mod");

        let update_btn = material_button("update-hopper-btn", ButtonVariant::Tonal)
            .icon(sym_icon("sync"))
            .disabled(is_updating)
            .on_click(cx.listener(|this, _, _, cx| {
                this.start_update_hopper(cx);
            }))
            .child(if is_updating {
                "Updating..."
            } else {
                "Update Hopper"
            });

        let import_btn = IconButton::new(
            "import-manifest-btn",
            sym_icon("upload_file"),
            "Import CSV/JSON manifest",
        )
        .variant(IconButtonVariant::Standard)
        .on_click(cx.listener(|this, _, window, cx| {
            this.browse_and_import_manifest(window, cx);
        }));

        let export_btn = IconButton::new("export-csv-btn", sym_icon("download"), "Export CSV")
            .variant(IconButtonVariant::Standard)
            .on_click(cx.listener(|this, _, _, cx| {
                this.export_current_csv(cx);
            }));

        let app_update_btn = if self.app_update.is_installed() {
            material_button("restart-app-update-btn", ButtonVariant::Filled)
                .icon(sym_icon("restart_alt"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_app_update_dialog(cx);
                }))
                .child("Restart")
                .into_any_element()
        } else if self.app_update.has_update_available() {
            material_button("app-update-available-btn", ButtonVariant::Tonal)
                .icon(sym_icon("upgrade"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_app_update_dialog(cx);
                }))
                .child("Update App")
                .into_any_element()
        } else {
            IconButton::new(
                "check-app-update-btn",
                sym_icon("system_update_alt"),
                "Check for ModScan app updates (GitHub Actions)",
            )
            .variant(IconButtonVariant::Standard)
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_app_update_dialog(cx);
            }))
            .into_any_element()
        };

        let theme_icon = if self.dark_mode {
            "light_mode"
        } else {
            "dark_mode"
        };
        let theme_btn = IconButton::new(
            "toggle-theme-btn",
            sym_icon(theme_icon),
            "Toggle Light/Dark theme",
        )
        .variant(IconButtonVariant::Standard)
        .on_click(cx.listener(|this, _, _, cx| {
            this.toggle_theme(cx);
        }));

        let title_row = div()
            .flex()
            .items_center()
            .gap(rem(10.0))
            .when(self.active_page == AppPage::Mods, |el| {
                el.child(filters_toggle_btn)
            })
            .child(
                div()
                    .text_size(rem(18.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("ModScan"),
            )
            .child(
                div()
                    .px(rem(10.0))
                    .py(rem(3.0))
                    .rounded_full()
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                    .text_size(rem(11.5))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(commit_badge),
            )
            .when(selected_differs, |el| {
                el.child(
                    div()
                        .px(rem(8.0))
                        .py(rem(2.0))
                        .rounded_full()
                        .bg(color(ColorRole::TERTIARY_CONTAINER))
                        .text_size(rem(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(ColorRole::ON_TERTIARY_CONTAINER))
                        .child("Selected mod differs across targets"),
                )
            });

        TopAppBar::new("modscan-top-bar", TopAppBarVariant::Small)
            .container(ColorRole::SURFACE_CONTAINER)
            .title_content(title_row)
            .action(page_switch)
            .action(target_switch)
            .action(add_mod_btn)
            .action(update_btn)
            .action(import_btn)
            .action(export_btn)
            .action(app_update_btn)
            .action(theme_btn)
    }

    fn render_update_progress_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if let Some(banner) = &self.updating {
            let progress_el = match banner.fraction {
                Some(frac) => progress("update-linear-progress", frac, window, cx),
                None => indeterminate_progress("update-indeterminate-progress", cx),
            };
            div()
                .w_full()
                .flex()
                .flex_col()
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .child(progress_el)
                .child(
                    div()
                        .px(rem(16.0))
                        .py(rem(6.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(rem(12.0))
                        .child(
                            div()
                                .text_size(rem(12.0))
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(banner.label.clone()),
                        )
                        .child(
                            material_button("cancel-update-btn", ButtonVariant::Text)
                                .button_size(ButtonSize::ExtraSmall)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel_update(cx);
                                }))
                                .child("Cancel"),
                        ),
                )
        } else {
            div()
        }
    }
}

impl Render for ModScanApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let total_mods = self.active_cache().mods.len();
        let shown_mods = self.filtered_indices.len();

        // Column 1: Dedicated Overview & Filters sidebar (collapsible)
        let filters_scroll = self.filters_scroll.clone();
        let filters_sidebar = if self.show_filters {
            Some(
                div()
                    .id("filters-sidebar-scroll")
                    .w(px(300.0))
                    .h_full()
                    .flex_shrink_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.filters_scroll)
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.start_or_toggle_autoscroll(
                                filters_scroll.clone(),
                                event.position,
                                cx,
                            );
                        }),
                    )
                    .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                    .border_r_1()
                    .border_color(color(ColorRole::OUTLINE_VARIANT))
                    .child(self.render_overview_and_filters(cx)),
            )
        } else {
            None
        };

        // Column 2: Dedicated full-height Mod List column
        let is_updating = self.updating.is_some();
        let mod_list_header = div()
            .px(rem(12.0))
            .py(rem(8.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
            .flex()
            .items_center()
            .justify_between()
            .gap(rem(8.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(1.0))
                    .child(
                        div()
                            .text_size(rem(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(format!("Mods ({shown_mods} of {total_mods})")),
                    )
                    .child(
                        div()
                            .text_size(rem(10.5))
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!(
                                "Sorted by {} {}",
                                self.sort_by.label(),
                                if self.sort_desc { "↓" } else { "↑" }
                            )),
                    ),
            )
            .when(total_mods > 0, |el| {
                el.child(
                    material_button("delete-all-mods-btn", ButtonVariant::Text)
                        .button_size(ButtonSize::ExtraSmall)
                        .icon(sym_icon("delete_sweep"))
                        .disabled(is_updating)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.request_delete_all(cx);
                        }))
                        .child("Delete all"),
                )
            });

        let list_pane = div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE))
            .child(mod_list_header)
            .child(MaterialDivider::new("mod-list-header-divider"))
            .child(self.render_virtualized_mod_list(cx));

        // Column 3: Full-height Mod Detail pane
        let detail_pane = self.render_detail_pane(window, cx);

        let scaffold = PaneScaffold::list_detail("modscan-list-detail", &self.navigator)
            .preferred_width(PaneRole::Secondary, 400.0)
            .drag_handle("Resize mod list and detail panes")
            .pane(PaneRole::Secondary, "Mod compatibility list", list_pane)
            .pane(PaneRole::Primary, "Mod API detail", detail_pane);

        let main_workspace = match self.active_page {
            AppPage::Mods => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .overflow_hidden()
                .children(filters_sidebar)
                .child(div().flex_1().min_w_0().h_full().child(scaffold))
                .into_any_element(),
            AppPage::Catalog => self.render_catalog_page(cx).into_any_element(),
        };

        let dismiss_view = cx.entity();
        let snackbar_el = self.snackbar.as_ref().map(|notice| {
            let dismiss_view = dismiss_view.clone();
            let mut bar = Snackbar::new("modscan-snackbar", notice.message.clone())
                .open(true)
                .on_dismiss(move |_, cx| {
                    dismiss_view.update(cx, |this, cx| {
                        this.dismiss_snackbar(cx);
                    });
                });
            if notice.retry_update {
                bar = bar.action(
                    "Retry",
                    cx.listener(|this, _, _, cx| {
                        this.dismiss_snackbar(cx);
                        this.start_update_hopper(cx);
                    }),
                );
            }
            bar
        });

        let autoscroll_indicator = self.render_autoscroll_indicator();

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ColorRole::SURFACE))
            .text_color(color(ColorRole::ON_SURFACE))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, _| {
                if let Some(state) = &mut this.auto_scroll {
                    state.cursor = event.position;
                    if event.pressed_button == Some(MouseButton::Middle) {
                        let dx: f32 = (event.position.x - state.origin.x).into();
                        let dy: f32 = (event.position.y - state.origin.y).into();
                        if dx.abs() > AUTOSCROLL_DEADZONE_PX || dy.abs() > AUTOSCROLL_DEADZONE_PX {
                            state.dragged_while_down = true;
                        }
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _event: &MouseUpEvent, _, cx| {
                    if this
                        .auto_scroll
                        .as_ref()
                        .is_some_and(|s| s.dragged_while_down)
                    {
                        this.stop_autoscroll();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, _, cx| {
                    if this.auto_scroll.is_some() {
                        this.stop_autoscroll();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _event: &MouseDownEvent, _, cx| {
                    if this.auto_scroll.is_some() {
                        this.stop_autoscroll();
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(|this, _event: &ScrollEvent, _, cx| {
                if this.auto_scroll.is_some() {
                    this.stop_autoscroll();
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.auto_scroll.is_some() && event.keystroke.key.eq_ignore_ascii_case("escape")
                {
                    this.stop_autoscroll();
                    cx.notify();
                }
            }))
            .child(self.render_top_bar(cx))
            .child(self.render_update_progress_bar(window, cx))
            .child(main_workspace)
            .child(self.render_add_mod_dialog(cx))
            .child(self.render_app_update_dialog(window, cx))
            .child(self.render_delete_all_dialog(cx))
            .children(snackbar_el)
            .children(autoscroll_indicator)
    }
}

/// Semantic Material 3 `(container, on_container)` roles for a [`ModVerdict`].
pub fn verdict_roles(verdict: ModVerdict) -> (ColorRole, ColorRole) {
    match verdict {
        ModVerdict::Easy => (ColorRole::PRIMARY_CONTAINER, ColorRole::ON_PRIMARY_CONTAINER),
        ModVerdict::Partial => (
            ColorRole::SECONDARY_CONTAINER,
            ColorRole::ON_SECONDARY_CONTAINER,
        ),
        ModVerdict::NeedsAPerson => (
            ColorRole::TERTIARY_CONTAINER,
            ColorRole::ON_TERTIARY_CONTAINER,
        ),
        ModVerdict::CantPort | ModVerdict::Unsupported => {
            (ColorRole::ERROR_CONTAINER, ColorRole::ON_ERROR_CONTAINER)
        }
        ModVerdict::Pending => (
            ColorRole::SURFACE_CONTAINER_HIGH,
            ColorRole::ON_SURFACE_VARIANT,
        ),
    }
}

/// Semantic Material 3 `(container, on_container)` roles for a [`LicenseVerdict`].
pub fn license_roles(verdict: LicenseVerdict) -> (ColorRole, ColorRole) {
    match verdict {
        LicenseVerdict::Ok => (ColorRole::PRIMARY_CONTAINER, ColorRole::ON_PRIMARY_CONTAINER),
        LicenseVerdict::Careful => (
            ColorRole::TERTIARY_CONTAINER,
            ColorRole::ON_TERTIARY_CONTAINER,
        ),
        LicenseVerdict::Stop => (ColorRole::ERROR_CONTAINER, ColorRole::ON_ERROR_CONTAINER),
    }
}

/// Semantic Material 3 `(container, on_container)` roles for a [`MappingStatus`].
pub fn status_roles(status: MappingStatus) -> (ColorRole, ColorRole) {
    match status {
        MappingStatus::Direct => (ColorRole::PRIMARY_CONTAINER, ColorRole::ON_PRIMARY_CONTAINER),
        MappingStatus::Partial => (
            ColorRole::SECONDARY_CONTAINER,
            ColorRole::ON_SECONDARY_CONTAINER,
        ),
        MappingStatus::Missing => (ColorRole::ERROR_CONTAINER, ColorRole::ON_ERROR_CONTAINER),
    }
}

/// Semantic Material 3 `(container, on_container)` roles for a [`CatalogStatus`].
pub fn catalog_status_roles(status: CatalogStatus) -> (ColorRole, ColorRole) {
    match status {
        CatalogStatus::Direct => (ColorRole::PRIMARY_CONTAINER, ColorRole::ON_PRIMARY_CONTAINER),
        CatalogStatus::Partial => (
            ColorRole::SECONDARY_CONTAINER,
            ColorRole::ON_SECONDARY_CONTAINER,
        ),
        CatalogStatus::Missing => (ColorRole::ERROR_CONTAINER, ColorRole::ON_ERROR_CONTAINER),
        CatalogStatus::Unknown => (
            ColorRole::SURFACE_CONTAINER_HIGH,
            ColorRole::ON_SURFACE_VARIANT,
        ),
    }
}
