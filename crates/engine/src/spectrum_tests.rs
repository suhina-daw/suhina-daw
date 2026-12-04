// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The input ring fills only while a panel asks for it, beside the output ring of the same
/// row; the external row watches another device apart from the panels' own rows (#1745).
#[test]
fn the_input_ring_and_the_external_row() {
    let spectrum = Spectrum::new();
    let generation = spectrum.watch(2, TrackId(1), 2);
    spectrum.hear_input(2, true);
    assert!(spectrum.watched(TrackId(1))[2].is_some_and(|w| w.input), "the snapshot carries the ask");
    spectrum.append_input(2, generation, &[0.5, 0.5, 0.25, 0.25], 2);
    spectrum.append(2, generation, &[0.1, 0.1, 0.1, 0.1], 2);
    let (input, real) = spectrum.input_samples(TrackId(1), 2).unwrap_or(([0.0; RING], 0));
    assert_eq!(real, 2);
    assert_eq!(&input[RING - 2..], &[0.5, 0.25]);
    let (output, _) = spectrum.samples(TrackId(1), 2).unwrap_or(([0.0; RING], 0));
    assert_eq!(&output[RING - 2..], &[0.1, 0.1], "the output ring is apart");
    // The external row watches a device of another track, beside the panel's own row.
    let external = spectrum.watch(EXTERNAL_ROW, TrackId(5), 2);
    spectrum.append(EXTERNAL_ROW, external, &[0.75, 0.75], 1);
    assert!(spectrum.samples(TrackId(5), 2).is_some(), "the external device's own ring");
    assert!(spectrum.watched(TrackId(5))[EXTERNAL_ROW].is_some());
    assert!(spectrum.samples(TrackId(1), 2).is_some(), "and the panel's row still its own");
    // A new owner of the row starts without the input: its panel asks for it again.
    spectrum.watch(2, TrackId(9), 2);
    assert!(spectrum.watched(TrackId(9))[2].is_some_and(|w| !w.input), "the new owner's snapshot");
}

/// A watched device's live response is stored under its watch and read back by the panel; a
/// stale generation stores nothing, and a new owner of the row reads none (#1746).
#[test]
fn a_live_response_belongs_to_its_watch() {
    let spectrum = Spectrum::new();
    assert!(spectrum.response(TrackId(1), 2).is_none(), "nothing watched");
    let generation = spectrum.watch(2, TrackId(1), 2);
    assert!(spectrum.response(TrackId(1), 2).is_none(), "nothing handed yet");
    spectrum.respond(2, generation, &[-3.0, -6.0]);
    let response = spectrum.response(TrackId(1), 2).unwrap_or_default();
    assert_eq!(response.len(), suhina_device_api::MAX_LIVE_RESPONSE);
    assert_eq!(&response[..2], &[-3.0, -6.0]);
    spectrum.respond(2, generation.wrapping_add(7), &[1.0]);
    assert_eq!(spectrum.response(TrackId(1), 2).map(|r| r[0]), Some(-3.0), "a stale block stores nothing");
    spectrum.watch(2, TrackId(1), 3);
    assert!(spectrum.response(TrackId(1), 3).is_none(), "the row's new owner reads none");
}

#[test]
fn a_watch_scopes_the_ring_to_its_track_and_device() {
    let spectrum = Spectrum::new();
    assert!(spectrum.samples(TrackId(7), 2).is_none(), "nothing watched yet");
    spectrum.watch(0, TrackId(7), 2);
    assert_eq!(spectrum.watched(TrackId(7)), {
        let mut r = [None; ALL_ROWS];
        r[0] = Some(Watched { device: 2, generation: 1, input: false });
        r
    });
    assert_eq!(spectrum.watched(TrackId(8)), [None; ALL_ROWS]);
    assert!(spectrum.samples(TrackId(8), 2).is_none(), "another track reads nothing");
    assert!(spectrum.samples(TrackId(7), 3).is_none(), "another device reads nothing");
    // A second claim of the row takes it over.
    spectrum.watch(0, TrackId(9), 1);
    assert!(spectrum.samples(TrackId(7), 2).is_none(), "the first claim is gone");
    spectrum.watch(3, TrackId(7), 2);
    spectrum.append(3, spectrum.watch(3, TrackId(7), 2), &[0.5, 0.0, 0.5, 0.0], 2);
    let (samples, valid) = spectrum.samples(TrackId(7), 2).unwrap();
    assert_eq!(valid, 2, "one block's frames are there");
    assert_eq!(samples[RING - 1], 0.25, "the last frame's mono mix, half of left plus right");
    assert_eq!(samples[0], 0.0, "the ring's front is silence until it first fills");
}

#[test]
fn the_ring_holds_its_last_ring_frames_across_a_wrap() {
    let spectrum = Spectrum::new();
    let generation = spectrum.watch(1, TrackId(7), 0);
    // Three appends of the whole ring: the last append's samples are the newest, and the
    // block's frames alternate the round's level with silence.
    for round in 0..3 {
        let block: Vec<f32> = (0..RING * 2).map(|i| if i / 2 % 2 == 0 { round as f32 } else { 0.0 }).collect();
        spectrum.append(1, generation, &block, RING);
    }
    let (samples, valid) = spectrum.samples(TrackId(7), 0).unwrap();
    assert_eq!(valid, RING);
    assert_eq!(samples[0], 2.0, "the oldest valid frame is the last append's first, the ring wrapped");
    assert_eq!(samples[RING - 2], 2.0);
    assert_eq!(samples[RING - 1], 0.0, "the block's last frame is a silence frame");
    // The reading is scoped to the watch: the row's other devices read nothing.
    assert!(spectrum.samples(TrackId(7), 1).is_none());
}

#[test]
fn the_count_of_appended_frames_moves_with_every_append() {
    let spectrum = Spectrum::new();
    assert_eq!(spectrum.appended(TrackId(7), 2), None, "nothing watched yet");
    let generation = spectrum.watch(3, TrackId(7), 2);
    assert_eq!(spectrum.appended(TrackId(7), 2), Some(0), "watched, nothing appended yet");
    spectrum.append(3, generation, &[0.5, 0.5, 0.25, 0.25], 2);
    assert_eq!(spectrum.appended(TrackId(7), 2), Some(2), "one block's frames are counted");
    spectrum.append(3, generation, &[0.5, 0.5, 0.25, 0.25], 2);
    assert_eq!(spectrum.appended(TrackId(7), 2), Some(4), "the count moves with every append");
    assert_eq!(spectrum.appended(TrackId(8), 2), None, "another track reads nothing");
}

/// A row claimed by a new owner starts from nothing, even though the previous owner
/// filled it: the new owner's panel must not show the old owner's spectrum, which with
/// the transport stopped no append of its own would ever replace.
#[test]
fn a_row_claimed_by_a_new_owner_starts_from_nothing() {
    let spectrum = Spectrum::new();
    spectrum.append(0, spectrum.watch(0, TrackId(7), 2), &[0.5, 0.5, 0.5, 0.5], 2);
    assert!(spectrum.samples(TrackId(7), 2).is_some(), "the first owner's output is in the ring");
    spectrum.watch(0, TrackId(7), 5);
    assert!(spectrum.samples(TrackId(7), 5).is_none(), "the new owner's ring is empty");
    assert_eq!(spectrum.appended(TrackId(7), 5), Some(0), "the new owner's count starts at zero");
    // The previous owner reads nothing: its claim is gone.
    assert!(spectrum.samples(TrackId(7), 2).is_none());
    // Claiming the same owner again keeps what the ring holds.
    spectrum.append(0, spectrum.watch(0, TrackId(7), 5), &[0.25, 0.25, 0.25, 0.25], 2);
    assert!(spectrum.samples(TrackId(7), 5).is_some());
    spectrum.watch(0, TrackId(7), 5);
    assert!(spectrum.samples(TrackId(7), 5).is_some(), "the same owner's claim changes nothing");
}

/// An append of a watch that has since changed hands never publishes: the block's
/// snapshot is out of date, and a re-check after the mixing puts the count back to zero,
/// so a stale owner's samples never show under the new owner's name.
#[test]
fn an_append_of_a_stale_watch_publishes_nothing() {
    let spectrum = Spectrum::new();
    let generation = spectrum.watch(0, TrackId(7), 2);
    spectrum.append(0, generation, &[0.5, 0.5, 0.5, 0.5], 2);
    // The row changes hands; then a block mixed for the previous owner before the change
    // comes to publish.
    spectrum.watch(0, TrackId(7), 5);
    spectrum.append(0, generation, &[1.0, 1.0, 1.0, 1.0], 2);
    assert!(spectrum.samples(TrackId(7), 5).is_none(), "the stale block did not publish");
    assert_eq!(spectrum.appended(TrackId(7), 5), Some(0));
    // And one taken after the change publishes as the new owner's.
    let new_generation = spectrum.watch(0, TrackId(7), 5);
    spectrum.append(0, new_generation, &[0.25, 0.25, 0.25, 0.25], 2);
    assert!(spectrum.samples(TrackId(7), 5).is_some(), "the new owner's own block is there");
}

#[test]
fn clearing_drops_the_watches_but_keeps_nothing_claimed() {
    let spectrum = Spectrum::new();
    spectrum.watch(2, TrackId(7), 5);
    spectrum.clear();
    assert_eq!(spectrum.watched(TrackId(7)), [None; ALL_ROWS]);
}
