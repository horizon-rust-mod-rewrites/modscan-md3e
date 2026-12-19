//! Entrypoint for ModScan MD3E — native Material 3 Expressive Hopper compatibility ledger.

extern crate gpui_kit as gpui;

mod ui;

use gpui::{TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_kit_material::color::themes::{Contrast, ThemeId, ThemeMode};
use gpui_kit_material::icons::Assets;
use gpui_kit_material::theme;
use modscan_md3e::storage::{AppPaths, load_user_manifest};
use ui::ModScanApp;

#[cfg(target_os = "windows")]
#[allow(non_upper_case_globals)]
#[used]
#[unsafe(no_mangle)]
pub static NvOptimusEnablement: u32 = 0;

#[cfg(target_os = "windows")]
#[allow(non_upper_case_globals)]
#[used]
#[unsafe(no_mangle)]
pub static AmdPowerXpressRequestHighPerformance: u32 = 0;

fn main() {
    modscan_md3e::gpu::configure_integrated_gpu_default();
    modscan_md3e::app_updater::cleanup_stale_update_artifacts();

    let paths = AppPaths::default_app_data();
    let _ = paths.ensure_dirs();
    let manifest = load_user_manifest(&paths.user_manifest_path()).unwrap_or_default();

    let initial_scheme = ThemeId::Ocean.scheme(ThemeMode::Dark, Contrast::Standard);

    gpui_kit::application()
        .with_assets(Assets::new())
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            theme::init_component_theme(initial_scheme, 1.0, cx);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(px(1380.0), px(860.0)),
                    cx,
                )),
                titlebar: Some(TitlebarOptions {
                    title: Some("ModScan MD3E — Hopper Compatibility Ledger".into()),
                    appears_transparent: false,
                    traffic_light_position: None,
                }),
                ..Default::default()
            };

            let paths = paths.clone();
            let manifest = manifest.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| ModScanApp::new(paths, manifest, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
