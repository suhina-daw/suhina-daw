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
    catalog.entries.push(Entry { path: file.clone(), modified, size, scanned: Scanned::Plugins(vec![read]), tried: 1 });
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
    assert_eq!(PluginFormat::parse("au"), None);
    let mut thing = plugin("x");
    assert_eq!((thing.plugin_format(), thing.format()), (PluginFormat::Vst3, "vst3"));
    thing.path = PathBuf::from("/clap/Thing.clap");
    assert_eq!(thing.plugin_format(), PluginFormat::Clap);
    thing.path = PathBuf::from("test:vst2");
    assert_eq!(thing.plugin_format(), PluginFormat::Vst2);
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
    // A factory named after none of the classes: any may, as the scan cannot tell.
    assert!(may_edit_clips("Delay Stereo", &mixed, &names(&["Tune (ARA)"])));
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
    assert_eq!((at("Thing.vst3"), at("Thing.clap"), at("Broken.vst3")), (Some(0), Some(7), Some(7)));
    assert!(read.plugins().all(|p| !p.ara));
    // An unknown version is still dropped.
    assert!(Catalog::from_json(r#"{ "version": 9, "entries": [] }"#).entries().is_empty());
}

/// A version 4 catalog is read, and its VST2 files that hold plug-ins count as changed, so the
/// next scan reads them again and learns which effects are mono (#1816); its VST3 and CLAP
/// files, and a VST2 file that failed, are kept as they were.
#[test]
fn the_catalog_reads_older_vst2_entries_again_to_learn_their_channels() {
    let vst2 = if cfg!(target_os = "macos") {
        "vst"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    let old = format!(
        r#"{{ "version": 4, "entries": [
            {{ "path": "/vst2/Comp.{vst2}", "modified": 7, "size": 9, "tried": 5,
              "plugins": [ {{ "id": "35334155", "name": "Comp", "features": ["audio-effect"] }} ] }},
            {{ "path": "/vst2/Broken.{vst2}", "modified": 7, "size": 9, "tried": 5, "failed": "it crashed" }},
            {{ "path": "/vst3/Thing.vst3", "modified": 7, "size": 9, "tried": 5,
              "plugins": [ {{ "id": "ABCDEF019182FAEB49746D78426E6477", "name": "Thing" }} ] }},
            {{ "path": "/clap/Thing.clap", "modified": 7, "size": 9, "tried": 5,
              "plugins": [ {{ "id": "com.example.thing", "name": "Thing" }} ] }} ] }}"#
    );
    let read = Catalog::from_json(&old);
    let at =
        |name: &str| read.entries().iter().find(|e| e.path.display().to_string().ends_with(name)).map(|e| e.modified);
    assert_eq!(
        (at(&format!("Comp.{vst2}")), at(&format!("Broken.{vst2}")), at("Thing.vst3"), at("Thing.clap")),
        (Some(0), Some(7), Some(7), Some(7))
    );

    // A version 5 catalog keeps a VST2 file's time and its channel word.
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

/// A list shows `(mono)` after the name of a plug-in whose features say so, whatever the
/// format's spelling; the reported name stays the plug-in's own (#1816).
#[test]
fn a_mono_plugin_is_shown_with_mono_after_its_name() {
    let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<String>>();
    assert_eq!(shown_name("Comp", &words(&["audio-effect", "mono"])), "Comp (mono)");
    assert_eq!(shown_name("Comp", &words(&["Fx", "Mono"])), "Comp (mono)", "a VST3 sub-category");
    assert_eq!(shown_name("Comp", &words(&["audio-effect", "stereo"])), "Comp");
    assert_eq!(shown_name("Synth", &words(&["instrument"])), "Synth");
    let mono = PluginInfo { name: "Comp".into(), features: words(&["audio-effect", "mono"]), ..plugin("36334155") };
    assert_eq!((mono.shown_name(), mono.name.as_str()), ("Comp (mono)".to_string(), "Comp"));
}
