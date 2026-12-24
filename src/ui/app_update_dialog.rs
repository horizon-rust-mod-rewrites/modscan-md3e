//! Material 3 Expressive modal dialog and controller for updating ModScan MD3E from
//! GitHub Releases published by GitHub Actions.

use super::{ModScanApp, sym_icon};
use gpui::{Context, FontWeight, IntoElement, Styled, Window, div, prelude::*};
use gpui_kit_material::color::ColorRole;
use gpui_kit_material::prelude::*;
use modscan_md3e::app_updater::{
    AppUpdateProgress, BuildInfo, GITHUB_RELEASES_WEB_URL, UpdateAvailability, UpdateCheckResult,
    check_for_app_update, current_platform_target, run_app_update_install,
    spawn_restarted_executable,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub enum AppUpdateStatus {
    #[default]
    Idle,
    Checking,
    Checked,
    Downloading {
        downloaded: u64,
        total: u64,
    },
    Verifying,
    Installing,
    Installed {
        executable_path: PathBuf,
        target_label: String,
    },
    Error(String),
}

#[derive(Default)]
pub struct AppUpdateDialogState {
    pub open: bool,
    pub status: AppUpdateStatus,
    pub last_check: Option<UpdateCheckResult>,
    pub cancel_flag: Option<Arc<AtomicBool>>,
}

impl AppUpdateDialogState {
    pub fn is_busy(&self) -> bool {
        matches!(
            self.status,
            AppUpdateStatus::Checking
                | AppUpdateStatus::Downloading { .. }
                | AppUpdateStatus::Verifying
                | AppUpdateStatus::Installing
        )
    }

    pub fn is_downloading(&self) -> bool {
        matches!(self.status, AppUpdateStatus::Downloading { .. })
    }

    pub fn has_update_available(&self) -> bool {
        self.last_check
            .as_ref()
            .is_some_and(|c| c.availability == UpdateAvailability::UpdateAvailable)
    }

    pub fn is_installed(&self) -> bool {
        matches!(self.status, AppUpdateStatus::Installed { .. })
    }
}

impl ModScanApp {
    pub fn open_app_update_dialog(&mut self, cx: &mut Context<Self>) {
        self.app_update.open = true;
        if matches!(
            self.app_update.status,
            AppUpdateStatus::Idle | AppUpdateStatus::Error(_)
        ) {
            self.start_check_app_updates(true, cx);
        } else {
            cx.notify();
        }
    }

    pub fn close_app_update_dialog(&mut self, cx: &mut Context<Self>) {
        if self.app_update.is_busy() {
            return;
        }
        self.app_update.open = false;
        cx.notify();
    }

    pub fn start_check_app_updates(&mut self, user_initiated: bool, cx: &mut Context<Self>) {
        if self.app_update.is_busy() || self.app_update.is_installed() {
            return;
        }

        self.app_update.status = AppUpdateStatus::Checking;
        if user_initiated {
            cx.notify();
        }

        let (tx, rx) = mpsc::channel::<anyhow::Result<UpdateCheckResult>>();
        std::thread::spawn(move || {
            let _ = tx.send(check_for_app_update());
        });

        cx.spawn(async move |this, cx| {
            let result = loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                match rx.try_recv() {
                    Ok(res) => break Some(res),
                    Err(mpsc::TryRecvError::Empty) => continue,
                    Err(mpsc::TryRecvError::Disconnected) => break None,
                }
            };

            let _ = this.update(cx, |app, cx| {
                match result {
                    Some(Ok(check)) => {
                        let notify_label = if !user_initiated
                            && check.availability == UpdateAvailability::UpdateAvailable
                        {
                            Some(check.remote.display_label())
                        } else {
                            None
                        };
                        app.app_update.last_check = Some(check);
                        app.app_update.status = AppUpdateStatus::Checked;
                        if let Some(label) = notify_label {
                            app.show_snackbar(
                                format!(
                                    "App update available from GitHub Actions ({label}). Click Update App in the top bar."
                                ),
                                false,
                                cx,
                            );
                        }
                    }
                    Some(Err(err)) => {
                        if user_initiated {
                            app.app_update.status = AppUpdateStatus::Error(format!("{err:#}"));
                        } else {
                            app.app_update.status = AppUpdateStatus::Idle;
                        }
                    }
                    None => {
                        if user_initiated {
                            app.app_update.status =
                                AppUpdateStatus::Error("Update check thread exited unexpectedly.".into());
                        } else {
                            app.app_update.status = AppUpdateStatus::Idle;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn start_install_app_update(&mut self, cx: &mut Context<Self>) {
        if self.app_update.is_busy() {
            return;
        }
        let Some(check) = self.app_update.last_check.clone() else {
            return;
        };

        let cancel = Arc::new(AtomicBool::new(false));
        self.app_update.cancel_flag = Some(cancel.clone());
        self.app_update.status = AppUpdateStatus::Downloading {
            downloaded: 0,
            total: check.remote.asset_size,
        };
        cx.notify();

        let (tx, rx) = mpsc::channel::<AppUpdateProgress>();
        let paths = self.paths.clone();
        let remote_for_thread = check.remote;
        let target_for_thread = check.target;

        std::thread::spawn(move || {
            run_app_update_install(paths, remote_for_thread, target_for_thread, cancel, tx);
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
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
                                AppUpdateProgress::Stage(_) => {}
                                AppUpdateProgress::Downloading { downloaded, total } => {
                                    app.app_update.status = AppUpdateStatus::Downloading {
                                        downloaded,
                                        total,
                                    };
                                }
                                AppUpdateProgress::Verifying => {
                                    app.app_update.status = AppUpdateStatus::Verifying;
                                }
                                AppUpdateProgress::Installing => {
                                    app.app_update.status = AppUpdateStatus::Installing;
                                }
                                AppUpdateProgress::Installed {
                                    executable_path,
                                    target_label,
                                } => {
                                    app.app_update.cancel_flag = None;
                                    app.app_update.status = AppUpdateStatus::Installed {
                                        executable_path,
                                        target_label: target_label.clone(),
                                    };
                                    app.show_snackbar(
                                        format!(
                                            "Updated to {target_label}. Restart ModScan to apply."
                                        ),
                                        false,
                                        cx,
                                    );
                                    finished = true;
                                }
                                AppUpdateProgress::Cancelled => {
                                    app.app_update.cancel_flag = None;
                                    app.app_update.status = if app.app_update.last_check.is_some() {
                                        AppUpdateStatus::Checked
                                    } else {
                                        AppUpdateStatus::Idle
                                    };
                                    app.show_snackbar("App update cancelled.", false, cx);
                                    finished = true;
                                }
                                AppUpdateProgress::Failed(err) => {
                                    app.app_update.cancel_flag = None;
                                    app.app_update.status = AppUpdateStatus::Error(err);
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
    }

    pub fn cancel_app_update_download(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = &self.app_update.cancel_flag {
            flag.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    pub fn restart_after_app_update(&mut self, cx: &mut Context<Self>) {
        let exe_path = match &self.app_update.status {
            AppUpdateStatus::Installed {
                executable_path, ..
            } => executable_path.clone(),
            _ => return,
        };

        match spawn_restarted_executable(&exe_path) {
            Ok(()) => {
                cx.quit();
            }
            Err(err) => {
                self.app_update.status = AppUpdateStatus::Error(format!(
                    "Update is installed at {}, but automatic restart failed: {err:#}",
                    exe_path.display()
                ));
                cx.notify();
            }
        }
    }

    pub fn render_app_update_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let state = &self.app_update;
        let current = BuildInfo::current();
        let target_label = current_platform_target()
            .map(|t| t.target_name.to_string())
            .unwrap_or_else(|| format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH));
        let is_busy = state.is_busy();

        let current_card = div()
            .w_full()
            .p(rem(12.0))
            .rounded(rem(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .border_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .flex()
            .flex_col()
            .gap(rem(4.0))
            .child(
                div()
                    .text_size(rem(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("CURRENT BUILD"),
            )
            .child(
                div()
                    .text_size(rem(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(current.display_label()),
            )
            .child(
                div()
                    .text_size(rem(12.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(format!("Platform target: {target_label}")),
            );

        let remote_card = state.last_check.as_ref().map(|check| {
            let (pill_label, pill_bg, pill_fg) = match check.availability {
                UpdateAvailability::UpdateAvailable => (
                    "Update available",
                    ColorRole::PRIMARY_CONTAINER,
                    ColorRole::ON_PRIMARY_CONTAINER,
                ),
                UpdateAvailability::UpToDate => (
                    "Up to date",
                    ColorRole::SECONDARY_CONTAINER,
                    ColorRole::ON_SECONDARY_CONTAINER,
                ),
                UpdateAvailability::LocalAhead => (
                    "Local build ahead",
                    ColorRole::TERTIARY_CONTAINER,
                    ColorRole::ON_TERTIARY_CONTAINER,
                ),
            };
            let updated_str = check
                .remote
                .asset_updated_at
                .map(|dt| dt.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_else(|| "Unknown date".into());
            let size_mb = check.remote.asset_size as f64 / (1024.0 * 1024.0);

            div()
                .w_full()
                .p(rem(12.0))
                .rounded(rem(12.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .border_1()
                .border_color(color(ColorRole::OUTLINE_VARIANT))
                .flex()
                .flex_col()
                .gap(rem(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(rem(8.0))
                        .child(
                            div()
                                .text_size(rem(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child("LATEST GITHUB ACTIONS BUILD"),
                        )
                        .child(
                            div()
                                .px(rem(8.0))
                                .py(rem(2.0))
                                .rounded_full()
                                .bg(color(pill_bg))
                                .text_size(rem(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(pill_fg))
                                .child(pill_label),
                        ),
                )
                .child(
                    div()
                        .text_size(rem(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(check.remote.display_label()),
                )
                .child(
                    div()
                        .text_size(rem(12.0))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!(
                            "Asset: {} ({size_mb:.1} MB) • Updated {updated_str}",
                            check.remote.asset_name
                        )),
                )
        });

        let status_block = match &state.status {
            AppUpdateStatus::Checking => Some(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(rem(6.0))
                    .child(indeterminate_progress("app-update-check-progress", cx))
                    .child(
                        div()
                            .text_size(rem(12.0))
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Checking GitHub Releases for the latest Actions build..."),
                    )
                    .into_any_element(),
            ),
            AppUpdateStatus::Downloading { downloaded, total } => {
                let progress_el = if *total > 0 {
                    let frac = (*downloaded as f32 / *total as f32).clamp(0.0, 1.0);
                    progress("app-update-download-progress", frac, window, cx).into_any_element()
                } else {
                    indeterminate_progress("app-update-download-indeterminate", cx)
                        .into_any_element()
                };
                let dl_mb = *downloaded as f64 / (1024.0 * 1024.0);
                let caption = if *total > 0 {
                    let total_mb = *total as f64 / (1024.0 * 1024.0);
                    format!("Downloading update... {dl_mb:.1} / {total_mb:.1} MB")
                } else {
                    format!("Downloading update... {dl_mb:.1} MB")
                };
                Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(rem(6.0))
                        .child(progress_el)
                        .child(
                            div()
                                .text_size(rem(12.0))
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(caption),
                        )
                        .into_any_element(),
                )
            }
            AppUpdateStatus::Verifying => Some(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(rem(6.0))
                    .child(indeterminate_progress("app-update-verify-progress", cx))
                    .child(
                        div()
                            .text_size(rem(12.0))
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Verifying SHA-256 checksum..."),
                    )
                    .into_any_element(),
            ),
            AppUpdateStatus::Installing => Some(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(rem(6.0))
                    .child(indeterminate_progress("app-update-install-progress", cx))
                    .child(
                        div()
                            .text_size(rem(12.0))
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Extracting and replacing executable..."),
                    )
                    .into_any_element(),
            ),
            AppUpdateStatus::Installed { target_label, .. } => Some(
                notice_banner(
                    "app-update-installed-banner",
                    NoticeKind::Info,
                    format!(
                        "Installed {target_label} successfully. Restart ModScan to start the new build."
                    ),
                )
                .into_any_element(),
            ),
            AppUpdateStatus::Error(err) => Some(
                notice_banner("app-update-error-banner", NoticeKind::Danger, err.clone())
                    .into_any_element(),
            ),
            AppUpdateStatus::Idle | AppUpdateStatus::Checked => None,
        };

        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(current_card)
            .children(remote_card)
            .children(status_block);

        let releases_url = state
            .last_check
            .as_ref()
            .map(|c| c.remote.html_url.clone())
            .unwrap_or_else(|| GITHUB_RELEASES_WEB_URL.to_string());

        let dismiss_view = cx.entity();
        let mut dialog = MaterialDialog::new("app-update-dialog")
            .modal(state.open)
            .size(DialogSize::Medium)
            .icon(sym_icon("system_update_alt"))
            .headline("App updates (GitHub Actions)")
            .supporting_text(
                "Checks releases built and published by GitHub Actions, verifies SHA-256 checksums, and replaces this executable in place.",
            )
            .content(body)
            .on_dismiss(move |_, cx| {
                dismiss_view.update(cx, |this, cx| {
                    this.close_app_update_dialog(cx);
                });
            });

        if state.is_downloading() {
            dialog = dialog.action(
                material_button("app-update-cancel-dl", ButtonVariant::Text)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cancel_app_update_download(cx);
                    }))
                    .child("Cancel"),
            );
        } else {
            dialog = dialog
                .action(
                    material_button("app-update-open-releases", ButtonVariant::Text)
                        .icon(sym_icon("open_in_new"))
                        .on_click(move |_, _, _| {
                            let _ = open::that(&releases_url);
                        })
                        .child("Open Releases"),
                )
                .action(
                    material_button("app-update-close", ButtonVariant::Text)
                        .disabled(is_busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_app_update_dialog(cx);
                        }))
                        .child(if state.is_installed() { "Later" } else { "Close" }),
                );
        }

        if state.is_installed() {
            dialog = dialog.action(
                material_button("app-update-restart", ButtonVariant::Filled)
                    .icon(sym_icon("restart_alt"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.restart_after_app_update(cx);
                    }))
                    .child("Restart Now"),
            );
        } else if !is_busy {
            dialog = dialog.action(
                material_button("app-update-recheck", ButtonVariant::Tonal)
                    .icon(sym_icon("sync"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.start_check_app_updates(true, cx);
                    }))
                    .child("Check Again"),
            );

            if let Some(check) = &state.last_check {
                let (label, variant) = match check.availability {
                    UpdateAvailability::UpdateAvailable => {
                        ("Download & Install", ButtonVariant::Filled)
                    }
                    UpdateAvailability::UpToDate | UpdateAvailability::LocalAhead => {
                        ("Install Actions Build", ButtonVariant::Outlined)
                    }
                };
                dialog = dialog.action(
                    material_button("app-update-install", variant)
                        .icon(sym_icon("download"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.start_install_app_update(cx);
                        }))
                        .child(label),
                );
            }
        }

        dialog
    }
}
