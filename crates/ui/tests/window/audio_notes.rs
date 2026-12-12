// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Experimental: the audio editor's Notes tab, where the notes found in one struck chord of an
//! audio clip lie on the piano roll's rows and are moved, silenced and cleared.

use super::*;
use suhina_session::NoteEdits;
use suhina_test_support::{WavFormat, struck_strings, write_wav};

/// The file's rate, low so a search is quick, and its length in seconds.
const RATE: u32 = 22_050;
const SECONDS: f64 = 2.0;

/// A saved project whose track 3 has one clip, `chord.wav` of the strings on `keys` struck
/// together, open in the audio editor on its Notes tab.
#[allow(clippy::unwrap_used)]
fn opened_notes(dir: &std::path::Path, keys: &[u8]) -> Harness<'static, App> {
    let file = dir.join("chord.wav");
    let strings: Vec<_> = keys.iter().map(|key| (*key, 0.0, 1.0)).collect();
    write_wav(&file, RATE, 1, WavFormat::Float32, &struck_strings(RATE, SECONDS, &strings));
    let mut session = Session::new(suhina_session::blank_project());
    let added = json!({ "paths": [file.display().to_string()], "track": 3, "start": 0.0 });
    session.execute("clip.addFiles", &added).unwrap();
    session.save(&dir.join("song.suhina"), false).unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = window_with_step(app, 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let at = harness.get_by_label("Clip chord on 3 Audio at bar 1").rect().center();
    double_click_at(&mut harness, at);
    harness.run();
    harness.get_by_label("Show Notes").click();
    harness.run();
    harness
}

/// The found notes of the project's one audio clip.
fn notes(harness: &Harness<'static, App>) -> Option<NoteEdits> {
    let project = harness.state().session()?.project();
    project.contents.iter().find_map(NoteEdits::of)
}

/// Waits for the session's note search, then lets the window take what it found.
#[allow(clippy::unwrap_used)]
fn finish_search(harness: &mut Harness<'static, App>) {
    harness.state_mut().projects_mut().session_mut(None).unwrap().sync_note_search();
    harness.run();
}

fn clip_address(harness: &Harness<'static, App>) -> serde_json::Value {
    let id = harness
        .state()
        .session()
        .and_then(|s| s.project().arrangement.lanes.iter().flat_map(|l| &l.clips).next())
        .map_or(0, |clip| clip.id.0);
    json!({ "track": 3, "clip": id })
}

/// The chord's notes given by key, found and taken, as the commands do it.
fn take_notes(harness: &mut Harness<'static, App>, keys: &[u8]) {
    let mut params = clip_address(harness);
    (params["start"], params["end"], params["keys"]) = (json!(0.0), json!(SECONDS), json!(keys));
    harness.state_mut().run(&Action::new("clip.findNotes", params));
    finish_search(harness);
    let address = clip_address(harness);
    harness.state_mut().run(&Action::new("clip.takeNotes", address));
    harness.run();
}

fn drag_from_to(harness: &mut Harness<'static, App>, from: egui::Pos2, to: egui::Pos2) {
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
}

/// Find notes searches the clip's file, and the notes it finds are put on the clip and shown.
#[test]
fn find_notes_puts_the_found_notes_on_the_clip() {
    let dir = crate::temp_dir::TempDir::new("ui-notes-find");
    let mut harness = opened_notes(&dir, &[57]);
    assert!(harness.query_by_label("Chord notes").is_some(), "the rows are on show");
    assert!(harness.query_by_label("Clear the found notes").is_none(), "nothing is found yet");
    assert!(notes(&harness).is_none());
    harness.get_by_label("Find notes").click();
    // The search runs on a worker: the frames go on until it is waited for.
    harness.run_steps(2);
    finish_search(&mut harness);
    let found = notes(&harness).unwrap_or_else(|| panic!("no notes were taken"));
    assert!(found.notes.iter().any(|note| note.key == 57), "{found:?}");
    assert!(harness.query_by_label("Chord note A2").is_some());
    assert!(harness.query_by_label("Clear the found notes").is_some());

    // One step takes them away again.
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
    assert!(notes(&harness).is_none());
    assert!(harness.query_by_label("Chord note A2").is_none());
}

/// A note dragged down a row is moved a semitone down, a double-click silences it, and Clear
/// forgets the notes; each is one undo step.
#[test]
fn a_dragged_note_is_moved_and_a_double_clicked_one_silenced() {
    let dir = crate::temp_dir::TempDir::new("ui-notes-move");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
    let third = harness.get_by_label("Chord note E3").rect();
    let fifth = harness.get_by_label("Chord note G3").rect();
    // The fifth lies three rows above the third.
    let row = (third.center().y - fifth.center().y) / 3.0;
    assert!(row >= 2.0, "the rows are told apart: {row}");

    let from = egui::pos2(third.left() + 20.0, third.center().y);
    drag_from_to(&mut harness, from, from + egui::vec2(0.0, row));
    let moved = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    let semitones: Vec<f64> = moved.notes.iter().map(|note| note.semitones).collect();
    assert_eq!(semitones, [0.0, -1.0, 0.0]);
    let now = harness.get_by_label("Chord note E3").rect();
    assert!((now.center().y - third.center().y - row).abs() < 1.0, "the note lies a row lower");

    let at = egui::pos2(now.left() + 20.0, now.center().y);
    double_click_at(&mut harness, at);
    let silent = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    assert_eq!(silent.notes.iter().map(|note| note.gain).collect::<Vec<_>>(), [1.0, 0.0, 1.0]);
    assert_eq!(silent.notes[1].semitones, -1.0, "it stays where it was moved to");

    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
    assert_eq!(notes(&harness), Some(moved));

    harness.get_by_label("Clear the found notes").click();
    harness.run();
    assert!(notes(&harness).is_none());
    assert!(harness.query_by_label("Chord note E3").is_none());
}

/// A clip without notes has Find notes under its hint, where it is looked for first; it is gone
/// once the clip has notes.
#[test]
fn a_clip_without_notes_has_find_notes_under_its_hint() {
    let dir = crate::temp_dir::TempDir::new("ui-notes-empty");
    let mut harness = opened_notes(&dir, &[57]);
    assert!(harness.query_by_label("Drag across one chord to select it, then click Find notes").is_some());
    harness.get_by_label("Find the notes of this clip").click();
    harness.run_steps(2);
    finish_search(&mut harness);
    let found = notes(&harness).unwrap_or_else(|| panic!("no notes were taken"));
    assert!(found.notes.iter().any(|note| note.key == 57), "{found:?}");
    assert!(harness.query_by_label("Find the notes of this clip").is_none());
    assert!(harness.query_by_label("Drag across one chord to select it, then click Find notes").is_none());
}

/// Find notes on a selection too short to search starts nothing, and the tab says so.
#[test]
#[allow(clippy::unwrap_used)]
fn a_selection_too_short_to_search_says_so() {
    let dir = crate::temp_dir::TempDir::new("ui-notes-short");
    let mut harness = opened_notes(&dir, &[57]);
    // Alt held: the selection's ends lie where the pointer is, ten points apart.
    let rows = harness.get_by_label("Chord notes").rect();
    let from = egui::pos2(rows.center().x, rows.bottom() - 20.0);
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
    drag_from_to(&mut harness, from, from + egui::vec2(10.0, 0.0));
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    harness.get_by_label("Find notes").click();
    harness.run();
    assert!(harness.query_by_label("Nothing to search: select at least a tenth of a second").is_some());
    let session = harness.state_mut().projects_mut().session_mut(None).unwrap();
    assert!(session.note_search_view().is_none(), "no search was started");

    // A click on the rows drops the selection, and the whole clip is searched.
    let beside = from - egui::vec2(60.0, 0.0);
    drag_from_to(&mut harness, beside, beside);
    harness.get_by_label("Find notes").click();
    harness.run_steps(2);
    finish_search(&mut harness);
    assert!(notes(&harness).is_some());
    assert!(harness.query_by_label("Nothing to search: select at least a tenth of a second").is_none());
}

/// A search that is refused says where its reason is: the status bar has the command's answer.
#[test]
#[allow(clippy::unwrap_used)]
fn a_refused_search_says_where_its_reason_is() {
    let dir = crate::temp_dir::TempDir::new("ui-notes-refused");
    let mut harness = opened_notes(&dir, &[57]);
    // The file is gone from the disk and from the session's audio: there is nothing to search.
    std::fs::remove_file(dir.join("chord.wav")).unwrap();
    harness.state_mut().projects_mut().session_mut(None).unwrap().set_audio(suhina_engine::AudioPool::new());
    harness.get_by_label("Find notes").click();
    harness.run();
    assert!(harness.query_by_label("The search did not start: the status bar says why").is_some());
    assert!(matches!(harness.state().status(), Status::Error(_)), "{:?}", harness.state().status());
    assert!(notes(&harness).is_none());
}

/// A search whose audio changed under it is stopped, and the tab says so.
#[test]
#[allow(clippy::unwrap_used)]
fn a_search_stopped_by_changed_audio_says_so() {
    let dir = crate::temp_dir::TempDir::new("ui-notes-changed");
    let mut harness = opened_notes(&dir, &[57]);
    let mut params = clip_address(&harness);
    (params["start"], params["end"]) = (json!(0.0), json!(SECONDS));
    harness.state_mut().run(&Action::new("clip.findNotes", params));
    // The same samples decoded anew, before a frame looks at the search: it is stopped whether
    // its worker has finished or not.
    let session = harness.state_mut().projects_mut().session_mut(None).unwrap();
    let mut pool = session.audio().clone();
    for data in pool.files.values_mut() {
        *data = std::sync::Arc::new(suhina_engine::AudioData::clone(data));
    }
    session.set_audio(pool);
    harness.run();
    assert!(harness.query_by_label("The search stopped: the clip or its audio changed").is_some());
    assert!(notes(&harness).is_none());
}

/// Renders the Notes tab with a triad's notes, one moved and one silenced, to
/// `target/ui-snapshots/audio-notes.png`, to look it over. Needs a GPU adapter, so it runs only
/// when asked: `cargo test -p suhina-ui --test main -- --ignored render_the_notes_tab`.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_the_notes_tab() {
    let dir = crate::temp_dir::TempDir::new("ui-notes-render");
    let mut harness = opened_notes(&dir, &[57, 60, 64]);
    take_notes(&mut harness, &[57, 60, 64]);
    for own in [json!({ "key": 60, "semitones": 1.0 }), json!({ "key": 57, "gain": 0.0 })] {
        let mut params = clip_address(&harness);
        for (name, value) in own.as_object().into_iter().flatten() {
            params[name] = value.clone();
        }
        harness.state_mut().run(&Action::new("clip.setNote", params));
        harness.run();
    }
    // The pointer on the moved note, which then says where it was found and where it is.
    let at = harness.get_by_label("Chord note C3").rect().center();
    harness.hover_at(at);
    harness.run();
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let image = harness.render().unwrap_or_else(|e| panic!("render failed: {e}"));
    image.save(folder.join("audio-notes.png")).unwrap_or_else(|e| panic!("{e}"));
}
