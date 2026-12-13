//! Deduplicated cross-mod APIs & Mixins catalog page.
//!
//! Collects every `Direct`, `Partial`, `Missing`, and `Unknown` class/API and mixin across
//! all scanned mods in the active target, deduplicates them, and lets users search, filter,
//! sort, inspect details, and jump directly to any referencing mod.

use super::{
    CatalogKindFilter, CatalogSortBy, CatalogStatusFilter, ModScanApp, catalog_status_roles,
    format_export_limit_step, sym_icon,
};
use gpui::{
    Context, FontWeight, InteractiveElement, IntoElement, MouseButton, StatefulInteractiveElement,
    Styled, div, prelude::*, px, uniform_list,
};
use gpui_kit_material::color::ColorRole;
use gpui_kit_material::prelude::*;
use modscan_md3e::model::{CatalogStatus, DeduplicatedSymbol, SymbolKind};

impl ModScanApp {
    pub fn render_catalog_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let target_label = self.active_target.label();
        let summary = &self.catalog_summary;

        // 1. Top KPI strip (clicking a card filters directly to that status)
        let kpi_strip = div()
            .px(rem(16.0))
            .pt(rem(12.0))
            .pb(rem(8.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
            .flex()
            .flex_wrap()
            .gap(rem(8.0))
            .child(catalog_kpi_card(
                "cat-kpi-all",
                &format!("Unique {target_label} Symbols"),
                summary.total.to_string(),
                format!("{} classes • {} mixins", summary.classes, summary.mixins),
                ColorRole::SURFACE_CONTAINER_HIGH,
                ColorRole::ON_SURFACE,
                self.catalog_status_filter == CatalogStatusFilter::All,
                cx.listener(|this, _, _, cx| {
                    this.catalog_status_filter = CatalogStatusFilter::All;
                    this.recompute_catalog_filtered(cx);
                    cx.notify();
                }),
            ))
            .child(catalog_kpi_card(
                "cat-kpi-direct",
                "Direct",
                summary.direct.to_string(),
                "1:1 mapped".into(),
                ColorRole::PRIMARY_CONTAINER,
                ColorRole::ON_PRIMARY_CONTAINER,
                self.catalog_status_filter == CatalogStatusFilter::Direct,
                cx.listener(|this, _, _, cx| {
                    this.catalog_status_filter = CatalogStatusFilter::Direct;
                    this.recompute_catalog_filtered(cx);
                    cx.notify();
                }),
            ))
            .child(catalog_kpi_card(
                "cat-kpi-partial",
                "Partial",
                summary.partial.to_string(),
                "needs adaptation".into(),
                ColorRole::SECONDARY_CONTAINER,
                ColorRole::ON_SECONDARY_CONTAINER,
                self.catalog_status_filter == CatalogStatusFilter::Partial,
                cx.listener(|this, _, _, cx| {
                    this.catalog_status_filter = CatalogStatusFilter::Partial;
                    this.recompute_catalog_filtered(cx);
                    cx.notify();
                }),
            ))
            .child(catalog_kpi_card(
                "cat-kpi-missing",
                "Missing",
                summary.missing.to_string(),
                format!("no {target_label} API yet"),
                ColorRole::ERROR_CONTAINER,
                ColorRole::ON_ERROR_CONTAINER,
                self.catalog_status_filter == CatalogStatusFilter::Missing,
                cx.listener(|this, _, _, cx| {
                    this.catalog_status_filter = CatalogStatusFilter::Missing;
                    this.recompute_catalog_filtered(cx);
                    cx.notify();
                }),
            ))
            .child(catalog_kpi_card(
                "cat-kpi-unknown",
                "Unknown",
                summary.unknown.to_string(),
                format!(
                    "{} classes • {} mixins",
                    summary.unknown_classes, summary.unknown_mixins
                ),
                ColorRole::SURFACE_CONTAINER_LOW,
                ColorRole::ON_SURFACE_VARIANT,
                self.catalog_status_filter == CatalogStatusFilter::Unknown,
                cx.listener(|this, _, _, cx| {
                    this.catalog_status_filter = CatalogStatusFilter::Unknown;
                    this.recompute_catalog_filtered(cx);
                    cx.notify();
                }),
            ));

        // 2. Search + Filter + Sort Toolbar
        let status_chips = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rem(6.0))
            .child(
                FilterChip::new("cat-st-all", format!("All ({})", summary.total))
                    .selected(self.catalog_status_filter == CatalogStatusFilter::All)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.catalog_status_filter = CatalogStatusFilter::All;
                        this.recompute_catalog_filtered(cx);
                        cx.notify();
                    })),
            )
            .child(
                FilterChip::new("cat-st-direct", format!("Direct ({})", summary.direct))
                    .selected(self.catalog_status_filter == CatalogStatusFilter::Direct)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.catalog_status_filter = CatalogStatusFilter::Direct;
                        this.recompute_catalog_filtered(cx);
                        cx.notify();
                    })),
            )
            .child(
                FilterChip::new("cat-st-partial", format!("Partial ({})", summary.partial))
                    .selected(self.catalog_status_filter == CatalogStatusFilter::Partial)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.catalog_status_filter = CatalogStatusFilter::Partial;
                        this.recompute_catalog_filtered(cx);
                        cx.notify();
                    })),
            )
            .child(
                FilterChip::new("cat-st-missing", format!("Missing ({})", summary.missing))
                    .selected(self.catalog_status_filter == CatalogStatusFilter::Missing)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.catalog_status_filter = CatalogStatusFilter::Missing;
                        this.recompute_catalog_filtered(cx);
                        cx.notify();
                    })),
            )
            .child(
                FilterChip::new("cat-st-unknown", format!("Unknown ({})", summary.unknown))
                    .selected(self.catalog_status_filter == CatalogStatusFilter::Unknown)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.catalog_status_filter = CatalogStatusFilter::Unknown;
                        this.recompute_catalog_filtered(cx);
                        cx.notify();
                    })),
            );

        let kind_chips = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rem(6.0))
            .child(
                FilterChip::new("cat-kind-all", "All kinds")
                    .selected(self.catalog_kind_filter == CatalogKindFilter::All)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.catalog_kind_filter = CatalogKindFilter::All;
                        this.recompute_catalog_filtered(cx);
                        cx.notify();
                    })),
            )
            .child(
                FilterChip::new("cat-kind-class", format!("Classes / APIs ({})", summary.classes))
                    .selected(self.catalog_kind_filter == CatalogKindFilter::Class)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.catalog_kind_filter = CatalogKindFilter::Class;
                        this.recompute_catalog_filtered(cx);
                        cx.notify();
                    })),
            )
            .child(
                FilterChip::new("cat-kind-mixin", format!("Mixins ({})", summary.mixins))
                    .selected(self.catalog_kind_filter == CatalogKindFilter::Mixin)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.catalog_kind_filter = CatalogKindFilter::Mixin;
                        this.recompute_catalog_filtered(cx);
                        cx.notify();
                    })),
            );

        let sort_controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rem(6.0))
            .children(
                [
                    CatalogSortBy::ModCount,
                    CatalogSortBy::Name,
                    CatalogSortBy::Status,
                ]
                .into_iter()
                .map(|sort_opt| {
                    FilterChip::new(
                        format!("cat-sort-{}", sort_opt.label()),
                        sort_opt.label(),
                    )
                    .selected(self.catalog_sort_by == sort_opt)
                    .on_toggle(cx.listener(move |this, _, _, cx| {
                        if this.catalog_sort_by == sort_opt {
                            this.catalog_sort_desc = !this.catalog_sort_desc;
                        } else {
                            this.catalog_sort_by = sort_opt;
                            this.catalog_sort_desc = matches!(sort_opt, CatalogSortBy::ModCount);
                        }
                        this.recompute_catalog_filtered(cx);
                        cx.notify();
                    }))
                }),
            )
            .child(
                IconButton::new(
                    "cat-sort-dir-btn",
                    sym_icon(if self.catalog_sort_desc {
                        "arrow_downward"
                    } else {
                        "arrow_upward"
                    }),
                    "Toggle sort direction",
                )
                .button_size(ButtonSize::ExtraSmall)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.catalog_sort_desc = !this.catalog_sort_desc;
                    this.recompute_catalog_filtered(cx);
                    cx.notify();
                })),
            );

        let export_limit = self.selected_export_limit(cx);
        let export_limit_label = match export_limit {
            Some(n) if summary.unknown == 0 || n < summary.unknown => format!("Top {n}"),
            _ if summary.unknown > 0 => format!("All ({})", summary.unknown),
            _ => "All".to_string(),
        };
        let export_btn_label = if self.exporting_unknowns {
            "Exporting...".to_string()
        } else if summary.unknown == 0 {
            "Export Unknowns JSON".to_string()
        } else {
            match export_limit {
                Some(n) if n < summary.unknown => format!("Export Top {n} JSON"),
                _ => "Export All Unknowns JSON".to_string(),
            }
        };

        let export_controls = div()
            .flex()
            .items_center()
            .gap(rem(10.0))
            .px(rem(10.0))
            .py(rem(4.0))
            .rounded(rem(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .border_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(rem(8.0))
                    .child(
                        div()
                            .text_size(rem(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .whitespace_nowrap()
                            .child(format!("Export limit: {export_limit_label}")),
                    )
                    .child(
                        div().w(rem(148.0)).child(
                            MaterialSlider::new(
                                &self.export_limit_slider,
                                "Max unknown symbols to export",
                            )
                            .id("export-unknowns-limit-slider")
                            .size(SliderSize::XSmall)
                            .stops(true)
                            .format(format_export_limit_step)
                            .disabled(self.exporting_unknowns || summary.unknown == 0),
                        ),
                    ),
            )
            .child(
                material_button("export-unknowns-json-btn", ButtonVariant::Tonal)
                    .icon(sym_icon("data_object"))
                    .disabled(self.exporting_unknowns || summary.unknown == 0)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.browse_and_export_unknowns_json(window, cx);
                    }))
                    .child(export_btn_label),
            );

        let toolbar = div()
            .px(rem(16.0))
            .pb(rem(10.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rem(10.0))
                    .child(
                        div().flex_1().min_w(rem(240.0)).child(
                            SearchField::new(&self.catalog_search_input)
                                .id("catalog-symbol-search")
                                .density(SearchFieldDensity::Compact),
                        ),
                    )
                    .child(sort_controls)
                    .child(export_controls),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(rem(8.0))
                    .child(status_chips)
                    .child(kind_chips),
            );

        // 3. Body: Virtualized deduplicated list + Selected symbol inspector
        let list_pane = self.render_catalog_list(cx);
        let inspector_pane = self.render_catalog_inspector(cx);

        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .bg(color(ColorRole::SURFACE))
                    .child(
                        div()
                            .px(rem(14.0))
                            .py(rem(7.0))
                            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(rem(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child(format!(
                                        "Showing {} of {} deduplicated symbols",
                                        self.catalog_filtered.len(),
                                        self.catalog_symbols.len()
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(rem(11.0))
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(format!(
                                        "Sorted by {} {}",
                                        self.catalog_sort_by.label(),
                                        if self.catalog_sort_desc { "↓" } else { "↑" }
                                    )),
                            ),
                    )
                    .child(MaterialDivider::new("catalog-list-divider"))
                    .child(list_pane),
            )
            .child(
                div()
                    .w(px(380.0))
                    .h_full()
                    .flex_shrink_0()
                    .border_l_1()
                    .border_color(color(ColorRole::OUTLINE_VARIANT))
                    .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                    .child(inspector_pane),
            );

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(kpi_strip)
            .child(toolbar)
            .child(MaterialDivider::new("catalog-toolbar-divider"))
            .child(body)
    }

    fn render_catalog_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let count = self.catalog_filtered.len();
        if count == 0 {
            let msg = if self.catalog_symbols.is_empty() {
                "No scanned API or mixin symbols yet. Add mods and run Update Hopper to populate this catalog."
            } else {
                "No deduplicated classes or mixins match your active search and filters."
            };
            return div()
                .flex_1()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(rem(24.0))
                .child(
                    div()
                        .max_w(rem(420.0))
                        .text_center()
                        .text_size(rem(13.5))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(msg),
                )
                .into_any_element();
        }

        let scroll_handle = self.catalog_list_scroll.0.borrow().base_handle.clone();
        div()
            .id("catalog-list-autoscroll-host")
            .flex_1()
            .min_h_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.start_or_toggle_autoscroll(scroll_handle.clone(), event.position, cx);
                }),
            )
            .child(
                uniform_list(
                    "catalog-virtual-list",
                    count,
                    cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                        range
                            .map(|row_idx| {
                                let sym_idx = this.catalog_filtered[row_idx];
                                let sym = &this.catalog_symbols[sym_idx];
                                let key = sym.key();
                                let selected =
                                    this.selected_catalog_key.as_ref() == Some(&key);
                                let (s_bg, s_fg) = catalog_status_roles(sym.status);

                                let subtitle = if !sym.shown.is_empty() {
                                    format!("→ {}", sym.shown)
                                } else if sym.kind == SymbolKind::Mixin {
                                    "Mixin target not in Hopper library yet".into()
                                } else if !sym.members.is_empty() {
                                    format!("Members: {}", sym.members.join(", "))
                                } else {
                                    "Used as a type (not in Hopper library yet)".into()
                                };

                                let mods_preview = format_mods_preview(&sym.mods);
                                let mod_count_label = if sym.mods.len() == 1 {
                                    "1 mod".to_string()
                                } else {
                                    format!("{} mods", sym.mods.len())
                                };

                                let card_bg = if selected {
                                    color(ColorRole::SECONDARY_CONTAINER)
                                } else {
                                    color(ColorRole::SURFACE_CONTAINER_LOW)
                                };
                                let border_col = if selected {
                                    color(ColorRole::PRIMARY)
                                } else {
                                    color(ColorRole::OUTLINE_VARIANT)
                                };

                                div()
                                    .px(rem(12.0))
                                    .py(rem(4.0))
                                    .child(
                                        div()
                                            .id(("catalog-row", row_idx))
                                            .w_full()
                                            .h(px(84.0))
                                            .p(rem(10.0))
                                            .rounded(rem(10.0))
                                            .bg(card_bg)
                                            .border_1()
                                            .border_color(border_col)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.selected_catalog_key = Some(key.clone());
                                                cx.notify();
                                            }))
                                            .flex()
                                            .flex_col()
                                            .justify_between()
                                            .gap(rem(4.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(rem(8.0))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(rem(6.0))
                                                            .min_w_0()
                                                            .child(cat_pill(
                                                                sym.status.label(),
                                                                s_bg,
                                                                s_fg,
                                                            ))
                                                            .child(cat_pill(
                                                                sym.kind.short_label(),
                                                                if sym.kind == SymbolKind::Mixin {
                                                                    ColorRole::TERTIARY_CONTAINER
                                                                } else {
                                                                    ColorRole::SURFACE_CONTAINER_HIGH
                                                                },
                                                                if sym.kind == SymbolKind::Mixin {
                                                                    ColorRole::ON_TERTIARY_CONTAINER
                                                                } else {
                                                                    ColorRole::ON_SURFACE_VARIANT
                                                                },
                                                            ))
                                                            .child(
                                                                div()
                                                                    .font_family("monospace")
                                                                    .text_size(rem(12.0))
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(color(
                                                                        ColorRole::ON_SURFACE,
                                                                    ))
                                                                    .truncate()
                                                                    .child(sym.symbol.clone()),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .child(cat_pill(
                                                                &mod_count_label,
                                                                ColorRole::SURFACE_CONTAINER_HIGHEST,
                                                                ColorRole::ON_SURFACE,
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .font_family("monospace")
                                                    .text_size(rem(11.5))
                                                    .text_color(if !sym.shown.is_empty() {
                                                        color(ColorRole::PRIMARY)
                                                    } else {
                                                        color(ColorRole::ON_SURFACE_VARIANT)
                                                    })
                                                    .truncate()
                                                    .child(subtitle),
                                            )
                                            .child(
                                                div()
                                                    .text_size(rem(11.0))
                                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                                    .truncate()
                                                    .child(mods_preview),
                                            ),
                                    )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.catalog_list_scroll)
                .size_full(),
            )
            .into_any_element()
    }

    fn render_catalog_inspector(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let selected_sym: Option<&DeduplicatedSymbol> = self
            .selected_catalog_key
            .as_ref()
            .and_then(|key| self.catalog_symbols.iter().find(|s| &s.key() == key))
            .or_else(|| {
                self.catalog_filtered
                    .first()
                    .and_then(|&idx| self.catalog_symbols.get(idx))
            });

        let Some(sym) = selected_sym.cloned() else {
            return div()
                .size_full()
                .p(rem(20.0))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_center()
                        .text_size(rem(13.0))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Select any deduplicated class or mixin to inspect its mapping, accessed members, and referencing mods."),
                )
                .into_any_element();
        };

        let (s_bg, s_fg) = catalog_status_roles(sym.status);
        let detail_scroll = self.catalog_detail_scroll.clone();

        div()
            .id("catalog-detail-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.catalog_detail_scroll)
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.start_or_toggle_autoscroll(detail_scroll.clone(), event.position, cx);
                }),
            )
            .p(rem(16.0))
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rem(6.0))
                    .child(cat_pill(sym.status.label(), s_bg, s_fg))
                    .child(cat_pill(
                        sym.kind.label(),
                        if sym.kind == SymbolKind::Mixin {
                            ColorRole::TERTIARY_CONTAINER
                        } else {
                            ColorRole::SURFACE_CONTAINER_HIGH
                        },
                        if sym.kind == SymbolKind::Mixin {
                            ColorRole::ON_TERTIARY_CONTAINER
                        } else {
                            ColorRole::ON_SURFACE_VARIANT
                        },
                    ))
                    .child(cat_pill(
                        self.active_target.label(),
                        ColorRole::SURFACE_CONTAINER_HIGH,
                        ColorRole::ON_SURFACE,
                    )),
            )
            .child(
                div()
                    .p(rem(10.0))
                    .rounded(rem(10.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                    .border_1()
                    .border_color(color(ColorRole::OUTLINE_VARIANT))
                    .font_family("monospace")
                    .text_size(rem(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(sym.symbol.clone()),
            )
            .when(!sym.shown.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rem(4.0))
                        .child(section_label(&format!(
                            "{} Mapping",
                            self.active_target.label()
                        )))
                        .child(
                            div()
                                .p(rem(10.0))
                                .rounded(rem(10.0))
                                .bg(color(ColorRole::SURFACE_CONTAINER))
                                .font_family("monospace")
                                .text_size(rem(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(ColorRole::PRIMARY))
                                .child(sym.shown.clone()),
                        ),
                )
            })
            .when(!sym.notes.trim().is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rem(4.0))
                        .child(section_label("Notes"))
                        .child(
                            div()
                                .p(rem(10.0))
                                .rounded(rem(10.0))
                                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                                .text_size(rem(12.0))
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(sym.notes.clone()),
                        ),
                )
            })
            .when(sym.status == CatalogStatus::Unknown && sym.kind == SymbolKind::Class, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rem(6.0))
                        .child(section_label(&format!(
                            "Accessed Members ({})",
                            sym.members.len()
                        )))
                        .child(if sym.members.is_empty() {
                            div()
                                .text_size(rem(12.0))
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child("Referenced as a type only (no member calls recorded).")
                                .into_any_element()
                        } else {
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(rem(5.0))
                                .children(sym.members.iter().map(|m| {
                                    div()
                                        .px(rem(8.0))
                                        .py(rem(3.0))
                                        .rounded(rem(6.0))
                                        .bg(color(ColorRole::SURFACE_CONTAINER))
                                        .font_family("monospace")
                                        .text_size(rem(11.5))
                                        .text_color(color(ColorRole::ON_SURFACE))
                                        .child(m.clone())
                                }))
                                .into_any_element()
                        }),
                )
            })
            .child(MaterialDivider::new("catalog-inspector-mods-divider"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(6.0))
                    .child(section_label(&format!(
                        "Used by {} {}",
                        sym.mods.len(),
                        if sym.mods.len() == 1 { "Mod" } else { "Mods" }
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(rem(6.0))
                            .children(sym.mods.iter().enumerate().map(|(idx, (slug, name))| {
                                let target_slug = slug.clone();
                                div()
                                    .id(("cat-ref-mod", idx))
                                    .px(rem(10.0))
                                    .py(rem(8.0))
                                    .rounded(rem(8.0))
                                    .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                                    .border_1()
                                    .border_color(color(ColorRole::OUTLINE_VARIANT))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_mod_from_catalog(target_slug.clone(), cx);
                                    }))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(rem(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_size(rem(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(color(ColorRole::ON_SURFACE))
                                                    .truncate()
                                                    .child(name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(rem(10.5))
                                                    .text_color(color(
                                                        ColorRole::ON_SURFACE_VARIANT,
                                                    ))
                                                    .truncate()
                                                    .child(slug.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(rem(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(color(ColorRole::PRIMARY))
                                            .flex_shrink_0()
                                            .child("Inspect →"),
                                    )
                            })),
                    ),
            )
            .into_any_element()
    }
}

fn format_mods_preview(mods: &[(String, String)]) -> String {
    const MAX_PREVIEW: usize = 4;
    if mods.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = mods
        .iter()
        .take(MAX_PREVIEW)
        .map(|(_, name)| name.as_str())
        .collect();
    if mods.len() > MAX_PREVIEW {
        format!("Mods: {} +{} more", names.join(", "), mods.len() - MAX_PREVIEW)
    } else {
        format!("Mods: {}", names.join(", "))
    }
}

fn section_label(text: &str) -> impl IntoElement {
    div()
        .text_size(rem(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
        .child(text.to_string())
}

fn cat_pill(label: &str, bg: ColorRole, fg: ColorRole) -> impl IntoElement {
    div()
        .px(rem(8.0))
        .py(rem(2.0))
        .rounded_full()
        .bg(color(bg))
        .text_size(rem(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(fg))
        .child(label.to_string())
}

#[allow(clippy::too_many_arguments)]
fn catalog_kpi_card(
    id: &'static str,
    title: &str,
    value: String,
    subtitle: String,
    bg: ColorRole,
    fg: ColorRole,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_1()
        .min_w(rem(140.0))
        .p(rem(10.0))
        .rounded(rem(12.0))
        .bg(color(bg))
        .border_1()
        .border_color(if active {
            color(ColorRole::PRIMARY)
        } else {
            color(ColorRole::OUTLINE_VARIANT)
        })
        .cursor_pointer()
        .on_click(on_click)
        .flex()
        .flex_col()
        .gap(rem(2.0))
        .child(
            div()
                .text_size(rem(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(fg))
                .child(title.to_string()),
        )
        .child(
            div()
                .text_size(rem(18.0))
                .font_weight(FontWeight::BOLD)
                .text_color(color(fg))
                .child(value),
        )
        .child(
            div()
                .text_size(rem(10.5))
                .text_color(color(fg))
                .opacity(0.85)
                .child(subtitle),
        )
}
