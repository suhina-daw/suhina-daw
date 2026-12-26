// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("suhina-library-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn the_old_settings_folder_is_copied_to_the_new_name_once() {
    let base = scratch("adopt");
    let (old, new) = (base.join("old"), base.join("deeper").join("new"));
    assert_eq!(adopt_old_folder(Some(old.clone()), Some(new.clone())), None, "no old folder: nothing to do");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("plugins.json"), "{}").unwrap();
    std::fs::create_dir_all(old.join("data")).unwrap();
    std::fs::write(old.join("data").join("app.ron"), "()").unwrap();
    assert_eq!(adopt_old_folder(Some(old.clone()), Some(new.clone())), None);
    assert_eq!(std::fs::read_to_string(new.join("plugins.json")).unwrap(), "{}");
    assert_eq!(std::fs::read_to_string(new.join("data").join("app.ron")).unwrap(), "()");
    assert!(old.join("plugins.json").exists(), "the old folder stays for builds from before the rename");
    assert!(!new.with_extension("partial").exists());
    // A new folder that already exists is never replaced.
    std::fs::write(old.join("plugins.json"), "changed").unwrap();
    assert_eq!(adopt_old_folder(Some(old.clone()), Some(new.clone())), None);
    assert_eq!(std::fs::read_to_string(new.join("plugins.json")).unwrap(), "{}");
    assert_eq!(adopt_old_folder(None, Some(new.clone())), None);
    // Settings are read from the old folder only while the new one is missing.
    assert_eq!(prefer_new(Some(new.clone()), Some(old.clone())), Some(new.clone()));
    let missing = base.join("missing");
    assert_eq!(prefer_new(Some(missing.clone()), Some(old.clone())), Some(old.clone()));
    assert_eq!(prefer_new(Some(missing.clone()), Some(base.join("gone"))), Some(missing));
    let _ = std::fs::remove_dir_all(&base);
}

/// The data folder the app and the CLI read: the one chosen for the run, else the one the default
/// folder's pointer names while it is there, else the default (#1531).
#[test]
fn the_data_folder_follows_the_run_then_the_pointer_then_the_default() {
    let base = std::path::absolute(scratch("data-folder")).unwrap();
    let (default, chosen, run) = (base.join("default"), base.join("chosen"), base.join("run"));
    std::fs::create_dir_all(&default).unwrap();
    std::fs::create_dir_all(&chosen).unwrap();
    assert_eq!(resolve_data_folder(None, Some(default.clone())), Some(default.clone()), "no pointer");
    std::fs::write(default.join(DATA_POINTER), format!("{}\n", chosen.display())).unwrap();
    assert_eq!(pointed_data_folder(&default), Some(chosen.clone()));
    assert_eq!(resolve_data_folder(None, Some(default.clone())), Some(chosen.clone()), "the pointer");
    assert_eq!(resolve_data_folder(Some(run.clone()), Some(default.clone())), Some(run), "the run's own");
    std::fs::write(default.join(DATA_POINTER), base.join("gone").display().to_string()).unwrap();
    assert_eq!(resolve_data_folder(None, Some(default.clone())), Some(default.clone()), "a folder that is gone");
    std::fs::write(default.join(DATA_POINTER), "relative/folder").unwrap();
    assert_eq!(resolve_data_folder(None, Some(default.clone())), Some(default), "a relative path");
    assert_eq!(resolve_data_folder(None, None), None);
    let _ = std::fs::remove_dir_all(&base);
}

fn info(path: &str, vendor: &str) -> PluginInfo {
    PluginInfo {
        path: PathBuf::from(path),
        id: "com.example.thing".into(),
        name: "Thing".into(),
        vendor: vendor.into(),
        version: String::new(),
        features: Vec::new(),
        replaces: Vec::new(),
        ara: false,
    }
}

#[test]
fn hosting_names_round_trip() {
    for hosting in [Hosting::Binary, Hosting::Instance, Hosting::Vendor] {
        assert_eq!(Hosting::parse(hosting.name()), Some(hosting));
    }
    assert_eq!(Hosting::parse("Binary"), None);
    assert_eq!(Hosting::parse(""), None);
    assert_eq!(Hosting::default(), Hosting::Binary);
}

#[test]
fn hosting_is_saved_and_read_back() {
    let folder = scratch("hosting");
    let mut library = Library::new(Some(folder.clone()), PathBuf::from("host"));
    assert_eq!(library.hosting("clap:a.clap#x"), Hosting::Binary);
    library.set_hosting("clap:a.clap#x", Hosting::Instance).unwrap();
    library.set_hosting("vst3:b.vst3#00", Hosting::Vendor).unwrap();
    library.set_hosting("vst3:c.vst3#11", Hosting::Vendor).unwrap();
    library.set_hosting("vst3:c.vst3#11", Hosting::Binary).unwrap();
    assert!(library.set_hosting("", Hosting::Vendor).is_err());

    let mut again = Library::new(Some(folder.clone()), PathBuf::from("host"));
    assert_eq!(again.hosting("clap:a.clap#x"), Hosting::Instance);
    assert_eq!(again.hosting("vst3:b.vst3#00"), Hosting::Vendor);
    assert_eq!(again.hosting("vst3:c.vst3#11"), Hosting::Binary);
    assert_eq!(again.hosting("unknown"), Hosting::Binary);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_malformed_hosting_file_is_ignored() {
    for text in [
        "",
        "not json",
        "[]",
        r#"{"a":5,"b":"nonsense","c":null,"":"vendor","d":"vendor"}"#,
        &format!("{{\"e\":\"{}\"}}", "x".repeat(2 << 20)),
    ] {
        let folder = scratch("malformed");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(HOSTING_FILE), text).unwrap();
        let mut library = Library::new(Some(folder.clone()), PathBuf::from("host"));
        for spec in ["a", "b", "c", "", "e"] {
            assert_eq!(library.hosting(spec), Hosting::Binary, "{spec} in {:.40}", text);
        }
        let expected = if text.contains("\"d\"") { Hosting::Vendor } else { Hosting::Binary };
        assert_eq!(library.hosting("d"), expected);
        let _ = std::fs::remove_dir_all(&folder);
    }
    let many: Map<String, Value> = (0..MAX_HOSTING + 10).map(|n| (format!("p{n}"), Value::from("vendor"))).collect();
    assert_eq!(parse_hosting(&Value::Object(many).to_string()).len(), MAX_HOSTING);
}

#[test]
fn folders_keep_their_format_and_whether_they_are_on() {
    let folder = scratch("folders");
    let (vst2, mixed, components) = (folder.join("VstPlugins"), folder.join("Mixed"), folder.join("Components"));
    std::fs::create_dir_all(&vst2).unwrap();
    std::fs::create_dir_all(&mixed).unwrap();
    std::fs::create_dir_all(&components).unwrap();
    let mut library = Library::new(Some(folder.join("settings")), PathBuf::from("host")).without_standard_folders();
    assert!(library.add_folder(&mixed).unwrap());
    assert!(library.add_folder_as(&vst2, FolderFormat::Vst2).unwrap());
    assert!(!library.add_folder_as(&vst2, FolderFormat::Vst2).unwrap(), "already there");
    assert!(library.add_folder_as(&components, FolderFormat::Au).unwrap());
    assert!(library.set_folder_enabled(&mixed, false).unwrap());
    assert!(!library.set_folder_enabled(&mixed, false).unwrap(), "already off");
    assert!(library.set_folder_enabled(&folder.join("elsewhere"), false).is_err());

    let mut again = Library::new(Some(folder.join("settings")), PathBuf::from("host")).without_standard_folders();
    let list = again.folder_list();
    let formats: Vec<(FolderFormat, bool)> = list.iter().map(|f| (f.format, f.enabled)).collect();
    assert_eq!(formats, [(FolderFormat::Any, false), (FolderFormat::Vst2, true), (FolderFormat::Au, true)]);
    assert_eq!(again.folders().len(), 2, "a folder switched off is not scanned");
    assert!(again.remove_folder(&mixed).unwrap());
    assert_eq!(again.folder_list().len(), 2);
    let _ = std::fs::remove_dir_all(&folder);
}

/// A leading `~` alone or before a separator is the home folder; `~name` and absolute paths stay.
#[test]
fn a_folder_typed_with_a_leading_tilde_expands_to_the_home_folder() {
    let home = PathBuf::from("/Users/me");
    let expand = |folder: &str, home: Option<&OsStr>| expand_home(Path::new(folder), home);
    let with_home = Some(home.as_os_str());
    assert_eq!(expand("~/Plug-ins/VST", with_home), PathBuf::from("/Users/me/Plug-ins/VST"));
    assert_eq!(expand("~", with_home), PathBuf::from("/Users/me"));
    assert_eq!(expand("~/", with_home), PathBuf::from("/Users/me"));
    assert_eq!(expand("~user/plug-ins", with_home), PathBuf::from("~user/plug-ins"), "another user's home stays");
    assert_eq!(expand("/plug-ins", with_home), PathBuf::from("/plug-ins"), "absolute stays");
    assert_eq!(expand("relative/plug-ins", with_home), PathBuf::from("relative/plug-ins"), "relative stays");
    assert_eq!(expand("~/Plug-ins", None), PathBuf::from("~/Plug-ins"), "no home folder, no expansion");
}

/// `HOME` first; where it is missing on Windows, the profile stands in. On other systems the
/// profile does not count.
#[test]
fn the_home_falls_back_to_the_windows_profile() {
    let home = Some(OsString::from("/Users/me"));
    let profile = Some(OsString::from(r"C:\Users\me"));
    assert_eq!(home_folder(home.clone(), profile.clone()), home, "HOME comes first");
    assert_eq!(
        home_folder(None, profile.clone()),
        if cfg!(windows) { profile.clone() } else { None },
        "where HOME is missing, Windows's profile stands in; elsewhere there is none"
    );
    assert_eq!(home_folder(None, None), None);
    assert_eq!(
        home_folder(Some(OsString::new()), profile.clone()),
        if cfg!(windows) { profile } else { None },
        "an empty HOME is a missing one"
    );
    assert_eq!(home_folder(None, Some(OsString::new())), None, "an empty profile too");
}

#[test]
fn the_earlier_folders_file_is_read() {
    let (added, off) = parse_folders(r#"["/plugins/a", 5, "/plugins/b"]"#);
    assert_eq!(
        added,
        [(PathBuf::from("/plugins/a"), FolderFormat::Any), (PathBuf::from("/plugins/b"), FolderFormat::Any)]
    );
    assert!(off.is_empty());
    let (added, off) =
        parse_folders(r#"{"added":[{"path":"/p","format":"clap"},{"path":"/q","format":"?"},{}],"off":["/p"]}"#);
    assert_eq!(added, [(PathBuf::from("/p"), FolderFormat::Clap), (PathBuf::from("/q"), FolderFormat::Any)]);
    assert_eq!(off, [PathBuf::from("/p")]);
    assert_eq!(parse_folders("junk"), (Vec::new(), Vec::new()));
    assert_eq!(standard_format(Path::new("C:/Program Files/Common Files/VST3")), FolderFormat::Vst3);
    assert_eq!(standard_format(Path::new("/home/me/.clap")), FolderFormat::Clap);
    // A VST2 plug-in is a plain library, which only its folder marks as one.
    assert_eq!(standard_format(Path::new("/Library/Audio/Plug-Ins/VST")), FolderFormat::Vst2);
    assert_eq!(
        standard_format(Path::new("/Library/Audio/Plug-Ins/Components")),
        FolderFormat::Au,
        "the AUv2 component folder"
    );
    assert_eq!(standard_format(Path::new("/home/me/.vst")), FolderFormat::Vst2);
    assert_eq!(standard_format(Path::new("C:/Program Files/Common Files/VST2")), FolderFormat::Vst2);
    assert_eq!(standard_format(Path::new("C:/Program Files/VSTPlugins")), FolderFormat::Vst2);
}

/// The Audio Unit registry is asked while standard folders are on and an AU folder is on (or
/// none is listed, so there is nothing to switch off).
#[test]
fn the_audio_unit_registry_follows_its_folders() {
    assert!(audio_units_on(true, true, true), "a listed AU folder is on");
    assert!(!audio_units_on(true, true, false), "every listed AU folder is off");
    assert!(audio_units_on(true, false, false), "no AU folder is listed, so nothing is off");
    assert!(!audio_units_on(false, false, false), "a library without standard folders asks nothing");
    assert!(!audio_units_on(false, true, true), "a standard folder's switch needs standard folders");
}

/// A `CLAP_PATH` folder named as a VST2 folder is named so; its CLAP plug-ins are still found.
#[test]
fn a_clap_path_folder_keeps_its_clap_files_whatever_its_name() {
    let folder = scratch("clap-path").join("shared");
    std::fs::create_dir_all(&folder).unwrap();
    let plugin = folder.join("Thing.clap");
    std::fs::write(&plugin, b"").unwrap();
    let format = folder_format(&folder, std::slice::from_ref(&folder));
    assert_eq!(format, FolderFormat::Any);
    assert_eq!(crate::scan::find_files_of(&[(folder.clone(), format)]), [plugin]);
    assert_eq!(folder_format(&folder, &[]), FolderFormat::Vst2, "the same name elsewhere is a VST2 folder");
}

#[test]
fn plugins_switched_off_are_kept_and_left_out_of_the_catalog_sessions_see() {
    let folder = scratch("disabled");
    let mut library = Library::new(Some(folder.clone()), PathBuf::from("host"));
    library.catalog.insert(PathBuf::from("/p/Thing.clap"), vec![info("/p/Thing.clap", "Maker")]);
    let spec = info("/p/Thing.clap", "Maker").spec();
    assert!(library.is_enabled(&spec));
    library.set_enabled(&spec, false).unwrap();
    assert_eq!(library.enabled_catalog().plugins().count(), 0);
    assert_eq!(library.catalog().plugins().count(), 1, "the catalog keeps it");
    let mut again = Library::new(Some(folder.clone()), PathBuf::from("host"));
    assert!(!again.is_enabled(&spec));
    again.set_enabled(&spec, true).unwrap();
    assert!(again.is_enabled(&spec));
    assert!(again.set_enabled("", false).is_err());
    assert_eq!(parse_disabled(r#"["a", 5, "", "b"]"#).len(), 2);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn plugins_marked_as_owned_are_kept_marked_and_still_offered() {
    let folder = scratch("owned");
    let mut library = Library::new(Some(folder.clone()), PathBuf::from("host"));
    library.catalog.insert(PathBuf::from("/p/Thing.clap"), vec![info("/p/Thing.clap", "Maker")]);
    let key = product_key("Maker", "Thing");
    assert!(!library.is_owned(&key), "not marked at first");
    library.set_owned_many(std::slice::from_ref(&key), true).unwrap();
    assert_eq!(library.enabled_catalog().plugins().count(), 1, "a mark leaves it offered");
    let mut again = Library::new(Some(folder.clone()), PathBuf::from("host"));
    assert!(again.is_owned(&key), "kept across starts");
    assert_eq!(again.owned_keys(), std::slice::from_ref(&key));
    again.set_owned_many(std::slice::from_ref(&key), false).unwrap();
    assert!(!again.is_owned(&key));
    let bad = [key.clone(), String::new()];
    assert!(again.set_owned_many(&bad, true).is_err());
    assert!(!again.is_owned(&key), "a list with a bad name changes nothing");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_plug_in_chosen_for_a_preset_type_is_kept_and_taken_back() {
    let folder = scratch("preset-plugins");
    let mut library = Library::new(Some(folder.clone()), PathBuf::from("host"));
    let kind = PresetType::Vst2(0x7379_6C31);
    assert!(library.preset_plugins().is_empty());
    library.set_preset_plugin(kind, Some("vst2:/p/Synth.dll#73796C31")).unwrap();
    assert!(library.set_preset_plugin(kind, Some("")).is_err());
    assert!(library.set_preset_plugin(kind, Some(&"x".repeat(MAX_SPEC + 1))).is_err());
    let mut again = Library::new(Some(folder.clone()), PathBuf::from("host"));
    assert_eq!(again.preset_plugins().get(&kind.key()).map(String::as_str), Some("vst2:/p/Synth.dll#73796C31"));
    again.set_preset_plugin(kind, None).unwrap();
    let mut last = Library::new(Some(folder.clone()), PathBuf::from("host"));
    assert!(last.preset_plugins().is_empty());
    // What is not a type and a plug-in is skipped, and a file that is no list is an empty one.
    let mixed = json!({ "vst2:73796C31": "a", "nonsense": "b", "serumpreset": 5, "SerumPreset": "" }).to_string();
    assert_eq!(parse_presets(&mixed).into_iter().collect::<Vec<_>>(), [("vst2:73796C31".to_string(), "a".to_string())]);
    assert!(parse_presets("[1, 2").is_empty());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn marks_kept_by_spec_before_become_their_products_marks() {
    let folder = scratch("owned-by-spec");
    std::fs::create_dir_all(&folder).unwrap();
    let mut library = Library::new(Some(folder.clone()), PathBuf::from("host"));
    library.catalog.insert(PathBuf::from("/p/Thing.clap"), vec![info("/p/Thing.clap", "Maker")]);
    std::fs::write(folder.join(CATALOG_FILE), library.catalog.to_json()).unwrap();
    let spec = info("/p/Thing.clap", "Maker").spec();
    std::fs::write(folder.join(OWNED_FILE), json!([spec, "clap:/gone.clap#x"]).to_string()).unwrap();
    let mut again = Library::new(Some(folder.clone()), PathBuf::from("host"));
    assert!(again.is_owned(&product_key("Maker", "Thing")), "the old mark names its product now");
    assert!(again.owned_keys().contains(&"clap:/gone.clap#x".to_string()), "one the catalog lacks stays");
    let saved = std::fs::read_to_string(folder.join(OWNED_FILE)).unwrap();
    assert!(!saved.contains(&spec), "written back once in the new form: {saved}");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn many_plug_ins_are_switched_off_with_one_save() {
    let folder = scratch("disabled-many");
    let mut library = Library::new(Some(folder.clone()), PathBuf::from("host"));
    let specs: Vec<String> = (0..700).map(|i| format!("clap:/p/{i}.clap#id")).collect();
    library.set_enabled_many(&specs, false).unwrap();
    let mut again = Library::new(Some(folder.clone()), PathBuf::from("host"));
    assert!(specs.iter().all(|s| !again.is_enabled(s)), "all of them kept off");
    again.set_enabled_many(&specs[..10], true).unwrap();
    assert!(again.is_enabled(&specs[0]) && !again.is_enabled(&specs[10]));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn groups_follow_the_hosting() {
    let plugin = info("C:/Plugins/Thing.vst3", "Example Audio");
    assert_eq!(group_for(Hosting::Binary, &plugin).as_deref(), Some("file:C:/Plugins/Thing.vst3"));
    assert_eq!(group_for(Hosting::Vendor, &plugin).as_deref(), Some("vendor:Example Audio"));
    assert_eq!(group_for(Hosting::Instance, &plugin), None);
    let unknown = info("C:/Plugins/Other.clap", " ");
    assert_eq!(group_for(Hosting::Vendor, &unknown).as_deref(), Some("file:C:/Plugins/Other.clap"));
    // Two plug-ins in one file share its process.
    let sibling = PluginInfo { id: "com.example.other".into(), ..plugin.clone() };
    assert_eq!(group_for(Hosting::Binary, &sibling), group_for(Hosting::Binary, &plugin));
    // An ARA plug-in never gets a process of its own: its document lives with its file's.
    let ara = PluginInfo { ara: true, ..plugin.clone() };
    assert_eq!(group_for(Hosting::Instance, &ara), group_for(Hosting::Binary, &plugin));
}
