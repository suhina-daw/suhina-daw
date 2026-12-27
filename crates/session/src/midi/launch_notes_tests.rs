// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Mapped MIDI notes at the live input: which notes are taken, what is queued for them, and
//! what still plays. A note that plays shows in [`LiveInput::drain_observed`]; a taken one
//! never does.

use std::sync::atomic::{AtomicUsize, Ordering};

use suhina_device_api::{NoteExpressionKind, NoteExpressionState};

use super::*;
use crate::LiveInput;

fn pads(channel: u8) -> LiveSource {
    LiveSource { port: suhina_engine::port_id("Pads"), channel }
}

fn notes(list: &[(u8, u8)]) -> BTreeSet<(u8, u8)> {
    list.iter().copied().collect()
}

fn press(channel: u8, note: u8) -> MappedNote {
    MappedNote { port: pads(0).port, channel, note, pressed: true }
}

fn release(channel: u8, note: u8) -> MappedNote {
    MappedNote { port: pads(0).port, channel, note, pressed: false }
}

/// How many events went on to the engine's side since the last call.
fn played(input: &LiveInput) -> usize {
    input.drain_observed().len()
}

#[test]
fn a_mapped_note_is_taken_and_an_unmapped_one_plays() {
    let input = LiveInput::default();
    // Channel 10, note 36: the source `note:10:36`. The driver counts channels from 0.
    input.set_mapped_notes(notes(&[(10, 36)]), false);
    input.send_from(pads(9), LiveEvent::NoteOn { key: 36, velocity: 0.8 });
    input.send_from(pads(9), LiveEvent::NoteOn { key: 37, velocity: 0.8 });
    // The same note on another channel is another source.
    input.send_from(pads(0), LiveEvent::NoteOn { key: 36, velocity: 0.8 });
    assert_eq!(input.drain_mapped(), [press(10, 36)]);
    assert_eq!(played(&input), 2);
    assert_eq!(input.held_mapped_notes(), 1);

    // Its note off is the release, as a note off or as a note on of velocity 0.
    input.send_from(pads(9), LiveEvent::NoteOff { key: 36 });
    input.send_from(pads(9), LiveEvent::NoteOn { key: 36, velocity: 0.8 });
    input.send_from(pads(9), LiveEvent::NoteOn { key: 36, velocity: 0.0 });
    assert_eq!(input.drain_mapped(), [release(10, 36), press(10, 36), release(10, 36)]);
    assert_eq!(played(&input), 0);
    // The unmapped notes' releases play.
    input.send_from(pads(9), LiveEvent::NoteOff { key: 37 });
    assert_eq!(played(&input), 1);
    assert!(input.drain_mapped().is_empty());
}

#[test]
fn the_computer_keyboard_is_never_taken() {
    let input = LiveInput::default();
    input.set_mapped_notes(notes(&[(1, 60)]), true);
    input.send(LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    assert!(input.drain_mapped().is_empty());
    assert_eq!(played(&input), 1);
}

#[test]
fn a_taken_occurrence_takes_its_expression_and_release_with_it() {
    let input = LiveInput::default();
    input.set_mapped_notes(notes(&[(1, 60)]), false);
    let id = |serial| NoteInstanceId::from_parts(1, serial).unwrap();
    let on = |key| NoteInstanceEvent::On { key, velocity: 0.8, expression: NoteExpressionState::default() };
    let bend = NoteInstanceEvent::Expression { kind: NoteExpressionKind::Pitch, value: 1.0 };
    input.send_from(pads(0), LiveEvent::Instance { id: id(1), event: on(60) });
    input.send_from(pads(0), LiveEvent::Instance { id: id(2), event: on(61) });
    input.send_from(pads(0), LiveEvent::Instance { id: id(1), event: bend });
    input.send_from(pads(0), LiveEvent::Instance { id: id(2), event: bend });
    assert_eq!(input.drain_mapped(), [press(1, 60)]);
    assert_eq!(played(&input), 2, "the unmapped occurrence and its bend play");
    input.send_from(
        pads(0),
        LiveEvent::Instance { id: id(1), event: NoteInstanceEvent::Off { key: 60, velocity: 0.0 } },
    );
    assert_eq!(input.drain_mapped(), [release(1, 60)]);
    // A choke lets go too.
    input.send_from(pads(0), LiveEvent::Instance { id: id(3), event: on(60) });
    input.send_from(pads(0), LiveEvent::Instance { id: id(3), event: NoteInstanceEvent::Choke { key: 60 } });
    assert_eq!(input.drain_mapped(), [press(1, 60), release(1, 60)]);
    assert_eq!(played(&input), 0);
    assert_eq!(input.held_mapped_notes(), 0);
}

#[test]
fn a_second_note_on_without_a_note_off_is_one_press() {
    let input = LiveInput::default();
    input.set_mapped_notes(notes(&[(1, 60)]), false);
    input.send_from(pads(0), LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    input.send_from(pads(0), LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    input.send_from(pads(0), LiveEvent::NoteOff { key: 60 });
    assert_eq!(input.drain_mapped(), [press(1, 60), release(1, 60)]);
    assert_eq!(played(&input), 0);
}

#[test]
fn all_notes_off_releases_the_sources_taken_notes_and_goes_on() {
    let input = LiveInput::default();
    input.set_mapped_notes(notes(&[(1, 60), (2, 61)]), false);
    input.send_from(pads(0), LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    input.send_from(pads(1), LiveEvent::NoteOn { key: 61, velocity: 0.8 });
    // A closed port sends this on every channel.
    input.send_from(pads(0), LiveEvent::AllNotesOff);
    assert_eq!(input.drain_mapped(), [press(1, 60), press(2, 61), release(1, 60)]);
    assert_eq!(played(&input), 1, "the message itself reaches the engine");
    assert_eq!(input.held_mapped_notes(), 1);
}

#[test]
fn a_note_held_when_the_mappings_change_is_still_released() {
    let input = LiveInput::default();
    input.set_mapped_notes(notes(&[(1, 60)]), false);
    input.send_from(pads(0), LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    input.set_mapped_notes(BTreeSet::new(), false);
    input.send_from(pads(0), LiveEvent::NoteOff { key: 60 });
    assert_eq!(input.drain_mapped(), [press(1, 60), release(1, 60)]);
    assert_eq!(played(&input), 0, "its note off does not reach a track that never heard its note on");
    // A note that was sounding before it was mapped keeps its note off.
    input.send_from(pads(0), LiveEvent::NoteOn { key: 62, velocity: 0.8 });
    input.set_mapped_notes(notes(&[(1, 62)]), false);
    input.send_from(pads(0), LiveEvent::NoteOff { key: 62 });
    assert_eq!(played(&input), 2);
    assert!(input.drain_mapped().is_empty());
}

#[test]
fn the_mapping_mode_takes_every_note() {
    let input = LiveInput::default();
    input.set_mapped_notes(BTreeSet::new(), true);
    input.send_from(pads(9), LiveEvent::NoteOn { key: 40, velocity: 0.8 });
    input.send_from(pads(9), LiveEvent::NoteOff { key: 40 });
    // Other messages are not notes and play on.
    input.send_from(pads(9), LiveEvent::Controller { number: 1, value: 0.5 });
    assert_eq!(input.drain_mapped(), [press(10, 40), release(10, 40)]);
    assert_eq!(played(&input), 1);
}

#[test]
fn a_mapped_note_wins_over_the_visible_pad_bank() {
    let input = LiveInput::default();
    input.set_pad_bank(Some(std::array::from_fn(|i| 60 + i as u8)));
    input.set_mapped_notes(notes(&[(1, 36)]), false);
    input.send_from(pads(0), LiveEvent::NoteOn { key: 36, velocity: 0.8 });
    input.send_from(pads(0), LiveEvent::NoteOn { key: 37, velocity: 0.8 });
    assert_eq!(input.drain_mapped(), [press(1, 36)]);
    assert_eq!(input.held_pad_notes(), [61], "only the unmapped pad plays the bank");
}

#[test]
fn a_handoff_releases_what_is_held_and_forgets_the_notes() {
    let input = LiveInput::default();
    input.set_mapped_notes(notes(&[(1, 60), (1, 61)]), false);
    input.send_from(pads(0), LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    input.send_from(pads(0), LiveEvent::NoteOn { key: 61, velocity: 0.8 });
    input.send_from(pads(0), LiveEvent::NoteOff { key: 61 });
    assert_eq!(input.hand_off_mapped(), [press(1, 60), press(1, 61), release(1, 61), release(1, 60)]);
    assert_eq!(input.held_mapped_notes(), 0);
    assert!(input.drain_mapped().is_empty());
    // Until the window says what the next project maps, notes play.
    input.send_from(pads(0), LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    assert_eq!(played(&input), 1);
}

#[test]
fn the_waker_is_called_for_each_press_and_release() {
    let input = LiveInput::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    input.set_mapped_waker(Some(Arc::new(move || {
        counted.fetch_add(1, Ordering::Relaxed);
    })));
    input.set_mapped_notes(notes(&[(1, 60)]), false);
    input.send_from(pads(0), LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    input.send_from(pads(0), LiveEvent::NoteOn { key: 61, velocity: 0.8 });
    input.send_from(pads(0), LiveEvent::NoteOff { key: 60 });
    assert_eq!(calls.load(Ordering::Relaxed), 2, "an unmapped note wakes nothing");
}

#[test]
fn a_held_note_stays_taken_after_its_mapping_is_removed() {
    let input = LiveInput::default();
    input.set_mapped_notes(notes(&[(1, 60)]), false);
    input.send_from(pads(0), LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    input.set_mapped_notes(BTreeSet::new(), false);
    // A second note on before the note off must not play: its note off is the held pad's, so
    // a track that heard it would never hear it end.
    input.send_from(pads(0), LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    assert_eq!(played(&input), 0);
    input.send_from(pads(0), LiveEvent::NoteOff { key: 60 });
    assert_eq!(input.drain_mapped(), [press(1, 60), release(1, 60)]);
    assert_eq!(played(&input), 0);
    // Let go, the note is unmapped and plays.
    input.send_from(pads(0), LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    assert_eq!(played(&input), 1);
}

#[test]
fn every_occurrence_of_a_held_pad_stays_taken_until_the_last_ends() {
    let input = LiveInput::default();
    input.set_mapped_notes(notes(&[(1, 60)]), false);
    let id = |serial| NoteInstanceId::from_parts(1, serial).unwrap();
    let on = NoteInstanceEvent::On { key: 60, velocity: 0.8, expression: NoteExpressionState::default() };
    let off = NoteInstanceEvent::Off { key: 60, velocity: 0.0 };
    let bend = NoteInstanceEvent::Expression { kind: NoteExpressionKind::Pitch, value: 1.0 };
    // Two note ons of one key are two occurrences, which the port ends oldest first.
    input.send_from(pads(0), LiveEvent::Instance { id: id(1), event: on });
    input.send_from(pads(0), LiveEvent::Instance { id: id(2), event: on });
    assert_eq!(input.drain_mapped(), [press(1, 60)], "one pad, one press");
    input.send_from(pads(0), LiveEvent::Instance { id: id(1), event: bend });
    input.send_from(pads(0), LiveEvent::Instance { id: id(1), event: off });
    assert!(input.drain_mapped().is_empty(), "the pad is still down on its second occurrence");
    input.send_from(pads(0), LiveEvent::Instance { id: id(2), event: bend });
    input.send_from(pads(0), LiveEvent::Instance { id: id(2), event: off });
    assert_eq!(input.drain_mapped(), [release(1, 60)]);
    assert_eq!(played(&input), 0, "nothing of either occurrence reached the engine");
    assert_eq!(input.held_mapped_notes(), 0);
}

#[test]
fn a_full_queue_drops_presses_whole_and_never_a_release() {
    let input = LiveInput::default();
    input.set_mapped_notes(BTreeSet::new(), true);
    // A pad goes down and the window runs its press; its release then waits in the queue.
    input.send_from(pads(0), LiveEvent::NoteOn { key: 1, velocity: 0.8 });
    assert_eq!(input.drain_mapped(), [press(1, 1)]);
    input.send_from(pads(0), LiveEvent::NoteOff { key: 1 });
    // Far more presses and releases than the queue holds arrive before the window draws.
    for _ in 0..2 * QUEUE_CAP {
        input.send_from(pads(0), LiveEvent::NoteOn { key: 2, velocity: 0.8 });
        input.send_from(pads(0), LiveEvent::NoteOff { key: 2 });
    }
    let queued = input.drain_mapped();
    assert_eq!(queued.first(), Some(&release(1, 1)), "the first pad's release is still there");
    assert!(queued.len() <= QUEUE_CAP + 1, "{}", queued.len());
    // What was queued is whole: every press has its release after it.
    let (presses, releases) = queued.iter().skip(1).fold((0, 0), |(p, r), note| {
        assert!(note.pressed || r < p, "a release without its press");
        if note.pressed { (p + 1, r) } else { (p, r + 1) }
    });
    assert_eq!(presses, releases);
    assert_eq!(played(&input), 0, "a dropped press is not played either");
    assert_eq!(input.held_mapped_notes(), 0);
}

#[test]
fn the_held_notes_are_capped() {
    let input = LiveInput::default();
    input.set_mapped_notes(BTreeSet::new(), true);
    for round in 0..3 {
        for key in 0..128 {
            input.send_from(pads(round), LiveEvent::NoteOn { key, velocity: 0.8 });
        }
    }
    assert_eq!(input.held_mapped_notes(), HELD_CAP);
    assert_eq!(input.drain_mapped().len(), HELD_CAP);
    assert_eq!(played(&input), 0, "a press past the cap is dropped, not played");
}

#[test]
fn unchanged_frames_reuse_the_midi_mapping_until_an_edit_or_handoff() {
    let input = LiveInput::default();
    let mut s = crate::Session::new(crate::blank_project());
    let count = std::cell::Cell::new(0);
    let sync = |s: &crate::Session, learn| {
        input.sync_mapped_notes(s, learn, |_| {
            count.set(count.get() + 1);
            notes(&[(1, 60)])
        })
    };
    sync(&s, false);
    sync(&s, false);
    assert_eq!(count.get(), 1);
    s.execute("tempo.addPoint", &serde_json::json!({"beat": 4, "bpm": 90})).unwrap();
    sync(&s, false);
    s.execute("edit.undo", &serde_json::json!({})).unwrap();
    sync(&s, false);
    sync(&s, true);
    assert_eq!(count.get(), 4);
    input.hand_off_mapped();
    sync(&s, true);
    sync(&crate::Session::new(crate::blank_project()), true);
    assert_eq!(count.get(), 6);
}
