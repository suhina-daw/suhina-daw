// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The rolling capture buffer's own tests: which keys pair, what a take closes, and what the
//! buffer forgets.

use super::{Capture, KEEP_US, MAX_NOTES};
use suhina_engine::{LiveEvent, LiveSource};

fn source(port: u64, channel: u8) -> LiveSource {
    LiveSource { port, channel }
}

fn note_on(key: u8, velocity: f32) -> LiveEvent {
    LiveEvent::NoteOn { key, velocity }
}

fn note_off(key: u8) -> LiveEvent {
    LiveEvent::NoteOff { key }
}

#[test]
fn a_key_down_and_up_makes_one_note() {
    let capture = Capture::default();
    let port = source(7, 0);
    capture.record(port, note_on(60, 0.5), 1_000);
    capture.record(port, note_off(60), 1_500);
    let notes = capture.take(2_000);
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].key, notes[0].start, notes[0].end), (60, 1_000, 1_500));
    assert!((notes[0].velocity - 0.5).abs() < 1e-6);
    assert!(capture.take(2_000).is_empty(), "a take empties the buffer");
}

#[test]
fn taking_closes_a_key_still_held() {
    let capture = Capture::default();
    capture.record(source(7, 0), note_on(64, 1.0), 1_000);
    let notes = capture.take(2_000);
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].start, notes[0].end), (1_000, 2_000), "the held key ends at the take");
    assert!(capture.take(3_000).is_empty(), "the key was let go by the take");
}

#[test]
fn a_second_press_finishes_the_note_before() {
    let capture = Capture::default();
    let port = source(7, 0);
    capture.record(port, note_on(60, 0.5), 1_000);
    capture.record(port, note_on(60, 0.8), 2_000);
    capture.record(port, note_off(60), 3_000);
    let notes = capture.take(4_000);
    assert_eq!(notes.len(), 2);
    assert_eq!((notes[0].start, notes[0].end), (1_000, 2_000));
    assert_eq!((notes[1].start, notes[1].end), (2_000, 3_000));
}

#[test]
fn all_notes_off_closes_only_the_source_that_sent_it() {
    let capture = Capture::default();
    let a = source(7, 0);
    let b = source(8, 0);
    capture.record(a, note_on(60, 0.5), 1_000);
    capture.record(b, note_on(62, 0.5), 1_100);
    capture.record(a, LiveEvent::AllNotesOff, 2_000);
    let notes = capture.take(3_000);
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].key, 60);
    assert_eq!(notes[0].end, 2_000, "the source that went away lets its key go");
    assert_eq!(notes[1].key, 62);
    assert_eq!(notes[1].end, 3_000, "the other source's key is still down");
}

#[test]
fn all_notes_off_finishes_every_held_key() {
    let capture = Capture::default();
    let port = source(7, 0);
    capture.record(port, note_on(60, 0.5), 1_000);
    capture.record(port, note_on(67, 0.5), 1_100);
    capture.record(port, LiveEvent::AllNotesOff, 2_000);
    let notes = capture.take(3_000);
    assert_eq!(notes.len(), 2);
    assert!(notes.iter().all(|note| note.end == 2_000));
}

#[test]
fn ports_and_channels_keep_their_own_keys() {
    let capture = Capture::default();
    capture.record(source(7, 0), note_on(60, 0.5), 1_000);
    capture.record(source(7, 1), note_on(60, 0.6), 1_100);
    capture.record(source(8, 0), note_on(60, 0.7), 1_200);
    capture.record(source(7, 0), note_off(60), 2_000);
    let notes = capture.take(3_000);
    assert_eq!(notes.len(), 3, "one key on three sources is three notes");
    assert_eq!(notes[0].end, 2_000, "only the released source ends then");
    assert_eq!((notes[1].start, notes[1].end), (1_100, 3_000));
    assert_eq!((notes[2].start, notes[2].end), (1_200, 3_000));
}

#[test]
fn a_note_released_before_the_keep_window_is_forgotten() {
    let capture = Capture::default();
    let port = source(7, 0);
    capture.record(port, note_on(60, 0.5), 1_000_000);
    capture.record(port, note_off(60), 1_500_000);
    assert!(capture.take(1_500_000 + KEEP_US + 1).is_empty(), "older than the window");
}

#[test]
fn the_buffer_drops_its_oldest_notes_past_the_cap() {
    let capture = Capture::default();
    let port = source(7, 0);
    for i in 0..=MAX_NOTES {
        let at = u64::try_from(i).unwrap_or(0) * 2;
        capture.record(port, note_on(60, 0.5), at);
        capture.record(port, note_off(60), at + 1);
    }
    let notes = capture.take(u64::try_from(MAX_NOTES).unwrap_or(0) * 2 + 10);
    assert_eq!(notes.len(), MAX_NOTES);
    assert_eq!(notes[0].start, 2, "the first note went when the buffer filled");
}

#[test]
fn the_sustain_pedal_holds_a_released_key_until_it_comes_up() {
    let capture = Capture::default();
    let port = source(7, 0);
    capture.record(port, note_on(60, 0.5), 1_000);
    capture.record(port, LiveEvent::Sustain { on: true }, 1_100);
    capture.record(port, note_off(60), 1_200);
    capture.record(port, LiveEvent::Sustain { on: false }, 2_000);
    let notes = capture.take(3_000);
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].key, notes[0].start, notes[0].end), (60, 1_000, 2_000), "the pedal release ends the note");
}

#[test]
fn a_key_still_down_when_the_pedal_comes_up_ends_at_its_own_release() {
    let capture = Capture::default();
    let port = source(7, 0);
    capture.record(port, note_on(60, 0.5), 1_000);
    capture.record(port, LiveEvent::Sustain { on: true }, 1_100);
    capture.record(port, note_on(64, 0.5), 1_200);
    capture.record(port, note_off(60), 1_300);
    capture.record(port, LiveEvent::Sustain { on: false }, 1_400);
    capture.record(port, note_off(64), 1_500);
    let notes = capture.take(2_000);
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].end, 1_400, "the pedal ends the released key");
    assert_eq!(notes[1].end, 1_500, "the held key ends at its own release");
}

#[test]
fn the_pedal_holds_only_its_own_source_and_a_repress_ends_its_note() {
    let capture = Capture::default();
    let a = source(7, 0);
    let b = source(7, 1);
    capture.record(a, LiveEvent::Sustain { on: true }, 900);
    capture.record(a, note_on(60, 0.5), 1_000);
    capture.record(b, note_on(60, 0.5), 1_000);
    capture.record(a, note_off(60), 1_100);
    capture.record(b, note_off(60), 1_200);
    capture.record(a, note_on(60, 0.5), 1_300);
    capture.record(a, note_off(60), 1_400);
    capture.record(a, LiveEvent::Sustain { on: false }, 1_500);
    let notes = capture.take(2_000);
    assert_eq!(notes.len(), 3);
    assert_eq!(notes[0].end, 1_200, "source B's release stands");
    assert_eq!((notes[1].start, notes[1].end), (1_000, 1_300), "a new press ends the pedal-held note");
    assert_eq!((notes[2].start, notes[2].end), (1_300, 1_500), "the pedal then holds the new note");
}

#[test]
fn all_notes_off_closes_the_keys_the_pedal_holds() {
    let capture = Capture::default();
    let port = source(7, 0);
    capture.record(port, LiveEvent::Sustain { on: true }, 900);
    capture.record(port, note_on(60, 0.5), 1_000);
    capture.record(port, note_off(60), 1_100);
    capture.record(port, LiveEvent::AllNotesOff, 1_500);
    let notes = capture.take(2_000);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].end, 1_500, "all notes off ends it");
}

#[test]
fn the_last_chord_is_the_keys_of_the_newest_press() {
    let capture = Capture::default();
    let port = source(7, 0);
    capture.record(port, note_on(60, 0.5), 1_000);
    capture.record(port, note_on(64, 0.5), 1_100);
    capture.record(port, note_on(67, 0.5), 1_200);
    assert_eq!(capture.last(), Some((vec![60, 64, 67], 1_200)), "the newest press names the chord");
    capture.record(port, note_off(64), 1_300);
    assert_eq!(capture.last(), Some((vec![60, 64, 67], 1_200)), "a release keeps the chord");
    let _ = capture.take(2_000);
    assert_eq!(capture.last(), Some((vec![60, 64, 67], 1_200)), "a take keeps the chord");
    capture.record(port, note_off(60), 2_100);
    capture.record(port, note_off(67), 2_200);
    capture.record(port, note_on(72, 0.5), 2_300);
    assert_eq!(capture.last(), Some((vec![72], 2_300)), "a single key after the chord replaces it");
}

#[test]
fn a_held_key_is_still_part_of_the_next_chord_after_a_capture() {
    let capture = Capture::default();
    let port = source(7, 0);
    capture.record(port, note_on(60, 0.5), 1_000);
    let _ = capture.take(2_000);
    capture.record(port, note_on(64, 0.5), 3_000);
    assert_eq!(capture.last(), Some((vec![60, 64], 3_000)), "C is still physically held");
}

#[test]
fn notes_expire_even_when_an_older_release_arrives_after_a_newer_one() {
    let capture = Capture::default();
    let port = source(7, 0);
    let base = suhina_engine::live_now() + KEEP_US + 10_000_000;
    // A newer note arrives first; an older release with a trailing timestamp follows it.
    capture.record(port, note_on(60, 0.5), base);
    capture.record(port, note_off(60), base + 2_000);
    capture.record(port, note_on(64, 0.5), base - KEEP_US);
    capture.record(port, note_off(64), base - KEEP_US + 1_000);
    assert_eq!(capture.notes(), 1, "the older note is forgotten behind the fresh one");
}

#[test]
fn finishing_an_active_project_closes_held_keys_and_clears_its_pedals() {
    let capture = Capture::default();
    let port = source(7, 0);
    capture.record(port, LiveEvent::Sustain { on: true }, 900);
    capture.record(port, note_on(60, 0.5), 1_000);
    capture.finish(1_500);
    let finished = capture.take(2_000);
    assert_eq!(finished.len(), 1, "the completed note stays");
    assert_eq!(finished[0].end, 1_500, "the held key ended at the handoff");
    // The pedal did not survive the handoff: a new release is not held.
    capture.record(port, note_on(64, 0.5), 2_100);
    capture.record(port, note_off(64), 2_200);
    let notes = capture.take(3_000);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].end, 2_200, "the next key is not sustained");
}

#[test]
fn a_capture_with_nothing_in_the_window_can_check_before_taking() {
    let capture = Capture::default();
    let port = source(7, 0);
    let base = suhina_engine::live_now();
    capture.record(port, note_on(60, 0.5), base);
    capture.record(port, note_off(60), base + 500);
    assert!(capture.has_notes_since(base + 1_000, 1_000), "the note started inside the window");
    assert!(!capture.has_notes_since(base + 1_000, 400), "the note is older than the window");
    let notes = capture.take(base + 1_000);
    assert_eq!(notes.len(), 1);
    capture.restore(notes);
    assert_eq!(capture.notes(), 1, "a failed command can put the take back");
    assert_eq!(capture.take(base + 1_000).len(), 1);
}

#[test]
fn notes_counts_held_and_completed_notes_and_none_after_a_take() {
    let capture = Capture::default();
    let port = source(7, 0);
    let now = suhina_engine::live_now();
    assert_eq!(capture.notes(), 0);
    capture.record(port, note_on(60, 0.5), now);
    capture.record(port, note_on(64, 0.5), now + 1);
    capture.record(port, note_off(60), now + 2);
    assert_eq!(capture.notes(), 2, "one held and one completed");
    let _ = capture.take(now + 3);
    assert_eq!(capture.notes(), 0);
}
