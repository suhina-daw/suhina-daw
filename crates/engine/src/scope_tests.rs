// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_device_api::{DeviceError, DeviceInfo, ProcessContext, Role};

use super::*;

static SCOPE_INFO: DeviceInfo = DeviceInfo::new("test-scope", "Test scope", Role::Effect, &[]);

struct ScopeDevice;

impl Device for ScopeDevice {
    fn info(&self) -> &DeviceInfo {
        &SCOPE_INFO
    }

    fn prepare(&mut self, _sample_rate: f64) -> Result<(), DeviceError> {
        Ok(())
    }

    fn reset(&mut self) {}

    fn set_param(&mut self, _index: usize, _value: f64) {}

    fn param(&self, _index: usize) -> Option<f64> {
        None
    }

    fn process(&mut self, _context: &ProcessContext, _buffer: &mut [f32]) {}

    fn take_scope(&mut self, out: &mut [f32]) -> usize {
        let Some(first) = out.first_mut() else { return 0 };
        *first = 0.5;
        1
    }
}

#[test]
fn a_ring_keeps_chronological_history_and_wraps() {
    let scope = ScopeMonitor::new();
    let track = TrackId(3);
    let (row, _) = scope.watch(track, DeviceId(10), 7);
    assert!(scope.push(track, 7, &[0.1, 0.2, 0.3]));
    let (samples, count) = scope.samples(track, 7).expect("samples");
    assert_eq!(count, 3);
    assert_eq!(&samples[..3], &[0.1, 0.2, 0.3]);
    // The same owner's repeated claim keeps its history and generation.
    let (same_row, generation) = scope.watch(track, DeviceId(10), 7);
    assert_eq!(same_row, row);
    let mut many = vec![0.0f32; RING + 5];
    for (i, value) in many.iter_mut().enumerate() {
        *value = i as f32;
    }
    scope.append(row, generation, &many);
    let (samples, count) = scope.samples(track, 7).expect("wrapped samples");
    assert_eq!(count, RING);
    assert_eq!(samples[0], 5.0);
    assert_eq!(samples[RING - 1], (RING + 4) as f32);
    // A new sample shifts the whole history left by one slot.
    let before = samples;
    scope.append(row, generation, &[999.0]);
    let (after, _) = scope.samples(track, 7).expect("shifted history");
    assert_eq!(&after[..RING - 1], &before[1..RING], "older samples scroll left");
    assert_eq!(after[RING - 1], 999.0, "the newest sample enters at the right");
    // A replacement device at the same path resets the ring, and an append under the old
    // generation is ignored.
    let old = generation;
    let (new_row, new) = scope.watch(track, DeviceId(11), 7);
    assert_eq!(new_row, row);
    assert_ne!(old, new);
    scope.append(new_row, old, &[9.0]);
    assert!(scope.samples(track, 7).is_none(), "stale owner append is ignored");
    assert_eq!(scope.appended(track, 7), Some(0));
    scope.clear();
    assert!(scope.samples(track, 7).is_none());
}

/// Two distinct active devices whose path keys collide modulo `ROWS` get separate rows and keep
/// their own history; views of one device share its row.
#[test]
fn active_scope_devices_get_distinct_rows_even_when_their_keys_collide() {
    let scope = ScopeMonitor::new();
    let track = TrackId(1);
    let (row_a, gen_a) = scope.watch(track, DeviceId(1), 0);
    let (row_b, gen_b) = scope.watch(track, DeviceId(2), ROWS);
    assert_ne!(row_a, row_b);
    scope.append(row_a, gen_a, &[0.25]);
    scope.append(row_b, gen_b, &[0.75]);
    assert_eq!(scope.samples(track, 0).map(|(s, _)| s[0]), Some(0.25));
    assert_eq!(scope.samples(track, ROWS).map(|(s, _)| s[0]), Some(0.75));
    let (shared, shared_gen) = scope.watch(track, DeviceId(1), 0);
    assert_eq!((shared, shared_gen), (row_a, gen_a), "another view of one device shares its row");
    assert_eq!(scope.samples(track, 0).map(|(_, n)| n), Some(1), "sharing keeps history");
}

/// Replacing the device at a path resets its history and rejects the old device's generation,
/// while a parameter-only edit (same device id) preserves the history.
#[test]
fn replacing_a_device_at_a_path_resets_the_scope_row() {
    let scope = ScopeMonitor::new();
    let track = TrackId(1);
    let (row, old_generation) = scope.watch(track, DeviceId(1), 0);
    scope.append(row, old_generation, &[0.1, 0.2]);
    assert_eq!(scope.samples(track, 0).map(|(_, n)| n), Some(2));
    // Same device id, same path: history stays.
    let (same_row, generation) = scope.watch(track, DeviceId(1), 0);
    assert_eq!((same_row, generation), (row, old_generation));
    assert_eq!(scope.samples(track, 0).map(|(_, n)| n), Some(2));
    // A different device id at the same path takes over the row and starts empty.
    let (new_row, new_generation) = scope.watch(track, DeviceId(2), 0);
    assert_eq!(new_row, row);
    assert_ne!(new_generation, old_generation);
    assert!(scope.samples(track, 0).is_none());
    scope.append(row, old_generation, &[9.0]);
    assert!(scope.samples(track, 0).is_none(), "an append under the old device's generation is rejected");
    scope.append(new_row, new_generation, &[0.3]);
    assert_eq!(scope.samples(track, 0).map(|(s, n)| (s[0], n)), Some((0.3, 1)));
}

/// The Main channel's id is `u32::MAX`; unclaimed rows must not masquerade as Main watches or
/// make distinct Main devices overwrite one row.
#[test]
fn main_channel_scope_rows_are_claimed_and_distinct() {
    let scope = ScopeMonitor::new();
    let (row_a, generation_a) = scope.watch(TrackId::MAIN, DeviceId(1), 0);
    let (row_b, generation_b) = scope.watch(TrackId::MAIN, DeviceId(2), 1);
    assert_ne!(row_a, row_b);
    let claimed: Vec<Watched> = scope.watched(TrackId::MAIN).into_iter().flatten().collect();
    assert_eq!(claimed.len(), 2, "unused rows do not read as Main watches: {claimed:?}");
    scope.append(row_a, generation_a, &[0.25]);
    scope.append(row_b, generation_b, &[0.75]);
    assert_eq!(scope.samples(TrackId::MAIN, 0).map(|(s, n)| (s[0], n)), Some((0.25, 1)));
    assert_eq!(scope.samples(TrackId::MAIN, 1).map(|(s, n)| (s[0], n)), Some((0.75, 1)));
}

/// An append that meets a ring reset drops its samples without waiting and leaves the ring as the
/// reset owner left it; a subsequent append after the reset starts the new history.
#[test]
fn an_append_during_a_ring_reset_is_dropped_without_blocking() {
    let scope = ScopeMonitor::new();
    let track = TrackId(3);
    let (row, generation) = scope.watch(track, DeviceId(10), 0);
    scope.append(row, generation, &[0.25]);
    let ring = &scope.rings[row % ROWS];
    assert!(ring.try_lock());
    scope.append(row, generation, &[0.75]);
    ring.unlock();
    let (samples, count) = scope.samples(track, 0).expect("samples after contention");
    assert_eq!((&samples[..count], count), (&[0.25][..], 1), "the contended append dropped its samples");
    scope.append(row, generation, &[0.5]);
    let (samples, count) = scope.samples(track, 0).expect("samples after reset");
    assert_eq!((&samples[..count], count), (&[0.25, 0.5][..], 2));
}

/// A watch reset on another thread waits for an in-flight ring write to be released, then resets
/// the row for its new owner and rejects appends under the old generation.
#[test]
fn a_concurrent_watch_reset_waits_for_the_ring_writer() {
    let scope = std::sync::Arc::new(ScopeMonitor::new());
    let track = TrackId(3);
    let (row, old_generation) = scope.watch(track, DeviceId(1), 0);
    scope.append(row, old_generation, &[0.25, 0.5]);
    let ring = &scope.rings[row % ROWS];
    assert!(ring.try_lock());
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|threads| {
        let worker_scope = std::sync::Arc::clone(&scope);
        let worker_barrier = &barrier;
        let reset = threads.spawn(move || {
            worker_barrier.wait();
            worker_scope.watch(track, DeviceId(2), 0)
        });
        barrier.wait();
        ring.unlock();
        let (new_row, new_generation) = reset.join().expect("the reset thread finishes");
        assert_eq!(new_row, row);
        assert_ne!(new_generation, old_generation);
        scope.append(row, old_generation, &[9.0]);
        assert!(scope.samples(track, 0).is_none(), "an append under the old owner is rejected");
        scope.append(new_row, new_generation, &[0.75]);
        let (samples, count) = scope.samples(track, 0).expect("new owner samples");
        assert_eq!((&samples[..count], count), (&[0.75][..], 1));
    });
}

/// Hidden panels' rows are released after a couple of frames, and a new owner reuses one.
#[test]
fn expired_rows_are_released_and_watch_at_reuses_them() {
    let scope = ScopeMonitor::new();
    let track = TrackId(3);
    let (row, generation) = scope.watch_at(track, DeviceId(1), 0, 10);
    assert!(scope.push(track, 0, &[0.25]));
    // Two frames later (UI frame 12 calls expire(11)) the row is released, not one frame late.
    scope.expire(10);
    assert!(scope.push(track, 0, &[0.25]), "the first frame without a watch keeps the row");
    scope.expire(11);
    assert!(!scope.push(track, 0, &[0.5]), "the expired row no longer watches the device");
    let (new_row, new_generation) = scope.watch_at(track, DeviceId(2), 0, 12);
    assert_eq!(new_row, row);
    assert_ne!(new_generation, generation);
    assert!(scope.samples(track, 0).is_none(), "the replacement owner starts empty");
}

/// Fallback eviction takes the least recently watched row, keeping an active panel's history.
#[test]
fn fallback_eviction_takes_the_least_recently_watched_row() {
    let scope = ScopeMonitor::new();
    let track = TrackId(3);
    let mut rows = [0usize; ROWS];
    for (index, row) in rows.iter_mut().enumerate() {
        *row = scope.watch_at(track, DeviceId(1 + index as u32), index, 1).0;
    }
    assert!(scope.push(track, 0, &[0.25]));
    scope.watch_at(track, DeviceId(1), 0, 2);
    let (new_row, _) = scope.watch_at(track, DeviceId(99), 99, 2);
    assert_eq!(new_row, rows[1], "the least recently watched row gives way");
    assert_ne!(new_row, rows[0], "the active panel row keeps its history");
    assert_eq!(scope.samples(track, 0).map(|(samples, count)| (samples[0], count)), Some((0.25, 1)));
}

/// A chain built before ids were assigned reports `DeviceId::NONE`; it still appends into the
/// row the UI watched with the assigned id at that path.
#[test]
fn a_missing_running_device_id_matches_the_watched_path() {
    let scope = ScopeMonitor::new();
    let track = TrackId(1);
    scope.watch(track, DeviceId(7), 3);
    let capture = Capture::new(&scope, track);
    let mut device = ScopeDevice;
    capture.take(3, DeviceId::NONE, &mut device);
    assert_eq!(scope.samples(track, 3).map(|(samples, n)| (samples[0], n)), Some((0.5, 1)));
}
