// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-setup-test-{name}-{}", std::process::id()));
    let _removed = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    dir
}

#[test]
fn an_installed_suhina_has_the_uninstaller_beside_it() {
    let dir = folder("installed");
    assert!(!installed(&dir), "an unpacked archive");
    std::fs::write(dir.join(UNINSTALLER), b"MZ").unwrap();
    assert!(installed(&dir));
    let _removed = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_folder_is_writable_when_a_file_can_be_made_in_it_and_the_try_leaves_nothing() {
    let dir = folder("writable");
    assert!(writable(&dir));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "the test file is gone");
    assert!(!writable(&dir.join("missing")), "a folder that is not there");
    // An installed Suhina in a folder of the user's own updates in place, on every system.
    std::fs::write(dir.join(UNINSTALLER), b"MZ").unwrap();
    assert!(!needed(&dir));
    let _removed = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_setup_is_told_the_folder_without_the_canonical_prefix() {
    assert_eq!(plain(Path::new(r"\\?\C:\Program Files\Suhina")), r"C:\Program Files\Suhina");
    assert_eq!(plain(Path::new(r"\\?\UNC\server\share\Suhina")), r"\\server\share\Suhina");
    assert_eq!(plain(Path::new(r"D:\Audio\Suhina")), r"D:\Audio\Suhina");
}

#[test]
fn the_setup_runs_quietly_for_all_users_in_the_same_folder_and_starts_suhina_again() {
    let line = arguments(Path::new(r"\\?\C:\Program Files\Suhina"));
    assert_eq!(
        line.to_str(),
        Some(r#"/SILENT /SUPPRESSMSGBOXES /NORESTART /ALLUSERS /RELAUNCH=1 /DIR="C:\Program Files\Suhina""#)
    );
}

#[test]
fn nothing_waits_until_a_setup_was_downloaded() {
    assert!(!waiting());
    assert_eq!(start(), Ok(false), "the caller starts Suhina itself");
}

#[cfg(windows)]
#[test]
fn a_held_setup_can_be_read_but_not_changed_or_deleted() {
    let dir = folder("held");
    let setup = dir.join(FILE);
    std::fs::write(&setup, b"MZ checked").unwrap();
    let held = hold(&setup).unwrap();
    assert_eq!(std::fs::read(&setup).unwrap(), b"MZ checked", "reading, and so running, still works");
    assert!(std::fs::write(&setup, b"MZ swapped").is_err(), "no other program writes to it");
    assert!(std::fs::remove_file(&setup).is_err(), "or deletes it");
    assert!(std::fs::rename(&setup, dir.join("moved.exe")).is_err(), "or moves it aside");
    drop(held);
    assert!(std::fs::remove_file(&setup).is_ok(), "free again once let go");
    let _removed = std::fs::remove_dir_all(&dir);
}
