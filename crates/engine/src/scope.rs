// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The LFO scope rings the device panels read (`docs/spec/lfo.md` › The panel): a fixed-size
//! history buffer per watched device, carried by the meter monitor. The UI claims a row while a
//! panel is drawn and reads the ring lock-free. The audio thread appends the LFO device's
//! control-tick output samples with a bounded CAS try-lock against an owner reset: it never waits
//! or blocks, and drops that block's scope samples if a reset holds the short lock, while the UI
//! waits for the fixed-size append to finish before wiping the new owner's ring. Nothing here
//! allocates or waits on the audio thread after the monitor is built; past samples never change
//! when a live parameter changes, only the samples appended after it.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};

use suhina_device_api::{Device, MAX_SCOPE_BATCH};
use suhina_model::{DeviceId, TrackId};

/// How many devices can show a scope at once: rows are allocated by active `(track, device)`
/// ownership and shared only between views of the same device.
pub const ROWS: usize = 16;
/// Samples the scrolling history holds: 512 at 300 Hz is about 1.7 seconds.
pub const RING: usize = 512;
/// How often the LFO device samples its output for the scope, in hertz. Above the Nyquist
/// frequency of the 20 Hz free-rate maximum and of the fastest synced rate (1/32 at 999 BPM,
/// about 133 Hz), so the stored history does not alias itself; drawing decimates it across a
/// narrower graph without touching DSP math.
pub const SAMPLE_HZ: u32 = 300;

#[derive(Debug)]
struct Watch {
    claimed: AtomicBool,
    track: AtomicU32,
    device_id: AtomicU32,
    device: AtomicU32,
    generation: AtomicU32,
    /// Seqlock state around an owner change or release.
    sequence: AtomicU32,
    /// The UI frame that last watched the row, for reclaiming rows of hidden panels.
    frame: AtomicU64,
    /// Monotonic watch order, breaking ties in one frame.
    use_seq: AtomicU64,
}

/// One coherent snapshot of a watch row's owner.
#[derive(Clone, Copy)]
struct Owner {
    claimed: bool,
    track: u32,
    device_id: u32,
    device: u32,
    generation: u32,
}

impl Watch {
    fn owner(&self) -> Option<Owner> {
        for _ in 0..64 {
            let sequence = self.sequence.load(Ordering::Acquire);
            if sequence & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let owner = Owner {
                claimed: self.claimed.load(Ordering::Relaxed),
                track: self.track.load(Ordering::Relaxed),
                device_id: self.device_id.load(Ordering::Relaxed),
                device: self.device.load(Ordering::Relaxed),
                generation: self.generation.load(Ordering::Relaxed),
            };
            fence(Ordering::SeqCst);
            if self.sequence.load(Ordering::Acquire) == sequence {
                return Some(owner);
            }
            std::hint::spin_loop();
        }
        None
    }

    fn begin_write(&self) -> u32 {
        let sequence = self.sequence.load(Ordering::Relaxed);
        self.sequence.store(sequence.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::SeqCst);
        sequence
    }

    fn end_write(&self, sequence: u32) {
        fence(Ordering::SeqCst);
        self.sequence.store(sequence.wrapping_add(2), Ordering::Release);
    }
}

#[derive(Debug)]
struct Ring {
    written: AtomicUsize,
    samples: Box<[AtomicU32]>,
    /// Serializes an owner reset on the UI thread against one block's append on a worker. Audio
    /// appends only try this lock and drop the block's scope samples if it is busy; the UI waits
    /// for the short fixed-size append to finish before resetting the new owner's ring.
    writing: AtomicBool,
}

impl Ring {
    fn try_lock(&self) -> bool {
        self.writing.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_ok()
    }

    fn lock(&self) {
        while !self.try_lock() {
            std::hint::spin_loop();
        }
    }

    fn unlock(&self) {
        self.writing.store(false, Ordering::Release);
    }
}

/// One block's watched rows, taken before its devices run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Watched {
    pub device_id: DeviceId,
    pub device: usize,
    pub generation: u32,
}

/// The scrolling LFO scope rings. Allocated once with the meter monitor off the audio thread;
/// afterward every access is an atomic load or store, with the audio append acquiring only a
/// non-blocking try-lock.
#[derive(Debug)]
pub struct ScopeMonitor {
    watches: Box<[Watch]>,
    rings: Box<[Ring]>,
    uses: AtomicU64,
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
                claimed: AtomicBool::new(false),
                track: AtomicU32::new(0),
                device_id: AtomicU32::new(0),
                device: AtomicU32::new(0),
                generation: AtomicU32::new(0),
                sequence: AtomicU32::new(0),
                frame: AtomicU64::new(0),
                use_seq: AtomicU64::new(0),
            })
            .collect();
        let rings = (0..ROWS)
            .map(|_| Ring {
                written: AtomicUsize::new(0),
                samples: (0..RING).map(|_| AtomicU32::new(0.0f32.to_bits())).collect(),
                writing: AtomicBool::new(false),
            })
            .collect();
        Self { watches, rings, uses: AtomicU64::new(0) }
    }

    /// Claims a ring row for the device `device_id` at `device` (its
    /// [`crate::spectrum::device_key`]) on `track` while its panel is drawn. Views of the same
    /// device share a row; a different device at the same path replaces the old owner and resets
    /// its ring, as does any new owner. Returns `(row, watch generation)`; appends publish under
    /// that generation. The caller passes no row, so two distinct devices whose keys collide
    /// modulo [`ROWS`] still get distinct rows while fewer than [`ROWS`] are active.
    pub fn watch(&self, track: TrackId, device_id: DeviceId, device: usize) -> (usize, u32) {
        self.watch_at(track, device_id, device, 0)
    }

    /// Claims a row for the device while its panel is drawn in UI frame `frame`. A row that
    /// has not been watched for two frames is released by `expire(frame + 1)` on the second
    /// frame after its last watch.
    pub fn watch_at(&self, track: TrackId, device_id: DeviceId, device: usize, frame: u64) -> (usize, u32) {
        let Ok(device) = u32::try_from(device) else { return (0, 0) };
        let matches = |watch: &Watch, id: DeviceId| {
            watch.owner().is_some_and(|owner| {
                owner.claimed && owner.track == track.0 && owner.device_id == id.0 && owner.device == device
            })
        };
        if let Some((row, watch)) = self.watches.iter().enumerate().find(|(_, watch)| matches(watch, device_id)) {
            let use_seq = self.uses.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            watch.frame.store(frame, Ordering::Relaxed);
            watch.use_seq.store(use_seq, Ordering::Relaxed);
            return (row, watch.owner().map_or(0, |owner| owner.generation));
        }
        // A replacement device at the same path takes over the old row and starts it empty;
        // history belongs to the device identity, not the path alone.
        let stale = self.watches.iter().position(|watch| {
            watch.owner().is_some_and(|owner| owner.claimed && owner.track == track.0 && owner.device == device)
        });
        let free = self.watches.iter().position(|watch| watch.owner().is_some_and(|owner| !owner.claimed));
        let row = stale.or(free).unwrap_or_else(|| {
            self.watches
                .iter()
                .enumerate()
                .min_by_key(|(_, watch)| {
                    watch.owner().map_or((u64::MAX, u64::MAX), |_| {
                        (watch.frame.load(Ordering::Relaxed), watch.use_seq.load(Ordering::Relaxed))
                    })
                })
                .map_or(0, |(row, _)| row)
        });
        let Some(watch) = self.watches.get(row) else { return (0, 0) };
        let ring = self.rings.get(row);
        if let Some(ring) = ring {
            ring.lock();
        }
        let sequence = watch.begin_write();
        watch.claimed.store(false, Ordering::Relaxed);
        watch.track.store(track.0, Ordering::Relaxed);
        watch.device_id.store(device_id.0, Ordering::Relaxed);
        watch.device.store(device, Ordering::Relaxed);
        let generation = watch.generation.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        watch.frame.store(frame, Ordering::Relaxed);
        watch.use_seq.store(self.uses.fetch_add(1, Ordering::Relaxed).wrapping_add(1), Ordering::Relaxed);
        if let Some(ring) = ring {
            ring.written.store(0, Ordering::Release);
        }
        watch.claimed.store(true, Ordering::Relaxed);
        watch.end_write(sequence);
        if let Some(ring) = ring {
            ring.unlock();
        }
        (row, generation)
    }

    /// Releases rows whose last watch is before `before_frame`, so hidden panels do not pin rings.
    pub fn expire(&self, before_frame: u64) {
        for watch in self.watches.iter() {
            if watch.owner().is_some_and(|owner| owner.claimed && watch.frame.load(Ordering::Relaxed) < before_frame) {
                let sequence = watch.begin_write();
                watch.claimed.store(false, Ordering::Relaxed);
                watch.generation.fetch_add(1, Ordering::Relaxed);
                watch.end_write(sequence);
            }
        }
    }

    /// The rows watching devices of `track`, as the audio thread's snapshot for one block.
    pub(crate) fn watched(&self, track: TrackId) -> [Option<Watched>; ROWS] {
        let mut rows = [None; ROWS];
        for (row, watch) in rows.iter_mut().zip(self.watches.iter()) {
            if let Some(owner) = watch.owner()
                && owner.claimed
                && owner.track == track.0
            {
                *row = usize::try_from(owner.device).ok().map(|device| Watched {
                    device_id: DeviceId(owner.device_id),
                    device,
                    generation: owner.generation,
                });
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
        if values.is_empty() || watch.generation.load(Ordering::Acquire) != generation {
            return;
        }
        if !ring.try_lock() {
            return;
        }
        if watch.generation.load(Ordering::Acquire) != generation {
            ring.unlock();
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
        ring.unlock();
    }

    /// Pushes control-tick `values` for the watched device at `(track, device)` without needing
    /// the UI's row. Returns false while nothing watches that device. Never allocates.
    pub fn push(&self, track: TrackId, device: usize, values: &[f32]) -> bool {
        let Ok(key) = u32::try_from(device) else { return false };
        let Some(row) = self.row_of(track, key) else { return false };
        let Some(watch) = self.watches.get(row) else { return false };
        let Some(owner) = watch.owner() else { return false };
        if !owner.claimed || owner.track != track.0 || owner.device != key {
            return false;
        }
        self.append(row, owner.generation, values);
        true
    }

    /// The row watching `(track, device)`, if any.
    fn row_of(&self, track: TrackId, device: u32) -> Option<usize> {
        self.watches.iter().position(|watch| {
            watch.owner().is_some_and(|owner| owner.claimed && owner.track == track.0 && owner.device == device)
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
            watch.claimed.store(false, Ordering::Release);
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

    /// Drains the control-tick samples left by the device `device_id` at top-level `position`
    /// and appends them to its watched row. Never allocates.
    pub(crate) fn take(&self, position: usize, device_id: DeviceId, device: &mut dyn Device) {
        self.take_key(position, device_id, device);
    }

    /// Drains the control-tick samples left by the device `device_id` watched as `key` (its
    /// top-level index, or inside a group its `device_key`) and appends them to its watched row.
    /// Never allocates.
    pub(crate) fn take_key(&self, key: usize, device_id: DeviceId, device: &mut dyn Device) {
        // A renderer built before the project gave its devices ids keeps `DeviceId::NONE` in
        // its chains; that missing id matches whatever id the UI watches at the same path.
        let watch = self.watched.iter().enumerate().find_map(|(row, watch)| {
            watch
                .filter(|w| {
                    w.device == key && (w.device_id == device_id || !w.device_id.is_some() || !device_id.is_some())
                })
                .map(|w| (row, w))
        });
        let mut samples = [0.0f32; MAX_SCOPE_BATCH];
        let count = device.take_scope(&mut samples);
        if count == 0 {
            return;
        }
        if let Some((row, watch)) = watch {
            self.scope.append(row, watch.generation, &samples[..count.min(MAX_SCOPE_BATCH)]);
        }
    }
}

#[cfg(test)]
#[path = "scope_tests.rs"]
mod tests;
