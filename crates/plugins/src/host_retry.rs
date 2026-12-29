// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A Windows cancellation belongs to the host executable. Only the desktop live rack
//! can ask to try it again, before taking the shared host lock.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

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

/// Installed once by the Windows desktop app. The callback runs on a live start worker.
pub fn set_host_retry_prompt(folder: Option<PathBuf>, prompt: fn(&str) -> bool) {
    HOSTS.get_or_init(|| {
        ["suhina-plugin-host.exe", "suhina-plugin-host-32.exe"].map(|name| {
            let marker = folder.as_ref().map(|dir| dir.join(format!("{name}.canceled")));
            Retry::new(name, marker, prompt)
        })
    });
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

/// Both the question and its record stay outside the host process lock.
pub(super) fn run<T>(retry: Option<&Retry>, start: impl FnOnce() -> Result<T, PluginError>) -> Result<T, PluginError> {
    let Some(retry) = retry else { return start() };
    let pending = lock(&retry.pending).clone();
    if let Some(question) = pending {
        retry.ask(&question)?;
    }
    let result = start();
    if matches!(result, Err(PluginError::LaunchCanceled)) {
        retry.cancel();
    }
    result
}

// Concurrent workers opening a project share one question and its answer.
type Question = Arc<OnceLock<bool>>;

pub(super) struct Retry {
    name: &'static str,
    marker: Option<PathBuf>,
    prompt: fn(&str) -> bool,
    pending: Mutex<Option<Question>>,
}

impl Retry {
    fn new(name: &'static str, marker: Option<PathBuf>, prompt: fn(&str) -> bool) -> Self {
        let canceled = marker.as_ref().is_some_and(|path| path.is_file());
        Self { name, marker, prompt, pending: Mutex::new(canceled.then(Question::default)) }
    }

    fn cancel(&self) {
        let mut pending = lock(&self.pending);
        if pending.is_some() {
            return;
        }
        *pending = Some(Question::default());
        // A read-only folder still leaves the question in memory for this run.
        if let Some(path) = &self.marker {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::File::create_new(path);
        }
    }

    fn ask(&self, question: &Question) -> Result<(), PluginError> {
        let allowed = *question.get_or_init(|| (self.prompt)(self.name));
        let mut pending = lock(&self.pending);
        // Only the first worker updates the marker. A later one must leave a new
        // cancellation alone, even if its own question got a yes.
        if pending.as_ref().is_some_and(|current| Arc::ptr_eq(current, question)) {
            if allowed {
                if let Some(path) = &self.marker {
                    let _ = std::fs::remove_file(path);
                }
                *pending = None;
            } else {
                *pending = Some(Question::default());
            }
        }
        if allowed { Ok(()) } else { Err(PluginError::LaunchCanceled) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Error;

    #[test]
    fn only_a_windows_process_creation_cancellation_sets_the_question() {
        let host = Path::new("suhina-plugin-host.exe");
        let failure = |code, windows| spawn_error(host, Error::from_raw_os_error(code), windows);
        assert!(matches!(failure(1223, true), PluginError::LaunchCanceled));
        assert!(matches!(failure(1223, false), PluginError::Io(_)));
        assert!(matches!(failure(5, true), PluginError::Io(_)));
        let retry = Retry::new("host", None, |_| false);
        let blocked = run(Some(&retry), || Err::<(), _>(failure(4551, true))).unwrap_err();
        assert!(matches!(blocked, PluginError::LaunchBlocked(..)));
        assert!(blocked.to_string().contains("Windows App Control blocked suhina-plugin-host.exe"));
        assert!(run(Some(&retry), || Ok(())).is_ok());
        let io = PluginError::from(Error::from_raw_os_error(1223));
        assert!(run(Some(&retry), || Err::<(), _>(io)).is_err());
        assert!(run(Some(&retry), || Ok(())).is_ok());
    }

    #[test]
    fn a_declined_retry_stays_pending_across_reopens_until_allowed() {
        let dir = std::env::temp_dir().join(format!("suhina-retry-{}", std::process::id()));
        let path = dir.join("host.canceled");
        let first = Retry::new("host", Some(path.clone()), |_| false);
        let failed = run(Some(&first), || Err::<(), _>(PluginError::LaunchCanceled));
        assert!(matches!(failed, Err(PluginError::LaunchCanceled)));
        assert!(path.exists());
        let next = Retry::new("host", Some(path.clone()), |_| false);
        for _ in 0..2 {
            assert!(matches!(run(Some(&next), || Ok(())), Err(PluginError::LaunchCanceled)));
        }
        assert!(path.exists());
        let allowed = Retry::new("host", Some(path.clone()), |name| name == "host");
        assert_eq!(run(Some(&allowed), || Ok(42)).unwrap(), 42);
        assert!(!path.exists());
        let reopened = Retry::new("host", Some(path), |_| false);
        assert!(run(Some(&reopened), || Ok(())).is_ok());
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn a_second_windows_cancellation_rearms_the_question_and_siblings_share_one_answer() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        let retry = Retry::new("host", None, |_| {
            ASKED.fetch_add(1, Ordering::Relaxed);
            true
        });
        retry.cancel();
        let sibling = lock(&retry.pending).clone().unwrap();
        let failed = run(Some(&retry), || Err::<(), _>(PluginError::LaunchCanceled));
        assert!(failed.is_err());
        assert!(retry.ask(&sibling).is_ok());
        assert_eq!(ASKED.load(Ordering::Relaxed), 1);
        assert!(run(Some(&retry), || Ok(())).is_ok());
        assert!(run(Some(&retry), || Ok(())).is_ok());
        assert_eq!(ASKED.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn vst2_and_vst3_share_the_question_only_for_the_same_host() {
        let hosts = [Retry::new("main", None, |_| false), Retry::new("bridge", None, |_| false)];
        let main = Path::new("suhina-plugin-host.exe");
        let bridge = Path::new("suhina-plugin-host-32.exe");
        select(&hosts, main, "vst2:a.dll#1").unwrap().cancel();
        assert!(run(select(&hosts, main, "vst3:b.vst3#2"), || Ok(())).is_err());
        assert!(run(select(&hosts, bridge, "vst2:a.dll#1"), || Ok(())).is_ok());
        assert!(select(&hosts, main, "clap:a.clap#1").is_none());
        assert!(select(&hosts, main, "faust:a.dsp").is_none());
    }
}
