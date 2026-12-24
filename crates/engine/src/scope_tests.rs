// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn a_ring_keeps_chronological_history_and_wraps() {
    let scope = ScopeMonitor::new();
    let track = TrackId(3);
    scope.watch(2, track, 7);
    assert!(scope.push(track, 7, &[0.1, 0.2, 0.3]));
    let (samples, count) = scope.samples(track, 7).expect("samples");
    assert_eq!(count, 3);
    assert_eq!(&samples[..3], &[0.1, 0.2, 0.3]);
    // A change of owner resets the ring and rejects stale appends.
    let generation = scope.watch(2, track, 7);
    let mut many = vec![0.0f32; RING + 5];
    for (i, value) in many.iter_mut().enumerate() {
        *value = i as f32;
    }
    scope.append(2, generation, &many);
    let (samples, count) = scope.samples(track, 7).expect("wrapped samples");
    assert_eq!(count, RING);
    assert_eq!(samples[0], 5.0);
    assert_eq!(samples[RING - 1], (RING + 4) as f32);
    // A new sample shifts the whole history left by one slot.
    let before = samples;
    scope.append(2, generation, &[999.0]);
    let (after, _) = scope.samples(track, 7).expect("shifted history");
    assert_eq!(&after[..RING - 1], &before[1..RING], "older samples scroll left");
    assert_eq!(after[RING - 1], 999.0, "the newest sample enters at the right");
    // A new owner resets and an append under the old generation is ignored.
    let old = generation;
    let new = scope.watch(2, track, 8);
    assert_ne!(old, new);
    scope.append(2, old, &[9.0]);
    assert!(scope.samples(track, 8).is_none(), "stale owner append is ignored");
    assert!(scope.samples(track, 7).is_none(), "old owner is gone");
    assert_eq!(scope.appended(track, 8), Some(0));
    scope.clear();
    assert!(scope.samples(track, 8).is_none());
}
