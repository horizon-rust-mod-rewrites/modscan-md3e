//! Unit tests for dual-target Horizon/Sunrise evaluation, judge() thresholds,
//! JSON cache fidelity, multi-JAR batch scanning, side classification, and existing rewrites.

use crate::manifest::parse_manifest_csv;
use crate::model::{
    LicenseInfo, MappedApi, MappingStatus, ModManifestEntry, ModScanRecord, ModSide, ModVerdict,
    ScanCache, Sha1Integrity, TargetKind, UnknownClass, find_existing_rewrites, for_target_text,
    judge_scan, load_existing_rewrites,
};
use crate::scanner::{evaluate_scan_for_target, scan_jar_both_targets};
use crate::storage::{load_scan_cache, save_scan_cache_atomic, sha1_hex};
use crate::updater::count_changed_mods;
use chrono::Utc;
use hopper_core::library::{Entry, From as LibFrom, Info, Library, Status, Sunrise, To};
use hopper_core::meta::Loader;
use std::io::Write;

fn sample_manifest() -> ModManifestEntry {
    ModManifestEntry {
        project_id: "P7dR8mSH".into(),
        version_id: "ver123".into(),
        slug: "sample-mod".into(),
        title: "Sample Mod".into(),
        loader: "fabric".into(),
        version_number: "1.0.0".into(),
        sha1: "0123456789abcdef0123456789abcdef01234567".into(),
        license: "MIT".into(),
        modrinth_url: "https://modrinth.com/mod/sample-mod".into(),
        release_url: "https://modrinth.com/mod/sample-mod/version/ver123".into(),
        source_url: "https://github.com/example/sample-mod".into(),
        api_version_url: "https://api.modrinth.com/v2/version/ver123".into(),
        download_url: "https://cdn.modrinth.com/data/P7dR8mSH/versions/ver123/sample.jar".into(),
        side_hint: String::new(),
    }
}

fn sample_library() -> Library {
    Library {
        entries: vec![
            Entry {
                id: "missing/system-toast-add".into(),
                from: LibFrom {
                    loader: "fabric".into(),
                    class: "net.minecraft.client.gui.components.toasts.ToastManager".into(),
                    member: Some("addToast".into()),
                    aliases: vec![],
                },
                to: To {
                    hook: None,
                    host: None,
                    api: None,
                    rust: None,
                    missing: Some("unrequested".into()),
                },
                info: Info {
                    status: Status::Missing,
                    notes: "Horizon has no toast API yet.".into(),
                    since_api: "0.1".into(),
                    minor: false,
                    seen_in: vec![],
                },
                sunrise: Some(Sunrise {
                    hook: None,
                    host: Some("host.add_toast".into()),
                    api: None,
                    notes: "Sunrise exposes host.add_toast for client notifications.".into(),
                    status: Some(Status::Partial),
                }),
            },
            Entry {
                id: "events/client-tick".into(),
                from: LibFrom {
                    loader: "fabric".into(),
                    class: "net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents"
                        .into(),
                    member: Some("END_CLIENT_TICK".into()),
                    aliases: vec![],
                },
                to: To {
                    hook: Some("client_tick_post".into()),
                    host: None,
                    api: None,
                    rust: None,
                    missing: None,
                },
                info: Info {
                    status: Status::Direct,
                    notes: "Implement on #[mod_api::horizon_mod] in Horizon.".into(),
                    since_api: "0.1".into(),
                    minor: false,
                    seen_in: vec![],
                },
                sunrise: None,
            },
        ],
    }
}

#[test]
fn judge_verdict_thresholds_match_hopper_rules() {
    // Obfuscated always -> CantPort
    let (v, s) = judge_scan(true, 10, 0, 0, 0, 0, 0, TargetKind::Horizon);
    assert_eq!(v, ModVerdict::CantPort);
    assert!(s.contains("obfuscated"));

    // Total == 0 -> NeedsAPerson
    let (v, _) = judge_scan(false, 0, 0, 0, 0, 0, 0, TargetKind::Horizon);
    assert_eq!(v, ModVerdict::NeedsAPerson);

    // Missing > 0 -> NeedsAPerson even if 95% direct
    let (v, s) = judge_scan(false, 19, 0, 1, 0, 0, 0, TargetKind::Sunrise);
    assert_eq!(v, ModVerdict::NeedsAPerson);
    assert!(s.contains("Sunrise API yet"));

    // Exact 90% boundary (9 known / 10 total, 0 missing) -> Easy
    let (v, _) = judge_scan(false, 7, 2, 0, 1, 0, 5, TargetKind::Horizon);
    assert_eq!(v, ModVerdict::Easy);

    // 89% (89 known / 100 total, 0 missing) -> Partial
    let (v, _) = judge_scan(false, 89, 0, 0, 11, 0, 0, TargetKind::Horizon);
    assert_eq!(v, ModVerdict::Partial);

    // Exact 60% boundary (6 known / 10 total, 0 missing) -> Partial
    let (v, _) = judge_scan(false, 4, 2, 0, 2, 2, 0, TargetKind::Horizon);
    assert_eq!(v, ModVerdict::Partial);

    // 59% (59 known / 100 total) -> NeedsAPerson
    let (v, _) = judge_scan(false, 59, 0, 0, 41, 0, 0, TargetKind::Horizon);
    assert_eq!(v, ModVerdict::NeedsAPerson);

    // Compat mixins are mentioned in summary but do not reduce coverage
    let (v, s) = judge_scan(false, 10, 0, 0, 0, 0, 4, TargetKind::Horizon);
    assert_eq!(v, ModVerdict::Easy);
    assert!(s.contains("4 mixins patch other mods"));
}

#[test]
fn horizon_vs_sunrise_evaluation_and_diff_detection() {
    let library = sample_library();
    let scan = hopper_core::Scan {
        loader: Loader::Fabric,
        mod_id: "sample".into(),
        name: "Sample Mod".into(),
        version: "1.0.0".into(),
        environment: "client".into(),
        classes: 12,
        mixins: 2,
        bundled: vec!["nested.jar".into()],
        bundled_read: vec![],
        obfuscated: false,
        mapped: vec![
            hopper_core::Mapped {
                entry: "missing/system-toast-add".into(),
                fabric: "net.minecraft.client.gui.components.toasts.ToastManager#addToast".into(),
                horizon: "no Horizon API yet".into(),
                status: Status::Missing,
                minor: false,
                notes: "Horizon has no toast API yet.".into(),
                via: "call",
            },
            hopper_core::Mapped {
                entry: "events/client-tick".into(),
                fabric: "net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents#END_CLIENT_TICK".into(),
                horizon: "hook client_tick_post".into(),
                status: Status::Direct,
                minor: false,
                notes: "Implement on #[mod_api::horizon_mod] in Horizon.".into(),
                via: "call",
            },
        ],
        unknown: vec![],
        unknown_mixins: vec![],
        compat_mixins: vec!["com.terraformersmc.modmenu.ModMenu#init".into()],
        requires: vec![],
    };

    let sha1 = Sha1Integrity {
        input_sha1: "abc".into(),
        modrinth_sha1: Some("abc".into()),
        scanned_sha1: Some("abc".into()),
    };

    let horizon = evaluate_scan_for_target(
        sample_manifest(),
        &scan,
        &library,
        sha1.clone(),
        TargetKind::Horizon,
    );
    let sunrise =
        evaluate_scan_for_target(sample_manifest(), &scan, &library, sha1, TargetKind::Sunrise);

    // Horizon has 1 missing -> NeedsAPerson; Sunrise overrides toast to Partial -> Easy (2/2 = 100%)
    assert_eq!(horizon.verdict, ModVerdict::NeedsAPerson);
    assert_eq!(horizon.missing_count(), 1);
    assert_eq!(sunrise.verdict, ModVerdict::Easy);
    assert_eq!(sunrise.missing_count(), 0);
    assert_eq!(sunrise.partial_count(), 1);
    assert_eq!(sunrise.direct_count(), 1);

    // Verify Sunrise override & text substitution
    let sunrise_toast = sunrise
        .mapped
        .iter()
        .find(|m| m.entry_id == "missing/system-toast-add")
        .unwrap();
    assert_eq!(sunrise_toast.shown, "host.add_toast");
    assert_eq!(sunrise_toast.status, MappingStatus::Partial);

    let sunrise_tick = sunrise
        .mapped
        .iter()
        .find(|m| m.entry_id == "events/client-tick")
        .unwrap();
    assert!(sunrise_tick.notes.contains("#[mod_api::sunrise_mod]"));
    assert!(sunrise_tick.notes.contains("Sunrise"));
    assert!(!sunrise_tick.notes.contains("Horizon"));

    // Diff detection between Horizon and Sunrise
    assert!(horizon.differs_from(&sunrise));
    assert!(!horizon.differs_from(&horizon));

    // Diff count across caches
    let prev_cache = ScanCache {
        schema_version: ScanCache::SCHEMA_VERSION,
        target: TargetKind::Horizon,
        hopper_commit: "old1234".into(),
        hopper_commit_date: "2026-12-01".into(),
        library_entry_count: 2,
        updated_at: Utc::now(),
        mods: vec![horizon.clone()],
    };
    let next_cache = ScanCache {
        schema_version: ScanCache::SCHEMA_VERSION,
        target: TargetKind::Horizon,
        hopper_commit: "new5678".into(),
        hopper_commit_date: "2026-12-09".into(),
        library_entry_count: 3,
        updated_at: Utc::now(),
        mods: vec![sunrise.clone()],
    };
    assert_eq!(count_changed_mods(Some(&prev_cache), &next_cache), 1);
    assert_eq!(count_changed_mods(Some(&prev_cache), &prev_cache), 0);
}

#[test]
fn json_cache_round_trip_preserves_full_api_fidelity() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cache_path = dir.path().join("scans-horizon.json");

    let record = ModScanRecord {
        manifest: sample_manifest(),
        target: TargetKind::Horizon,
        loader: "fabric".into(),
        mod_id: "sample".into(),
        name: "Sample Mod".into(),
        version: "1.0.0".into(),
        environment: "client".into(),
        classes: 25,
        mixins: 4,
        bundled: vec!["cloth-config-15.jar".into()],
        obfuscated: false,
        verdict: ModVerdict::Partial,
        summary: "1 direct, 1 partial and 0 missing mappings.".into(),
        unsupported_reason: None,
        license: LicenseInfo::from_spdx("LGPL-3.0-only"),
        sha1: Sha1Integrity {
            input_sha1: "aaa".into(),
            modrinth_sha1: Some("aaa".into()),
            scanned_sha1: Some("aaa".into()),
        },
        mapped: vec![
            MappedApi {
                entry_id: "events/tick".into(),
                fabric_class: "net.fabricmc.fabric.api.client.event.ClientTickEvents".into(),
                fabric_member: Some("END_CLIENT_TICK".into()),
                via: "call".into(),
                status: MappingStatus::Direct,
                shown: "hook client_tick_post".into(),
                notes: "Runs after each client tick.".into(),
            },
            MappedApi {
                entry_id: "hud/overlay".into(),
                fabric_class: "net.minecraft.client.gui.Gui".into(),
                fabric_member: Some("render".into()),
                via: "mixin".into(),
                status: MappingStatus::Partial,
                shown: "hook render_hud".into(),
                notes: "Overlay layer ordering differs slightly.".into(),
            },
        ],
        unknown: vec![
            UnknownClass {
                class: "net.minecraft.client.renderer.LevelRenderer".into(),
                members: vec!["renderLevel".into(), "allChanged".into()],
            },
            UnknownClass {
                class: "net.minecraft.world.phys.Vec3".into(),
                members: vec![],
            },
        ],
        unknown_mixins: vec!["net.minecraft.client.Minecraft#tick".into()],
        compat_mixins: vec!["net.caffeinemc.mods.sodium.SodiumOptionsGUI#build".into()],
    };

    let cache = ScanCache {
        schema_version: ScanCache::SCHEMA_VERSION,
        target: TargetKind::Horizon,
        hopper_commit: "abc1234".into(),
        hopper_commit_date: "2026-12-09".into(),
        library_entry_count: 512,
        updated_at: Utc::now(),
        mods: vec![record.clone()],
    };

    save_scan_cache_atomic(&cache_path, &cache).expect("save cache");
    let loaded = load_scan_cache(&cache_path)
        .expect("load cache")
        .expect("cache exists");

    assert_eq!(loaded.hopper_commit, "abc1234");
    assert_eq!(loaded.mods.len(), 1);
    let m = &loaded.mods[0];
    assert_eq!(m.mapped, record.mapped);
    assert_eq!(m.unknown, record.unknown);
    assert_eq!(m.unknown_mixins, record.unknown_mixins);
    assert_eq!(m.compat_mixins, record.compat_mixins);
    assert_eq!(m.bundled, record.bundled);
    assert_eq!(m.license, record.license);
    assert_eq!(m.sha1, record.sha1);
}

#[test]
fn parse_manifest_csv_and_unsupported_jar_is_retained() {
    let csv = "project_id,version_id,slug,title,loader,version_number,input_sha1,license,modrinth_url,release_url,source_url,api_version_url,side_hint\nP7dR8mSH,ver123,sample-mod,Sample Mod,fabric,1.0.0,0123456789abcdef0123456789abcdef01234567,MIT,https://modrinth.com/mod/sample-mod,https://modrinth.com/mod/sample-mod/version/ver123,https://github.com/example/sample-mod,https://api.modrinth.com/v2/version/ver123,client\n";
    let entries = parse_manifest_csv(csv).expect("CSV parses");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].side_hint, "client");

    // Build an empty non-Fabric/NeoForge ZIP archive to verify Unsupported retention
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        zip.start_file(
            "META-INF/MANIFEST.MF",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"Manifest-Version: 1.0\n").unwrap();
        zip.finish().unwrap();
    }

    let lib = sample_library();
    let sha1 = Sha1Integrity {
        input_sha1: sha1_hex(&buf),
        modrinth_sha1: None,
        scanned_sha1: Some(sha1_hex(&buf)),
    };
    let (h, s) = scan_jar_both_targets(&sample_manifest(), &buf, &lib, sha1);
    assert_eq!(h.verdict, ModVerdict::Unsupported);
    assert_eq!(s.verdict, ModVerdict::Unsupported);
    assert!(h.unsupported_reason.is_some());
    assert_eq!(
        for_target_text("Horizon #[mod_api::horizon_mod]", TargetKind::Sunrise),
        "Sunrise #[mod_api::sunrise_mod]"
    );
}

#[test]
fn parse_modrinth_input_handles_urls_slugs_and_versions() {
    use crate::custom_mod::parse_modrinth_input;

    let slug = parse_modrinth_input("sodium").expect("bare slug");
    assert_eq!(slug.project_or_id, "sodium");
    assert_eq!(slug.version_id, None);

    let proj_url = parse_modrinth_input("https://modrinth.com/mod/lithium/").expect("project url");
    assert_eq!(proj_url.project_or_id, "lithium");
    assert_eq!(proj_url.version_id, None);

    let ver_url =
        parse_modrinth_input("https://modrinth.com/mod/sodium/version/Q5eO2uNw?ref=home")
            .expect("version url");
    assert_eq!(ver_url.project_or_id, "sodium");
    assert_eq!(ver_url.version_id.as_deref(), Some("Q5eO2uNw"));

    assert!(parse_modrinth_input("https://example.com/foo.jar").is_err());
    assert!(parse_modrinth_input("   ").is_err());
}

#[test]
fn add_custom_mod_from_local_jar_scans_and_persists() {
    use crate::custom_mod::{CustomModSource, add_and_scan_custom_mod, remove_user_mod};
    use crate::storage::{AppPaths, load_user_manifest, merge_manifests};

    let root = tempfile::tempdir().expect("tempdir");
    let paths = AppPaths::from_root(root.path().to_path_buf());
    paths.ensure_dirs().expect("ensure dirs");

    // Seed a minimal local Hopper library so no network call is needed
    let lib_dir = paths.hopper_library_dir().join("events");
    std::fs::create_dir_all(&lib_dir).expect("mkdir library");
    std::fs::write(
        lib_dir.join("client-tick.toml"),
        r#"
[from]
loader = "fabric"
class = "net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents"

[to]
hook = "on_client_tick"

[info]
status = "direct"
notes = "Register on Horizon."
since_api = "0.2"
"#,
    )
    .expect("write toml");

    // Build a minimal valid Fabric JAR containing fabric.mod.json
    let jar_path = root.path().join("my-cool-mod-1.2.3.jar");
    {
        let file = std::fs::File::create(&jar_path).expect("create jar");
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", opts).expect("start file");
        zip.write_all(
            br#"{
                "schemaVersion": 1,
                "id": "my_cool_mod",
                "version": "1.2.3",
                "name": "My Cool Mod",
                "environment": "*"
            }"#,
        )
        .expect("write json");
        zip.finish().expect("finish zip");
    }

    let added = add_and_scan_custom_mod(
        &paths,
        CustomModSource::LocalJar {
            path: jar_path,
            title: None,
            license: Some("MIT".into()),
        },
    )
    .expect("add local jar");

    assert_eq!(added.manifest.slug, "local-my-cool-mod-1-2-3");
    assert_eq!(added.horizon.mod_id, "my_cool_mod");
    assert_eq!(added.horizon.version, "1.2.3");
    assert_eq!(added.sunrise.mod_id, "my_cool_mod");
    assert!(paths.jar_path(&added.manifest.sha1).exists());

    // Persisted in user-manifest.json and merges cleanly without duplicates
    let persisted = load_user_manifest(&paths.user_manifest_path()).expect("load user manifest");
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0].slug, added.manifest.slug);

    let merged = merge_manifests(vec![sample_manifest()], persisted);
    assert_eq!(merged.len(), 2);

    assert!(remove_user_mod(&paths, &added.manifest.slug).expect("remove"));
    assert!(
        load_user_manifest(&paths.user_manifest_path())
            .expect("reload")
            .is_empty()
    );
}

#[test]
fn add_custom_mod_rejects_non_jar_file() {
    use crate::custom_mod::{CustomModSource, add_and_scan_custom_mod};
    use crate::storage::AppPaths;

    let root = tempfile::tempdir().expect("tempdir");
    let paths = AppPaths::from_root(root.path().to_path_buf());
    paths.ensure_dirs().expect("ensure dirs");
    std::fs::create_dir_all(paths.hopper_library_dir()).expect("mkdir library");

    let bad_file = root.path().join("not-a-jar.jar");
    std::fs::write(&bad_file, b"hello world").expect("write bad file");

    let res = add_and_scan_custom_mod(
        &paths,
        CustomModSource::LocalJar {
            path: bad_file,
            title: None,
            license: None,
        },
    );
    assert!(res.is_err());
}

#[test]
fn mod_side_classification_and_sort_order() {
    // Modrinth client_side / server_side mapping
    assert_eq!(ModSide::from_modrinth_sides("required", "unsupported"), ModSide::Client);
    assert_eq!(ModSide::from_modrinth_sides("optional", "unsupported"), ModSide::Client);
    assert_eq!(ModSide::from_modrinth_sides("unsupported", "required"), ModSide::Server);
    assert_eq!(ModSide::from_modrinth_sides("required", "required"), ModSide::Both);
    assert_eq!(ModSide::from_modrinth_sides("optional", "optional"), ModSide::Either);
    assert_eq!(ModSide::from_modrinth_sides("required", "optional"), ModSide::Either);

    // JAR environment fallback
    assert_eq!(ModSide::from_env("client"), ModSide::Client);
    assert_eq!(ModSide::from_env("server"), ModSide::Server);
    assert_eq!(ModSide::from_env("both"), ModSide::Both);
    assert_eq!(ModSide::from_env("*"), ModSide::Either);
    assert_eq!(ModSide::from_env("either"), ModSide::Either);

    // Deterministic sort rank: Client < Server < Both < Either
    assert!(ModSide::Client.sort_rank() < ModSide::Server.sort_rank());
    assert!(ModSide::Server.sort_rank() < ModSide::Both.sort_rank());
    assert!(ModSide::Both.sort_rank() < ModSide::Either.sort_rank());

    // ModScanRecord::side prefers manifest.side_hint over JAR environment
    let mut rec = ModScanRecord::pending(sample_manifest(), TargetKind::Horizon);
    rec.environment = "*".into();
    assert_eq!(rec.side(), ModSide::Either);
    rec.manifest.side_hint = "both".into();
    assert_eq!(rec.side(), ModSide::Both);
}

#[test]
fn multi_jar_batch_scans_multiple_files_and_persists() {
    use crate::custom_mod::{add_and_scan_local_jars, parse_jar_paths_input};
    use crate::storage::{AppPaths, load_user_manifest};

    let parsed = parse_jar_paths_input(" \"/tmp/a.jar\" ; /tmp/b.jar \n '/tmp/c.jar' ");
    assert_eq!(parsed.len(), 3);

    let root = tempfile::tempdir().expect("tempdir");
    let paths = AppPaths::from_root(root.path().to_path_buf());
    paths.ensure_dirs().expect("ensure dirs");
    std::fs::create_dir_all(paths.hopper_library_dir()).expect("mkdir library");

    let make_jar = |filename: &str, id: &str, name: &str, env: &str| {
        let p = root.path().join(filename);
        let file = std::fs::File::create(&p).expect("create jar");
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", opts).expect("start file");
        let json = format!(
            r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0","name":"{name}","environment":"{env}"}}"#
        );
        zip.write_all(json.as_bytes()).expect("write json");
        zip.finish().expect("finish zip");
        p
    };

    let jar_a = make_jar("alpha-1.0.jar", "alpha", "Alpha Mod", "client");
    let jar_b = make_jar("beta-1.0.jar", "beta", "Beta Mod", "server");
    let bad_jar = root.path().join("broken.jar");
    std::fs::write(&bad_jar, b"not a zip").expect("write bad");

    let batch = add_and_scan_local_jars(
        &paths,
        &[jar_a, jar_b, bad_jar],
        Some("MIT"),
    )
    .expect("batch succeeds when at least one jar succeeds");

    assert_eq!(batch.added.len(), 2);
    assert_eq!(batch.errors.len(), 1);

    let persisted = load_user_manifest(&paths.user_manifest_path()).expect("load user manifest");
    assert_eq!(persisted.len(), 2);
}

#[test]
fn existing_rewrites_load_and_match_modrinth_slug() {
    let root = tempfile::tempdir().expect("tempdir");
    let ports_dir = root.path().join("ports");
    std::fs::create_dir_all(&ports_dir).expect("mkdir ports");

    std::fs::write(
        ports_dir.join("earshot.toml"),
        r#"
[original]
modrinth = "simple-voice-chat"
name = "Simple Voice Chat"

[horizon]
registry = "earshot"
name = "Earshot"
builds = "0.1"

[info]
ported_by = "selfmonoraque5"
tested = "2026-04-01"
notes = "Full voice chat rewrite."
"#,
    )
    .expect("write port toml");

    let rewrites = load_existing_rewrites(&ports_dir);
    assert_eq!(rewrites.len(), 1);
    assert_eq!(rewrites[0].display_name(), "Earshot");
    assert_eq!(
        rewrites[0].registry_url(),
        "https://gitlab.com/horizon-rust/horizon-mods/-/blob/main/mods/earshot.toml"
    );

    let mut manifest = sample_manifest();
    manifest.slug = "simple-voice-chat".into();
    let rec = ModScanRecord::pending(manifest, TargetKind::Horizon);

    let matched = find_existing_rewrites(&rewrites, &rec);
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].registry, "earshot");
}

#[test]
fn parse_modrinth_side_audit_csv_format() {
    let csv = concat!(
        "\u{feff}path,filename,local_sha1,modrinth_match_status,match_basis,side_classification,modrinth_environment,project_id,version_id,version_number,version_name,game_versions,loaders,modrinth_file_names,modrinth_file_sha1,matched_file_sha1,modrinth_project_url,modrinth_project_title,modrinth_source_url,source_code_url,source_code_url_status,source_code_url_basis,source_code_candidates,project_api_url,project_api_status,project_api_error,modrinth_version_url,api_evidence_url,fallback_source_title,fallback_source_url,static_side_classification,static_declared_side_metadata,notes\n",
        "mods/sodium-fabric-0.6.jar,sodium-fabric-0.6.jar,aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa,matched,sha1,client_only,client_only,AANobbMI,v1,0.6.0,Sodium 0.6.0,1.21.1,fabric; quilt,sodium-fabric-0.6.jar,bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb,bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb,https://modrinth.com/mod/sodium,Sodium,https://github.com/CaffeineMC/sodium,https://github.com/CaffeineMC/sodium,ok,modrinth,,https://api.modrinth.com/v2/project/AANobbMI,200,,https://modrinth.com/mod/sodium/version/v1,https://api.modrinth.com/v2/version/v1,,,,,note\n",
        "mods/ferritecore-neoforge-7.0.jar,ferritecore-neoforge-7.0.jar,cccccccccccccccccccccccccccccccccccccccc,matched,sha1,both,client_or_server_prefers_both,uXXizFIs,v2,7.0.0,FerriteCore 7.0.0,1.21.1,fabric; forge; neoforge; quilt,ferritecore-neoforge-7.0.jar,dddddddddddddddddddddddddddddddddddddddd,dddddddddddddddddddddddddddddddddddddddd,https://modrinth.com/mod/ferrite-core,FerriteCore,https://github.com/malte0811/FerriteCore,https://github.com/malte0811/FerriteCore,ok,modrinth,,https://api.modrinth.com/v2/project/uXXizFIs,200,,https://modrinth.com/mod/ferrite-core/version/v2,https://api.modrinth.com/v2/version/v2,,,,,note\n",
        "mods/spark-server.jar,spark-server.jar,eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee,matched,sha1,server_only,server_only_client_optional,l6YH9Als,v3,1.10.0,spark,1.21.1,neoforge,spark-server.jar,ffffffffffffffffffffffffffffffffffffffff,ffffffffffffffffffffffffffffffffffffffff,https://modrinth.com/mod/spark,spark,https://github.com/lucko/spark,https://github.com/lucko/spark,ok,modrinth,,https://api.modrinth.com/v2/project/l6YH9Als,200,,https://modrinth.com/mod/spark/version/v3,https://api.modrinth.com/v2/version/v3,,,,,note\n",
    );

    let entries = parse_manifest_csv(csv).expect("audit CSV parses");
    assert_eq!(entries.len(), 3);

    assert_eq!(entries[0].title, "Sodium");
    assert_eq!(entries[0].slug, "sodium");
    assert_eq!(entries[0].loader, "fabric");
    assert_eq!(entries[0].sha1, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    assert_eq!(entries[0].side_hint, "client");
    assert_eq!(ModSide::from_env(&entries[0].side_hint), ModSide::Client);
    assert_eq!(entries[0].release_url, "https://modrinth.com/mod/sodium/version/v1");
    assert_eq!(entries[0].source_url, "https://github.com/CaffeineMC/sodium");

    assert_eq!(entries[1].title, "FerriteCore");
    assert_eq!(entries[1].loader, "neoforge");
    assert_eq!(entries[1].side_hint, "either");
    assert_eq!(ModSide::from_env(&entries[1].side_hint), ModSide::Either);

    assert_eq!(entries[2].title, "spark");
    assert_eq!(entries[2].loader, "neoforge");
    assert_eq!(entries[2].side_hint, "server");
    assert_eq!(ModSide::from_env(&entries[2].side_hint), ModSide::Server);

    assert_eq!(ModSide::from_env("client_and_server"), ModSide::Both);
    assert_eq!(ModSide::from_env("client_only_server_optional"), ModSide::Client);
    assert_eq!(ModSide::from_env("client_or_server"), ModSide::Either);
}

#[test]
fn clear_user_mods_removes_all_persisted_entries() {
    use crate::custom_mod::clear_user_mods;
    use crate::storage::{AppPaths, load_user_manifest, save_user_manifest_atomic};

    let root = tempfile::tempdir().expect("tempdir");
    let paths = AppPaths::from_root(root.path().to_path_buf());
    paths.ensure_dirs().expect("ensure dirs");

    let mut m1 = sample_manifest();
    m1.slug = "mod-one".into();
    let mut m2 = sample_manifest();
    m2.slug = "mod-two".into();
    save_user_manifest_atomic(&paths.user_manifest_path(), &[m1, m2]).expect("save");

    assert_eq!(load_user_manifest(&paths.user_manifest_path()).unwrap().len(), 2);

    let cleared = clear_user_mods(&paths).expect("clear");
    assert_eq!(cleared, 2);
    assert!(load_user_manifest(&paths.user_manifest_path()).unwrap().is_empty());
}

#[test]
fn autoscroll_step_respects_deadzone_sign_and_clamp() {
    use crate::model::{AUTOSCROLL_DEADZONE_PX, compute_autoscroll_step};

    assert_eq!(compute_autoscroll_step(0.0), 0.0);
    assert_eq!(compute_autoscroll_step(AUTOSCROLL_DEADZONE_PX), 0.0);
    assert_eq!(compute_autoscroll_step(-AUTOSCROLL_DEADZONE_PX), 0.0);

    let slow_down = compute_autoscroll_step(25.0);
    let fast_down = compute_autoscroll_step(150.0);
    assert!(slow_down > 0.0);
    assert!(fast_down > slow_down);
    assert_eq!(compute_autoscroll_step(-25.0), -slow_down);

    // Extreme cursor distances clamp smoothly at ±80 px/tick
    assert_eq!(compute_autoscroll_step(5000.0), 80.0);
    assert_eq!(compute_autoscroll_step(-5000.0), -80.0);
}

#[test]
fn collect_deduplicated_symbols_merges_classes_mixins_and_members_across_mods() {
    use crate::model::{
        CatalogStatus, CatalogSummary, SymbolKind, collect_deduplicated_symbols,
    };

    let mut m1 = sample_manifest();
    m1.slug = "alpha-mod".into();
    m1.title = "Alpha Mod".into();
    let mut rec1 = ModScanRecord::pending(m1, TargetKind::Horizon);
    rec1.verdict = ModVerdict::Partial;
    rec1.mapped = vec![
        MappedApi {
            entry_id: "events/tick".into(),
            fabric_class: "net.fabricmc.fabric.api.event.lifecycle.v1.ServerTickEvents".into(),
            fabric_member: Some("END_SERVER_TICK".into()),
            via: "call".into(),
            status: MappingStatus::Direct,
            shown: "hook server_tick_post".into(),
            notes: "Runs every server tick.".into(),
        },
        MappedApi {
            entry_id: "mixin/player-jump".into(),
            fabric_class: "net.minecraft.world.entity.LivingEntity".into(),
            fabric_member: Some("jumpFromGround".into()),
            via: "mixin".into(),
            status: MappingStatus::Partial,
            shown: "hook entity_jump".into(),
            notes: "Partial hook.".into(),
        },
        MappedApi {
            entry_id: "missing/toast".into(),
            fabric_class: "net.minecraft.client.gui.components.toasts.ToastManager".into(),
            fabric_member: Some("addToast".into()),
            via: "call".into(),
            status: MappingStatus::Missing,
            shown: "no Horizon API yet".into(),
            notes: "Not implemented.".into(),
        },
    ];
    rec1.unknown = vec![UnknownClass {
        class: "net.minecraft.world.level.CustomChunk".into(),
        members: vec!["getLight".into(), "setDirty".into()],
    }];
    rec1.unknown_mixins = vec!["net.minecraft.client.renderer.LevelRenderer".into()];

    let mut m2 = sample_manifest();
    m2.slug = "beta-mod".into();
    m2.title = "Beta Mod".into();
    let mut rec2 = ModScanRecord::pending(m2, TargetKind::Horizon);
    rec2.verdict = ModVerdict::Partial;
    rec2.mapped = vec![MappedApi {
        entry_id: "events/tick".into(),
        fabric_class: "net.fabricmc.fabric.api.event.lifecycle.v1.ServerTickEvents".into(),
        fabric_member: Some("END_SERVER_TICK".into()),
        via: "call".into(),
        status: MappingStatus::Direct,
        shown: "hook server_tick_post".into(),
        notes: "Runs every server tick.".into(),
    }];
    rec2.unknown = vec![UnknownClass {
        class: "net.minecraft.world.level.CustomChunk".into(),
        members: vec!["setDirty".into(), "getPos".into()],
    }];
    rec2.unknown_mixins = vec!["net.minecraft.client.renderer.LevelRenderer".into()];

    let symbols = collect_deduplicated_symbols(&[rec1, rec2]);
    let summary = CatalogSummary::compute(&symbols);

    assert_eq!(summary.total, 5);
    assert_eq!(summary.direct, 1);
    assert_eq!(summary.partial, 1);
    assert_eq!(summary.missing, 1);
    assert_eq!(summary.unknown, 2);
    assert_eq!(summary.classes, 3);
    assert_eq!(summary.mixins, 2);
    assert_eq!(summary.unknown_classes, 1);
    assert_eq!(summary.unknown_mixins, 1);

    // Direct tick event is shared by both mods and deduplicated
    let direct_sym = symbols
        .iter()
        .find(|s| s.status == CatalogStatus::Direct)
        .expect("direct symbol present");
    assert_eq!(direct_sym.kind, SymbolKind::Class);
    assert_eq!(
        direct_sym.mods,
        vec![
            ("alpha-mod".to_string(), "Alpha Mod".to_string()),
            ("beta-mod".to_string(), "Beta Mod".to_string()),
        ]
    );

    // Unknown class merges and deduplicates members across mods
    let unk_class = symbols
        .iter()
        .find(|s| s.status == CatalogStatus::Unknown && s.kind == SymbolKind::Class)
        .expect("unknown class present");
    assert_eq!(unk_class.members, vec!["getLight", "getPos", "setDirty"]);
    assert_eq!(unk_class.mods.len(), 2);

    // Unknown mixin is deduplicated across both mods
    let unk_mixin = symbols
        .iter()
        .find(|s| s.status == CatalogStatus::Unknown && s.kind == SymbolKind::Mixin)
        .expect("unknown mixin present");
    assert_eq!(unk_mixin.symbol, "net.minecraft.client.renderer.LevelRenderer");
    assert_eq!(unk_mixin.mods.len(), 2);
}

/// Build a minimal valid JVM `.class` byte slice with a class name, optional member references,
/// and optional `@Mixin(value = target)` + `@Inject(method = method_name)` annotations so
/// `hopper_core::classfile::parse` extracts real bytecode refs and mixin targets.
fn make_minimal_class_bytes(
    internal_name: &str,
    member_refs: &[(&str, &str)],
    mixin_target_and_method: Option<(&str, &str)>,
) -> Vec<u8> {
    let mut cp: Vec<Vec<u8>> = Vec::new();
    let add_utf8 = |cp: &mut Vec<Vec<u8>>, s: &str| -> u16 {
        let mut entry = vec![1u8];
        entry.extend_from_slice(&(s.len() as u16).to_be_bytes());
        entry.extend_from_slice(s.as_bytes());
        cp.push(entry);
        cp.len() as u16
    };
    let add_class = |cp: &mut Vec<Vec<u8>>, name_idx: u16| -> u16 {
        let mut entry = vec![7u8];
        entry.extend_from_slice(&name_idx.to_be_bytes());
        cp.push(entry);
        cp.len() as u16
    };
    let add_nat = |cp: &mut Vec<Vec<u8>>, name_idx: u16, desc_idx: u16| -> u16 {
        let mut entry = vec![12u8];
        entry.extend_from_slice(&name_idx.to_be_bytes());
        entry.extend_from_slice(&desc_idx.to_be_bytes());
        cp.push(entry);
        cp.len() as u16
    };
    let add_methodref = |cp: &mut Vec<Vec<u8>>, cls_idx: u16, nat_idx: u16| -> u16 {
        let mut entry = vec![10u8];
        entry.extend_from_slice(&cls_idx.to_be_bytes());
        entry.extend_from_slice(&nat_idx.to_be_bytes());
        cp.push(entry);
        cp.len() as u16
    };

    let this_utf8 = add_utf8(&mut cp, internal_name);
    let this_cls = add_class(&mut cp, this_utf8);
    let super_utf8 = add_utf8(&mut cp, "java/lang/Object");
    let super_cls = add_class(&mut cp, super_utf8);
    let void_desc = add_utf8(&mut cp, "()V");

    for (ref_cls, ref_mem) in member_refs {
        let rc_u = add_utf8(&mut cp, ref_cls);
        let rc_c = add_class(&mut cp, rc_u);
        let rm_u = add_utf8(&mut cp, ref_mem);
        let nat = add_nat(&mut cp, rm_u, void_desc);
        let _ = add_methodref(&mut cp, rc_c, nat);
    }

    let mut method_section = Vec::new();
    let mut class_attrs = Vec::new();

    if let Some((target_internal, target_method)) = mixin_target_and_method {
        let ria_utf8 = add_utf8(&mut cp, "RuntimeInvisibleAnnotations");
        let mixin_ty = add_utf8(&mut cp, "Lorg/spongepowered/asm/mixin/Mixin;");
        let value_key = add_utf8(&mut cp, "value");
        let target_desc = add_utf8(&mut cp, &format!("L{target_internal};"));
        let inject_ty = add_utf8(&mut cp, "Lorg/spongepowered/asm/mixin/injection/Inject;");
        let method_key = add_utf8(&mut cp, "method");
        let method_val = add_utf8(&mut cp, target_method);
        let hook_name = add_utf8(&mut cp, "onHook");

        // Class-level @Mixin(value = { L<target>; })
        let mut cls_ann = Vec::new();
        cls_ann.extend_from_slice(&1u16.to_be_bytes()); // num_annotations
        cls_ann.extend_from_slice(&mixin_ty.to_be_bytes());
        cls_ann.extend_from_slice(&1u16.to_be_bytes()); // num_element_value_pairs
        cls_ann.extend_from_slice(&value_key.to_be_bytes());
        cls_ann.push(b'[');
        cls_ann.extend_from_slice(&1u16.to_be_bytes());
        cls_ann.push(b'c');
        cls_ann.extend_from_slice(&target_desc.to_be_bytes());

        class_attrs.extend_from_slice(&1u16.to_be_bytes()); // attributes_count
        class_attrs.extend_from_slice(&ria_utf8.to_be_bytes());
        class_attrs.extend_from_slice(&(cls_ann.len() as u32).to_be_bytes());
        class_attrs.extend_from_slice(&cls_ann);

        // Method-level @Inject(method = { "<target_method>" })
        let mut m_ann = Vec::new();
        m_ann.extend_from_slice(&1u16.to_be_bytes());
        m_ann.extend_from_slice(&inject_ty.to_be_bytes());
        m_ann.extend_from_slice(&1u16.to_be_bytes());
        m_ann.extend_from_slice(&method_key.to_be_bytes());
        m_ann.push(b'[');
        m_ann.extend_from_slice(&1u16.to_be_bytes());
        m_ann.push(b's');
        m_ann.extend_from_slice(&method_val.to_be_bytes());

        method_section.extend_from_slice(&1u16.to_be_bytes()); // methods_count
        method_section.extend_from_slice(&0x0001u16.to_be_bytes()); // ACC_PUBLIC
        method_section.extend_from_slice(&hook_name.to_be_bytes());
        method_section.extend_from_slice(&void_desc.to_be_bytes());
        method_section.extend_from_slice(&1u16.to_be_bytes()); // method attributes_count
        method_section.extend_from_slice(&ria_utf8.to_be_bytes());
        method_section.extend_from_slice(&(m_ann.len() as u32).to_be_bytes());
        method_section.extend_from_slice(&m_ann);
    } else {
        method_section.extend_from_slice(&0u16.to_be_bytes()); // methods_count = 0
        class_attrs.extend_from_slice(&0u16.to_be_bytes()); // attributes_count = 0
    }

    let mut out = Vec::new();
    out.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes()); // minor
    out.extend_from_slice(&61u16.to_be_bytes()); // major (Java 17)
    out.extend_from_slice(&((cp.len() + 1) as u16).to_be_bytes());
    for entry in cp {
        out.extend_from_slice(&entry);
    }
    out.extend_from_slice(&0x0021u16.to_be_bytes()); // access_flags
    out.extend_from_slice(&this_cls.to_be_bytes());
    out.extend_from_slice(&super_cls.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes()); // interfaces_count
    out.extend_from_slice(&0u16.to_be_bytes()); // fields_count
    out.extend_from_slice(&method_section);
    out.extend_from_slice(&class_attrs);
    out
}

#[test]
fn export_unknowns_json_deduplicates_ranks_and_extracts_jar_bytecode_context() {
    use crate::export::{UnknownsExport, export_unknowns_json};
    use crate::storage::AppPaths;

    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path().to_path_buf());
    paths.ensure_dirs().expect("ensure dirs");

    // Build a real cached JAR for alpha-mod with:
    // - `com/example/alpha/ChunkHelper.class` referencing `net/minecraft/world/level/CustomChunk#getLight` & `#setDirty`
    // - `com/example/alpha/mixin/LevelRendererMixin.class` targeting `net/minecraft/client/renderer/LevelRenderer#renderSky`
    let helper_class = make_minimal_class_bytes(
        "com/example/alpha/ChunkHelper",
        &[
            ("net/minecraft/world/level/CustomChunk", "getLight"),
            ("net/minecraft/world/level/CustomChunk", "setDirty"),
        ],
        None,
    );
    let mixin_class = make_minimal_class_bytes(
        "com/example/alpha/mixin/LevelRendererMixin",
        &[],
        Some(("net/minecraft/client/renderer/LevelRenderer", "renderSky")),
    );

    let mut jar_buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut jar_buf);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("com/example/alpha/ChunkHelper.class", opts)
            .unwrap();
        zw.write_all(&helper_class).unwrap();
        zw.start_file("com/example/alpha/mixin/LevelRendererMixin.class", opts)
            .unwrap();
        zw.write_all(&mixin_class).unwrap();
        zw.finish().unwrap();
    }
    let jar_bytes = jar_buf.into_inner();
    let alpha_sha1 = sha1_hex(&jar_bytes);
    std::fs::write(paths.jar_path(&alpha_sha1), &jar_bytes).expect("write cached jar");

    let mut m1 = sample_manifest();
    m1.slug = "alpha-mod".into();
    m1.title = "Alpha Mod".into();
    m1.loader = "fabric".into();
    m1.sha1 = alpha_sha1.clone();
    m1.modrinth_url = "https://modrinth.com/mod/alpha-mod".into();
    m1.release_url = "https://modrinth.com/mod/alpha-mod/version/v1".into();
    m1.source_url = "https://github.com/example/alpha-mod".into();

    let mut rec1 = ModScanRecord::pending(m1, TargetKind::Horizon);
    rec1.verdict = ModVerdict::Partial;
    rec1.environment = "client".into();
    rec1.sha1.scanned_sha1 = Some(alpha_sha1.clone());
    rec1.unknown = vec![UnknownClass {
        class: "net.minecraft.world.level.CustomChunk".into(),
        members: vec!["getLight".into(), "setDirty".into()],
    }];
    rec1.unknown_mixins = vec!["net.minecraft.client.renderer.LevelRenderer#renderSky".into()];

    // Second mod (`beta-mod`) has NO cached JAR on disk (tests graceful fallback) and uses neoforge.
    let mut m2 = sample_manifest();
    m2.slug = "beta-mod".into();
    m2.title = "Beta Mod".into();
    m2.loader = "neoforge".into();
    m2.sha1 = "deadbeef".into();
    m2.modrinth_url = "https://modrinth.com/mod/beta-mod".into();
    m2.release_url = "https://modrinth.com/mod/beta-mod/version/v2".into();
    m2.source_url = String::new();

    let mut rec2 = ModScanRecord::pending(m2, TargetKind::Horizon);
    rec2.verdict = ModVerdict::NeedsAPerson;
    rec2.environment = "*".into();
    rec2.unknown = vec![
        UnknownClass {
            class: "net.minecraft.world.level.CustomChunk".into(),
            members: vec!["setDirty".into(), "getPos".into()],
        },
        UnknownClass {
            class: "net.neoforged.neoforge.common.RareHelper".into(),
            members: vec!["doThing".into()],
        },
    ];
    rec2.unknown_mixins = vec!["net.minecraft.client.renderer.LevelRenderer#renderSky".into()];

    let cache = ScanCache {
        schema_version: ScanCache::SCHEMA_VERSION,
        target: TargetKind::Horizon,
        hopper_commit: "abc1234".into(),
        hopper_commit_date: "2026-12-13".into(),
        library_entry_count: 512,
        updated_at: Utc::now(),
        mods: vec![rec1, rec2],
    };

    let out_file = tmp.path().join("exports").join("hopper-unknowns.json");
    let summary = export_unknowns_json(&out_file, &cache, &paths, None).expect("export json");

    assert_eq!(summary.total_mods_in_cache, 2);
    assert_eq!(summary.scanned_mods_with_unknowns, 2);
    assert_eq!(summary.jars_inspected, 1);
    assert_eq!(summary.jars_missing, 1);
    assert_eq!(summary.max_symbols, None);
    assert_eq!(summary.total_unknown_classes_available, 2);
    assert_eq!(summary.total_unknown_mixins_available, 1);
    assert_eq!(summary.total_unknown_symbols_available, 3);
    assert_eq!(summary.unknown_classes, 2);
    assert_eq!(summary.unknown_mixins, 1);
    assert_eq!(summary.total_unknown_symbols, 3);

    let parsed: UnknownsExport =
        serde_json::from_slice(&std::fs::read(&out_file).unwrap()).expect("valid json");
    assert_eq!(parsed.schema_version, UnknownsExport::SCHEMA_VERSION);
    assert_eq!(parsed.hopper_commit, "abc1234");
    assert_eq!(parsed.unknown_classes.len(), 2);

    // Ranked by mod_count descending: CustomChunk (2 mods) comes before RareHelper (1 mod)
    let first_cls = &parsed.unknown_classes[0];
    assert_eq!(first_cls.class, "net.minecraft.world.level.CustomChunk");
    assert_eq!(first_cls.package, "net.minecraft.world.level");
    assert_eq!(first_cls.mod_count, 2);
    assert_eq!(first_cls.loaders, vec!["fabric", "neoforge"]);
    assert_eq!(first_cls.members, vec!["getLight", "getPos", "setDirty"]);
    // `setDirty` is used by 2 mods, so it must rank first in member_usage
    assert_eq!(first_cls.member_usage[0].member, "setDirty");
    assert_eq!(first_cls.member_usage[0].mod_count, 2);
    assert!(first_cls.seen_in.contains(&"https://modrinth.com/mod/alpha-mod".to_string()));
    assert!(first_cls.seen_in.contains(&"https://github.com/example/alpha-mod".to_string()));

    // Alpha Mod's bytecode context was extracted from the real JAR
    let alpha_ctx = first_cls
        .mods
        .iter()
        .find(|m| m.slug == "alpha-mod")
        .expect("alpha-mod context");
    assert!(alpha_ctx.jar_inspected);
    assert_eq!(alpha_ctx.referencing_classes.len(), 1);
    assert_eq!(
        alpha_ctx.referencing_classes[0].class_name,
        "com.example.alpha.ChunkHelper"
    );
    assert!(!alpha_ctx.referencing_classes[0].is_mixin);
    assert_eq!(
        alpha_ctx.referencing_classes[0].members_referenced,
        vec!["getLight", "setDirty"]
    );

    // Beta Mod gracefully falls back when its cached JAR is absent
    let beta_ctx = first_cls
        .mods
        .iter()
        .find(|m| m.slug == "beta-mod")
        .expect("beta-mod context");
    assert!(!beta_ctx.jar_inspected);
    assert!(beta_ctx.referencing_classes.is_empty());

    // Unknown mixin splits class/method and extracts `@Mixin` class context from Alpha Mod's JAR
    assert_eq!(parsed.unknown_mixins.len(), 1);
    let mix = &parsed.unknown_mixins[0];
    assert_eq!(mix.target, "net.minecraft.client.renderer.LevelRenderer#renderSky");
    assert_eq!(mix.class, "net.minecraft.client.renderer.LevelRenderer");
    assert_eq!(mix.method.as_deref(), Some("renderSky"));
    assert_eq!(mix.package, "net.minecraft.client.renderer");
    assert_eq!(mix.mod_count, 2);
    let alpha_mix = mix
        .mods
        .iter()
        .find(|m| m.slug == "alpha-mod")
        .expect("alpha-mod mixin context");
    assert!(alpha_mix.jar_inspected);
    assert_eq!(alpha_mix.mixin_classes.len(), 1);
    assert_eq!(
        alpha_mix.mixin_classes[0].mixin_class,
        "com.example.alpha.mixin.LevelRendererMixin"
    );
    assert_eq!(
        alpha_mix.mixin_classes[0].targets,
        vec!["net.minecraft.client.renderer.LevelRenderer"]
    );
    assert_eq!(alpha_mix.mixin_classes[0].methods, vec!["renderSky"]);
}

#[test]
fn export_unknowns_json_respects_max_symbols_limit_and_ranks_globally() {
    use crate::export::build_unknowns_export;
    use crate::storage::AppPaths;

    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path().to_path_buf());
    paths.ensure_dirs().expect("ensure dirs");

    let make_mod = |slug: &str, classes: &[&str], mixins: &[&str]| {
        let mut m = sample_manifest();
        m.slug = slug.into();
        m.title = slug.into();
        let mut rec = ModScanRecord::pending(m, TargetKind::Horizon);
        rec.verdict = ModVerdict::Partial;
        rec.unknown = classes
            .iter()
            .map(|c| UnknownClass {
                class: (*c).into(),
                members: vec!["foo".into()],
            })
            .collect();
        rec.unknown_mixins = mixins.iter().map(|s| (*s).into()).collect();
        rec
    };

    // Frequencies:
    // - net.minecraft.TopClass: 3 mods
    // - net.minecraft.TopMixin#tick: 2 mods
    // - net.minecraft.MidClass: 2 mods (1 member -> beats TopMixin on tie because member_count=1 > 0)
    // - net.minecraft.LowClass: 1 mod
    // - net.minecraft.LowMixin#render: 1 mod
    let cache = ScanCache {
        schema_version: ScanCache::SCHEMA_VERSION,
        target: TargetKind::Horizon,
        hopper_commit: "abc1234".into(),
        hopper_commit_date: "2026-12-13".into(),
        library_entry_count: 512,
        updated_at: Utc::now(),
        mods: vec![
            make_mod(
                "m1",
                &["net.minecraft.TopClass", "net.minecraft.MidClass", "net.minecraft.LowClass"],
                &["net.minecraft.TopMixin#tick"],
            ),
            make_mod(
                "m2",
                &["net.minecraft.TopClass", "net.minecraft.MidClass"],
                &["net.minecraft.TopMixin#tick", "net.minecraft.LowMixin#render"],
            ),
            make_mod("m3", &["net.minecraft.TopClass"], &[]),
        ],
    };

    let limited = build_unknowns_export(&cache, &paths, Some(3));
    assert_eq!(limited.summary.max_symbols, Some(3));
    assert_eq!(limited.summary.total_unknown_classes_available, 3);
    assert_eq!(limited.summary.total_unknown_mixins_available, 2);
    assert_eq!(limited.summary.total_unknown_symbols_available, 5);
    assert_eq!(limited.summary.total_unknown_symbols, 3);
    assert_eq!(limited.summary.unknown_classes, 2);
    assert_eq!(limited.summary.unknown_mixins, 1);
    assert_eq!(limited.unknown_classes[0].class, "net.minecraft.TopClass");
    assert_eq!(limited.unknown_classes[1].class, "net.minecraft.MidClass");
    assert_eq!(limited.unknown_mixins[0].target, "net.minecraft.TopMixin#tick");

    // A limit larger than total available exports everything cleanly.
    let generous = build_unknowns_export(&cache, &paths, Some(100));
    assert_eq!(generous.summary.total_unknown_symbols, 5);
    assert_eq!(generous.unknown_classes.len(), 3);
    assert_eq!(generous.unknown_mixins.len(), 2);
}

#[test]
fn export_mod_unknowns_json_scopes_to_single_mod_and_sets_scoped_mod() {
    use crate::export::{UnknownsExport, export_mod_unknowns_json};
    use crate::storage::AppPaths;

    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path().to_path_buf());
    paths.ensure_dirs().expect("ensure dirs");

    let mut m1 = sample_manifest();
    m1.slug = "alpha-mod".into();
    m1.title = "Alpha Mod".into();
    let mut rec1 = ModScanRecord::pending(m1, TargetKind::Horizon);
    rec1.verdict = ModVerdict::Partial;
    rec1.unknown = vec![UnknownClass {
        class: "net.minecraft.AlphaOnly".into(),
        members: vec!["run".into()],
    }];
    rec1.unknown_mixins = vec!["net.minecraft.AlphaMixin#hook".into()];

    let mut m2 = sample_manifest();
    m2.slug = "beta-mod".into();
    m2.title = "Beta Mod".into();
    let mut rec2 = ModScanRecord::pending(m2, TargetKind::Horizon);
    rec2.verdict = ModVerdict::Partial;
    rec2.unknown = vec![UnknownClass {
        class: "net.minecraft.BetaOnly".into(),
        members: vec!["tick".into()],
    }];
    rec2.unknown_mixins = vec!["net.minecraft.BetaMixin#render".into()];

    let cache = ScanCache {
        schema_version: ScanCache::SCHEMA_VERSION,
        target: TargetKind::Horizon,
        hopper_commit: "abc1234".into(),
        hopper_commit_date: "2026-12-14".into(),
        library_entry_count: 512,
        updated_at: Utc::now(),
        mods: vec![rec1.clone(), rec2],
    };

    let out_file = tmp.path().join("alpha-unknowns.json");
    let summary = export_mod_unknowns_json(&out_file, &cache, &rec1, &paths)
        .expect("export single mod json");

    assert_eq!(summary.scoped_mod.as_deref(), Some("alpha-mod"));
    assert_eq!(summary.total_mods_in_cache, 1);
    assert_eq!(summary.scanned_mods_with_unknowns, 1);
    assert_eq!(summary.unknown_classes, 1);
    assert_eq!(summary.unknown_mixins, 1);
    assert_eq!(summary.total_unknown_symbols, 2);

    let parsed: UnknownsExport =
        serde_json::from_str(&std::fs::read_to_string(&out_file).expect("read json"))
            .expect("parse json");
    assert_eq!(parsed.summary.scoped_mod.as_deref(), Some("alpha-mod"));
    assert_eq!(parsed.unknown_classes.len(), 1);
    assert_eq!(parsed.unknown_classes[0].class, "net.minecraft.AlphaOnly");
    assert_eq!(parsed.unknown_mixins.len(), 1);
    assert_eq!(parsed.unknown_mixins[0].target, "net.minecraft.AlphaMixin#hook");
}

#[test]
fn gpu_select_linux_igpu_hybrid_intel_nvidia() {
    use crate::gpu::{
        DrmGpuCard, PCI_CLASS_3D, PCI_CLASS_VGA, PCI_VENDOR_INTEL, PCI_VENDOR_NVIDIA,
        select_linux_igpu,
    };

    let cards = vec![
        DrmGpuCard {
            card_name: "card0".into(),
            vendor_id: PCI_VENDOR_INTEL,
            device_id: 0x9a49,
            pci_class: PCI_CLASS_VGA,
            boot_vga: true,
        },
        DrmGpuCard {
            card_name: "card1".into(),
            vendor_id: PCI_VENDOR_NVIDIA,
            device_id: 0x25a0,
            pci_class: PCI_CLASS_3D,
            boot_vga: false,
        },
    ];

    let plan = select_linux_igpu(&cards).expect("should pick Intel iGPU");
    assert_eq!(plan.igpu_vendor_id, PCI_VENDOR_INTEL);
    assert_eq!(plan.igpu_device_id, 0x9a49);
    assert_eq!(plan.zed_device_id, "0x9a49");
    assert_eq!(plan.mesa_vk_device_select, "8086:9a49!");
    assert!(plan.disable_nvidia_vulkan);
    assert!(plan.filter_nvidia_egl);
}

#[test]
fn gpu_select_linux_igpu_hybrid_amd_dual_gpu() {
    use crate::gpu::{DrmGpuCard, PCI_CLASS_VGA, PCI_VENDOR_AMD, select_linux_igpu};

    let cards = vec![
        DrmGpuCard {
            card_name: "card0".into(),
            vendor_id: PCI_VENDOR_AMD,
            device_id: 0x1681,
            pci_class: PCI_CLASS_VGA,
            boot_vga: true,
        },
        DrmGpuCard {
            card_name: "card1".into(),
            vendor_id: PCI_VENDOR_AMD,
            device_id: 0x73df,
            pci_class: PCI_CLASS_VGA,
            boot_vga: false,
        },
    ];

    let plan = select_linux_igpu(&cards).expect("should pick boot VGA AMD iGPU");
    assert_eq!(plan.igpu_vendor_id, PCI_VENDOR_AMD);
    assert_eq!(plan.igpu_device_id, 0x1681);
    assert_eq!(plan.zed_device_id, "0x1681");
    assert_eq!(plan.mesa_vk_device_select, "1002:1681!");
    assert!(!plan.disable_nvidia_vulkan);
    assert!(!plan.filter_nvidia_egl);
}

#[test]
fn gpu_select_linux_igpu_skips_nvidia_primary_and_single_gpu() {
    use crate::gpu::{
        DrmGpuCard, PCI_CLASS_VGA, PCI_VENDOR_AMD, PCI_VENDOR_INTEL, PCI_VENDOR_NVIDIA,
        select_linux_igpu,
    };

    // Desktop where NVIDIA drives the primary monitor (`boot_vga = 1`)
    let nvidia_primary = vec![
        DrmGpuCard {
            card_name: "card0".into(),
            vendor_id: PCI_VENDOR_AMD,
            device_id: 0x164e,
            pci_class: PCI_CLASS_VGA,
            boot_vga: false,
        },
        DrmGpuCard {
            card_name: "card1".into(),
            vendor_id: PCI_VENDOR_NVIDIA,
            device_id: 0x2684,
            pci_class: PCI_CLASS_VGA,
            boot_vga: true,
        },
    ];
    assert!(select_linux_igpu(&nvidia_primary).is_none());

    // Single-GPU hosts
    let single_nvidia = vec![DrmGpuCard {
        card_name: "card0".into(),
        vendor_id: PCI_VENDOR_NVIDIA,
        device_id: 0x2684,
        pci_class: PCI_CLASS_VGA,
        boot_vga: true,
    }];
    assert!(select_linux_igpu(&single_nvidia).is_none());

    let single_intel = vec![DrmGpuCard {
        card_name: "card0".into(),
        vendor_id: PCI_VENDOR_INTEL,
        device_id: 0x9a49,
        pci_class: PCI_CLASS_VGA,
        boot_vga: true,
    }];
    assert!(select_linux_igpu(&single_intel).is_none());
}

#[test]
fn gpu_select_linux_igpu_fallback_without_boot_vga() {
    use crate::gpu::{
        DrmGpuCard, PCI_CLASS_3D, PCI_CLASS_VGA, PCI_VENDOR_INTEL, PCI_VENDOR_NVIDIA,
        select_linux_igpu,
    };

    let cards = vec![
        DrmGpuCard {
            card_name: "card0".into(),
            vendor_id: PCI_VENDOR_INTEL,
            device_id: 0x46a6,
            pci_class: PCI_CLASS_VGA,
            boot_vga: false,
        },
        DrmGpuCard {
            card_name: "card1".into(),
            vendor_id: PCI_VENDOR_NVIDIA,
            device_id: 0x28e0,
            pci_class: PCI_CLASS_3D,
            boot_vga: false,
        },
    ];

    let plan = select_linux_igpu(&cards).expect("fallback should select Intel VGA");
    assert_eq!(plan.igpu_vendor_id, PCI_VENDOR_INTEL);
    assert_eq!(plan.igpu_device_id, 0x46a6);
    assert!(plan.disable_nvidia_vulkan);
    assert!(plan.filter_nvidia_egl);
}

#[test]
fn gpu_read_drm_cards_and_filter_egl_vendors() {
    use crate::gpu::{
        PCI_CLASS_3D, PCI_CLASS_VGA, PCI_VENDOR_INTEL, PCI_VENDOR_NVIDIA,
        filter_non_nvidia_egl_vendors, is_drm_card_dir_name, parse_sysfs_hex,
        read_drm_cards_from_dir,
    };
    use std::path::PathBuf;

    assert_eq!(parse_sysfs_hex("0x8086\n"), Some(0x8086));
    assert_eq!(parse_sysfs_hex("0X10DE"), Some(0x10de));
    assert_eq!(parse_sysfs_hex("030200"), Some(0x030200));
    assert_eq!(parse_sysfs_hex(""), None);
    assert!(is_drm_card_dir_name("card0"));
    assert!(is_drm_card_dir_name("card12"));
    assert!(!is_drm_card_dir_name("card0-eDP-1"));
    assert!(!is_drm_card_dir_name("renderD128"));
    assert!(!is_drm_card_dir_name("version"));

    let tmp = tempfile::tempdir().expect("tempdir");
    let c0 = tmp.path().join("card0/device");
    std::fs::create_dir_all(&c0).unwrap();
    std::fs::write(c0.join("vendor"), "0x8086\n").unwrap();
    std::fs::write(c0.join("device"), "0x9a49\n").unwrap();
    std::fs::write(c0.join("class"), "0x030000\n").unwrap();
    std::fs::write(c0.join("boot_vga"), "1\n").unwrap();

    let c1 = tmp.path().join("card1/device");
    std::fs::create_dir_all(&c1).unwrap();
    std::fs::write(c1.join("vendor"), "0x10de\n").unwrap();
    std::fs::write(c1.join("device"), "0x25a0\n").unwrap();
    std::fs::write(c1.join("class"), "0x030200\n").unwrap();
    std::fs::write(c1.join("boot_vga"), "0\n").unwrap();

    // Ignored entries matching real /sys/class/drm layout
    std::fs::create_dir_all(tmp.path().join("card0-eDP-1")).unwrap();
    std::fs::create_dir_all(tmp.path().join("renderD128")).unwrap();
    std::fs::write(tmp.path().join("version"), "drm 1.1.0\n").unwrap();

    let cards = read_drm_cards_from_dir(tmp.path());
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].card_name, "card0");
    assert_eq!(cards[0].vendor_id, PCI_VENDOR_INTEL);
    assert_eq!(cards[0].device_id, 0x9a49);
    assert_eq!(cards[0].pci_class, PCI_CLASS_VGA);
    assert!(cards[0].boot_vga);
    assert_eq!(cards[1].card_name, "card1");
    assert_eq!(cards[1].vendor_id, PCI_VENDOR_NVIDIA);
    assert_eq!(cards[1].device_id, 0x25a0);
    assert_eq!(cards[1].pci_class, PCI_CLASS_3D);
    assert!(!cards[1].boot_vga);

    let with_nvidia = vec![
        PathBuf::from("/usr/share/glvnd/egl_vendor.d/10_nvidia.json"),
        PathBuf::from("/usr/share/glvnd/egl_vendor.d/50_mesa.json"),
    ];
    assert_eq!(
        filter_non_nvidia_egl_vendors(&with_nvidia).as_deref(),
        Some("/usr/share/glvnd/egl_vendor.d/50_mesa.json")
    );

    let mesa_only = vec![PathBuf::from("/usr/share/glvnd/egl_vendor.d/50_mesa.json")];
    assert_eq!(filter_non_nvidia_egl_vendors(&mesa_only), None);
}

#[test]
fn app_updater_parses_release_metadata_and_checksums() {
    use crate::app_updater::{
        GitHubRelease, GitHubReleaseAsset, parse_asset_digest_sha256,
        parse_commit_sha_from_release_name, parse_sha256_for_asset, platform_target_for,
        select_latest_release_for_target,
    };
    use chrono::DateTime;

    assert_eq!(
        parse_commit_sha_from_release_name("Nightly (abfc47171f98f5d776a2ba9b5b3e11b41f8f1942)")
            .as_deref(),
        Some("abfc47171f98f5d776a2ba9b5b3e11b41f8f1942")
    );
    assert_eq!(
        parse_commit_sha_from_release_name("Build (ABFC471)").as_deref(),
        Some("abfc471")
    );
    assert_eq!(parse_commit_sha_from_release_name("v0.2.0"), None);

    let h1 = "8c1af89595862c5dab23299a9d04d0c31dd5a79cb9b65d0dfc6849a54486e385";
    let h2 = "9522bc2e1de824b6c26f281f51458229c2420af60d4d3c3035b4a61a69821246";
    assert_eq!(
        parse_sha256_for_asset(
            &format!("{h1}  modscan-md3e-linux-x86_64.tar.gz\n"),
            "modscan-md3e-linux-x86_64.tar.gz"
        )
        .as_deref(),
        Some(h1)
    );
    assert_eq!(
        parse_sha256_for_asset(
            &format!("{h2}  modscan-md3e-windows-x86_64.zip\r\n"),
            "modscan-md3e-windows-x86_64.zip"
        )
        .as_deref(),
        Some(h2)
    );
    let combined = format!(
        "{h1} *modscan-md3e-linux-x86_64.tar.gz\n{h2}  modscan-md3e-windows-x86_64.zip\r\n"
    );
    assert_eq!(
        parse_sha256_for_asset(&combined, "modscan-md3e-windows-x86_64.zip").as_deref(),
        Some(h2)
    );
    assert_eq!(
        parse_sha256_for_asset(h1, "modscan-md3e-linux-x86_64.tar.gz").as_deref(),
        Some(h1)
    );
    assert_eq!(
        parse_asset_digest_sha256(Some(&format!("sha256:{h1}"))).as_deref(),
        Some(h1)
    );

    let target = platform_target_for("linux", "x86_64").expect("linux target");
    let releases = vec![
        GitHubRelease {
            tag_name: "v0.1.0".into(),
            name: "v0.1.0".into(),
            body: String::new(),
            draft: false,
            prerelease: false,
            html_url: "https://example.com/v0.1.0".into(),
            published_at: DateTime::parse_from_rfc3339("2026-12-10T00:00:00Z")
                .ok()
                .map(|d| d.to_utc()),
            assets: vec![GitHubReleaseAsset {
                name: target.archive_name.into(),
                size: 100,
                browser_download_url: "https://example.com/old.tar.gz".into(),
                updated_at: DateTime::parse_from_rfc3339("2026-12-10T00:00:00Z")
                    .ok()
                    .map(|d| d.to_utc()),
                digest: None,
            }],
        },
        GitHubRelease {
            tag_name: "nightly".into(),
            name: "Nightly (abfc47171f98f5d776a2ba9b5b3e11b41f8f1942)".into(),
            body: String::new(),
            draft: false,
            prerelease: true,
            html_url: "https://example.com/nightly".into(),
            // Older published_at than v0.1.0, newer asset.updated_at
            published_at: DateTime::parse_from_rfc3339("2026-12-09T13:07:50Z")
                .ok()
                .map(|d| d.to_utc()),
            assets: vec![
                GitHubReleaseAsset {
                    name: target.archive_name.into(),
                    size: 200,
                    browser_download_url: "https://example.com/nightly.tar.gz".into(),
                    updated_at: DateTime::parse_from_rfc3339("2026-12-14T17:13:13Z")
                        .ok()
                        .map(|d| d.to_utc()),
                    digest: Some(format!("sha256:{h1}")),
                },
                GitHubReleaseAsset {
                    name: "SHA256SUMS.txt".into(),
                    size: 99,
                    browser_download_url: "https://example.com/SHA256SUMS.txt".into(),
                    updated_at: None,
                    digest: None,
                },
            ],
        },
        GitHubRelease {
            tag_name: "draft-tag".into(),
            name: "Draft (1111111111111111111111111111111111111111)".into(),
            body: String::new(),
            draft: true,
            prerelease: false,
            html_url: "https://example.com/draft".into(),
            published_at: DateTime::parse_from_rfc3339("2026-12-20T00:00:00Z")
                .ok()
                .map(|d| d.to_utc()),
            assets: vec![GitHubReleaseAsset {
                name: target.archive_name.into(),
                size: 300,
                browser_download_url: "https://example.com/draft.tar.gz".into(),
                updated_at: DateTime::parse_from_rfc3339("2026-12-20T00:00:00Z")
                    .ok()
                    .map(|d| d.to_utc()),
                digest: None,
            }],
        },
        GitHubRelease {
            tag_name: "macos-only".into(),
            name: "macOS only".into(),
            body: String::new(),
            draft: false,
            prerelease: false,
            html_url: "https://example.com/mac".into(),
            published_at: DateTime::parse_from_rfc3339("2026-12-22T00:00:00Z")
                .ok()
                .map(|d| d.to_utc()),
            assets: vec![GitHubReleaseAsset {
                name: "modscan-md3e-macos-arm64.tar.gz".into(),
                size: 300,
                browser_download_url: "https://example.com/mac.tar.gz".into(),
                updated_at: DateTime::parse_from_rfc3339("2026-12-22T00:00:00Z")
                    .ok()
                    .map(|d| d.to_utc()),
                digest: None,
            }],
        },
    ];

    let selected = select_latest_release_for_target(&releases, &target).expect("select nightly");
    assert_eq!(selected.tag_name, "nightly");
    assert_eq!(selected.short_sha.as_deref(), Some("abfc471"));
    assert_eq!(
        selected.checksum_url.as_deref(),
        Some("https://example.com/SHA256SUMS.txt")
    );
    assert_eq!(selected.asset_digest_sha256.as_deref(), Some(h1));
}

#[test]
fn app_updater_evaluates_availability() {
    use crate::app_updater::{
        BuildInfo, RemoteAppBuild, UpdateAvailability, evaluate_update_availability,
    };
    use chrono::DateTime;

    let remote_ts = DateTime::parse_from_rfc3339("2026-12-14T17:13:13Z")
        .unwrap()
        .to_utc();
    let older_ts = DateTime::parse_from_rfc3339("2026-12-10T10:00:00Z")
        .unwrap()
        .to_utc();
    let newer_ts = DateTime::parse_from_rfc3339("2026-12-15T10:00:00Z")
        .unwrap()
        .to_utc();

    let remote_nightly = RemoteAppBuild {
        tag_name: "nightly".into(),
        release_name: "Nightly (abfc47171f98f5d776a2ba9b5b3e11b41f8f1942)".into(),
        commit_sha: Some("abfc47171f98f5d776a2ba9b5b3e11b41f8f1942".into()),
        short_sha: Some("abfc471".into()),
        prerelease: true,
        html_url: "https://example.com".into(),
        asset_name: "modscan-md3e-linux-x86_64.tar.gz".into(),
        asset_url: "https://example.com/nightly.tar.gz".into(),
        asset_size: 100,
        asset_updated_at: Some(remote_ts),
        checksum_url: None,
        asset_digest_sha256: None,
    };

    let same_sha = BuildInfo {
        pkg_version: "0.1.0".into(),
        commit_sha: "abfc471".into(),
        short_sha: "abfc471".into(),
        build_ref: "main".into(),
        commit_timestamp: Some(remote_ts),
    };
    assert_eq!(
        evaluate_update_availability(&same_sha, &remote_nightly),
        UpdateAvailability::UpToDate
    );

    let older_sha = BuildInfo {
        pkg_version: "0.1.0".into(),
        commit_sha: "fff2b253a7fbd5e31760e982e965edad2d373bed".into(),
        short_sha: "fff2b25".into(),
        build_ref: "main".into(),
        commit_timestamp: Some(older_ts),
    };
    assert_eq!(
        evaluate_update_availability(&older_sha, &remote_nightly),
        UpdateAvailability::UpdateAvailable
    );

    let ahead_sha = BuildInfo {
        pkg_version: "0.1.0".into(),
        commit_sha: "deadbeef00000000000000000000000000000000".into(),
        short_sha: "deadbee".into(),
        build_ref: "main".into(),
        commit_timestamp: Some(newer_ts),
    };
    assert_eq!(
        evaluate_update_availability(&ahead_sha, &remote_nightly),
        UpdateAvailability::LocalAhead
    );

    let remote_semver = RemoteAppBuild {
        tag_name: "v0.2.0".into(),
        release_name: "v0.2.0".into(),
        commit_sha: None,
        short_sha: None,
        prerelease: false,
        ..remote_nightly
    };
    let unknown_sha = BuildInfo {
        pkg_version: "0.1.0".into(),
        commit_sha: "unknown".into(),
        short_sha: "unknown".into(),
        build_ref: String::new(),
        commit_timestamp: None,
    };
    assert_eq!(
        evaluate_update_availability(&unknown_sha, &remote_semver),
        UpdateAvailability::UpdateAvailable
    );
}

#[test]
fn app_updater_extracts_verifies_replaces_and_rejects_traversal() {
    use crate::app_updater::{
        extract_binary_from_tar_gz, extract_binary_from_zip, replace_executable, sha256_hex,
    };
    use flate2::Compression;
    use flate2::write::GzEncoder;

    let tmp = tempfile::tempdir().expect("tempdir");

    // 1. Real .tar.gz with `./modscan-md3e` (matches ci.yml `tar -czf ... -C dist .`)
    let tar_path = tmp.path().join("modscan-md3e-linux-x86_64.tar.gz");
    let new_bin_bytes = b"#!/bin/sh\necho updated\n";
    {
        let tar_file = std::fs::File::create(&tar_path).unwrap();
        let gz = GzEncoder::new(tar_file, Compression::default());
        let mut builder = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        header.set_size(new_bin_bytes.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, "./modscan-md3e", &new_bin_bytes[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }

    let archive_bytes = std::fs::read(&tar_path).unwrap();
    assert_eq!(sha256_hex(&archive_bytes).len(), 64);

    let staged_unix = tmp.path().join("modscan-md3e.new");
    let target_unix = tmp.path().join("modscan-md3e");
    std::fs::write(&target_unix, b"old-binary").unwrap();

    extract_binary_from_tar_gz(&tar_path, "modscan-md3e", &staged_unix)
        .expect("extract tar.gz binary");
    replace_executable(&staged_unix, &target_unix).expect("replace executable");
    assert_eq!(std::fs::read(&target_unix).unwrap(), new_bin_bytes);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&target_unix).unwrap().permissions().mode();
        assert_ne!(mode & 0o111, 0, "replaced binary must remain executable");
    }

    // 2. Real .zip with `modscan-md3e.exe`
    let zip_path = tmp.path().join("modscan-md3e-windows-x86_64.zip");
    let win_bin_bytes = b"MZ-updated-exe";
    {
        let zip_file = std::fs::File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(zip_file);
        writer
            .start_file("modscan-md3e.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(win_bin_bytes).unwrap();
        writer.finish().unwrap();
    }

    let staged_win = tmp.path().join("modscan-md3e.exe.new");
    extract_binary_from_zip(&zip_path, "modscan-md3e.exe", &staged_win)
        .expect("extract zip binary");
    assert_eq!(std::fs::read(&staged_win).unwrap(), win_bin_bytes);

    // 3. Path traversal rejection in zip
    let evil_zip = tmp.path().join("evil.zip");
    {
        let zip_file = std::fs::File::create(&evil_zip).unwrap();
        let mut writer = zip::ZipWriter::new(zip_file);
        writer
            .start_file("../evil", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"boom").unwrap();
        writer.finish().unwrap();
    }
    let err = extract_binary_from_zip(&evil_zip, "evil", &tmp.path().join("evil.out"))
        .expect_err("zip traversal must be rejected");
    assert!(err.to_string().contains("path traversal"));

    // 4. Path traversal rejection in tar.gz
    let evil_tar = tmp.path().join("evil.tar.gz");
    {
        let tar_file = std::fs::File::create(&evil_tar).unwrap();
        let gz = GzEncoder::new(tar_file, Compression::default());
        let mut builder = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        let raw_name = b"../evil";
        header.as_gnu_mut().unwrap().name[..raw_name.len()].copy_from_slice(raw_name);
        header.set_size(4);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append(&header, &b"boom"[..]).unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let err = extract_binary_from_tar_gz(&evil_tar, "evil", &tmp.path().join("evil-tar.out"))
        .expect_err("tar traversal must be rejected");
    assert!(err.to_string().contains("path traversal"));
}

