# ModScan MD3E

A native Rust desktop application built with **GPUI** and **`gpui-kit-material`** (Material 3 Expressive) that turns the ModScan / Hopper compatibility ledger into a live compatibility browser with full **`usehopper.dev`** per-mod API detail parity and a one-click **Update Hopper** pipeline.

## Highlights

- **Material 3 Expressive UI (`gpui-kit-material` 0.6 + `gpui-kit` 0.13.0):**
  - Responsive `PaneScaffold::list_detail` canonical layout with semantic `ColorRole` surfaces and Light / Dark theme switching (zero hardcoded hex colors).
  - Top App Bar with active Hopper commit hash & timestamp badge, `Horizon | Sunrise` segmented switcher, **Update Hopper** button with non-blocking `LinearProgress` + Cancel, **Export CSV**, and Light/Dark theme toggle.
  - Overview KPI cards, live search (by mod name, slug, mod ID, loader, or Fabric/Minecraft class symbol), Material `FilterChip` strips (Verdict, Loader, License, Diff vs. other target), and multi-column sorting.
  - High-performance virtualized mod list (`uniform_list`) with semantic verdict/license pills, mini stacked coverage bar, and compact `D / P / M / U` counts.
  - Full `usehopper.dev` per-mod detail pane: proportional coverage meter, inline cross-target diff pill, Mapped APIs filter tabs (`All / Direct / Partial / Missing`) + inline symbol search, monospace `Class#member` + `(mixin)` badges + `→` target mapping + full target-specific notes, collapsible **Not in the library yet**, **Mixin targets not in the library yet**, **Mixins into other mods**, and **Bundled JARs** sections, obfuscation banner, license audit card, SHA-1 integrity panel, and external links.
- **Native In-Process Scanning (`hopper-core`):**
  - Loads Hopper's TOML mapping library directly via `Library::load` and scans JARs in-process with `hopper_core::scan`.
  - Evaluates both `Target::Horizon` and `Target::Sunrise` via `Entry::on(target)` (preserving `[sunrise]` TOML overrides and `Horizon` → `Sunrise` text substitution).
  - Applies Hopper's exact `judge()` verdict rules and `license::check(spdx_id)` while preserving scan-only audit behavior for ARR/custom licenses and retaining unsupported non-Fabric/NeoForge JARs with an explicit `Unsupported` status.
- **Live "Update Hopper" Workflow:**
  - Shallow-clones or updates `https://github.com/hopper-rust/hopper` in the OS app data directory (`hopper/`).
  - Downloads missing release JARs from Modrinth v2 into `jars/<sha1>.jar` with SHA-1 verification.
  - Re-scans all mods in parallel with `rayon` for both Horizon and Sunrise, atomically persists `scans-horizon.json` and `scans-sunrise.json`, swaps live UI state cleanly, and reports commit SHA, mapping count, and changed mods in a Material 3 `Snackbar` (with Retry on error).
- **Integrated GPU by Default:**
  - On hybrid Linux laptops, reads cached `/sys/class/drm` metadata before GPUI initializes to prefer the integrated GPU and avoid waking a sleeping NVIDIA dGPU (set `MODSCAN_USE_DGPU=1` or standard Vulkan/Mesa overrides to opt back into the dGPU).
  - On Windows, exports `NvOptimusEnablement = 0` and `AmdPowerXpressRequestHighPerformance = 0` to discourage driver auto-promotion to the dGPU; on macOS, embeds `NSSupportsAutomaticGraphicsSwitching = true` alongside GPUI's low-power Metal selection.
- **GitHub Actions App Updater:**
  - Silently checks GitHub Releases published by `.github/workflows/ci.yml` on launch (and on demand from the top bar), comparing embedded commit SHA/semver against the newest platform artifact (`linux-x86_64`, `windows-x86_64`, `macos-arm64`).
  - Downloads with live progress, verifies SHA-256 against the published `.sha256` / `SHA256SUMS.txt` (or GitHub asset digest), extracts and replaces the running executable in place, and offers one-click restart.

## Local Cache Layout

Stored under the OS app data directory (`modscan-md3e/`):

- `hopper/` — managed shallow clone of `https://github.com/hopper-rust/hopper`
- `jars/<sha1>.jar` — cached Modrinth release JARs verified by SHA-1
- `scans-horizon.json` — full Horizon scan cache (complete `mapped`, `unknown`, `unknown_mixins`, `compat_mixins`)
- `scans-sunrise.json` — full Sunrise scan cache
- `exports/` — exported CSV summary tables

## Building & Testing

Requires **Rust 1.100+** (Rust 2024 edition).

> Note: `gpui-kit-material = "0.6"` depends on `gpui-kit = "0.13.0"`, so `Cargo.toml` aligns on `gpui-kit = "0.13.0"` to keep all GPUI engine types unified.

```bash
# Lint with zero warnings
cargo clippy --all-targets -- -D warnings

# Run unit tests (Horizon vs. Sunrise evaluation, judge() thresholds, JSON cache round-trip)
cargo test --lib

# Run the desktop app
cargo run --release
```

## License

MIT — see [LICENSE](LICENSE).
