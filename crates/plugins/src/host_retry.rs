// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A Windows cancellation belongs to the host executable. Only the desktop live rack
//! can ask to try it again. The prompt runs without the shared host lock.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use super::{Launch, PluginError, bridge, lock};

/// Classify only errors from creating the process. A canceled pipe operation or a
/// plug-in's own error must never cause a Windows launch question.
pub(super) fn spawn_error(host: &Path, error: std::io::Error, windows: bool) -> PluginError {
    match (windows, error.raw_os_error()) {
        (true, Some(1223)) => PluginError::LaunchCanceled,
        (true, Some(4551)) => PluginError::LaunchBlocked(host.to_owned(), error),
        _ => PluginError::Io(error),
    }
}

static HOSTS: OnceLock<[Retry; 2]> = OnceLock::new();

/// Kept with the desktop settings, including backups made when moving them.
pub const HOST_RETRY_MARKERS: [&str; 2] = ["suhina-plugin-host.exe.canceled", "suhina-plugin-host-32.exe.canceled"];

/// Installed once by the Windows desktop app. The callback runs on a live start worker.
pub fn set_host_retry_prompt(folder: Option<PathBuf>, prompt: fn(&str) -> bool) {
    HOSTS.get_or_init(|| hosts(folder.as_deref(), prompt));
}

fn hosts(folder: Option<&Path>, prompt: fn(&str) -> bool) -> [Retry; 2] {
    HOST_RETRY_MARKERS
        .map(|marker| Retry::new(marker.trim_end_matches(".canceled"), folder.map(|dir| dir.join(marker)), prompt))
}

/// Keep marker writes on one side of the settings move. Never wait here for a dialog
/// or process creation. The move itself backs up and copies both files.
pub fn move_host_retry_folder<T, E>(to: &Path, move_folder: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    let Some(hosts) = HOSTS.get() else { return move_folder() };
    move_markers(hosts, to, move_folder)
}

fn move_markers<T, E>(hosts: &[Retry; 2], to: &Path, move_folder: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    let mut states = hosts.each_ref().map(|host| lock(&host.state));
    let result = move_folder();
    for (state, name) in states.iter_mut().zip(HOST_RETRY_MARKERS) {
        if result.is_ok() {
            let path = to.join(name);
            if path.is_file() && !state.cleanup {
                state.pending.get_or_insert_with(Question::default);
            }
            state.marker = Some(path);
        }
        // A failed pointer write may have left the original folder without its marker.
        if state.pending.is_some() {
            state.persist();
        } else if state.cleanup {
            state.clear_marker();
        }
    }
    result
}

pub(super) fn for_launch(launch: &Launch) -> Option<&'static Retry> {
    select(HOSTS.get()?, &launch.host, &launch.plugin)
}

fn select<'a>(hosts: &'a [Retry; 2], host: &Path, spec: &str) -> Option<&'a Retry> {
    if !spec.starts_with("vst2:") && !spec.starts_with("vst3:") {
        return None;
    }
    let bridged = host.file_stem().is_some_and(|stem| stem == bridge::HOST_STEM);
    Some(&hosts[usize::from(bridged)])
}

// A question is shared by the live workers that see it, even while the dialog is open.
type Question = Arc<OnceLock<bool>>;

pub(super) struct Retry {
    name: &'static str,
    prompt: fn(&str) -> bool,
    state: Mutex<State>,
    spawning: Mutex<()>,
}

struct State {
    marker: Option<PathBuf>,
    pending: Option<Question>,
    cleanup: bool,
}

impl State {
    fn persist(&mut self) {
        self.cleanup = false;
        if let Some(path) = &self.marker {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(e) = std::fs::File::create_new(path)
                && e.kind() != std::io::ErrorKind::AlreadyExists
            {
                eprintln!("Could not record a canceled plug-in host start at {}: {e}", path.display());
            }
        }
    }

    fn clear_marker(&mut self) {
        self.cleanup = false;
        if let Some(path) = &self.marker
            && let Err(e) = std::fs::remove_file(path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("Could not remove the plug-in host retry marker {}: {e}", path.display());
            self.cleanup = true;
        }
    }
}

impl Retry {
    fn new(name: &'static str, marker: Option<PathBuf>, prompt: fn(&str) -> bool) -> Self {
        let pending = marker.as_ref().is_some_and(|path| path.is_file()).then(Question::default);
        Self { name, prompt, state: Mutex::new(State { marker, pending, cleanup: false }), spawning: Mutex::new(()) }
    }

    fn cancel(&self) {
        let mut state = lock(&self.state);
        if state.pending.is_none() {
            state.pending = Some(Question::default());
            state.persist();
        }
    }

    fn ask(&self, question: &Question) -> Result<(), PluginError> {
        let allowed = *question.get_or_init(|| (self.prompt)(self.name));
        let mut state = lock(&self.state);
        // An answer to an older question must leave a newer cancellation alone.
        if state.pending.as_ref().is_some_and(|current| Arc::ptr_eq(current, question)) {
            if allowed {
                state.pending = None;
                state.clear_marker();
            } else {
                state.pending = Some(Question::default());
            }
        }
        if allowed { Ok(()) } else { Err(PluginError::LaunchCanceled) }
    }
}

/// A live start must publish a cancellation before another group using this executable can
/// spawn. Release the reservation as soon as the OS answers, before the handshake or load.
pub(super) struct Permit<'a>(Option<(&'a Retry, MutexGuard<'a, ()>)>);

impl Permit<'_> {
    pub(super) fn spawn<T>(self, start: impl FnOnce() -> Result<T, PluginError>) -> Result<T, PluginError> {
        let result = start();
        if let Some((retry, _guard)) = self.0
            && matches!(result, Err(PluginError::LaunchCanceled))
        {
            retry.cancel();
        }
        result
    }
}

/// Check again after waiting for the group and the executable. Never hold either lock
/// across the prompt, and never rely on an answer given before a later cancellation.
pub(super) fn begin<'g, 'r, T>(
    group: &'g Mutex<T>,
    retry: Option<&'r Retry>,
) -> Result<(MutexGuard<'g, T>, Permit<'r>), PluginError> {
    reserve(group, lock(group), retry)
}

/// A restart already holds the group while it retires the old instance. Reserve process
/// creation only after that work, rechecking for cancellations in other groups.
pub(super) fn reserve<'g, 'r, T>(
    group: &'g Mutex<T>,
    mut locked: MutexGuard<'g, T>,
    retry: Option<&'r Retry>,
) -> Result<(MutexGuard<'g, T>, Permit<'r>), PluginError> {
    let Some(retry) = retry else { return Ok((locked, Permit(None))) };
    loop {
        let question = {
            let guard = lock(&retry.spawning);
            let mut state = lock(&retry.state);
            if state.cleanup {
                state.clear_marker();
            }
            let Some(question) = state.pending.clone() else {
                return Ok((locked, Permit(Some((retry, guard)))));
            };
            question
        };
        drop(locked);
        retry.ask(&question)?;
        locked = lock(group);
    }
}

#[cfg(test)]
#[path = "host_retry_tests.rs"]
mod tests;
