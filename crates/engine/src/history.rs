// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Single audio writer, independent readers. Each frame carries its own position
//! so even an overwrite in a not-yet-published block is detected by readers.
use crate::MeterMonitor;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

const DISABLED: u64 = 1 << 63;

#[derive(Debug)]
pub(crate) struct Ring {
    frames: Box<[AtomicU64]>,
    cursor: AtomicU64,
    rate: u32,
}

impl Ring {
    pub(crate) fn begin(&self) -> Option<u64> {
        let cursor = self.cursor.load(Ordering::Acquire);
        (cursor < DISABLED).then_some(cursor)
    }

    pub(crate) fn publish(&self, cursor: u64, out: &[f32]) {
        let mut next = cursor;
        let mut index = (cursor % self.frames.len() as u64) as usize;
        for pair in out.as_chunks::<2>().0 {
            let pcm = |s: f32| (s.clamp(-1.0, 1.0) * 32768.0).round() as i16 as u16 as u64;
            let frame = (next << 32) | (pcm(pair[1]) << 16) | pcm(pair[0]);
            self.frames[index].store(frame, Ordering::Relaxed);
            next += 1;
            index += 1;
            if index == self.frames.len() {
                index = 0;
            }
        }
        // Revocation or a new capture during this block wins.
        let _ = self.cursor.compare_exchange(cursor, next, Ordering::Release, Ordering::Relaxed);
    }
}

/// Dropping the sole capture owner stops publication. A later owner starts
/// beyond the old cursor, including if the audio callback was in progress.
pub struct PlaybackHistory {
    monitor: Arc<MeterMonitor>,
    origin: u64,
    lifetime: Arc<()>,
}

/// A non-owning permission to copy this capture on a background worker.
/// Keeping the monitor alive never prolongs capture or authorizes a later one.
pub struct PlaybackReader {
    monitor: Arc<MeterMonitor>,
    origin: u64,
    lifetime: std::sync::Weak<()>,
}

impl Drop for PlaybackHistory {
    fn drop(&mut self) {
        if let Some(ring) = self.monitor.history.get() {
            ring.cursor.fetch_or(DISABLED, Ordering::Release);
        }
    }
}

impl PlaybackHistory {
    /// Called only on the control thread, before the first block to capture.
    pub fn start(monitor: Arc<MeterMonitor>, rate: u32) -> Option<Self> {
        if !(8000..=384000).contains(&rate) {
            return None;
        }
        let ring = monitor.history.get_or_init(|| Ring {
            frames: (0..rate * 30).map(|_| AtomicU64::new(0)).collect(),
            cursor: AtomicU64::new(DISABLED),
            rate,
        });
        if ring.rate != rate {
            return None;
        }
        let old = ring.cursor.load(Ordering::Acquire);
        if old < DISABLED {
            return None;
        }
        let origin = (old & !DISABLED) + 1;
        ring.cursor.compare_exchange(old, origin, Ordering::AcqRel, Ordering::Relaxed).ok()?;
        Some(Self { monitor, origin, lifetime: Arc::new(()) })
    }

    pub fn belongs_to(&self, monitor: &MeterMonitor) -> bool {
        std::ptr::eq(self.monitor.as_ref(), monitor)
    }

    pub fn reader(&self) -> PlaybackReader {
        PlaybackReader { monitor: self.monitor.clone(), origin: self.origin, lifetime: Arc::downgrade(&self.lifetime) }
    }
}

impl PlaybackReader {
    pub fn valid(&self) -> bool {
        self.lifetime.strong_count() > 0
    }

    /// Capture-relative first frame, sample rate and interleaved stereo.
    pub fn read(&self, seconds: f64, before: f64) -> Result<(u64, u32, Vec<f32>), &'static str> {
        if !self.valid() {
            return Err("playback capture expired");
        }
        let ring = self.monitor.history.get().ok_or("no playback history")?;
        let cursor = ring.begin().ok_or("playback capture stopped")?;
        if !seconds.is_finite() || seconds <= 0.0 || !(0.0..30.0).contains(&before) {
            return Err("invalid playback range");
        }
        let frames = |s: f64| (s * f64::from(ring.rate)).round() as u64;
        let oldest = self.origin.max(cursor.saturating_sub(ring.frames.len() as u64));
        let end = cursor.saturating_sub(frames(before));
        let start = oldest.max(end.saturating_sub(frames(seconds).min(192_000)));
        if start >= end {
            return Err("no recent audio in range; play the active project first");
        }
        let mut samples = Vec::with_capacity((end - start) as usize * 2);
        for position in start..end {
            let frame = ring.frames[(position % ring.frames.len() as u64) as usize].load(Ordering::Relaxed);
            if (frame >> 32) as u32 != position as u32 {
                return Err("playback history overwritten; retry");
            }
            samples.push(f32::from(frame as i16) / 32768.0);
            samples.push(f32::from((frame >> 16) as i16) / 32768.0);
        }
        if !self.valid() {
            return Err("playback capture expired");
        }
        Ok((start - self.origin, ring.rate, samples))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_wraps_and_rejects_stale_blocks() {
        let monitor = Arc::new(MeterMonitor::default());
        let capture = PlaybackHistory::start(monitor.clone(), 8000).unwrap();
        let reader = capture.reader();
        let ring = monitor.history.get().unwrap();
        assert!(reader.read(1., 0.).is_err());
        ring.publish(ring.begin().unwrap(), &vec![0.5; 480000]);
        ring.publish(ring.begin().unwrap(), &[-0.5, 0.25, 1., -1.]);
        let (first, _, samples) = reader.read(3. / 8000., 0.).unwrap();
        assert_eq!(first, 239999);
        assert_eq!(samples, [0.5, 0.5, -0.5, 0.25, 32767. / 32768., -1.]);
        assert_eq!(reader.read(1., 29.5).unwrap().0, 2);
        assert_eq!(reader.read(1. / 8000., 2. / 8000.).unwrap().2, [0.5, 0.5]);
        assert!(reader.read(1., -1.).is_err());
        let stale = ring.begin().unwrap();
        drop(capture);
        assert!(ring.begin().is_none());
        let next = PlaybackHistory::start(monitor.clone(), 8000).unwrap();
        assert!(reader.read(1., 0.).is_err());
        ring.publish(stale, &[0.25; 10]);
        assert!(next.reader().read(1., 0.).is_err());
        ring.publish(ring.begin().unwrap(), &[0.75, -0.75]);
        assert_eq!(next.reader().read(1., 0.).unwrap(), (0, 8000, vec![0.75, -0.75]));
    }
}
