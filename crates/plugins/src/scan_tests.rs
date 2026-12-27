// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A 32-bit plug-in read through the 32-bit host, unchanged since, is read again once that
/// host is gone and settled as built for another processor, so the 64-bit host is never
/// asked to load it.
#[test]
fn a_bridged_file_is_settled_as_incompatible_once_the_32_bit_host_is_gone() {
    if !(cfg!(windows) && cfg!(target_arch = "x86_64")) {
        return;
    }
    let dir = std::env::temp_dir().join(format!("suhina-scan-unbridged-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut pe = vec![0u8; 0x100];
    pe[0..2].copy_from_slice(b"MZ");
    pe[0x3C..0x40].copy_from_slice(&0x80_u32.to_le_bytes());
    pe[0x80..0x84].copy_from_slice(b"PE\0\0");
    pe[0x84..0x86].copy_from_slice(&0x014C_u16.to_le_bytes());
    let file = dir.join("Old.dll");
    std::fs::write(&file, &pe).unwrap();
    let (modified, size) = stamp(&file).unwrap();
    let mut catalog = Catalog::new();
    let read = PluginInfo { path: file.clone(), ..plugin("4F6C6431") };
    catalog.entries.push(Entry {
        path: file.clone(),
        bundle: None,
        modified,
        size,
        scanned: Scanned::Plugins(vec![read]),
        tried: 1,
    });
    // No `suhina-plugin-host-32.exe` beside this host. Only a VST2 folder takes a `.dll`.
    let host = dir.join(format!("suhina-plugin-host{}", std::env::consts::EXE_SUFFIX));
    let folders = [(dir.clone(), FolderFormat::Vst2)];
    let report = catalog.scan_folders(&host, &folders, Duration::from_secs(5));
    assert_eq!((report.unchanged, report.read.as_slice()), (0, std::slice::from_ref(&file)));
    assert!(matches!(catalog.entries()[0].scanned, Scanned::Incompatible(_)), "{:?}", catalog.entries());
    assert_eq!(catalog.plugins().count(), 0);
    // Settled: the next scan leaves it as it is.
    assert_eq!(catalog.scan_folders(&host, &folders, Duration::from_secs(5)).unchanged, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_format_reads_back_from_its_name_and_has_a_label() {
    for format in PluginFormat::ALL {
        assert_eq!(PluginFormat::parse(format.name()), Some(format));
        assert_eq!(format.label().to_ascii_lowercase(), format.name());
    }
    assert_eq!(PluginFormat::parse("au"), Some(PluginFormat::Au));
    let mut thing = plugin("x");
    assert_eq!((thing.plugin_format(), thing.format()), (PluginFormat::Vst3, "vst3"));
    thing.path = PathBuf::from("/clap/Thing.clap");
    assert_eq!(thing.plugin_format(), PluginFormat::Clap);
    thing.path = PathBuf::from("test:vst2");
    assert_eq!(thing.plugin_format(), PluginFormat::Vst2);
    thing.path = PathBuf::from("au:aufx/lpas/appl");
    assert_eq!((thing.plugin_format(), thing.format()), (PluginFormat::Au, "au"));
    assert_eq!(thing.spec(), "au:aufx/lpas/appl");
    thing.path = PathBuf::from("au3:aufx/tsu3/Suhn");
    assert_eq!((thing.plugin_format(), thing.format()), (PluginFormat::Au, "au"));
    assert_eq!(thing.spec(), "au3:aufx/tsu3/Suhn");
}

#[cfg(target_os = "macos")]
#[test]
fn a_registry_answer_becomes_one_entry_per_audio_unit() {
    let value = serde_json::json!({ "plugins": [
        { "id": "aufx/lpas/appl", "name": "AULowpass", "vendor": "Apple", "version": "1.0.0",
          "features": ["audio-effect"], "bundle": "/System/Library/Components/CoreAudio.component" },
        { "id": "aumu/ARP3/Artu", "name": "ARP 2600 V3", "vendor": "Arturia", "version": "3.13.4",
          "features": ["instrument"] },
        { "id": "au3:aufx/tsu3/Suhn", "name": "Test AUv3", "vendor": "Suhina", "version": "1.0.0",
          "features": ["audio-effect"] },
        { "id": "aufx/old1/Old1", "name": "Old", "vendor": "Old", "version": "1",
          "features": ["audio-effect"], "bundle": "/Library/Audio/Plug-Ins/Components/Old.component",
          "incompatible": "Old is built for x86_64; this Mac runs arm64" },
        { "id": "", "name": "Broken" },
    ] });
    let entries = audio_unit_entries(&value);
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].path, PathBuf::from("au:aufx/lpas/appl"));
    assert_eq!(
        entries[0].scanned,
        Scanned::Plugins(vec![PluginInfo {
            path: PathBuf::from("au:aufx/lpas/appl"),
            id: "aufx/lpas/appl".into(),
            name: "AULowpass".into(),
            vendor: "Apple".into(),
            version: "1.0.0".into(),
            features: vec!["audio-effect".into()],
            replaces: Vec::new(),
            ara: false,
        }])
    );
    assert_eq!(
        entries[0].bundle.as_deref(),
        Some(std::path::Path::new("/System/Library/Components/CoreAudio.component"))
    );
    assert_eq!(entries[1].path, PathBuf::from("au:aumu/ARP3/Artu"));
    assert_eq!(entries[2].path, PathBuf::from("au3:aufx/tsu3/Suhn"));
    assert_eq!(
        entries[2].scanned,
        Scanned::Plugins(vec![PluginInfo {
            path: PathBuf::from("au3:aufx/tsu3/Suhn"),
            id: "au3:aufx/tsu3/Suhn".into(),
            name: "Test AUv3".into(),
            vendor: "Suhina".into(),
            version: "1.0.0".into(),
            features: vec!["audio-effect".into()],
            replaces: Vec::new(),
            ara: false,
        }])
    );
    assert_eq!(entries[3].path, PathBuf::from("au:aufx/old1/Old1"));
    assert_eq!(
        entries[3].bundle.as_deref(),
        Some(std::path::Path::new("/Library/Audio/Plug-Ins/Components/Old.component"))
    );
    assert_eq!(entries[3].scanned, Scanned::Incompatible("Old is built for x86_64; this Mac runs arm64".into()));
}

#[cfg(target_os = "macos")]
#[test]
fn a_registry_scan_that_does_not_answer_leaves_a_failed_row() {
    let mut catalog = Catalog::new();
    let report = catalog.scan_audio_units(Path::new("/no/such/suhina-plugin-host"), Duration::from_secs(1));
    assert_eq!(report.failed.len(), 1, "{report:?}");
    assert!(report.failed[0].1.contains("registry"), "{report:?}");
    assert!(
        catalog.failed().any(|(path, reason)| path == Path::new(AU_REGISTRY_PATH) && reason.contains("registry")),
        "the manager can say the registry did not answer"
    );
    catalog.forget_audio_units();
    assert!(catalog.failed().next().is_none(), "a later successful registry scan replaces it");
}

#[test]
fn an_audio_unit_scan_names_its_bundle_and_an_incompatible_unit() {
    let mut plugin = plugin("aufx/lpas/appl");
    plugin.path = PathBuf::from("au:aufx/lpas/appl");
    let found = ScannedAu {
        plugin: plugin.clone(),
        bundle: Some(PathBuf::from("/Library/Audio/Plug-Ins/Components/Lowpass.component")),
        incompatible: None,
    };
    let old = ScannedAu {
        plugin: PluginInfo { path: PathBuf::from("au:aufx/old1/Old1"), id: "aufx/old1/Old1".into(), ..plugin },
        bundle: None,
        incompatible: Some("Old is built for x86_64; this Mac runs arm64".into()),
    };
    let value: Value = serde_json::from_str(&scan_json_au(&[found, old])).unwrap();
    let plugins = value["plugins"].as_array().unwrap();
    assert_eq!(plugins[0]["bundle"], "/Library/Audio/Plug-Ins/Components/Lowpass.component");
    assert_eq!(plugins[1]["incompatible"], "Old is built for x86_64; this Mac runs arm64");
}

#[cfg(target_os = "macos")]
#[test]
fn an_audio_units_bundle_survives_the_catalog() {
    let value = serde_json::json!({ "plugins": [
        { "id": "aufx/lpas/appl", "name": "AULowpass", "vendor": "Apple", "version": "1.0.0",
          "features": ["audio-effect"], "bundle": "/System/Library/Components/CoreAudio.component" },
    ] });
    let catalog = Catalog { entries: audio_unit_entries(&value), ..Catalog::default() };
    let plugin = catalog.plugins().next().unwrap();
    assert_eq!(
        catalog.bundle_for(plugin),
        Some(std::path::Path::new("/System/Library/Components/CoreAudio.component"))
    );
    let catalog = Catalog::from_json(&catalog.to_json());
    let plugin = catalog.plugins().next().unwrap();
    assert_eq!(
        catalog.bundle_for(plugin),
        Some(std::path::Path::new("/System/Library/Components/CoreAudio.component"))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn audio_units_leave_the_catalog_when_their_folders_are_all_off() {
    let mut catalog = Catalog::new();
    let mut unit = plugin("aufx/lpas/appl");
    unit.path = PathBuf::from("au:aufx/lpas/appl");
    catalog.insert(unit.path.clone(), vec![unit]);
    let mut extension = plugin("au3:aufx/tsu3/Suhn");
    extension.path = PathBuf::from("au3:aufx/tsu3/Suhn");
    catalog.insert(extension.path.clone(), vec![extension]);
    catalog.insert(PathBuf::from("/plugins/Thing.clap"), vec![plugin("com.example.thing")]);
    assert_eq!(catalog.plugins().count(), 3);

    catalog.forget_audio_units();
    assert_eq!(catalog.plugins().count(), 1, "the file's plug-in stays");
    assert!(catalog.find("aufx/lpas/appl").is_none());
    assert!(catalog.find("au3:aufx/tsu3/Suhn").is_none());
    assert!(catalog.find("com.example.thing").is_some());
}

#[test]
fn audio_units_are_supported_on_macos_only() {
    assert_eq!(PluginFormat::Au.supported(), cfg!(target_os = "macos"));
    assert_eq!(FolderFormat::Au.supported(), cfg!(target_os = "macos"));
    assert!(PluginFormat::ALL.into_iter().all(|format| format == PluginFormat::Au || format.supported()));
    assert!(FolderFormat::ADDABLE.into_iter().all(|format| format == FolderFormat::Au || format.supported()));
}

#[test]
fn an_audio_unit_catalog_entry_is_offered_only_on_macos() {
    let mut catalog = Catalog::new();
    let mut thing = plugin("aufx/lpas/appl");
    thing.path = PathBuf::from("au:aufx/lpas/appl");
    catalog.insert(thing.path.clone(), vec![thing]);
    assert_eq!(catalog.plugins().count(), usize::from(cfg!(target_os = "macos")));
    assert_eq!(catalog.find("aufx/lpas/appl").is_some(), cfg!(target_os = "macos"));
}

/// An Audio Unit folder is the registry's switch, not somewhere files are read: a `.component`
/// or a stray `.clap` in it is not taken for scanning.
#[test]
fn an_audio_unit_folder_is_not_walked_for_files() {
    let dir = std::env::temp_dir().join(format!("suhina-scan-au-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Thing.component")).unwrap();
    std::fs::write(dir.join("Stray.clap"), b"").unwrap();
    assert!(find_files_of(&[(dir.clone(), FolderFormat::Au)]).is_empty());
    assert_eq!(FolderFormat::Au.name(), "au");
    assert_eq!(FolderFormat::parse("au"), Some(FolderFormat::Au), "an AU folder switches the registry scan");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_registry_scan_keeps_the_audio_units_a_full_rescan_kept() {
    let mut catalog = Catalog::new();
    let path = PathBuf::from("au:aufx/lpas/appl");
    catalog.insert(path.clone(), vec![PluginInfo { path: path.clone(), ..plugin("aufx/lpas/appl") }]);
    catalog.insert(PathBuf::from("/vst3/Thing.vst3"), vec![plugin("ABC")]);
    // A full rescan drops the file rows first, but holds the Audio Units until the registry
    // answers.
    catalog.forget_files_keeping_audio_units();
    let held = |catalog: &Catalog, path: &Path| {
        catalog.entries().iter().any(|entry| entry.path == path && matches!(entry.scanned, Scanned::Plugins(_)))
    };
    assert_eq!(
        catalog.entries().iter().filter(|entry| matches!(entry.scanned, Scanned::Plugins(_))).count(),
        1,
        "only the Audio Unit is left to replace"
    );
    assert!(held(&catalog, &path), "the Audio Unit is held before the registry answers");
    // The other systems have no Audio Unit registry: their scanner answers with an empty list.
    #[cfg(target_os = "macos")]
    {
        let missing = std::env::temp_dir().join("suhina-no-such-plugin-host");
        let report = catalog.scan_audio_units(&missing, Duration::from_millis(1));
        assert!(!report.failed.is_empty());
        assert!(held(&catalog, &path), "the cached Audio Unit stays");
        assert!(
            catalog.entries().iter().any(|entry| entry.path == Path::new("au:registry")),
            "the failed registry is reported"
        );
    }
}

fn plugin(id: &str) -> PluginInfo {
    PluginInfo {
        path: PathBuf::from("/vst3/Thing.vst3"),
        id: id.into(),
        name: "Thing".into(),
        vendor: "Maker".into(),
        version: "1".into(),
        features: Vec::new(),
        replaces: Vec::new(),
        ara: false,
    }
}

#[test]
fn a_compatibility_list_is_read_as_plugins_write_it() {
    let new = "ABCDEF019182FAEB49746D78426E6477";
    let mut plugins = [plugin(new), plugin("00000000000000000000000000000001")];
    // Lower-case ids, trailing commas and a trailing NUL, as some plug-ins write it; a
    // malformed id and a duplicate are left out.
    let text = format!(
        "[ {{ \"New\": \"{}\", \"Old\": [ \"5653544761696e6761696e0000000000\", \"short\", \
             \"5653544761696E6761696E0000000000\", ], }}, ]\0",
        new.to_lowercase()
    );
    apply_compatibility_text(&mut plugins, &text);
    assert_eq!(plugins[0].replaces, ["5653544761696E6761696E0000000000"]);
    assert!(plugins[1].replaces.is_empty());
    // Text that is not a list changes nothing.
    apply_compatibility_text(&mut plugins, "{ broken");
    assert_eq!(plugins[0].replaces.len(), 1);
}

fn named(name: &str) -> PluginInfo {
    PluginInfo { name: name.into(), ..plugin("ABCDEF019182FAEB49746D78426E6477") }
}

#[test]
fn an_ara_factory_pairs_with_the_audio_class_of_its_name() {
    // Two audio classes, one ARA factory named after the second (ARAVST3.h's pairing).
    let mut plugins = [named("Tune"), named("Tune ARA")];
    pair_ara(&mut plugins, &["Tune ARA".into()]);
    assert_eq!(plugins.map(|p| p.ara), [false, true]);
    // One of each pair whatever the names; none makes nothing ARA.
    let mut one = [named("Tune")];
    pair_ara(&mut one, &["Tune (ARA)".into()]);
    assert!(one[0].ara);
    let mut none = [named("Tune")];
    pair_ara(&mut none, &[]);
    assert!(!none[0].ara);
    // Two factories, neither named after the class: not guessed.
    let mut unpaired = [named("Tune"), named("Pitch")];
    pair_ara(&mut unpaired, &["A".into(), "B".into()]);
    assert_eq!(unpaired.map(|p| p.ara), [false, false]);
}

#[test]
fn a_component_edits_clips_only_beside_an_ara_factory_that_can_pair_with_it() {
    let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // A shell module of many plug-ins with no ARA factory: none of them, whatever their
    // components answer (#1673).
    let shell = names(&["Delay Stereo", "Delay Mono", "Compressor"]);
    assert!(!may_edit_clips("Delay Stereo", &shell, &[]));
    // A factory named after one class: that class only.
    let mixed = names(&["Tune", "Delay Stereo"]);
    assert!(may_edit_clips("Tune", &mixed, &names(&["Tune"])));
    assert!(!may_edit_clips("Delay Stereo", &mixed, &names(&["Tune"])));
    // An unmatched shell factory or a duplicate class name cannot identify a processor.
    assert!(!may_edit_clips("Tune", &names(&["Tune", "Tune"]), &names(&["Tune"])));
    assert!(!may_edit_clips("Delay Stereo", &mixed, &names(&["Tune (ARA)"])));
    // One class and one factory pair whatever their names, as the scan pairs them.
    assert!(may_edit_clips("Tune", &names(&["Tune"]), &names(&["Tune ARA"])));
}

#[test]
fn the_catalog_keeps_ara_and_reads_older_vst3_entries_again() {
    let mut catalog = Catalog::new();
    let ara = PluginInfo { ara: true, ..plugin("ABCDEF019182FAEB49746D78426E6477") };
    catalog.insert(ara.path.clone(), vec![ara.clone()]);
    let text = catalog.to_json();
    assert!(text.contains("\"ara\":true"));
    let read = Catalog::from_json(&text);
    assert_eq!(read.plugins().next(), Some(&ara));
    assert!(read.entries().iter().all(|e| e.modified == catalog.entries()[0].modified));

    // A version 3 catalog: no flag, so ARA is false, and its VST3 file counts as changed so
    // the next scan reads it again; a CLAP file and a failure are kept as they were.
    let old = r#"{ "version": 3, "entries": [
            { "path": "/vst3/Thing.vst3", "modified": 7, "size": 9, "tried": 5,
              "plugins": [ { "id": "ABCDEF019182FAEB49746D78426E6477", "name": "Thing" } ] },
            { "path": "/clap/Thing.clap", "modified": 7, "size": 9, "tried": 5,
              "plugins": [ { "id": "com.example.thing", "name": "Thing" } ] },
            { "path": "/vst3/Broken.vst3", "modified": 7, "size": 9, "tried": 5, "failed": "it crashed" } ] }"#;
    let read = Catalog::from_json(old);
    let modified: Vec<u64> = read.entries().iter().map(|e| e.modified).collect();
    let paths: Vec<String> = read.entries().iter().map(|e| e.path.display().to_string()).collect();
    let at = |name: &str| paths.iter().position(|p| p.ends_with(name)).map(|i| modified[i]);
    assert_eq!((at("Thing.vst3"), at("Thing.clap"), at("Broken.vst3")), (Some(RESCAN), Some(7), Some(7)));
    assert!(read.plugins().all(|p| !p.ara));
    // An unknown version is still dropped.
    assert!(Catalog::from_json(r#"{ "version": 9, "entries": [] }"#).entries().is_empty());
}

/// A catalog from before version 7 is read, and its VST2 files that hold plug-ins count as
/// changed, so the next scan reads them again and learns which effects are mono (#1816); its VST3
/// and CLAP files, and a VST2 file that failed, are kept as they were.
#[test]
fn the_catalog_reads_older_vst2_entries_again_to_learn_their_channels() {
    let vst2 = if cfg!(target_os = "macos") {
        "vst"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    let old = |version: u64| {
        format!(
            r#"{{ "version": {version}, "entries": [
            {{ "path": "/vst2/Comp.{vst2}", "modified": 7, "size": 9, "tried": 5,
              "plugins": [ {{ "id": "35334155", "name": "Comp", "features": ["audio-effect"] }} ] }},
            {{ "path": "/vst2/Broken.{vst2}", "modified": 7, "size": 9, "tried": 5, "failed": "it crashed" }},
            {{ "path": "/vst3/Thing.vst3", "modified": 7, "size": 9, "tried": 5,
              "plugins": [ {{ "id": "ABCDEF019182FAEB49746D78426E6477", "name": "Thing" }} ] }},
            {{ "path": "/clap/Thing.clap", "modified": 7, "size": 9, "tried": 5,
              "plugins": [ {{ "id": "com.example.thing", "name": "Thing" }} ] }} ] }}"#
        )
    };
    for version in [4, 5, 6] {
        let read = Catalog::from_json(&old(version));
        let at = |name: &str| {
            read.entries().iter().find(|e| e.path.display().to_string().ends_with(name)).map(|e| e.modified)
        };
        assert_eq!(
            (at(&format!("Comp.{vst2}")), at(&format!("Broken.{vst2}")), at("Thing.vst3"), at("Thing.clap")),
            (Some(RESCAN), Some(7), Some(7), Some(7)),
            "version {version}"
        );
    }

    // A catalog saved now keeps a VST2 file's time and its channel word.
    let mono = PluginInfo {
        path: PathBuf::from(format!("/vst2/Comp(m).{vst2}")),
        id: "36334155".into(),
        name: "Comp".into(),
        features: vec!["audio-effect".into(), "mono".into()],
        ..plugin("36334155")
    };
    let mut catalog = Catalog::new();
    catalog.insert(mono.path.clone(), vec![mono.clone()]);
    let read = Catalog::from_json(&catalog.to_json());
    assert_eq!(read.plugins().next(), Some(&mono));
    assert_eq!(read.entries()[0].modified, catalog.entries()[0].modified);
}

#[test]
fn only_separate_builds_of_the_same_product_get_width_labels() {
    let mono = PluginInfo { features: vec!["Fx".into(), "Mono".into()], ..plugin("mono-id") };
    let stereo = PluginInfo { features: vec!["Fx".into(), "Stereo".into()], ..plugin("stereo-id") };
    let mut catalog = Catalog::new();
    catalog.insert(mono.path.clone(), vec![mono.clone()]);
    assert_eq!(catalog.shown_name(&mono), "Thing");
    assert_eq!(catalog.for_insert("thing"), Some(&mono));
    for other in [
        PluginInfo { vendor: "Other".into(), ..stereo.clone() },
        PluginInfo { path: "Thing.clap".into(), ..stereo.clone() },
        PluginInfo { features: vec!["instrument".into(), "stereo".into()], ..stereo.clone() },
        PluginInfo { name: "Other".into(), ..stereo.clone() },
    ] {
        catalog.insert(mono.path.clone(), vec![mono.clone(), other]);
        assert_eq!(catalog.for_insert("Thing"), Some(&mono));
        assert_eq!(catalog.shown_name(&mono), "Thing");
    }
    catalog.insert(mono.path.clone(), vec![mono.clone(), stereo.clone()]);
    assert_eq!(catalog.for_insert("THING"), Some(&stereo));
    assert_eq!(catalog.for_insert("Thing (Mono)"), Some(&mono));
    assert_eq!(catalog.for_insert("thing (stereo)"), Some(&stereo));
    assert_eq!(catalog.for_insert(&mono.id), Some(&mono));
    assert_eq!(catalog.for_insert(&mono.spec()), Some(&mono));
    assert_eq!(catalog.shown_name(&mono), "Thing (Mono)");
    assert_eq!(catalog.shown_name(&stereo), "Thing (Stereo)");
    let rows: Vec<_> = catalog.listed_plugins().map(|(p, name)| (p.name.as_str(), name)).collect();
    assert_eq!(rows, [("Thing", "Thing (Mono)".into()), ("Thing", "Thing (Stereo)".into())]);
    assert_eq!(catalog.without(|p| p.id == mono.id).shown_name(&stereo), "Thing");
}

#[test]
fn a_clap_effect_supporting_several_widths_is_neither_build() {
    for wider in ["stereo", "surround", "ambisonic"] {
        for words in [["mono", wider], [wider, "mono"], ["stereo", "surround"]] {
            let effect =
                PluginInfo { path: "Gain.clap".into(), features: words.map(String::from).to_vec(), ..plugin("Gain") };
            assert_eq!(effect.build_inputs(), None, "{words:?}");
        }
    }
}

#[test]
fn a_catalog_upgrade_rescans_even_files_timestamped_at_the_epoch() {
    let dir = std::env::temp_dir().join(format!("suhina-scan-epoch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let extension = if cfg!(target_os = "macos") {
        "vst"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    let file = dir.join(format!("Comp.{extension}"));
    std::fs::File::create(&file).unwrap().set_modified(UNIX_EPOCH).unwrap();
    let mut old = json!({ "version": 6, "entries": [
        {"path": file, "modified": 0, "size": 0, "plugins": [{"id":"35334155", "name":"Comp"}]}
    ]});
    for (version, unchanged) in [(6, 0), (7, 1)] {
        old["version"] = json!(version);
        let mut catalog = Catalog::from_json(&old.to_string());
        let report =
            catalog.scan_folders(&dir.join("no-host"), &[(dir.clone(), FolderFormat::Vst2)], Duration::from_secs(5));
        assert_eq!(report.unchanged, unchanged, "catalog version {version}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_older_catalog_reads_incompatible_vst3_entries_again() {
    let dir = std::env::temp_dir().join(format!("suhina-scan-incompatible-vst3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bundle = dir.join("Synth.vst3");
    let resources = bundle.join("Contents").join("Resources");
    std::fs::create_dir_all(&resources).unwrap();
    std::fs::write(
        resources.join("moduleinfo.json"),
        r#"{ "Classes": [ { "CID": "ABCDEF019182FAEB49746D78426E6477", "Category": "Audio Module Class",
            "Name": "Synth", "Vendor": "Maker", "Version": "1" } ] }"#,
    )
    .unwrap();
    let (modified, size) = stamp(&bundle).unwrap();
    let old = json!({
        "version": 5,
        "entries": [
            { "path": bundle.display().to_string(), "modified": modified, "size": size, "tried": 5,
              "incompatible": "built for x86_64 only; Suhina runs on arm64" },
            { "path": "/clap/Old.clap", "modified": 7, "size": 9, "tried": 5,
              "incompatible": "built for x86_64 only; Suhina runs on arm64" },
        ],
    });
    let mut catalog = Catalog::from_json(&old.to_string());
    assert_eq!(catalog.entries()[0].modified, RESCAN);
    assert_eq!(catalog.entries()[1].modified, 7, "a CLAP file's cached result is kept");
    let host = dir.join(format!("suhina-plugin-host{}", std::env::consts::EXE_SUFFIX));
    let report = catalog.scan_folders(&host, &[(dir.clone(), FolderFormat::Any)], Duration::from_secs(5));
    assert_eq!((report.read.as_slice(), report.unchanged), (std::slice::from_ref(&bundle), 0));
    assert_eq!(catalog.plugins().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Synth"]);
    assert_eq!(catalog.incompatible().count(), 0);
    assert_eq!(Catalog::from_json(&catalog.to_json()), catalog);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Inside the Flatpak, the computer's plug-in folders are read from under /run/host.
#[test]
fn the_flatpak_reads_the_computers_plug_in_folders_under_run_host() {
    let system: Vec<PathBuf> = LINUX_SYSTEM_FOLDERS.iter().map(PathBuf::from).collect();
    let host = under_flatpak_host(&system);
    assert_eq!(host.len(), system.len());
    assert_eq!(host[0], PathBuf::from("/run/host/usr/lib/clap"));
    assert_eq!(host[3], PathBuf::from("/run/host/usr/local/lib/vst3"));
    assert!(under_flatpak_host(&[PathBuf::from("relative/vst3")]).is_empty(), "only absolute folders move");
}

#[test]
fn old_shell_marks_are_cleared_until_the_next_scan() {
    let mut catalog = Catalog::new();
    let mut delay = plugin("ABCDEF019182FAEB49746D78426E6477");
    delay.ara = true;
    let mut bass = delay.clone();
    bass.id = "ABCDEF019182FAEB49746D78426E6478".into();
    catalog.insert(delay.path.clone(), vec![delay, bass]);
    let mut old: Value = serde_json::from_str(&catalog.to_json()).unwrap();
    old["version"] = json!(4);
    old["entries"][0]["modified"] = json!(123);
    let read = Catalog::from_json(&old.to_string());
    assert_eq!(read.plugins().count(), 2);
    assert!(read.plugins().all(|p| !p.ara));
    assert_eq!(read.entries()[0].modified, RESCAN);
}

#[test]
fn parallel_files_stay_visible_and_retries_count_once() {
    let progress = ScanProgress::default();
    let slow = Path::new("shell.vst3");
    let fast = Path::new("delay.clap");
    progress.begin(2);
    progress.started(slow, false);
    progress.started(fast, false);
    progress.finished(fast, false);
    assert_eq!(progress.snapshot().active, vec![slow.to_owned()]);
    assert_eq!(progress.snapshot().completed, 0);
    progress.finished(slow, true);
    progress.started(fast, true);
    assert_eq!(progress.snapshot().stage, ScanStage::Retrying);
    assert_eq!(progress.snapshot().completed, 1);
    progress.finished(fast, true);
    assert_eq!(progress.snapshot().completed, 2);
    assert!(progress.snapshot().active.is_empty());
}

/// A plug-in that prints its own text without a line break (Universal Audio's VST2 plug-ins
/// do) leaves the answer at the end of its line: it is still found there.
#[test]
fn the_answer_is_found_after_a_plug_ins_own_text() {
    let line = r#"ourSetProgram(0) when curProgram=-1 failed.SUHINA-SCAN {"file":"a.dll","plugins":[]}"#;
    assert_eq!(scan_answer_in(line), Some(r#"{"file":"a.dll","plugins":[]}"#));
    assert_eq!(scan_answer_in("SUHINA-SCAN {}"), Some("{}"));
    assert_eq!(scan_answer_in("just the plug-in talking"), None);
}

#[test]
fn progress_counts_failures_and_times_the_open_files() {
    let progress = ScanProgress::default();
    progress.begin(3);
    progress.unchanged(5);
    progress.started(Path::new("hang.dll"), true);
    let shown = progress.snapshot();
    assert_eq!((shown.unchanged, shown.active.len(), shown.active_secs.len()), (5, 1, 1));
    assert!(!shown.stopping);
    progress.finished(Path::new("hang.dll"), true);
    progress.failed();
    progress.stop();
    let shown = progress.snapshot();
    assert_eq!((shown.completed, shown.failed, shown.active_secs.len()), (1, 1, 0));
    assert!(shown.stopping);
}

/// A scan stopped before it read anything leaves the catalog as it was, even **Rescan all**,
/// which used to forget every file first.
#[test]
fn a_stopped_rescan_keeps_the_catalog() {
    let dir = std::env::temp_dir().join(format!("suhina-scan-stopped-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Delay.clap");
    std::fs::write(&file, b"not loaded").unwrap();
    let (modified, size) = stamp(&file).unwrap();
    let mut catalog = Catalog::new();
    let known = PluginInfo { path: file.clone(), ..plugin("4F6C6431") };
    catalog.entries.push(Entry {
        path: file.clone(),
        bundle: None,
        modified,
        size,
        scanned: Scanned::Plugins(vec![known]),
        tried: 1,
    });
    let before = catalog.clone();
    let progress = ScanProgress::default();
    progress.stop();
    let host = dir.join("no-such-host");
    let report = catalog.scan_folders_with_progress(
        &host,
        &[(dir.clone(), FolderFormat::Any)],
        Duration::from_secs(1),
        true,
        &progress,
    );
    assert!(report.read.is_empty() && report.removed.is_empty(), "{report:?}");
    assert_eq!(catalog, before);
    assert_eq!(progress.snapshot().total, 1, "the found file is recorded as not read");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Stop during the Audio Unit registry stage keeps the catalog's units and records no failure.
#[cfg(target_os = "macos")]
#[test]
fn a_stopped_registry_scan_keeps_its_audio_units_and_adds_no_failure() {
    let mut catalog = Catalog::new();
    let path = PathBuf::from("au:aufx/lpas/appl");
    catalog.insert(path.clone(), vec![PluginInfo { path, ..plugin("aufx/lpas/appl") }]);
    let before = catalog.clone();
    let progress = ScanProgress::default();
    progress.stop();
    let report = catalog.scan_audio_units_with_progress(Path::new("/no/such-host"), Duration::from_secs(1), &progress);
    assert!(report.failed.is_empty() && report.read.is_empty(), "{report:?}");
    assert_eq!(catalog, before);
}
