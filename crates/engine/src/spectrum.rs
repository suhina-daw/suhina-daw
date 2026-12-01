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
/// Where the keys of devices inside groups start ([`device_key`]): the top level's indices stay
/// under it.
const NESTED_KEY: usize = 1 << 31;

/// The key a watch names a device of a chain by: a device on the chain's top level by its index;
/// one inside a group by its path (the group's index, the branch, the index there, and so on
/// down), hashed into the keys from [`NESTED_KEY`] up, so the two never meet. The UI's panel and
/// the engine's groups work it out from the same path.
pub fn device_key(path: &[usize]) -> usize {
    match path {
        [index] => (*index).min(NESTED_KEY - 1),
        _ => {
            // FNV-1a over the path's numbers.
            let mut hash: u32 = 0x811c_9dc5;
            for &step in path {
                for byte in u64::try_from(step).unwrap_or(u64::MAX).to_le_bytes() {
                    hash ^= u32::from(byte);
                    hash = hash.wrapping_mul(0x0100_0193);
                }
            }
            NESTED_KEY | (usize::try_from(hash).unwrap_or(0) & (NESTED_KEY - 1))
        }
    }
}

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
#[path = "spectrum_tests.rs"]
mod tests;
