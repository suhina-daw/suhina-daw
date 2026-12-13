// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests against corpus series 14, the local, uncommitted velocity range sets
//! (`corpus/velocity/1000-base Project`, `docs/spec/als-corpus.md` › Series 14).
//! Run with `cargo test -p suhina-als --features corpus --test corpus_velocity`.
#![cfg(feature = "corpus")]
#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;

use suhina_als::{Import, read_file};
use suhina_model::{LaneData, Note};

fn open(name: &str) -> Import {
    let path: PathBuf =
        [env!("CARGO_MANIFEST_DIR"), "..", "..", "corpus", "velocity", "1000-base Project", &format!("{name}.als")]
            .iter()
            .collect();
    assert!(path.exists(), "{} is missing; author series 14 first (docs/spec/als-corpus.md)", path.display());
    read_file(&path).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The notes of the arrangement clip on track `1-notes`.
fn notes(import: &Import) -> Vec<Note> {
    let p = &import.project;
    let lane = p.arrangement.lanes.iter().find(|l| l.name == "1-notes").unwrap();
    let content = p.content(lane.clips[0].content).unwrap();
    let LaneData::Notes(notes) = &content.lanes[0].data else { panic!("expected notes") };
    notes.iter().cloned().collect()
}

#[test]
fn each_files_velocity_range_is_read() {
    for (name, velocity, range) in [
        ("1000-base", 100.0, 0),
        ("1001-range-below", 100.0, -40),
        ("1002-recorded-below", 100.0, -40),
        ("1003-range-above", 100.0, 20),
        ("1004-recorded-above", 100.0, 20),
        ("1005-range-min", 100.0, -127),
        ("1006-range-max", 100.0, 127),
        ("1007-low-edge", 20.0, -40),
        ("1008-recorded-low-edge", 20.0, -40),
    ] {
        let notes = notes(&open(name));
        assert_eq!(notes.len(), 16, "{name}");
        for note in &notes {
            assert_eq!(note.velocity_range, range, "{name}");
            assert!((note.velocity * 127.0 - velocity).abs() < 1e-3, "{name}: {}", note.velocity * 127.0);
        }
    }
}

/// What a range below played in Live (1002) falls within the range Suhina reads for it.
#[test]
fn the_recorded_notes_lie_within_the_range() {
    let import = open("1002-recorded-below");
    let p = &import.project;
    let lane = p.arrangement.lanes.iter().find(|l| l.name == "2-record").unwrap();
    let content = p.content(lane.clips.last().unwrap().content).unwrap();
    let LaneData::Notes(played) = &content.lanes[0].data else { panic!("expected notes") };
    assert_eq!(played.len(), 16);
    for note in played {
        let v = f64::from(note.velocity) * 127.0;
        assert!((60.0..=100.0).contains(&v), "{v}");
        assert_eq!(note.velocity_range, 0, "a recorded note has no range of its own");
    }
}
