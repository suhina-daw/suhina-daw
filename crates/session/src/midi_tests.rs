// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The output port worker's queue: a burst that fits the caps is kept whole and drained in
//! order, and a queue at a cap makes room with its oldest write — the newest beats the oldest.

use super::*;

/// Every write the queue holds, in order, after it is closed — closing lets the drain end, so
/// the test never waits on a clock. The queue drains what it holds first.
fn drained(queue: &OutputQueue) -> Vec<Vec<u8>> {
    queue.close();
    let mut writes = Vec::new();
    while let Some(bytes) = queue.take() {
        writes.push(bytes);
    }
    writes
}

#[test]
fn midi_play_checks_its_event_and_says_when_no_engine_takes_it() {
    let mut projects = Projects::default();
    let played = play(
        &mut projects,
        &serde_json::json!({
            "kind": "noteOn", "key": 36, "velocity": 100, "channel": 9,
        }),
    )
    .unwrap();
    assert_eq!(played["played"], false, "no engine is playing in this test");
    assert_eq!(played["kind"], "noteOn");
    assert!(play(&mut projects, &serde_json::json!({ "kind": "noteOn", "key": 128 })).is_err());
    assert!(play(&mut projects, &serde_json::json!({ "kind": "noteOn" })).is_err());
    assert!(play(&mut projects, &serde_json::json!({ "kind": "noteOff", "key": -1 })).is_err());
    assert!(play(&mut projects, &serde_json::json!({ "kind": "allNotesOff", "channel": 16 })).is_err());
    assert!(play(&mut projects, &serde_json::json!({ "kind": "nope" })).is_err());
    // JSON's two spellings of a whole number both work; a fraction does not.
    play(
        &mut projects,
        &serde_json::json!({
            "kind": "noteOn", "key": 36.0, "velocity": 100.0, "channel": 9.0,
        }),
    )
    .unwrap();
    assert!(play(&mut projects, &serde_json::json!({ "kind": "noteOn", "key": 36.5 })).is_err());
}

#[test]
fn changing_the_capture_sink_finishes_the_old_projects_pedal() {
    let input = LiveInput::default();
    let old = std::sync::Arc::new(crate::capture::Capture::default());
    let new = std::sync::Arc::new(crate::capture::Capture::default());
    let source = LiveSource { port: 7, channel: 0 };
    input.set_capture(Some(old.clone()));
    input.send_at(source, LiveEvent::Sustain { on: true }, 1_000);
    input.set_capture(Some(new));
    let now = suhina_engine::live_now();
    old.record(source, LiveEvent::NoteOn { key: 60, velocity: 0.5 }, now);
    old.record(source, LiveEvent::NoteOff { key: 60 }, now + 100);
    let notes = old.take(now + 200);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].end, now + 100, "the old pedal was cleared at the switch");
}

#[test]
fn bank_sync_captures_mapped_keys_and_records_releases_on_bank_change() {
    let input = LiveInput::default();
    let capture = std::sync::Arc::new(crate::capture::Capture::default());
    input.set_capture(Some(capture.clone()));
    let bank: [u8; 16] = std::array::from_fn(|i| i as u8);
    input.set_pad_bank(Some(bank));
    let source = LiveSource { port: suhina_engine::port_id("Pads"), channel: 0 };
    let start = suhina_engine::live_now() + 1_000;
    input.send_at(source, LiveEvent::NoteOn { key: 36, velocity: 0.5 }, start);
    // Changing the visible bank while the controller pad is held releases the mapped key.
    input.set_pad_bank(None);
    let notes = capture.take(suhina_engine::live_now() + 1_000_000);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].key, 0, "the capture keeps the mapped key, not the controller's 36");
    assert_eq!(notes[0].start, start);
    assert!(notes[0].end >= start);
}

#[test]
fn a_burst_that_fits_is_kept_whole_in_order() {
    let queue = OutputQueue::default();
    for n in 0..OUTPUT_QUEUE {
        queue.push((n as u32).to_le_bytes().to_vec());
    }
    let writes = drained(&queue);
    assert_eq!(writes.len(), OUTPUT_QUEUE, "every write of the burst is kept");
    for (n, bytes) in writes.iter().enumerate() {
        assert_eq!(bytes, &(n as u32).to_le_bytes().to_vec(), "write {n} in order");
    }
}

#[test]
fn a_queue_at_its_count_cap_makes_room_with_the_oldest() {
    let queue = OutputQueue::default();
    for n in 0..=OUTPUT_QUEUE {
        queue.push((n as u32).to_le_bytes().to_vec());
    }
    let writes = drained(&queue);
    assert_eq!(writes.len(), OUTPUT_QUEUE, "still the cap's count");
    assert_eq!(writes[0], (1u32).to_le_bytes().to_vec(), "the oldest went");
    assert_eq!(writes[OUTPUT_QUEUE - 1], (OUTPUT_QUEUE as u32).to_le_bytes().to_vec(), "the newest came in");
}

#[test]
fn a_queue_at_its_byte_cap_makes_room_with_the_oldest() {
    const CHUNK: usize = 1024 * 1024;
    let queue = OutputQueue::default();
    for n in 0..=OUTPUT_QUEUE_BYTES / CHUNK {
        queue.push(vec![n as u8; CHUNK]);
    }
    let writes = drained(&queue);
    let kept: Vec<Vec<u8>> = (1..=OUTPUT_QUEUE_BYTES / CHUNK).map(|n| vec![n as u8; CHUNK]).collect();
    assert_eq!(writes, kept, "the oldest went and the rest stay in order");
}

#[test]
fn a_write_the_whole_budget_goes_when_the_queue_is_empty() {
    let queue = OutputQueue::default();
    queue.push(vec![7; OUTPUT_QUEUE_BYTES]);
    let writes = drained(&queue);
    assert_eq!(writes, vec![vec![7; OUTPUT_QUEUE_BYTES]], "a write within the budget is never refused");
}

/// A system whose output ports cannot be listed.
struct NoOutputs;

impl MidiSystem for NoOutputs {
    fn ports(&self) -> Result<Vec<(String, String)>, String> {
        Ok(Vec::new())
    }

    fn open(&self, _: &str, _: Arc<LiveInput>) -> Result<Box<dyn std::any::Any + Send>, String> {
        Err("no inputs".into())
    }

    fn outputs(&self) -> Result<Vec<(String, String)>, String> {
        Err("the MIDI system stopped answering".into())
    }
}

#[test]
fn outputs_that_cannot_be_listed_are_taken_as_they_were() {
    let mut midi = MidiInputs { system: Some(Arc::new(NoOutputs)), ..MidiInputs::default() };
    midi.last_outputs = vec!["Synth".into()];
    midi.out_ids.insert("Synth".into(), "Synth#1".into());
    let scanned = midi.scan().unwrap_or_else(|_| panic!("the inputs were listed"));
    assert_eq!(scanned.outputs, vec![("Synth".to_string(), "Synth#1".to_string())]);
}

/// A system with one output port that cannot be opened.
struct Refusing;

impl MidiSystem for Refusing {
    fn ports(&self) -> Result<Vec<(String, String)>, String> {
        Ok(Vec::new())
    }

    fn open(&self, _: &str, _: Arc<LiveInput>) -> Result<Box<dyn std::any::Any + Send>, String> {
        Err("no inputs".into())
    }

    fn outputs(&self) -> Result<Vec<(String, String)>, String> {
        Ok(vec![("Synth".into(), "Synth#1".into())])
    }

    fn open_output(&self, _: &str) -> Result<Box<dyn MidiOut>, String> {
        Err("taken by another program".into())
    }
}

#[test]
fn an_output_that_could_not_be_opened_is_not_listed_open() {
    let system: Arc<dyn MidiSystem> = Arc::new(Refusing);
    let mut midi = MidiInputs { system: Some(Arc::clone(&system)), ..MidiInputs::default() };
    midi.last_outputs = vec!["Synth".into()];
    // The writing thread opens the port; what it could not open is said once it tried.
    let mut notices = midi.sync_track_outputs(&["Synth".into()]);
    midi.track_out.settle();
    notices.extend(midi.track_out.take_notices());
    assert_eq!(notices.len(), 1, "{notices:?}");
    let listed = midi.describe_outputs();
    assert_eq!(listed[0]["sent"], serde_json::json!(true));
    assert_eq!(listed[0]["open"], serde_json::json!(false));
}

#[test]
fn all_notes_off_from_one_source_keeps_another_sources_mapped_pad_held() {
    let input = LiveInput::default();
    let bank: [u8; 16] = std::array::from_fn(|i| i as u8);
    input.set_pad_bank(Some(bank));
    let pads = LiveSource { port: suhina_engine::port_id("Pads"), channel: 0 };
    let keys = LiveSource { port: suhina_engine::port_id("Keys"), channel: 0 };
    input.send_from(pads, LiveEvent::NoteOn { key: 36, velocity: 0.5 });
    input.send_from(keys, LiveEvent::NoteOn { key: 40, velocity: 0.5 });
    assert_eq!(input.held_pad_notes(), [0, 4]);
    input.send_from(keys, LiveEvent::AllNotesOff);
    assert_eq!(input.held_pad_notes(), [0], "only the source that sent AllNotesOff lets go");
    input.set_pad_bank(None);
    assert!(input.held_pad_notes().is_empty(), "the other source's held pad still releases on bank change");
}

#[test]
fn a_port_claimed_by_a_program_is_released_from_the_live_pad_mapping() {
    let ports = vec!["Pads".to_string(), "Keys".to_string()];
    let off = BTreeSet::new();
    let stale = BTreeSet::new();
    let taken: BTreeSet<String> = ["Pads".to_string()].into_iter().collect();
    let lost = lost_pad_ports(["Pads", "Keys"].into_iter(), &ports, &off, &stale, &taken);
    assert_eq!(lost, [suhina_engine::port_id("Pads")], "only the claimed port closes its live connection");
    assert!(lost_pad_ports(["Keys"].into_iter(), &ports, &off, &stale, &taken).is_empty());
}
