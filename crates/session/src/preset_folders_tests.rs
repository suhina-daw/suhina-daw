// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_library::Group;

use super::*;
use crate::library::user_presets;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-preset-folders-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn preset(folder: &Path, device: &str, name: &str) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let path = folder.join(format!("{name}.{device}.preset.suhina"));
    std::fs::write(&path, suhina_device_registry::write_preset_file(device, name, None, &[]).unwrap()).unwrap();
    path
}

fn key(path: &Path) -> String {
    path.display().to_string()
}

#[test]
fn old_presets_move_to_user_with_their_assets_and_browser_records_once() {
    let base = temp("move");
    let settings = base.join("settings");
    let old = preset(&base.join("Presets/utility"), "utility", "Quiet");
    let bell = preset(&base.join("Presets/instrument"), "instrument", "Bell");
    std::fs::create_dir_all(base.join("Presets/instrument/Bell.assets/ab")).unwrap();
    std::fs::write(base.join("Presets/instrument/Bell.assets/ab/bell.wav"), b"bell").unwrap();
    let kit = base.join("Presets/drum-kit/Kit A.drum-kit.preset.suhina");
    std::fs::create_dir_all(kit.parent().unwrap()).unwrap();
    std::fs::write(&kit, b"{}").unwrap();
    // What is no preset of a known device is not Suhina's to move.
    let note = base.join("Presets/utility/Notes.txt");
    std::fs::write(&note, b"mine").unwrap();
    let pack = preset(&base.join("Presets/utility/A friend's"), "utility", "Theirs");
    let bytes = std::fs::read(&old).unwrap();

    let mut library = Library::new(Some(settings.clone()));
    library.pin(&key(&old)).unwrap();
    library.pin("stock:eq/telephone").unwrap();
    library.record(Group::Presets, &key(&bell)).unwrap();
    let red = library.tag_id_of("Red").unwrap();
    library.tag(&key(&kit), red, true).unwrap();

    let said = move_old_presets(&base, &mut library);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("moved 3"), "{said:?}");
    let new = base.join("Presets/utility/User/Quiet.utility.preset.suhina");
    let new_bell = base.join("Presets/instrument/User/Bell.instrument.preset.suhina");
    let new_kit = base.join("Presets/drum-kit/User/Kit A.drum-kit.preset.suhina");
    assert_eq!(std::fs::read(&new).unwrap(), bytes);
    assert_eq!(std::fs::read(base.join("Presets/instrument/User/Bell.assets/ab/bell.wav")).unwrap(), b"bell");
    assert!(!old.exists() && !bell.exists() && !kit.exists() && !base.join("Presets/instrument/Bell.assets").exists());
    assert!(note.exists() && pack.exists());
    let mut listed: Vec<PathBuf> = user_presets(&base).into_iter().map(|(_, path, _)| path).collect();
    listed.sort();
    assert_eq!(listed, [new_kit.clone(), new_bell.clone(), new.clone()]);

    // Read from browser.json again: the records were written.
    let mut library = Library::new(Some(settings));
    assert_eq!(library.pinned(), [key(&new), "stock:eq/telephone".into()]);
    assert_eq!(library.recent(Group::Presets), [key(&new_bell)]);
    assert_eq!(library.item_tags(&key(&new_kit)), [red]);
    assert_eq!(move_old_presets(&base, &mut library), Vec::<String>::new(), "a second start has nothing to do");
    let _ = std::fs::remove_dir_all(&base);
}

/// Nothing is written over: a preset whose name User has, and one whose assets' name it has, stay
/// whole where they are, listed, and say so.
#[test]
fn a_preset_that_cannot_move_stays_whole_and_listed() {
    let base = temp("taken");
    let old = preset(&base.join("Presets/utility"), "utility", "Quiet");
    let newer = preset(&base.join("Presets/utility/User"), "utility", "Quiet");
    std::fs::write(&newer, b"newer").unwrap();
    let bell = preset(&base.join("Presets/instrument"), "instrument", "Bell");
    for folder in ["Presets/instrument/Bell.assets", "Presets/instrument/User/Bell.assets"] {
        std::fs::create_dir_all(base.join(folder)).unwrap();
        std::fs::write(base.join(folder).join("bell.wav"), folder).unwrap();
    }
    let mut library = Library::new(None);
    library.pin(&key(&old)).unwrap();
    let said = move_old_presets(&base, &mut library);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said.iter().any(|s| s.contains("Quiet")) && said.iter().any(|s| s.contains("Bell")), "{said:?}");
    assert_eq!(std::fs::read(&newer).unwrap(), b"newer");
    assert!(bell.exists());
    assert_eq!(
        std::fs::read_to_string(base.join("Presets/instrument/Bell.assets/bell.wav")).unwrap(),
        "Presets/instrument/Bell.assets"
    );
    assert_eq!(library.pinned(), [key(&old)], "its pin stays with it");
    let listed = user_presets(&base);
    for path in [&old, &newer, &bell] {
        assert!(listed.iter().any(|(_, p, _)| p == path), "{}: {listed:?}", path.display());
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// Where User cannot be a folder, nothing moves and nothing is lost.
#[test]
fn a_user_folder_that_cannot_be_made_leaves_the_presets_alone() {
    let base = temp("blocked");
    let old = preset(&base.join("Presets/utility"), "utility", "Quiet");
    std::fs::write(base.join("Presets/utility/User"), b"a file").unwrap();
    let said = move_old_presets(&base, &mut Library::new(None));
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(old.exists());
    assert_eq!(user_presets(&base).len(), 1);
    let _ = std::fs::remove_dir_all(&base);
}

/// A start that ended after the files moved and before the records did: the next one finishes.
#[test]
fn records_left_behind_by_an_interrupted_move_follow_at_the_next_start() {
    let base = temp("interrupted");
    let new = preset(&base.join("Presets/utility/User"), "utility", "Quiet");
    let old = base.join("Presets/utility/Quiet.utility.preset.suhina");
    let gone = base.join("Presets/utility/Gone.utility.preset.suhina");
    let mut library = Library::new(None);
    library.pin(&key(&old)).unwrap();
    library.pin(&key(&gone)).unwrap();
    assert_eq!(move_old_presets(&base, &mut library), Vec::<String>::new());
    assert_eq!(library.pinned(), [key(&new), key(&gone)], "a record with no file in User stays as it is");
    let _ = std::fs::remove_dir_all(&base);
}

/// browser.json that cannot be written: the files have moved, the records wait for the next start.
#[test]
fn records_that_cannot_be_written_are_tried_again() {
    let base = temp("unwritable");
    let settings = base.join("settings");
    let old = preset(&base.join("Presets/utility"), "utility", "Quiet");
    let mut library = Library::new(Some(settings.clone()));
    library.pin(&key(&old)).unwrap();
    // A folder in the place of the file written before the rename makes the write fail, for root too.
    let blocked = suhina_fs::beside(&settings.join("browser.json"));
    std::fs::create_dir_all(&blocked).unwrap();
    let said = move_old_presets(&base, &mut library);
    assert!(said.iter().any(|s| s.contains("next start")), "{said:?}");
    assert_eq!(library.pinned(), [key(&old)]);
    std::fs::remove_dir(&blocked).unwrap();
    let mut library = Library::new(Some(settings));
    assert_eq!(move_old_presets(&base, &mut library), Vec::<String>::new());
    assert_eq!(library.pinned(), [key(&base.join("Presets/utility/User/Quiet.utility.preset.suhina"))]);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_stock_presets_unpack_where_missing_and_are_nobodys_own() {
    let base = temp("unpack");
    let files: Vec<_> = suhina_device_registry::stock_preset_files().collect();
    assert_eq!(files.len(), suhina_device_registry::stock_presets().len());
    let (device, name, bytes) = files[0];
    let first = base.join("Presets").join(device).join(SHIPPED_FOLDER).join(name);
    std::fs::create_dir_all(first.parent().unwrap()).unwrap();
    std::fs::write(&first, b"changed by hand").unwrap();
    assert_eq!(unpack_stock_presets(&base), files.len() - 1);
    assert_eq!(std::fs::read(&first).unwrap(), b"changed by hand", "a file that is there is not written over");
    std::fs::remove_file(&first).unwrap();
    assert_eq!(unpack_stock_presets(&base), 1);
    assert_eq!(std::fs::read(&first).unwrap(), bytes);
    assert_eq!(user_presets(&base), Vec::new(), "the copies are not listed as the person's own");
    assert!(user_preset(&base, &first).unwrap_err().contains("came with Suhina"));
    let _ = std::fs::remove_dir_all(&base);
}
