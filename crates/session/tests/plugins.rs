// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `plugin.*` commands: where scans look, what they found, and how the commands sit next
//! to the project commands. Scanning itself runs the plug-in host, so it is tested with the
//! host in `crates/plugin-host/tests/scan.rs`.
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;

use serde_json::{Value, json};
use suhina_model::Project;
use suhina_plugins::library::Library;
use suhina_plugins::scan::{Catalog, PluginInfo};
use suhina_session::{ProjectId, Projects, Session, plugin_commands};

use crate::support::run;

/// Projects whose plug-in library lives in a fresh folder of its own.
fn projects(name: &str) -> (Projects, PathBuf) {
    let dir = std::env::temp_dir().join(format!("suhina-plugin-commands-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("plugins")).unwrap();
    let library = Library::new(Some(dir.join("settings")), dir.join("no-such-host"));
    (Projects::with_library(library), dir)
}

#[test]
fn folders_are_added_listed_removed_and_kept() {
    let (mut p, dir) = projects("folders");
    let folder = dir.join("plugins");
    let added = run(&mut p, "plugin.addFolder", json!({ "folder": folder })).unwrap();
    assert_eq!(added["added"], true);
    assert_eq!(added["folders"].as_array().unwrap().len(), 1);
    let again = run(&mut p, "plugin.addFolder", json!({ "folder": folder })).unwrap();
    assert_eq!(again["added"], false);
    let listed = run(&mut p, "plugin.folders", json!({})).unwrap();
    assert_eq!(listed["added"].as_array().unwrap().len(), 1);
    assert!(listed["standard"].is_array());

    // A new start reads the saved folders back.
    let mut later = Projects::with_library(Library::new(Some(dir.join("settings")), dir.join("no-such-host")));
    let listed = run(&mut later, "plugin.folders", json!({})).unwrap();
    assert_eq!(listed["added"].as_array().unwrap().len(), 1);

    // Each folder with its format and whether it is on; switching it off keeps it listed.
    let entry = |listed: &Value| {
        listed["folders"].as_array().unwrap().iter().find(|f| f["standard"] == false).cloned().unwrap()
    };
    assert_eq!((entry(&listed)["format"].clone(), entry(&listed)["enabled"].clone()), (json!("any"), json!(true)));
    let off = run(&mut later, "plugin.setFolderEnabled", json!({ "folder": folder, "enabled": false })).unwrap();
    assert_eq!(off["changed"], true);
    let listed = run(&mut later, "plugin.folders", json!({})).unwrap();
    assert_eq!(entry(&listed)["enabled"], false);
    // Added again for CLAP only, it keeps its place with the new format.
    let clap = run(&mut later, "plugin.addFolder", json!({ "folder": folder, "format": "clap" })).unwrap();
    assert_eq!(clap["added"], true);
    let listed = run(&mut later, "plugin.folders", json!({})).unwrap();
    assert_eq!(entry(&listed)["format"], "clap");

    let removed = run(&mut later, "plugin.removeFolder", json!({ "folder": folder })).unwrap();
    assert_eq!((removed["removed"].clone(), removed["folders"].clone()), (json!(true), json!([])));
    let not_there = run(&mut later, "plugin.removeFolder", json!({ "folder": folder })).unwrap();
    assert_eq!(not_there["removed"], false);
}

#[test]
fn bad_folders_and_parameters_are_errors() {
    let (mut p, dir) = projects("bad");
    let missing = run(&mut p, "plugin.addFolder", json!({ "folder": dir.join("nope") })).unwrap_err();
    assert!(missing.contains("not a folder"), "{missing}");
    assert!(run(&mut p, "plugin.addFolder", json!({})).is_err());
    assert!(run(&mut p, "plugin.addFolder", json!({ "folder": 5 })).is_err());
    assert!(run(&mut p, "plugin.scan", json!({ "all": "yes" })).is_err());
    assert!(run(&mut p, "plugin.list", json!({ "extra": 1 })).is_err());
    let folder = dir.join("plugins");
    // An unknown format is an error, and so is a folder operation on one that is not there.
    assert!(run(&mut p, "plugin.addFolder", json!({ "folder": folder, "format": "dll" })).is_err());
    assert!(run(&mut p, "plugin.setFolderEnabled", json!({ "folder": folder, "enabled": false })).is_err());
    assert!(run(&mut p, "plugin.setFolderEnabled", json!({ "folder": folder })).is_err());
    // The vst2 format is a folder like the others now (ADR 0022).
    let vst2 = run(&mut p, "plugin.addFolder", json!({ "folder": folder, "format": "vst2" })).unwrap();
    assert_eq!(vst2["added"], true);
    assert!(run(&mut p, "plugin.setEnabled", json!({ "plugin": "nothing", "enabled": false })).is_err());
    assert!(run(&mut p, "plugin.scanFile", json!({ "file": "" })).is_err());
}

#[test]
fn audio_unit_folders_follow_the_platform() {
    let (mut p, dir) = projects("au");
    let folder = dir.join("plugins");
    let added = run(&mut p, "plugin.addFolder", json!({ "folder": folder, "format": "au" }));
    if cfg!(target_os = "macos") {
        assert_eq!(added.unwrap()["added"], true);
    } else {
        let error = added.unwrap_err();
        assert!(error.contains("macOS only"), "{error}");
    }
}

#[test]
fn nothing_scanned_lists_nothing_and_a_missing_host_is_an_error() {
    let (mut p, _) = projects("empty");
    assert_eq!(
        run(&mut p, "plugin.list", json!({})).unwrap(),
        json!({ "plugins": [], "failed": [], "incompatible": [] })
    );
    let error = run(&mut p, "plugin.scan", json!({})).unwrap_err();
    assert!(error.contains("plug-in host") && error.contains("missing"), "{error}");
}

#[test]
fn files_that_hold_no_plugins_are_listed_only_when_asked() {
    let dir = std::env::temp_dir().join(format!("suhina-plugin-commands-ignored-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("settings")).unwrap();
    let catalog = r#"{"version":3,"entries":[
        {"path":"/vst3/Empty.vst3","modified":1,"size":0,"tried":5,"plugins":[]},
        {"path":"/vst3/Broken.vst3","modified":1,"size":9,"tried":5,"failed":"the plug-in has no factory"}]}"#;
    std::fs::write(dir.join("settings").join("plugin-catalog.json"), catalog).unwrap();
    let mut p = Projects::with_library(Library::new(Some(dir.join("settings")), dir.join("no-such-host")));
    let file = |path: &str| std::path::Path::new(path).display().to_string();

    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    assert_eq!(
        listed["failed"],
        json!([{ "file": file("/vst3/Broken.vst3"), "reason": "the plug-in has no factory" }])
    );
    assert!(listed.get("ignored").is_none(), "{listed}");
    let all = run(&mut p, "plugin.list", json!({ "ignored": true })).unwrap();
    assert_eq!(all["ignored"], json!([{ "file": file("/vst3/Empty.vst3"), "reason": "the file holds no plug-ins" }]));
    assert_eq!(all["failed"], listed["failed"]);
    assert!(run(&mut p, "plugin.list", json!({ "ignored": "yes" })).is_err());
}

#[test]
fn plugins_are_switched_off_and_on_and_files_for_another_processor_are_listed() {
    let dir = std::env::temp_dir().join(format!("suhina-plugin-commands-enabled-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("settings")).unwrap();
    let catalog = r#"{"version":3,"entries":[
        {"path":"/clap/Echo.clap","modified":1,"size":9,"tried":5,"plugins":[
            {"id":"com.example.echo","name":"Echo","vendor":"Example","version":"1","features":["audio-effect"]}]},
        {"path":"/vst3/Old.vst3","modified":1,"size":9,"tried":5,"incompatible":"built for x86_64 only; Suhina runs on arm64"}]}"#;
    std::fs::write(dir.join("settings").join("plugin-catalog.json"), catalog).unwrap();
    let mut p = Projects::with_library(Library::new(Some(dir.join("settings")), dir.join("no-such-host")));

    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    assert_eq!(listed["plugins"][0]["enabled"], true);
    assert_eq!(listed["plugins"][0]["type"], "effect");
    assert_eq!(listed["incompatible"][0]["reason"], "built for x86_64 only; Suhina runs on arm64");
    assert_eq!(listed["failed"], json!([]), "built for another processor is not a failure");

    let off = run(&mut p, "plugin.setEnabled", json!({ "plugin": "Echo", "enabled": false })).unwrap();
    assert_eq!(off["enabled"], false);
    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    assert_eq!(listed["plugins"][0]["enabled"], false, "still listed, switched off");
    assert_eq!(p.plugin_env().catalog.plugins().count(), 0, "sessions do not see it");
    let spec = listed["plugins"][0]["file"].as_str().map(|f| format!("clap:{f}#com.example.echo")).unwrap();
    run(&mut p, "plugin.setEnabled", json!({ "plugin": spec, "enabled": true })).unwrap();
    assert_eq!(p.plugin_env().catalog.plugins().count(), 1);

    assert_eq!(listed["plugins"][0]["owned"], false, "not marked at first");
    let marked = run(&mut p, "plugin.setOwned", json!({ "plugin": "Echo", "owned": true })).unwrap();
    assert_eq!(marked["owned"], true);
    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    assert_eq!(listed["plugins"][0]["owned"], true, "listed as owned");
    assert_eq!(p.plugin_env().catalog.plugins().count(), 1, "a mark leaves it offered");
    assert!(run(&mut p, "plugin.setOwned", json!({ "plugin": "nothing", "owned": true })).is_err());
    run(&mut p, "plugin.setOwned", json!({ "plugin": "Echo", "owned": false })).unwrap();
    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    assert_eq!(listed["plugins"][0]["owned"], false, "the mark taken away");
}

#[test]
fn a_mark_names_the_product_so_every_format_of_it_is_owned() {
    let dir = std::env::temp_dir().join(format!("suhina-owned-formats-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("settings")).unwrap();
    let catalog = r#"{"version":3,"entries":[
        {"path":"/clap/Echo.clap","modified":1,"size":9,"tried":5,"plugins":[
            {"id":"com.example.echo","name":"Echo","vendor":"Example","version":"1","features":["audio-effect"]}]},
        {"path":"/vst3/Echo.vst3","modified":1,"size":9,"tried":5,"plugins":[
            {"id":"0123456789ABCDEF0123456789ABCDEF","name":"Echo","vendor":"Example","version":"1","features":["Fx"]}]},
        {"path":"/vst3/Hall.vst3","modified":1,"size":9,"tried":5,"plugins":[
            {"id":"FEDCBA9876543210FEDCBA9876543210","name":"Hall","vendor":"Example","version":"1","features":["Fx"]}]}]}"#;
    std::fs::write(dir.join("settings").join("plugin-catalog.json"), catalog).unwrap();
    let mut p = Projects::with_library(Library::new(Some(dir.join("settings")), dir.join("no-such-host")));
    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    let clap = listed["plugins"].as_array().unwrap().iter().find(|e| e["format"] == "clap").unwrap();
    let spec = format!("clap:{}#com.example.echo", clap["file"].as_str().unwrap());
    run(&mut p, "plugin.setOwned", json!({ "plugin": spec, "owned": true })).unwrap();
    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    let owned: Vec<(&str, bool)> = listed["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["name"].as_str().unwrap(), e["owned"].as_bool().unwrap()))
        .collect();
    assert_eq!(owned.iter().filter(|(n, o)| *n == "Echo" && *o).count(), 2, "both formats of Echo: {owned:?}");
    assert!(owned.iter().any(|(n, o)| *n == "Hall" && !*o), "another plug-in stays unmarked");
    // Several at once, one save: the list form.
    let both = run(&mut p, "plugin.setEnabled", json!({ "plugins": ["Hall", spec], "enabled": false })).unwrap();
    assert_eq!(both["plugins"].as_array().map(Vec::len), Some(2));
    assert!(run(&mut p, "plugin.setEnabled", json!({ "plugins": ["Hall", "nothing"], "enabled": true })).is_err());
    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    let off = listed["plugins"].as_array().unwrap().iter().filter(|e| e["enabled"] == false).count();
    assert_eq!(off, 2, "a list with an unknown plug-in changed nothing");
    assert!(run(&mut p, "plugin.setEnabled", json!({ "enabled": true })).is_err(), "neither plugin nor plugins");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plugin_commands_belong_to_suhina_not_to_a_project() {
    assert!(
        plugin_commands()
            .iter()
            .all(|c| c.id.starts_with("plugin.") && c.kind.target == suhina_session::Target::Plugins)
    );
    let (mut p, _) = projects("kinds");
    let all = run(&mut p, "command.list", json!({})).unwrap();
    let kinds: Vec<(&str, &str)> = all
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| Some((c["id"].as_str()?, c["target"].as_str()?)))
        .filter(|(id, _)| id.starts_with("plugin."))
        .collect();
    assert_eq!(kinds.len(), plugin_commands().len());
    assert!(kinds.iter().all(|(_, kind)| *kind == "plugins"));

    // They run without any open project, and refuse a target project.
    assert!(p.is_empty());
    assert!(run(&mut p, "plugin.folders", json!({})).is_ok());
    let id: ProjectId = p.add(Session::new(Project::default()), None).unwrap();
    let error = p.execute_in(Some(id), "plugin.folders", &json!({})).unwrap_err().message().to_owned();
    assert!(error.contains("not run on one project"), "{error}");
}

#[test]
fn a_projects_plugins_are_matched_to_the_installed_ones() {
    use suhina_model::{Channel, ChannelId, Device, DeviceKind};
    let (_, dir) = projects("check");
    // An installed VST3 plug-in that says it replaces the VST2 plug-in `Gain`.
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    let catalog = json!({ "version": 2, "entries": [{ "path": "/vst3/Gain.vst3", "modified": 1, "size": 1, "plugins": [{
        "id": "4C6F6F707765726B5465737447616931", "name": "Gain 3", "vendor": "Suhina", "version": "3",
        "features": ["Fx"], "replaces": ["5653544761696E6761696E0000000000"],
    }]}]});
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_string()).unwrap();
    let mut p = Projects::with_library(Library::new(Some(settings), dir.join("no-such-host")));

    let device = |name: &str, kind: DeviceKind| Device { state: Some(vec![1, 2, 3].into()), ..Device::new(name, kind) };
    let mut project = Project::default();
    project.channels.push(Channel {
        devices: vec![
            device("Gain_x64", DeviceKind::Vst2 { id: 0x4761_696E, inputs: None }),
            device("Gain 2", DeviceKind::Vst3 { id: "00000000000000000000000000000001".into() }),
            device("Missing", DeviceKind::Vst2 { id: 7, inputs: None }),
            device("Utility", DeviceKind::Builtin("utility".into())),
        ],
        ..Channel::new(ChannelId(1), "Lead")
    });
    assert!(run(&mut p, "plugin.check", json!({})).unwrap_err().contains("no project"));
    let id = p.add(Session::new(project), None).unwrap();

    let checked = run(&mut p, "plugin.check", json!({ "project": id.0 })).unwrap();
    assert_eq!((checked["plugins"].clone(), checked["missing"].clone()), (json!(3), json!(1)));
    let devices = checked["devices"].as_array().unwrap();
    assert_eq!(devices[0]["format"], "vst2");
    assert_eq!(devices[0]["id"], "4761696E");
    assert_eq!(devices[0]["found"]["how"], "declared");
    assert_eq!(devices[0]["found"]["keeps_state"], true);
    assert_eq!(devices[1]["found"]["how"], "newer-version");
    assert_eq!(devices[1]["found"]["keeps_state"], false);
    assert_eq!(devices[1]["found"]["name"], "Gain 3");
    assert!(devices[2].get("found").is_none());
    assert_eq!(run(&mut p, "plugin.check", json!({})).unwrap(), checked);
    assert!(run(&mut p, "plugin.check", json!({ "project": 99 })).is_err());

    // Switched off, the plug-in is missing to the project, as sessions load it.
    run(&mut p, "plugin.setEnabled", json!({ "plugin": "Gain 3", "enabled": false })).unwrap();
    let off = run(&mut p, "plugin.check", json!({})).unwrap();
    assert_eq!((off["plugins"].clone(), off["missing"].clone()), (json!(3), json!(3)));
    run(&mut p, "plugin.setEnabled", json!({ "plugin": "Gain 3", "enabled": true })).unwrap();
    assert_eq!(run(&mut p, "plugin.check", json!({})).unwrap(), checked);
}

fn install_vst2_pair(dir: &std::path::Path) -> (Catalog, PluginInfo, PluginInfo) {
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    let extension = if cfg!(target_os = "macos") {
        "vst"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    let build = |width: &str| PluginInfo {
        path: dir.join(format!("Comp-{width}.{extension}")),
        id: "53685447".into(),
        name: "Comp".into(),
        vendor: "Maker".into(),
        version: "1".into(),
        features: vec!["audio-effect".into(), width.into()],
        replaces: Vec::new(),
        ara: false,
    };
    let (mono, stereo) = (build("mono"), build("stereo"));
    let mut catalog = Catalog::new();
    catalog.insert(mono.path.clone(), vec![mono.clone()]);
    catalog.insert(stereo.path.clone(), vec![stereo.clone()]);
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_json()).unwrap();
    (catalog, mono, stereo)
}

#[test]
fn vst2_presets_prefer_stereo_unless_mono_is_chosen() {
    use suhina_plugins::vst2;
    use suhina_session::device_plugin;

    let (mut projects, dir) = projects("vst2-preset-builds");
    let (catalog, mono, stereo) = install_vst2_pair(&dir);
    let header = vst2::Preset {
        kind: vst2::PROGRAM_BANK,
        id: 0x5368_5447,
        version: 1,
        programs: 1,
        current: 0,
        parameters: 1,
        little_endian: false,
    };
    let bank = vst2::bank(&header, &[0; 32]).unwrap();
    let fxp = dir.join("Comp.fxp");
    let fxb = dir.join("Comp.fxb");
    // The single program starts after the VST2 bank header.
    std::fs::write(&fxp, &bank[156..]).unwrap();
    std::fs::write(&fxb, bank).unwrap();
    let check = |projects: &mut Projects, expected: &PluginInfo| {
        let list = run(projects, "plugin.list", json!({})).unwrap();
        assert_eq!(list["plugins"][0]["presets"][0]["plugin"], expected.spec());
        let mut session = Session::new(suhina_test_support::ProjectBuilder::new().audio_track(1, "Vox").build());
        session.rack_mut().set_env(projects.plugin_env());
        for file in [&fxp, &fxb] {
            run(&mut session, "device.add", json!({"track": 1, "preset": file})).unwrap();
            let added = session.project().channels[0].devices.last().unwrap();
            assert_eq!(device_plugin(&catalog, added).unwrap().0.plugin, expected);
        }
    };
    check(&mut projects, &stereo);
    let kind = "vst2:53685447";
    run(&mut projects, "plugin.setPresetPlugin", json!({"type": kind, "plugin": mono.spec()})).unwrap();
    check(&mut projects, &mono);
    run(&mut projects, "plugin.setPresetPlugin", json!({"type": kind})).unwrap();
    check(&mut projects, &stereo);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_vst2_choice_survives_a_rescan_and_a_missing_build_keeps_its_state() {
    use suhina_session::device_plugin;

    let (mut projects, dir) = projects("vst2-builds");
    let (mut catalog, mono, stereo) = install_vst2_pair(&dir);
    let list = run(&mut projects, "plugin.list", json!({})).unwrap();
    let rows = list["plugins"].as_array().unwrap();
    for (plugin, label) in [(&mono, "Comp (Mono)"), (&stereo, "Comp (Stereo)")] {
        let row = rows.iter().find(|row| row["spec"] == plugin.spec()).unwrap();
        assert_eq!(row["name"], "Comp");
        assert_eq!(row["shown_name"], label);
    }

    let mut session = Session::new(suhina_test_support::ProjectBuilder::new().audio_track(1, "Vox").build());
    session.rack_mut().set_env(projects.plugin_env());
    for query in [mono.spec(), stereo.spec(), "comp".into()] {
        run(&mut session, "device.addPlugin", json!({ "plugin": query, "track": 1 })).unwrap();
    }
    let mut project = session.project().clone();
    project.channels[0].devices[0].state = Some(vec![1, 2, 3].into());
    let saved = suhina_project_file::to_json(&project);
    let reopened = suhina_project_file::from_json(&saved).unwrap();
    let devices = &reopened.channels[0].devices;
    assert_eq!(devices.len(), 3);
    for _ in 0..2 {
        for (device, expected) in devices.iter().zip([&mono, &stereo, &stereo]) {
            assert_eq!(device.name, "Comp");
            assert_eq!(device_plugin(&catalog, device).unwrap().0.plugin, expected);
        }
        // Reinstalling mono puts it after stereo in catalog order.
        catalog.insert(mono.path.clone(), vec![mono.clone()]);
    }

    run(&mut projects, "plugin.setEnabled", json!({"plugin": mono.spec(), "enabled": false})).unwrap();
    let env = projects.plugin_env();
    assert!(device_plugin(&env.catalog, &devices[0]).is_none());
    assert_eq!(device_plugin(&env.catalog, &devices[1]).unwrap().0.plugin, &stereo);
    let mut mono_only = reopened.clone();
    mono_only.channels[0].devices.truncate(1);
    let render = suhina_session::start_offline(&mono_only, session.audio(), &env, 48_000);
    assert_eq!(render.notices, ["not installed, passed through: Comp (Mono)"]);
    projects.add(Session::new(reopened), None).unwrap();
    let report = run(&mut projects, "plugin.check", json!({})).unwrap();
    assert_eq!(report["missing"], 1);
    assert_eq!(report["devices"][0]["inputs"], 1);
    assert_eq!(report["devices"][0]["has_state"], true);
    assert_eq!(report["devices"][1]["found"]["plugin"], stereo.spec());
    let restored = device_plugin(&catalog, &mono_only.channels[0].devices[0]).unwrap();
    assert_eq!(restored.1.unwrap().data, [1, 2, 3]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn hosting_is_chosen_per_plug_in_and_reaches_the_sessions() {
    let (_, dir) = projects("hosting");
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    let mut catalog = Catalog::new();
    let verb = PluginInfo {
        path: PathBuf::from("Verb.vst3"),
        id: "ABCDEF0123456789ABCDEF0123456789".into(),
        name: "Verb".into(),
        vendor: "Vendor".into(),
        version: "1".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: false,
    };
    catalog.insert(verb.path.clone(), vec![verb.clone()]);
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_json()).unwrap();
    let mut p = Projects::with_library(Library::new(Some(settings.clone()), dir.join("no-such-host")));
    // By default every instance of a plug-in file shares a process.
    let group = |p: &mut Projects| (p.plugin_env().group)(&verb);
    assert_eq!(group(&mut p), Some("file:Verb.vst3".into()));
    assert_eq!(run(&mut p, "plugin.list", json!({})).unwrap()["plugins"][0]["hosting"], "binary");
    let set = run(&mut p, "plugin.setHosting", json!({ "plugin": "Verb", "hosting": "instance" })).unwrap();
    assert_eq!(set, json!({ "plugin": "Verb", "hosting": "instance" }));
    assert_eq!(group(&mut p), None, "a process of its own from its next start");
    run(&mut p, "plugin.setHosting", json!({ "plugin": "Verb", "hosting": "vendor" })).unwrap();
    assert_eq!(group(&mut p), Some("vendor:Vendor".into()));
    // Kept for the next start.
    let mut later = Projects::with_library(Library::new(Some(settings), dir.join("no-such-host")));
    assert_eq!(run(&mut later, "plugin.list", json!({})).unwrap()["plugins"][0]["hosting"], "vendor");
    assert!(run(&mut p, "plugin.setHosting", json!({ "plugin": "Verb", "hosting": "shared" })).is_err());
    assert!(run(&mut p, "plugin.setHosting", json!({ "plugin": "Nothing", "hosting": "binary" })).is_err());
}

#[test]
fn an_ara_plug_in_is_listed_as_such_and_never_hosted_alone() {
    let (_, dir) = projects("ara-hosting");
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    let tune = PluginInfo {
        path: PathBuf::from("Tune.vst3"),
        id: "ABCDEF0123456789ABCDEF0123456780".into(),
        name: "Tune".into(),
        vendor: "Vendor".into(),
        version: "1".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: true,
    };
    let mut catalog = Catalog::new();
    catalog.insert(tune.path.clone(), vec![tune.clone()]);
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_json()).unwrap();
    let mut p = Projects::with_library(Library::new(Some(settings), dir.join("no-such-host")));
    assert_eq!(run(&mut p, "plugin.list", json!({})).unwrap()["plugins"][0]["ara"], true);
    let refused = run(&mut p, "plugin.setHosting", json!({ "plugin": "Tune", "hosting": "instance" })).unwrap_err();
    assert!(refused.contains("ARA"), "{refused}");
    assert_eq!(run(&mut p, "plugin.list", json!({})).unwrap()["plugins"][0]["hosting"], "binary");
    // The other choices stay open.
    run(&mut p, "plugin.setHosting", json!({ "plugin": "Tune", "hosting": "vendor" })).unwrap();
    assert_eq!((p.plugin_env().group)(&tune), Some("vendor:Vendor".into()));
    run(&mut p, "plugin.setAraEnabled", json!({"plugin": tune.spec(), "enabled": false})).unwrap();
    let mut p = Projects::with_library(Library::new(Some(dir.join("settings")), dir.join("no-such-host")));
    let row = &run(&mut p, "plugin.list", json!({})).unwrap()["plugins"][0];
    assert_eq!(row["enabled"], true);
    assert_eq!(row["ara"], false);
    assert_eq!(row["ara_disabled"], true);
    assert!(!p.plugin_env().catalog.find("Tune").unwrap().ara);
    let mut session = Session::new(Project::default());
    session.rack_mut().set_env(p.plugin_env());
    assert!(session.ara_plugins().is_empty());
    assert!(!p.library_mut().mark_ara(&tune.spec()).unwrap());
    run(&mut p, "plugin.setAraEnabled", json!({"plugin": tune.spec(), "enabled": true})).unwrap();
    assert!(p.plugin_env().catalog.find("Tune").unwrap().ara);
    session.rack_mut().set_env(p.plugin_env());
    assert_eq!(session.ara_plugins(), [("Tune".to_owned(), tune.spec())]);
}

#[test]
fn a_search_finds_an_installed_plug_in_by_any_part_of_its_name_or_its_file() {
    use suhina_session::{Category, search_items};
    let (_, dir) = projects("search");
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    // A VST2 instrument whose file and reported name differ, and an effect in another format.
    // A VST2 plug-in's file: a `.vst` bundle on macOS, a library elsewhere.
    let extension = if cfg!(target_os = "macos") {
        "vst"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    let keys = PluginInfo {
        path: PathBuf::from(format!("Plugins/Grand Keys/GrandKeys x64.{extension}")),
        id: "34465450".into(),
        name: "GK Piano".into(),
        vendor: "Keymaker".into(),
        version: "1".into(),
        features: vec!["instrument".into()],
        replaces: Vec::new(),
        ara: false,
    };
    let verb = PluginInfo {
        path: PathBuf::from("Grand Verb.vst3"),
        id: "ABCDEF0123456789ABCDEF0123456781".into(),
        name: "Grand Verb".into(),
        vendor: "Vendor".into(),
        version: "1".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: false,
    };
    let mut catalog = Catalog::new();
    catalog.insert(keys.path.clone(), vec![keys]);
    catalog.insert(verb.path.clone(), vec![verb]);
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_json()).unwrap();
    let mut p = Projects::with_library(Library::new(Some(settings), dir.join("no-such-host")));
    let names = |p: &mut Projects, text: &str, category: Category| -> Vec<String> {
        let found = search_items(p, text, category, None, &[], 0).unwrap();
        found.into_iter().filter(|f| f.plugin).map(|f| f.name).collect()
    };
    // By its own name, any part of it, with or without its spaces.
    for text in ["GK Piano", "gk", "piano", "gkpiano", "GKPIA"] {
        assert_eq!(names(&mut p, text, Category::All), ["GK Piano"], "{text:?}");
    }
    // By its file's name, with or without the spaces, and in every category that lists it.
    for text in ["grandkeys", "Grand Keys", "keys x64", "GrandKeys x64"] {
        assert_eq!(names(&mut p, text, Category::All), ["GK Piano"], "{text:?}");
        assert_eq!(names(&mut p, text, Category::Instruments), ["GK Piano"], "{text:?}");
        assert_eq!(names(&mut p, text, Category::Plugins), ["GK Piano"], "{text:?}");
        assert!(names(&mut p, text, Category::Effects).is_empty(), "{text:?}");
    }
    // By its vendor and its format.
    assert_eq!(names(&mut p, "keymaker", Category::All), ["GK Piano"]);
    assert_eq!(names(&mut p, "vst2", Category::All), ["GK Piano"]);
    // A word in both finds both; one in neither finds neither.
    assert_eq!(names(&mut p, "grand", Category::All), ["Grand Verb", "GK Piano"]);
    assert!(names(&mut p, "organ", Category::All).is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn an_audio_unit_lists_its_bundle_and_spec() {
    let dir = std::env::temp_dir().join(format!("suhina-plugin-commands-au-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("settings")).unwrap();
    let catalog = r#"{"version":3,"entries":[
        {"path":"au:aufx/lpas/appl","modified":0,"size":0,"tried":0,
         "bundle":"/System/Library/Components/CoreAudio.component",
         "plugins":[{"id":"aufx/lpas/appl","name":"AULowpass","vendor":"Apple","version":"1.0",
                     "features":["audio-effect"],"replaces":[]}]},
        {"path":"au:aumu/old1/Old1","modified":0,"size":0,"tried":0,
         "bundle":"/Library/Audio/Plug-Ins/Components/Old.component",
         "incompatible":"Old is built for x86_64; this Mac runs arm64"}]}"#;
    std::fs::write(dir.join("settings").join("plugin-catalog.json"), catalog).unwrap();
    let mut p = Projects::with_library(Library::new(Some(dir.join("settings")), dir.join("no-such-host")));
    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    // Another test may have added its own entries to a shared list; find this one by its spec.
    let unit = listed["plugins"]
        .as_array()
        .and_then(|plugins| plugins.iter().find(|p| p["spec"] == "au:aufx/lpas/appl"))
        .expect("the Audio Unit is listed");
    assert_eq!(unit["file"], "/System/Library/Components/CoreAudio.component");
    let old = listed["incompatible"]
        .as_array()
        .and_then(|plugins| plugins.iter().find(|p| p["file"] == "au:aumu/old1/Old1"))
        .expect("the incompatible Audio Unit is listed");
    assert_eq!(old["bundle"], "/Library/Audio/Plug-Ins/Components/Old.component");
    assert_eq!(
        run(&mut p, "plugin.setEnabled", json!({ "plugin": unit["spec"], "enabled": false })).unwrap()["enabled"],
        false
    );
}

#[test]
fn ara_plugin_labels_keep_same_name_editors_apart() {
    let (_, dir) = projects("ara-labels");
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    let first = PluginInfo {
        path: PathBuf::from("Echo A.vst3"),
        id: "00112233445566778899AABBCCDDEEFF".into(),
        name: "Echo".into(),
        vendor: "Vendor A".into(),
        version: "1".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: true,
    };
    let second = PluginInfo {
        path: PathBuf::from("Echo B.clap"),
        id: "com.vendor.echo-b".into(),
        name: "Echo".into(),
        vendor: "Vendor B".into(),
        version: "1".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: true,
    };
    let mut catalog = Catalog::new();
    catalog.insert(first.path.clone(), vec![first.clone()]);
    catalog.insert(second.path.clone(), vec![second.clone()]);
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_json()).unwrap();
    let mut p = Projects::with_library(Library::new(Some(settings), dir.join("no-such-host")));
    let mut session = Session::new(Project::default());
    session.rack_mut().set_env(p.plugin_env());
    let labels = session.ara_plugins();
    assert_eq!(labels.len(), 2);
    assert!(labels.contains(&("Echo (VST3 · Vendor A)".to_owned(), first.spec())), "{labels:?}");
    assert!(labels.contains(&("Echo (CLAP · Vendor B)".to_owned(), second.spec())), "{labels:?}");
}

/// Two entries with the same name, format, vendor and file basename still get different menu
/// labels: the spec is the final discriminator.
#[test]
fn ara_plugin_labels_resolve_identical_names_and_files() {
    let (_, dir) = projects("ara-label-collision");
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    let entry = |folder: &str, id: &str| PluginInfo {
        path: PathBuf::from(folder).join("Echo.vst3"),
        id: id.into(),
        name: "Echo".into(),
        vendor: "Vendor".into(),
        version: "1".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: true,
    };
    let first = entry("one", "10112233445566778899AABBCCDDEEFF");
    let second = entry("two", "20112233445566778899AABBCCDDEEFF");
    let mut catalog = Catalog::new();
    catalog.insert(first.path.clone(), vec![first.clone()]);
    catalog.insert(second.path.clone(), vec![second.clone()]);
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_json()).unwrap();
    let mut p = Projects::with_library(Library::new(Some(settings), dir.join("no-such-host")));
    let mut session = Session::new(Project::default());
    session.rack_mut().set_env(p.plugin_env());
    let labels = session.ara_plugins();
    assert_eq!(labels.len(), 2);
    assert_ne!(labels[0].0, labels[1].0, "the labels stay distinct: {labels:?}");
    assert_eq!(labels[0].1, first.spec());
    assert_eq!(labels[1].1, second.spec());
}

#[test]
fn disabling_one_shell_editor_keeps_its_insert_and_the_other_editor() {
    let (mut p, dir) = projects("ara-shell");
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    let editor = PluginInfo {
        path: "Shell.vst3".into(),
        id: "00112233445566778899AABBCCDDEEFF".into(),
        name: "Melodyne".into(),
        vendor: "Vendor".into(),
        version: "1".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: true,
    };
    let other = PluginInfo { name: "Pitch".into(), id: "FFEEDDCCBBAA99887766554433221100".into(), ..editor.clone() };
    let mut catalog = Catalog::new();
    catalog.insert(editor.path.clone(), vec![editor.clone(), other.clone()]);
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_json()).unwrap();
    let mut s = Session::new(suhina_test_support::ProjectBuilder::new().audio_track(1, "Vox").build());
    s.rack_mut().set_env(p.plugin_env());
    assert_eq!(s.ara_plugin(), Some((editor.name.clone(), editor.spec())));
    run(&mut p, "plugin.setAraEnabled", json!({"plugin": editor.spec(), "enabled": false})).unwrap();
    s.rack_mut().set_env(p.plugin_env());
    assert_eq!(s.ara_plugins(), [(other.name.clone(), other.spec())]);
    let insert = run(&mut s, "device.addPlugin", json!({"plugin": editor.spec(), "track": 1})).unwrap();
    assert_eq!(insert["clip_host"], false);
    let on = json!({"track": 1, "device": 0, "on": true});
    let error = run(&mut s, "device.setAra", on).unwrap_err();
    assert!(error.contains("ARA"), "{error}");
    run(&mut p, "plugin.setAraEnabled", json!({"plugin": other.spec(), "enabled": false})).unwrap();
    s.rack_mut().set_env(p.plugin_env());
    assert!(s.ara_plugins().is_empty(), "the Melodyne fallback also respects the switch");
}

/// `plugin.setPresetPlugin` chooses among the plug-ins that open a type of preset, `plugin.list`
/// says which one does, and a preset file added to a track follows it.
#[test]
fn the_plug_in_a_preset_opens_in_is_chosen_and_a_vst3_is_the_default() {
    let (_, dir) = projects("preset-plugin");
    let file = if cfg!(target_os = "macos") {
        "/p/Synth.vst"
    } else if cfg!(windows) {
        "/p/Synth.dll"
    } else {
        "/p/Synth.so"
    };
    let info = |path: &str, id: &str| PluginInfo {
        path: PathBuf::from(path),
        id: id.into(),
        name: "Synth".into(),
        vendor: "Maker".into(),
        version: "1".into(),
        features: vec!["instrument".into()],
        replaces: Vec::new(),
        ara: false,
    };
    // The VST3's class id is derived from the VST2 plug-in's id, `syl1`.
    let (vst2, vst3) = (info(file, "73796C31"), info("/p/Synth.vst3", "56535473796C3173796E746800000000"));
    let mut catalog = Catalog::new();
    for plugin in [&vst2, &vst3] {
        catalog.insert(plugin.path.clone(), vec![plugin.clone()]);
    }
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_json()).unwrap();
    let mut p = Projects::with_library(Library::new(Some(settings), dir.join("no-such-host")));

    let opens_in = |p: &mut Projects| {
        let listed = run(p, "plugin.list", json!({})).unwrap();
        let rows: Vec<Value> = listed["plugins"].as_array().unwrap().iter().map(|p| p["presets"][0].clone()).collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], rows[1], "both plug-ins show the same choice");
        assert_eq!(rows[0]["choices"], json!([vst3.spec(), vst2.spec()]));
        assert_eq!(rows[0]["type"], "vst2:73796C31");
        rows[0]["plugin"].clone()
    };
    assert_eq!(opens_in(&mut p), json!(vst3.spec()), "the VST3 by default");
    let kind = suhina_plugins::preset_file::PresetType::Vst2(0x7379_6C31);
    // A missing choice falls back to the default on both rows.
    p.library_mut().set_preset_plugin(kind, Some("missing")).unwrap();
    assert_eq!(opens_in(&mut p), json!(vst3.spec()));
    let choose = |p: &mut Projects, params: Value| run(p, "plugin.setPresetPlugin", params);
    choose(&mut p, json!({ "type": "vst2:73796C31", "plugin": vst2.spec() })).unwrap();
    assert_eq!(opens_in(&mut p), json!(vst2.spec()));
    run(&mut p, "plugin.setEnabled", json!({"plugin": vst2.spec(), "enabled": false})).unwrap();
    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    assert!(listed["plugins"].as_array().unwrap().iter().all(|row| row["presets"] == json!([])));
    assert_eq!(p.library_mut().scan_summary().disabled, 1);
    run(&mut p, "plugin.setEnabled", json!({"plugin": vst2.spec(), "enabled": true})).unwrap();
    assert_eq!(opens_in(&mut p), json!(vst2.spec()));
    choose(&mut p, json!({ "type": "vst2:73796C31" })).unwrap();
    assert_eq!(opens_in(&mut p), json!(vst3.spec()), "without a plug-in the default again");
    for wrong in [
        json!({}),
        json!({ "type": 5 }),
        json!({ "type": "wav" }),
        json!({ "type": "vst2:73796C31", "plugin": "Other" }),
        json!({ "type": "vst2:00000001", "plugin": "Synth" }),
        json!({ "type": "vst2:73796C31", "plugin": "" }),
    ] {
        assert!(choose(&mut p, wrong.clone()).is_err(), "{wrong}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn listing_keeps_the_first_bundle_and_otherwise_each_plugins_own_path() {
    let (mut p, dir) = projects("bundle-paths");
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    let entry = |path, id| json!({"path": path, "modified": 1, "size": 1, "plugins": [{"id": id}]});
    let mut bundled = entry("p/a.clap", "a");
    bundled["bundle"] = json!("p/installed");
    let catalog = json!({"version": 7, "entries": [
        bundled, entry("p/./a.clap", "b"), entry("p/c.clap", "c"), entry("p/./c.clap", "d")
    ]});
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_string()).unwrap();
    let listed = run(&mut p, "plugin.list", json!({})).unwrap();
    let files: Vec<_> = listed["plugins"].as_array().unwrap().iter().map(|row| row["file"].as_str().unwrap()).collect();
    assert_eq!(files, ["p/installed", "p/installed", "p/c.clap", "p/./c.clap"]);
    std::fs::remove_dir_all(dir).unwrap();
}
