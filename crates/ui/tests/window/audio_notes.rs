// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Experimental: the audio editor's Notes tab, where the notes found in the struck chords of an
//! audio clip lie on the piano roll's rows and are moved, made shorter or longer, silenced and
//! cleared, where notes are added, and where several are picked and changed together.

use super::*;
use suhina_session::NoteEdits;
use suhina_test_support::{WavFormat, struck_strings, write_wav};

/// The file's rate, low so a search is quick, and its length in seconds.
const RATE: u32 = 22_050;
const SECONDS: f64 = 2.0;

/// The strings on `keys` struck together, for the file's length.
fn chord(keys: &[u8]) -> Vec<f32> {
    let strings: Vec<_> = keys.iter().map(|key| (*key, 0.0, 1.0)).collect();
    struck_strings(RATE, SECONDS, &strings)
}

/// Two chords, the second struck a second after the first, which rings on under it.
fn two_chords() -> Vec<f32> {
    let mut mix = chord(&[57, 60, 64]);
    for (slot, x) in mix.iter_mut().skip(RATE as usize).zip(chord(&[55, 59, 62])) {
        *slot += x;
    }
    mix
}

/// A2 and E3 left to ring and the C3 between them damped at half a second: a note with room to
/// be made longer.
fn damped_chord() -> Vec<f32> {
    let held = |n: usize| ((0.5 - n as f64 / f64::from(RATE)) / 0.05).clamp(0.0, 1.0) as f32;
    chord(&[57, 64]).iter().zip(chord(&[60])).enumerate().map(|(n, (mix, x))| mix + x * held(n)).collect()
}

/// The notes picked on the tab: each its chord, and a found note's key or an added note's index.
fn picked(harness: &Harness<'static, App>) -> Vec<(usize, Result<u8, usize>)> {
    harness.state().audio_editor().picked_notes()
}

fn undo(harness: &mut Harness<'static, App>) {
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
}

/// A saved project whose track 3 has one clip, `chord.wav` of the strings on `keys` struck
/// together, open in the audio editor on its Notes tab.
fn opened_notes(dir: &std::path::Path, keys: &[u8]) -> Harness<'static, App> {
    opened(saved(dir, &chord(keys)))
}

/// A saved project whose track 3 has one clip, `chord.wav` of `samples`.
#[allow(clippy::unwrap_used)]
fn saved(dir: &std::path::Path, samples: &[f32]) -> Session {
    let file = dir.join("chord.wav");
    write_wav(&file, RATE, 1, WavFormat::Float32, samples);
    let mut session = Session::new(suhina_session::blank_project());
    let added = json!({ "paths": [file.display().to_string()], "track": 3, "start": 0.0 });
    session.execute("clip.addFiles", &added).unwrap();
    session.save(&dir.join("song.suhina"), false).unwrap();
    session
}

/// The session's one clip open in the audio editor on its Notes tab.
fn opened(session: Session) -> Harness<'static, App> {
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

/// The wheel turned by `delta` points with the pointer at `at`, `modifiers` held.
fn wheel(harness: &mut Harness<'static, App>, at: egui::Pos2, delta: egui::Vec2, modifiers: egui::Modifiers) {
    harness.hover_at(at);
    harness.step();
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta,
        phase: egui::TouchPhase::Move,
        modifiers,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    harness.run();
}

/// The rows scrolled two rows down, so that the two rows above the chord's highest note are on
/// show: the rows are as high as the piano roll's and do not fit themselves to the notes.
fn rows_above(harness: &mut Harness<'static, App>) {
    let rows = harness.get_by_label("Chord note keys").rect();
    let (_, height) = harness.state().audio_editor().notes().rows();
    wheel(harness, rows.center(), egui::vec2(0.0, 2.0 * height), egui::Modifiers::NONE);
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
    let _analysis = suhina_test_support::analysis_guard();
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
    assert!(found.notes().any(|note| note.key == 57), "{found:?}");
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
    let _analysis = suhina_test_support::analysis_guard();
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
    let semitones: Vec<f64> = moved.notes().map(|note| note.semitones).collect();
    assert_eq!(semitones, [0.0, -1.0, 0.0]);
    let now = harness.get_by_label("Chord note E3").rect();
    assert!((now.center().y - third.center().y - row).abs() < 1.0, "the note lies a row lower");

    let at = egui::pos2(now.left() + 20.0, now.center().y);
    double_click_at(&mut harness, at);
    let silent = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    assert_eq!(silent.notes().map(|note| note.gain).collect::<Vec<_>>(), [1.0, 0.0, 1.0]);
    assert_eq!(silent.notes().nth(1).map(|note| note.semitones), Some(-1.0), "it stays where it was moved to");

    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
    assert_eq!(notes(&harness), Some(moved));

    harness.get_by_label("Clear the found notes").click();
    harness.run();
    assert!(notes(&harness).is_none());
    assert!(harness.query_by_label("Chord note E3").is_none());
}

/// A note clicked is played alone through the preview, and one dragged again on each key the
/// drag takes it to, before the drag ends and the clip's file changes.
#[test]
#[allow(clippy::unwrap_used)]
fn a_note_clicked_or_dragged_is_heard() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-heard");
    let mut session = saved(&dir, &chord(&[60, 64, 67]));
    let project = session.project().clone();
    let pool = suhina_engine::AudioPool::new();
    let mut renderer = suhina_engine::Renderer::stopped(&project, &pool, 48_000, suhina_session::devices()).unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut harness = opened(session);
    take_notes(&mut harness, &[60, 64, 67]);
    // What the output plays in the next sixth of a second: nothing while nothing is asked for.
    let mut played = || {
        let mut block = vec![0.0f32; 2 * 8192];
        renderer.process(&mut block);
        block.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>()
    };
    assert!(played() < 1e-9, "nothing plays before a note is touched");

    let third = harness.get_by_label("Chord note E3").rect();
    let fifth = harness.get_by_label("Chord note G3").rect();
    let row = (third.center().y - fifth.center().y) / 3.0;
    let at = egui::pos2(third.left() + 20.0, third.center().y);
    drag_from_to(&mut harness, at, at);
    assert!(played() > 1e-5, "a click plays the note");
    assert_eq!(notes(&harness).map(|n| n.notes().map(|note| note.semitones).collect::<Vec<_>>()), Some(vec![0.0; 3]));

    // Dragged two rows up and held there: heard, and the clip plays its file as it was.
    let file = |harness: &Harness<'static, App>| notes(harness).map(|n| n.source.clone());
    let before = file(&harness);
    harness.state_mut().run(&Action::new("preview.stop", json!({})));
    harness.run();
    let _ = played();
    assert!(played() < 1e-9, "the click's note is stopped");
    harness.hover_at(at);
    harness.step();
    harness.drag_at(at);
    harness.step();
    harness.hover_at(at - egui::vec2(0.0, 2.0 * row));
    harness.run_steps(3);
    assert!(played() > 1e-5, "the note is heard where the drag has it");
    assert_eq!(notes(&harness).map(|n| n.notes().map(|note| note.semitones).collect::<Vec<_>>()), Some(vec![0.0; 3]));
    assert_eq!(file(&harness), before);
    harness.drop_at(at - egui::vec2(0.0, 2.0 * row));
    harness.run();
    let moved = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    assert_eq!(moved.notes().map(|note| note.semitones).collect::<Vec<_>>(), [0.0, 2.0, 0.0]);
}

/// A loop's strikes are chords of their own: each is found where it is struck, and its notes
/// lie from its strike on.
#[test]
fn a_loops_strikes_are_shown_as_chords_of_their_own() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-loop");
    let mut harness = opened(saved(&dir, &two_chords()));
    harness.get_by_label("Find notes").click();
    harness.run_steps(2);
    finish_search(&mut harness);
    let found = notes(&harness).unwrap_or_else(|| panic!("no notes were taken"));
    assert_eq!(found.chords.len(), 2, "{found:?}");
    let starts: Vec<f64> = found.chords.iter().map(|chord| chord.start).collect();
    assert!(starts[0].abs() < 0.01 && (starts[1] - 1.0).abs() < 0.01, "{starts:?}");
    // The first chord's notes are named as they are; the second's say which chord they are of.
    let first = harness.get_by_label("Chord note A2").rect();
    let second = harness.get_by_label("Chord note G2, chord 2").rect();
    assert!(second.left() > first.left() + 40.0, "the second chord starts at its own strike: {second:?}");

    // A note of the second chord moved leaves the first chord's alone.
    let from = egui::pos2(second.left() + 20.0, second.center().y);
    let row = harness.get_by_label("Chord note A2").rect().height() + 1.0;
    drag_from_to(&mut harness, from, from - egui::vec2(0.0, row));
    let moved = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    let of = |chord: usize| -> Vec<(u8, f64)> {
        moved.chords[chord].notes.iter().filter(|note| note.semitones != 0.0).map(|n| (n.key, n.semitones)).collect()
    };
    assert_eq!((of(0), of(1)), (Vec::new(), vec![(55, 1.0)]));
}

/// A note's right end dragged to the left makes the note shorter, in one undo step, and its menu
/// makes it as long as it was found again.
#[test]
fn a_notes_end_dragged_makes_it_shorter() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-end");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
    let third = |harness: &Harness<'static, App>| {
        let found = notes(harness).unwrap_or_else(|| panic!("the notes are gone"));
        found.notes().find(|note| note.key == 64).cloned().unwrap_or_else(|| panic!("no E3 in {found:?}"))
    };
    let found = third(&harness);
    assert_eq!(found.length, None);
    let bar = harness.get_by_label("Chord note E3").rect();
    let end = harness.get_by_label("End of chord note E3").rect();
    assert!((end.right() - bar.right()).abs() < 1.0 && end.width() < bar.width() / 4.0, "{end:?} of {bar:?}");

    // Alt held: the end lies where the pointer is, half the note's width to the left.
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
    drag_from_to(&mut harness, end.center(), end.center() - egui::vec2(bar.width() / 2.0, 0.0));
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    let shorter = third(&harness);
    let length = shorter.length.unwrap_or_else(|| panic!("the note is as long as it was: {shorter:?}"));
    assert!((length - found.seconds / 2.0).abs() < found.seconds * 0.05, "{length} of {}", found.seconds);
    assert_eq!((shorter.semitones, shorter.gain), (0.0, 1.0), "nothing else of it changed");
    let now = harness.get_by_label("Chord note E3").rect();
    assert!((now.width() - bar.width() / 2.0).abs() < 3.0, "the note is drawn as long as it sounds: {now:?}");

    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
    assert_eq!(third(&harness).length, None);
    harness.state_mut().run(&Action::new("edit.redo", json!({})));
    harness.run();
    assert_eq!(third(&harness).length, Some(length));

    // Its menu gives the length back.
    harness.get_by_label("Chord note E3").click_secondary();
    harness.run();
    harness.get_by_label("As long as it was found").click();
    harness.run();
    assert_eq!(third(&harness).length, None);
}

/// A note's right end dragged to the right makes the note longer than it was found, in one undo
/// step, and its menu makes it as long as it was found again.
#[test]
fn a_notes_end_dragged_makes_it_longer() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-longer");
    let mut harness = opened(saved(&dir, &damped_chord()));
    take_notes(&mut harness, &[57, 60, 64]);
    let middle = |harness: &Harness<'static, App>| {
        let found = notes(harness).unwrap_or_else(|| panic!("the notes are gone"));
        found.notes().find(|note| note.key == 60).cloned().unwrap_or_else(|| panic!("no C3 in {found:?}"))
    };
    let found = middle(&harness);
    assert!(found.length.is_none() && (0.3..0.7).contains(&found.seconds), "damped at half a second: {found:?}");
    let bar = harness.get_by_label("Chord note C3").rect();
    let end = harness.get_by_label("End of chord note C3").rect();

    // Alt held: the end lies where the pointer is, the note's width further to the right.
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
    drag_from_to(&mut harness, end.center(), end.center() + egui::vec2(bar.width(), 0.0));
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    let longer = middle(&harness);
    let length = longer.length.unwrap_or_else(|| panic!("the note is as long as it was: {longer:?}"));
    assert!((length - found.seconds * 2.0).abs() < found.seconds * 0.1, "{length} of {}", found.seconds);
    assert_eq!((longer.semitones, longer.gain, longer.sounds()), (0.0, 1.0, length));
    let now = harness.get_by_label("Chord note C3").rect();
    assert!((now.width() - bar.width() * 2.0).abs() < 4.0, "the note is drawn as long as it sounds: {now:?}");

    // No further than the file's end, however far the pointer goes.
    let end = harness.get_by_label("End of chord note C3").rect();
    let rows = harness.get_by_label("Chord notes").rect();
    drag_from_to(&mut harness, end.center(), egui::pos2(rows.right() - 2.0, end.center().y));
    let longest = middle(&harness).length.unwrap_or_else(|| panic!("the note has no length"));
    assert!(longest > length && longest <= SECONDS + 1e-9, "{longest}");

    undo(&mut harness);
    assert_eq!(middle(&harness).length, Some(length));
    harness.get_by_label("Chord note C3").click_secondary();
    harness.run();
    harness.get_by_label("As long as it was found").click();
    harness.run();
    assert_eq!(middle(&harness).length, None);
}

/// A double-click on an empty row adds a note there, made from the chord's found note nearest
/// in pitch; it is dragged as a found note is, and along the time; a double-click on it removes
/// it.
#[test]
fn a_double_click_on_an_empty_row_adds_a_note() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-add");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
    rows_above(&mut harness);
    let added = |harness: &Harness<'static, App>| {
        let found = notes(harness).unwrap_or_else(|| panic!("the notes are gone"));
        found.chords[0].added.clone()
    };
    let third = harness.get_by_label("Chord note E3").rect();
    let fifth = harness.get_by_label("Chord note G3").rect();
    let row = (third.center().y - fifth.center().y) / 3.0;
    let rows = harness.get_by_label("Chord notes").rect();

    // Two rows above the fifth, a third of the way along: an A3 made from the G3.
    let at = egui::pos2(rows.left() + rows.width() / 3.0, fifth.center().y - 2.0 * row);
    double_click_at(&mut harness, at);
    let now = added(&harness);
    assert_eq!(now.len(), 1, "{now:?}");
    assert_eq!((now[0].from, now[0].semitones, now[0].gain, now[0].length), (67, 2.0, 1.0, None));
    assert!(now[0].at > 0.2 && now[0].at < 1.0, "it starts where it was drawn: {:?}", now[0]);
    let bar = harness.get_by_label("Added note A3").rect();
    assert!(bar.left() <= at.x + 1.0 && bar.left() > at.x - rows.width() / 4.0, "on the grid line before: {bar:?}");
    // It lies two rows above the fifth, which is three above the third: the rows stay as they were.
    let (third, fifth) = (harness.get_by_label("Chord note E3").rect(), harness.get_by_label("Chord note G3").rect());
    let row = (third.center().y - fifth.center().y) / 3.0;
    assert!((fifth.center().y - bar.center().y - 2.0 * row).abs() < 1.0, "on the row of A3: {bar:?}");
    assert_eq!(picked(&harness), [(0, Err(0))], "the new note is picked");
    assert!(harness.query_by_label("End of added note A3").is_some());

    // Dragged a row down and to the right, it sounds a semitone lower and later.
    let from = egui::pos2(bar.left() + 10.0, bar.center().y);
    drag_from_to(&mut harness, from, from + egui::vec2(40.0, row));
    let moved = added(&harness);
    assert_eq!((moved[0].from, moved[0].semitones), (67, 1.0));
    assert!(moved[0].at > now[0].at, "{} after {}", moved[0].at, now[0].at);
    assert!(harness.query_by_label("Added note G#3").is_some());
    let found = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    assert!(found.notes().all(|note| !note.edited()), "the found notes stay as they are");

    // Each is one undo step; a double-click on the note removes it.
    undo(&mut harness);
    assert_eq!(added(&harness), now);
    let at = harness.get_by_label("Added note A3").rect().center();
    double_click_at(&mut harness, at);
    assert!(added(&harness).is_empty());
    assert!(harness.query_by_label("Added note A3").is_none());
    assert!(picked(&harness).is_empty());
    undo(&mut harness);
    assert_eq!(added(&harness), now);
}

/// Notes are picked with a click, more with Shift, and with a rectangle dragged from an empty
/// row; a drag of one of them moves them all as one step, and so do Delete and the menu.
#[test]
fn several_notes_are_picked_and_changed_together() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-pick");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
    rows_above(&mut harness);
    let values = |harness: &Harness<'static, App>| -> Vec<(f64, f64)> {
        let found = notes(harness).unwrap_or_else(|| panic!("the notes are gone"));
        found.notes().map(|note| (note.semitones, note.gain)).collect()
    };
    let third = harness.get_by_label("Chord note E3").rect();
    let fifth = harness.get_by_label("Chord note G3").rect();
    let row = (third.center().y - fifth.center().y) / 3.0;
    assert!(picked(&harness).is_empty());

    // A click picks one note; with Shift another is picked as well, and let go again.
    let on = |rect: egui::Rect| egui::pos2(rect.left() + 20.0, rect.center().y);
    drag_from_to(&mut harness, on(third), on(third));
    assert_eq!(picked(&harness), [(0, Ok(64))]);
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    drag_from_to(&mut harness, on(fifth), on(fifth));
    assert_eq!(picked(&harness), [(0, Ok(64)), (0, Ok(67))]);
    drag_from_to(&mut harness, on(fifth), on(fifth));
    assert_eq!(picked(&harness), [(0, Ok(64))]);
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    assert_eq!(values(&harness), [(0.0, 1.0); 3], "picking changes no note");

    // A click on an empty row picks nothing; a rectangle from one, over the two upper notes'
    // rows, picks them both.
    let empty = egui::pos2(third.left() + 60.0, fifth.center().y - 2.0 * row);
    drag_from_to(&mut harness, empty, empty);
    assert!(picked(&harness).is_empty());
    drag_from_to(&mut harness, empty, egui::pos2(empty.x + 80.0, third.center().y + row));
    assert_eq!(picked(&harness), [(0, Ok(64)), (0, Ok(67))]);

    // One of them dragged a row down takes the other along: one step for both.
    drag_from_to(&mut harness, on(third), on(third) + egui::vec2(0.0, row));
    assert_eq!(values(&harness), [(0.0, 1.0), (-1.0, 1.0), (-1.0, 1.0)]);
    assert_eq!(picked(&harness), [(0, Ok(64)), (0, Ok(67))], "they stay picked");
    undo(&mut harness);
    assert_eq!(values(&harness), [(0.0, 1.0); 3]);

    // Their ends dragged together: both are made shorter by as much.
    let end = harness.get_by_label("End of chord note G3").rect();
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
    drag_from_to(&mut harness, end.center(), end.center() - egui::vec2(fifth.width() / 2.0, 0.0));
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    let found = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    let lengths: Vec<Option<f64>> = found.notes().map(|note| note.length).collect();
    let cut = |index: usize| found.chords[0].notes[index].seconds - lengths[index].unwrap_or(f64::NAN);
    assert!(lengths[0].is_none() && lengths[1].is_some() && lengths[2].is_some(), "{lengths:?}");
    assert!((cut(1) - cut(2)).abs() < 1e-6 && cut(1) > 0.5, "{} and {}", cut(1), cut(2));
    undo(&mut harness);

    // Delete silences the found notes picked; Select all picks every note.
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(values(&harness), [(0.0, 1.0), (0.0, 0.0), (0.0, 0.0)]);
    undo(&mut harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    assert_eq!(picked(&harness), [(0, Ok(60)), (0, Ok(64)), (0, Ok(67))]);

    // The menu of a picked note says how many it changes, and silences them all.
    harness.get_by_label("Chord note E3").click_secondary();
    harness.run();
    assert!(harness.query_by_label("3 notes").is_some());
    harness.get_by_label("Mute").click();
    harness.run();
    assert_eq!(values(&harness), [(0.0, 0.0); 3]);
    undo(&mut harness);
    assert_eq!(values(&harness), [(0.0, 1.0); 3]);

    // The menu of a note that is not picked picks it, and changes it alone.
    let empty = egui::pos2(third.left() + 60.0, fifth.center().y - 2.0 * row);
    drag_from_to(&mut harness, empty, empty);
    harness.get_by_label("Chord note G3").click_secondary();
    harness.run();
    assert!(harness.query_by_label("1 notes").is_none() && harness.query_by_label("3 notes").is_none());
    harness.get_by_label("Mute").click();
    harness.run();
    assert_eq!(values(&harness), [(0.0, 1.0), (0.0, 1.0), (0.0, 0.0)]);
    assert_eq!(picked(&harness), [(0, Ok(67))]);
}

/// The rows' right-click menu adds a note where it was opened, or searches the chord again for a
/// found note on that row's key; an added note's menu removes it.
#[test]
fn the_rows_menu_adds_a_note_and_finds_one() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-rows-menu");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
    rows_above(&mut harness);
    let third = harness.get_by_label("Chord note E3").rect();
    let fifth = harness.get_by_label("Chord note G3").rect();
    let row = (third.center().y - fifth.center().y) / 3.0;
    // The row of A3, two above the fifth.
    let at = egui::pos2(third.left() + 60.0, fifth.center().y - 2.0 * row);
    let open_menu = |harness: &mut Harness<'static, App>| {
        harness.hover_at(at);
        harness.step();
        harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
    };

    open_menu(&mut harness);
    harness.get_by_label("Add a note here").click();
    harness.run();
    let found = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    let added = &found.chords[0].added;
    assert_eq!(added.iter().map(|note| (note.from, note.semitones)).collect::<Vec<_>>(), [(67, 2.0)]);

    // The added note's own menu removes it.
    harness.get_by_label("Added note A3").click_secondary();
    harness.run();
    harness.get_by_label("Remove").click();
    harness.run();
    let found = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    assert!(found.chords[0].added.is_empty());

    // The chord searched again with that row's key has a found note there.
    open_menu(&mut harness);
    harness.get_by_label("Find a note on A3 in this chord").click();
    harness.run_steps(2);
    finish_search(&mut harness);
    let found = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    assert_eq!(found.notes().map(|note| note.key).collect::<Vec<_>>(), [60, 64, 67, 69]);
    assert!(harness.query_by_label("Chord note A3").is_some());
}

/// The tab shows where playback starts next and, while the transport runs, where it is; a click
/// on the rows moves the play start there.
#[test]
#[allow(clippy::unwrap_used)]
fn the_notes_tab_shows_the_play_start_and_the_playhead() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-playhead");
    let mut session = saved(&dir, &chord(&[57]));
    let mut renderer =
        suhina_engine::Renderer::stopped(session.project(), session.audio(), 48_000, suhina_session::devices())
            .unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let monitor = renderer.monitor();
    let mut harness = opened(session);
    let mut block = [0.0_f32; 2 * 256];
    assert!(harness.query_by_label_contains("Playhead at beat").is_none(), "nothing plays yet");

    // A click a third of the way along the rows: the play start moves into the clip.
    let rows = harness.get_by_label("Chord notes").rect();
    let at = egui::pos2(rows.left() + rows.width() / 3.0, rows.bottom() - 20.0);
    drag_from_to(&mut harness, at, at);
    renderer.process(&mut block);
    let start = monitor.start_beat();
    assert!(start > 0.0 && start < 4.0, "the play start is inside the clip: {start}");
    harness.run_steps(2);
    let mark = harness.query_by_label_contains("Play start at beat").unwrap_or_else(|| panic!("no play start line"));
    assert!((mark.rect().center().x - at.x).abs() < rows.width() / 8.0, "the line is where the click was");

    // Playing, the playhead is drawn; stopped, it is gone.
    harness.state_mut().projects_mut().execute("transport.play", &json!({})).unwrap();
    for _ in 0..8 {
        renderer.process(&mut block);
    }
    harness.run_steps(2);
    let head = harness.query_by_label_contains("Playhead at beat").unwrap_or_else(|| panic!("no playhead"));
    assert!(rows.x_range().contains(head.rect().center().x), "the playhead is over the rows");
    harness.state_mut().projects_mut().execute("transport.stop", &json!({})).unwrap();
    renderer.process(&mut block);
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Playhead at beat").is_none(), "no playhead while stopped");
}

/// A clip without notes has Find notes under its hint, where it is looked for first; it is gone
/// once the clip has notes.
#[test]
fn a_clip_without_notes_has_find_notes_under_its_hint() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-empty");
    let mut harness = opened_notes(&dir, &[57]);
    assert!(
        harness
            .query_by_label("Click Find notes to find the notes of the clip, or drag across a part of it first")
            .is_some()
    );
    harness.get_by_label("Find the notes of this clip").click();
    harness.run_steps(2);
    finish_search(&mut harness);
    let found = notes(&harness).unwrap_or_else(|| panic!("no notes were taken"));
    assert!(found.notes().any(|note| note.key == 57), "{found:?}");
    assert!(harness.query_by_label("Find the notes of this clip").is_none());
    assert!(
        harness
            .query_by_label("Click Find notes to find the notes of the clip, or drag across a part of it first")
            .is_none()
    );
}

/// Find notes on a selection too short to search starts nothing, and the tab says so.
#[test]
#[allow(clippy::unwrap_used)]
fn a_selection_too_short_to_search_says_so() {
    let _analysis = suhina_test_support::analysis_guard();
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
    let _analysis = suhina_test_support::analysis_guard();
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
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-changed");
    let mut harness = opened_notes(&dir, &[57]);
    let mut params = clip_address(&harness);
    (params["start"], params["end"]) = (json!(0.0), json!(SECONDS));
    harness.state_mut().run(&Action::new("clip.findNotes", params));
    // Even a ready proposal must expire when the file is decoded anew.
    let session = harness.state_mut().projects_mut().session_mut(None).unwrap();
    session.sync_note_search();
    let mut pool = session.audio().clone();
    for data in pool.files.values_mut() {
        *data = std::sync::Arc::new(suhina_engine::AudioData::clone(data));
    }
    session.set_audio(pool);
    harness.run();
    assert!(harness.query_by_label("The search stopped: the clip or its audio changed").is_some());
    assert!(notes(&harness).is_none());
}

/// Renders the Notes tab with a loop's two chords, a note moved, one made shorter, one silenced,
/// one added and two picked, to `target/ui-snapshots/audio-notes.png`, to look it over. Needs a GPU adapter, so
/// it runs only when asked: `cargo test -p suhina-ui --test main -- --ignored render_the_notes_tab`.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_the_notes_tab() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-render");
    let mut harness = opened(saved(&dir, &two_chords()));
    harness.get_by_label("Find notes").click();
    harness.run_steps(2);
    finish_search(&mut harness);
    for own in [
        json!({ "chord": 0, "key": 60, "semitones": 1.0 }),
        json!({ "chord": 0, "key": 57, "gain": 0.0 }),
        json!({ "chord": 1, "key": 59, "length": 0.4 }),
    ] {
        let mut params = clip_address(&harness);
        for (name, value) in own.as_object().into_iter().flatten() {
            params[name] = value.clone();
        }
        harness.state_mut().run(&Action::new("clip.setNote", params));
        harness.run();
    }
    let mut params = clip_address(&harness);
    (params["chord"], params["from"], params["semitones"], params["at"]) = (json!(0), json!(64), json!(5), json!(0.25));
    harness.state_mut().run(&Action::new("clip.addNote", params));
    harness.run();
    // Two notes picked with Shift, then the pointer on the shortened note, which says how long
    // it sounds.
    let first = harness.get_by_label("Added note A3").rect().center();
    let second = harness.get_by_label("Chord note D3, chord 2").rect().center();
    drag_from_to(&mut harness, first, first);
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    drag_from_to(&mut harness, second, second);
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    let at = harness.get_by_label("Chord note B2, chord 2").rect().center();
    harness.hover_at(at);
    harness.run();
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let image = harness.render().unwrap_or_else(|e| panic!("render failed: {e}"));
    image.save(folder.join("audio-notes.png")).unwrap_or_else(|e| panic!("{e}"));
}

/// The rows are the piano roll's: about as high as its rows, scrolled up and down with the wheel
/// and made higher with Alt and the wheel. They keep still under a drag, which scrolls them where
/// it holds a note past their edge, and a key of the key column picks the notes on it.
#[test]
fn the_rows_scroll_and_keep_still_under_a_drag() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-rows");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
    let rows = |harness: &Harness<'static, App>| harness.state().audio_editor().notes().rows();
    let semitones = |harness: &Harness<'static, App>, key: u8| {
        let found = notes(harness).unwrap_or_else(|| panic!("the notes are gone"));
        found.notes().find(|note| note.key == key).map_or(f64::NAN, |note| note.semitones)
    };
    let (scroll, height) = rows(&harness);
    assert!((9.0..=12.0).contains(&height), "a row is about as high as the piano roll's: {height}");
    let keys = harness.get_by_label("Chord note keys").rect();
    let third = harness.get_by_label("Chord note E3").rect();
    let fifth = harness.get_by_label("Chord note G3").rect();
    assert!((third.center().y - fifth.center().y - 3.0 * height).abs() < 0.5, "three rows apart");
    assert!(keys.right() <= third.left() + 0.5, "the key column is left of the notes: {keys:?} {third:?}");

    // The wheel takes the rows, and the notes on them, two rows down and back; no note changes
    // and the rows are as high as they were.
    wheel(&mut harness, keys.center(), egui::vec2(0.0, 2.0 * height), egui::Modifiers::NONE);
    assert!((rows(&harness).0 - (scroll - 2.0 * height)).abs() < 1.0, "{:?} from {scroll}", rows(&harness));
    let lower = harness.get_by_label("Chord note E3").rect();
    assert!((lower.center().y - third.center().y - 2.0 * height).abs() < 1.0, "{lower:?} from {third:?}");
    assert_eq!(rows(&harness).1, height);
    wheel(&mut harness, third.center(), egui::vec2(0.0, -2.0 * height), egui::Modifiers::NONE);
    assert!((rows(&harness).0 - scroll).abs() < 1.0, "{:?} from {scroll}", rows(&harness));
    assert_eq!((semitones(&harness, 60), semitones(&harness, 64), semitones(&harness, 67)), (0.0, 0.0, 0.0));

    // A note dragged two rows up sounds two semitones higher, and the rows under the other
    // notes have not moved.
    let on = |rect: egui::Rect| egui::pos2(rect.left() + 20.0, rect.center().y);
    let third = harness.get_by_label("Chord note E3").rect();
    let fifth = harness.get_by_label("Chord note G3").rect();
    drag_from_to(&mut harness, on(third), on(third) - egui::vec2(0.0, 2.0 * height));
    assert_eq!(semitones(&harness, 64), 2.0);
    assert_eq!(harness.get_by_label("Chord note G3").rect(), fifth, "the rows kept still");
    assert!((rows(&harness).0 - scroll).abs() < 1.0);

    // A key of the key column picks the notes that sound on it.
    let key = egui::pos2(keys.center().x, fifth.center().y);
    drag_from_to(&mut harness, key, key);
    assert_eq!(picked(&harness), [(0, Ok(67))]);

    // Held past the rows' top edge, a note takes the rows along: they scroll up, and the note
    // goes further than the rows that were on show.
    let root = harness.get_by_label("Chord note C3").rect();
    let far = egui::pos2(root.left() + 20.0, keys.top() - 10.0);
    drag_from_to(&mut harness, on(root), far);
    assert!(rows(&harness).0 < scroll - 1.0, "the rows scrolled up: {:?} from {scroll}", rows(&harness));
    let shown = f64::from((root.center().y - far.y) / height);
    assert!(semitones(&harness, 60) > shown, "{} semitones, {shown} rows to the pointer", semitones(&harness, 60));

    // Alt and the wheel make the rows higher.
    wheel(&mut harness, keys.center(), egui::vec2(0.0, 100.0), egui::Modifiers::ALT);
    assert!(rows(&harness).1 > height + 2.0, "{:?}", rows(&harness));
}

/// Sends what the real window sends for Ctrl+X, Ctrl+C or Ctrl+V: a cut, copy or paste event,
/// not a key.
fn clipboard(harness: &mut Harness<'static, App>, event: egui::Event) {
    harness.input_mut().events.push(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
    harness.input_mut().events.push(event);
    harness.step();
    harness.input_mut().events.push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    harness.run();
}

fn paste(harness: &mut Harness<'static, App>) {
    clipboard(harness, egui::Event::Paste("Suhina: chord notes copied".into()));
}

/// While the tab has the keyboard, the piano roll's edit keys act on the picked notes: the
/// arrows move them and size them, 0 silences them, and copy, cut, paste and duplicate take and
/// add notes. None of them acts on the clip behind the editor.
#[test]
fn the_edit_keys_act_on_the_picked_notes() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-keys");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
    let chord = |harness: &Harness<'static, App>| {
        let found = notes(harness).unwrap_or_else(|| panic!("the notes are gone"));
        found.chords[0].clone()
    };
    let third = |harness: &Harness<'static, App>| chord(harness).notes[1];
    let added = |harness: &Harness<'static, App>| chord(harness).added.clone();
    let clips = |harness: &Harness<'static, App>| {
        let session = harness.state().session().unwrap_or_else(|| panic!("no project"));
        session.project().arrangement.lanes.iter().map(|lane| lane.clips.len()).sum::<usize>()
    };
    let says = |harness: &Harness<'static, App>, words: &str| harness.query_by_label(words).is_some();
    let key = |harness: &mut Harness<'static, App>, modifiers: egui::Modifiers, key: egui::Key| {
        harness.key_press_modifiers(modifiers, key);
        harness.run();
    };
    let (none, shift, command) = (egui::Modifiers::NONE, egui::Modifiers::SHIFT, egui::Modifiers::COMMAND);
    assert_eq!(clips(&harness), 1);

    // A key with no note picked says so and changes nothing.
    let rows = harness.get_by_label("Chord notes").rect();
    let strip = egui::pos2(rows.center().x, rows.top() + 6.0);
    drag_from_to(&mut harness, strip, strip);
    key(&mut harness, none, egui::Key::ArrowUp);
    assert!(says(&harness, "No note is picked: click one, or drag across several"));
    assert_eq!(third(&harness).semitones, 0.0);

    // The third picked: the arrows take it a semitone and an octave up and down.
    let bar = harness.get_by_label("Chord note E3").rect();
    let on = egui::pos2(bar.left() + 20.0, bar.center().y);
    drag_from_to(&mut harness, on, on);
    assert_eq!(picked(&harness), [(0, Ok(64))]);
    key(&mut harness, none, egui::Key::ArrowUp);
    assert_eq!(third(&harness).semitones, 1.0);
    key(&mut harness, shift, egui::Key::ArrowUp);
    assert_eq!(third(&harness).semitones, 13.0);
    key(&mut harness, shift, egui::Key::ArrowDown);
    key(&mut harness, none, egui::Key::ArrowDown);
    assert_eq!(third(&harness).semitones, 0.0);
    assert_eq!(picked(&harness), [(0, Ok(64))], "it stays picked");

    // 0 silences it and brings it back; Shift and the arrows make it shorter and longer.
    key(&mut harness, none, egui::Key::Num0);
    assert_eq!(third(&harness).gain, 0.0);
    key(&mut harness, none, egui::Key::Num0);
    assert_eq!(third(&harness).gain, 1.0);
    let found = third(&harness).seconds;
    key(&mut harness, shift, egui::Key::ArrowLeft);
    let shorter = third(&harness).length.unwrap_or_else(|| panic!("the note is as long as it was"));
    assert!(shorter < found, "{shorter} of {found}");
    key(&mut harness, shift, egui::Key::ArrowLeft);
    let shortest = third(&harness).length.unwrap_or_else(|| panic!("the note is as long as it was"));
    assert!(shortest < shorter, "{shortest} of {shorter}");
    key(&mut harness, shift, egui::Key::ArrowRight);
    assert!(third(&harness).sounds() > shortest);
    // A found note sounds from its chord's strike: the keys that move a note in time say so.
    key(&mut harness, none, egui::Key::ArrowRight);
    assert!(says(&harness, "A found note sounds from its chord's strike: only an added note moves in time"));
    for _ in 0..3 {
        undo(&mut harness);
    }
    assert_eq!(third(&harness).length, None);

    // Copy takes it and changes nothing; paste adds a note like it where it is, picked, as one
    // step. The clip in the Arrangement is still the only one: neither key reached it.
    let before = chord(&harness);
    clipboard(&mut harness, egui::Event::Copy);
    assert_eq!(harness.state().audio_editor().notes().copied(), 1);
    assert_eq!((chord(&harness), clips(&harness)), (before.clone(), 1));
    paste(&mut harness);
    let now = added(&harness);
    assert_eq!(now.iter().map(|n| (n.from, n.semitones, n.at, n.gain)).collect::<Vec<_>>(), [(64, 0.0, 0.0, 1.0)]);
    assert_eq!(picked(&harness), [(0, Err(0))], "the pasted note is picked");
    assert_eq!(clips(&harness), 1);
    undo(&mut harness);
    assert_eq!(chord(&harness), before);
    harness.state_mut().run(&Action::new("edit.redo", json!({})));
    harness.run();
    assert_eq!(added(&harness), now);

    // The added note goes along the time with the arrows, and back.
    let bar = harness.get_by_label("Added note E3").rect();
    let on = egui::pos2(bar.left() + 20.0, bar.center().y);
    drag_from_to(&mut harness, on, on);
    assert_eq!(picked(&harness), [(0, Err(0))]);
    key(&mut harness, none, egui::Key::ArrowRight);
    let later = added(&harness)[0].at;
    assert!(later > 0.0, "{later}");
    key(&mut harness, none, egui::Key::ArrowLeft);
    assert_eq!(added(&harness)[0].at, 0.0);

    // Made short, it is duplicated right after itself: the copy is picked.
    let mut short = clip_address(&harness);
    (short["added"], short["length"]) = (json!(0), json!(0.2));
    harness.state_mut().run(&Action::new("clip.setNote", short));
    harness.run();
    key(&mut harness, command, egui::Key::D);
    let two = added(&harness);
    assert_eq!(two.len(), 2, "{two:?}");
    assert!(two[1].at >= 0.2 && two[1].at < 1.0, "it starts where the first ends: {two:?}");
    assert_eq!((two[1].from, two[1].semitones, two[1].length), (64, 0.0, Some(0.2)));
    assert_eq!(picked(&harness), [(0, Err(1))]);

    // Every note picked and cut: the added ones are gone and the found ones silent, as one
    // step, and the clip is still in the Arrangement.
    key(&mut harness, command, egui::Key::A);
    assert_eq!(picked(&harness).len(), 5);
    let whole = chord(&harness);
    clipboard(&mut harness, egui::Event::Cut);
    let cut = chord(&harness);
    assert!(cut.added.is_empty() && cut.notes.iter().all(|note| note.gain == 0.0), "{cut:?}");
    assert_eq!(harness.state().audio_editor().notes().copied(), 5);
    assert_eq!(clips(&harness), 1, "Ctrl+X cut the notes, not the clip");
    undo(&mut harness);
    assert_eq!(chord(&harness), whole);

    // Escape lets go of the notes; the tool keys choose the tab's tools.
    key(&mut harness, command, egui::Key::A);
    key(&mut harness, none, egui::Key::Escape);
    assert!(picked(&harness).is_empty());
    let tool = |harness: &Harness<'static, App>| harness.state().audio_editor().notes().tool();
    use suhina_ui::detail::audio_editor::NoteTool;
    key(&mut harness, none, egui::Key::Num2);
    assert_eq!(tool(&harness), NoteTool::Draw);
    key(&mut harness, none, egui::Key::Num4);
    assert_eq!(tool(&harness), NoteTool::Erase);
    key(&mut harness, none, egui::Key::Num6);
    assert_eq!(tool(&harness), NoteTool::Mute);
    key(&mut harness, none, egui::Key::Num1);
    assert_eq!(tool(&harness), NoteTool::Select);

    // Ctrl and the arrows pick the next and the previous note, in time and then from the lowest
    // key: the first where none is picked.
    key(&mut harness, command, egui::Key::ArrowUp);
    assert_eq!(picked(&harness), [(0, Ok(60))]);
    key(&mut harness, command, egui::Key::ArrowUp);
    assert_eq!(picked(&harness), [(0, Ok(64))]);
    key(&mut harness, command, egui::Key::ArrowDown);
    assert_eq!(picked(&harness), [(0, Ok(60))]);

    // Z makes the rows as high as shows the picked note, Shift+Z as high as shows them all.
    let height = |harness: &Harness<'static, App>| harness.state().audio_editor().notes().rows().1;
    key(&mut harness, none, egui::Key::Z);
    let one = height(&harness);
    key(&mut harness, shift, egui::Key::Z);
    let all = height(&harness);
    assert!(one > all && all >= 6.0, "one note's rows are higher than all the notes': {one} and {all}");

    // A click on a key of the column picks the notes that sound on that key, and no other.
    let row = harness.get_by_label("Chord note E3").rect().center().y;
    let column = harness.get_by_label("Chord note keys").rect();
    let on_key = egui::pos2(column.center().x, row);
    drag_from_to(&mut harness, on_key, on_key);
    let on_it = picked(&harness);
    assert!(on_it.contains(&(0, Ok(64))), "{on_it:?}");
    assert!(!on_it.contains(&(0, Ok(60))) && !on_it.contains(&(0, Ok(67))), "{on_it:?}");
}

/// Notes copied in one chord are pasted where the time selection starts: in the chord struck
/// there, made from its notes nearest in pitch.
#[test]
fn copied_notes_are_pasted_at_the_time_selection() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-paste");
    let mut harness = opened(saved(&dir, &two_chords()));
    harness.get_by_label("Find notes").click();
    harness.run_steps(2);
    finish_search(&mut harness);
    let found = notes(&harness).unwrap_or_else(|| panic!("no notes were taken"));
    assert_eq!(found.chords.len(), 2, "{found:?}");

    // The first chord's A2 copied.
    let bar = harness.get_by_label("Chord note A2").rect();
    let on = egui::pos2(bar.left() + 20.0, bar.center().y);
    drag_from_to(&mut harness, on, on);
    clipboard(&mut harness, egui::Event::Copy);
    assert_eq!(harness.state().audio_editor().notes().copied(), 1);

    // A time selection painted on the waveform strip from the second chord's strike on.
    let second = harness.get_by_label("Chord note G2, chord 2").rect();
    let strip = harness.get_by_label("Chord notes").rect().top() + 6.0;
    drag_from_to(&mut harness, egui::pos2(second.left(), strip), egui::pos2(second.left() + 60.0, strip));
    let span = harness.state().audio_editor().span().unwrap_or_else(|| panic!("no time selection"));
    paste(&mut harness);

    // An A2 in the second chord, made from its note nearest in pitch (G2, two semitones up),
    // from where the selection starts.
    let now = notes(&harness).unwrap_or_else(|| panic!("the notes are gone"));
    assert!(now.chords[0].added.is_empty(), "{now:?}");
    let added = &now.chords[1].added;
    assert_eq!(added.iter().map(|n| (n.from, n.semitones)).collect::<Vec<_>>(), [(55, 2.0)]);
    let starts = now.chords[1].start + added[0].at;
    assert!((0.99..1.3).contains(&starts), "it starts at the selection ({span:?}): {starts}");
    assert_eq!(picked(&harness), [(1, Err(0))]);
}

/// A note's menu has the clipboard too, for the note it was opened on when that one is not
/// picked, and the rows' menu pastes where it was opened.
#[test]
fn the_menus_copy_a_note_and_paste_it_where_they_were_opened() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-menu-clipboard");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
    rows_above(&mut harness);
    let added = |harness: &Harness<'static, App>| -> Vec<(u8, f64)> {
        let found = notes(harness).unwrap_or_else(|| panic!("the notes are gone"));
        found.chords[0].added.iter().map(|note| (note.from, note.semitones)).collect()
    };
    let secondary = |harness: &mut Harness<'static, App>, at: egui::Pos2| {
        harness.hover_at(at);
        harness.step();
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        harness.run();
    };

    // Nothing is copied yet, so the rows' menu has nothing to paste.
    let third = harness.get_by_label("Chord note E3").rect();
    let fifth = harness.get_by_label("Chord note G3").rect();
    let row = (third.center().y - fifth.center().y) / 3.0;
    let empty = egui::pos2(third.left() + 60.0, fifth.center().y - 2.0 * row);
    secondary(&mut harness, empty);
    harness.get_by_label("Paste here").click();
    harness.run();
    assert_eq!(added(&harness), Vec::new());
    harness.key_press(egui::Key::Escape);
    harness.run();

    // Copy on the fifth, which is not picked: it alone is copied, and picked.
    harness.get_by_label("Chord note G3").click_secondary();
    harness.run();
    harness.get_by_label("Copy").click();
    harness.run();
    assert_eq!(harness.state().audio_editor().notes().copied(), 1);
    assert_eq!(picked(&harness), [(0, Ok(67))]);

    // Pasted from the rows' menu: a note on the fifth's key, made from the fifth.
    secondary(&mut harness, empty);
    harness.get_by_label("Paste here").click();
    harness.run();
    assert_eq!(added(&harness), [(67, 0.0)]);

    // Cut on the pasted note takes it away in one step, and it is the one copied now.
    harness.get_by_label("Added note G3").click_secondary();
    harness.run();
    harness.get_by_label("Cut").click();
    harness.run();
    assert_eq!((added(&harness), harness.state().audio_editor().notes().copied()), (Vec::new(), 1));
    undo(&mut harness);
    assert_eq!(added(&harness), [(67, 0.0)]);
}

/// The header has the piano roll's tools that mean something to a chord's notes, its clipboard
/// buttons and the grid: Draw adds a note with a click, Erase and Mute take a click on a note,
/// and the clipboard buttons do what their keys do.
#[test]
fn the_header_has_the_piano_rolls_tools_and_clipboard_buttons() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-tools");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
    rows_above(&mut harness);
    let chord = |harness: &Harness<'static, App>| {
        let found = notes(harness).unwrap_or_else(|| panic!("the notes are gone"));
        found.chords[0].clone()
    };
    let added = |harness: &Harness<'static, App>| -> Vec<(u8, f64)> {
        chord(harness).added.iter().map(|note| (note.from, note.semitones)).collect()
    };
    let gains = |harness: &Harness<'static, App>| -> Vec<f64> { chord(harness).notes.iter().map(|n| n.gain).collect() };
    let click = |harness: &mut Harness<'static, App>, label: &str| {
        harness.get_by_label(label).click();
        harness.run();
    };
    let on = |harness: &Harness<'static, App>, label: &str| {
        let rect = harness.get_by_label(label).rect();
        egui::pos2(rect.left() + 20.0, rect.center().y)
    };
    // A clipboard button is named with its key as this system writes it (Ctrl+C, or the Mac's).
    let press = |harness: &mut Harness<'static, App>, name: &str, action: &str| {
        let key = harness.state().keymap().label(action).unwrap_or_else(|| panic!("{action} has no key"));
        click(harness, &format!("{name} ({key})"));
    };
    assert!(harness.query_by_label_contains("Editor grid:").is_some(), "the grid is in the header");

    // With no note picked there is nothing to copy; nothing is copied, so nothing to paste.
    press(&mut harness, "Copy", "selection.copy");
    press(&mut harness, "Paste", "selection.paste");
    assert_eq!((harness.state().audio_editor().notes().copied(), added(&harness)), (0, Vec::new()));

    // Draw: one click on an empty row adds a note there, two rows above the fifth.
    click(&mut harness, "Draw (2)");
    let (third, fifth) = (on(&harness, "Chord note E3"), on(&harness, "Chord note G3"));
    let row = (third.y - fifth.y) / 3.0;
    let empty = egui::pos2(third.x + 60.0, fifth.y - 2.0 * row);
    drag_from_to(&mut harness, empty, empty);
    assert_eq!(added(&harness), [(67, 2.0)]);
    // A click on a note with Draw picks it and adds nothing.
    drag_from_to(&mut harness, third, third);
    assert_eq!((added(&harness).len(), picked(&harness)), (1, vec![(0, Ok(64))]));

    // Erase: a click removes the added note and silences a found one.
    click(&mut harness, "Erase (4)");
    let at = on(&harness, "Added note A3");
    drag_from_to(&mut harness, at, at);
    assert!(added(&harness).is_empty());
    drag_from_to(&mut harness, third, third);
    assert_eq!(gains(&harness), [1.0, 0.0, 1.0]);

    // Mute: a click brings a silent note back, and silences one that sounds.
    click(&mut harness, "Mute (6)");
    drag_from_to(&mut harness, third, third);
    drag_from_to(&mut harness, fifth, fifth);
    assert_eq!(gains(&harness), [1.0, 1.0, 0.0]);
    drag_from_to(&mut harness, fifth, fifth);
    assert_eq!(gains(&harness), [1.0, 1.0, 1.0]);
    // Neither tool moves a note it is dragged on.
    drag_from_to(&mut harness, third, third - egui::vec2(0.0, row));
    assert!(chord(&harness).notes.iter().all(|note| note.semitones == 0.0));

    // Select again: the fifth picked, copied and pasted with the buttons, then cut.
    click(&mut harness, "Select (1)");
    drag_from_to(&mut harness, fifth, fifth);
    assert_eq!(picked(&harness), [(0, Ok(67))]);
    press(&mut harness, "Copy", "selection.copy");
    assert_eq!(harness.state().audio_editor().notes().copied(), 1);
    press(&mut harness, "Paste", "selection.paste");
    assert_eq!((added(&harness), picked(&harness)), (vec![(67, 0.0)], vec![(0, Err(0))]));
    press(&mut harness, "Cut", "selection.cut");
    assert!(added(&harness).is_empty());
    // What the button copied, Ctrl+V pastes.
    paste(&mut harness);
    assert_eq!(added(&harness), [(67, 0.0)]);
    // Duplicate puts a copy after the picked note.
    let mut short = clip_address(&harness);
    (short["added"], short["length"]) = (json!(0), json!(0.2));
    harness.state_mut().run(&Action::new("clip.setNote", short));
    harness.run();
    press(&mut harness, "Duplicate", "selection.duplicate");
    assert_eq!(added(&harness), [(67, 0.0), (67, 0.0)]);
}

#[test]
fn replacing_a_selected_added_note_does_not_select_its_successor() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = crate::temp_dir::TempDir::new("ui-notes-replace");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
    let center = harness.get_by_label("Chord note G3").rect().center();
    drag_from_to(&mut harness, center, center);
    clipboard(&mut harness, egui::Event::Copy);
    paste(&mut harness);
    assert_eq!(picked(&harness), [(0, Err(0))]);
    let mut params = clip_address(&harness);
    params["notes"] = json!([{"added":0,"remove":true},{"from":60,"semitones":2}]);
    harness.state_mut().run(&Action::new("clip.setNotes", params));
    harness.run();
    assert_eq!(notes(&harness).unwrap_or_else(|| panic!("missing notes")).chords[0].added[0].from, 60);
    assert!(picked(&harness).is_empty());
}
