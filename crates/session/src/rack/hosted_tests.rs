// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn identified_notes_keep_their_host_id_and_carry_expression() {
    let id = suhina_device_api::NoteInstanceId::from_parts(1, 1).unwrap();
    let second = suhina_device_api::NoteInstanceId::from_parts(1, 2).unwrap();
    let expression = suhina_device_api::NoteExpressionState::new(12.0, 0.5, 0.25).unwrap();
    let neutral = suhina_device_api::NoteExpressionState::NEUTRAL;
    let on = |key| suhina_device_api::NoteInstanceEvent::On { key, velocity: 1.0, expression };
    let mut ids = NoteIds::new();
    let mut out = Vec::with_capacity(8);
    push_event_with_ids(&mut out, &mut ids, 0, DeviceEvent::Instance { id, event: on(60) }, 2);
    let note = out.first().expect("the note").note;
    assert!(note > 0, "an identified note has a host id");
    assert!(matches!(out[0].kind, EventKind::NoteOn { channel: 2, key: 60, .. }));
    for (kind, value) in [(0, 12.0), (1, 0.5), (2, 0.25)] {
        assert!(
            out.iter().any(|event| matches!(
                event.kind,
                EventKind::Expression { kind: at, value: got }
                    if at == kind && (got - value).abs() < 1e-6
            )),
            "{kind:?} at its note-on: {out:?}"
        );
    }

    // A second note on the same key is its own occurrence and has its own host id.
    let mut second_out = Vec::with_capacity(8);
    push_event_with_ids(
        &mut second_out,
        &mut ids,
        1,
        DeviceEvent::Instance {
            id: second,
            event: suhina_device_api::NoteInstanceEvent::On { key: 60, velocity: 1.0, expression: neutral },
        },
        2,
    );
    let second_note = second_out.first().expect("the second note").note;
    assert!(second_note > 0 && second_note != note, "{note} and {second_note}");
    assert_eq!(second_out.len(), 1, "neutral expression adds no event");

    // Expression after the note-on goes to the occurrence it names, not the key.
    let mut update = Vec::with_capacity(1);
    push_event_with_ids(
        &mut update,
        &mut ids,
        2,
        DeviceEvent::Instance {
            id,
            event: suhina_device_api::NoteInstanceEvent::Expression {
                kind: suhina_device_api::NoteExpressionKind::Pressure,
                value: 0.75,
            },
        },
        2,
    );
    assert_eq!(update.first().map(|event| event.note), Some(note));
    assert!(matches!(update[0].kind, EventKind::Expression { kind: 1, value } if (value - 0.75).abs() < 1e-6));

    let mut off = Vec::with_capacity(1);
    push_event_with_ids(
        &mut off,
        &mut ids,
        3,
        DeviceEvent::Instance { id, event: suhina_device_api::NoteInstanceEvent::Off { key: 60, velocity: 0.5 } },
        2,
    );
    assert_eq!(off.first().map(|event| event.note), Some(note));
    assert!(matches!(off[0].kind, EventKind::NoteOff { channel: 2, key: 60, .. }));
    // The second occurrence still has its id after the first one's release.
    let mut still = Vec::with_capacity(1);
    push_event_with_ids(
        &mut still,
        &mut ids,
        4,
        DeviceEvent::Instance {
            id: second,
            event: suhina_device_api::NoteInstanceEvent::Expression {
                kind: suhina_device_api::NoteExpressionKind::Timbre,
                value: 0.75,
            },
        },
        2,
    );
    assert_eq!(still.first().map(|event| event.note), Some(second_note));
}

#[test]
fn an_all_notes_off_releases_identified_slots() {
    let audio = suhina_plugins::PluginAudio::unhosted(2, MAX_BLOCK_FRAMES as u32).unwrap();
    let mut hosted = Hosted::new(audio);
    let id = suhina_device_api::NoteInstanceId::from_parts(1, 1).unwrap();
    assert!(hosted.note_ids.open(id).is_some());
    hosted.stop_notes_overflow = true;
    let buffer = [0.0; 64];
    assert!(hosted.take(&buffer, &[]));
    assert!(hosted.note_ids.slots.iter().all(|slot| slot.released), "all notes off frees every slot");
}

#[test]
fn an_ordinary_all_notes_off_releases_every_identified_slot() {
    let mut out = Vec::with_capacity(8);
    let mut ids = NoteIds::new();
    for serial in 1..=4 {
        let id = suhina_device_api::NoteInstanceId::from_parts(2, serial).unwrap();
        assert!(ids.open(id).is_some());
    }
    push_event_with_ids(&mut out, &mut ids, 0, DeviceEvent::AllNotesOff, 0);
    assert!(ids.slots.iter().all(|slot| slot.released), "a stop frees the notes it ended");
    // A new occurrence can take a released slot and keep its own host id.
    let next = suhina_device_api::NoteInstanceId::from_parts(2, 9).unwrap();
    assert!(ids.open(next).is_some());
}

#[test]
fn a_dropped_stop_releases_every_channel() {
    let mut out = Vec::with_capacity(MAX_EVENTS);
    all_notes_off_everywhere(&mut out);
    let channels: Vec<u8> = out
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Controller { channel, number: ALL_NOTES_OFF, .. } => Some(channel),
            _ => None,
        })
        .collect();
    assert_eq!(channels, (0..16).collect::<Vec<u8>>());
}

#[test]
fn a_dropped_stop_releases_every_channel_when_the_block_is_full() {
    let audio = suhina_plugins::PluginAudio::unhosted(2, MAX_BLOCK_FRAMES as u32).unwrap();
    let mut hosted = Hosted::new(audio);
    // Earlier blocks that were not sent carried a full block of releases, and the held
    // stop dropped notes: the release of every channel must still reach the plug-in.
    let carried: Vec<(u8, u8)> = (0..MAX_EVENTS).map(|i| ((i / 128) as u8, (i % 128) as u8)).collect();
    for &(channel, key) in &carried {
        hosted.carried.push(Event { frame: 0, note: -1, kind: EventKind::NoteOff { channel, key, velocity: 0.0 } });
    }
    hosted.stop_notes.push((DeviceEvent::Off { key: 60, velocity: 0.0 }, 3));
    hosted.stop_notes_overflow = true;
    let buffer = [0.0; 64];
    let (mut offs, mut everywhere) = (Vec::new(), Vec::new());
    for _ in 0..4 {
        assert!(hosted.take(&buffer, &[]));
        for event in &hosted.events {
            match event.kind {
                EventKind::NoteOff { channel, key, .. } => offs.push((channel, key)),
                EventKind::Controller { channel, number: ALL_NOTES_OFF, .. } => everywhere.push(channel),
                _ => {}
            }
        }
    }
    offs.sort_unstable();
    assert_eq!(offs, carried, "every carried release reaches the plug-in once");
    assert_eq!(everywhere, (0..16).collect::<Vec<u8>>());
}
