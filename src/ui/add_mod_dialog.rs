//! Material 3 Expressive modal dialog for adding custom mods via Modrinth, Direct URL, Local JARs, or CSV/JSON manifest file.

use super::{ModScanApp, SnackbarNotice, sym_icon};
use gpui::{
    Context, Entity, IntoElement, PathPromptOptions, SharedString, Styled, Window, div, prelude::*,
};
use gpui_kit::base::input::InputState;
use gpui_kit_material::color::ColorRole;
use gpui_kit_material::prelude::*;
use modscan_md3e::custom_mod::{
    CustomModSource, add_and_scan_custom_batch, parse_jar_paths_input,
};
use modscan_md3e::model::{TargetKind, load_existing_rewrites};
use modscan_md3e::storage::save_scan_cache_atomic;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddModMode {
    #[default]
    Modrinth,
    DirectUrl,
    LocalJar,
    ImportFile,
}

impl AddModMode {
    pub fn id(self) -> &'static str {
        match self {
            AddModMode::Modrinth => "modrinth",
            AddModMode::DirectUrl => "direct_url",
            AddModMode::LocalJar => "local_jar",
            AddModMode::ImportFile => "import_file",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "direct_url" => AddModMode::DirectUrl,
            "local_jar" => AddModMode::LocalJar,
            "import_file" => AddModMode::ImportFile,
            _ => AddModMode::Modrinth,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddModLoaderPref {
    #[default]
    Auto,
    Fabric,
    NeoForge,
}

impl AddModLoaderPref {
    pub fn id(self) -> &'static str {
        match self {
            AddModLoaderPref::Auto => "auto",
            AddModLoaderPref::Fabric => "fabric",
            AddModLoaderPref::NeoForge => "neoforge",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "fabric" => AddModLoaderPref::Fabric,
            "neoforge" => AddModLoaderPref::NeoForge,
            _ => AddModLoaderPref::Auto,
        }
    }

    pub fn as_option(self) -> Option<String> {
        match self {
            AddModLoaderPref::Auto => None,
            AddModLoaderPref::Fabric => Some("fabric".into()),
            AddModLoaderPref::NeoForge => Some("neoforge".into()),
        }
    }
}

pub struct AddModDialogState {
    pub open: bool,
    pub mode: AddModMode,
    pub loader_pref: AddModLoaderPref,
    pub busy: bool,
    pub status_text: Option<String>,
    pub error: Option<String>,

    pub modrinth_input: Entity<InputState>,
    pub url_input: Entity<InputState>,
    pub jar_path_input: Entity<InputState>,
    pub manifest_path_input: Entity<InputState>,
    pub title_input: Entity<InputState>,
    pub selected_jars: Vec<PathBuf>,
}

impl AddModDialogState {
    pub fn new(window: &mut Window, cx: &mut Context<ModScanApp>) -> Self {
        let modrinth_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("e.g. sodium, lithium, or https://modrinth.com/mod/iris")
        });
        let url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://example.com/mods/my-mod-1.0.0.jar")
        });
        let jar_path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Path(s) separated by ';' (or click Browse to pick multiple JARs)")
        });
        let manifest_path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Path to a .csv or .json audit manifest (e.g. modrinth-side-audit.csv)")
        });
        let title_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Optional (auto-detected from JAR metadata)")
        });

        Self {
            open: false,
            mode: AddModMode::Modrinth,
            loader_pref: AddModLoaderPref::Auto,
            busy: false,
            status_text: None,
            error: None,
            modrinth_input,
            url_input,
            jar_path_input,
            manifest_path_input,
            title_input,
            selected_jars: Vec::new(),
        }
    }
}

impl ModScanApp {
    pub fn open_add_mod_dialog(&mut self, cx: &mut Context<Self>) {
        self.add_dialog.open = true;
        self.add_dialog.error = None;
        self.add_dialog.status_text = None;
        cx.notify();
    }

    pub fn close_add_mod_dialog(&mut self, cx: &mut Context<Self>) {
        if self.add_dialog.busy {
            return;
        }
        self.add_dialog.open = false;
        self.add_dialog.error = None;
        self.add_dialog.status_text = None;
        cx.notify();
    }

    pub fn browse_local_jars(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Select one or more Minecraft mod .jar files".into()),
        });
        let jar_input = self.add_dialog.jar_path_input.clone();
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && !paths.is_empty()
            {
                let joined = paths
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join("; ");
                let _ = cx.update(|window, cx| {
                    jar_input.update(cx, |input, cx| {
                        input.set_value(joined, window, cx);
                    });
                    let _ = this.update(cx, |app, cx| {
                        app.add_dialog.selected_jars = paths;
                        app.add_dialog.error = None;
                        cx.notify();
                    });
                });
            }
        })
        .detach();
    }

    pub fn browse_manifest_in_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select a .csv or .json mod manifest file".into()),
        });
        let manifest_input = self.add_dialog.manifest_path_input.clone();
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.into_iter().next()
            {
                let text = path.to_string_lossy().to_string();
                let _ = cx.update(|window, cx| {
                    manifest_input.update(cx, |input, cx| {
                        input.set_value(text, window, cx);
                    });
                    let _ = this.update(cx, |app, cx| {
                        app.add_dialog.error = None;
                        cx.notify();
                    });
                });
            }
        })
        .detach();
    }

    pub fn clear_selected_jars(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_dialog.selected_jars.clear();
        self.add_dialog
            .jar_path_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    pub fn submit_add_mod(&mut self, cx: &mut Context<Self>) {
        if self.add_dialog.busy {
            return;
        }

        if self.add_dialog.mode == AddModMode::ImportFile {
            let raw = self
                .add_dialog
                .manifest_path_input
                .read(cx)
                .value()
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
            if raw.is_empty() {
                self.add_dialog.error =
                    Some("Choose or enter a .csv or .json manifest file path.".into());
                cx.notify();
                return;
            }
            match self.import_manifest_file(std::path::Path::new(&raw), cx) {
                Ok(_) => {
                    self.add_dialog.open = false;
                    self.add_dialog.error = None;
                    self.add_dialog.status_text = None;
                    cx.notify();
                }
                Err(err) => {
                    self.add_dialog.error = Some(format!("{err:#}"));
                    cx.notify();
                }
            }
            return;
        }

        let source = match self.add_dialog.mode {
            AddModMode::Modrinth => {
                let raw = self
                    .add_dialog
                    .modrinth_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                if raw.is_empty() {
                    self.add_dialog.error =
                        Some("Enter a Modrinth URL, project slug, or project ID.".into());
                    cx.notify();
                    return;
                }
                CustomModSource::Modrinth {
                    input: raw,
                    preferred_loader: self.add_dialog.loader_pref.as_option(),
                }
            }
            AddModMode::DirectUrl => {
                let url = self
                    .add_dialog
                    .url_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                if url.is_empty() {
                    self.add_dialog.error = Some("Enter a direct .jar download URL.".into());
                    cx.notify();
                    return;
                }
                let title = non_empty(self.add_dialog.title_input.read(cx).value().as_ref());
                CustomModSource::DirectUrl {
                    url,
                    title,
                    license: None,
                }
            }
            AddModMode::LocalJar => {
                let raw = self.add_dialog.jar_path_input.read(cx).value().to_string();
                let parsed_paths = parse_jar_paths_input(&raw);
                let jar_paths = if !parsed_paths.is_empty() {
                    parsed_paths
                } else {
                    self.add_dialog.selected_jars.clone()
                };
                if jar_paths.is_empty() {
                    self.add_dialog.error =
                        Some("Choose or enter one or more local .jar file paths.".into());
                    cx.notify();
                    return;
                }
                if jar_paths.len() == 1 {
                    let title = non_empty(self.add_dialog.title_input.read(cx).value().as_ref());
                    CustomModSource::LocalJar {
                        path: jar_paths.into_iter().next().unwrap(),
                        title,
                        license: None,
                    }
                } else {
                    CustomModSource::LocalJars {
                        paths: jar_paths,
                        license: None,
                    }
                }
            }
            AddModMode::ImportFile => unreachable!(),
        };

        let status_label = match &source {
            CustomModSource::Modrinth { .. } => {
                "Fetching release from Modrinth and scanning with Hopper...".to_string()
            }
            CustomModSource::DirectUrl { .. } => {
                "Downloading JAR and scanning with Hopper...".to_string()
            }
            CustomModSource::LocalJar { .. } => {
                "Reading local JAR and scanning with Hopper...".to_string()
            }
            CustomModSource::LocalJars { paths, .. } => {
                format!("Scanning {} local JARs in parallel with Hopper...", paths.len())
            }
        };

        self.add_dialog.busy = true;
        self.add_dialog.error = None;
        self.add_dialog.status_text = Some(status_label);
        cx.notify();

        let paths = self.paths.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = add_and_scan_custom_batch(&paths, source);
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                match rx.try_recv() {
                    Ok(Ok(batch)) => {
                        let _ = this.update(cx, |app, cx| {
                            if let Some((sha, date)) = batch.hopper_commit {
                                app.horizon_cache.hopper_commit = sha.clone();
                                app.horizon_cache.hopper_commit_date = date.clone();
                                app.sunrise_cache.hopper_commit = sha;
                                app.sunrise_cache.hopper_commit_date = date;
                            }
                            if batch.library_entry_count > 0 {
                                app.horizon_cache.library_entry_count = batch.library_entry_count;
                                app.sunrise_cache.library_entry_count = batch.library_entry_count;
                            }

                            let count = batch.added.len();
                            let err_count = batch.errors.len();
                            let first_slug = batch.added.first().map(|a| a.manifest.slug.clone());
                            let single_summary = if count == 1 {
                                let a = &batch.added[0];
                                Some(format!(
                                    "Added & scanned '{}' ({} on Horizon • {} on Sunrise)",
                                    a.manifest.title,
                                    a.horizon.verdict.label(),
                                    a.sunrise.verdict.label()
                                ))
                            } else {
                                None
                            };

                            for added in batch.added {
                                let slug = added.manifest.slug.clone();
                                if let Some(existing) =
                                    app.manifest.iter_mut().find(|m| m.slug == slug)
                                {
                                    *existing = added.manifest.clone();
                                } else {
                                    app.manifest.push(added.manifest.clone());
                                }
                                upsert_scan_record(&mut app.horizon_cache.mods, added.horizon);
                                upsert_scan_record(&mut app.sunrise_cache.mods, added.sunrise);
                            }

                            let _ = save_scan_cache_atomic(
                                &app.paths.scan_cache_path(TargetKind::Horizon),
                                &app.horizon_cache,
                            );
                            let _ = save_scan_cache_atomic(
                                &app.paths.scan_cache_path(TargetKind::Sunrise),
                                &app.sunrise_cache,
                            );

                            app.existing_rewrites =
                                load_existing_rewrites(&app.paths.hopper_ports_dir());

                            app.add_dialog.busy = false;
                            app.add_dialog.status_text = None;
                            app.add_dialog.error = None;
                            app.add_dialog.open = false;
                            app.add_dialog.selected_jars.clear();

                            if let Some(slug) = first_slug {
                                app.selected_slug = Some(slug);
                            }
                            app.recompute_diffs();
                            app.recompute_filtered(cx);
                            app.recompute_catalog(cx);

                            let message = if let Some(msg) = single_summary {
                                msg
                            } else if err_count > 0 {
                                format!(
                                    "Added & scanned {count} JARs ({err_count} failed to scan)"
                                )
                            } else {
                                format!("Added & scanned {count} local JARs")
                            };
                            app.snackbar = Some(SnackbarNotice {
                                message,
                                retry_update: false,
                            });
                            cx.notify();
                        });
                        break;
                    }
                    Ok(Err(err)) => {
                        let _ = this.update(cx, |app, cx| {
                            app.add_dialog.busy = false;
                            app.add_dialog.status_text = None;
                            app.add_dialog.error = Some(format!("{err:#}"));
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => continue,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = this.update(cx, |app, cx| {
                            app.add_dialog.busy = false;
                            app.add_dialog.status_text = None;
                            app.add_dialog.error =
                                Some("Background scan worker terminated unexpectedly.".into());
                            cx.notify();
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub fn render_add_mod_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dialog_state = &self.add_dialog;
        let busy = dialog_state.busy;
        let mode = dialog_state.mode;

        let mode_switch = ConnectedButtonGroup::new("add-mod-mode-switch", "Mod source type")
            .segmented()
            .options([
                ("modrinth", "Modrinth"),
                ("direct_url", "Direct URL"),
                ("local_jar", "Local JARs"),
                ("import_file", "CSV / JSON"),
            ])
            .selected(mode.id())
            .on_change(cx.listener(|this, val: &SharedString, _, cx| {
                if !this.add_dialog.busy {
                    this.add_dialog.mode = AddModMode::from_id(val.as_ref());
                    this.add_dialog.error = None;
                    cx.notify();
                }
            }));

        let mode_fields = match mode {
            AddModMode::Modrinth => {
                let loader_switch =
                    ConnectedButtonGroup::new("add-mod-loader-pref", "Preferred loader")
                        .segmented()
                        .options([("auto", "Auto"), ("fabric", "Fabric"), ("neoforge", "NeoForge")])
                        .selected(dialog_state.loader_pref.id())
                        .on_change(cx.listener(|this, val: &SharedString, _, cx| {
                            if !this.add_dialog.busy {
                                this.add_dialog.loader_pref =
                                    AddModLoaderPref::from_id(val.as_ref());
                                cx.notify();
                            }
                        }));

                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .child(
                        TextField::new("add-modrinth-input", &dialog_state.modrinth_input)
                            .variant(TextFieldVariant::Outlined)
                            .label("Modrinth URL, slug, or project ID")
                            .supporting_text(
                                "Accepts project slugs, project/version IDs, or full modrinth.com links.",
                            )
                            .disabled(busy),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(rem(10.0))
                            .child(
                                div()
                                    .text_size(rem(12.5))
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child("Preferred loader"),
                            )
                            .child(loader_switch),
                    )
            }
            AddModMode::DirectUrl => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(rem(12.0))
                .child(
                    TextField::new("add-direct-url-input", &dialog_state.url_input)
                        .variant(TextFieldVariant::Outlined)
                        .input_type(TextFieldInputType::Url)
                        .label("Direct .jar download URL")
                        .supporting_text(
                            "Downloads, hashes (SHA-1), caches, and scans the JAR in-process.",
                        )
                        .disabled(busy),
                )
                .child(
                    TextField::new("add-url-title-input", &dialog_state.title_input)
                        .variant(TextFieldVariant::Outlined)
                        .label("Display name (optional)")
                        .disabled(busy),
                ),
            AddModMode::LocalJar => {
                let picked_count = dialog_state.selected_jars.len();
                let multi_badge = if picked_count > 1 {
                    Some(
                        div()
                            .px(rem(10.0))
                            .py(rem(6.0))
                            .rounded(rem(8.0))
                            .bg(color(ColorRole::SECONDARY_CONTAINER))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(rem(8.0))
                            .child(
                                div()
                                    .text_size(rem(12.0))
                                    .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                                    .child(format!(
                                        "{picked_count} JAR files selected for batch scan"
                                    )),
                            )
                            .child(
                                material_button("clear-jars-btn", ButtonVariant::Text)
                                    .button_size(ButtonSize::ExtraSmall)
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_selected_jars(window, cx);
                                    }))
                                    .child("Clear"),
                            ),
                    )
                } else {
                    None
                };

                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_start()
                            .gap(rem(8.0))
                            .child(
                                div().flex_1().min_w_0().child(
                                    TextField::new(
                                        "add-local-jar-input",
                                        &dialog_state.jar_path_input,
                                    )
                                    .variant(TextFieldVariant::Outlined)
                                    .label("Local .jar file path(s)")
                                    .supporting_text(
                                        "Select multiple .jar files with Browse or separate paths with ';'.",
                                    )
                                    .disabled(busy),
                                ),
                            )
                            .child(
                                div().pt(rem(6.0)).child(
                                    material_button("browse-jar-btn", ButtonVariant::Tonal)
                                        .icon(sym_icon("folder_open"))
                                        .disabled(busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.browse_local_jars(window, cx);
                                        }))
                                        .child("Browse"),
                                ),
                            ),
                    )
                    .children(multi_badge)
                    .when(picked_count <= 1, |el| {
                        el.child(
                            TextField::new("add-jar-title-input", &dialog_state.title_input)
                                .variant(TextFieldVariant::Outlined)
                                .label("Display name (optional, single JAR)")
                                .disabled(busy),
                        )
                    })
            }
            AddModMode::ImportFile => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(rem(12.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap(rem(8.0))
                        .child(
                            div().flex_1().min_w_0().child(
                                TextField::new(
                                    "add-manifest-file-input",
                                    &dialog_state.manifest_path_input,
                                )
                                .variant(TextFieldVariant::Outlined)
                                .label("CSV or JSON manifest file")
                                .supporting_text(
                                    "Supports Modrinth audit CSVs (e.g. modrinth-side-audit.csv) and JSON manifests; starts downloading & scanning automatically.",
                                )
                                .disabled(busy),
                            ),
                        )
                        .child(
                            div().pt(rem(6.0)).child(
                                material_button("browse-manifest-btn", ButtonVariant::Tonal)
                                    .icon(sym_icon("upload_file"))
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_manifest_in_dialog(window, cx);
                                    }))
                                    .child("Browse"),
                            ),
                        ),
                ),
        };

        let progress_block = dialog_state.status_text.as_ref().map(|status| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(rem(6.0))
                .child(indeterminate_progress("add-mod-progress", cx))
                .child(
                    div()
                        .text_size(rem(12.0))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(status.clone()),
                )
        });

        let error_block = dialog_state
            .error
            .as_ref()
            .map(|err| notice_banner("add-mod-error", NoticeKind::Danger, err.clone()));

        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .child(mode_switch)
            .child(mode_fields)
            .children(progress_block)
            .children(error_block);

        let submit_label = if busy {
            "Scanning..."
        } else if mode == AddModMode::ImportFile {
            "Import & Scan"
        } else {
            "Add & Scan"
        };

        let dismiss_view = cx.entity();
        MaterialDialog::new("add-mod-dialog")
            .modal(dialog_state.open)
            .size(DialogSize::Medium)
            .icon(sym_icon("add_circle"))
            .headline("Add mods to scan")
            .supporting_text(
                "Import Fabric or NeoForge mods from Modrinth, a direct URL, local JARs, or a CSV/JSON audit manifest to evaluate both Horizon and Sunrise.",
            )
            .content(body)
            .action(
                material_button("add-mod-cancel", ButtonVariant::Text)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_add_mod_dialog(cx);
                    }))
                    .child("Cancel"),
            )
            .action(
                material_button("add-mod-submit", ButtonVariant::Filled)
                    .icon(sym_icon(if mode == AddModMode::ImportFile {
                        "upload_file"
                    } else {
                        "add"
                    }))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.submit_add_mod(cx);
                    }))
                    .child(submit_label),
            )
            .on_dismiss(move |_, cx| {
                dismiss_view.update(cx, |this, cx| {
                    this.close_add_mod_dialog(cx);
                });
            })
    }
}

fn non_empty(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn upsert_scan_record(
    list: &mut Vec<modscan_md3e::model::ModScanRecord>,
    record: modscan_md3e::model::ModScanRecord,
) {
    if let Some(existing) = list
        .iter_mut()
        .find(|m| m.manifest.slug == record.manifest.slug)
    {
        *existing = record;
    } else {
        list.push(record);
    }
}
