//! Left sidebar column: Overview KPI cards, live SearchField, Material FilterChips (Verdict, Side, Loader, License, Diff), and Sort selector.

use super::{
    LicenseFilter, LoaderFilter, ModScanApp, SideFilter, SortBy, VerdictFilter, sym_icon,
};
use gpui::{Context, FontWeight, IntoElement, Styled, div, prelude::*};
use gpui_kit_material::color::ColorRole;
use gpui_kit_material::prelude::*;

impl ModScanApp {
    pub fn render_overview_and_filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let stats = self.active_stats();
        let target_label = self.active_target.label();

        // Stacked / compact KPI summary cards tuned for the left sidebar column
        let kpi_section = div()
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .child(
                div()
                    .flex()
                    .gap(rem(8.0))
                    .child(kpi_card(
                        "Scanned",
                        format!("{}/{}", stats.scanned_mods, stats.total_mods),
                        format!("{} unsupported", stats.unsupported),
                        ColorRole::SURFACE_CONTAINER_LOW,
                        ColorRole::ON_SURFACE,
                    ))
                    .child(kpi_card(
                        "Easy / Partial",
                        format!("{} / {}", stats.easy, stats.partial),
                        format!("{} person • {} stop", stats.needs_a_person, stats.cant_port),
                        ColorRole::PRIMARY_CONTAINER,
                        ColorRole::ON_PRIMARY_CONTAINER,
                    )),
            )
            .child(kpi_card(
                &format!("{target_label} APIs"),
                format!(
                    "{}D • {}P • {}M",
                    stats.total_direct, stats.total_partial, stats.total_missing
                ),
                format!(
                    "{} unk classes • {} unk mixins",
                    stats.total_unknown_classes, stats.total_unknown_mixins
                ),
                ColorRole::SECONDARY_CONTAINER,
                ColorRole::ON_SECONDARY_CONTAINER,
            ));

        // Search Bar
        let search_bar = SearchField::new(&self.mod_search_input)
            .id("mod-ledger-search")
            .density(SearchFieldDensity::Compact);

        // Verdict Filter Chips
        let verdict_chips = filter_group(
            "Verdict",
            div()
                .flex()
                .flex_wrap()
                .gap(rem(6.0))
                .child(
                    FilterChip::new("vf-all", "All")
                        .selected(self.verdict_filter == VerdictFilter::All)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.verdict_filter = VerdictFilter::All;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("vf-easy", "Easy")
                        .selected(self.verdict_filter == VerdictFilter::Easy)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.verdict_filter = VerdictFilter::Easy;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("vf-partial", "Partial")
                        .selected(self.verdict_filter == VerdictFilter::Partial)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.verdict_filter = VerdictFilter::Partial;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("vf-person", "Needs a person")
                        .selected(self.verdict_filter == VerdictFilter::NeedsAPerson)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.verdict_filter = VerdictFilter::NeedsAPerson;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("vf-unsup", "Unsupported")
                        .selected(self.verdict_filter == VerdictFilter::Unsupported)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.verdict_filter = VerdictFilter::Unsupported;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                ),
        );

        // Side Filter Chips (Client, Server, Both, Either one)
        let side_chips = filter_group(
            "Side",
            div()
                .flex()
                .flex_wrap()
                .gap(rem(6.0))
                .child(
                    FilterChip::new("sf-all", "All")
                        .selected(self.side_filter == SideFilter::All)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.side_filter = SideFilter::All;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("sf-client", "Client")
                        .selected(self.side_filter == SideFilter::Client)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.side_filter = SideFilter::Client;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("sf-server", "Server")
                        .selected(self.side_filter == SideFilter::Server)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.side_filter = SideFilter::Server;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("sf-both", "Both")
                        .selected(self.side_filter == SideFilter::Both)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.side_filter = SideFilter::Both;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("sf-either", "Either one")
                        .selected(self.side_filter == SideFilter::Either)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.side_filter = SideFilter::Either;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                ),
        );

        // Loader Filter Chips
        let loader_chips = filter_group(
            "Loader",
            div()
                .flex()
                .flex_wrap()
                .gap(rem(6.0))
                .child(
                    FilterChip::new("lf-all", "All")
                        .selected(self.loader_filter == LoaderFilter::All)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.loader_filter = LoaderFilter::All;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("lf-fabric", "Fabric")
                        .selected(self.loader_filter == LoaderFilter::Fabric)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.loader_filter = LoaderFilter::Fabric;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("lf-neoforge", "NeoForge")
                        .selected(self.loader_filter == LoaderFilter::NeoForge)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.loader_filter = LoaderFilter::NeoForge;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                ),
        );

        // License + Diff Filter Chips
        let license_chips = filter_group(
            "License & Target Diff",
            div()
                .flex()
                .flex_wrap()
                .gap(rem(6.0))
                .child(
                    FilterChip::new("lic-all", "All")
                        .selected(self.license_filter == LicenseFilter::All)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.license_filter = LicenseFilter::All;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("lic-ok", "OK")
                        .selected(self.license_filter == LicenseFilter::Ok)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.license_filter = LicenseFilter::Ok;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("lic-careful", "Careful")
                        .selected(self.license_filter == LicenseFilter::Careful)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.license_filter = LicenseFilter::Careful;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("lic-stop", "Stop")
                        .selected(self.license_filter == LicenseFilter::Stop)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.license_filter = LicenseFilter::Stop;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                )
                .child(
                    FilterChip::new("diff-other", "Differs vs. other target")
                        .selected(self.diff_only)
                        .icon(sym_icon("compare_arrows"))
                        .on_toggle(cx.listener(|this, on: &bool, _, cx| {
                            this.diff_only = *on;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                ),
        );

        // Sort Selector Section
        let sort_section = div()
            .flex()
            .flex_col()
            .gap(rem(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(filter_label("Sort by"))
                    .child(
                        IconButton::new(
                            "sort-dir-btn",
                            sym_icon(if self.sort_desc {
                                "arrow_downward"
                            } else {
                                "arrow_upward"
                            }),
                            "Toggle sort direction",
                        )
                        .button_size(ButtonSize::ExtraSmall)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sort_desc = !this.sort_desc;
                            this.recompute_filtered(cx);
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(rem(6.0))
                    .children(
                        [
                            SortBy::Coverage,
                            SortBy::Side,
                            SortBy::Direct,
                            SortBy::Partial,
                            SortBy::Missing,
                            SortBy::Unknown,
                            SortBy::Name,
                        ]
                        .into_iter()
                        .map(|sort_opt| {
                            FilterChip::new(
                                format!("sort-{}", sort_opt.label()),
                                sort_opt.label(),
                            )
                            .selected(self.sort_by == sort_opt)
                            .on_toggle(cx.listener(move |this, _, _, cx| {
                                if this.sort_by == sort_opt {
                                    this.sort_desc = !this.sort_desc;
                                } else {
                                    this.sort_by = sort_opt;
                                    this.sort_desc =
                                        !matches!(sort_opt, SortBy::Name | SortBy::Side);
                                }
                                this.recompute_filtered(cx);
                                cx.notify();
                            }))
                        }),
                    ),
            );

        div()
            .w_full()
            .p(rem(12.0))
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(kpi_section)
            .child(search_bar)
            .child(MaterialDivider::new("sidebar-search-divider"))
            .child(verdict_chips)
            .child(side_chips)
            .child(loader_chips)
            .child(license_chips)
            .child(MaterialDivider::new("sidebar-sort-divider"))
            .child(sort_section)
    }
}

fn filter_group(label: &str, body: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(rem(5.0))
        .child(filter_label(label))
        .child(body)
}

fn filter_label(text: &str) -> impl IntoElement {
    div()
        .text_size(rem(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
        .child(text.to_string())
}

fn kpi_card(
    title: &str,
    value: String,
    subtitle: String,
    bg: ColorRole,
    fg: ColorRole,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w(rem(110.0))
        .p(rem(10.0))
        .rounded(rem(12.0))
        .bg(color(bg))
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
                .text_size(rem(16.0))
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
