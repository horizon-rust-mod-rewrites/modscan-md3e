//! Integrated-GPU-by-default launch policy.
//!
//! On Linux, `gpui-pre-wgpu` enumerates all Vulkan ICDs and EGL vendors and ranks
//! `DiscreteGpu` above `IntegratedGpu` when no `ZED_DEVICE_ID` override or matching
//! compositor hint is present. Reading `/sys/class/drm/cardN/device/*` inspects only
//! cached sysfs attributes without opening `/dev/dri/*` or connector `status`, so a
//! sleeping D3cold dGPU is not woken up.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const ENV_USE_DGPU: &str = "MODSCAN_USE_DGPU";
pub const PCI_VENDOR_INTEL: u32 = 0x8086;
pub const PCI_VENDOR_AMD: u32 = 0x1002;
pub const PCI_VENDOR_NVIDIA: u32 = 0x10de;
pub const PCI_CLASS_VGA: u32 = 0x030000;
pub const PCI_CLASS_3D: u32 = 0x030200;

static AUTO_SET_ENV_VARS: OnceLock<Vec<&'static str>> = OnceLock::new();

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrmGpuCard {
    pub card_name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub pci_class: u32,
    pub boot_vga: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxGpuPlan {
    pub igpu_vendor_id: u32,
    pub igpu_device_id: u32,
    pub zed_device_id: String,
    pub mesa_vk_device_select: String,
    pub disable_nvidia_vulkan: bool,
    pub filter_nvidia_egl: bool,
}

/// Parses a sysfs hexadecimal identifier (with or without a `0x`/`0X` prefix).
pub fn parse_sysfs_hex(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// Returns true only for DRM card directories such as `card0`, `card1`, etc.
/// Filters out connector entries (`card0-DP-1`), render nodes (`renderD128`), and `version`.
pub fn is_drm_card_dir_name(name: &str) -> bool {
    name.strip_prefix("card")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()))
}

/// Reads DRM GPU card descriptors strictly from sysfs metadata files under `drm_root`.
pub fn read_drm_cards_from_dir(drm_root: &Path) -> Vec<DrmGpuCard> {
    let Ok(entries) = fs::read_dir(drm_root) else {
        return Vec::new();
    };

    let mut cards = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !is_drm_card_dir_name(&name) {
            continue;
        }
        let dev_dir = entry.path().join("device");
        let (Some(vendor_id), Some(device_id)) = (
            read_sysfs_hex_file(&dev_dir.join("vendor")),
            read_sysfs_hex_file(&dev_dir.join("device")),
        ) else {
            continue;
        };
        let pci_class = read_sysfs_hex_file(&dev_dir.join("class")).unwrap_or(0);
        let boot_vga = fs::read_to_string(dev_dir.join("boot_vga"))
            .map(|v| v.trim() == "1")
            .unwrap_or(false);

        cards.push(DrmGpuCard {
            card_name: name,
            vendor_id,
            device_id,
            pci_class,
            boot_vga,
        });
    }

    cards.sort_by(|a, b| a.card_name.cmp(&b.card_name));
    cards
}

fn read_sysfs_hex_file(path: &Path) -> Option<u32> {
    let raw = fs::read_to_string(path).ok()?;
    parse_sysfs_hex(&raw)
}

/// Chooses an integrated GPU on hybrid Linux systems without disturbing single-GPU hosts
/// or desktops whose primary display (`boot_vga = 1`) is driven by an NVIDIA GPU.
pub fn select_linux_igpu(cards: &[DrmGpuCard]) -> Option<LinuxGpuPlan> {
    if cards.len() < 2 {
        return None;
    }

    // Do not filter out NVIDIA if it is the boot/primary display GPU.
    if cards
        .iter()
        .any(|c| c.vendor_id == PCI_VENDOR_NVIDIA && c.boot_vga)
    {
        return None;
    }

    let is_igpu_candidate = |c: &DrmGpuCard| {
        matches!(c.vendor_id, PCI_VENDOR_INTEL | PCI_VENDOR_AMD)
            && (c.pci_class & 0xffff00) == PCI_CLASS_VGA
    };

    let selected = cards
        .iter()
        .find(|c| c.boot_vga && is_igpu_candidate(c))
        .or_else(|| {
            let has_boot_vga = cards.iter().any(|c| c.boot_vga);
            if has_boot_vga {
                return None;
            }
            let has_discrete_companion = cards
                .iter()
                .any(|c| c.vendor_id == PCI_VENDOR_NVIDIA || (c.pci_class & 0xffff00) == PCI_CLASS_3D);
            if !has_discrete_companion {
                return None;
            }
            cards.iter().find(|c| is_igpu_candidate(c))
        })?;

    let has_nvidia = cards.iter().any(|c| c.vendor_id == PCI_VENDOR_NVIDIA);
    Some(LinuxGpuPlan {
        igpu_vendor_id: selected.vendor_id,
        igpu_device_id: selected.device_id,
        zed_device_id: format!("0x{:04x}", selected.device_id),
        mesa_vk_device_select: format!("{:04x}:{:04x}!", selected.vendor_id, selected.device_id),
        disable_nvidia_vulkan: has_nvidia,
        filter_nvidia_egl: has_nvidia,
    })
}

/// Given candidate EGL vendor JSON manifest paths, returns a colon-separated list excluding
/// NVIDIA manifests if and only if at least one NVIDIA manifest and one non-NVIDIA manifest exist.
pub fn filter_non_nvidia_egl_vendors(paths: &[PathBuf]) -> Option<String> {
    let mut json_paths: Vec<&PathBuf> = paths
        .iter()
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();

    let is_nvidia = |p: &Path| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_ascii_lowercase().contains("nvidia"))
    };

    if !json_paths.iter().any(|p| is_nvidia(p)) {
        return None;
    }

    json_paths.retain(|p| !is_nvidia(p));
    if json_paths.is_empty() {
        return None;
    }

    json_paths.sort_by(|a, b| {
        let a_name = a.file_name().unwrap_or_default();
        let b_name = b.file_name().unwrap_or_default();
        a_name.cmp(b_name).then_with(|| a.cmp(b))
    });

    let joined = json_paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(":");
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// Returns true for common truthy env-var strings (`1`, `true`, `yes`, `on`).
pub fn env_is_truthy(val: Option<&str>) -> bool {
    matches!(
        val.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

/// Environment variables automatically set by [`configure_integrated_gpu_default`] in this process.
/// Cleared when restarting after an app update so the new binary re-runs fresh GPU detection.
pub fn auto_set_gpu_env_vars() -> &'static [&'static str] {
    AUTO_SET_ENV_VARS.get().map(Vec::as_slice).unwrap_or(&[])
}

/// Applies integrated-GPU-by-default environment hints before GPUI initializes.
///
/// Must be called early in `main()` before spawning threads or creating the GPUI application.
/// Users can opt back into the discrete GPU on Linux by setting `MODSCAN_USE_DGPU=1` or by
/// providing standard GPU-selection environment variables.
pub fn configure_integrated_gpu_default() {
    #[cfg(target_os = "linux")]
    {
        if env_is_truthy(std::env::var(ENV_USE_DGPU).ok().as_deref()) {
            return;
        }

        let explicit_override = [
            "ZED_DEVICE_ID",
            "VK_DRIVER_FILES",
            "VK_ICD_FILENAMES",
            "VK_LOADER_DRIVERS_SELECT",
            "MESA_VK_DEVICE_SELECT",
            "__NV_PRIME_RENDER_OFFLOAD",
        ]
        .iter()
        .any(|var| std::env::var_os(var).is_some())
            || std::env::var("DRI_PRIME")
                .ok()
                .is_some_and(|v| v.trim() != "0");

        if explicit_override {
            return;
        }

        let cards = read_drm_cards_from_dir(Path::new("/sys/class/drm"));
        let Some(plan) = select_linux_igpu(&cards) else {
            return;
        };

        let mut set_vars = Vec::new();
        let mut set_if_unset = |key: &'static str, value: &str| {
            if std::env::var_os(key).is_none() {
                // SAFETY: called at startup in main() before any threads or GPUI initialization.
                unsafe {
                    std::env::set_var(key, value);
                }
                set_vars.push(key);
            }
        };

        set_if_unset("ZED_DEVICE_ID", &plan.zed_device_id);
        set_if_unset("MESA_VK_DEVICE_SELECT", &plan.mesa_vk_device_select);
        set_if_unset("DRI_PRIME", "0");

        if plan.disable_nvidia_vulkan {
            set_if_unset("VK_LOADER_DRIVERS_DISABLE", "*nvidia*");
        }

        if plan.filter_nvidia_egl && std::env::var_os("__EGL_VENDOR_LIBRARY_FILENAMES").is_none() {
            let mut candidates = Vec::new();
            for dir in ["/etc/glvnd/egl_vendor.d", "/usr/share/glvnd/egl_vendor.d"] {
                if let Ok(entries) = fs::read_dir(dir) {
                    for entry in entries.flatten() {
                        candidates.push(entry.path());
                    }
                }
            }
            if let Some(joined) = filter_non_nvidia_egl_vendors(&candidates) {
                set_if_unset("__EGL_VENDOR_LIBRARY_FILENAMES", &joined);
            }
        }

        let _ = AUTO_SET_ENV_VARS.set(set_vars);
    }

    #[cfg(not(target_os = "linux"))]
    {
        // Windows uses NvOptimusEnablement / AmdPowerXpressRequestHighPerformance PE exports
        // configured in src/main.rs and build.rs.
        // macOS relies on gpui-pre-apple's isLowPower device preference and the embedded
        // NSSupportsAutomaticGraphicsSwitching Info.plist emitted by build.rs.
        let _ = AUTO_SET_ENV_VARS.set(Vec::new());
    }
}
