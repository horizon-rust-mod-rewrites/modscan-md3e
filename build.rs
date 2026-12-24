//! Build script for embedding build provenance (commit SHA, ref, timestamp) and
//! target-specific linker hints that keep hybrid-GPU systems on the integrated GPU by default.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    emit_rerun_directives();
    emit_build_metadata();
    emit_target_gpu_linker_hints();
}

fn emit_rerun_directives() {
    for var in [
        "GITHUB_SHA",
        "GITHUB_REF_NAME",
        "MODSCAN_BUILD_SHA",
        "MODSCAN_BUILD_REF",
        "MODSCAN_BUILD_TIMESTAMP",
    ] {
        println!("cargo::rerun-if-env-changed={var}");
    }

    let head_path = Path::new(".git/HEAD");
    if head_path.exists() {
        println!("cargo::rerun-if-changed=.git/HEAD");
        if let Ok(head) = fs::read_to_string(head_path) {
            let trimmed = head.trim();
            if let Some(git_ref) = trimmed.strip_prefix("ref: ") {
                let ref_path = Path::new(".git").join(git_ref.trim());
                if ref_path.exists() {
                    println!("cargo::rerun-if-changed={}", ref_path.display());
                }
            }
        }
    }
}

fn emit_build_metadata() {
    let sha = first_non_empty_env(&["MODSCAN_BUILD_SHA", "GITHUB_SHA"])
        .or_else(|| git_output(&["rev-parse", "HEAD"]))
        .unwrap_or_else(|| "unknown".to_string());

    let short_sha = if sha != "unknown" && sha.len() >= 7 {
        sha[..7].to_string()
    } else {
        "unknown".to_string()
    };

    let build_ref = first_non_empty_env(&["MODSCAN_BUILD_REF", "GITHUB_REF_NAME"])
        .or_else(|| git_output(&["symbolic-ref", "--short", "HEAD"]))
        .unwrap_or_default();

    let timestamp = first_non_empty_env(&["MODSCAN_BUILD_TIMESTAMP"])
        .or_else(|| git_output(&["show", "-s", "--format=%ct", "HEAD"]))
        .unwrap_or_default();

    println!("cargo::rustc-env=MODSCAN_BUILD_SHA={sha}");
    println!("cargo::rustc-env=MODSCAN_BUILD_SHORT_SHA={short_sha}");
    println!("cargo::rustc-env=MODSCAN_BUILD_REF={build_ref}");
    println!("cargo::rustc-env=MODSCAN_BUILD_TIMESTAMP={timestamp}");
}

fn emit_target_gpu_linker_hints() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_os == "windows" && target_env == "msvc" {
        println!("cargo::rustc-link-arg-bin=modscan-md3e=/EXPORT:NvOptimusEnablement,DATA");
        println!(
            "cargo::rustc-link-arg-bin=modscan-md3e=/EXPORT:AmdPowerXpressRequestHighPerformance,DATA"
        );
    } else if target_os == "macos" {
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set by Cargo"));
        let plist_path = out_dir.join("Info.plist");
        let plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key>
    <string>dev.horizon-rust-mod-rewrites.modscan-md3e</string>
    <key>CFBundleName</key>
    <string>ModScan MD3E</string>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
"#;
        fs::write(&plist_path, plist).expect("failed to write macOS Info.plist");

        println!("cargo::rustc-link-arg-bin=modscan-md3e=-Xlinker");
        println!("cargo::rustc-link-arg-bin=modscan-md3e=-sectcreate");
        println!("cargo::rustc-link-arg-bin=modscan-md3e=-Xlinker");
        println!("cargo::rustc-link-arg-bin=modscan-md3e=__TEXT");
        println!("cargo::rustc-link-arg-bin=modscan-md3e=-Xlinker");
        println!("cargo::rustc-link-arg-bin=modscan-md3e=__info_plist");
        println!("cargo::rustc-link-arg-bin=modscan-md3e=-Xlinker");
        println!(
            "cargo::rustc-link-arg-bin=modscan-md3e={}",
            plist_path.display()
        );
    }
}

fn first_non_empty_env(keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        let val = env::var(key).ok()?;
        let trimmed = val.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn git_output(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}
