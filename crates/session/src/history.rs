// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! [`History`]: a session's undo and redo, and what tells a change from an unsaved one.

use std::path::PathBuf;

use suhina_model::Project;

/// One file a project edit changed outside the project, kept with its undo step so undo and
/// redo keep the library file in step with the project.
#[derive(Clone, Debug)]
pub(crate) struct DiskChange {
    pub(crate) path: PathBuf,
    /// The file's bytes before the edit; `None` when it did not exist.
    pub(crate) before: Option<Vec<u8>>,
    /// The file's bytes after the edit.
    pub(crate) after: Vec<u8>,
}

impl DiskChange {
    fn write(&self, after: bool) -> std::io::Result<()> {
        if after {
            return suhina_fs::write_atomic(&self.path, &self.after);
        }
        match &self.before {
            Some(bytes) => suhina_fs::write_atomic(&self.path, bytes),
            None => match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        }
    }
}

/// Whether the file at `path` is exactly `expected` (`None` when it does not exist), without
/// reading more than the expected bytes. Other read failures are returned so a permission or I/O
/// problem is reported rather than treated as a mismatch.
fn current_matches(path: &std::path::Path, expected: Option<&[u8]>) -> Result<bool, String> {
    match expected {
        Some(bytes) => match suhina_fs::read_plain(path, bytes.len()) {
            Ok(current) => Ok(current == bytes),
            Err(suhina_fs::ReadError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(suhina_fs::ReadError::Io(error)) => Err(format!("{}: {error}", path.display())),
            Err(suhina_fs::ReadError::NotAFile | suhina_fs::ReadError::TooLarge(_)) => Ok(false),
        },
        None => match std::fs::metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
            Ok(_) => Ok(false),
            Err(error) => Err(format!("{}: {error}", path.display())),
        },
    }
}

/// Applies the `after` state of each change, or restores its `before` state; refuses the whole
/// batch before touching any file when a file is not in the state the step left it in (another
/// open project or tab changed that library file), and puts earlier writes back on failure.
pub(crate) fn apply_disk_changes(changes: &[DiskChange], after: bool) -> Result<(), String> {
    for change in changes {
        let expected = if after { change.before.as_deref() } else { Some(change.after.as_slice()) };
        if !current_matches(&change.path, expected)? {
            let action = if after { "redo" } else { "undo" };
            return Err(format!(
                "{} changed outside this project's history; the {action} was refused and the history step kept",
                change.path.display()
            ));
        }
    }
    for (index, change) in changes.iter().enumerate() {
        if let Err(error) = change.write(after) {
            for done in changes[..index].iter().rev() {
                let _ = done.write(!after);
            }
            return Err(format!("{}: {error}", change.path.display()));
        }
    }
    Ok(())
}

/// One undo step: the project and the outside files before an edit.
pub(crate) struct Step {
    pub(crate) project: Project,
    pub(crate) disk: Vec<DiskChange>,
}

/// The steps a session can go back and forward through, and how they were made.
#[derive(Default)]
pub(crate) struct History {
    /// Counts changes to the project (edits, undo, redo), and the count when it was last saved.
    pub(crate) changes: u64,
    pub(crate) saved_at: u64,
    pub(crate) undo: Vec<Step>,
    pub(crate) redo: Vec<Step>,
    /// How many undo steps were ever made (not undone or redone ones): a new step is told apart
    /// from one added to an open gesture, also once the oldest step goes at the limit.
    pub(crate) made: u64,
    /// The open gesture (#1146): the id a drag's caller picked, whose calls make the undo step
    /// on top. `history.endGesture`, any other edit, a call with another gesture, undo and redo
    /// end it.
    pub(crate) gesture: Option<Gesture>,
}

/// An open gesture.
pub(crate) struct Gesture {
    pub(crate) id: String,
    /// The gesture's last change, when a command whose calls replace each other made it.
    pub(crate) replacing: Option<Replacing>,
}

/// The last change of an open gesture, by a command whose calls replace each other
/// ([`crate::commands::Policy::gesture_replaces`]): the next call of the same command on the same
/// target starts from `base`, so it replaces the last; a call of anything else adds to the step
/// and leaves what the gesture changed before.
pub(crate) struct Replacing {
    pub(crate) command: &'static str,
    /// The call's parameters but the gesture and those it changes live.
    pub(crate) target: serde_json::Value,
    /// The project just before the first call of this run of calls.
    pub(crate) base: Project,
}
