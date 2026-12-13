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
    let dir = crate::temp_dir::TempDir::new("ui-notes-add");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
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
    // The rows make room for it: it lies two rows above the fifth, which is three above the third.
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
    let dir = crate::temp_dir::TempDir::new("ui-notes-pick");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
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
    let dir = crate::temp_dir::TempDir::new("ui-notes-rows-menu");
    let mut harness = opened_notes(&dir, &[60, 64, 67]);
    take_notes(&mut harness, &[60, 64, 67]);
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

/// Renders the Notes tab with a loop's two chords, a note moved, one made shorter, one silenced,
/// one added and two picked, to `target/ui-snapshots/audio-notes.png`, to look it over. Needs a GPU adapter, so
/// it runs only when asked: `cargo test -p suhina-ui --test main -- --ignored render_the_notes_tab`.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_the_notes_tab() {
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
