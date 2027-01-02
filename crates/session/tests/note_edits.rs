// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Experimental: the notes of a struck chord in an audio clip, found and edited in place
//! (`clip.findNotes`, `clip.takeNotes`, `clip.setNote`, `clip.setNotes`, `clip.addNote`,
//! `clip.removeNote`, `clip.clearNotes`). The offline render is
//! the oracle: a clip whose note was moved plays as the chord struck with that note moved.
#![allow(clippy::unwrap_used, clippy::panic)] // test helpers outside #[test] functions

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_engine::{AudioData, RenderInputs, Renderer, render_offline_from};
use suhina_model::{AudioPool, LaneData};
use suhina_session::{Player, SearchPhase, Session, blank_project};
use suhina_test_support::{WavFormat, struck_strings, write_wav};

use crate::support::run;
use crate::temp_dir::TempDir;

const SR: u32 = 48_000;
/// The files' own rate: low, so a search is quick.
const RATE: u32 = 22_050;
const SECONDS: f64 = 2.0;
/// How much closer than this, in dB, a moved note's render is to the chord struck that way.
const MOVED_DB: f64 = 20.0;

/// Strings struck together: each a key, how far it is tuned from it in semitones, and its gain.
fn chord(strings: &[(u8, f64, f64)]) -> Vec<f32> {
    struck_strings(RATE, SECONDS, strings)
}

/// A mono file of the strings on `keys` struck together as they are.
fn chord_file(dir: &Path, name: &str, keys: &[u8]) -> PathBuf {
    let path = dir.join(name);
    let strings: Vec<_> = keys.iter().map(|key| (*key, 0.0, 1.0)).collect();
    write_wav(&path, RATE, 1, WavFormat::Float32, &chord(&strings));
    path
}

/// A blank project with the file as the one clip of track 3, saved in `dir` if `saved`.
fn session_with(dir: &Path, file: &Path, saved: bool) -> Session {
    let mut session = Session::new(blank_project());
    run(&mut session, "clip.addFiles", json!({ "paths": [file.display().to_string()], "track": 3, "start": 0.0 }))
        .unwrap();
    if saved {
        session.save(&dir.join("song.suhina"), false).unwrap();
    }
    session
}

fn clip() -> Value {
    json!({ "track": 3, "index": 0 })
}

fn with(extra: Value) -> Value {
    let mut params = clip();
    for (name, value) in extra.as_object().unwrap() {
        params[name] = value.clone();
    }
    params
}

/// The search for `keys` in the whole file, waited for.
fn find(session: &mut Session, keys: &[u8]) {
    run(session, "clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS, "keys": keys }))).unwrap();
    session.sync_note_search();
    let view = session.note_search_view().unwrap();
    assert_eq!(view.phase, SearchPhase::Ready, "{:?}", view.message);
}

/// The file the first audio clip's content plays.
fn file(session: &Session) -> String {
    session
        .project()
        .contents
        .iter()
        .find_map(|content| {
            content.lanes.iter().find_map(|lane| match &lane.data {
                LaneData::Audio(region) => Some(region.file.clone()),
                LaneData::Notes(_) => None,
            })
        })
        .unwrap()
}

fn notes(session: &Session) -> Option<suhina_session::NoteEdits> {
    session.project().contents.iter().find_map(|content| session.note_edits(content.id))
}

fn render_with(session: &Session, pool: &AudioPool) -> Vec<f32> {
    render_offline_from(session.project(), RenderInputs::from_audio(pool, suhina_session::devices()), SR, 512, None)
        .unwrap()
}

fn render(session: &Session) -> Vec<f32> {
    render_with(session, session.audio())
}

/// `reference` against what `tried` gets wrong of it, in dB.
fn sdr(reference: &[f32], tried: &[f32]) -> f64 {
    assert_eq!(reference.len(), tried.len());
    let signal: f64 = reference.iter().map(|x| f64::from(*x).powi(2)).sum();
    let error: f64 = reference.iter().zip(tried).map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum();
    10.0 * (signal / error.max(1e-30)).log10()
}

/// What the project plays when the file its clip plays holds `strings` struck together.
fn render_of(session: &Session, strings: &[(u8, f64, f64)]) -> Vec<f32> {
    let mut pool = session.audio().clone();
    let samples = chord(strings).iter().flat_map(|x| [*x, *x]).collect();
    pool.files.insert(file(session), std::sync::Arc::new(AudioData { sample_rate: RATE, channels: 2, samples }));
    render_with(session, &pool)
}

#[test]
fn a_chords_note_is_found_taken_moved_and_played() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-move");
    let mut session = session_with(&dir, &chord_file(&dir, "chord.wav", &[60, 64, 67]), true);
    let source = file(&session);
    let untouched = session.project().clone();
    let before = render(&session);

    // A search changes nothing, and neither does asking how it stands.
    find(&mut session, &[60, 64, 67]);
    let status = run(&mut session, "clip.noteSearch", json!({})).unwrap();
    assert_eq!((status["status"].as_str(), &status["chords"][0]["keys"]), (Some("ready"), &json!([60, 64, 67])));
    assert_eq!(session.project(), &untouched);

    // Taken, the notes are on the clip, and it still plays its file.
    let taken = run(&mut session, "clip.takeNotes", clip()).unwrap();
    assert_eq!(taken["chords"][0]["notes"].as_array().map(Vec::len), Some(3));
    let found = notes(&session).unwrap();
    assert_eq!(found.chords.len(), 1);
    let struck = &found.chords[0];
    assert_eq!(struck.notes.iter().map(|n| n.key).collect::<Vec<_>>(), [60, 64, 67]);
    assert_eq!((found.source.as_str(), struck.start, struck.end), (source.as_str(), 0.0, SECONDS));
    for note in &struck.notes {
        let hz = 440.0 * 2.0_f64.powf((f64::from(note.key) - 69.0) / 12.0);
        assert!((note.f0_hz / hz - 1.0).abs() < 0.003, "{note:?}");
        assert!(note.level > 0.01 && note.seconds > 0.5 && !note.edited(), "{note:?}");
    }
    assert_eq!(file(&session), source);
    assert_eq!(render(&session), before);
    let took = session.project().clone();

    // The third moved down a semitone: a new file next to the project, which plays as the
    // minor chord struck does.
    let moved = run(&mut session, "clip.setNote", with(json!({ "key": 64, "semitones": -1 }))).unwrap();
    let edited = file(&session);
    assert_eq!(moved["file"].as_str(), Some(edited.as_str()));
    assert_ne!(edited, source);
    assert_eq!(Path::new(&edited).parent(), Some(dir.join("Note edits").as_path()));
    assert!(Path::new(&edited).is_file());
    assert_eq!(notes(&session).unwrap().chords[0].notes[1].semitones, -1.0);
    let minor = render_of(&session, &[(60, 0.0, 1.0), (64, -1.0, 1.0), (67, 0.0, 1.0)]);
    let after = render(&session);
    assert!(sdr(&minor, &after) > MOVED_DB, "{} dB", sdr(&minor, &after));
    assert!(sdr(&minor, &before) < 6.0, "{} dB", sdr(&minor, &before));
    let moved_project = session.project().clone();

    // One step back and forth.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &took);
    assert_eq!(render(&session), before);
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project(), &moved_project);
    assert_eq!(render(&session), after);

    // Its gain is set apart from where it is; silent, the chord is the fifth alone.
    run(&mut session, "clip.setNote", with(json!({ "key": 64, "gain": 0 }))).unwrap();
    let note = notes(&session).unwrap().chords[0].notes[1];
    assert_eq!((note.semitones, note.gain), (-1.0, 0.0));
    assert_ne!(file(&session), edited, "every edit is a file of its own, so undo finds the earlier one");
    let fifth = render_of(&session, &[(60, 0.0, 1.0), (67, 0.0, 1.0)]);
    assert!(sdr(&fifth, &render(&session)) > MOVED_DB, "{} dB", sdr(&fifth, &render(&session)));

    // Back where it was found, the clip plays its own file again.
    run(&mut session, "clip.setNote", with(json!({ "key": 64, "semitones": 0, "gain": 1 }))).unwrap();
    assert_eq!(file(&session), source);
    assert_eq!(render(&session), before);

    // A search for other keys keeps the edits of the notes it finds again.
    run(&mut session, "clip.setNote", with(json!({ "key": 67, "gain": 0.5 }))).unwrap();
    find(&mut session, &[64, 67]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    let again = notes(&session).unwrap();
    assert_eq!(again.chords[0].notes.iter().map(|n| (n.key, n.gain)).collect::<Vec<_>>(), [(64, 1.0), (67, 0.5)]);
    assert_eq!(again.source, source);
    assert_ne!(file(&session), source);

    // Cleared, nothing of them is left, and undo brings them back.
    let edited = session.project().clone();
    run(&mut session, "clip.clearNotes", clip()).unwrap();
    assert_eq!(session.project(), &untouched);
    assert_eq!(render(&session), before);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &edited);
}

#[test]
fn found_notes_are_saved_and_edited_again_in_the_opened_project() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-save");
    let mut session = session_with(&dir, &chord_file(&dir, "chord.wav", &[57, 60, 64]), true);
    let source = file(&session);
    find(&mut session, &[57, 60, 64]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    run(&mut session, "clip.setNote", with(json!({ "key": 60, "semitones": 1 }))).unwrap();
    let saved = notes(&session).unwrap();
    session.save(&dir.join("song.suhina"), false).unwrap();

    // The opened project plays the edited file and knows the notes; no search is behind them,
    // and the file they were found in is not loaded until an edit needs it.
    let (mut opened, warnings) = Session::open(&dir.join("song.suhina")).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.is_empty(), "{warnings:?}");
    let (audio, missed) = suhina_media::load_project_audio(opened.project(), &dir);
    assert!(missed.is_empty(), "{missed:?}");
    opened.set_audio(audio);
    assert!(!opened.audio().files.contains_key(&source));
    let reopened = notes(&opened).unwrap();
    assert_eq!(reopened.chords, saved.chords);
    assert_eq!(reopened.source, "chord.wav");
    assert_eq!(reopened.source_absolute.as_deref(), Some(source.as_str()));
    assert!(opened.note_search_view().is_none());
    let major = render_of(&opened, &[(57, 0.0, 1.0), (60, 1.0, 1.0), (64, 0.0, 1.0)]);
    assert!(sdr(&major, &render(&opened)) > MOVED_DB, "{} dB", sdr(&major, &render(&opened)));

    run(&mut opened, "clip.setNote", with(json!({ "key": 60, "semitones": 0 }))).unwrap();
    assert_eq!(file(&opened), reopened.source);
    let minor = render_of(&opened, &[(57, 0.0, 1.0), (60, 0.0, 1.0), (64, 0.0, 1.0)]);
    assert!(sdr(&minor, &render(&opened)) > 60.0, "the file as it was: {} dB", sdr(&minor, &render(&opened)));
    run(&mut opened, "clip.setNote", with(json!({ "key": 60, "gain": 0 }))).unwrap();
    let pair = render_of(&opened, &[(57, 0.0, 1.0), (64, 0.0, 1.0)]);
    assert!(sdr(&pair, &render(&opened)) > MOVED_DB, "{} dB", sdr(&pair, &render(&opened)));
}

#[test]
fn notes_are_found_without_being_told_the_keys() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-found");
    let mut session = session_with(&dir, &chord_file(&dir, "string.wav", &[57]), true);
    run(&mut session, "clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS }))).unwrap();
    session.sync_note_search();
    let status = run(&mut session, "clip.noteSearch", json!({})).unwrap();
    assert_eq!(status["status"].as_str(), Some("ready"), "{status}");
    let keys = status["chords"][0]["keys"].as_array().unwrap();
    assert!(keys.contains(&json!(57)) && keys.len() <= 16, "{keys:?}");
    assert_eq!(status["done"], status["total"]);
}

#[test]
fn a_cancelled_search_and_a_clip_that_is_gone_take_nothing() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-cancel");
    let mut session = session_with(&dir, &chord_file(&dir, "chord.wav", &[60, 67]), true);
    let untouched = session.project().clone();
    assert_eq!(run(&mut session, "clip.noteSearch", json!({})).unwrap()["status"].as_str(), Some("none"));
    assert_eq!(run(&mut session, "clip.cancelNoteSearch", json!({})).unwrap()["cancelled"], json!(false));
    assert!(session.execute("clip.takeNotes", &clip()).is_err());

    // The worker may have finished before the cancel: either way nothing is left to take.
    run(&mut session, "clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS, "keys": [60, 67] }))).unwrap();
    assert_eq!(run(&mut session, "clip.cancelNoteSearch", json!({})).unwrap()["cancelled"], json!(true));
    session.sync_note_search();
    assert_eq!(session.note_search_view().unwrap().phase, SearchPhase::Cancelled);
    assert!(session.execute("clip.takeNotes", &clip()).is_err());
    assert_eq!(session.project(), &untouched);

    // Found notes are not taken by a clip that is gone; back again, it takes them.
    find(&mut session, &[60, 67]);
    run(&mut session, "clip.delete", clip()).unwrap();
    let deleted = session.project().clone();
    assert!(session.execute("clip.takeNotes", &clip()).is_err());
    assert_eq!(session.project(), &deleted);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &untouched);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    assert_eq!(notes(&session).map(|found| found.notes().count()), Some(2));
}

#[test]
fn what_cannot_be_found_or_edited_is_refused_and_changes_nothing() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-refused");
    // The project is not saved: notes are found and taken, and no edit has a folder to go to.
    let mut session = session_with(&dir, &chord_file(&dir, "chord.wav", &[60, 67]), false);
    let untouched = session.project().clone();
    let range = json!({ "start": 0.0, "end": SECONDS });
    for (id, params) in [
        ("clip.findNotes", clip()),
        ("clip.findNotes", with(json!({ "start": 0.0 }))),
        ("clip.findNotes", with(json!({ "start": "0", "end": 1.0 }))),
        ("clip.findNotes", with(json!({ "start": -0.5, "end": 1.0 }))),
        ("clip.findNotes", with(json!({ "start": 1.0, "end": 1.05 }))),
        ("clip.findNotes", with(json!({ "start": 1.0, "end": 0.5 }))),
        ("clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS + 0.5 }))),
        ("clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS, "keys": [] }))),
        ("clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS, "keys": [60, 128] }))),
        ("clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS, "keys": [60.5] }))),
        ("clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS, "keys": [60, 60] }))),
        ("clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS, "keys": (40..57).collect::<Vec<u8>>() }))),
        ("clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS, "keys": "60" }))),
        ("clip.findNotes", json!({ "track": 3, "index": 7, "start": 0.0, "end": SECONDS })),
        ("clip.findNotes", json!({ "start": 0.0, "end": SECONDS })),
        ("clip.takeNotes", clip()),
        ("clip.setNote", with(json!({ "key": 60, "gain": 0 }))),
        ("clip.clearNotes", clip()),
    ] {
        assert!(session.execute(id, &params).is_err(), "{id} {params}");
        assert_eq!(session.project(), &untouched, "{id} {params}");
        assert!(session.note_search_view().is_none(), "{id} {params}");
    }

    find(&mut session, &[60, 67]);
    assert!(session.execute("clip.findNotes", &with(range.clone())).is_ok(), "a finished search makes way");
    session.sync_note_search();
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    let took = session.project().clone();
    let unsaved = session.execute("clip.setNote", &with(json!({ "key": 60, "gain": 0 }))).unwrap_err();
    assert!(String::from(unsaved).contains("save the project first"));
    for params in [
        clip(),
        with(json!({ "key": 60 })),
        with(json!({ "gain": 0.5 })),
        with(json!({ "key": 64, "gain": 0.5 })),
        with(json!({ "key": 128, "gain": 0.5 })),
        with(json!({ "key": 60.5, "gain": 0.5 })),
        with(json!({ "key": "60", "gain": 0.5 })),
        with(json!({ "key": 60, "gain": -0.1 })),
        with(json!({ "key": 60, "gain": 4.5 })),
        with(json!({ "key": 60, "gain": "loud" })),
        with(json!({ "key": 60, "semitones": 24.5 })),
        with(json!({ "key": 60, "semitones": -25 })),
        json!({ "track": 3, "index": 7, "key": 60, "gain": 0.5 }),
    ] {
        assert!(session.execute("clip.setNote", &params).is_err(), "{params}");
        assert_eq!(session.project(), &took, "{params}");
    }

    // A MIDI clip has no notes to find in audio.
    let mut midi = Session::new(blank_project());
    run(&mut midi, "clip.create", json!({ "track": 1, "start": 0.0, "length": 4.0 })).unwrap();
    let before = midi.project().clone();
    for id in ["clip.findNotes", "clip.takeNotes", "clip.clearNotes"] {
        let params = json!({ "track": 1, "index": 0, "start": 0.0, "end": 1.0 });
        assert!(midi.execute(id, &params).is_err(), "{id}");
        assert_eq!(midi.project(), &before, "{id}");
    }
}

#[test]
fn notes_that_do_not_read_whole_are_no_notes() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-malformed");
    let session = session_with(&dir, &chord_file(&dir, "chord.wav", &[60, 67]), false);
    let note = |key: Value| json!([key, 261.6, 0.0003, 0.2, 1.5, 0.0, 1.0, null]);
    let struck = |start: f64, notes: Vec<Value>| json!({ "start": start, "end": start + 1.5, "notes": notes });
    let of = |chords: Vec<Value>| json!({ "version": 1, "source": "chord.wav", "absolute": null, "chords": chords });
    let whole = |notes: Vec<Value>| of(vec![struck(0.0, notes)]);
    // Without one of the fields of the whole, or of its chord.
    let without = |field: &str| {
        let mut value = whole(vec![note(json!(60))]);
        if value.as_object_mut().unwrap().remove(field).is_none() {
            value["chords"][0].as_object_mut().unwrap().remove(field).unwrap();
        }
        value.to_string().into_bytes()
    };
    let changed = |index: usize, value: Value| {
        let mut one = note(json!(60));
        one[index] = value;
        whole(vec![one]).to_string().into_bytes()
    };
    let with_added = |added: Value| {
        let mut value = whole(vec![note(json!(60))]);
        value["chords"][0]["added"] = added;
        value.to_string().into_bytes()
    };
    let mut cases: Vec<(&str, Vec<u8>)> = vec![
        ("nothing", Vec::new()),
        ("not JSON", b"\xff\x00notes".to_vec()),
        (
            "cut short",
            br#"{"version":1,"source":"chord.wav","chords":[{"start":0.0,"end":1.5,"notes":[[60,261.6"#.to_vec(),
        ),
        ("not an object", b"[1, 2, 3]".to_vec()),
        ("too long", {
            let mut data = whole(vec![note(json!(60))]).to_string().into_bytes();
            data.resize(256 * 1024 + 1, b' ');
            data
        }),
        ("no version", without("version")),
        ("no source", without("source")),
        ("no start", without("start")),
        ("no end", without("end")),
        ("no notes", without("notes")),
        ("no chords", without("chords")),
        ("an empty list of chords", of(Vec::new()).to_string().into_bytes()),
        (
            "too many chords",
            of((0..33).map(|i| struck(f64::from(i) * 2.0, vec![note(json!(60))])).collect()).to_string().into_bytes(),
        ),
        (
            "a chord before the one before it",
            of(vec![struck(2.0, vec![note(json!(60))]), struck(1.0, vec![note(json!(60))])]).to_string().into_bytes(),
        ),
        ("a chord that is no object", of(vec![json!([0.0, 1.5])]).to_string().into_bytes()),
        ("a later version", {
            let mut value = whole(vec![note(json!(60))]);
            value["version"] = json!(2);
            value.to_string().into_bytes()
        }),
        ("an end before the start", {
            let mut value = whole(vec![note(json!(60))]);
            value["chords"][0]["end"] = json!(-1.0);
            value.to_string().into_bytes()
        }),
        ("too many notes", whole((40..57).map(|key| note(json!(key))).collect()).to_string().into_bytes()),
        ("a key twice", whole(vec![note(json!(60)), note(json!(60))]).to_string().into_bytes()),
        ("a note cut short", whole(vec![json!([60, 261.6, 0.0003])]).to_string().into_bytes()),
        ("a note that is no list", whole(vec![json!("C3")]).to_string().into_bytes()),
        ("added notes that are no list", with_added(json!({ "from": 60 }))),
        ("an added note that is no list", with_added(json!(["C3"]))),
        ("an added note cut short", with_added(json!([[60, 7.0, 1.0]]))),
        ("too many added notes", with_added(json!(vec![json!([60, 7.0, 1.0, 0.0, null]); 17]))),
    ];
    for (index, value) in [
        // Made from a key that is no note of the chord, or that is no key.
        (0, json!(64)),
        (0, json!(60.5)),
        (0, json!("60")),
        (1, json!(24.5)),
        (1, Value::Null),
        (2, json!(-0.1)),
        (2, json!(4.5)),
        (3, json!(-0.5)),
        (3, json!(21.0)),
        (4, json!(0.001)),
        (4, json!(21.0)),
        (4, json!("long")),
    ] {
        let mut added = json!([60, 7.0, 1.0, 0.25, null]);
        added[index] = value;
        cases.push(("an added note's value out of range", with_added(json!([added]))));
    }
    for (index, value) in [
        (0, json!(128)),
        (0, json!(-1)),
        (0, json!(60.5)),
        (0, json!("60")),
        (1, json!(0.0)),
        (1, json!(1e9)),
        (2, json!(-0.1)),
        (2, json!(0.5)),
        (3, json!(-1.0)),
        (4, json!(21.0)),
        (5, json!(24.5)),
        (5, json!(-25.0)),
        (6, json!(-0.1)),
        (6, json!(4.5)),
        (6, Value::Null),
        (7, json!(0.001)),
        (7, json!(21.0)),
        (7, json!("long")),
    ] {
        cases.push(("a value out of range", changed(index, value)));
    }

    for (what, data) in cases {
        let mut project = session.project().clone();
        let content =
            project.contents.iter_mut().find(|c| c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))));
        content.unwrap().extensions.0.push(suhina_model::Extension {
            format: "suhina".into(),
            key: "note_edits".into(),
            data: data.clone(),
        });
        let mut opened = Session::new(project);
        let shown = String::from_utf8_lossy(&data).chars().take(120).collect::<String>();
        assert!(notes(&opened).is_none(), "{what}: {shown}");
        let before = opened.project().clone();
        for (id, params) in [("clip.setNote", with(json!({ "key": 60, "gain": 0 }))), ("clip.clearNotes", clip())] {
            let refused = String::from(opened.execute(id, &params).unwrap_err());
            assert!(refused.contains("no found notes"), "{what}: {id} said {refused}");
            assert_eq!(opened.project(), &before, "{what}: {id}");
        }
    }

    // The same data, whole, is one note; so is one that was made shorter, and two chords are two.
    let mut project = session.project().clone();
    project
        .contents
        .iter_mut()
        .find(|c| c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))))
        .unwrap()
        .extensions
        .0
        .push(suhina_model::Extension {
            format: "suhina".into(),
            key: "note_edits".into(),
            data: whole(vec![note(json!(60))]).to_string().into_bytes(),
        });
    assert_eq!(notes(&Session::new(project.clone())).unwrap().notes().count(), 1);
    let content = project.contents.iter_mut().find(|c| !c.extensions.0.is_empty()).unwrap();
    let mut shorter = note(json!(60));
    shorter[7] = json!(0.4);
    content.extensions.0[0].data =
        of(vec![struck(0.0, vec![shorter]), struck(1.5, vec![note(json!(64))])]).to_string().into_bytes();
    let read = notes(&Session::new(project.clone())).unwrap();
    assert_eq!(read.chords.len(), 2);
    assert_eq!((read.chords[0].notes[0].length, read.chords[1].notes[0].length), (Some(0.4), None));
    assert!(read.chords.iter().all(|chord| chord.added.is_empty()));

    // A note made longer than it was found reads whole, and so do the notes added to a chord.
    let content = project.contents.iter_mut().find(|c| !c.extensions.0.is_empty()).unwrap();
    let mut longer = note(json!(60));
    longer[7] = json!(3.0);
    let mut chord = struck(0.0, vec![longer]);
    chord["added"] = json!([[60, 7.0, 0.5, 0.25, null], [60, -12.0, 1.0, 0.0, 0.4]]);
    content.extensions.0[0].data = of(vec![chord]).to_string().into_bytes();
    let read = notes(&Session::new(project)).unwrap();
    let chord = &read.chords[0];
    assert_eq!((chord.notes[0].length, chord.notes[0].sounds()), (Some(3.0), 3.0));
    let added: Vec<_> = chord.added.iter().map(|n| (n.from, n.semitones, n.gain, n.at, n.length)).collect();
    assert_eq!(added, [(60, 7.0, 0.5, 0.25, None), (60, -12.0, 1.0, 0.0, Some(0.4))]);
    assert_eq!((chord.sounds(&chord.added[0]), chord.sounds(&chord.added[1])), (1.5, 0.4));
}

/// The frames of a render (stereo, at `SR`) between two times of the file, in seconds.
fn between(render: &[f32], from: f64, to: f64) -> &[f32] {
    let at = |seconds: f64| (seconds * f64::from(SR)) as usize * 2;
    &render[at(from).min(render.len())..at(to).min(render.len())]
}

/// Three chords struck 1.2 seconds apart, each ringing on under the next; `silent` leaves one
/// string of one chord out.
fn three_chords(silent: Option<(usize, u8)>) -> Vec<f32> {
    three_chords_with(|chord, key| (silent != Some((chord, key))).then_some((0.0, 1.0)))
}

/// [`three_chords`] with each string as `string` says, by its chord and key: how far it is
/// tuned from its key in semitones and its gain, or left out.
fn three_chords_with(string: impl Fn(usize, u8) -> Option<(f64, f64)>) -> Vec<f32> {
    const CHORDS: [[u8; 3]; 3] = [[57, 60, 64], [55, 59, 62], [53, 58, 63]];
    let apart = (1.2 * f64::from(RATE)) as usize;
    let mut mix = vec![0.0_f32; apart * 3];
    for (index, keys) in CHORDS.iter().enumerate() {
        let strings: Vec<_> =
            keys.iter().filter_map(|key| string(index, *key).map(|(tuned, gain)| (*key, tuned, gain))).collect();
        for (slot, x) in mix.iter_mut().skip(index * apart).zip(struck_strings(RATE, 3.6, &strings)) {
            *slot += x;
        }
    }
    mix
}

/// What the project plays when the file its clip plays holds `samples`, mono.
fn render_as(session: &Session, samples: &[f32]) -> Vec<f32> {
    let mut pool = session.audio().clone();
    let samples = samples.iter().flat_map(|x| [*x, *x]).collect();
    pool.files.insert(file(session), std::sync::Arc::new(AudioData { sample_rate: RATE, channels: 2, samples }));
    render_with(session, &pool)
}

#[test]
fn a_loops_strikes_are_chords_of_their_own() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-loop");
    let path = dir.join("loop.wav");
    write_wav(&path, RATE, 1, WavFormat::Float32, &three_chords(None));
    let mut session = session_with(&dir, &path, true);
    let before = render(&session);
    run(&mut session, "clip.findNotes", with(json!({ "start": 0.0, "end": 3.6 }))).unwrap();
    session.sync_note_search();
    let status = run(&mut session, "clip.noteSearch", json!({})).unwrap();
    assert_eq!(status["status"].as_str(), Some("ready"), "{status}");
    assert_eq!(status["done"], status["total"]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();

    // Each strike is a chord from it to the next, with the keys struck there among its notes.
    let found = notes(&session).unwrap();
    assert_eq!(found.chords.len(), 3, "{found:?}");
    for (index, (chord, keys)) in found.chords.iter().zip([[57, 60, 64], [55, 59, 62], [53, 58, 63]]).enumerate() {
        let (start, end) = (index as f64 * 1.2, (index as f64 + 1.0) * 1.2);
        assert!((chord.start - start).abs() < 0.01 && (chord.end - end).abs() < 0.01, "{chord:?}");
        let has: Vec<u8> = chord.notes.iter().map(|n| n.key).collect();
        assert!(keys.iter().all(|key| has.contains(key)), "chord {index} has {has:?}");
    }

    // A note of the second chord silenced is gone from its strike on: in its chord's stretch,
    // and under the third chord, where it rang on. Nothing before its strike changes.
    run(&mut session, "clip.setNote", with(json!({ "chord": 1, "key": 59, "gain": 0 }))).unwrap();
    assert_eq!(notes(&session).unwrap().chords[1].notes.iter().find(|n| n.key == 59).unwrap().gain, 0.0);
    let edited = render(&session);
    let same = sdr(between(&before, 0.0, 1.15), between(&edited, 0.0, 1.15));
    assert!(same > 60.0, "the first chord changed: {same} dB");
    let expected = render_as(&session, &three_chords(Some((1, 59))));
    for (from, to) in [(1.3, 2.3), (2.5, 3.5)] {
        let (hit, left) = (
            sdr(between(&expected, from, to), between(&edited, from, to)),
            sdr(between(&expected, from, to), between(&before, from, to)),
        );
        assert!(hit > left + 6.0 && hit > 12.0, "{from} to {to} s: silenced {hit} dB, untouched {left} dB");
    }

    // The same chord searched again with its keys named gives way alone, and keeps the edit.
    let second = found.chords[1].clone();
    run(
        &mut session,
        "clip.findNotes",
        with(json!({ "start": second.start, "end": second.end, "keys": [55, 59, 62] })),
    )
    .unwrap();
    session.sync_note_search();
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    let again = notes(&session).unwrap();
    assert_eq!((again.chords.len(), &again.chords[0], &again.chords[2]), (3, &found.chords[0], &found.chords[2]));
    assert_eq!((again.chords[1].start, again.chords[1].end), (second.start, second.end));
    assert_eq!(
        again.chords[1].notes.iter().map(|n| (n.key, n.gain)).collect::<Vec<_>>(),
        [(55, 1.0), (59, 0.0), (62, 1.0)]
    );

    // A chord that is not there is refused, and one chord cleared leaves the others.
    let kept = session.project().clone();
    for (id, params) in [
        ("clip.setNote", json!({ "chord": 3, "key": 59, "gain": 1 })),
        ("clip.setNote", json!({ "chord": -1, "key": 59, "gain": 1 })),
        ("clip.setNote", json!({ "chord": 1.5, "key": 59, "gain": 1 })),
        ("clip.setNote", json!({ "chord": 0, "key": 59, "gain": 1 })),
        ("clip.clearNotes", json!({ "chord": 3 })),
        ("clip.clearNotes", json!({ "chord": "second" })),
    ] {
        assert!(session.execute(id, &with(params.clone())).is_err(), "{id} {params}");
        assert_eq!(session.project(), &kept, "{id} {params}");
    }
    run(&mut session, "clip.clearNotes", with(json!({ "chord": 1 }))).unwrap();
    let left = notes(&session).unwrap();
    assert_eq!(left.chords, [found.chords[0].clone(), found.chords[2].clone()]);
    assert_eq!(render(&session), before, "nothing is edited any more");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &kept);
    // The last chords cleared one by one leave no notes at all.
    run(&mut session, "clip.clearNotes", with(json!({ "chord": 0 }))).unwrap();
    run(&mut session, "clip.clearNotes", with(json!({ "chord": 0 }))).unwrap();
    run(&mut session, "clip.clearNotes", with(json!({ "chord": 0 }))).unwrap();
    assert!(notes(&session).is_none());
}

/// The loop of [`three_chords`] in a saved project, its notes found and taken.
fn loop_session(dir: &Path) -> Session {
    let path = dir.join("loop.wav");
    write_wav(&path, RATE, 1, WavFormat::Float32, &three_chords(None));
    let mut session = session_with(dir, &path, true);
    run(&mut session, "clip.findNotes", with(json!({ "start": 0.0, "end": 3.6 }))).unwrap();
    session.sync_note_search();
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    session
}

/// How close `tried` is to `expected` between two moments, and how close `before` was, in dB.
fn closer(expected: &[f32], tried: &[f32], before: &[f32], (from, to): (f64, f64)) -> (f64, f64) {
    let part = |render| between(render, from, to);
    (sdr(part(expected), part(tried)), sdr(part(expected), part(before)))
}

#[test]
fn a_note_rings_on_under_the_chords_struck_after_it() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-rings");
    let mut session = loop_session(&dir);
    let before = render(&session);
    // The strings ring to the end of the file: a note sounds past its chord's end, under the
    // chords struck after it.
    let found = notes(&session).unwrap();
    for (index, chord) in found.chords.iter().enumerate().take(2) {
        for note in &chord.notes {
            assert!(note.seconds > chord.end - chord.start + 0.5, "chord {index}: {note:?}");
            assert!(chord.start + note.seconds <= 3.6 + 1e-6, "chord {index}: {note:?}");
        }
    }

    // Moved, the first chord's note is moved to its end: under the second and the third chord
    // too, and the notes struck there stay.
    // Each chord's stretch, and by how many dB the edit has to bring the sound closer to the
    // same loop with that string tuned: least under the last chord, where the note has faded to
    // a thirtieth of what is struck there.
    let stretches = [((0.1, 1.1), 6.0), ((1.3, 2.3), 6.0), ((2.5, 3.5), 3.0)];
    let result = run(&mut session, "clip.setNote", with(json!({ "chord": 0, "key": 57, "semitones": 2 }))).unwrap();
    assert!(result["chords"][0]["notes"][0]["seconds"].as_f64().unwrap() > 1.7, "{result}");
    let moved = render(&session);
    let expected = render_as(
        &session,
        &three_chords_with(|chord, key| Some((if (chord, key) == (0, 57) { 2.0 } else { 0.0 }, 1.0))),
    );
    for (stretch, gained) in stretches {
        let (hit, left) = closer(&expected, &moved, &before, stretch);
        assert!(hit > left + gained, "{stretch:?}: moved {hit} dB, untouched {left} dB");
    }

    // The project saved and opened again has no search behind it: the chords are measured
    // again from the notes as they are written, with those that ring on, and sound the same.
    session.save(&dir.join("song.suhina"), false).unwrap();
    let (mut opened, _) = Session::open(&dir.join("song.suhina")).unwrap_or_else(|e| panic!("{e}"));
    let (audio, missed) = suhina_media::load_project_audio(opened.project(), &dir);
    assert!(missed.is_empty(), "{missed:?}");
    opened.set_audio(audio);
    run(&mut opened, "clip.setNote", with(json!({ "chord": 0, "key": 57, "semitones": 1 }))).unwrap();
    run(&mut opened, "clip.setNote", with(json!({ "chord": 0, "key": 57, "semitones": 2 }))).unwrap();
    let again = sdr(&moved, &render(&opened));
    assert!(again > 30.0, "measured again: {again} dB");

    // Let go early, it is silent from there on: where it is let go, and in the chords after.
    run(&mut session, "clip.setNote", with(json!({ "chord": 0, "key": 57, "semitones": 0, "length": 1.6 }))).unwrap();
    let short = render(&session);
    let same = sdr(between(&before, 0.1, 1.1), between(&short, 0.1, 1.1));
    assert!(same > 40.0, "before it is let go: {same} dB");
    let expected = render_as(&session, &three_chords(Some((0, 57))));
    for (stretch, gained) in [((1.8, 2.3), 6.0), ((2.5, 3.5), 3.0)] {
        let (hit, left) = closer(&expected, &short, &before, stretch);
        assert!(hit > left + gained, "{stretch:?}: let go {hit} dB, untouched {left} dB");
    }

    // A chord taken away: the notes before it no longer reach the chord after it, and what is
    // let go after its own chord's stretch is let go nowhere.
    run(&mut session, "clip.setNote", with(json!({ "chord": 0, "key": 57, "semitones": 2, "length": 3.0 }))).unwrap();
    run(&mut session, "clip.clearNotes", with(json!({ "chord": 1 }))).unwrap();
    let cut = render(&session);
    let plain = render_as(&session, &three_chords(None));
    let (hit, left) = closer(&plain, &cut, &moved, (1.3, 3.5));
    assert!(hit > 60.0, "past the chord taken away: {hit} dB (moved through: {left} dB)");
    let same = sdr(between(&moved, 0.1, 1.1), between(&cut, 0.1, 1.1));
    assert!(same > 40.0, "the chord that stays: {same} dB");
}

/// The chords of [`quick_chords`].
const QUICK: [[u8; 3]; 3] = [[48, 55, 64], [50, 57, 66], [52, 59, 68]];

/// Three chords struck a fifth of a second apart, too short each to fit a decay in, mono. Each
/// is higher and twice as loud as the one before: the made-up strings have no attack noise for
/// a strike to be told by, so what is struck has to stand over what rings.
fn quick_chords(silent: Option<(usize, u8)>) -> Vec<f32> {
    let apart = (0.2 * f64::from(RATE)) as usize;
    let mut mix = vec![0.0_f32; apart * 2 + (1.0 * f64::from(RATE)) as usize];
    for (index, keys) in QUICK.iter().enumerate() {
        let strings: Vec<_> = keys
            .iter()
            .filter(|key| silent != Some((index, **key)))
            .map(|key| (*key, 0.0, 0.25 * f64::from(1 << index)))
            .collect();
        for (slot, x) in mix.iter_mut().skip(index * apart).zip(struck_strings(RATE, 1.4, &strings)) {
            *slot += x;
        }
    }
    mix
}

#[test]
fn chords_struck_quickly_have_notes_that_sound() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-quick");
    let path = dir.join("quick.wav");
    write_wav(&path, RATE, 1, WavFormat::Float32, &quick_chords(None));
    let mut session = session_with(&dir, &path, true);
    run(&mut session, "clip.findNotes", with(json!({ "start": 0.0, "end": 1.4 }))).unwrap();
    session.sync_note_search();
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    let found = notes(&session).unwrap();
    assert_eq!(found.chords.len(), 3, "{found:?}");
    for (index, (chord, keys)) in found.chords.iter().zip(QUICK).enumerate() {
        assert!((chord.start - index as f64 * 0.2).abs() < 0.01, "{chord:?}");
        for key in keys {
            let note = chord.notes.iter().find(|n| n.key == key).unwrap_or_else(|| panic!("chord {index}: {chord:?}"));
            // A note that could not be measured would start at nothing and sound for no time.
            assert!(note.level > 0.01 && note.seconds >= 0.15, "chord {index}: {note:?}");
        }
    }

    // A note of the second chord silenced is gone to the end of the file, not for the fifth
    // of a second to the next strike only.
    let before = render(&session);
    run(&mut session, "clip.setNote", with(json!({ "chord": 1, "key": 57, "gain": 0 }))).unwrap();
    let edited = render(&session);
    let expected = render_as(&session, &quick_chords(Some((1, 57))));
    for stretch in [(0.22, 0.38), (0.45, 1.3)] {
        let (hit, left) = closer(&expected, &edited, &before, stretch);
        assert!(hit > left + 3.0, "{stretch:?}: silenced {hit} dB, untouched {left} dB");
    }
}

#[test]
fn a_note_made_shorter_is_let_go_early() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-length");
    let mut session = session_with(&dir, &chord_file(&dir, "chord.wav", &[57, 60, 64]), true);
    let source = file(&session);
    let before = render(&session);
    find(&mut session, &[57, 60, 64]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    let took = session.project().clone();
    let found = notes(&session).unwrap().chords[0].notes[1];
    assert_eq!((found.key, found.length), (60, None));
    assert!(found.seconds > 1.0, "{found:?}");

    run(&mut session, "clip.setNote", with(json!({ "key": 60, "length": 0.5 }))).unwrap();
    let note = notes(&session).unwrap().chords[0].notes[1];
    assert_eq!((note.length, note.sounds(), note.edited()), (Some(0.5), 0.5, true));
    // The chord with that string faded out over the 0.15 seconds before half a second.
    let rate = f64::from(RATE);
    let string = chord(&[(60, 0.0, 1.0)]);
    let held = |n: usize| {
        let left = ((0.5 * rate - n as f64) / (0.15 * rate)).clamp(0.0, 1.0);
        (0.5 - 0.5 * (std::f64::consts::PI * left).cos()) as f32
    };
    let samples = chord(&[(57, 0.0, 1.0), (60, 0.0, 1.0), (64, 0.0, 1.0)])
        .iter()
        .zip(&string)
        .enumerate()
        .flat_map(|(n, (mix, x))| [mix - x + x * held(n); 2])
        .collect();
    let mut pool = session.audio().clone();
    pool.files.insert(file(&session), std::sync::Arc::new(AudioData { sample_rate: RATE, channels: 2, samples }));
    let expected = render_with(&session, &pool);
    let edited = render(&session);
    assert!(sdr(&expected, &edited) > MOVED_DB, "{} dB", sdr(&expected, &edited));
    assert!(sdr(&expected, &before) < sdr(&expected, &edited) - 6.0, "the edit is heard");

    // Undone and redone; as long as it was found, it is the note of the file again.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &took);
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(notes(&session).unwrap().chords[0].notes[1].length, Some(0.5));
    run(&mut session, "clip.setNote", with(json!({ "key": 60, "length": found.seconds }))).unwrap();
    assert_eq!(notes(&session).unwrap().chords[0].notes[1].length, None);
    assert_eq!(file(&session), source);
    assert_eq!(render(&session), before);

    let kept = session.project().clone();
    for length in [json!(0.001), json!(0), json!(-1.0), json!(20.5), json!("short"), json!([0.5])] {
        let params = with(json!({ "key": 60, "length": length }));
        assert!(session.execute("clip.setNote", &params).is_err(), "{params}");
        assert_eq!(session.project(), &kept, "{params}");
    }
}

/// A2 and E3 left to ring and the C3 between them damped at half a second: a note there is
/// something to make longer of.
fn damped_chord() -> Vec<f32> {
    let rate = f64::from(RATE);
    let held = |n: usize| ((0.5 - n as f64 / rate) / 0.05).clamp(0.0, 1.0) as f32;
    chord(&[(57, 0.0, 1.0), (64, 0.0, 1.0)])
        .iter()
        .zip(chord(&[(60, 0.0, 1.0)]))
        .enumerate()
        .map(|(n, (mix, x))| mix + x * held(n))
        .collect()
}

fn damped_chord_file(dir: &Path) -> PathBuf {
    let path = dir.join("damped.wav");
    write_wav(&path, RATE, 1, WavFormat::Float32, &damped_chord());
    path
}

fn power(samples: &[f32]) -> f64 {
    samples.iter().map(|x| f64::from(*x).powi(2)).sum()
}

fn difference(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a - b).collect()
}

#[test]
fn a_note_made_longer_sounds_on_where_it_was_silent() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-longer");
    let mut session = session_with(&dir, &damped_chord_file(&dir), true);
    let source = file(&session);
    let before = render(&session);
    find(&mut session, &[57, 60, 64]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    let took = session.project().clone();
    let found = notes(&session).unwrap().chords[0].notes[1];
    assert!(found.key == 60 && (0.3..0.7).contains(&found.seconds), "damped at half a second: {found:?}");

    // Muted, for what the chord is without it.
    run(&mut session, "clip.setNote", with(json!({ "key": 60, "gain": 0 }))).unwrap();
    let without = render(&session);
    run(&mut session, "edit.undo", json!({})).unwrap();

    let made = run(&mut session, "clip.setNote", with(json!({ "key": 60, "length": 1.2 }))).unwrap();
    assert_eq!(made["chords"][0]["notes"][1]["length"], json!(1.2));
    let note = notes(&session).unwrap().chords[0].notes[1];
    assert_eq!((note.length, note.sounds(), note.edited()), (Some(1.2), 1.2, true));
    assert_ne!(file(&session), source);
    let longer = render(&session);
    // Its strike is as it was, between 0.7 and 1 s it sounds where it was silent, and after its
    // new length the chord is as without it.
    let early = sdr(between(&before, 0.0, 0.08), between(&longer, 0.0, 0.08));
    assert!(early > 30.0, "the strike: {early:.1} dB");
    let silent = power(&difference(between(&before, 0.7, 1.0), between(&without, 0.7, 1.0)));
    let sounding = power(&difference(between(&longer, 0.7, 1.0), between(&without, 0.7, 1.0)));
    let whole = power(between(&before, 0.7, 1.0));
    assert!(sounding > silent * 20.0 && sounding > whole * 0.01, "{sounding:e} of {whole:e}, was {silent:e}");
    assert_eq!(between(&longer, 1.25, SECONDS), between(&without, 1.25, SECONDS));

    // Undone and redone, saved and opened again, and back to as long as it was found.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &took);
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(notes(&session).unwrap().chords[0].notes[1].length, Some(1.2));
    session.save(&dir.join("song.suhina"), false).unwrap();
    let (opened, _) = Session::open(&dir.join("song.suhina")).unwrap_or_else(|e| panic!("{e}"));
    let mut expected = notes(&session).unwrap();
    expected.source = "damped.wav".into();
    assert_eq!(notes(&opened), Some(expected));
    run(&mut session, "clip.setNote", with(json!({ "key": 60, "length": found.seconds }))).unwrap();
    assert_eq!((notes(&session).unwrap().chords[0].notes[1].length, file(&session)), (None, source));
}

#[test]
fn a_note_is_added_changed_and_removed() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-added");
    let mut session = session_with(&dir, &chord_file(&dir, "chord.wav", &[57, 60, 64]), true);
    let source = file(&session);
    let before = render(&session);
    find(&mut session, &[57, 60, 64]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    let took = session.project().clone();
    let found = notes(&session).unwrap().chords[0].notes[1];

    // The C played once more a fifth higher: the chord with a G string as well.
    let added = run(&mut session, "clip.addNote", with(json!({ "from": 60, "semitones": 7 }))).unwrap();
    assert_eq!((&added["chord"], &added["added"]), (&json!(0), &json!(0)));
    assert_eq!(added["chords"][0]["added"][0]["pitch"], json!(67.0));
    let chord_now = notes(&session).unwrap().chords[0].clone();
    let note = chord_now.added[0];
    assert_eq!((note.from, note.semitones, note.gain, note.at, note.length), (60, 7.0, 1.0, 0.0, None));
    assert_eq!((note.pitch(), chord_now.sounds(&note)), (67.0, found.seconds));
    assert!(chord_now.notes.iter().all(|n| !n.edited()), "the found notes stay as they are");
    assert_ne!(file(&session), source);
    let with_fifth = render_of(&session, &[(57, 0.0, 1.0), (60, 0.0, 1.0), (64, 0.0, 1.0), (60, 7.0, 1.0)]);
    let (made, left) = (sdr(&with_fifth, &render(&session)), sdr(&with_fifth, &before));
    assert!(made > 15.0 && made > left + 6.0, "added {made:.1} dB, without it {left:.1} dB");

    // Undone and redone.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!((session.project(), file(&session)), (&took, source.clone()));
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(notes(&session).unwrap().chords[0].added, [note]);

    // Later, quieter and let go: nothing of it before it starts or after it ends.
    run(&mut session, "clip.setNote", with(json!({ "added": 0, "at": 0.5, "gain": 0.5, "length": 0.4 }))).unwrap();
    let changed = notes(&session).unwrap().chords[0].added[0];
    assert_eq!((changed.at, changed.gain, changed.length, changed.semitones), (0.5, 0.5, Some(0.4), 7.0));
    let later = render(&session);
    assert_eq!(between(&later, 0.0, 0.49), between(&before, 0.0, 0.49));
    assert_eq!(between(&later, 0.95, SECONDS), between(&before, 0.95, SECONDS));
    assert!(power(&difference(between(&later, 0.5, 0.8), between(&before, 0.5, 0.8))) > 1e-4);
    // As long as the note it is made from is no length of its own.
    run(&mut session, "clip.setNote", with(json!({ "added": 0, "length": found.seconds }))).unwrap();
    assert_eq!(notes(&session).unwrap().chords[0].added[0].length, None);

    // Saved and opened again, it is still there.
    session.save(&dir.join("song.suhina"), false).unwrap();
    let (opened, _) = Session::open(&dir.join("song.suhina")).unwrap_or_else(|e| panic!("{e}"));
    let mut expected = notes(&session).unwrap();
    expected.source = "chord.wav".into();
    assert_eq!(notes(&opened), Some(expected));

    // Several notes changed as one step: a found one muted, one moved, a second note added
    // before and the first removed. One undo takes all of it back.
    run(&mut session, "clip.addNote", with(json!({ "from": 57, "semitones": -12, "at": 0.25, "length": 0.3 })))
        .unwrap();
    let two = session.project().clone();
    let changes = json!([
        { "key": 57, "gain": 0 },
        { "chord": 0, "key": 64, "semitones": 1 },
        { "added": 1, "semitones": -5 },
        { "added": 0, "remove": true },
    ]);
    let many = run(&mut session, "clip.setNotes", with(json!({ "notes": changes }))).unwrap();
    assert_eq!(many["chords"][0]["added"].as_array().map(Vec::len), Some(1));
    let chord_now = notes(&session).unwrap().chords[0].clone();
    assert_eq!((chord_now.notes[0].gain, chord_now.notes[2].semitones), (0.0, 1.0));
    let left: Vec<_> = chord_now.added.iter().map(|n| (n.from, n.semitones, n.at, n.length)).collect();
    assert_eq!(left, [(57, -5.0, 0.25, Some(0.3))]);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &two);
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(notes(&session).unwrap().chords[0], chord_now);

    // Without the added note and with the found ones back, the clip plays its file again.
    run(&mut session, "clip.removeNote", with(json!({ "added": 0 }))).unwrap();
    let back = json!([{ "key": 57, "gain": 1 }, { "key": 64, "semitones": 0 }]);
    run(&mut session, "clip.setNotes", with(json!({ "notes": back }))).unwrap();
    assert!(notes(&session).unwrap().chords[0].added.is_empty());
    assert_eq!((file(&session), render(&session)), (source, before));
}

#[test]
fn notes_are_added_with_others_changed_as_one_step() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-added-many");
    let mut session = session_with(&dir, &chord_file(&dir, "chord.wav", &[57, 60, 64]), true);
    find(&mut session, &[57, 60, 64]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    run(&mut session, "clip.addNote", with(json!({ "from": 60, "semitones": 7 }))).unwrap();
    let before = session.project().clone();
    let found = notes(&session).unwrap().chords[0].notes[1];

    // A found note silenced, the added one taken away and two new ones made, one of them from
    // the note the other is made from: what a cut and a paste send. The new notes are named in
    // the answer as they are after the command.
    let changes = json!([
        { "key": 57, "gain": 0 },
        { "added": 0, "remove": true },
        { "from": 60, "semitones": 12, "at": 0.25, "length": 0.3, "gain": 0.5 },
        { "chord": 0, "from": 60 },
    ]);
    let made = run(&mut session, "clip.setNotes", with(json!({ "notes": changes }))).unwrap();
    assert_eq!(made["added"], json!([{ "chord": 0, "added": 0 }, { "chord": 0, "added": 1 }]));
    let chord = notes(&session).unwrap().chords[0].clone();
    assert_eq!(chord.notes[0].gain, 0.0);
    let added: Vec<_> = chord.added.iter().map(|n| (n.from, n.semitones, n.at, n.gain, n.length)).collect();
    assert_eq!(added, [(60, 12.0, 0.25, 0.5, Some(0.3)), (60, 0.0, 0.0, 1.0, None)]);
    assert_eq!(chord.sounds(&chord.added[1]), found.seconds);

    // One undo takes all of it back, one redo makes it again.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &before);
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(notes(&session).unwrap().chords[0], chord);

    // A list that changes nothing but adds answers with no added notes of an older one.
    let quiet = run(&mut session, "clip.setNotes", with(json!({ "notes": [{ "key": 64, "gain": 0.5 }] }))).unwrap();
    assert_eq!(quiet["added"], json!([]));

    // New notes that cannot be made change nothing: no note found on the key, a setting out of
    // range, a removal of what is not there yet, one named two ways, a chord that is full.
    let kept = session.project().clone();
    let fourteen = vec![json!({ "from": 64, "gain": 0 }); 14];
    let fifteen = vec![json!({ "from": 64, "gain": 0 }); 15];
    for changes in [
        json!([{ "from": 61 }]),
        json!([{ "from": 128 }]),
        json!([{ "from": 60, "semitones": 25 }]),
        json!([{ "from": 60, "at": -1 }]),
        json!([{ "from": 60, "remove": true }]),
        json!([{ "from": 60, "key": 60, "gain": 1 }]),
        json!([{ "from": 60, "added": 0 }]),
        json!([{ "from": 60, "chord": 1 }]),
        json!([{ "key": 57, "gain": 1 }, { "from": 61 }]),
        json!(fifteen),
    ] {
        assert!(session.execute("clip.setNotes", &with(json!({ "notes": changes }))).is_err(), "{changes}");
        assert_eq!(session.project(), &kept, "{changes}");
    }
    // One note is added with clip.addNote: clip.setNote has no from.
    assert!(session.execute("clip.setNote", &with(json!({ "from": 60 }))).is_err());
    assert_eq!(session.project(), &kept);
    // Taking one away in the same step makes room for one more.
    let mut room = fourteen.clone();
    room.push(json!({ "added": 0, "remove": true }));
    room.push(json!({ "from": 64, "gain": 0 }));
    run(&mut session, "clip.setNotes", with(json!({ "notes": room }))).unwrap();
    assert_eq!(notes(&session).unwrap().chords[0].added.len(), 16);
}

#[test]
fn a_note_is_heard_through_the_preview_and_changes_nothing() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-heard");
    let path = chord_file(&dir, "chord.wav", &[57, 60, 64]);
    let mut session = session_with(&dir, &path, true);
    find(&mut session, &[57, 60, 64]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    // Like any preview, it needs an output to play through.
    let error = run(&mut session, "clip.hearNote", with(json!({ "key": 60 }))).unwrap_err();
    assert!(error.contains("no audio engine"), "{error}");

    let project = session.project().clone();
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    session.attach_player(Player::new(renderer.controller(), None));
    let mut heard = |session: &mut Session, params: Value| -> (Value, f64) {
        let out = run(session, "clip.hearNote", with(params)).unwrap();
        let mut block = vec![0.0f32; 2 * 8192];
        renderer.process(&mut block);
        (out, power(&block))
    };
    let (out, loud) = heard(&mut session, json!({ "key": 60, "semitones": 5.0 }));
    assert_eq!((&out["chord"], &out["key"], &out["semitones"]), (&json!(0), &json!(60), &json!(5.0)), "{out}");
    assert_eq!(out["seconds"], 1.5, "at most a second and a half of the two the chord rings");
    assert!(loud > 1e-5, "the note is heard: {loud}");
    // Without semitones it is heard where it is; with no level, not at all.
    run(&mut session, "clip.setNote", with(json!({ "key": 60, "semitones": -2.0 }))).unwrap();
    let before = (session.project().clone(), file(&session));
    let (out, _) = heard(&mut session, json!({ "key": 60 }));
    assert_eq!(out["semitones"], -2.0);
    let (_, silent) = heard(&mut session, json!({ "key": 60, "gain": 0.0 }));
    assert!(silent < loud * 1e-3, "{silent} against {loud}");
    assert_eq!((session.project(), &file(&session)), (&before.0, &before.1), "hearing changes nothing");

    for (params, why) in [
        (json!({}), "key"),
        (json!({ "key": 61 }), "no found note is on key 61"),
        (json!({ "key": 60, "chord": 1 }), "there is no chord 1"),
        (json!({ "key": 60, "semitones": 25.0 }), "semitones must be from -24 to 24"),
        (json!({ "key": 60, "gain": 5.0 }), "gain must be from 0 to 4"),
    ] {
        let error = run(&mut session, "clip.hearNote", with(params.clone())).unwrap_err();
        assert!(error.contains(why), "{params}: {error}");
    }
}

#[test]
fn notes_changed_one_after_the_other_sound_as_changed_together() {
    let _analysis = suhina_test_support::analysis_guard();
    let keys = [57, 60, 64];
    let made = |together: bool| {
        let dir = TempDir::new(if together { "note-edits-together" } else { "note-edits-in-turn" });
        let path = chord_file(&dir, "chord.wav", &keys);
        let mut session = session_with(&dir, &path, true);
        find(&mut session, &keys);
        run(&mut session, "clip.takeNotes", clip()).unwrap();
        let (third, fifth) = (json!({ "key": 60, "semitones": -1.0 }), json!({ "key": 64, "length": 0.5 }));
        if together {
            run(&mut session, "clip.setNotes", with(json!({ "notes": [third, fifth] }))).unwrap();
        } else {
            // The third goes elsewhere first and comes back: each step works out one note alone.
            run(&mut session, "clip.setNote", with(json!({ "key": 60, "semitones": 3.0 }))).unwrap();
            run(&mut session, "clip.setNote", with(fifth)).unwrap();
            run(&mut session, "clip.setNote", with(third)).unwrap();
        }
        render(&session)
    };
    let (together, in_turn) = (made(true), made(false));
    assert_eq!(together.len(), in_turn.len());
    let apart = power(&difference(&together, &in_turn));
    assert!(apart < power(&together) * 1e-10, "{apart} of {}", power(&together));
}

#[test]
fn added_notes_and_group_changes_that_make_no_sense_are_refused() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-added-refused");
    let mut session = session_with(&dir, &chord_file(&dir, "chord.wav", &[60, 67]), true);
    for (id, params) in [
        ("clip.addNote", json!({ "from": 60 })),
        ("clip.removeNote", json!({ "added": 0 })),
        ("clip.setNotes", json!({ "notes": [{ "key": 60, "gain": 0 }] })),
    ] {
        let refused = String::from(session.execute(id, &with(params)).unwrap_err());
        assert!(refused.contains("no found notes"), "{id}: {refused}");
    }
    find(&mut session, &[60, 67]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    run(&mut session, "clip.addNote", with(json!({ "from": 60, "semitones": 4 }))).unwrap();
    let kept = session.project().clone();
    for (id, params) in [
        ("clip.addNote", clip()),
        ("clip.addNote", with(json!({ "from": 64 }))),
        ("clip.addNote", with(json!({ "from": 128 }))),
        ("clip.addNote", with(json!({ "from": 60.5 }))),
        ("clip.addNote", with(json!({ "from": "60" }))),
        ("clip.addNote", with(json!({ "from": 60, "chord": 1 }))),
        ("clip.addNote", with(json!({ "from": 60, "chord": -1 }))),
        ("clip.addNote", with(json!({ "from": 60, "semitones": 24.5 }))),
        ("clip.addNote", with(json!({ "from": 60, "semitones": "up" }))),
        ("clip.addNote", with(json!({ "from": 60, "gain": 4.5 }))),
        ("clip.addNote", with(json!({ "from": 60, "gain": -1 }))),
        ("clip.addNote", with(json!({ "from": 60, "at": -0.1 }))),
        ("clip.addNote", with(json!({ "from": 60, "at": 20.5 }))),
        ("clip.addNote", with(json!({ "from": 60, "length": 0.001 }))),
        ("clip.addNote", with(json!({ "from": 60, "length": 20.5 }))),
        ("clip.addNote", json!({ "track": 3, "index": 7, "from": 60 })),
        ("clip.removeNote", clip()),
        ("clip.removeNote", with(json!({ "added": 1 }))),
        ("clip.removeNote", with(json!({ "added": -1 }))),
        ("clip.removeNote", with(json!({ "added": 0.5 }))),
        ("clip.removeNote", with(json!({ "added": 0, "chord": 1 }))),
        ("clip.setNote", with(json!({ "added": 1, "gain": 0 }))),
        ("clip.setNote", with(json!({ "added": 0 }))),
        ("clip.setNote", with(json!({ "added": 0, "key": 60, "gain": 0 }))),
        ("clip.setNote", with(json!({ "added": 0, "at": -1 }))),
        ("clip.setNote", with(json!({ "added": 0, "at": 21 }))),
        ("clip.setNote", with(json!({ "added": 0, "semitones": 25 }))),
        ("clip.setNote", with(json!({ "key": 60, "at": 0.5 }))),
        ("clip.setNotes", clip()),
        ("clip.setNotes", with(json!({ "notes": [] }))),
        ("clip.setNotes", with(json!({ "notes": "all" }))),
        ("clip.setNotes", with(json!({ "notes": [60] }))),
        ("clip.setNotes", with(json!({ "notes": [{ "key": 60 }] }))),
        ("clip.setNotes", with(json!({ "notes": [{ "gain": 0 }] }))),
        ("clip.setNotes", with(json!({ "notes": [{ "key": 60, "remove": true }] }))),
        ("clip.setNotes", with(json!({ "notes": [{ "key": 60, "gain": 0 }, { "key": 64, "gain": 0 }] }))),
        ("clip.setNotes", with(json!({ "notes": [{ "key": 60, "gain": 0 }, { "key": 60, "gain": 1 }] }))),
        ("clip.setNotes", with(json!({ "notes": [{ "added": 0, "gain": 0 }, { "added": 0, "remove": true }] }))),
        ("clip.setNotes", with(json!({ "notes": [{ "added": 1, "remove": true }] }))),
        ("clip.setNotes", with(json!({ "notes": [{ "added": 0, "remove": "yes" }] }))),
        ("clip.setNotes", with(json!({ "notes": [{ "chord": 1, "key": 60, "gain": 0 }] }))),
        ("clip.setNotes", with(json!({ "notes": [{ "key": 60, "gain": 0, "loud": true }] }))),
        ("clip.setNotes", with(json!({ "notes": vec![json!({ "key": 60, "gain": 0 }); 1025] }))),
    ] {
        assert!(session.execute(id, &params).is_err(), "{id} {params}");
        assert_eq!(session.project(), &kept, "{id} {params}");
    }

    // A chord takes sixteen added notes and no more.
    for _ in 1..16 {
        run(&mut session, "clip.addNote", with(json!({ "from": 67, "gain": 0 }))).unwrap();
    }
    let full = session.project().clone();
    let refused = String::from(session.execute("clip.addNote", &with(json!({ "from": 67 }))).unwrap_err());
    assert!(refused.contains("at most 16"), "{refused}");
    assert_eq!(session.project(), &full);
}

#[test]
fn added_notes_stay_through_a_search_while_their_note_is_found() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-added-search");
    let mut session = session_with(&dir, &chord_file(&dir, "chord.wav", &[57, 60, 64]), true);
    find(&mut session, &[57, 60, 64]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    run(&mut session, "clip.addNote", with(json!({ "from": 60, "semitones": 7 }))).unwrap();
    run(&mut session, "clip.addNote", with(json!({ "from": 64, "semitones": 12, "at": 0.5 }))).unwrap();
    run(&mut session, "clip.setNote", with(json!({ "key": 57, "length": 3.0 }))).unwrap();

    // The chord searched again without its E: the note made from it goes, the other stays, and
    // so does the length of the note that is found again.
    find(&mut session, &[57, 60]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    let chord_now = notes(&session).unwrap().chords[0].clone();
    assert_eq!(chord_now.notes.iter().map(|n| n.key).collect::<Vec<_>>(), [57, 60]);
    assert_eq!(chord_now.added.iter().map(|n| (n.from, n.semitones)).collect::<Vec<_>>(), [(60, 7.0)]);
    assert_eq!(chord_now.notes[0].length, Some(3.0));
}

/// A file to try the notes out with by hand: A2, C3 and E3 struck together and left to ring.
/// `SUHINA_BLESS=1` writes it anew.
#[test]
fn the_chord_file_to_try_it_with_has_its_three_notes_found() {
    let _analysis = suhina_test_support::analysis_guard();
    const LENGTH: f64 = 3.0;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/struck-chord.wav");
    if suhina_test_support::blessing() {
        let strings = [(57, 0.0, 1.0), (60, 0.0, 1.0), (64, 0.0, 1.0)];
        write_wav(&path, RATE, 1, WavFormat::Int16, &struck_strings(RATE, LENGTH, &strings));
    }
    let dir = TempDir::new("note-edits-to-try");
    let mut session = session_with(&dir, &path, true);
    run(&mut session, "clip.findNotes", with(json!({ "start": 0.0, "end": LENGTH }))).unwrap();
    session.sync_note_search();
    let status = run(&mut session, "clip.noteSearch", json!({})).unwrap();
    assert_eq!(status["chords"][0]["keys"], json!([57, 60, 64]), "{status}");
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    run(&mut session, "clip.setNote", with(json!({ "key": 60, "semitones": 1.0 }))).unwrap();
    assert_eq!(notes(&session).unwrap().notes().count(), 3);
}

/// A file to try a longer note out with by hand: A2 and E3 struck and left to ring, and the C3
/// between them damped at half a second. `SUHINA_BLESS=1` writes it anew.
#[test]
fn the_damped_file_to_try_it_with_has_a_note_to_make_longer() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-damped-to-try");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/damped-chord.wav");
    if suhina_test_support::blessing() {
        write_wav(&path, RATE, 1, WavFormat::Int16, &damped_chord());
    }
    let mut session = session_with(&dir, &path, true);
    run(&mut session, "clip.findNotes", with(json!({ "start": 0.0, "end": SECONDS }))).unwrap();
    session.sync_note_search();
    let status = run(&mut session, "clip.noteSearch", json!({})).unwrap();
    assert_eq!(status["chords"][0]["keys"], json!([57, 60, 64]), "{status}");
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    let chord = notes(&session).unwrap().chords[0].clone();
    let found = chord.notes[1];
    // The C3 is damped at half a second; the analysis frames of its low partials smear the end.
    assert!((0.3..1.0).contains(&found.seconds), "the C3 is damped at half a second: {found:?}");
    assert!(found.seconds < chord.notes[0].seconds && found.seconds < chord.notes[2].seconds, "{chord:?}");
    run(&mut session, "clip.setNote", with(json!({ "key": 60, "length": 1.5 }))).unwrap();
    assert_eq!(notes(&session).unwrap().chords[0].notes[1].sounds(), 1.5);
}

/// A loop to try the notes out with by hand: three chords struck 1.2 seconds apart, each left to
/// ring under the next (A2 C3 E3, then G2 B2 D3, then F2 A#2 D#3). `SUHINA_BLESS=1` writes it
/// anew.
#[test]
fn the_loop_file_to_try_it_with_has_its_three_chords_found() {
    let _analysis = suhina_test_support::analysis_guard();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/struck-loop.wav");
    if suhina_test_support::blessing() {
        write_wav(&path, RATE, 1, WavFormat::Int16, &three_chords(None));
    }
    let dir = TempDir::new("note-edits-loop-to-try");
    let mut session = session_with(&dir, &path, true);
    run(&mut session, "clip.findNotes", with(json!({ "start": 0.0, "end": 3.6 }))).unwrap();
    session.sync_note_search();
    let status = run(&mut session, "clip.noteSearch", json!({})).unwrap();
    let keys: Vec<&Value> = status["chords"].as_array().unwrap().iter().map(|chord| &chord["keys"]).collect();
    assert_eq!(keys, [&json!([57, 60, 64]), &json!([55, 59, 62]), &json!([53, 58, 63])], "{status}");
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    run(&mut session, "clip.setNote", with(json!({ "chord": 1, "key": 59, "length": 0.4 }))).unwrap();
    assert_eq!(notes(&session).unwrap().notes().count(), 9);
}

fn taken(dir: &Path) -> Session {
    let mut session = session_with(dir, &chord_file(dir, "chord.wav", &[60, 64]), true);
    find(&mut session, &[60, 64]);
    run(&mut session, "clip.takeNotes", clip()).unwrap();
    session
}

#[test]
fn edits_and_clears_are_shared_only_by_linked_copies() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-copies");
    let id = |session: &Session, i: usize| {
        session.project().arrangement.lanes.iter().find(|l| l.track == Some(suhina_model::TrackId(3))).unwrap().clips[i]
            .content
    };
    for mode in ["ordinary", "linked", "split"] {
        let linked = mode == "linked";
        let sub = dir.join(mode);
        std::fs::create_dir(&sub).unwrap();
        let mut session = taken(&sub);
        if mode == "split" {
            run(&mut session, "clip.split", with(json!({"at": 1.0}))).unwrap();
        } else {
            run(&mut session, "clip.duplicate", json!({"clips": [clip()], "linked": linked})).unwrap();
        }
        let shared = session.project().clone();
        run(&mut session, "clip.setNote", with(json!({"index":1, "key":64, "gain":0}))).unwrap();
        assert_eq!(id(&session, 0) == id(&session, 1), linked);
        let gain = |i| session.note_edits(id(&session, i)).unwrap().chords[0].notes[1].gain;
        assert_eq!(gain(1), 0.0);
        assert_eq!(gain(0), if linked { 0.0 } else { 1.0 });
        run(&mut session, "edit.undo", json!({})).unwrap();
        assert_eq!(session.project(), &shared);
        run(&mut session, "clip.clearNotes", with(json!({"index":1}))).unwrap();
        assert!(session.note_edits(id(&session, 1)).is_none());
        assert_eq!(session.note_edits(id(&session, 0)).is_none(), linked);
    }
}

#[test]
fn old_renders_leave_memory_and_undo_reloads_them_without_losing_a_step() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-history");
    let mut session = taken(&dir);
    let mut paths = Vec::new();
    for shift in 1..=4 {
        run(&mut session, "clip.setNote", with(json!({"key":64,"semitones":shift}))).unwrap();
        let path = file(&session);
        assert_eq!(session.audio().files[&path].channels, 1);
        assert_eq!(session.audio().files.len(), 2);
        paths.push(path);
    }
    let before = render(&session);
    let moved = dir.join("moved.wav");
    std::fs::rename(&paths[2], &moved).unwrap();
    assert!(session.execute("edit.undo", &json!({})).is_err());
    assert_eq!(file(&session), paths[3]);
    std::fs::rename(&moved, &paths[2]).unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(file(&session), paths[2]);
    assert!(session.audio().files.contains_key(&paths[2]));
    assert_eq!(session.audio().files.len(), 2);
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(render(&session), before);
    assert_eq!(session.audio().files.len(), 2);
}

#[test]
fn frozen_and_reversed_clips_cannot_publish_edits_or_restore_the_forward_file() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-locks");
    let mut session = taken(&dir);
    let edit = with(json!({"key":64,"gain":0}));
    run(&mut session, "track.freeze", json!({"track":3})).unwrap();
    let count = session.audio().files.len();
    assert!(session.execute("clip.setNote", &edit).is_err());
    assert_eq!(session.audio().files.len(), count);
    assert!(!dir.join("Note edits").exists());
    run(&mut session, "edit.undo", json!({})).unwrap();
    run(&mut session, "clip.setNote", edit.clone()).unwrap();
    let forward = render(&session);
    let path = file(&session);
    run(&mut session, "clip.reverse", clip()).unwrap();
    assert!(!session.audio().files.contains_key(&path));
    let reversed = session.project().clone();
    assert!(session.execute("clip.clearNotes", &clip()).is_err());
    assert!(session.execute("clip.setNote", &with(json!({"key":64,"gain":1}))).is_err());
    assert_eq!(session.project(), &reversed);
    run(&mut session, "clip.reverse", clip()).unwrap();
    assert_eq!(render(&session), forward);
    assert!(session.audio().files.contains_key(&path));
    run(&mut session, "clip.clearNotes", clip()).unwrap();
    // Reverse retains earlier, unplaced contents. Check the actual clip.
    let placed = session.project().all_clips().next().unwrap();
    assert!(session.note_edits(placed.content).is_none());
    assert!(!session.audio().files.contains_key(&path));
}

#[test]
fn saving_elsewhere_collecting_and_relinking_keep_the_right_recording() {
    let _analysis = suhina_test_support::analysis_guard();
    let dir = TempDir::new("note-edits-move-folder");
    let original = dir.join("original");
    let copy = dir.join("copy");
    std::fs::create_dir(&original).unwrap();
    std::fs::create_dir(&copy).unwrap();
    let mut session = taken(&original);
    run(&mut session, "clip.setNote", with(json!({"key":64,"gain":0}))).unwrap();
    let before = render(&session);
    let from = file(&session);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&original, copy.join("Note edits")).unwrap();
        assert!(session.save(&copy.join("copy.suhina"), false).is_err());
        assert_eq!(file(&session), from);
        std::fs::remove_file(copy.join("Note edits")).unwrap();
    }
    session.save(&copy.join("copy.suhina"), false).unwrap();
    let to = file(&session);
    assert_eq!(Path::new(&to).parent(), Some(copy.join("Note edits").as_path()));
    assert_eq!(std::fs::read(from).unwrap(), std::fs::read(&to).unwrap());
    assert_eq!(render(&session), before);
    assert!(session.loaded_audio_paths().contains(&original.join("chord.wav")));
    run(&mut session, "project.collect", json!({})).unwrap();
    let collected = copy.join("Samples/Collected/chord.wav");
    assert_eq!(std::fs::read(&collected).unwrap(), std::fs::read(original.join("chord.wav")).unwrap());
    assert_eq!(Path::new(&notes(&session).unwrap().source), collected);
    session.save(&copy.join("copy.suhina"), false).unwrap();
    std::fs::rename(&original, dir.join("moved")).unwrap();
    let (mut opened, warnings) = Session::open(&copy.join("copy.suhina")).unwrap();
    assert!(warnings.is_empty());
    let (pool, missed) = suhina_media::load_project_audio(opened.project(), &copy);
    assert!(missed.is_empty());
    opened.set_audio(pool);
    assert_eq!(render(&opened), before);
    run(&mut opened, "clip.setNote", with(json!({"key":60,"semitones":1}))).unwrap();
    let replacement = chord_file(&copy, "other.wav", &[55]);
    let playing = file(&opened);
    run(&mut opened, "project.relinkFiles", json!({"files":[playing],"to":[replacement]})).unwrap();
    assert!(notes(&opened).is_none());
    assert!(opened.execute("clip.setNote", &with(json!({"key":60,"gain":0}))).is_err());
    assert_eq!(Path::new(&file(&opened)), replacement);
    run(&mut opened, "edit.undo", json!({})).unwrap();
    assert!(notes(&opened).is_some());
}
