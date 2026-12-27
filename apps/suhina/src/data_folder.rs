// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where Suhina keeps its data when the person has chosen a folder of their own (Settings ›
//! Projects and backups › Settings folder). The settings live in that folder, so the choice
//! cannot be one of them: a small file in the default folder, `data-location.txt`, names it.

use std::path::{Path, PathBuf};

/// The file in the default data folder that names the folder in use, and the folder it names:
/// the CLI reads the same (`suhina_plugins::library::data_folder`).
pub use suhina_plugins::library::{DATA_POINTER as POINTER, pointed_data_folder as pointed};
/// The files that move with the folder: the settings, keys, recent projects and the browser's
/// library. What else is there stays: the window's storage and [`POINTER`] belong to the default
/// folder.
const FILES: &[&str] = &["settings.txt", "keymap.json", "recent.txt", "browser.json"];
/// The folders that move with it: the themes, the library's indexes with the sample map's analysis
/// and the kinds set by hand, the backups of projects never saved, and the crash files.
const FOLDERS: &[&str] = &["themes", "library", suhina_session::backup::SETTINGS_SUBFOLDER, crate::CRASHES_FOLDER];
const EXTENSIONS: &str = "extensions";
/// The frozen tracks' files (`docs/spec/track-freeze.md` › The cache): gigabytes that are rendered
/// again when they are missing, so they move without a backup and never stop the rest.
const FREEZE: &str = "freeze";
/// The most files and folders a copy walks, so a wrong folder cannot keep it busy.
const MAX_ENTRIES: usize = 20_000;

/// Points `default` at `folder` from the next start, or back at itself with `None`.
pub fn point(default: &Path, folder: Option<&Path>) -> Result<(), String> {
    let pointer = default.join(POINTER);
    match folder {
        Some(folder) => {
            // Whole or not at all: a write that fails leaves the folder it named before.
            suhina_fs::write_atomic(&pointer, folder.display().to_string())
                .map_err(|e| format!("could not write {}: {e}", pointer.display()))
        }
        None => match std::fs::remove_file(&pointer) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("could not remove {}: {e}", pointer.display()))
            }
            _ => Ok(()),
        },
    }
}

/// What a move did.
#[derive(Debug)]
pub struct Moved {
    /// The folder the backup is in, beside the old one.
    pub backup: PathBuf,
    /// How many files were copied into the new folder.
    pub files: usize,
    /// Why something could not be taken out of the old folder, where a copy of it stays.
    pub left: Option<String>,
}

/// Moves Suhina's data ([`FILES`], [`FOLDERS`] and the frozen tracks' files; `only_themes` for the
/// themes folder alone; the extension store rides too when `extensions_rides`: the store is
/// the settings folder's own, and an independent `SUHINA_EXTENSIONS` root keeps its place)
/// from `from` into `to`: a backup of it is made first, beside `from`
/// (`<name>-backup-<date and time>`), then it is copied into `to`, keeping what `to` has
/// already. `switch` then puts the new folder in use, and only once it has is anything taken out
/// of `from`: an error leaves `from` whole and in use. Nothing may write in `from` meanwhile.
pub fn move_data(
    from: &Path,
    to: &Path,
    only_themes: bool,
    extensions_rides: bool,
    switch: impl FnOnce() -> Result<(), String>,
) -> Result<Moved, String> {
    if from == to || to.starts_with(from) {
        return Err(format!("{} is inside the folder it would move from", to.display()));
    }
    let stamp = suhina_session::backup::file_stamp_now();
    let name = from.file_name().map_or_else(|| "suhina".into(), |n| n.to_string_lossy().into_owned());
    let backup = from.with_file_name(format!("{name}-backup-{stamp}"));
    // Links (a theme folder that is a junction or symlink elsewhere) are not copied, so they stay
    // where they are: nothing is taken out of `from` that `to` and the backup do not hold.
    let mut links = Vec::new();
    if only_themes {
        copy_tree(from, &backup, &mut 0, &mut 0, &mut Vec::new())?;
        let mut files = 0;
        copy_tree(from, to, &mut files, &mut 0, &mut links)?;
        switch()?;
        return Ok(Moved { backup, files, left: remove_except(from, &links).err() });
    }
    let mut folders = FOLDERS.to_vec();
    if extensions_rides {
        folders.push(EXTENSIONS);
    }
    copy_over(from, &backup, &folders, &mut Vec::new())?;
    let files = copy_over(from, to, &folders, &mut links)?;
    switch()?;
    move_cache(&from.join(FREEZE), &to.join(FREEZE));
    // Everything is tried, so one file another program holds does not keep the rest here.
    let failed: Vec<String> = FILES
        .iter()
        .map(|name| from.join(name))
        .filter(|file| !links.contains(file))
        .map(|file| remove_file(&file))
        .chain(folders.iter().map(|name| remove_folder(&from.join(name), &links)))
        .filter_map(Result::err)
        .collect();
    Ok(Moved { backup, files, left: failed.into_iter().next() })
}

/// Copies [`FILES`] and `folders` from `from` into `to`, made first, leaving every file `to` has
/// already as it is, and adding to `links` each link it leaves where it is. Returns how many files
/// were copied.
fn copy_over(from: &Path, to: &Path, folders: &[&str], links: &mut Vec<PathBuf>) -> Result<usize, String> {
    std::fs::create_dir_all(to).map_err(|e| format!("could not make {}: {e}", to.display()))?;
    let (mut copied, mut seen) = (0, 0);
    for name in FILES {
        let file = from.join(name);
        if std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_symlink()) {
            links.push(file);
        } else {
            copied += copy_file(&file, &to.join(name))?;
        }
    }
    for name in folders {
        copy_tree(&from.join(name), &to.join(name), &mut copied, &mut seen, links)?;
    }
    Ok(copied)
}

/// Moves the files of the cache `from` into `to`, as far as it can: what does not move is made
/// again. A file still being written (its name starts with a dot) is left to its writer.
fn move_cache(from: &Path, to: &Path) {
    if !std::fs::symlink_metadata(from).is_ok_and(|m| m.is_dir()) || std::fs::create_dir_all(to).is_err() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(from) else { return };
    for entry in entries.flatten().take(MAX_ENTRIES) {
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        let ordinary = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file());
        if !ordinary || entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        // Renamed at once on the same drive, copied to another. A name `to` has already is the
        // same render.
        let there = std::fs::symlink_metadata(&target).is_ok();
        if !there && std::fs::rename(&path, &target).is_ok() {
            continue;
        }
        if there || copy_file(&path, &target).is_ok() {
            let _kept = std::fs::remove_file(&path);
        }
    }
    let _in_use = std::fs::remove_dir(from);
}

fn remove_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("could not remove {}: {e}", path.display())),
        _ => Ok(()),
    }
}

/// Removes `folder` with what is in it, keeping every path in `keep` and the folders that hold one.
/// A link in the folder's place stays.
fn remove_folder(folder: &Path, keep: &[PathBuf]) -> Result<(), String> {
    if !std::fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir()) {
        return Ok(());
    }
    remove_except(folder, keep)?;
    if keep.iter().any(|kept| kept.starts_with(folder)) {
        return Ok(());
    }
    std::fs::remove_dir(folder).map_err(|e| format!("could not remove {}: {e}", folder.display()))
}

/// Empties `folder`, keeping the folder itself and every path in `keep` (with the folders that
/// hold one); links are never followed.
fn remove_except(folder: &Path, keep: &[PathBuf]) -> Result<(), String> {
    let entries = std::fs::read_dir(folder).map_err(|e| format!("could not read {}: {e}", folder.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("could not read {}: {e}", folder.display()))?.path();
        if keep.iter().any(|kept| kept == &path) {
            continue;
        }
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
        let removed = if meta.is_dir() && keep.iter().any(|kept| kept.starts_with(&path)) {
            remove_except(&path, keep)?;
            continue;
        } else if meta.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        removed.map_err(|e| format!("could not remove {}: {e}", path.display()))?;
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> Result<usize, String> {
    let ordinary = std::fs::symlink_metadata(from).is_ok_and(|m| m.is_file());
    if !ordinary || std::fs::symlink_metadata(to).is_ok() {
        return Ok(0);
    }
    std::fs::copy(from, to).map(|_| 1).map_err(|e| {
        // Half a file would be kept as the new folder's own by the next try.
        let _gone = std::fs::remove_file(to);
        format!("could not copy {}: {e}", from.display())
    })
}

/// Copies the folder `from` into `to`. An entry it cannot read stops the copy, before anything
/// is removed; a link is not followed or copied, and is added to `links` to stay where it is.
fn copy_tree(
    from: &Path,
    to: &Path,
    copied: &mut usize,
    seen: &mut usize,
    links: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if !std::fs::symlink_metadata(from).is_ok_and(|m| m.is_dir()) {
        return Ok(());
    }
    std::fs::create_dir_all(to).map_err(|e| format!("could not make {}: {e}", to.display()))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("could not read {}: {e}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("could not read {}: {e}", from.display()))?;
        *seen += 1;
        if *seen > MAX_ENTRIES {
            return Err(format!("{} holds too many files to copy", from.display()));
        }
        let path = entry.path();
        let target = to.join(entry.file_name());
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
        if meta.is_dir() {
            copy_tree(&path, &target, copied, seen, links)?;
        } else if meta.is_file() {
            *copied += copy_file(&path, &target)?;
        } else {
            links.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
        assert_eq!(copy_over(&default, &chosen, FOLDERS, &mut Vec::new()), Ok(2));
        assert!(chosen.join("themes/night/theme.css").is_file());
        // What the chosen folder has already is kept.
        std::fs::write(chosen.join("settings.txt"), "theme = day\n").unwrap();
        assert_eq!(copy_over(&default, &chosen, FOLDERS, &mut Vec::new()), Ok(0));
        assert_eq!(std::fs::read_to_string(chosen.join("settings.txt")).unwrap(), "theme = day\n");
        assert_eq!(point(&default, Some(&chosen)), Ok(()));
        assert_eq!(pointed(&default), Some(chosen.clone()));
        assert_eq!(point(&default, None), Ok(()));
        assert_eq!(pointed(&default), None);
        // Moving: a backup beside the old folder, the files in the new one, none left behind.
        let moved = base.join("moved");
        let Moved { backup, files: count, .. } = move_data(&default, &moved, false, true, || Ok(())).unwrap();
        assert!(count >= 1 && backup.join("settings.txt").is_file() && moved.join("settings.txt").is_file());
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

    /// A folder that could not be put in use leaves the old one whole and in use, so the move can
    /// be tried again (#1010).
    #[test]
    fn a_move_that_cannot_switch_takes_nothing_out() {
        let base = std::env::temp_dir().join(format!("suhina-data-switch-{}", std::process::id()));
        let _gone = std::fs::remove_dir_all(&base);
        let (from, to) = (base.join("from"), base.join("to"));
        for file in ["browser.json", "backups/journal.json", "freeze/a.wav", "themes/night/theme.css"] {
            let path = from.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, file).unwrap();
        }
        let refused = move_data(&from, &to, false, true, || Err("no pointer".into()));
        assert_eq!(refused.unwrap_err(), "no pointer");
        for file in ["browser.json", "backups/journal.json", "freeze/a.wav", "themes/night/theme.css"] {
            assert!(from.join(file).is_file(), "{file} stays");
        }
        let moved = move_data(&from, &to, false, true, || Ok(())).unwrap();
        assert_eq!(moved.left, None);
        assert!(to.join("freeze/a.wav").is_file() && !moved.backup.join("freeze").exists(), "no backup of a cache");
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
}
