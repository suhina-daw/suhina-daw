// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::io::Error;

fn run<T>(retry: Option<&Retry>, start: impl FnOnce() -> Result<T, PluginError>) -> Result<T, PluginError> {
    let group = Mutex::new(());
    let (_group, permit) = begin(&group, retry)?;
    permit.spawn(start)
}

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
    let sibling = lock(&retry.state).pending.clone().unwrap();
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

#[test]
fn a_queued_start_observes_cancellation_and_asks_outside_the_group_lock() {
    static GROUP: Mutex<()> = Mutex::new(());
    let retry = Retry::new("host", None, |_| {
        assert!(GROUP.try_lock().is_ok());
        false
    });
    let (group, permit) = begin(&GROUP, Some(&retry)).unwrap();
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| matches!(begin(&GROUP, Some(&retry)), Err(PluginError::LaunchCanceled)));
        assert!(permit.spawn(|| Err::<(), _>(PluginError::LaunchCanceled)).is_err());
        assert!(lock(&retry.state).pending.is_some());
        drop(group);
        assert!(waiting.join().unwrap());
    });
}

#[test]
fn folder_changes_only_retarget_markers_after_success() {
    let dir = std::env::temp_dir().join(format!("suhina-retry-move-{}", std::process::id()));
    let (from, to) = (dir.join("from"), dir.join("to"));
    let hosts = hosts(Some(&from), |_| true);
    hosts[0].cancel();
    let marker = from.join(HOST_RETRY_MARKERS[0]);
    let failed = move_markers(&hosts, &to, || {
        std::fs::remove_file(&marker).unwrap();
        Err::<(), _>("pointer write failed")
    });
    assert!(failed.is_err() && marker.is_file());
    move_markers(&hosts, &to, || std::fs::rename(&from, &to)).unwrap();
    assert!(run(Some(&hosts[0]), || Ok(())).is_ok());
    assert!(!to.join(HOST_RETRY_MARKERS[0]).exists());
    for (host, name) in hosts.iter().zip(HOST_RETRY_MARKERS) {
        host.cancel();
        assert!(to.join(name).is_file() && !from.join(name).exists());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failed_marker_removal_keeps_approval_and_retries_cleanup() {
    let dir = std::env::temp_dir().join(format!("suhina-retry-cleanup-{}", std::process::id()));
    let marker = dir.join("host.canceled");
    let retry = Retry::new("host", Some(marker.clone()), |_| true);
    retry.cancel();
    std::fs::remove_file(&marker).unwrap();
    std::fs::create_dir(&marker).unwrap();
    assert!(run(Some(&retry), || Ok(())).is_ok());
    assert!(lock(&retry.state).pending.is_none());
    assert!(lock(&retry.state).cleanup);
    std::fs::remove_dir(&marker).unwrap();
    std::fs::File::create_new(&marker).unwrap();
    assert!(run(Some(&retry), || Ok(())).is_ok());
    assert!(!marker.exists());
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn a_restart_rechecks_for_cancellation_during_teardown() {
    let retry = Retry::new("host", None, |_| false);
    let group = Mutex::new(());
    let locked = begin(&group, Some(&retry)).unwrap().0;
    assert!(retry.spawning.try_lock().is_ok());
    assert!(run(Some(&retry), || Err::<(), _>(PluginError::LaunchCanceled)).is_err());
    assert!(matches!(reserve(&group, locked, Some(&retry)), Err(PluginError::LaunchCanceled)));
}
