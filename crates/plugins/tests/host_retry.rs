// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Exercise the desktop callback in a separate process, without Windows or a real VST.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use suhina_plugins::{Launch, Plugin, PluginError, set_host_retry_prompt};

#[test]
fn only_live_starts_ask_and_ok_reaches_the_normal_spawn() {
    static PROMPTS: AtomicUsize = AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!("suhina-live-retry-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let marker = folder.join("suhina-plugin-host.exe.canceled");
    std::fs::File::create_new(&marker).unwrap();
    set_host_retry_prompt(Some(folder.clone()), |name| {
        assert_eq!(name, "suhina-plugin-host.exe");
        PROMPTS.fetch_add(1, Ordering::Relaxed) == 1
    });
    let launch = Launch {
        host: folder.join("suhina-plugin-host.exe"),
        plugin: "vst3:absent.vst3#1".into(),
        channels: 2,
        max_frames: 64,
        sample_rate: 48000.0,
        timeout: Duration::from_secs(5),
        group: None,
        ara: None,
    };
    // A missing executable makes a real launch attempt distinguishable from Cancel.
    assert!(matches!(Plugin::start(launch.clone()), Err(PluginError::Io(_))));
    assert!(matches!(Plugin::start_background(launch.clone()), Err(PluginError::Io(_))));
    assert_eq!(PROMPTS.load(Ordering::Relaxed), 0);
    assert!(matches!(Plugin::start_live(launch.clone()), Err(PluginError::LaunchCanceled)));
    assert!(marker.is_file());
    assert!(
        matches!(Plugin::start_live(launch.clone()), Err(PluginError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound)
    );
    assert!(!marker.exists());
    assert!(matches!(Plugin::start_live(launch), Err(PluginError::Io(_))));
    assert_eq!(PROMPTS.load(Ordering::Relaxed), 2);
    std::fs::remove_dir(folder).unwrap();
}
