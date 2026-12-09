// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests against corpus series 7, the local, uncommitted automation sets
//! (`corpus/automation/300-base Project`, `docs/spec/als-corpus.md` › Arrangement automation).
//! Run with `cargo test -p suhina-als --features corpus --test corpus_automation`.
#![cfg(feature = "corpus")]
#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;

use suhina_als::{Import, read_file};
use suhina_model::{AutomationLane, Channel};

fn open(name: &str) -> Import {
    let path: PathBuf =
        [env!("CARGO_MANIFEST_DIR"), "..", "..", "corpus", "automation", "300-base Project", &format!("{name}.als")]
            .iter()
            .collect();
    assert!(path.exists(), "{} is missing; author series 7 first (docs/spec/als-corpus.md)", path.display());
    read_file(&path).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The set's one audio track's channel.
fn audio(import: &Import) -> Channel {
    let track = import.project.tracks.iter().find(|t| t.content.audio).unwrap();
    import.project.channels.iter().find(|c| Some(c.id) == track.channel).unwrap().clone()
}

fn points(lanes: &[AutomationLane], param: &str) -> Vec<(f64, f64)> {
    lanes.iter().find(|l| l.param == param).unwrap().points.iter().map(|p| (p.beat, p.value)).collect()
}

#[test]
fn every_arrangement_automation_file_imports() {
    for name in [
        "300-base",
        "301-volume-two-points",
        "302-volume-third-point",
        "303-volume-curve",
        "304-pan",
        "305-track-activator",
        "306-send",
        "307-device-gain",
        "308-device-switch",
        "309-device-choice",
        "310-main-volume",
        "311-tempo",
        "312-overridden",
        "313-re-enabled",
        "314-volume-cleared",
        "315-eq-type",
    ] {
        open(name);
    }
}

#[test]
fn mixer_envelopes_become_the_channels_lanes() {
    assert!(audio(&open("300-base")).automation.is_empty());
    assert_eq!(points(&audio(&open("301-volume-two-points")).automation, "volume"), [(0.0, 1.0), (8.0, 0.251188606)]);
    assert_eq!(points(&audio(&open("302-volume-third-point")).automation, "volume")[2], (12.0, 0.0));
    let curve = audio(&open("303-volume-curve")).lane("volume").unwrap().points[0].curve;
    assert_eq!(curve.to_array(), [0.1015625, 0.6953125, 0.3046875, 0.8984375]);
    assert_eq!(points(&audio(&open("304-pan")).automation, "pan"), [(0.0, -1.0), (8.0, 1.0)]);
    let switched = audio(&open("305-track-activator"));
    assert_eq!(points(&switched.automation, "mute"), [(4.0, 0.0), (4.0, 1.0), (8.0, 1.0), (8.0, 0.0)]);
    let send = open("306-send");
    assert!(send.warnings.iter().any(|w| w.contains("a send")), "{:?}", send.warnings);
}

#[test]
fn utility_envelopes_become_the_devices_lanes() {
    let utility = audio(&open("309-device-choice")).devices[0].clone();
    assert!((points(&utility.automation, "gain")[1].1 + 12.0).abs() < 1e-6);
    assert_eq!(points(&utility.automation, "mono"), [(4.0, 0.0), (4.0, 1.0)]);
    // Live: 0 Left, 1 Stereo. Suhina: 0 Stereo, 1 Left.
    assert_eq!(points(&utility.automation, "channel"), [(0.0, 0.0), (8.0, 0.0), (8.0, 1.0)]);
}

/// File 315: Bell, Low Shelf, Low Cut 48 and Low Cut 12, a bar each, as the band's Type and Slope.
#[test]
fn an_eqs_filter_type_becomes_its_type_and_slope_lanes() {
    let import = open("315-eq-type");
    assert!(import.warnings.is_empty(), "{:?}", import.warnings);
    let eq = audio(&import).devices[0].clone();
    let types = [(0.0, 2.0), (4.0, 2.0), (4.0, 1.0), (8.0, 1.0), (8.0, 0.0), (12.0, 0.0), (12.0, 0.0), (16.0, 0.0)];
    assert_eq!(points(&eq.automation, "a1Type"), types);
    assert_eq!(points(&eq.automation, "a1Slope"), [(8.0, 6.0), (12.0, 6.0), (12.0, 1.0), (16.0, 1.0)]);
}

#[test]
fn main_volume_tempo_and_a_fader_moved_over_its_lane() {
    let main = open("310-main-volume");
    let channel = main.project.channels.iter().find(|c| c.name == "Main").unwrap();
    assert_eq!(points(&channel.automation, "volume"), [(0.0, 1.0), (12.0, 0.5011872053)]);
    assert_eq!(open("311-tempo").project.transport.tempo_changes.len(), 1);
    // A fader moved over its automation is not saved: the lane plays, the moved value is kept.
    let overridden = audio(&open("312-overridden"));
    assert!(overridden.lane("volume").is_some_and(|l| l.enabled));
    assert!((overridden.volume - 0.7079458237).abs() < 1e-9);
    assert!(audio(&open("314-volume-cleared")).lane("volume").is_none());
}
