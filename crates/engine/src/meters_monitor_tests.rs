// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Monitor tests: meter rows, readouts, modulation feedback history and their ownership per
//! track and device, including tracks past the metered cap.

use super::*;

fn publish_at(row: &Row, index: usize, path: &[usize], positions: [Option<f32>; 32]) {
    let sequence = row.sample_positions.begin_write();
    row.sample_positions.slots[index].publish(path_key(path), positions);
    row.sample_positions.end_write(sequence);
}

#[test]
fn voice_positions_remain_independent_and_inactive_slots_are_absent() {
    let mut writer = MeterWriter::new(48000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    let mut positions = [None; 32];
    positions[0] = Some(0.25);
    positions[3] = Some(0.75);
    publish_at(row, 0, &[2], positions);
    let read = writer.monitor.sample_positions(TrackId(7), 2);
    assert_eq!(read[0], Some(0.25));
    assert_eq!(read[3], Some(0.75));
    assert_eq!(read.into_iter().flatten().count(), 2);
    assert_eq!(writer.monitor.sample_positions(TrackId(7), 1), [None; 32]);
    row.sample_positions.clear();
    assert_eq!(writer.monitor.sample_positions(TrackId(7), 2), [None; 32]);
}

#[test]
fn read_head_is_scoped_to_track_and_device_and_cleared_on_graph_swap() {
    let mut writer = MeterWriter::new(48000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    let mut positions = [None; 32];
    positions[0] = Some(0.25);
    publish_at(row, 0, &[2], positions);
    assert_eq!(writer.monitor.sample_position(TrackId(7), 2), Some(0.25));
    assert_eq!(writer.monitor.sample_position(TrackId(7), 1), None);
    assert_eq!(writer.monitor.sample_position(TrackId(8), 2), None);
    writer.assign(&[TrackId(7)]);
    assert_eq!(writer.monitor.sample_position(TrackId(7), 2), None);
}

#[test]
fn nested_sample_read_heads_are_scoped_to_their_device_paths() {
    let mut writer = MeterWriter::new(48000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    let mut first = [None; 32];
    first[0] = Some(0.2);
    let mut second = [None; 32];
    second[0] = Some(0.8);
    let (first_path, second_path) = ([0, 36, 0], [0, 38, 0]);
    publish_at(row, 0, &first_path, first);
    publish_at(row, 1, &second_path, second);
    assert_eq!(writer.monitor.sample_position_at(TrackId(7), &first_path), Some(0.2));
    assert_eq!(writer.monitor.sample_position_at(TrackId(7), &second_path), Some(0.8));
    assert_eq!(writer.monitor.sample_position_at(TrackId(7), &[0, 37, 0]), None);
    assert_eq!(writer.monitor.sample_positions_at(TrackId(7), &[0, 37, 0]), [None; 32]);
}

/// The path key and voice positions are read as one validated snapshot: a reader never gets the
/// voices of a path that reused another path's slot, and a bounded read during a write reports
/// Busy instead of the previous or partial entry.
#[test]
fn sample_read_heads_are_read_as_one_validated_snapshot() {
    let mut writer = MeterWriter::new(48000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    let mut a = [None; 32];
    a[0] = Some(0.25);
    a[1] = Some(0.5);
    let mut b = [None; 32];
    b[0] = Some(0.9);
    let (a_path, b_path) = ([0, 36, 0], [0, 38, 0]);
    publish_at(row, 0, &a_path, a);
    assert_eq!(writer.monitor.sample_positions_state_at(TrackId(7), &a_path), SamplePositions::Positions(a));

    // While a publication is in progress, even a slot reused from path A to path B yields Busy for
    // A and never pairs A's key with B's voices.
    let sequence = row.sample_positions.begin_write();
    row.sample_positions.slots[0].clear();
    row.sample_positions.slots[0].publish(path_key(&b_path), b);
    assert_eq!(writer.monitor.sample_positions_state_at(TrackId(7), &a_path), SamplePositions::Busy);
    assert_eq!(writer.monitor.sample_positions_at(TrackId(7), &a_path), [None; 32]);
    row.sample_positions.end_write(sequence);
    assert_eq!(writer.monitor.sample_positions_state_at(TrackId(7), &a_path), SamplePositions::Absent);
    assert_eq!(writer.monitor.sample_positions_state_at(TrackId(7), &b_path), SamplePositions::Positions(b));

    // Clearing and republishing the whole table is one atomic change to a reader.
    let sequence = row.sample_positions.begin_write();
    for slot in &row.sample_positions.slots {
        slot.clear();
    }
    row.sample_positions.slots[0].publish(path_key(&a_path), a);
    row.sample_positions.end_write(sequence);
    assert_eq!(writer.monitor.sample_positions_state_at(TrackId(7), &b_path), SamplePositions::Absent);
    assert_eq!(writer.monitor.sample_positions_state_at(TrackId(7), &a_path), SamplePositions::Positions(a));
}

#[test]
fn modulation_values_belong_to_their_parameter_and_clear_on_graph_swap() {
    let mut writer = MeterWriter::new(48000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    let key = modulation_key(DeviceId(4), 2).unwrap();
    row.modulations.entries[0].value.store(1.5f32.to_bits(), Ordering::Relaxed);
    row.modulations.entries[0].key.store(key, Ordering::Release);
    row.modulations.published.store(1, Ordering::Release);
    row.modulations.settling.store(false, Ordering::Relaxed);
    assert_eq!(writer.monitor.modulation_value(TrackId(7), DeviceId(4), 2), Some(1.5));
    assert_eq!(writer.monitor.modulation_value(TrackId(7), DeviceId(4), 3), None);
    assert_eq!(writer.monitor.modulation_value(TrackId(8), DeviceId(4), 2), None);
    writer.assign(&[TrackId(7)]);
    assert_eq!(writer.monitor.modulation_value(TrackId(7), DeviceId(4), 2), None);
    assert_eq!(
        writer.monitor.modulation_feedback_state(TrackId(7), DeviceId(4), 2),
        ModulationFeedback::Busy,
        "a swap reports busy until the new graph publishes"
    );
    // The main channel has its own table.
    let main_key = modulation_key(DeviceId(9), 1).unwrap();
    writer.monitor.main_modulations.entries[0].value.store(0.25f32.to_bits(), Ordering::Relaxed);
    writer.monitor.main_modulations.entries[0].key.store(main_key, Ordering::Release);
    writer.monitor.main_modulations.published.store(1, Ordering::Release);
    writer.monitor.main_modulations.settling.store(false, Ordering::Relaxed);
    assert_eq!(writer.monitor.modulation_value(TrackId::MAIN, DeviceId(9), 1), Some(0.25));
    writer.assign(&[TrackId(7)]);
    assert_eq!(writer.monitor.modulation_value(TrackId::MAIN, DeviceId(9), 1), None);
    assert_eq!(writer.monitor.modulation_feedback_state(TrackId::MAIN, DeviceId(9), 1), ModulationFeedback::Busy);
}

#[test]
fn modulation_keys_keep_full_plugin_parameter_ids_and_busy_reads_are_reported() {
    assert_ne!(
        modulation_key(DeviceId(4), 7),
        modulation_key(DeviceId(4), (1usize << 31) | 7),
        "a high-bit parameter id is distinct from the low id"
    );
    let mut writer = MeterWriter::new(48000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    let key = modulation_key(DeviceId(4), (1usize << 31) | 7).unwrap();
    row.modulations.entries[0].value.store(1.5f32.to_bits(), Ordering::Relaxed);
    row.modulations.entries[0].key.store(key, Ordering::Relaxed);
    row.modulations.published.store(1, Ordering::Relaxed);
    row.modulations.settling.store(false, Ordering::Relaxed);
    assert_eq!(
        writer.monitor.modulation_feedback_state(TrackId(7), DeviceId(4), (1usize << 31) | 7),
        ModulationFeedback::Value { value: 1.5, delta: 0.0, clamped: 0 }
    );
    assert_eq!(writer.monitor.modulation_feedback_state(TrackId(7), DeviceId(4), 7), ModulationFeedback::Absent);
    // An odd sequence (a publish in progress) is reported as Busy, not as an absent entry.
    row.modulations.sequence.store(1, Ordering::Relaxed);
    assert_eq!(
        writer.monitor.modulation_feedback_state(TrackId(7), DeviceId(4), (1usize << 31) | 7),
        ModulationFeedback::Busy
    );
    row.modulations.sequence.store(0, Ordering::Relaxed);
}

#[test]
fn recent_modulation_values_keep_a_few_published_before_the_current() {
    let mut writer = MeterWriter::new(48000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    let key = modulation_key(DeviceId(4), 2).unwrap();
    for value in [0.25f32, 0.5, 0.75] {
        let sequence = row.modulations.begin_write();
        row.modulations.entries[0].publish(key, value, 0.1, 1, f64::from(value), 0);
        row.modulations.published.store(1, Ordering::Relaxed);
        row.modulations.end_write(sequence);
    }
    row.modulations.settling.store(false, Ordering::Relaxed);
    let (values, count) = writer.monitor.modulation_recent_values(TrackId(7), DeviceId(4), 2).expect("recent values");
    assert_eq!(values[0], 0.75, "the current effective value comes first");
    assert!(count >= 3 && values[..count].contains(&0.5) && values[..count].contains(&0.25));
    assert_eq!(writer.monitor.modulation_recent_values(TrackId(7), DeviceId(4), 3), None);
    assert_eq!(writer.monitor.modulation_recent_state(TrackId(7), DeviceId(4), 3), ModulationRecent::Absent);
    row.modulations.settling.store(true, Ordering::Relaxed);
    assert_eq!(writer.monitor.modulation_recent_state(TrackId(7), DeviceId(4), 2), ModulationRecent::Busy);
}

#[test]
fn recent_modulation_history_keeps_only_sent_values_not_display_feedback() {
    let mut writer = MeterWriter::new(48000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    let key = modulation_key(DeviceId(4), 2).unwrap();
    row.modulations.settling.store(false, Ordering::Relaxed);
    let publish = |display: f32, sent: f64| {
        let sequence = row.modulations.begin_write();
        row.modulations.entries[0].publish(key, display, 0.0, 0, sent, 0);
        row.modulations.published.store(1, Ordering::Relaxed);
        row.modulations.end_write(sequence);
    };
    publish(0.9, 0.5);
    publish(0.95, 0.5);
    let (values, count) = writer.monitor.modulation_recent_values(TrackId(7), DeviceId(4), 2).expect("recent values");
    assert_eq!(count, 1, "a display-only change adds no sent history: {values:?}");
    assert_eq!(values[0], 0.5);
    publish(0.8, 0.7);
    let (values, count) = writer.monitor.modulation_recent_values(TrackId(7), DeviceId(4), 2).expect("recent values");
    assert_eq!(count, 2);
    assert_eq!(&values[..2], [0.7, 0.5]);
    assert_eq!(
        writer.monitor.modulation_feedback_state(TrackId(7), DeviceId(4), 2),
        ModulationFeedback::Value { value: 0.8, delta: 0.0, clamped: 0 },
        "display feedback is still published separately"
    );
}

#[test]
fn recent_modulation_history_keeps_f64_sent_precision() {
    let mut writer = MeterWriter::new(48000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    let key = modulation_key(DeviceId(4), 7).unwrap();
    row.modulations.settling.store(false, Ordering::Relaxed);
    for sent in [999_999.6f64, 1_234.567_890_123_45] {
        let sequence = row.modulations.begin_write();
        row.modulations.entries[0].publish(key, 0.1, 0.0, 0, sent, 0);
        row.modulations.published.store(1, Ordering::Relaxed);
        row.modulations.end_write(sequence);
    }
    let (values, count) = writer.monitor.modulation_recent_values(TrackId(7), DeviceId(4), 7).expect("recent values");
    assert_eq!(count, 2);
    assert_eq!(values[0], 1_234.567_890_123_45, "the latest sent value stays exact");
    assert_eq!(values[1], 999_999.6, "the history keeps the prior sent value exact");
    assert_ne!(f64::from(values[1] as f32), values[1], "f32 would have lost the precision");
}

#[test]
fn modulation_history_expires_without_waveform_activity() {
    let mut writer = MeterWriter::new(48_000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    let key = modulation_key(DeviceId(4), 2).unwrap();
    row.modulations.settling.store(false, Ordering::Relaxed);
    let publish = |sent: f64, at: u64| {
        let sequence = row.modulations.begin_write();
        row.modulations.entries[0].publish(key, sent as f32, 0.0, 0, sent, at);
        row.modulations.published.store(1, Ordering::Relaxed);
        row.modulations.end_write(sequence);
    };
    publish(0.25, 100);
    publish(0.5, 200);
    let ttl = writer.monitor.modulation_history_frames.load(Ordering::Relaxed);
    assert!(ttl > 0);
    // The same sent value is published every block while the LFO holds or playback is stopped.
    writer.monitor.modulation_clock.store(200 + ttl, Ordering::Relaxed);
    let (values, count) = writer.monitor.modulation_recent_values(TrackId(7), DeviceId(4), 2).expect("recent values");
    assert_eq!(&values[..count], [0.5, 0.25], "within the history window the old value still matches");
    writer.monitor.modulation_clock.store(200 + ttl + 1, Ordering::Relaxed);
    let (values, count) = writer.monitor.modulation_recent_values(TrackId(7), DeviceId(4), 2).expect("current value");
    assert_eq!(&values[..count], [0.5], "after the bounded window only the current sent value remains");
}

#[test]
fn modulation_tables_cover_tracks_past_the_meter_cap() {
    let mut writer = MeterWriter::new(48000);
    let tracks: Vec<TrackId> = (1..=MAX_METERED_TRACKS as u32).map(TrackId).collect();
    let modulation_tracks: Vec<TrackId> = (1..=MAX_MODULATION_TRACKS as u32).map(TrackId).collect();
    writer.assign_with_modulations(&tracks, &modulation_tracks);
    let extra = TrackId((MAX_METERED_TRACKS + 1) as u32);
    assert!(writer.monitor.track(extra).is_none(), "past the meter cap there is no meter row");
    let key = modulation_key(DeviceId(4), 2).unwrap();
    {
        let table = writer.monitor.modulation_table(extra).expect("extra modulation table");
        let sequence = table.begin_write();
        table.entries[0].publish(key, 0.9, 0.1, 0, 0.75, 0);
        table.published.store(1, Ordering::Relaxed);
        table.settling.store(false, Ordering::Relaxed);
        table.end_write(sequence);
    }
    assert_eq!(
        writer.monitor.modulation_feedback_state(extra, DeviceId(4), 2),
        ModulationFeedback::Value { value: 0.9, delta: 0.1, clamped: 0 }
    );
    assert_eq!(
        writer.monitor.modulation_recent_state(extra, DeviceId(4), 2),
        ModulationRecent::Values { values: [0.75, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], count: 1 }
    );
    assert!(
        writer.monitor.modulation_table(TrackId(MAX_MODULATION_TRACKS as u32 + 1)).is_none(),
        "past the modulation table cap is absent"
    );
    // A graph swap clears the extra table and reassigns its track.
    writer.assign_with_modulations(&tracks, &tracks);
    assert!(
        writer.monitor.modulation_table(extra).is_none(),
        "an unmetered track no longer in the project has no table"
    );
    writer.assign_with_modulations(&tracks, &modulation_tracks);
    assert!(writer.monitor.modulation_table(extra).is_some());
}

#[test]
fn readouts_belong_to_their_device_and_clear_on_graph_swap() {
    let mut writer = MeterWriter::new(48000);
    writer.assign(&[TrackId(7)]);
    let row = writer.monitor.row(TrackId(7)).unwrap();
    assert_eq!(writer.monitor.readouts(TrackId(7), &[0]), None);
    row.readouts[0].values[1].store((-4.5f32).to_bits(), Ordering::Relaxed);
    row.readouts[0].device.store(readout_step(READOUT_PATH, 2), Ordering::Release);
    assert_eq!(writer.monitor.readouts(TrackId(7), &[2]).map(|r| r[1]), Some(-4.5));
    assert_eq!(writer.monitor.readouts(TrackId(7), &[1]), None);
    assert_eq!(writer.monitor.readouts(TrackId(7), &[2, 0, 0]), None);
    assert_eq!(writer.monitor.readouts(TrackId(8), &[2]), None);
    writer.assign(&[TrackId(7)]);
    assert_eq!(writer.monitor.readouts(TrackId(7), &[2]), None);
}
