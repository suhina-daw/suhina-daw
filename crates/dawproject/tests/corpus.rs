// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests against the local, uncommitted DAWproject corpus (`corpus/dawproject`, see
//! `docs/spec/dawproject-corpus.md`). Run with `cargo test -p suhina-dawproject --features corpus`.
#![cfg(feature = "corpus")]
#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;

use suhina_dawproject::{read_file, write_file};

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-dawproject-corpus-{}", std::process::id()));
    let _fresh = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn every_corpus_file_opens_and_round_trips() {
    let corpus: PathBuf = [env!("CARGO_MANIFEST_DIR"), "..", "..", "corpus", "dawproject"].iter().collect();
    let files: Vec<PathBuf> = std::fs::read_dir(&corpus)
        .unwrap_or_else(|e| {
            panic!("{}: {e}; author the corpus first (docs/spec/dawproject-corpus.md)", corpus.display())
        })
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dawproject")))
        .collect();
    assert!(!files.is_empty(), "{} holds no .dawproject file; author the corpus first", corpus.display());
    let out = folder();
    for file in files {
        let import = read_file(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let name = file.file_name().unwrap_or_default();
        let copy = out.join(name);
        write_file(&copy, &import.project, Some(file.parent().unwrap_or(&corpus)))
            .unwrap_or_else(|e| panic!("{}: {e}", copy.display()));
        let again = read_file(&copy).unwrap_or_else(|e| panic!("{}: {e}", copy.display()));
        assert_eq!(again.project.tracks.len(), import.project.tracks.len(), "{}", file.display());
        assert_eq!(again.project.all_clips().count(), import.project.all_clips().count(), "{}", file.display());
    }
    let _clean = std::fs::remove_dir_all(&out);
}
