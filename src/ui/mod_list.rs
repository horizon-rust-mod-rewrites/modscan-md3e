//! High-performance virtualized mod list using GPUI `uniform_list`.

use super::{ModScanApp, license_roles, verdict_roles};
use gpui::{
    Context, FontWeight, InteractiveElement, IntoElement, StatefulInteractiveElement, Styled, div,
    prelude::*, px, uniform_list,
};
use gpui_kit_material::color::ColorRole;
use gpui_kit_material::prelude::*;

impl ModScanApp {
    pub fn render_virtualized_mod_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.filtered_indices.len();
        if count == 0 {
            return div()
                .flex_1()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(rem(24.0))
                .child(
                    div()
                        .text_size(rem(14.0))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("No mods match the active search and filters."),
                )
                .into_any_element();
        }

        uniform_list(
            "modscan-virtual-list",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                let mods = &this.active_cache().mods;
                range
                    .map(|row_idx| {
                        let mod_idx = this.filtered_indices[row_idx];
                        let record = &mods[mod_idx];
                        let slug = record.manifest.slug.clone();
                        let selected = this.selected_slug.as_deref() == Some(slug.as_str());
                        let differs = this.diff_slugs.get(&slug).copied().unwrap_or(false);

                        let (v_bg, v_fg) = verdict_roles(record.verdict);
                        let (l_bg, l_fg) = license_roles(record.license.verdict);

                        let direct = record.direct_count();
                        let partial = record.partial_count();
                        let missing = record.missing_count();
                        let unknown = record.unknown_total();
                        let total = (direct + partial + missing + unknown).max(1) as f32;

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
                            .px(rem(10.0))
                            .py(rem(4.0))
                            .child(
                                div()
                                    .id(("mod-row", row_idx))
                                    .w_full()
                                    .p(rem(10.0))
                                    .rounded(rem(12.0))
                                    .bg(card_bg)
                                    .border_1()
                                    .border_color(border_col)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_mod(slug.clone(), cx);
                                    }))
                                    .flex()
                                    .flex_col()
                                    .gap(rem(6.0))
                                    .child(
                                        // Top row: Title + Verdict + License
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
                                                    .child(
                                                        div()
                                                            .text_size(rem(14.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(color(ColorRole::ON_SURFACE))
                                                            .truncate()
                                                            .child(record.name.clone()),
                                                    )
                                                    .when(differs, |el| {
                                                        el.child(
                                                            div()
                                                                .px(rem(6.0))
                                                                .py(rem(1.0))
                                                                .rounded_full()
                                                                .bg(color(
                                                                    ColorRole::TERTIARY_CONTAINER,
                                                                ))
                                                                .text_size(rem(10.0))
                                                                .text_color(color(
                                                                    ColorRole::ON_TERTIARY_CONTAINER,
                                                                ))
                                                                .child("Diff"),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(rem(4.0))
                                                    .flex_shrink_0()
                                                    .child(pill(record.verdict.label(), v_bg, v_fg))
                                                    .child(pill(
                                                        record.license.verdict.label(),
                                                        l_bg,
                                                        l_fg,
                                                    )),
                                            ),
                                    )
                                    .child(
                                        // Second row: Loader + Version + Compact D/P/M/U counts
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(rem(8.0))
                                            .child(
                                                div()
                                                    .text_size(rem(11.5))
                                                    .text_color(color(
                                                        ColorRole::ON_SURFACE_VARIANT,
                                                    ))
                                                    .truncate()
                                                    .child(format!(
                                                        "{} • {} • {:.0}%",
                                                        record.normalized_loader(),
                                                        record.version,
                                                        record.coverage_pct()
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(rem(11.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(color(
                                                        ColorRole::ON_SURFACE_VARIANT,
                                                    ))
                                                    .child(format!(
                                                        "{direct}D / {partial}P / {missing}M / {unknown}U"
                                                    )),
                                            ),
                                    )
                                    .child(
                                        // Mini stacked coverage bar
                                        div()
                                            .w_full()
                                            .h(px(6.0))
                                            .rounded_full()
                                            .overflow_hidden()
                                            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                                            .flex()
                                            .when(direct > 0, |el| {
                                                el.child(
                                                    div()
                                                        .h_full()
                                                        .w(gpui::relative(direct as f32 / total))
                                                        .bg(color(ColorRole::PRIMARY)),
                                                )
                                            })
                                            .when(partial > 0, |el| {
                                                el.child(
                                                    div()
                                                        .h_full()
                                                        .w(gpui::relative(partial as f32 / total))
                                                        .bg(color(ColorRole::SECONDARY)),
                                                )
                                            })
                                            .when(missing > 0, |el| {
                                                el.child(
                                                    div()
                                                        .h_full()
                                                        .w(gpui::relative(missing as f32 / total))
                                                        .bg(color(ColorRole::ERROR)),
                                                )
                                            })
                                            .when(unknown > 0, |el| {
                                                el.child(
                                                    div()
                                                        .h_full()
                                                        .w(gpui::relative(unknown as f32 / total))
                                                        .bg(color(ColorRole::OUTLINE_VARIANT)),
                                                )
                                            }),
                                    ),
                            )
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .flex_1()
        .w_full()
        .into_any_element()
    }
}

fn pill(label: &str, bg_role: ColorRole, fg_role: ColorRole) -> impl IntoElement {
    div()
        .px(rem(8.0))
        .py(rem(2.0))
        .rounded_full()
        .bg(color(bg_role))
        .text_size(rem(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(fg_role))
        .child(label.to_string())
}
