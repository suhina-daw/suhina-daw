// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The LFO scope rings the device panels read (`docs/spec/lfo.md` › The panel): a lock-free,
//! fixed-size history buffer per watched device, carried by the meter monitor. The audio thread
//! appends the LFO device's control-tick output samples; the UI claims a row while a panel is
//! drawn and reads the ring without locking. Nothing here allocates, locks or waits after the
//! monitor is built; past samples never change when a live parameter changes, only the samples
//! appended after it.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use suhina_device_api::{Device, MAX_SCOPE_BATCH};
use suhina_model::TrackId;

/// How many devices can show a scope at once (rows are picked by `device_key % ROWS`).
pub const ROWS: usize = 16;
/// Samples the scrolling history holds: 512 at 120 Hz is about 4.3 seconds.
pub const RING: usize = 512;
/// How often the LFO device samples its output for the scope, in hertz. The highest LFO rate
/// (20 Hz) is below this tick rate's 60 Hz Nyquist frequency, so the stored history does not
/// alias itself; drawing decimates it across a narrower graph without touching DSP math.
pub const SAMPLE_HZ: u32 = 120;
/// The track id of a watch row nobody claims.
const NO_WATCH: u32 = u32::MAX;

#[derive(Debug)]
struct Watch {
    track: AtomicU32,
    device: AtomicU32,
    generation: AtomicU32,
}

#[derive(Debug)]
struct Ring {
    written: AtomicUsize,
    samples: Box<[AtomicU32]>,
}

/// One block's watched rows, taken before its devices run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Watched {
    pub device: usize,
    pub generation: u32,
}

/// The scrolling LFO scope rings. Allocated once with the meter monitor off the audio thread;
/// afterward every access is an atomic load or store.
#[derive(Debug)]
pub struct ScopeMonitor {
    watches: Box<[Watch]>,
    rings: Box<[Ring]>,
}

impl Default for ScopeMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl ScopeMonitor {
    pub(crate) fn new() -> Self {
        let watches = (0..ROWS)
            .map(|_| Watch {
                track: AtomicU32::new(NO_WATCH),
                device: AtomicU32::new(0),
                generation: AtomicU32::new(0),
            })
            .collect();
        let rings = (0..ROWS)
            .map(|_| Ring {
                written: AtomicUsize::new(0),
                samples: (0..RING).map(|_| AtomicU32::new(0.0f32.to_bits())).collect(),
            })
            .collect();
        Self { watches, rings }
    }

    /// The UI claims `row` for the device at `device` (its [`crate::spectrum::device_key`]) of
    /// `track` while its panel is drawn. A new owner resets the ring; the same owner's repeated
    /// claim changes nothing. Returns the watch generation appends publish under.
    pub fn watch(&self, row: usize, track: TrackId, device: usize) -> u32 {
        let Ok(device) = u32::try_from(device) else { return 0 };
        let Some(watch) = self.watches.get(row % ROWS) else { return 0 };
        if watch.track.load(Ordering::Relaxed) == track.0 && watch.device.load(Ordering::Relaxed) == device {
            return watch.generation.load(Ordering::Relaxed);
        }
        watch.track.store(track.0, Ordering::Relaxed);
        watch.device.store(device, Ordering::Relaxed);
        let generation = watch.generation.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        if let Some(ring) = self.rings.get(row % ROWS) {
            ring.written.store(0, Ordering::Release);
        }
        generation
    }

    /// The rows watching devices of `track`, as the audio thread's snapshot for one block.
    pub(crate) fn watched(&self, track: TrackId) -> [Option<Watched>; ROWS] {
        let mut rows = [None; ROWS];
        for (row, watch) in rows.iter_mut().zip(self.watches.iter()) {
            if watch.track.load(Ordering::Relaxed) == track.0 {
                *row = usize::try_from(watch.device.load(Ordering::Relaxed))
                    .ok()
                    .map(|device| Watched { device, generation: watch.generation.load(Ordering::Relaxed) });
            }
        }
        rows
    }

    /// Appends `values`, in time order, to `row`'s ring under `generation`: skipped if the row
    /// changed owner since the block began, and wiped if it changed hands while writing. Never
    /// allocates.
    pub(crate) fn append(&self, row: usize, generation: u32, values: &[f32]) {
        let Some(ring) = self.rings.get(row % ROWS) else { return };
        let Some(watch) = self.watches.get(row % ROWS) else { return };
        if values.is_empty() || watch.generation.load(Ordering::Relaxed) != generation {
            return;
        }
        let cursor = ring.written.load(Ordering::Relaxed);
        for (index, &value) in values.iter().enumerate() {
            let value = if value.is_finite() { value } else { 0.0 };
            if let Some(cell) = ring.samples.get((cursor + index) % RING) {
                cell.store(value.to_bits(), Ordering::Relaxed);
            }
        }
        ring.written.store(cursor.saturating_add(values.len()), Ordering::Release);
        if watch.generation.load(Ordering::Relaxed) != generation {
            ring.written.store(0, Ordering::Release);
        }
    }

    /// Pushes control-tick `values` for the watched device at `(track, device)` without needing
    /// the UI's row. Returns false while nothing watches that device. Never allocates.
    pub fn push(&self, track: TrackId, device: usize, values: &[f32]) -> bool {
        let Ok(key) = u32::try_from(device) else { return false };
        let Some(row) = self.row_of(track, key) else { return false };
        let Some(watch) = self.watches.get(row) else { return false };
        let generation = watch.generation.load(Ordering::Relaxed);
        self.append(row, generation, values);
        true
    }

    /// The row watching `(track, device)`, if any.
    fn row_of(&self, track: TrackId, device: u32) -> Option<usize> {
        self.watches.iter().position(|watch| {
            watch.track.load(Ordering::Relaxed) == track.0 && watch.device.load(Ordering::Relaxed) == device
        })
    }

    /// The ring's newest samples, oldest first in `out[..written]`, and how many are real
    /// (at most [`RING`]); `None` while nothing watches `(track, device)` or nothing was pushed.
    pub fn samples(&self, track: TrackId, device: usize) -> Option<([f32; RING], usize)> {
        let device = u32::try_from(device).ok()?;
        let ring = self.rings.get(self.row_of(track, device)?)?;
        let count = ring.written.load(Ordering::Acquire);
        let written = count.min(RING);
        if written == 0 {
            return None;
        }
        let oldest = count - written;
        let mut out = [0.0; RING];
        for (index, cell) in out.iter_mut().enumerate().take(written) {
            let at = (oldest + index) % RING;
            *cell = ring.samples.get(at).map(|c| f32::from_bits(c.load(Ordering::Relaxed))).unwrap_or(0.0);
        }
        Some((out, written))
    }

    /// How many samples the ring of `(track, device)` has ever received; moves only while the
    /// engine renders, so the panel asks for the next frame while it changes.
    pub fn appended(&self, track: TrackId, device: usize) -> Option<usize> {
        let device = u32::try_from(device).ok()?;
        Some(self.rings.get(self.row_of(track, device)?)?.written.load(Ordering::Acquire))
    }

    /// Drops every watch; used by tests and graph teardown.
    #[cfg(test)]
    pub(crate) fn clear(&self) {
        for watch in self.watches.iter() {
            watch.track.store(NO_WATCH, Ordering::Relaxed);
        }
    }
}

/// The scope rings' watched-device capture for one block.
pub(crate) struct Capture<'a> {
    watched: [Option<Watched>; ROWS],
    scope: &'a ScopeMonitor,
}

impl<'a> Capture<'a> {
    pub(crate) fn new(scope: &'a ScopeMonitor, track: TrackId) -> Self {
        Self { watched: scope.watched(track), scope }
    }

    /// Drains the control-tick samples left by the device at top-level `position` and appends
    /// them to its watched row. Never allocates.
    pub(crate) fn take(&self, position: usize, device: &mut dyn Device) {
        self.take_key(position, device);
    }

    /// Drains the control-tick samples left by the device watched as `key` (its top-level index,
    /// or inside a group its `device_key`) and appends them to its watched row. Never allocates.
    pub(crate) fn take_key(&self, key: usize, device: &mut dyn Device) {
        let row = key % ROWS;
        let watch = self.watched.get(row).and_then(|watch| watch.as_ref()).filter(|w| w.device == key);
        let mut samples = [0.0f32; MAX_SCOPE_BATCH];
        let count = device.take_scope(&mut samples);
        if count == 0 {
            return;
        }
        if let Some(watch) = watch {
            self.scope.append(row, watch.generation, &samples[..count.min(MAX_SCOPE_BATCH)]);
        }
    }
}

#[cfg(test)]
#[path = "scope_tests.rs"]
mod tests;
