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
