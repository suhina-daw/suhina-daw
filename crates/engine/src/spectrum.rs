// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The device-spectrum rings the EQ panel's analyser reads (docs/spec/eq.md › The panel › The
//! analyser), carried by the meter monitor ([`crate::meters::MeterMonitor`]). The audio
//! thread's chain pass mixes a watched device's output block to mono and appends it to a ring
//! of atomics; the UI reads the ring and does the window, the transform and the bands itself,
//! so the audio thread's whole cost is the mixdown and the stores, and only while a panel
//! watches. Nothing here allocates, locks or waits.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use suhina_model::TrackId;

/// How many devices can be watched at once: a panel claims the row `device index mod ROWS`.
pub const ROWS: usize = 16;
/// The row a panel claims for another device's output it draws beside its own (the EQ's external
/// spectrum), apart from the rows panels claim for their own devices.
pub const EXTERNAL_ROW: usize = ROWS;
/// Every row: the panels' own and the external one.
pub(crate) const ALL_ROWS: usize = ROWS + 1;
/// One row's live response: the watched device's newest ([`suhina_device_api::Device::live_response`]),
/// as `f32` bits, and the watch generation it was written under (0 for none).
#[derive(Debug)]
struct Response {
    generation: AtomicU32,
    values: Box<[AtomicU32]>,
}

/// The ring's length in frames, mono: about 170 ms at 48 kHz, so the panel's transform resolves
/// the low end (a bin is about 5.9 Hz at 48 kHz).
pub const RING: usize = 8192;
/// The track id of a watch row nobody claims.
const NO_WATCH: u32 = u32::MAX;

/// Which device of which track a row watches, as atomics the UI writes and the audio thread
/// reads. The generation counts the row's changes of owner: an append may publish only while
/// its block's watch is still the current one.
#[derive(Debug)]
struct Watch {
    track: AtomicU32,
    device: AtomicU32,
    generation: AtomicU32,
    /// Whether the device's input is appended too (the EQ's input spectrum), to its row's input
    /// ring: only while a panel shows it, so the audio thread mixes it down only then.
    input: AtomicBool,
}

/// One row's watch, as the audio thread's snapshot for a block: the device index it watches
/// and the watch's generation its appends must still be current to publish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Watched {
    pub device: usize,
    pub generation: u32,
    /// Whether the device's input is wanted too ([`Spectrum::hear_input`]).
    pub input: bool,
}

/// One row's ring: the mono samples of the watched device's output, as `f32` bits, and the
/// count of frames ever appended (the write cursor). The audio thread writes; the UI reads.
#[derive(Debug)]
struct Ring {
    written: AtomicUsize,
    samples: Box<[AtomicU32]>,
}

/// The watched devices' output rings. Allocated once with the meter monitor, off the audio
/// thread; after that every access is an atomic load or store.
#[derive(Debug)]
pub struct Spectrum {
    watches: Box<[Watch]>,
    rings: Box<[Ring]>,
    /// The watched devices' input, row by row, while a panel asks for it.
    inputs: Box<[Ring]>,
    /// The watched devices' live responses, one for each of the panels' rows.
    responses: Box<[Response]>,
    /// The rate the rings are filled at, as the engine's renderer was built with; 0 before it
    /// is set.
    rate: AtomicU32,
}

impl Spectrum {
    /// The rings and watches, empty and unclaimed: one per row.
    pub(crate) fn new() -> Self {
        let watch = || Watch {
            track: AtomicU32::new(NO_WATCH),
            device: AtomicU32::new(0),
            generation: AtomicU32::new(0),
            input: AtomicBool::new(false),
        };
        let ring = || Ring {
            written: AtomicUsize::new(0),
            samples: std::iter::repeat_with(|| AtomicU32::new(0.0f32.to_bits())).take(RING).collect(),
        };
        Self {
            watches: (0..ALL_ROWS).map(|_| watch()).collect(),
            rings: (0..ALL_ROWS).map(|_| ring()).collect(),
            inputs: (0..ALL_ROWS).map(|_| ring()).collect(),
            responses: (0..ROWS)
                .map(|_| Response {
                    generation: AtomicU32::new(0),
                    values: std::iter::repeat_with(|| AtomicU32::new(0.0f32.to_bits()))
                        .take(suhina_device_api::MAX_LIVE_RESPONSE)
                        .collect(),
                })
                .collect(),
            rate: AtomicU32::new(0),
        }
    }

    /// The engine's renderer calls this once, at its construction, so the UI can place the
    /// bands on the frequency axis.
    pub(crate) fn set_rate(&self, sample_rate: u32) {
        self.rate.store(sample_rate, Ordering::Relaxed);
    }

    /// The rate the rings are filled at, or the engine's default before it is set.
    pub fn sample_rate(&self) -> f64 {
        match self.rate.load(Ordering::Relaxed) {
            0 => 48_000.0,
            rate => f64::from(rate),
        }
    }

    /// The UI claims `row` for the device at `device` of `track` while its panel is drawn; a
    /// claim of a new owner overwrites the row's old one, and the same owner's claim again
    /// changes nothing. Returns the row's watch generation, which appends published against
    /// must still be current.
    ///
    /// When the owner changes, the row's ring starts from nothing: the last owner's samples
    /// are not the new owner's, and with the transport stopped no append of the new owner's
    /// would ever replace them. The identity is stored before the reset, so an append of the
    /// previous owner in flight either sees its generation gone at once or is wiped by the
    /// reset's store — whichever lands last, no stale count survives under the new owner
    /// (the audio thread's append re-checks and puts the count back to zero).
    pub fn watch(&self, row: usize, track: TrackId, device: usize) -> u32 {
        let Ok(device) = u32::try_from(device) else { return 0 };
        let Some(watch) = self.watches.get(row % ALL_ROWS) else { return 0 };
        if watch.track.load(Ordering::Relaxed) == track.0 && watch.device.load(Ordering::Relaxed) == device {
            return watch.generation.load(Ordering::Relaxed);
        }
        watch.track.store(track.0, Ordering::Relaxed);
        watch.device.store(device, Ordering::Relaxed);
        // A new owner starts without the input: its panel asks for it again if it shows it.
        watch.input.store(false, Ordering::Relaxed);
        let generation = watch.generation.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        for rings in [&self.rings, &self.inputs] {
            if let Some(ring) = rings.get(row % ALL_ROWS) {
                ring.written.store(0, Ordering::Release);
            }
        }
        generation
    }

    /// The UI asks for `row`'s device's input too, or no longer: while it is on, the audio thread
    /// appends the device's input block to the row's input ring before the device runs.
    pub fn hear_input(&self, row: usize, on: bool) {
        if let Some(watch) = self.watches.get(row % ALL_ROWS) {
            watch.input.store(on, Ordering::Relaxed);
        }
    }

    /// The rows that watch devices of `track`'s chain, as the audio thread's snapshot for one
    /// block: row `i` holds the device it watches and the watch's generation. A row that
    /// watches another track reads as `None`.
    pub(crate) fn watched(&self, track: TrackId) -> [Option<Watched>; ALL_ROWS] {
        let mut rows = [None; ALL_ROWS];
        for (row, watch) in rows.iter_mut().zip(self.watches.iter()) {
            if watch.track.load(Ordering::Relaxed) == track.0 {
                *row = usize::try_from(watch.device.load(Ordering::Relaxed)).ok().map(|device| Watched {
                    device,
                    generation: watch.generation.load(Ordering::Relaxed),
                    input: watch.input.load(Ordering::Relaxed),
                });
            }
        }
        rows
    }

    /// The audio thread: `block` (interleaved stereo), the watched device's output this
    /// block, mixes to mono and appends to `row`'s ring, publishing under `generation` — the
    /// watch snapshot's. Never allocates.
    ///
    /// The append goes out only while the row's watch is still the one the block started
    /// with: a row claimed by another owner since is skipped, and one claimed mid-append has
    /// its count put back to zero, so the new owner's ring never holds the previous owner's
    /// samples under its own name.
    pub(crate) fn append(&self, row: usize, generation: u32, block: &[f32], frames: usize) {
        self.append_to(&self.rings, row, generation, block, frames);
    }

    /// The audio thread stores `values`, the watched device's live response, for `row`, under the
    /// watch `generation` its block's snapshot took (a stale one stores nothing). Never allocates.
    pub(crate) fn respond(&self, row: usize, generation: u32, values: &[f32]) {
        let Some(response) = self.responses.get(row) else { return };
        let Some(watch) = self.watches.get(row) else { return };
        if watch.generation.load(Ordering::Relaxed) != generation {
            return;
        }
        for (cell, value) in response.values.iter().zip(values) {
            cell.store(value.to_bits(), Ordering::Relaxed);
        }
        response.generation.store(generation, Ordering::Release);
    }

    /// The UI reads a watched device's newest live response, or `None` while nothing watches
    /// `(track, device)` on a panel's row or the device has handed none under the current watch.
    pub fn response(&self, track: TrackId, device: usize) -> Option<Vec<f32>> {
        let device = u32::try_from(device).ok()?;
        let row = self.row_of(track, device)?;
        let response = self.responses.get(row)?;
        let watch = self.watches.get(row)?;
        let generation = response.generation.load(Ordering::Acquire);
        if generation == 0 || generation != watch.generation.load(Ordering::Relaxed) {
            return None;
        }
        Some(response.values.iter().map(|cell| f32::from_bits(cell.load(Ordering::Relaxed))).collect())
    }

    /// [`Self::append`] for the device's input, to `row`'s input ring. Never allocates.
    pub(crate) fn append_input(&self, row: usize, generation: u32, block: &[f32], frames: usize) {
        self.append_to(&self.inputs, row, generation, block, frames);
    }

    /// Appends `block`, mixed to mono, to `row`'s ring among `rings`, as [`Self::append`] says.
    fn append_to(&self, rings: &[Ring], row: usize, generation: u32, block: &[f32], frames: usize) {
        let Some(ring) = rings.get(row % ALL_ROWS) else { return };
        let Some(watch) = self.watches.get(row % ALL_ROWS) else { return };
        if watch.generation.load(Ordering::Relaxed) != generation {
            return;
        }
        let cursor = ring.written.load(Ordering::Relaxed);
        for (index, frame) in block.as_chunks::<2>().0.iter().take(frames).enumerate() {
            let left = frame.first().copied().unwrap_or(0.0);
            let right = frame.get(1).copied().unwrap_or(0.0);
            let mono = (left + right) * 0.5;
            let mono = if mono.is_finite() { mono } else { 0.0 };
            if let Some(cell) = ring.samples.get((cursor + index) % RING) {
                cell.store(mono.to_bits(), Ordering::Relaxed);
            }
        }
        ring.written.store(cursor + frames, Ordering::Release);
        // The watch may have changed hands while the block was mixed in: the reset in
        // `watch` carries the new owner's nothing, and this store would bring the previous
        // owner's count back under the new owner's name.
        if watch.generation.load(Ordering::Relaxed) != generation {
            ring.written.store(0, Ordering::Release);
        }
    }

    /// The row that watches `(track, device)`, if any.
    fn row_of(&self, track: TrackId, device: u32) -> Option<usize> {
        self.watches.iter().position(|watch| {
            watch.track.load(Ordering::Relaxed) == track.0 && watch.device.load(Ordering::Relaxed) == device
        })
    }

    /// How many frames the ring of the device a row watches has ever been appended: a count
    /// that moves only while the engine renders the device, so a panel drawing its spectrum
    /// asks for the next frame while it moves and holds its last line when it stops. `None`
    /// while nothing watches `(track, device)` (docs/spec/eq.md › The panel › The analyser).
    pub fn appended(&self, track: TrackId, device: usize) -> Option<usize> {
        let device = u32::try_from(device).ok()?;
        Some(self.rings.get(self.row_of(track, device)?)?.written.load(Ordering::Acquire))
    }

    /// The UI reads a watched device's ring: the last `RING` mono samples, oldest first, and
    /// how many of them are real (the rest are silence, before the ring first filled), or
    /// `None` while nothing watches `(track, device)` or nothing was appended yet.
    pub fn samples(&self, track: TrackId, device: usize) -> Option<([f32; RING], usize)> {
        let device = u32::try_from(device).ok()?;
        Self::read(self.rings.get(self.row_of(track, device)?)?)
    }

    /// [`Self::samples`] of the device's input, while a panel asks for it ([`Self::hear_input`]).
    pub fn input_samples(&self, track: TrackId, device: usize) -> Option<([f32; RING], usize)> {
        let device = u32::try_from(device).ok()?;
        Self::read(self.inputs.get(self.row_of(track, device)?)?)
    }

    /// A ring's last `RING` samples, oldest first, and how many are real.
    fn read(ring: &Ring) -> Option<([f32; RING], usize)> {
        let count = ring.written.load(Ordering::Acquire);
        let written = count.min(RING);
        if written == 0 {
            return None;
        }
        let oldest = count - written;
        let mut out = [0.0; RING];
        for (index, cell) in out.iter_mut().enumerate().skip(RING - written) {
            let at = (oldest + index - (RING - written)) % RING;
            *cell = ring.samples.get(at).map(|c| f32::from_bits(c.load(Ordering::Relaxed))).unwrap_or(0.0);
        }
        Some((out, written))
    }

    /// Drops every watch, as a graph swap does: the rows start from nobody watching.
    pub(crate) fn clear(&self) {
        for watch in self.watches.iter() {
            watch.track.store(NO_WATCH, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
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
}
