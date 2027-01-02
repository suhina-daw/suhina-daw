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

/// Whether `path` is a folder itself, not a link to one: what a link names is never moved.
pub fn is_folder(path: &Path) -> bool {
    // With a separator at its end Unix follows a link, so the path is asked about without it.
    let path: PathBuf = path.components().collect();
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// What a move did.
#[derive(Debug)]
pub struct Moved {
    /// The folder the backup is in, beside the old one.
    pub backup: PathBuf,
    /// Each file copied into the new folder: where it was, and where it is now.
    pub files: Vec<(PathBuf, PathBuf)>,
    /// Why something could not be taken out of the old folder, where a copy of it stays.
    pub left: Option<String>,
}

/// Moves Suhina's data ([`FILES`], [`FOLDERS`] and the frozen tracks' files; `only_themes` for the
/// themes folder alone; the extension store rides too when `extensions_rides`: the store is
/// the settings folder's own, and an independent `SUHINA_EXTENSIONS` root keeps its place)
/// from `from` into `to`: a backup of it is made first, beside `from`
/// (`<name>-backup-<date and time>`), then it is copied into `to`, keeping what `to` has
/// already, and the backups' journal there names them where they are now. `switch` then puts the
/// new folder in use, and only once it has is anything taken out of `from`: an error leaves
/// `from` whole and in use, and takes what this move made in `to` out again, so the next try
/// does not take old copies for the folder's own. Nothing may write in `from` meanwhile.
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
    if only_themes && !is_folder(from) {
        return Err(format!("{} is a link or not there, so nothing in it moves", from.display()));
    }
    let stamp = suhina_session::backup::file_stamp_now();
    let name = from.file_name().map_or_else(|| "suhina".into(), |n| n.to_string_lossy().into_owned());
    let backup = from.with_file_name(format!("{name}-backup-{stamp}"));
    let mut folders = FOLDERS.to_vec();
    if extensions_rides {
        folders.push(EXTENSIONS);
    }
    let copy = |to: &Path, made: &mut Copied| {
        if only_themes { copy_tree(from, to, made) } else { copy_over(from, to, &folders, made) }
    };
    let mut saved = Copied::default();
    if let Err(error) = copy(&backup, &mut saved) {
        return Err(saved.take_back(error));
    }
    let mut made = Copied::default();
    let mut done = copy(to, &mut made);
    if done.is_ok() && !only_themes {
        done = move_journal(from, to, &mut made);
    }
    if let Err(error) = done.and_then(|()| switch()) {
        return Err(made.take_back(error));
    }
    let Copied { files, links, .. } = made;
    if only_themes {
        return Ok(Moved { backup, files, left: remove_except(from, &links).err() });
    }
    // Everything is tried, so one file another program holds does not keep the rest here.
    let failed: Vec<String> = FILES
        .iter()
        .map(|name| from.join(name))
        .filter(|file| !links.contains(file))
        .map(|file| remove_file(&file))
        .chain(folders.iter().map(|name| remove_folder(&from.join(name), &links)))
        .chain(std::iter::once(move_cache(&from.join(FREEZE), &to.join(FREEZE))))
        .filter_map(Result::err)
        .collect();
    Ok(Moved { backup, files, left: failed.into_iter().next() })
}

/// What a copy made, to take back when the move fails.
#[derive(Debug, Default)]
struct Copied {
    /// Each file copied: where it is, and where its copy went.
    files: Vec<(PathBuf, PathBuf)>,
    /// The folders made, each after the one it is in.
    folders: Vec<PathBuf>,
    /// The backups' journal the new folder had, as it was before this move's entries joined it.
    journal: Option<(PathBuf, Vec<u8>)>,
    /// Links (a theme folder that is a junction or symlink elsewhere) are not copied, so they stay
    /// where they are: nothing is taken out of the old folder that the new one and the backup do
    /// not hold.
    links: Vec<PathBuf>,
    /// The files and folders looked at, up to [`MAX_ENTRIES`].
    seen: usize,
}

impl Copied {
    /// Makes `folder` and the folders it is in, noting the ones that were not there.
    fn make_folder(&mut self, folder: &Path) -> Result<(), String> {
        let missing: Vec<PathBuf> = folder.ancestors().take_while(|f| !f.exists()).map(Path::to_path_buf).collect();
        self.folders.extend(missing.into_iter().rev());
        std::fs::create_dir_all(folder).map_err(|e| format!("could not make {}: {e}", folder.display()))
    }

    /// Copies the file `from` to `to` ([`copy_file`]), or a backup whose name is taken there beside
    /// the one that has it.
    fn copy(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        let to = suhina_session::backup::moved_place(to)?;
        if copy_file(from, &to)? {
            self.files.push((from.to_path_buf(), to));
        }
        Ok(())
    }

    /// Takes out what was copied and made, and nothing that was there before, after `error`.
    /// Returns the error, with what could not be taken out.
    fn take_back(self, error: String) -> String {
        let journal = self.journal.map(|(path, before)| {
            suhina_fs::write_atomic(&path, before).map_err(|e| format!("could not restore {}: {e}", path.display()))
        });
        let files: Vec<_> = self.files.iter().map(|(_, copy)| remove_file(copy)).collect();
        for folder in self.folders.iter().rev() {
            // One that holds something else by now stays.
            let _in_use = std::fs::remove_dir(folder);
        }
        match journal.into_iter().chain(files).find_map(Result::err) {
            Some(left) => format!("{error}; the new folder keeps copies: {left}"),
            None => error,
        }
    }
}

/// Copies [`FILES`] and `folders` from `from` into `to`, made first, leaving every file `to` has
/// already as it is.
fn copy_over(from: &Path, to: &Path, folders: &[&str], made: &mut Copied) -> Result<(), String> {
    made.make_folder(to)?;
    for name in FILES {
        let file = from.join(name);
        if std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_symlink()) {
            made.links.push(file);
        } else {
            made.copy(&file, &to.join(name))?;
        }
    }
    for name in folders {
        copy_tree(&from.join(name), &to.join(name), made)?;
    }
    Ok(())
}

/// Writes the journal of the backups copied into `to`, before the new folder is in use: it keeps
/// the entries `to` had, and names the backups of `from` where they are now.
fn move_journal(from: &Path, to: &Path, made: &mut Copied) -> Result<(), String> {
    use suhina_session::backup::{JOURNAL, SETTINGS_SUBFOLDER, merged_journal};
    let (from, to) = (from.join(SETTINGS_SUBFOLDER), to.join(SETTINGS_SUBFOLDER));
    let Some(text) = merged_journal(&from, &to, &made.files)? else { return Ok(()) };
    let journal = to.join(JOURNAL);
    if !made.files.iter().any(|(_, copy)| *copy == journal) {
        let before = std::fs::read(&journal).map_err(|e| format!("could not read {}: {e}", journal.display()))?;
        made.journal = Some((journal.clone(), before));
    }
    suhina_fs::write_atomic(&journal, text).map_err(|e| format!("could not write {}: {e}", journal.display()))
}

/// Moves the files of the cache `from` into `to`, as far as it can: what does not move is made
/// again, and stays where it is. Returns why the first of those stayed. A file still being written
/// (its name starts with a dot) is left to its writer.
fn move_cache(from: &Path, to: &Path) -> Result<(), String> {
    if !is_folder(from) {
        return Ok(());
    }
    std::fs::create_dir_all(to).map_err(|e| format!("could not make {}: {e}", to.display()))?;
    let unread = |e: std::io::Error| format!("could not read {}: {e}", from.display());
    let mut moved = Ok(());
    for (n, entry) in std::fs::read_dir(from).map_err(unread)?.enumerate() {
        if n >= MAX_ENTRIES {
            moved = moved.and(Err(format!("{} holds too many files to move", from.display())));
            break;
        }
        moved = moved.and(entry.map_err(unread).and_then(|entry| {
            let (path, target) = (entry.path(), to.join(entry.file_name()));
            let ordinary = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file());
            if !ordinary || entry.file_name().to_string_lossy().starts_with('.') {
                return Ok(());
            }
            // Renamed at once on the same drive, copied to another. A name `to` has already is the
            // same render.
            let there = std::fs::symlink_metadata(&target).is_ok();
            if !there && std::fs::rename(&path, &target).is_ok() {
                return Ok(());
            }
            copy_file(&path, &target)?;
            remove_file(&path)
        }));
    }
    let _in_use = std::fs::remove_dir(from);
    moved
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
    if !is_folder(folder) {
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

/// Copies the file `from` to `to`, unless `to` has one already, which is kept. Returns whether it
/// was copied. A folder in the file's place is an error: Suhina could not use the file there.
fn copy_file(from: &Path, to: &Path) -> Result<bool, String> {
    let Some(meta) = std::fs::symlink_metadata(from).ok().filter(std::fs::Metadata::is_file) else {
        return Ok(false);
    };
    if to.is_dir() {
        return Err(format!("could not copy {}: {} is a folder", from.display(), to.display()));
    }
    if std::fs::symlink_metadata(to).is_ok() {
        return Ok(false);
    }
    std::fs::copy(from, to).map_err(|e| {
        // Half a file would be kept as the new folder's own by the next try.
        let _gone = std::fs::remove_file(to);
        format!("could not copy {}: {e}", from.display())
    })?;
    // A backup is offered by when it was written, and the oldest are cleaned up; some systems
    // give a copy the time it was made.
    if let (Ok(modified), Ok(copy)) = (meta.modified(), std::fs::File::options().write(true).open(to)) {
        let _untimed = copy.set_modified(modified);
    }
    Ok(true)
}

/// Copies the folder `from` into `to`. An entry it cannot read stops the copy, before anything
/// is removed; a link is not followed or copied, and stays where it is.
fn copy_tree(from: &Path, to: &Path, made: &mut Copied) -> Result<(), String> {
    if !is_folder(from) {
        return Ok(());
    }
    made.make_folder(to)?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("could not read {}: {e}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("could not read {}: {e}", from.display()))?;
        made.seen += 1;
        if made.seen > MAX_ENTRIES {
            return Err(format!("{} holds too many files to copy", from.display()));
        }
        let path = entry.path();
        let target = to.join(entry.file_name());
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
        if meta.is_dir() {
            copy_tree(&path, &target, made)?;
        } else if meta.is_file() {
            made.copy(&path, &target)?;
        } else {
            made.links.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "data_folder_tests.rs"]
mod tests;
