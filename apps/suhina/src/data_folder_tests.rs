// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The data folder the app keeps its settings and `browser.json` in, which the CLI reads too
/// (`suhina_plugins::library::data_folder`), is the folder eframe keeps the window's storage
/// in on this system (#1531).
#[test]
fn the_default_data_folder_is_eframes_storage_folder() {
    assert_eq!(suhina_plugins::library::default_data_folder(), crate::default_data_dir());
}

#[test]
fn a_chosen_folder_is_named_copied_into_and_forgotten() {
    let base = std::env::temp_dir().join(format!("suhina-data-folder-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&base);
    let (default, chosen) = (base.join("default"), base.join("chosen"));
    std::fs::create_dir_all(default.join("themes/night")).unwrap();
    std::fs::write(default.join("settings.txt"), "theme = night\n").unwrap();
    std::fs::write(default.join("themes/night/theme.css"), ":root {}").unwrap();
    assert_eq!(pointed(&default), None);
    let copied = || {
        let mut made = Copied::default();
        copy_over(&default, &chosen, FOLDERS, &mut made).map(|()| made.files.len())
    };
    assert_eq!(copied(), Ok(2));
    assert!(chosen.join("themes/night/theme.css").is_file());
    // What the chosen folder has already is kept.
    std::fs::write(chosen.join("settings.txt"), "theme = day\n").unwrap();
    assert_eq!(copied(), Ok(0));
    assert_eq!(std::fs::read_to_string(chosen.join("settings.txt")).unwrap(), "theme = day\n");
    assert_eq!(point(&default, Some(&chosen)), Ok(()));
    assert_eq!(pointed(&default), Some(chosen.clone()));
    assert_eq!(point(&default, None), Ok(()));
    assert_eq!(pointed(&default), None);
    // Moving: a backup beside the old folder, the files in the new one, none left behind.
    let moved = base.join("moved");
    let Moved { backup, files, .. } = move_data(&default, &moved, false, true, || Ok(())).unwrap();
    assert!(!files.is_empty() && backup.join("settings.txt").is_file() && moved.join("settings.txt").is_file());
    assert!(!default.join("settings.txt").exists() && !default.join("themes").exists());
    assert!(move_data(&moved, &moved.join("inside"), false, true, || Ok(())).is_err());
    // The extension store rides when it is the settings folder's own: moved whole, backed
    // up, none left behind.
    std::fs::create_dir_all(default.join("extensions/apc40")).unwrap();
    std::fs::write(default.join("extensions/apc40/extension.json"), "{}").unwrap();
    let moved2 = base.join("moved2");
    let Moved { backup: backup2, .. } = move_data(&default, &moved2, false, true, || Ok(())).unwrap();
    assert!(moved2.join("extensions/apc40/extension.json").is_file());
    assert!(backup2.join("extensions/apc40/extension.json").is_file());
    assert!(!default.join("extensions").exists(), "the store is not left behind");
    // An independent store keeps its place: nothing moves.
    std::fs::create_dir_all(default.join("extensions/apc40")).unwrap();
    std::fs::write(default.join("extensions/apc40/extension.json"), "{}").unwrap();
    let moved3 = base.join("moved3");
    move_data(&default, &moved3, false, false, || Ok(())).unwrap();
    assert!(!moved3.join("extensions").exists(), "the store the env named is not the settings' to move");
    assert!(default.join("extensions/apc40/extension.json").is_file());
    // A folder that is gone is not used.
    point(&default, Some(&base.join("gone"))).unwrap();
    assert_eq!(pointed(&default), None);
    let _clean = std::fs::remove_dir_all(&base);
}

/// Everything Suhina keeps in its data folder moves with it: the browser's library, the
/// backups, the frozen tracks' files and the crash files too (#1010).
#[test]
fn the_library_backups_freezes_and_crash_files_move_too() {
    let base = std::env::temp_dir().join(format!("suhina-data-rest-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&base);
    let (from, to) = (base.join("from"), base.join("to"));
    let files = [
        "settings.txt",
        "browser.json",
        "library/kinds.json",
        "backups/journal.json",
        "freeze/a.wav",
        "crashes/crash-1.txt",
    ];
    for file in files {
        let path = from.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, file).unwrap();
    }
    move_data(&from, &to, false, true, || Ok(())).unwrap();
    let missing: Vec<&str> = files.into_iter().filter(|f| !to.join(f).is_file()).collect();
    let left: Vec<&str> = files.into_iter().filter(|f| from.join(f).exists()).collect();
    assert_eq!((missing, left), (vec![], vec![]), "(not in the new folder, left in the old one)");
    let _clean = std::fs::remove_dir_all(&base);
}

/// Writes `text` to the file `name` of `folder`, making the folders it is in.
fn put(folder: &Path, name: &str, text: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn text(path: PathBuf) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// An empty folder of its own for the test `name`.
fn fresh(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("suhina-data-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&base);
    base
}

/// The journal entry of project `project` in run `run`, whose backup is `backup`.
fn entry(run: &str, project: u32, backup: &Path) -> serde_json::Value {
    serde_json::json!({ "run": run, "project": project, "file": null, "backup": backup.display().to_string() })
}

fn journal(entries: &[serde_json::Value]) -> String {
    serde_json::json!({ "format": "suhina-backups", "version": 1, "backups": entries }).to_string()
}

/// The backups the journal in `folder` names, in its order.
fn named(folder: &Path) -> Vec<PathBuf> {
    let journal: serde_json::Value = serde_json::from_str(&text(folder.join("backups/journal.json"))).unwrap();
    let entries = journal["backups"].as_array().unwrap();
    entries.iter().map(|e| PathBuf::from(e["backup"].as_str().unwrap())).collect()
}

/// A folder that could not be put in use leaves the old one whole and in use, and the new one
/// as it was, so the next try moves what the old one holds by then (#1010).
#[test]
fn a_move_that_cannot_switch_changes_nothing_and_can_be_tried_again() {
    let base = fresh("switch");
    let (from, to) = (base.join("from"), base.join("new/to"));
    let files = ["browser.json", "backups/other.txt", "freeze/a.wav", "themes/night/theme.css"];
    for file in files {
        put(&from, file, file);
    }
    let refused = move_data(&from, &to, false, true, || Err("no pointer".into()));
    assert_eq!(refused.unwrap_err(), "no pointer");
    for file in files {
        assert!(from.join(file).is_file(), "{file} stays");
    }
    assert!(!base.join("new").exists(), "what the move made is gone");
    // A folder that was there keeps what it had, and only that.
    put(&to, "themes/day/theme.css", "day");
    move_data(&from, &to, false, true, || Err("no pointer".into())).unwrap_err();
    assert_eq!(text(to.join("themes/day/theme.css")), "day");
    assert!(!to.join("browser.json").exists() && !to.join("themes/night").exists() && !to.join("backups").exists());
    // A pin added between the tries is in the folder that moves.
    put(&from, "browser.json", "a newer pin");
    let moved = move_data(&from, &to, false, true, || Ok(())).unwrap();
    assert_eq!(moved.left, None);
    assert_eq!(text(to.join("browser.json")), "a newer pin");
    assert!(to.join("freeze/a.wav").is_file() && !moved.backup.join("freeze").exists(), "no backup of a cache");
    let _clean = std::fs::remove_dir_all(&base);
}

/// A copy that fails halfway takes back what it had copied. The folder in the place of
/// `recent.txt` stops it after `settings.txt`, and before the new folder is in use.
#[test]
fn a_copy_that_fails_takes_back_what_it_copied() {
    let base = fresh("half");
    let (from, to) = (base.join("from"), base.join("to"));
    put(&from, "settings.txt", "theme = night\n");
    put(&from, "recent.txt", "a project\n");
    std::fs::create_dir_all(to.join("recent.txt")).unwrap();
    let mut switched = false;
    let refused = move_data(&from, &to, false, true, || {
        switched = true;
        Ok(())
    });
    assert!(refused.unwrap_err().contains("is a folder") && !switched);
    assert!(!to.join("settings.txt").exists() && to.join("recent.txt").is_dir());
    assert!(from.join("settings.txt").is_file() && from.join("recent.txt").is_file());
    let _clean = std::fs::remove_dir_all(&base);
}

/// Frozen tracks' files that cannot move are told of, and stay.
#[test]
fn a_frozen_file_that_cannot_move_is_reported() {
    let base = fresh("cache");
    let (from, to) = (base.join("from"), base.join("to"));
    put(&from, "freeze/a.wav", "a");
    put(&from, "freeze/b.wav", "b");
    std::fs::create_dir_all(to.join("freeze/a.wav")).unwrap();
    let left = move_data(&from, &to, false, true, || Ok(())).unwrap().left;
    assert!(left.is_some_and(|why| why.contains("a.wav")));
    assert!(from.join("freeze/a.wav").is_file() && to.join("freeze/b.wav").is_file(), "the rest moves");
    let _clean = std::fs::remove_dir_all(&base);
}

/// Two folders with a backup of the same name, of different projects: both are kept, and each
/// journal entry names its own. A move that fails gives the new folder its journal back.
#[test]
fn backups_and_journals_of_both_folders_are_kept() {
    let base = fresh("journals");
    let (from, to) = (base.join("from"), base.join("to"));
    let name = "backups/Untitled 2026-12-27 10-00-00.suhina";
    let second = "backups/Untitled 2026-12-27 10-00-00 (2).suhina";
    put(&from, name, "ours");
    put(&to, name, "theirs");
    put(&from, "backups/journal.json", &journal(&[entry("ours", 1, &from.join(name))]));
    let theirs = journal(&[entry("theirs", 1, &to.join(name))]);
    put(&to, "backups/journal.json", &theirs);
    let mut at_switch = Vec::new();
    let refused = move_data(&from, &to, false, true, || {
        at_switch = named(&to);
        Err("no pointer".into())
    });
    assert_eq!(refused.unwrap_err(), "no pointer");
    assert_eq!(at_switch, [to.join(name), to.join(second)], "whole before the new folder is in use");
    assert_eq!(text(to.join("backups/journal.json")), theirs);
    assert!(!to.join(second).exists());
    let moved = move_data(&from, &to, false, true, || Ok(())).unwrap();
    assert!(moved.files.contains(&(from.join(name), to.join(second))));
    assert_eq!((text(to.join(name)), text(to.join(second))), ("theirs".into(), "ours".into()));
    assert_eq!(named(&to), [to.join(name), to.join(second)]);
    assert!(!from.join("backups").exists());
    let _clean = std::fs::remove_dir_all(&base);
}

/// An empty journal in the new folder does not hide the backups that move there.
#[test]
fn an_empty_journal_takes_the_entries_that_move() {
    let base = fresh("empty-journal");
    let (from, to) = (base.join("from"), base.join("to"));
    let name = "backups/Untitled 2026-12-27 10-00-00.suhina";
    put(&from, name, "ours");
    put(&from, "backups/journal.json", &journal(&[entry("ours", 1, &from.join(name))]));
    put(&to, "backups/journal.json", &journal(&[]));
    move_data(&from, &to, false, true, || Ok(())).unwrap();
    assert_eq!(named(&to), [to.join(name)]);
    let _clean = std::fs::remove_dir_all(&base);
}

/// A journal that cannot be written stops the move before anything leaves the old folder: here
/// a folder is in the place of the file it is written through.
#[test]
fn a_journal_that_cannot_be_written_stops_the_move() {
    let base = fresh("unwritten");
    let (from, to) = (base.join("from"), base.join("to"));
    let name = "backups/Untitled 2026-12-27 10-00-00.suhina";
    put(&from, name, "ours");
    put(&from, "backups/journal.json", &journal(&[entry("ours", 1, &from.join(name))]));
    std::fs::create_dir_all(suhina_fs::beside(&to.join("backups/journal.json"))).unwrap();
    let mut switched = false;
    let refused = move_data(&from, &to, false, true, || {
        switched = true;
        Ok(())
    });
    assert!(refused.unwrap_err().contains("journal.json") && !switched);
    assert!(from.join(name).is_file() && !to.join(name).exists());
    assert_eq!(named(&from), [from.join(name)]);
    let _clean = std::fs::remove_dir_all(&base);
}

/// Two journals that can each be read, but not once they are joined, stop the move, and both
/// stay as they were.
#[test]
fn journals_too_large_to_join_stop_the_move() {
    let base = fresh("large-journals");
    let (from, to) = (base.join("from"), base.join("to"));
    // 128 entries of about 4.5 KiB each: under the reader's 1 MiB, and over it together.
    let long = |folder: &Path, run: &str| {
        let entries: Vec<_> = (0..128).map(|n| entry(run, n, &folder.join("x".repeat(4500)))).collect();
        journal(&entries)
    };
    let (ours, theirs) = (long(&from, "ours"), long(&to, "theirs"));
    assert!(ours.len() < 1024 * 1024 && theirs.len() < 1024 * 1024 && ours.len() + theirs.len() > 1024 * 1024);
    put(&from, "backups/journal.json", &ours);
    put(&to, "backups/journal.json", &theirs);
    let mut switched = false;
    let refused = move_data(&from, &to, false, true, || {
        switched = true;
        Ok(())
    });
    assert!(refused.unwrap_err().contains("too large to join") && !switched);
    assert_eq!(text(from.join("backups/journal.json")), ours);
    assert_eq!(text(to.join("backups/journal.json")), theirs);
    let _clean = std::fs::remove_dir_all(&base);
}

/// Makes `link` a link to the folder `target`: a junction on Windows, which needs no rights.
fn link_folder(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(target).output();
        assert!(made.unwrap().status.success());
    }
}

/// A themes folder that is itself a link is left alone when another one is chosen: nothing in
/// the folder it names is moved or deleted.
#[test]
fn a_themes_folder_that_is_a_link_keeps_what_it_names() {
    let base = fresh("linked-root");
    let (themes, elsewhere, to) = (base.join("themes"), base.join("elsewhere"), base.join("to"));
    put(&elsewhere, "night/theme.css", ":root {}");
    put(&elsewhere, "notes.txt", "mine");
    link_folder(&elsewhere, &themes);
    assert!(themes.is_dir() && !is_folder(&themes));
    // As it is, and as the setting keeps one written with a separator at its end, where Unix
    // follows the link.
    let mut typed = themes.clone().into_os_string();
    typed.push(std::path::MAIN_SEPARATOR_STR);
    for from in [&themes, &PathBuf::from(typed)] {
        assert!(!is_folder(from), "{}", from.display());
        assert!(move_data(from, &to, true, false, || Ok(())).unwrap_err().contains("is a link"));
    }
    assert_eq!(text(elsewhere.join("night/theme.css")), ":root {}");
    assert_eq!(text(elsewhere.join("notes.txt")), "mine");
    assert!(themes.is_dir() && !to.exists());
    let _clean = std::fs::remove_dir_all(&base);
}

/// A theme folder that is a link stays where it is when the folder moves, and what it points
/// at is never touched; the rest moves.
#[cfg(unix)]
#[test]
fn a_linked_theme_stays_where_it_is_when_the_folder_moves() {
    let base = std::env::temp_dir().join(format!("suhina-data-link-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&base);
    let (themes, elsewhere) = (base.join("themes"), base.join("elsewhere"));
    std::fs::create_dir_all(themes.join("night")).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(themes.join("night/theme.css"), ":root {}").unwrap();
    std::fs::write(elsewhere.join("theme.css"), ":root {}").unwrap();
    std::os::unix::fs::symlink(&elsewhere, themes.join("linked")).unwrap();
    let moved = base.join("moved");
    let Moved { backup, .. } = move_data(&themes, &moved, true, false, || Ok(())).unwrap();
    assert!(moved.join("night/theme.css").is_file() && backup.join("night/theme.css").is_file());
    assert!(!themes.join("night").exists(), "what was copied leaves");
    assert!(std::fs::symlink_metadata(themes.join("linked")).is_ok_and(|m| m.file_type().is_symlink()));
    assert!(elsewhere.join("theme.css").is_file(), "the linked folder is never touched");
    // The whole data folder: the link stays in its themes folder, which stays for it.
    let data = base.join("data");
    std::fs::create_dir_all(data.join("themes")).unwrap();
    std::fs::write(data.join("settings.txt"), "theme = night\n").unwrap();
    std::os::unix::fs::symlink(&elsewhere, data.join("themes/linked")).unwrap();
    std::fs::write(elsewhere.join("keys.json"), "{}").unwrap();
    std::os::unix::fs::symlink(elsewhere.join("keys.json"), data.join("keymap.json")).unwrap();
    move_data(&data, &base.join("data-moved"), false, true, || Ok(())).unwrap();
    assert!(!data.join("settings.txt").exists());
    assert!(data.join("keymap.json").is_file(), "a linked file stays, as a linked folder does");
    assert!(std::fs::symlink_metadata(data.join("themes/linked")).is_ok_and(|m| m.file_type().is_symlink()));
    assert!(elsewhere.join("theme.css").is_file());
    let _clean = std::fs::remove_dir_all(&base);
}
