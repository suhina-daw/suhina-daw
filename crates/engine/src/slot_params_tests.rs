// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_model::{AutomationLane, AutomationPoint, DeviceKind};

fn device(params: &[(&str, f64)], lanes: &[(&str, &[(f64, f64)])]) -> Device {
    Device {
        params: params.iter().map(|(id, v)| DeviceParam::new(*id, *v)).collect(),
        automation: lanes
            .iter()
            .map(|(param, points)| AutomationLane {
                param: (*param).into(),
                points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
                enabled: true,
            })
            .collect(),
        ..Device::new("P", DeviceKind::Clap { id: "x".into() })
    }
}

#[test]
fn a_lane_is_a_line_between_its_points() {
    let points = [(100, 0.0), (200, 1.0), (200, 0.25), (300, 0.25)];
    assert_eq!(value_at(&points, 0), Some(0.0));
    assert_eq!(value_at(&points, 150), Some(0.5));
    // Two points at one frame: a jump, the later wins from there on.
    assert_eq!(value_at(&points, 199), Some(0.99));
    assert_eq!(value_at(&points, 200), Some(0.25));
    assert_eq!(value_at(&points, 1_000), Some(0.25));
    assert_eq!(value_at(&[], 5), None);
}

#[test]
fn set_values_go_first_then_the_lanes_at_their_frames() {
    // 1 beat = 100 frames.
    let mut params =
        SlotParams::new(&device(&[("7", 0.5), ("x", 1.0)], &[("3", &[(1.0, 0.0), (2.0, 1.0)])]), 100.0, &[]);
    params.plan(None, 0, 256);
    // Stopped: the set value only (the id that is not a number is left out); the lane waits
    // for the transport to move.
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 7, value: 0.5 }]);
    params.plan(None, 0, 256);
    assert!(params.block().is_empty(), "sent once");
    // Playing from frame 0: flat until frame 100, then a ramp to frame 200, sent every
    // RAMP_STEP frames and at the points.
    params.plan(Some(0), 0, 256);
    let frames: Vec<usize> = params.block().iter().map(|e| e.frame).collect();
    assert_eq!(frames, [0, 128, 192, 200]);
    let values: Vec<f64> = params.block().iter().map(|e| e.value).collect();
    assert_eq!(values, [0.0, 0.28, 0.92, 1.0]);
    // A span of the block gets its own events, from its start.
    assert_eq!(
        params.span(150, 256),
        [ParamEvent { frame: 42, id: 3, value: 0.92 }, ParamEvent { frame: 50, id: 3, value: 1.0 }]
    );
    // A restart sends the set values again; a value set while playing goes next block.
    params.restart();
    params.set(9, 0.75);
    params.plan(None, 150, 64);
    assert_eq!(
        params.block(),
        [
            ParamEvent { frame: 0, id: 7, value: 0.5 },
            ParamEvent { frame: 0, id: 9, value: 0.75 },
            ParamEvent { frame: 0, id: 9, value: 0.75 }
        ]
    );
}

/// An imported lane that waits for its plug-in is left out, and the set value of its
/// parameter plays; a lane of the same id with other points (drawn in its place) plays, as
/// does a lane of another id (#1810).
#[test]
fn a_held_lane_is_left_out_and_its_set_value_plays() {
    let imported: &[(f64, f64)] = &[(0.0, 0.0), (2.0, 1.0)];
    let drawn: &[(f64, f64)] = &[(0.0, 0.5), (2.0, 0.5)];
    let mark = |points: &[(f64, f64)]| device(&[], &[("1", points)]).automation[0].fingerprint();
    let first_values = |lanes: &[(&str, &[(f64, f64)])], held: &[crate::HeldLane]| {
        let mut params = SlotParams::holding(&device(&[("1", 0.25)], lanes), 100.0, &[], held);
        params.plan(Some(0), 0, 64);
        params.block().to_vec()
    };
    let set = ParamEvent { frame: 0, id: 1, value: 0.25 };
    let lane_start = |id, value| ParamEvent { frame: 0, id, value };
    // Not held: the set value, then the lane from its first point.
    assert_eq!(first_values(&[("1", imported)], &[]), [set, lane_start(1, 0.0)]);
    // Held while it is the lane imported, or any lane of the id when no mark was kept.
    for held in [(1, Some(mark(imported))), (1, None)] {
        assert_eq!(first_values(&[("1", imported)], &[held]), [set], "{held:?}");
    }
    // A lane drawn in its place, and a lane of another id, play.
    assert_eq!(first_values(&[("1", drawn)], &[(1, Some(mark(imported)))]), [set, lane_start(1, 0.5)]);
    assert_eq!(first_values(&[("2", imported)], &[(1, None)]), [set, lane_start(2, 0.0)]);
    // A value set by hand while playing goes to the plug-in.
    let mut params = SlotParams::holding(&device(&[], &[("1", imported)]), 100.0, &[], &[(1, None)]);
    params.set(1, 0.75);
    params.plan(Some(0), 0, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 1, value: 0.75 }]);
}

/// A parameter that takes steps holds each point's value until the next, as drawn (#1205).
#[test]
fn a_stepped_parameters_lane_holds_each_value() {
    let lane: &[(f64, f64)] = &[(0.0, 0.0), (2.0, 1.0)];
    for (stepped, value) in [(&[4][..], 0.0), (&[][..], 0.75)] {
        let mut params = SlotParams::new(&device(&[], &[("4", lane)]), 100.0, stepped);
        params.plan(None, 50, 64);
        params.plan(None, 150, 64);
        assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value }], "{stepped:?}");
    }
}

/// Stopped, a lane sends its value where the transport stands when the transport is moved
/// and when the lanes change, so the plug-in's editor follows the lane while stopped too; a
/// processor that just started keeps the state it was given until then, so opening a
/// project changes nothing in its plug-ins (#1205).
#[test]
fn a_stopped_lane_sends_its_value_at_the_playhead_when_it_changes() {
    let lane: &[(f64, f64)] = &[(0.0, 0.0), (2.0, 1.0)];
    let mut params = SlotParams::new(&device(&[], &[("4", lane)]), 100.0, &[]);
    params.plan(None, 50, 64);
    assert!(params.block().is_empty(), "a processor just started keeps its state");
    params.plan(None, 150, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value: 0.75 }], "the playhead moved");
    params.plan(None, 150, 64);
    assert!(params.block().is_empty(), "standing still sends nothing more");
    // A graph built again with the same lane sends nothing; an edit of the lane sends the new
    // line's value there.
    let mut same = SlotParams::new(&device(&[], &[("4", lane)]), 100.0, &[]);
    params.adopt(&mut same);
    params.plan(None, 150, 64);
    assert!(params.block().is_empty(), "the same lane");
    let mut fresh = SlotParams::new(&device(&[], &[("4", &[(0.0, 1.0)])]), 100.0, &[]);
    params.adopt(&mut fresh);
    params.plan(None, 150, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value: 1.0 }]);
    // A new processor keeps the state it starts with until the transport moves.
    params.restart();
    params.plan(None, 150, 64);
    assert!(params.block().is_empty());
    params.plan(None, 50, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value: 1.0 }]);
    // Stopping where it played to sends the value there once more.
    params.plan(Some(150), 150, 64);
    params.plan(None, 214, 64);
    assert_eq!(params.block().len(), 1);
}

#[test]
fn an_edit_sends_only_what_changed() {
    let mut running = SlotParams::new(&device(&[("1", 0.5), ("2", 0.5)], &[]), 100.0, &[]);
    running.plan(None, 0, 64);
    let mut fresh = SlotParams::new(&device(&[("1", 0.5), ("2", 0.9)], &[("1", &[(0.0, 0.1)])]), 100.0, &[]);
    running.adopt(&mut fresh);
    running.plan(Some(0), 0, 64);
    assert_eq!(
        running.block(),
        [ParamEvent { frame: 0, id: 2, value: 0.9 }, ParamEvent { frame: 0, id: 1, value: 0.1 }]
    );
}

#[test]
fn hostile_lanes_stay_within_bounds() {
    let many: Vec<(f64, f64)> = (0..5_000).map(|i| (f64::from(i) * 0.001, f64::from(i % 2))).collect();
    let wild: &[(f64, f64)] = &[(f64::NAN, 1.0), (-5.0, f64::INFINITY), (1e300, 0.5)];
    let lanes: Vec<(String, &[(f64, f64)])> =
        (0..300).map(|i| (i.to_string(), if i == 0 { wild } else { many.as_slice() })).collect();
    let lanes: Vec<(&str, &[(f64, f64)])> = lanes.iter().map(|(p, l)| (p.as_str(), *l)).collect();
    let mut params = SlotParams::new(&device(&[], &lanes), 22_050.0, &[]);
    for time in [0, 1, u64::MAX / 2, u64::MAX - 10] {
        params.plan(Some(time), time, 1024);
        assert!(params.block().len() <= MAX_BLOCK_PARAMS);
        assert!(params.block().windows(2).all(|w| w[0].frame <= w[1].frame));
        assert!(params.block().iter().all(|e| e.frame < 1024 && e.value.is_finite()));
    }
}

/// Held lanes take none of the places of the lanes that play, however many there are (#1810).
#[test]
fn more_held_lanes_than_a_slot_plays_leave_room_for_the_matched_one() {
    let points: &[(f64, f64)] = &[(1.0, 0.0), (2.0, 1.0)];
    let names: Vec<String> = (0..=MAX_LANES).map(|n| n.to_string()).collect();
    let lanes: Vec<_> = names.iter().map(|name| (name.as_str(), points)).collect();
    let held: Vec<crate::HeldLane> = (0..MAX_LANES as u32).map(|id| (id, None)).collect();
    let mut params = SlotParams::holding(&device(&[("3", 0.25)], &lanes), 100.0, &[], &held);
    assert_eq!(params.lanes.iter().map(|l| l.id).collect::<Vec<_>>(), [MAX_LANES as u32]);
    params.plan(Some(0), 0, 64);
    assert!(params.block().iter().any(|e| e.id == 3 && e.value == 0.25), "a held lane's set value plays");
}

/// A graph swap installing a removed modulation's base restoration keeps it even when the
/// manual-value queue is already full; restorations have reserved room past manual sets.
#[test]
fn adopt_restores_a_removed_modulation_when_the_manual_queue_is_full() {
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    let mut old = SlotParams::new(&device(&[], &[]), 100.0, &[]);
    old.add_modulated(7, shape, 0.5, suhina_model::DeviceId(1));
    for id in 100..100 + MAX_QUEUED as u32 {
        old.set(id, 0.5);
    }
    assert_eq!(old.queued.len(), MAX_QUEUED, "the manual queue is full");
    let mut fresh = SlotParams::new(&device(&[("7", 0.25)], &[]), 100.0, &[]);
    old.adopt(&mut fresh);
    assert!(
        old.queued.iter().any(|&(id, value)| id == 7 && value == 0.25),
        "the removed mapping's restoration was queued: {:?}",
        old.queued.last()
    );
    old.plan(None, 0, 64);
    assert!(
        old.block().iter().any(|event| event.id == 7 && event.value == 0.25),
        "the restoration is sent in the next block"
    );
}

/// An unrelated graph swap keeps a stopped preview for the same target and surviving lane,
/// while a changed or removed lane does not carry the old preview.
#[test]
fn adoption_keeps_a_stopped_preview_only_for_a_surviving_lane() {
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    let lane: &[(f64, f64)] = &[(0.0, 0.5), (100.0, 0.5)];
    let mut params = SlotParams::new(&device(&[("7", 0.5)], &[("7", lane)]), 1.0, &[]);
    params.add_modulated(7, shape, 0.5, suhina_model::DeviceId(1));
    params.plan(None, 50, 64);
    params.set(7, 0.9);
    let mut unrelated = SlotParams::new(&device(&[("7", 0.5)], &[("7", lane)]), 1.0, &[]);
    unrelated.add_modulated(7, shape, 0.5, suhina_model::DeviceId(1));
    params.adopt(&mut unrelated);
    params.plan(None, 50, 64);
    assert_eq!(
        params.block(),
        [ParamEvent { frame: 0, id: 7, value: 0.9 }],
        "the active stopped preview survives an unrelated swap"
    );

    let changed: &[(f64, f64)] = &[(0.0, 0.3), (100.0, 0.3)];
    let mut params = SlotParams::new(&device(&[("7", 0.5)], &[("7", lane)]), 1.0, &[]);
    params.add_modulated(7, shape, 0.5, suhina_model::DeviceId(1));
    params.plan(None, 50, 64);
    params.set(7, 0.9);
    let mut changed_lane = SlotParams::new(&device(&[("7", 0.5)], &[("7", changed)]), 1.0, &[]);
    changed_lane.add_modulated(7, shape, 0.5, suhina_model::DeviceId(1));
    params.adopt(&mut changed_lane);
    params.plan(None, 50, 64);
    assert_eq!(
        params.block(),
        [ParamEvent { frame: 0, id: 7, value: 0.3 }],
        "a changed lane drops the stale preview and uses the new lane"
    );
}

/// An ordinary mapped base edit without an automation lane is not a preview, so a graph swap
/// restoring the project base sends the restored value instead of the undone edit.
#[test]
fn adoption_does_not_turn_a_lane_less_base_edit_into_a_preview() {
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    let mut params = SlotParams::new(&device(&[("7", 0.2)], &[]), 1.0, &[]);
    params.add_modulated(7, shape, 0.2, suhina_model::DeviceId(1));
    params.plan(None, 50, 64);
    params.set(7, 0.8);
    params.plan(None, 50, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 7, value: 0.8 }]);
    let mut restored = SlotParams::new(&device(&[("7", 0.2)], &[]), 1.0, &[]);
    restored.add_modulated(7, shape, 0.2, suhina_model::DeviceId(1));
    params.adopt(&mut restored);
    params.plan(None, 50, 64);
    assert_eq!(
        params.block(),
        [ParamEvent { frame: 0, id: 7, value: 0.2 }],
        "the restored project base wins over the old lane-less edit"
    );
}

/// A stopped preview set while delayed historical playing spans are still draining survives
/// until stopped input reaches the target.
#[test]
fn a_stopped_preview_survives_a_delayed_playing_tail() {
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    let lane: &[(f64, f64)] = &[(0.0, 0.4), (100.0, 0.4)];
    let mut params = SlotParams::new(&device(&[("7", 0.2)], &[("7", lane)]), 1.0, &[]);
    params.add_modulated(7, shape, 0.2, suhina_model::DeviceId(1));
    let mut songs = crate::plugin::SongHistory::new(48_000);
    songs.record(crate::SongPosition { playing: true, position: 0, tempo: 120.0, beat: 0.0, ..Default::default() }, 32);
    songs.record(
        crate::SongPosition { playing: false, position: 32, tempo: 120.0, beat: 0.0, ..Default::default() },
        32,
    );
    params.set(7, 0.7);
    params.plan_delayed(&songs, 16, 64);
    let stopped = params.block().iter().find(|event| event.id == 7 && event.frame == 16).copied();
    assert_eq!(
        stopped,
        Some(ParamEvent { frame: 16, id: 7, value: 0.7 }),
        "the stopped input uses the preview: {:?}",
        params.block()
    );
}

/// A stopped automation-point drag preview on a mapped parameter replaces the committed lane
/// base until the playhead moves or playback starts, so the plug-in follows the drag.
#[test]
fn a_stopped_preview_overrides_a_mapped_parameters_committed_lane() {
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    let lane: &[(f64, f64)] = &[(0.0, 0.5), (100.0, 0.5)];
    let mut params = SlotParams::new(&device(&[("7", 0.5)], &[("7", lane)]), 1.0, &[]);
    params.add_modulated(7, shape, 0.5, suhina_model::DeviceId(1));
    params.plan(None, 50, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 7, value: 0.5 }], "the lane at parked 50");
    params.set(7, 0.9);
    params.plan(None, 50, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 7, value: 0.9 }], "the drag preview replaced the lane");
    params.plan(None, 50, 64);
    assert!(params.block().is_empty(), "the preview holds while the drag rests");
    params.plan(None, 80, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 7, value: 0.5 }], "moving the playhead returns to the lane");
    params.set(7, 0.9);
    params.plan(Some(80), 80, 64);
    params.plan(None, 80, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 7, value: 0.5 }], "playback clears the stopped preview");
}

/// A stopped span whose required start or boundary event does not fit in the block keeps the
/// stopped state due, so the next block tries again instead of marking it sent.
#[test]
fn a_failed_required_stopped_push_keeps_the_parked_state_due() {
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    let lane: &[(f64, f64)] = &[(0.0, 0.0), (2.0, 1.0)];
    let mut params = SlotParams::new(&device(&[("7", 0.5)], &[("8", lane)]), 100.0, &[]);
    params.add_modulated(7, shape, 0.5, suhina_model::DeviceId(1));
    params.plan(None, 50, 64);
    assert_eq!(params.parked, Parked::Sent(50));
    params.block = Vec::with_capacity(1);
    params.plan(None, 150, 64);
    assert_eq!(params.parked, Parked::Due, "a failed required push leaves the stopped state due");
    params.block = Vec::with_capacity(MAX_BLOCK_PARAMS);
    params.plan(None, 150, 64);
    let ids: Vec<u32> = params.block().iter().map(|event| event.id).collect();
    assert!(ids.contains(&8) && ids.contains(&7), "the retry emits the lane and modulated starts: {ids:?}");
}
