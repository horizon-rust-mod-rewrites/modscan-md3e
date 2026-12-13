//! High-performance virtualized mod list using GPUI `uniform_list`.

use super::{ModScanApp, license_roles, sym_icon, verdict_roles};
use gpui::{
    Context, FontWeight, InteractiveElement, IntoElement, MouseButton, StatefulInteractiveElement,
    Styled, div, prelude::*, px, uniform_list,
};
use gpui_kit_material::color::ColorRole;
use gpui_kit_material::prelude::*;
use modscan_md3e::model::find_existing_rewrites;

impl ModScanApp {
    pub fn render_virtualized_mod_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.filtered_indices.len();
        if count == 0 {
            let empty_body = if self.manifest.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(rem(10.0))
                    .child(
                        div()
                            .text_size(rem(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("No mods added yet"),
                    )
                    .child(
                        div()
                            .text_size(rem(12.5))
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Add mods from Modrinth, a direct URL, or local JAR files."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_center()
                            .gap(rem(8.0))
                            .child(
                                material_button("empty-list-add-mod", ButtonVariant::Filled)
                                    .icon(sym_icon("add"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_add_mod_dialog(cx);
                                    }))
                                    .child("Add Mod"),
                            )
                            .child(
                                material_button("empty-list-import-csv", ButtonVariant::Tonal)
                                    .icon(sym_icon("upload_file"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_and_import_manifest(window, cx);
                                    }))
                                    .child("Import CSV/JSON"),
                            ),
                    )
            } else {
                div().child(
                    div()
                        .text_size(rem(14.0))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("No mods match the active search and filters."),
                )
            };

            return div()
                .flex_1()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(rem(24.0))
                .child(empty_body)
                .into_any_element();
        }

        let scroll_handle = self.mod_list_scroll.0.borrow().base_handle.clone();
        div()
            .id("mod-list-autoscroll-host")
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
                    "modscan-virtual-list",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                let mods = &this.active_cache().mods;
                range
                    .map(|row_idx| {
                        let mod_idx = this.filtered_indices[row_idx];
                        let record = &mods[mod_idx];
                        let slug = record.manifest.slug.clone();
                        let delete_slug = slug.clone();
                        let is_updating = this.updating.is_some();
                        let selected = this.selected_slug.as_deref() == Some(slug.as_str());
                        let differs = this.diff_slugs.get(&slug).copied().unwrap_or(false);
                        let has_rewrite =
                            !find_existing_rewrites(&this.existing_rewrites, record).is_empty();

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
                                        // Top row: Title + Rewrite/Diff badges + Verdict + License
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
                                                    .when(has_rewrite, |el| {
                                                        el.child(pill(
                                                            "Rewritten",
                                                            ColorRole::PRIMARY_CONTAINER,
                                                            ColorRole::ON_PRIMARY_CONTAINER,
                                                        ))
                                                    })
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
                                                    ))
                                                    .child(
                                                        IconButton::new(
                                                            ("mod-row-delete", row_idx),
                                                            sym_icon("delete_outline"),
                                                            "Remove mod",
                                                        )
                                                        .button_size(ButtonSize::ExtraSmall)
                                                        .variant(IconButtonVariant::Standard)
                                                        .disabled(is_updating)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.delete_mod(&delete_slug, cx);
                                                        })),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        // Second row: Loader + Version + Side + Compact D/P/M/U counts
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
                                                        "{} • {} • {} • {:.0}%",
                                                        record.normalized_loader(),
                                                        record.version,
                                                        record.side().label(),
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
                                                    .flex_shrink_0()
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
                                            .child(bar_segment(
                                                direct as f32 / total,
                                                ColorRole::PRIMARY,
                                            ))
                                            .child(bar_segment(
                                                partial as f32 / total,
                                                ColorRole::SECONDARY,
                                            ))
                                            .child(bar_segment(
                                                missing as f32 / total,
                                                ColorRole::ERROR,
                                            ))
                                            .child(bar_segment(
                                                unknown as f32 / total,
                                                ColorRole::OUTLINE_VARIANT,
                                            )),
                                    ),
                            )
                    })
                    .collect::<Vec<_>>()
            }),
                )
                .track_scroll(&self.mod_list_scroll)
                .size_full(),
            )
            .into_any_element()
    }
}

fn pill(label: &str, bg: ColorRole, fg: ColorRole) -> impl IntoElement {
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

fn bar_segment(fraction: f32, role: ColorRole) -> impl IntoElement {
    if fraction <= 0.0 {
        return div();
    }
    div().h_full().w(gpui::relative(fraction)).bg(color(role))
}
