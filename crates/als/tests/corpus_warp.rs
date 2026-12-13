// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests against corpus series 13, the local, uncommitted warp mode sets
//! (`corpus/warp/900-base Project`, `docs/spec/als-corpus.md` › Series 13: warp modes).
//! Run with `cargo test -p suhina-als --features corpus --test corpus_warp`.
#![cfg(feature = "corpus")]
#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;

use suhina_als::{Import, read_file};
use suhina_model::{ClipAudio, SliceAt, SliceTail, StretchMode, WarpSettings};

fn open(name: &str) -> Import {
    let path: PathBuf =
        [env!("CARGO_MANIFEST_DIR"), "..", "..", "corpus", "warp", "900-base Project", &format!("{name}.als")]
            .iter()
            .collect();
    assert!(path.exists(), "{} is missing; author series 13 first (docs/spec/als-corpus.md)", path.display());
    read_file(&path).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The set's one arrangement audio clip.
fn audio(name: &str) -> (ClipAudio, Vec<String>) {
    let import = open(name);
    let clip = import.project.arrangement.lanes.iter().flat_map(|l| &l.clips).next().unwrap().audio.clone();
    (clip, import.warnings)
}

#[test]
fn each_mode_file_imports_its_mode_without_a_warp_warning() {
    for (name, mode) in [
        ("901-warp-on", StretchMode::Smooth),
        ("902-beats", StretchMode::Rhythmic),
        ("903-tones", StretchMode::Tonal),
        ("904-texture", StretchMode::Texture),
        ("905-repitch", StretchMode::Repitch),
        ("906-complex-pro", StretchMode::HighQuality),
    ] {
        let (clip, warnings) = audio(name);
        assert_eq!(clip.stretch, mode, "{name}");
        assert!(clip.warped, "{name}");
        assert!(warnings.iter().all(|w| !w.contains("warp mode") && !w.contains("formants")), "{name}: {warnings:?}");
    }
}

#[test]
fn each_settings_file_imports_its_setting() {
    let warp = |name: &str| audio(name).0.warp;
    let beats = WarpSettings { tail: SliceTail::BackAndForth, ..WarpSettings::default() };
    assert_eq!(warp("902-beats"), beats);
    assert_eq!(warp("907-beats-preserve-16th"), WarpSettings { slice: SliceAt::Sixteenth, ..beats });
    assert_eq!(warp("909-beats-loop-off"), WarpSettings { tail: SliceTail::Off, ..beats });
    assert_eq!(warp("910-beats-loop-forward"), WarpSettings { tail: SliceTail::Loop, ..beats });
    assert_eq!(warp("911-beats-envelope-50"), WarpSettings { envelope: 50.0, ..beats });
    assert_eq!(warp("903-tones").grain, 30.0);
    assert_eq!(warp("912-tones-grain-100").grain, 100.0);
    assert_eq!((warp("904-texture").grain, warp("904-texture").scatter), (65.0, 25.0));
    let texture = warp("913-texture-grain-100-flux-50");
    assert_eq!((texture.grain, texture.scatter), (100.0, 50.0));

    let (bar, warnings) = audio("908-beats-preserve-bar");
    assert_eq!(bar.warp.slice, SliceAt::Quarter);
    assert!(warnings.iter().any(|w| w.contains("slices every 1 bar")), "{warnings:?}");
}
