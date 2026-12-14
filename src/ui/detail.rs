//! Mod Detail Pane with full `usehopper.dev` per-mod API parity.

use super::{
    ApiStatusFilter, ModScanApp, license_roles, status_roles, sym_icon, verdict_roles,
};
use gpui::{
    Context, FontWeight, InteractiveElement, IntoElement, MouseButton, StatefulInteractiveElement,
    Styled, Window, div, prelude::*, px,
};
use gpui_kit_material::color::ColorRole;
use gpui_kit_material::prelude::*;
use modscan_md3e::model::{
    ExistingRewrite, MappedApi, MappingStatus, ModScanRecord, find_existing_rewrites,
};

impl ModScanApp {
    pub fn render_detail_pane(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.manifest.is_empty() {
            return div()
                .size_full()
                .p(rem(24.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(rem(12.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                .child(
                    div()
                        .text_size(rem(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child("Ready to scan your mods"),
                )
                .child(
                    div()
                        .max_w(rem(420.0))
                        .text_center()
                        .text_size(rem(13.0))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Add one or more local JAR files, a Modrinth project or version URL, or a direct JAR download link to inspect Horizon and Sunrise API compatibility."),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap(rem(8.0))
                        .child(
                            material_button("detail-empty-add-mod-btn", ButtonVariant::Filled)
                                .icon(sym_icon("add"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_add_mod_dialog(cx);
                                }))
                                .child("Add Mod"),
                        )
                        .child(
                            material_button("detail-empty-import-csv-btn", ButtonVariant::Tonal)
                                .icon(sym_icon("upload_file"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.browse_and_import_manifest(window, cx);
                                }))
                                .child("Import CSV/JSON"),
                        ),
                )
                .into_any_element();
        }

        let Some(record) = self.selected_record().cloned() else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                .child(
                    div()
                        .text_size(rem(14.0))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Select a mod from the ledger to inspect its Hopper API breakdown."),
                )
                .into_any_element();
        };

        let other_record = self
            .other_target_record(&record.manifest.slug)
            .cloned();
        let differs = other_record
            .as_ref()
            .is_some_and(|o| record.differs_from(o));

        let existing_rewrites = find_existing_rewrites(&self.existing_rewrites, &record);
        let modrinth_url = record.manifest.effective_modrinth_url();

        let (v_bg, v_fg) = verdict_roles(record.verdict);
        let (l_bg, l_fg) = license_roles(record.license.verdict);

        let direct = record.direct_count();
        let partial = record.partial_count();
        let missing = record.missing_count();
        let unknown_total = record.unknown_total();
        let total = (direct + partial + missing + unknown_total).max(1) as f32;

        // 1. Header
        let header = div()
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(rem(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(rem(2.0))
                            .child(
                                div()
                                    .text_size(rem(22.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child(record.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(rem(12.0))
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(format!(
                                        "{} • v{} • Side: {} • {} classes • {} mixins",
                                        record.normalized_loader(),
                                        record.version,
                                        record.side().label(),
                                        record.classes,
                                        record.mixins
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(rem(6.0))
                            .when(!modrinth_url.is_empty(), |el| {
                                let url = modrinth_url.clone();
                                el.child(
                                    material_button("header-open-modrinth-btn", ButtonVariant::Tonal)
                                        .button_size(ButtonSize::ExtraSmall)
                                        .icon(sym_icon("open_in_new"))
                                        .on_click(move |_, _, _| {
                                            let _ = open::that(&url);
                                        })
                                        .child("Open in Modrinth"),
                                )
                            })
                            .child({
                                let delete_slug = record.manifest.slug.clone();
                                let is_updating = self.updating.is_some();
                                material_button("header-delete-mod-btn", ButtonVariant::Outlined)
                                    .button_size(ButtonSize::ExtraSmall)
                                    .icon(sym_icon("delete_outline"))
                                    .disabled(is_updating)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_mod(&delete_slug, cx);
                                    }))
                                    .child("Remove")
                            })
                            .child(detail_pill(record.verdict.label(), v_bg, v_fg))
                            .child(detail_pill(
                                self.active_target.label(),
                                ColorRole::SURFACE_CONTAINER_HIGH,
                                ColorRole::ON_SURFACE,
                            )),
                    ),
            )
            .child(
                div()
                    .text_size(rem(13.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(record.summary.clone()),
            );

        // 1b. Existing Rewrite Banner(s) (usehopper.dev "Already on Horizon" parity)
        let rewrite_cards: Vec<_> = existing_rewrites
            .iter()
            .enumerate()
            .map(|(idx, rw)| render_existing_rewrite_card(idx, rw))
            .collect();

        // 2. Coverage Meter & Legend + Inline Diff Pill
        let diff_pill = if differs {
            if let Some(other) = &other_record {
                let other_target = self.active_target.other();
                Some(
                    AssistChip::new(
                        "switch-diff-target",
                        format!(
                            "On {}: {} ({}D / {}P / {}M)",
                            other_target.label(),
                            other.verdict.label(),
                            other.direct_count(),
                            other.partial_count(),
                            other.missing_count()
                        ),
                    )
                    .icon(sym_icon("compare_arrows"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_target(other_target, cx);
                    })),
                )
            } else {
                None
            }
        } else {
            None
        };

        let coverage_section = div()
            .p(rem(12.0))
            .rounded(rem(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(rem(8.0))
                    .child(
                        div()
                            .text_size(rem(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(format!(
                                "API Coverage — {:.1}% mapped ({} of {} counted)",
                                record.coverage_pct(),
                                direct + partial,
                                record.total_counted()
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(rem(6.0))
                            .children(diff_pill)
                            .child({
                                let showing_unknown =
                                    self.api_status_filter == ApiStatusFilter::Unknown;
                                material_button(
                                    "quick-show-unknown-btn",
                                    if showing_unknown {
                                        ButtonVariant::Filled
                                    } else {
                                        ButtonVariant::Tonal
                                    },
                                )
                                .button_size(ButtonSize::ExtraSmall)
                                .icon(sym_icon(if showing_unknown {
                                    "arrow_back"
                                } else {
                                    "help_outline"
                                }))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.api_status_filter == ApiStatusFilter::Unknown {
                                        this.api_status_filter = ApiStatusFilter::All;
                                    } else {
                                        this.api_status_filter = ApiStatusFilter::Unknown;
                                    }
                                    cx.notify();
                                }))
                                .child(if showing_unknown {
                                    "Back to Mapped APIs".to_string()
                                } else {
                                    format!("Unknown APIs & Mixins ({unknown_total})")
                                })
                            })
                            .child({
                                let export_slug = record.manifest.slug.clone();
                                let busy = self.exporting_unknowns;
                                material_button(
                                    "detail-export-mod-unknowns-btn",
                                    ButtonVariant::Outlined,
                                )
                                .button_size(ButtonSize::ExtraSmall)
                                .icon(sym_icon("data_object"))
                                .disabled(busy || unknown_total == 0)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.browse_and_export_mod_unknowns_json(
                                        &export_slug,
                                        window,
                                        cx,
                                    );
                                }))
                                .child(if busy {
                                    "Exporting..."
                                } else {
                                    "Export Unknowns JSON"
                                })
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(10.0))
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
                    .when(unknown_total > 0, |el| {
                        el.child(
                            div()
                                .h_full()
                                .w(gpui::relative(unknown_total as f32 / total))
                                .bg(color(ColorRole::OUTLINE_VARIANT)),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(rem(12.0))
                    .child(legend_dot("Direct", direct, ColorRole::PRIMARY))
                    .child(legend_dot("Partial", partial, ColorRole::SECONDARY))
                    .child(legend_dot("Missing", missing, ColorRole::ERROR))
                    .child(legend_dot(
                        "Unknown",
                        unknown_total,
                        ColorRole::OUTLINE_VARIANT,
                    )),
            );

        // 3. Mapped APIs Section (Full usehopper.dev Parity)
        let sym_query = self
            .symbol_search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();

        let filtered_mapped: Vec<&MappedApi> = record
            .mapped
            .iter()
            .filter(|api| {
                let status_ok = match self.api_status_filter {
                    ApiStatusFilter::All => true,
                    ApiStatusFilter::Direct => api.status == MappingStatus::Direct,
                    ApiStatusFilter::Partial => api.status == MappingStatus::Partial,
                    ApiStatusFilter::Missing => api.status == MappingStatus::Missing,
                    ApiStatusFilter::Unknown => false,
                };
                if !status_ok {
                    return false;
                }
                if sym_query.is_empty() {
                    return true;
                }
                api.display_symbol()
                    .to_ascii_lowercase()
                    .contains(&sym_query)
                    || api.shown.to_ascii_lowercase().contains(&sym_query)
                    || api.notes.to_ascii_lowercase().contains(&sym_query)
            })
            .collect();

        let filtered_unknown_classes: Vec<_> = record
            .unknown
            .iter()
            .filter(|u| {
                sym_query.is_empty()
                    || u.class.to_ascii_lowercase().contains(&sym_query)
                    || u.members
                        .iter()
                        .any(|m| m.to_ascii_lowercase().contains(&sym_query))
            })
            .collect();

        let filtered_unknown_mixins: Vec<_> = record
            .unknown_mixins
            .iter()
            .filter(|m| sym_query.is_empty() || m.to_ascii_lowercase().contains(&sym_query))
            .collect();

        let api_tabs = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rem(6.0))
            .child(
                FilterChip::new("api-all", format!("All ({})", record.mapped.len()))
                    .selected(self.api_status_filter == ApiStatusFilter::All)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.api_status_filter = ApiStatusFilter::All;
                        cx.notify();
                    })),
            )
            .child(
                FilterChip::new("api-direct", format!("Direct ({direct})"))
                    .selected(self.api_status_filter == ApiStatusFilter::Direct)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.api_status_filter = ApiStatusFilter::Direct;
                        cx.notify();
                    })),
            )
            .child(
                FilterChip::new("api-partial", format!("Partial ({partial})"))
                    .selected(self.api_status_filter == ApiStatusFilter::Partial)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.api_status_filter = ApiStatusFilter::Partial;
                        cx.notify();
                    })),
            )
            .child(
                FilterChip::new("api-missing", format!("Missing ({missing})"))
                    .selected(self.api_status_filter == ApiStatusFilter::Missing)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.api_status_filter = ApiStatusFilter::Missing;
                        cx.notify();
                    })),
            )
            .child(
                FilterChip::new("api-unknown", format!("Unknown ({unknown_total})"))
                    .selected(self.api_status_filter == ApiStatusFilter::Unknown)
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.api_status_filter = ApiStatusFilter::Unknown;
                        cx.notify();
                    })),
            );

        let showing_unknown = self.api_status_filter == ApiStatusFilter::Unknown;
        let api_body = if showing_unknown {
            if filtered_unknown_classes.is_empty() && filtered_unknown_mixins.is_empty() {
                div()
                    .p(rem(12.0))
                    .rounded(rem(10.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                    .text_size(rem(12.5))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(if unknown_total == 0 {
                        "No unknown classes or mixin targets for this mod."
                    } else {
                        "No unknown classes or mixin targets match this search."
                    })
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .when(!filtered_unknown_classes.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(rem(6.0))
                                .child(
                                    div()
                                        .text_size(rem(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(ColorRole::ON_SURFACE))
                                        .child(format!(
                                            "Unknown Classes / APIs ({})",
                                            filtered_unknown_classes.len()
                                        )),
                                )
                                .children(filtered_unknown_classes.into_iter().map(|u| {
                                    let members_text = if u.members.is_empty() {
                                        "used as a type".to_string()
                                    } else {
                                        u.members.join(", ")
                                    };
                                    div()
                                        .p(rem(8.0))
                                        .rounded(rem(8.0))
                                        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                                        .border_1()
                                        .border_color(color(ColorRole::OUTLINE_VARIANT))
                                        .flex()
                                        .flex_col()
                                        .gap(rem(2.0))
                                        .child(
                                            div()
                                                .font_family("monospace")
                                                .text_size(rem(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(color(ColorRole::ON_SURFACE))
                                                .child(u.class.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(rem(11.5))
                                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                                .child(members_text),
                                        )
                                })),
                        )
                    })
                    .when(!filtered_unknown_mixins.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(rem(6.0))
                                .child(
                                    div()
                                        .text_size(rem(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(ColorRole::ON_SURFACE))
                                        .child(format!(
                                            "Unknown Mixin Targets ({})",
                                            filtered_unknown_mixins.len()
                                        )),
                                )
                                .children(filtered_unknown_mixins.into_iter().map(|m| {
                                    div()
                                        .px(rem(10.0))
                                        .py(rem(6.0))
                                        .rounded(rem(8.0))
                                        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                                        .border_1()
                                        .border_color(color(ColorRole::OUTLINE_VARIANT))
                                        .flex()
                                        .items_center()
                                        .gap(rem(6.0))
                                        .child(detail_pill(
                                            "mixin",
                                            ColorRole::TERTIARY_CONTAINER,
                                            ColorRole::ON_TERTIARY_CONTAINER,
                                        ))
                                        .child(
                                            div()
                                                .font_family("monospace")
                                                .text_size(rem(12.0))
                                                .text_color(color(ColorRole::ON_SURFACE))
                                                .child(m.clone()),
                                        )
                                })),
                        )
                    })
                    .into_any_element()
            }
        } else if filtered_mapped.is_empty() {
            div()
                .p(rem(12.0))
                .rounded(rem(10.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .text_size(rem(12.5))
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child("No mapped API entries match this filter.")
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(rem(6.0))
                .children(filtered_mapped.into_iter().map(render_mapped_api_row))
                .into_any_element()
        };

        let mapped_section = div()
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .child(
                div()
                    .text_size(rem(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(if showing_unknown {
                        "Unknown APIs & Mixins"
                    } else {
                        "Mapped APIs"
                    }),
            )
            .child(api_tabs)
            .child(
                SearchField::new(&self.symbol_search_input)
                    .id("detail-symbol-search")
                    .density(SearchFieldDensity::Compact),
            )
            .child(api_body);

        // 4. Collapsible Detail Sections (Unknown classes, Unknown mixins, Compat mixins, Bundled JARs)
        let unknown_classes_body = div()
            .flex()
            .flex_col()
            .gap(rem(6.0))
            .children(record.unknown.iter().map(|u| {
                let members_text = if u.members.is_empty() {
                    "used as a type".to_string()
                } else {
                    u.members.join(", ")
                };
                div()
                    .p(rem(8.0))
                    .rounded(rem(8.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .flex()
                    .flex_col()
                    .gap(rem(2.0))
                    .child(
                        div()
                            .font_family("monospace")
                            .text_size(rem(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(u.class.clone()),
                    )
                    .child(
                        div()
                            .text_size(rem(11.5))
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(members_text),
                    )
            }));

        let unknown_mixins_body = div()
            .flex()
            .flex_col()
            .gap(rem(4.0))
            .children(record.unknown_mixins.iter().map(|m| {
                div()
                    .px(rem(8.0))
                    .py(rem(4.0))
                    .rounded(rem(6.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .font_family("monospace")
                    .text_size(rem(12.0))
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(m.clone())
            }));

        let compat_mixins_body = div()
            .flex()
            .flex_col()
            .gap(rem(4.0))
            .children(record.compat_mixins.iter().map(|m| {
                div()
                    .px(rem(8.0))
                    .py(rem(4.0))
                    .rounded(rem(6.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .font_family("monospace")
                    .text_size(rem(12.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(m.clone())
            }));

        let bundled_body = div()
            .flex()
            .flex_wrap()
            .gap(rem(6.0))
            .children(record.bundled.iter().map(|b| {
                div()
                    .px(rem(8.0))
                    .py(rem(4.0))
                    .rounded(rem(8.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .font_family("monospace")
                    .text_size(rem(11.5))
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(b.clone())
            }));

        let collapsible_sections = div()
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .child(accordion_section(
                "acc-unknown-classes",
                format!("Not in the library yet ({} classes)", record.unknown.len()),
                self.accordion.unknown_classes,
                cx.listener(|this, _, _, cx| {
                    this.accordion.unknown_classes = !this.accordion.unknown_classes;
                    cx.notify();
                }),
                unknown_classes_body,
            ))
            .child(accordion_section(
                "acc-unknown-mixins",
                format!(
                    "Mixin targets not in the library yet ({})",
                    record.unknown_mixins.len()
                ),
                self.accordion.unknown_mixins,
                cx.listener(|this, _, _, cx| {
                    this.accordion.unknown_mixins = !this.accordion.unknown_mixins;
                    cx.notify();
                }),
                unknown_mixins_body,
            ))
            .child(accordion_section(
                "acc-compat-mixins",
                format!(
                    "Mixins into other mods ({}, not counted)",
                    record.compat_mixins.len()
                ),
                self.accordion.compat_mixins,
                cx.listener(|this, _, _, cx| {
                    this.accordion.compat_mixins = !this.accordion.compat_mixins;
                    cx.notify();
                }),
                compat_mixins_body,
            ))
            .when(!record.bundled.is_empty(), |el| {
                el.child(accordion_section(
                    "acc-bundled-jars",
                    format!("Bundled JARs ({})", record.bundled.len()),
                    self.accordion.bundled_jars,
                    cx.listener(|this, _, _, cx| {
                        this.accordion.bundled_jars = !this.accordion.bundled_jars;
                        cx.notify();
                    }),
                    bundled_body,
                ))
            });

        // 5. Integrity, License & External Links Footer
        let footer = render_integrity_license_footer(&record, l_bg, l_fg);

        let detail_scroll = self.detail_scroll.clone();
        div()
            .id("mod-detail-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.detail_scroll)
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.start_or_toggle_autoscroll(detail_scroll.clone(), event.position, cx);
                }),
            )
            .bg(color(ColorRole::SURFACE))
            .p(rem(18.0))
            .flex()
            .flex_col()
            .gap(rem(16.0))
            .when(record.obfuscated, |el| {
                el.child(notice_banner(
                    "obfuscated-jar-notice",
                    NoticeKind::Danger,
                    "Obfuscated JAR detected: most classes have one- or two-letter names, so Hopper marks this mod as Can't port.",
                ))
            })
            .child(header)
            .children(rewrite_cards)
            .child(coverage_section)
            .child(MaterialDivider::new("detail-mid-divider"))
            .child(mapped_section)
            .child(MaterialDivider::new("detail-sections-divider"))
            .child(collapsible_sections)
            .child(MaterialDivider::new("detail-footer-divider"))
            .child(footer)
            .into_any_element()
    }
}

fn render_existing_rewrite_card(idx: usize, rewrite: &ExistingRewrite) -> impl IntoElement {
    let url = rewrite.registry_url();
    let mut meta_parts = Vec::new();
    if !rewrite.ported_by.trim().is_empty() {
        meta_parts.push(format!("Ported by {}", rewrite.ported_by));
    }
    if !rewrite.builds.trim().is_empty() {
        meta_parts.push(format!("Builds: {}", rewrite.builds));
    }
    if !rewrite.tested.trim().is_empty() {
        meta_parts.push(format!("Tested: {}", rewrite.tested));
    }
    let meta_line = meta_parts.join(" • ");

    div()
        .p(rem(12.0))
        .rounded(rem(12.0))
        .bg(color(ColorRole::TERTIARY_CONTAINER))
        .border_1()
        .border_color(color(ColorRole::TERTIARY))
        .flex()
        .flex_col()
        .gap(rem(6.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(rem(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(rem(8.0))
                        .child(detail_pill(
                            "Already on Horizon",
                            ColorRole::TERTIARY,
                            ColorRole::ON_TERTIARY,
                        ))
                        .child(
                            div()
                                .text_size(rem(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(ColorRole::ON_TERTIARY_CONTAINER))
                                .child(rewrite.display_name().to_string()),
                        ),
                )
                .child(
                    material_button(
                        ("visit-rewrite-btn", idx),
                        ButtonVariant::Filled,
                    )
                    .button_size(ButtonSize::ExtraSmall)
                    .icon(sym_icon("open_in_new"))
                    .on_click(move |_, _, _| {
                        let _ = open::that(&url);
                    })
                    .child("Visit Existing Rewrite"),
                ),
        )
        .when(!meta_line.is_empty(), |el| {
            el.child(
                div()
                    .text_size(rem(11.5))
                    .text_color(color(ColorRole::ON_TERTIARY_CONTAINER))
                    .child(meta_line),
            )
        })
        .when(!rewrite.notes.trim().is_empty(), |el| {
            el.child(
                div()
                    .text_size(rem(12.0))
                    .text_color(color(ColorRole::ON_TERTIARY_CONTAINER))
                    .child(rewrite.notes.clone()),
            )
        })
}

fn render_mapped_api_row(api: &MappedApi) -> impl IntoElement {
    let (s_bg, s_fg) = status_roles(api.status);
    let is_mixin = api.via == "mixin";

    div()
        .p(rem(10.0))
        .rounded(rem(10.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
        .border_1()
        .border_color(color(ColorRole::OUTLINE_VARIANT))
        .flex()
        .flex_col()
        .gap(rem(4.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(rem(6.0))
                .child(detail_pill(api.status.label(), s_bg, s_fg))
                .when(is_mixin, |el| {
                    el.child(detail_pill(
                        "mixin",
                        ColorRole::TERTIARY_CONTAINER,
                        ColorRole::ON_TERTIARY_CONTAINER,
                    ))
                })
                .child(
                    div()
                        .font_family("monospace")
                        .text_size(rem(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(api.display_symbol()),
                )
                .child(
                    div()
                        .text_size(rem(12.0))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("→"),
                )
                .child(
                    div()
                        .font_family("monospace")
                        .text_size(rem(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(ColorRole::PRIMARY))
                        .child(api.shown.clone()),
                ),
        )
        .when(!api.notes.trim().is_empty(), |el| {
            el.child(
                div()
                    .text_size(rem(12.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(api.notes.clone()),
            )
        })
}

fn accordion_section(
    id: &'static str,
    title: String,
    expanded: bool,
    on_toggle: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    body: impl IntoElement,
) -> impl IntoElement {
    div()
        .rounded(rem(12.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
        .border_1()
        .border_color(color(ColorRole::OUTLINE_VARIANT))
        .flex()
        .flex_col()
        .child(
            div()
                .id(id)
                .px(rem(12.0))
                .py(rem(10.0))
                .cursor_pointer()
                .on_click(on_toggle)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(rem(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(rem(12.0))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(if expanded { "Hide" } else { "Show" }),
                ),
        )
        .when(expanded, |el| el.child(div().px(rem(12.0)).pb(rem(12.0)).child(body)))
}

fn render_integrity_license_footer(
    record: &ModScanRecord,
    l_bg: ColorRole,
    l_fg: ColorRole,
) -> impl IntoElement {
    let modrinth_url = record.manifest.effective_modrinth_url();
    let release_url = record.manifest.effective_release_url();
    let api_url = record.manifest.effective_api_version_url();
    let source_url = record.manifest.source_url.clone();

    let sha1_badge_roles = if record.sha1.is_verified() {
        (ColorRole::PRIMARY_CONTAINER, ColorRole::ON_PRIMARY_CONTAINER)
    } else if record.sha1.scanned_sha1.is_some() {
        (ColorRole::ERROR_CONTAINER, ColorRole::ON_ERROR_CONTAINER)
    } else {
        (
            ColorRole::SURFACE_CONTAINER_HIGH,
            ColorRole::ON_SURFACE_VARIANT,
        )
    };

    div()
        .flex()
        .flex_col()
        .gap(rem(12.0))
        .child(
            // License Card
            div()
                .p(rem(12.0))
                .rounded(rem(12.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .flex()
                .flex_col()
                .gap(rem(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(rem(8.0))
                        .child(
                            div()
                                .text_size(rem(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child("License"),
                        )
                        .child(detail_pill(record.license.verdict.label(), l_bg, l_fg))
                        .child(
                            div()
                                .font_family("monospace")
                                .text_size(rem(11.5))
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(if record.license.spdx_id.is_empty() {
                                    "Unspecified".to_string()
                                } else {
                                    record.license.spdx_id.clone()
                                }),
                        ),
                )
                .child(
                    div()
                        .text_size(rem(12.0))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(record.license.reason.clone()),
                ),
        )
        .child(
            // SHA-1 Integrity Card
            div()
                .p(rem(12.0))
                .rounded(rem(12.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .flex()
                .flex_col()
                .gap(rem(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(rem(8.0))
                        .child(
                            div()
                                .text_size(rem(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child("SHA-1 Integrity"),
                        )
                        .child(detail_pill(
                            record.sha1.status_label(),
                            sha1_badge_roles.0,
                            sha1_badge_roles.1,
                        )),
                )
                .child(sha1_row("Manifest SHA-1", &record.sha1.input_sha1))
                .child(sha1_row(
                    "Modrinth SHA-1",
                    record.sha1.modrinth_sha1.as_deref().unwrap_or("—"),
                ))
                .child(sha1_row(
                    "Scanned JAR SHA-1",
                    record.sha1.scanned_sha1.as_deref().unwrap_or("—"),
                )),
        )
        .when(
            !modrinth_url.is_empty()
                || !release_url.is_empty()
                || !source_url.is_empty()
                || !api_url.is_empty(),
            |el| {
                el.child(
                    // External Links Row
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(rem(8.0))
                        .when(!modrinth_url.is_empty(), |row| {
                            row.child(link_button("link-modrinth", "Modrinth Project", modrinth_url))
                        })
                        .when(!release_url.is_empty(), |row| {
                            row.child(link_button("link-release", "Exact Release", release_url))
                        })
                        .when(!source_url.is_empty(), |row| {
                            row.child(link_button("link-source", "Source Repository", source_url))
                        })
                        .when(!api_url.is_empty(), |row| {
                            row.child(link_button("link-api", "Modrinth API JSON", api_url))
                        }),
                )
            },
        )
}

fn sha1_row(label: &str, value: &str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(rem(8.0))
        .child(
            div()
                .w(rem(120.0))
                .text_size(rem(11.5))
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(label.to_string()),
        )
        .child(
            div()
                .font_family("monospace")
                .text_size(rem(11.5))
                .text_color(color(ColorRole::ON_SURFACE))
                .child(if value.is_empty() { "—" } else { value }.to_string()),
        )
}

fn link_button(id: &'static str, label: &'static str, url: String) -> impl IntoElement {
    material_button(id, ButtonVariant::Outlined)
        .button_size(ButtonSize::ExtraSmall)
        .icon(sym_icon("open_in_new"))
        .on_click(move |_, _, _| {
            let _ = open::that(&url);
        })
        .child(label)
}

fn detail_pill(label: &str, bg_role: ColorRole, fg_role: ColorRole) -> impl IntoElement {
    div()
        .px(rem(8.0))
        .py(rem(2.0))
        .rounded_full()
        .bg(color(bg_role))
        .text_size(rem(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(fg_role))
        .child(label.to_string())
}

fn legend_dot(label: &str, count: usize, role: ColorRole) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(rem(5.0))
        .child(div().size(px(8.0)).rounded_full().bg(color(role)))
        .child(
            div()
                .text_size(rem(11.5))
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(format!("{label}: {count}")),
        )
}
