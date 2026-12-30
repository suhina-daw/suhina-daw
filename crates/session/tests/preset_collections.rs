// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Preset collections, changing several presets at once, and presets as files for others
//! (docs/spec/presets.md, docs/decisions/0046-preset-collections.md).
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_session::{Projects, Session, blank_project};

use crate::support::run;
use crate::temp_dir::TempDir;

/// Projects on a library of the test's own, with an open project that has an EQ on track 1.
fn library(name: &str) -> (TempDir, Projects) {
    let dir = TempDir::new(name);
    let mut projects = Projects::default();
    projects.set_library_base(dir.to_path_buf());
    projects.add(Session::new(blank_project()), None).unwrap();
    let track = run(&mut projects, "track.add", json!({ "kind": "audio" })).unwrap()["track"].as_u64().unwrap();
    assert!(track > 0);
    run(&mut projects, "device.add", json!({ "track": track, "id": "eq" })).unwrap();
    (dir, projects)
}

fn track(projects: &mut Projects) -> u64 {
    let tracks = run(projects, "project.tracks", json!({})).unwrap();
    tracks.as_array().unwrap().iter().find(|t| t["devices"].to_string().len() > 2).unwrap()["id"].as_u64().unwrap()
}

/// Saves the EQ as an own preset with an author and a tag, so it can be shared.
fn save(projects: &mut Projects, name: &str) -> String {
    let track = track(projects);
    let saved =
        run(projects, "device.savePreset", json!({ "track": track, "device": 0, "name": name, "replace": true }))
            .unwrap();
    let path = saved["preset"].as_str().unwrap().to_owned();
    edit(&path, |file| {
        file["author"] = json!("kivi");
        file["tags"] = json!(["warm"]);
    });
    path
}

fn read(path: &str) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn edit(path: &str, change: impl FnOnce(&mut Value)) {
    let mut file = read(path);
    change(&mut file);
    std::fs::write(path, serde_json::to_vec_pretty(&file).unwrap()).unwrap();
}

fn collections(projects: &mut Projects) -> Vec<Value> {
    run(projects, "collection.list", json!({})).unwrap()["collections"].as_array().unwrap().clone()
}

#[test]
fn a_collection_points_at_presets_and_shows_a_missing_one() {
    let (_dir, mut projects) = library("collection");
    let (one, two) = (save(&mut projects, "One"), save(&mut projects, "Two"));
    let made =
        run(&mut projects, "collection.create", json!({ "name": "Night Drive", "presets": [one, one] })).unwrap();
    let night = made["collection"].as_str().unwrap().to_owned();
    assert_eq!(made["presets"].as_array().unwrap().len(), 1, "a preset is in a collection once");
    let again = run(&mut projects, "collection.create", json!({ "name": "night drive" })).unwrap_err();
    assert!(again.contains("already have a collection"), "{again}");

    let added = run(&mut projects, "collection.add", json!({ "collection": night, "presets": [one, two] })).unwrap();
    assert_eq!(added["added"], 1);
    run(&mut projects, "collection.edit", json!({ "collection": night, "artist": " Kivi ", "description": "Slow." }))
        .unwrap();
    let other = run(&mut projects, "collection.create", json!({ "name": "Other", "presets": [two] })).unwrap();
    assert!(Path::new(&two).is_file(), "the preset stays where it is, in both");

    std::fs::remove_file(&two).unwrap();
    let listed = collections(&mut projects);
    assert_eq!((listed[0]["name"].as_str(), listed[0]["artist"].as_str()), (Some("Night Drive"), Some("Kivi")));
    let presets = listed[0]["presets"].as_array().unwrap();
    assert_eq!((presets[1]["name"].as_str(), presets[1]["missing"].as_bool()), (Some("Two"), Some(true)));
    assert_eq!(presets[0]["missing"], false);
    let left = run(&mut projects, "collection.remove", json!({ "collection": night, "presets": [two] })).unwrap();
    assert_eq!((left["removed"].as_u64(), left["presets"].as_array().unwrap().len()), (Some(1), 1));

    // Each change is one step back, and the last can be made again.
    run(&mut projects, "collection.delete", json!({ "collection": other["collection"] })).unwrap();
    assert_eq!(collections(&mut projects).len(), 1);
    assert_eq!(run(&mut projects, "preset.undo", json!({})).unwrap()["undone"], "Collection Other deleted");
    assert_eq!(collections(&mut projects).len(), 2);
    assert_eq!(run(&mut projects, "preset.undo", json!({})).unwrap()["undone"], "1 preset taken out of Night Drive");
    assert_eq!(collections(&mut projects)[0]["presets"].as_array().unwrap().len(), 2);
    run(&mut projects, "preset.redo", json!({})).unwrap();
    assert_eq!(collections(&mut projects)[0]["presets"].as_array().unwrap().len(), 1);
}

#[test]
fn a_collection_is_renamed_and_faulty_calls_change_nothing() {
    let (dir, mut projects) = library("collection-faults");
    let one = save(&mut projects, "One");
    let made = run(&mut projects, "collection.create", json!({ "name": "First", "presets": [one] })).unwrap();
    let renamed =
        run(&mut projects, "collection.edit", json!({ "collection": made["collection"], "name": "Second" })).unwrap();
    assert!(renamed["collection"].as_str().unwrap().ends_with("Second.collection.suhina"));
    assert!(!Path::new(made["collection"].as_str().unwrap()).exists());
    run(&mut projects, "preset.undo", json!({})).unwrap();
    assert_eq!(collections(&mut projects)[0]["name"], "First");
    let first = &made["collection"];

    let long = "x".repeat(501);
    let outside = dir.join("Loose.eq.preset.suhina");
    std::fs::copy(&one, &outside).unwrap();
    for (id, bad) in [
        ("collection.create", json!({})),
        ("collection.create", json!({ "name": "  " })),
        ("collection.create", json!({ "name": "a/b" })),
        ("collection.create", json!({ "name": "x", "presets": [outside] })),
        ("collection.create", json!({ "name": "x", "presets": ["/etc/passwd"] })),
        ("collection.edit", json!({ "collection": first, "description": long })),
        ("collection.edit", json!({ "collection": first, "artist": "a\u{202e}b" })),
        ("collection.edit", json!({ "collection": "/etc/passwd", "artist": "a" })),
        (
            "collection.edit",
            json!({ "collection": dir.join("Presets/Collections/No.collection.suhina"), "artist": "a" }),
        ),
        ("collection.add", json!({ "collection": first, "presets": [] })),
        ("collection.add", json!({ "collection": first, "presets": [first] })),
        ("collection.delete", json!({ "collection": one })),
    ] {
        assert!(run(&mut projects, id, bad.clone()).is_err(), "{id} {bad}");
    }
    let listed = collections(&mut projects);
    assert_eq!((listed.len(), listed[0]["presets"].as_array().unwrap().len()), (1, 1));

    // A file that is no collection, or whose places lead out, is listed as unreadable.
    let folder = dir.join("Presets/Collections");
    std::fs::write(folder.join("A.collection.suhina"), "{").unwrap();
    let away = json!({ "format": "suhina-preset-collection", "version": 1, "name": "B",
        "presets": [{ "preset": "../../secret.eq.preset.suhina", "name": "s", "device": "eq" }] });
    std::fs::write(folder.join("B.collection.suhina"), away.to_string()).unwrap();
    let errors = collections(&mut projects).iter().filter(|c| c["error"].is_string()).count();
    assert_eq!(errors, 2);
}

#[test]
fn several_presets_change_together_and_one_step_takes_it_back() {
    let (_dir, mut projects) = library("preset-many");
    let (one, two) = (save(&mut projects, "One"), save(&mut projects, "Two"));
    edit(&two, |file| file["tags"] = json!(["cold"]));
    let before = (read(&one), read(&two));

    let changed = run(
        &mut projects,
        "preset.editMany",
        json!({ "presets": [one, two], "artist": "Kivi", "addTags": ["Warm", "slow"], "removeTags": ["cold"] }),
    )
    .unwrap();
    assert_eq!(changed["changed"].as_array().unwrap().len(), 2);
    assert_eq!((&read(&one)["artist"], &read(&one)["tags"]), (&json!("Kivi"), &json!(["warm", "slow"])));
    assert_eq!((&read(&two)["artist"], &read(&two)["tags"]), (&json!("Kivi"), &json!(["Warm", "slow"])));
    assert_eq!(read(&one)["params"], before.0["params"], "the sound is not touched");
    assert_eq!(projects.preset_steps().0, Some("Artist and tags changed on 2 presets"));
    run(&mut projects, "preset.undo", json!({})).unwrap();
    assert_eq!((read(&one), read(&two)), before);

    // One faulty preset, and none of them changes.
    for bad in [
        json!({ "presets": [one, "/no/such.eq.preset.suhina"], "artist": "x" }),
        json!({ "presets": [one], "artist": "x".repeat(65) }),
        json!({ "presets": [one] }),
        json!({ "presets": [], "artist": "x" }),
        json!({ "presets": [one], "addTags": ["a", "b", "c", "d", "e", "f", "g", "h"] }),
        json!({ "presets": [one], "addTags": ["y".repeat(33)] }),
    ] {
        assert!(run(&mut projects, "preset.editMany", bad.clone()).is_err(), "{bad}");
    }
    assert_eq!((read(&one), read(&two)), before);

    // A file changed behind Suhina's back is not written over by an undo.
    run(&mut projects, "preset.editMany", json!({ "presets": [one], "artist": "Kivi" })).unwrap();
    edit(&one, |file| file["description"] = json!("by hand"));
    assert!(run(&mut projects, "preset.undo", json!({})).is_err());
    assert_eq!(read(&one)["description"], "by hand");
}

#[test]
fn a_renamed_preset_is_followed_by_its_collections_and_devices() {
    let (_dir, mut projects) = library("preset-rename");
    let one = save(&mut projects, "One");
    save(&mut projects, "Two");
    let track = track(&mut projects);
    let held = |projects: &mut Projects| {
        run(projects, "device.presetState", json!({ "track": track, "device": 0 })).unwrap()["name"].clone()
    };
    run(&mut projects, "collection.create", json!({ "name": "Set", "presets": [one] })).unwrap();
    run(&mut projects, "device.savePreset", json!({ "track": track, "device": 0, "name": "One", "replace": true }))
        .unwrap();
    for bad in ["two", "one", "", "a/b"] {
        assert!(run(&mut projects, "preset.rename", json!({ "preset": one, "name": bad })).is_err(), "{bad}");
    }
    let renamed = run(&mut projects, "preset.rename", json!({ "preset": one, "name": "Better" })).unwrap();
    assert_eq!(read(renamed["preset"].as_str().unwrap())["name"], "Better");
    assert!(!Path::new(&one).exists());
    let preset = &collections(&mut projects)[0]["presets"][0];
    assert_eq!((preset["name"].as_str(), preset["missing"].as_bool()), (Some("Better"), Some(false)));
    assert_eq!(held(&mut projects), "Better");
    run(&mut projects, "preset.undo", json!({})).unwrap();
    assert!(Path::new(&one).exists());
    assert_eq!(held(&mut projects), "One");
}

#[test]
fn a_collection_opens_on_another_computer_as_it_was() {
    let (dir, mut projects) = library("collection-export");
    let (one, two) = (save(&mut projects, "One"), save(&mut projects, "Two"));
    let made =
        run(&mut projects, "collection.create", json!({ "name": "Night Drive", "presets": [one, two] })).unwrap();
    let night = made["collection"].clone();
    run(&mut projects, "collection.edit", json!({ "collection": night, "artist": "Kivi", "description": "Slow." }))
        .unwrap();
    let zip = dir.join("Night Drive.collection.zip");
    assert_eq!(run(&mut projects, "preset.check", json!({ "collection": night })).unwrap()["ok"], true);
    run(&mut projects, "collection.export", json!({ "collection": night, "path": zip })).unwrap();

    let (_other_dir, mut other) = library("collection-import");
    for folder in ["Night Drive", "Night Drive 2"] {
        let got = run(&mut other, "preset.import", json!({ "path": zip })).unwrap();
        let presets = got["presets"].as_array().unwrap();
        assert!(presets[0].as_str().unwrap().replace('\\', "/").contains(&format!("Presets/Imported/{folder}/")));
        assert_eq!(std::fs::read(presets[0].as_str().unwrap()).unwrap(), std::fs::read(&one).unwrap());
    }
    let listed = collections(&mut other);
    assert_eq!(listed.len(), 2);
    assert_eq!(
        (&listed[0]["name"], &listed[0]["artist"], &listed[0]["description"], &listed[0]["imported"]),
        (&json!("Night Drive"), &json!("Kivi"), &json!("Slow."), &json!(true))
    );
    assert!(listed[0]["presets"].as_array().unwrap().iter().all(|preset| preset["missing"] == false));
    let track = track(&mut other);
    run(&mut other, "device.add", json!({ "track": track, "preset": listed[0]["presets"][0]["preset"] })).unwrap();
    // What came from elsewhere is not among the person's own, and not changed.
    let base = other.library_base().unwrap().to_path_buf();
    assert!(suhina_session::user_presets(&base).is_empty());
    assert!(
        run(&mut other, "collection.edit", json!({ "collection": listed[0]["collection"], "artist": "x" })).is_err()
    );

    // One preset alone is its own file, and opening it twice adds it once.
    let file = dir.join("One.eq.preset.suhina");
    run(&mut projects, "preset.export", json!({ "preset": one, "path": file })).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), std::fs::read(&one).unwrap());
    let first = run(&mut other, "preset.import", json!({ "path": file })).unwrap();
    assert_eq!(run(&mut other, "preset.import", json!({ "path": file })).unwrap()["presets"], first["presets"]);
}

#[test]
fn an_export_names_every_fault_and_writes_nothing() {
    let (dir, mut projects) = library("export-faults");
    let (one, two) = (save(&mut projects, "One"), save(&mut projects, "Two"));
    edit(&one, |file| file["author"] = json!(""));
    let made = run(&mut projects, "collection.create", json!({ "name": "Set", "presets": [one, two] })).unwrap();
    std::fs::remove_file(&two).unwrap();
    let set = made["collection"].clone();
    let checked = run(&mut projects, "preset.check", json!({ "collection": set })).unwrap();
    let faults: Vec<_> = checked["faults"]
        .as_array()
        .unwrap()
        .iter()
        .map(|fault| (fault["name"].as_str().unwrap(), fault["field"].as_str().unwrap()))
        .collect();
    assert_eq!(faults, [("One", "author"), ("Two", "file")]);
    let zip = dir.join("Set.collection.zip");
    let refused = run(&mut projects, "collection.export", json!({ "collection": set, "path": zip })).unwrap_err();
    assert!(refused.contains("One: author"), "{refused}");
    let file = dir.join("One.eq.preset.suhina");
    assert!(run(&mut projects, "preset.export", json!({ "preset": one, "path": file })).is_err());
    assert!(!zip.exists() && !file.exists());
    let empty = run(&mut projects, "collection.create", json!({ "name": "Empty" })).unwrap();
    assert_eq!(run(&mut projects, "preset.check", json!({ "collection": empty["collection"] })).unwrap()["ok"], false);
    edit(&one, |file| file["author"] = json!("kivi"));
    assert!(run(&mut projects, "preset.export", json!({ "preset": one, "path": dir.join("x.txt") })).is_err());
}

fn zipped(path: &Path, files: &[(&str, Vec<u8>)]) -> PathBuf {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    path.to_path_buf()
}

#[test]
fn a_faulty_collection_from_outside_adds_nothing() {
    let (dir, mut projects) = library("import-faults");
    let preset = std::fs::read(save(&mut projects, "One")).unwrap();
    let list = |places: &[&str]| {
        let presets: Vec<_> = places.iter().map(|p| json!({ "preset": p, "name": "One", "device": "eq" })).collect();
        json!({ "format": "suhina-preset-collection", "version": 1, "name": "Set", "presets": presets })
            .to_string()
            .into_bytes()
    };
    let (own, set) = ("One.eq.preset.suhina", "Set.collection.suhina");
    let mut faulty: Value = serde_json::from_slice(&preset).unwrap();
    faulty["params"]["output"] = json!(900.0);
    let faulty = faulty.to_string().into_bytes();
    type Entry = (&'static str, Vec<u8>);
    let bad: Vec<(&str, Vec<Entry>)> = vec![
        ("no collection", vec![(own, preset.clone())]),
        ("a preset not in the list", vec![(set, list(&[])), (own, preset.clone())]),
        ("a preset only in the list", vec![(set, list(&[own]))]),
        ("a folder", vec![(set, list(&[own])), ("a/One.eq.preset.suhina", preset.clone())]),
        ("a way out", vec![(set, list(&["../One.eq.preset.suhina"])), ("../One.eq.preset.suhina", preset.clone())]),
        ("another file", vec![(set, list(&[own])), (own, preset.clone()), ("run.sh", b"echo".to_vec())]),
        ("a value out of range", vec![(set, list(&[own])), (own, faulty)]),
        ("a file too large", vec![(set, list(&[own])), (own, vec![b' '; 70_000])]),
        ("two collections", vec![(set, list(&[])), ("B.collection.suhina", list(&[]))]),
        ("a list that is no JSON", vec![(set, b"{".to_vec())]),
    ];
    for (what, files) in &bad {
        let zip = zipped(&dir.join("Bad.collection.zip"), files);
        assert!(run(&mut projects, "preset.import", json!({ "path": zip })).is_err(), "{what}");
    }
    std::fs::write(dir.join("No.collection.zip"), b"not a zip").unwrap();
    for name in ["No.collection.zip", "Missing.collection.zip", "Bad.txt"] {
        assert!(run(&mut projects, "preset.import", json!({ "path": dir.join(name) })).is_err(), "{name}");
    }
    let imported = dir.join("Presets/Imported");
    let left = std::fs::read_dir(imported).map_or(0, |entries| entries.count());
    assert_eq!(left, 0, "nothing was written");
}
