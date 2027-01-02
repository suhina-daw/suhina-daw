// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Level meters (`docs/spec/level-meters.md`): the peak and RMS level of every track and of
//! the main output, per channel, with a clip indicator that stays lit until it is reset.
//!
//! The renderer measures every block and publishes to a [`MeterMonitor`], a fixed table of
//! atomics any thread reads, like [`crate::CpuMonitor`]: the audio thread only stores into it,
//! never allocates, locks or waits. A track is measured at its own level, after its own
//! devices, volume and pan and before the groups and the main channel it plays through; a
//! group shows the sum of what plays into it, after its own volume and pan. A track that is not heard
//! (muted, or another track soloed) shows nothing. The main output is what the renderer hands
//! the audio device, preview and metronome included.
//!
//! [`Levels`] is the graph's half: built with the graph, off the audio thread, it holds a
//! block buffer per track that the track's sources add to as they are mixed. [`MeterWriter`] is
//! the renderer's half: the meter ballistics and the monitor it publishes to.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, fence};

use suhina_model::{ChannelRole, DeviceId, Project, TrackId};

use crate::buses::gains_until;
use crate::chain::{CHAIN_INPUT_GAIN, Chain, MAX_BLOCK};
use crate::route;
use crate::scope;
use crate::spectrum;

/// Tracks that are metered; a project's tracks after these have no meter.
pub const MAX_METERED_TRACKS: usize = 512;
/// Most tracks whose LFO modulation feedback is published, including unmetered tracks.
pub const MAX_MODULATION_TRACKS: usize = 1024;
const EXTRA_MODULATION_TRACKS: usize = MAX_MODULATION_TRACKS - MAX_METERED_TRACKS;
/// The meter slot of a source that is not metered (a track past `MAX_METERED_TRACKS`).
pub(crate) const NO_METER: u32 = u32::MAX;
/// How fast a peak falls once the sound is quieter, in dB per second.
pub const PEAK_FALL_DB_PER_SECOND: f64 = 24.0;
/// The time constant the mean square behind the RMS level is averaged over, in seconds.
pub const RMS_SECONDS: f64 = 0.3;
/// Levels below this (−120 dB) are silence: they read as zero, so a decaying meter ends.
const FLOOR: f32 = 1e-6;
/// The track id of an unused row.
const NO_TRACK: u32 = u32::MAX;
/// Devices of one track, inside its groups too, whose live values reach their panels; the ones
/// after these show none.
pub const MAX_READOUT_DEVICES: usize = 8;
/// Devices of one track, inside its groups too, whose active sample read heads are published;
/// the ones after these show none.
pub const MAX_SAMPLE_POSITION_DEVICES: usize = 32;
/// Most LFO-modulated parameter values published per track (and for the main channel).
pub const MAX_MODULATION_VALUES: usize = 64;
/// Where a device's path starts ([`readout_step`]).
pub(crate) const READOUT_PATH: u64 = 0xcbf2_9ce4_8422_2325;

/// A device's path one step further, as a number that fits an atomic: FNV-1a over the steps, never
/// 0, which marks an unused entry.
pub(crate) fn readout_step(path: u64, step: usize) -> u64 {
    ((path ^ step as u64).wrapping_mul(0x0100_0000_01b3)).max(1)
}

/// The key of a device path as the meter row and the monitor name it.
pub(crate) fn path_key(path: &[usize]) -> u64 {
    path.iter().fold(READOUT_PATH, |key, &step| readout_step(key, step))
}

/// One meter's level as last published: per channel (left, right), linear (1.0 is 0 dBFS).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Level {
    /// The highest sample, falling at [`PEAK_FALL_DB_PER_SECOND`] once the sound is quieter.
    pub peak: [f32; 2],
    /// The RMS level averaged over about [`RMS_SECONDS`].
    pub rms: [f32; 2],
    /// A sample went over full scale (0 dBFS) since the indicator was last reset.
    pub clipped: bool,
}

/// A device's live values as bits: an array this long has no `Default` of its own.
#[derive(Debug)]
struct Readouts([AtomicU32; suhina_device_api::MAX_READOUTS]);

impl Default for Readouts {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicU32::new(0)))
    }
}

impl std::ops::Deref for Readouts {
    type Target = [AtomicU32; suhina_device_api::MAX_READOUTS];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// One device's live values, and whose they are.
#[derive(Debug, Default)]
struct DeviceReadouts {
    /// The device's path ([`readout_step`]), 0 for none.
    device: AtomicU64,
    values: Readouts,
}

/// One device's active sample read heads, and whose they are.
#[derive(Debug)]
struct DeviceSamplePositions {
    /// The device's path ([`readout_step`]), 0 for none.
    device: AtomicU64,
    /// Each voice's normalized read position, or a negative value when the voice is inactive.
    voices: [AtomicU32; 32],
}

impl Default for DeviceSamplePositions {
    fn default() -> Self {
        Self { device: AtomicU64::new(0), voices: std::array::from_fn(|_| AtomicU32::new((-1f32).to_bits())) }
    }
}

impl DeviceSamplePositions {
    fn publish(&self, path: u64, positions: [Option<f32>; 32]) {
        for (voice, position) in self.voices.iter().zip(positions) {
            voice.store(position.unwrap_or(-1.0).to_bits(), Ordering::Relaxed);
        }
        self.device.store(path, Ordering::Relaxed);
    }

    fn clear(&self) {
        self.device.store(0, Ordering::Relaxed);
    }

    fn positions(&self, path: u64) -> [Option<f32>; 32] {
        if path == 0 || self.device.load(Ordering::Relaxed) != path {
            return [None; 32];
        }
        std::array::from_fn(|i| {
            let value = f32::from_bits(self.voices[i].load(Ordering::Relaxed));
            (value >= 0.).then_some(value)
        })
    }
}

/// One track's fixed table of active sample read heads, read and written as validated snapshots.
#[derive(Debug)]
struct SamplePositionTable {
    slots: [DeviceSamplePositions; MAX_SAMPLE_POSITION_DEVICES],
    /// Seqlock state: odd while the audio thread publishes or clears the slots, even when stable.
    sequence: AtomicU32,
}

impl Default for SamplePositionTable {
    fn default() -> Self {
        Self { slots: std::array::from_fn(|_| DeviceSamplePositions::default()), sequence: AtomicU32::new(0) }
    }
}

impl SamplePositionTable {
    /// Starts one publication of the table. Never allocates or locks.
    fn begin_write(&self) -> u32 {
        let sequence = self.sequence.load(Ordering::Relaxed);
        self.sequence.store(sequence.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::SeqCst);
        sequence
    }

    /// Finishes the publication begun at `sequence`; readers who read across it retry.
    fn end_write(&self, sequence: u32) {
        fence(Ordering::SeqCst);
        self.sequence.store(sequence.wrapping_add(2), Ordering::Release);
    }

    /// Reads the positions for `key` (a device path) as one coherent snapshot, or reports
    /// [`SamplePositions::Busy`] after a bounded number of retries while the table is rewritten.
    fn snapshot(&self, key: u64) -> SamplePositions {
        for _ in 0..64 {
            let before = self.sequence.load(Ordering::Acquire);
            if before & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let found = self.slots.iter().find_map(|entry| {
                let positions = entry.positions(key);
                positions.iter().any(Option::is_some).then_some(positions)
            });
            fence(Ordering::SeqCst);
            if self.sequence.load(Ordering::Acquire) == before {
                return match found {
                    Some(positions) => SamplePositions::Positions(positions),
                    None => SamplePositions::Absent,
                };
            }
            std::hint::spin_loop();
        }
        SamplePositions::Busy
    }

    fn clear(&self) {
        let sequence = self.begin_write();
        for slot in &self.slots {
            slot.clear();
        }
        self.end_write(sequence);
    }
}

/// Recent effective values kept per modulated parameter so a deferred plug-in echo can be
/// recognized after the LFO has moved on.
const MODULATION_HISTORY: usize = 8;
/// How long a previously sent value stays matchable in that history, in seconds, independent of
/// whether the LFO is still changing it, so an idle or held mapping cannot suppress a manual edit
/// indefinitely.
const MODULATION_HISTORY_SECONDS: f64 = 0.25;
/// Current effective value plus the recent history returned by one coherent read.
pub const MODULATION_RECENT: usize = MODULATION_HISTORY + 1;

/// One LFO-modulated parameter's live feedback: its key (device id and parameter index), its
/// displayed effective value, and whether that value is clamped at the parameter's minimum or
/// maximum. The last values actually sent to the target are kept apart for plug-in echo detection.
#[derive(Debug)]
struct ModulationEntry {
    key: AtomicU64,
    value: AtomicU32,
    /// The normalized modulation delta the engine applied.
    delta: AtomicU32,
    clamped: AtomicU32,
    /// The last effective value actually sent to the target (`NaN` before the first).
    sent: AtomicU64,
    history_keys: [AtomicU64; MODULATION_HISTORY],
    history_values: [AtomicU64; MODULATION_HISTORY],
    history_stamps: [AtomicU64; MODULATION_HISTORY],
    history_next: AtomicU32,
}

impl Default for ModulationEntry {
    fn default() -> Self {
        Self {
            key: AtomicU64::new(0),
            value: AtomicU32::new(0.0f32.to_bits()),
            delta: AtomicU32::new(0.0f32.to_bits()),
            clamped: AtomicU32::new(0),
            sent: AtomicU64::new(f64::NAN.to_bits()),
            history_keys: std::array::from_fn(|_| AtomicU64::new(0)),
            history_values: std::array::from_fn(|_| AtomicU64::new(f64::NAN.to_bits())),
            history_stamps: std::array::from_fn(|_| AtomicU64::new(0)),
            history_next: AtomicU32::new(0),
        }
    }
}

impl ModulationEntry {
    fn publish(&self, key: u64, value: f32, delta: f32, clamped: u8, sent: f64, at: u64) {
        let previous_key = self.key.load(Ordering::Relaxed);
        let previous_sent = f64::from_bits(self.sent.load(Ordering::Relaxed));
        if previous_key != 0 && previous_sent.is_finite() && (previous_key != key || previous_sent != sent) {
            let index = self.history_next.load(Ordering::Relaxed) as usize % MODULATION_HISTORY;
            self.history_keys[index].store(previous_key, Ordering::Relaxed);
            self.history_values[index].store(previous_sent.to_bits(), Ordering::Relaxed);
            self.history_stamps[index].store(at, Ordering::Relaxed);
            self.history_next.store(u32::try_from((index + 1) % MODULATION_HISTORY).unwrap_or(0), Ordering::Relaxed);
        }
        self.value.store(value.to_bits(), Ordering::Relaxed);
        self.delta.store(delta.to_bits(), Ordering::Relaxed);
        self.clamped.store(u32::from(clamped.min(2)), Ordering::Relaxed);
        self.sent.store(sent.to_bits(), Ordering::Relaxed);
        self.key.store(key, Ordering::Relaxed);
    }
}

/// The LFO-modulated values one track (or the main channel) publishes.
#[derive(Debug)]
struct ModulationEntries {
    entries: [ModulationEntry; MAX_MODULATION_VALUES],
    /// How many leading entries are current; zero clears the table in one store on a graph swap.
    published: AtomicU32,
    /// Seqlock state: odd while `publish_modulations`/`clear` writes, even when stable.
    sequence: AtomicU32,
    /// Set while a graph swap has cleared the table and the new graph has not published yet, so
    /// callers keep a report for a later frame instead of reading it as an unmodulated value.
    settling: AtomicBool,
}

impl Default for ModulationEntries {
    fn default() -> Self {
        Self {
            entries: std::array::from_fn(|_| ModulationEntry::default()),
            published: AtomicU32::new(0),
            sequence: AtomicU32::new(0),
            settling: AtomicBool::new(false),
        }
    }
}

/// The key of one modulated target: device id in the high 32 bits and parameter key in the low
/// 32 bits (a built-in/`.sd` parameter index, or a plug-in parameter's full decimal id), nonzero.
fn modulation_key(device: DeviceId, param: usize) -> Option<u64> {
    let param = u32::try_from(param).ok()?;
    let key = (u64::from(device.0) << 32) | u64::from(param);
    (key != 0).then_some(key)
}

#[derive(Debug, Default)]
struct Row {
    track: AtomicU32,
    peak: [AtomicU32; 2],
    rms: [AtomicU32; 2],
    clipped: AtomicBool,
    sample_positions: SamplePositionTable,
    readouts: [DeviceReadouts; MAX_READOUT_DEVICES],
    modulations: ModulationEntries,
}

impl Row {
    fn level(&self) -> Level {
        let read = |a: &AtomicU32| f32::from_bits(a.load(Ordering::Relaxed));
        Level {
            peak: [read(&self.peak[0]), read(&self.peak[1])],
            rms: [read(&self.rms[0]), read(&self.rms[1])],
            clipped: self.clipped.load(Ordering::Relaxed),
        }
    }

    fn store(&self, peak: [f32; 2], rms: [f32; 2]) {
        for (a, v) in self.peak.iter().zip(peak) {
            a.store(v.to_bits(), Ordering::Relaxed);
        }
        for (a, v) in self.rms.iter().zip(rms) {
            a.store(v.to_bits(), Ordering::Relaxed);
        }
    }
}

/// The levels of the main output and of every metered track, written by the audio thread
/// and readable from any thread. Clip indicators are reset from any thread. It also carries
/// the watched devices' output rings the EQ panel's analyser reads
/// ([`spectrum::Spectrum`], docs/spec/eq.md › The panel › The analyser).
#[derive(Debug)]
pub struct MeterMonitor {
    pub(crate) history: std::sync::OnceLock<crate::history::Ring>,
    main: Row,
    main_modulations: ModulationEntries,
    tracks: Box<[Row]>,
    /// Modulation feedback for tracks after [`MAX_METERED_TRACKS`], which have no meter row.
    extra_modulations: Box<[ModulationEntries]>,
    /// The track id of each [`Self::extra_modulations`] table, or [`NO_TRACK`].
    extra_tracks: Box<[AtomicU32]>,
    /// Shared with the graph's chains, which capture their watched devices' output into it on
    /// every path that runs them.
    pub(crate) spectrum: std::sync::Arc<spectrum::Spectrum>,
    /// The scrolling LFO scope rings, written by the audio thread and read by the panels.
    pub(crate) scope: std::sync::Arc<scope::ScopeMonitor>,
    /// Frames rendered so far, for expiring modulation echo history without waveform activity.
    modulation_clock: AtomicU64,
    /// How many rendered frames a modulation history entry stays valid.
    modulation_history_frames: AtomicU64,
}

impl Default for MeterMonitor {
    fn default() -> Self {
        let tracks: Box<[Row]> =
            (0..MAX_METERED_TRACKS).map(|_| Row { track: AtomicU32::new(NO_TRACK), ..Row::default() }).collect();
        let extra_modulations = (0..EXTRA_MODULATION_TRACKS).map(|_| ModulationEntries::default()).collect();
        let extra_tracks = (0..EXTRA_MODULATION_TRACKS).map(|_| AtomicU32::new(NO_TRACK)).collect();
        Self {
            history: Default::default(),
            main: Row::default(),
            main_modulations: ModulationEntries::default(),
            tracks,
            extra_modulations,
            extra_tracks,
            spectrum: std::sync::Arc::new(spectrum::Spectrum::new()),
            scope: std::sync::Arc::new(scope::ScopeMonitor::new()),
            modulation_clock: AtomicU64::new(0),
            modulation_history_frames: AtomicU64::new(0),
        }
    }
}

impl MeterMonitor {
    /// Active sample read head for a channel device.
    pub fn sample_position(&self, track: TrackId, device: usize) -> Option<f32> {
        self.sample_position_at(track, &[device])
    }
    /// Independent active read heads for the channel's sample instrument.
    pub fn sample_positions(&self, track: TrackId, device: usize) -> [Option<f32>; 32] {
        self.sample_positions_at(track, &[device])
    }
    /// Active sample read head for the device at `path` on `track`'s channel.
    pub fn sample_position_at(&self, track: TrackId, path: &[usize]) -> Option<f32> {
        self.sample_positions_at(track, path).into_iter().flatten().next()
    }
    /// Independent active read heads for the device at `path` on `track`'s channel (its index,
    /// or its path through groups: position, branch, position).
    pub fn sample_positions_at(&self, track: TrackId, path: &[usize]) -> [Option<f32>; 32] {
        match self.sample_positions_state_at(track, path) {
            SamplePositions::Positions(positions) => positions,
            SamplePositions::Absent | SamplePositions::Busy => [None; 32],
        }
    }
    /// Independent active read heads for the device at `path` on `track`'s channel, telling an
    /// absent device from a table the audio thread was rewriting ([`SamplePositions::Busy`]) so
    /// callers can keep the last coherent display for a frame.
    pub fn sample_positions_state_at(&self, track: TrackId, path: &[usize]) -> SamplePositions {
        let Some(row) = self.row(track) else { return SamplePositions::Absent };
        row.sample_positions.snapshot(path_key(path))
    }
    /// The live values the device at `path` on `track`'s channel (its index, or its path through
    /// groups: position, branch, position) last handed its panel, or `None` when it hands none.
    pub fn readouts(&self, track: TrackId, path: &[usize]) -> Option<[f32; suhina_device_api::MAX_READOUTS]> {
        let row = self.row(track)?;
        let key = path_key(path);
        let entry = row.readouts.iter().find(|entry| entry.device.load(Ordering::Acquire) == key)?;
        Some(std::array::from_fn(|i| f32::from_bits(entry.values[i].load(Ordering::Relaxed))))
    }

    /// The live effective value the LFO drives parameter `param` of the built-in device `device`
    /// on `track` to, in the parameter's own unit, or `None` when it is not modulated or the
    /// track has no monitor.
    pub fn modulation_value(&self, track: TrackId, device: DeviceId, param: usize) -> Option<f32> {
        self.modulation_feedback(track, device, param).map(|(value, _, _)| value)
    }

    /// The live effective value and clamp state (0 in bounds, 1 clamped at the minimum, 2
    /// clamped at the maximum) of parameter `param` of `device` on `track`.
    pub fn modulation_state(&self, track: TrackId, device: DeviceId, param: usize) -> Option<(f32, u8)> {
        self.modulation_feedback(track, device, param).map(|(value, _, clamped)| (value, clamped))
    }

    /// The live effective value, normalized modulation delta and clamp state of parameter `param`
    /// of `device` on `track`. Unlike the effective value, the delta is not clamped, so a UI
    /// preview can move the base and re-clamp without guessing a truncated offset.
    pub fn modulation_feedback(&self, track: TrackId, device: DeviceId, param: usize) -> Option<(f32, f32, u8)> {
        match self.modulation_feedback_state(track, device, param) {
            ModulationFeedback::Value { value, delta, clamped } => Some((value, delta, clamped)),
            ModulationFeedback::Absent | ModulationFeedback::Busy => None,
        }
    }

    /// Reads parameter `param` of `device` on `track`, telling an absent feedback entry from a
    /// table the audio thread was rewriting ([`ModulationFeedback::Busy`]) so callers can decide
    /// to keep a report for the next frame instead of treating it as a manual edit.
    pub fn modulation_feedback_state(&self, track: TrackId, device: DeviceId, param: usize) -> ModulationFeedback {
        let Some(key) = modulation_key(device, param) else { return ModulationFeedback::Absent };
        let Some(table) = self.modulation_table(track) else { return ModulationFeedback::Absent };
        table.state(key)
    }

    /// The current effective value and the values published before it for parameter `param` of
    /// `device` on `track`, read as one coherent seqlock snapshot. Callers that must tell an
    /// absent entry from a table being rewritten use this instead of two separate reads.
    pub fn modulation_recent_state(&self, track: TrackId, device: DeviceId, param: usize) -> ModulationRecent {
        let Some(key) = modulation_key(device, param) else { return ModulationRecent::Absent };
        let Some(table) = self.modulation_table(track) else { return ModulationRecent::Absent };
        let now = self.modulation_clock.load(Ordering::Relaxed);
        let max_age = self.modulation_history_frames.load(Ordering::Relaxed);
        table.recent_state(key, now, max_age)
    }

    /// The live effective value and a few values published before it for parameter `param` of
    /// `device` on `track`, for recognizing an echo delayed across several moving blocks.
    pub fn modulation_recent_values(
        &self,
        track: TrackId,
        device: DeviceId,
        param: usize,
    ) -> Option<([f64; MODULATION_RECENT], usize)> {
        match self.modulation_recent_state(track, device, param) {
            ModulationRecent::Values { values, count } => Some((values, count)),
            ModulationRecent::Absent | ModulationRecent::Busy => None,
        }
    }

    /// The main output's level.
    pub fn main(&self) -> Level {
        self.main.level()
    }

    /// The watched devices' output rings, the EQ panel's analyser's source
    /// (docs/spec/eq.md › The panel › The analyser).
    pub fn spectrum(&self) -> &spectrum::Spectrum {
        &self.spectrum
    }

    /// The scrolling LFO scope rings ([`scope::ScopeMonitor`]).
    pub fn scope(&self) -> &scope::ScopeMonitor {
        &self.scope
    }

    /// The level of `track`, or `None` when the engine plays no such track or it has no meter.
    pub fn track(&self, track: TrackId) -> Option<Level> {
        self.row(track).map(Row::level)
    }

    /// Every metered track's level, in the engine's track order.
    pub fn tracks(&self) -> Vec<(TrackId, Level)> {
        self.tracks
            .iter()
            .filter_map(|row| match row.track.load(Ordering::Relaxed) {
                NO_TRACK => None,
                id => Some((TrackId(id), row.level())),
            })
            .collect()
    }

    /// Turns off the clip indicator of `track`; false when it has no meter.
    pub fn reset_clip(&self, track: TrackId) -> bool {
        self.row(track).map(|row| row.clipped.store(false, Ordering::Relaxed)).is_some()
    }

    /// Turns off the main output's clip indicator.
    pub fn reset_main_clip(&self) {
        self.main.clipped.store(false, Ordering::Relaxed);
    }

    /// Turns off every clip indicator, the main output's too.
    pub fn reset_all_clips(&self) {
        self.reset_main_clip();
        for row in self.tracks.iter() {
            row.clipped.store(false, Ordering::Relaxed);
        }
    }

    fn row(&self, track: TrackId) -> Option<&Row> {
        self.tracks.iter().find(|row| row.track.load(Ordering::Relaxed) == track.0)
    }

    /// The modulation feedback table of `track`, main included, or `None` when it has none.
    fn modulation_table(&self, track: TrackId) -> Option<&ModulationEntries> {
        if track == TrackId::MAIN {
            return Some(&self.main_modulations);
        }
        if let Some(row) = self.row(track) {
            return Some(&row.modulations);
        }
        let at = self.extra_tracks.iter().position(|id| id.load(Ordering::Relaxed) == track.0)?;
        self.extra_modulations.get(at)
    }
}

/// The result of reading one device path's active Sampler read heads from the monitor. The
/// payload is the existing 32-voice array, read once per visible Sampler frame off the audio thread.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SamplePositions {
    /// The active voices' normalized positions, belonging to the requested path.
    Positions([Option<f32>; 32]),
    /// No active voices for this path (or no monitor row).
    Absent,
    /// The audio thread was rewriting the table; ask again after the next block instead of
    /// treating the path as absent and clearing the display.
    Busy,
}

/// The result of reading one parameter's LFO modulation feedback from the monitor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModulationFeedback {
    /// The live effective value, normalized modulation delta and clamp state (0 in bounds, 1
    /// clamped at the minimum, 2 at the maximum).
    Value { value: f32, delta: f32, clamped: u8 },
    /// No mapping publishes feedback for this parameter (or the track has no monitor row).
    Absent,
    /// The audio thread was rewriting the table; ask again after the next block.
    Busy,
}

/// The current value actually sent to the target and recent sent values for one parameter, read
/// coherently from the monitor's modulation table. Display-only stopped feedback is not included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModulationRecent {
    /// Current sent value first, then values sent before it, newest first.
    Values { values: [f64; MODULATION_RECENT], count: usize },
    /// No sent value exists for this parameter (or the track has no monitor row).
    Absent,
    /// The audio thread was rewriting the table; ask again later instead of treating it as absent.
    Busy,
}

impl ModulationEntries {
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

    fn state(&self, key: u64) -> ModulationFeedback {
        for _ in 0..64 {
            let before = self.sequence.load(Ordering::Acquire);
            if before & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let published = self.published.load(Ordering::Relaxed) as usize;
            let settling = self.settling.load(Ordering::Relaxed);
            let entries = self.entries.get(..published.min(MAX_MODULATION_VALUES)).unwrap_or_default();
            let found = entries.iter().find(|entry| entry.key.load(Ordering::Relaxed) == key).map(|entry| {
                let value = f32::from_bits(entry.value.load(Ordering::Relaxed));
                let delta = f32::from_bits(entry.delta.load(Ordering::Relaxed));
                let clamped = entry.clamped.load(Ordering::Relaxed).min(2) as u8;
                (value, delta, clamped)
            });
            fence(Ordering::SeqCst);
            if self.sequence.load(Ordering::Acquire) == before {
                if settling {
                    return ModulationFeedback::Busy;
                }
                return match found {
                    Some((value, delta, clamped)) => ModulationFeedback::Value { value, delta, clamped },
                    None => ModulationFeedback::Absent,
                };
            }
            std::hint::spin_loop();
        }
        ModulationFeedback::Busy
    }

    fn recent_state(&self, key: u64, now: u64, max_age: u64) -> ModulationRecent {
        for _ in 0..64 {
            let before = self.sequence.load(Ordering::Acquire);
            if before & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let published = self.published.load(Ordering::Relaxed) as usize;
            let settling = self.settling.load(Ordering::Relaxed);
            let entries = self.entries.get(..published.min(MAX_MODULATION_VALUES)).unwrap_or_default();
            let mut values = [0.0f64; MODULATION_RECENT];
            let mut count = 0usize;
            if !settling && let Some(entry) = entries.iter().find(|entry| entry.key.load(Ordering::Relaxed) == key) {
                let sent = f64::from_bits(entry.sent.load(Ordering::Relaxed));
                if sent.is_finite() {
                    values[0] = sent;
                    count = 1;
                }
                let next = entry.history_next.load(Ordering::Relaxed) as usize % MODULATION_HISTORY;
                for age in 0..MODULATION_HISTORY {
                    let at = (next + MODULATION_HISTORY - 1 - age) % MODULATION_HISTORY;
                    let stamp = entry.history_stamps[at].load(Ordering::Relaxed);
                    if now.saturating_sub(stamp) <= max_age
                        && entry.history_keys[at].load(Ordering::Relaxed) == key
                        && count < MODULATION_RECENT
                    {
                        let value = f64::from_bits(entry.history_values[at].load(Ordering::Relaxed));
                        if value.is_finite() {
                            values[count] = value;
                            count += 1;
                        }
                    }
                }
            }
            fence(Ordering::SeqCst);
            if self.sequence.load(Ordering::Acquire) == before {
                if settling {
                    return ModulationRecent::Busy;
                }
                return if count > 0 { ModulationRecent::Values { values, count } } else { ModulationRecent::Absent };
            }
            std::hint::spin_loop();
        }
        ModulationRecent::Busy
    }

    fn clear(&self) {
        let sequence = self.begin_write();
        self.published.store(0, Ordering::Relaxed);
        self.settling.store(true, Ordering::Relaxed);
        self.end_write(sequence);
    }
}

/// Publishes a chain's LFO-modulated parameter values into `entries`, in mapping order, at
/// rendered-frame clock `at`. Never allocates.
fn publish_modulations(entries: &ModulationEntries, chain: &Chain, at: u64) {
    let sequence = entries.begin_write();
    let mut index = 0;
    chain.modulation_values(&mut |device, param, value, delta, clamped, sent| {
        let Some(key) = modulation_key(device, param) else { return };
        let Some(entry) = entries.entries.get(index) else { return };
        entry.publish(key, value, delta, clamped, sent, at);
        index += 1;
    });
    entries.published.store(u32::try_from(index).unwrap_or(u32::MAX), Ordering::Relaxed);
    entries.settling.store(false, Ordering::Relaxed);
    entries.end_write(sequence);
}

/// The meter slot of `track`: its index among the project's tracks, or [`NO_METER`].
pub(crate) fn meter_slot(project: &Project, track: TrackId) -> u32 {
    project
        .tracks
        .iter()
        .position(|t| t.id == track)
        .filter(|&i| i < MAX_METERED_TRACKS)
        .and_then(|i| u32::try_from(i).ok())
        .unwrap_or(NO_METER)
}

/// The graph's half of the meters: a block buffer per metered track that its sources add to,
/// and what turns a source's mixed sound into the track's own level. Allocates when built:
/// build it off the audio thread, with the graph.
pub(crate) struct Levels {
    /// The track of each slot, in the project's order.
    tracks: Vec<TrackId>,
    /// Every track whose modulation feedback is published, metered or not.
    modulation_tracks: Vec<TrackId>,
    /// Per slot, the factor from a source's sound as mixed into the output (at the track's
    /// gains through every group and the main channel) to the track's own level.
    direct: Vec<(f32, f32)>,
    /// Per slot, the factor from the track chain's output, before its gains, to its own level.
    chained: Vec<(f32, f32)>,
    /// Per slot, the group slot it plays into whose level is the sum of what plays into it,
    /// and the group's volume.
    parent: Vec<Option<(usize, f32)>>,
    /// Slots in the order their sums are passed on: every slot before the group it plays into.
    order: Vec<usize>,
    /// Per chain, its track's meter slot.
    chain_slots: Vec<Option<usize>>,
    /// Per chain, its track's modulation table slot.
    chain_modulation_slots: Vec<Option<usize>>,
    /// `MAX_BLOCK` interleaved stereo frames per slot.
    buffer: Vec<f32>,
    /// Per slot, whether anything was added to it this block.
    touched: Vec<bool>,
}

impl Levels {
    /// The meters of `project`'s tracks as the graph with `chains` plays them.
    pub(crate) fn build(project: &Project, chains: &[Chain]) -> Self {
        let tracks: Vec<TrackId> = project.tracks.iter().take(MAX_METERED_TRACKS).map(|t| t.id).collect();
        let modulation_tracks: Vec<TrackId> = project.tracks.iter().take(MAX_MODULATION_TRACKS).map(|t| t.id).collect();
        let channel_of = |track: TrackId| {
            let id = project.track(track)?.channel?;
            project.channel(id)
        };
        let master = project.channels.iter().find(|c| c.role == ChannelRole::Master).map(|c| c.id);
        // A track's own gains: its volume and pan, a group's too (its pan applies once to its
        // sum, as when it is mixed), up to the next channel it plays into.
        let own = |track: TrackId| -> (f32, f32) {
            let Some(channel) = channel_of(track) else { return (0.0, 0.0) };
            let until = channel.output.or(master.filter(|&m| m != channel.id));
            // Like the audible path, apply a chain's live pan once, after its devices.
            let live_pan = chains.iter().any(|c| c.track == track && c.built_pan.is_some());
            gains_until(project, track, until, !live_pan).unwrap_or((0.0, 0.0))
        };
        let ratio = |a: f32, b: f32| if b > 0.0 && b.is_finite() { a / b } else { 0.0 };
        let mut direct = Vec::with_capacity(tracks.len());
        let mut chained = Vec::with_capacity(tracks.len());
        for &track in &tracks {
            let own = own(track);
            let mixed = match route(project, chains, track) {
                Some((0, gains)) => gains,
                _ => (0.0, 0.0),
            };
            direct.push((ratio(own.0, mixed.0), ratio(own.1, mixed.1)));
            chained.push((own.0 / CHAIN_INPUT_GAIN, own.1 / CHAIN_INPUT_GAIN));
        }
        // A group whose chain the tracks inside it play into (a bus) hears them through it.
        let is_bus = |track: TrackId| chains.iter().any(|c| c.track == track && c.is_bus);
        let parent: Vec<Option<(usize, f32)>> = tracks
            .iter()
            .map(|&track| {
                let output = channel_of(track)?.output?;
                let group = project.tracks.iter().position(|t| t.channel == Some(output))?;
                let group_track = tracks.get(group).copied()?;
                if is_bus(group_track) {
                    return None;
                }
                let volume = project.channel(output).map_or(0.0, |c| c.volume);
                let volume = if volume.is_finite() { volume.max(0.0) as f32 } else { 0.0 };
                Some((group, volume))
            })
            .collect();
        // Deepest first, so a group has every track inside it before it passes its sum on.
        let depth = |slot: usize| {
            let mut depth = 0;
            let mut next = parent.get(slot).copied().flatten();
            while let Some((up, _)) = next {
                depth += 1;
                if depth > tracks.len() {
                    break;
                }
                next = parent.get(up).copied().flatten();
            }
            depth
        };
        let mut order: Vec<usize> = (0..tracks.len()).collect();
        order.sort_by_key(|&slot| std::cmp::Reverse(depth(slot)));
        let chain_slots = chains.iter().map(|c| tracks.iter().position(|&t| t == c.track)).collect();
        let chain_modulation_slots =
            chains.iter().map(|c| modulation_tracks.iter().position(|&t| t == c.track)).collect();
        Self {
            buffer: vec![0.0; tracks.len() * MAX_BLOCK * 2],
            touched: vec![false; tracks.len()],
            tracks,
            modulation_tracks,
            direct,
            chained,
            parent,
            order,
            chain_slots,
            chain_modulation_slots,
        }
    }

    /// The track of every slot.
    pub(crate) fn tracks(&self) -> &[TrackId] {
        &self.tracks
    }

    /// Every track whose modulation feedback the monitor publishes, metered or not.
    pub(crate) fn modulation_tracks(&self) -> &[TrackId] {
        &self.modulation_tracks
    }

    /// Adds a frame of sound that a source of slot `meter` mixed into the output at `frame` of
    /// the block. Never allocates.
    pub(crate) fn add(&mut self, meter: u32, frame: usize, left: f32, right: f32) {
        let Ok(slot) = usize::try_from(meter) else { return };
        let Some(&(gain_left, gain_right)) = self.direct.get(slot) else { return };
        let at = (slot * MAX_BLOCK + frame) * 2;
        if let Some([l, r]) = self.buffer.get_mut(at..at + 2).and_then(|s| <&mut [f32; 2]>::try_from(s).ok()) {
            *l += left * gain_left;
            *r += right * gain_right;
            if let Some(touched) = self.touched.get_mut(slot) {
                *touched = true;
            }
        }
    }

    /// Measures the block of `frames` frames: adds every chain's output to its track, passes
    /// each group's tracks on to it, publishes every track to `writer` and clears the buffers
    /// for the next block. Call it once the chains have finished the block. Never allocates.
    pub(crate) fn finish(&mut self, chains: &[Chain], frames: usize, writer: &mut MeterWriter) {
        let frames = frames.min(MAX_BLOCK);
        let modulation_clock = writer.advance_modulation_clock(frames);
        for ((chain, slot), modulation_slot) in chains.iter().zip(&self.chain_slots).zip(&self.chain_modulation_slots) {
            if chain.track == TrackId::MAIN {
                publish_modulations(&writer.monitor.main_modulations, chain, modulation_clock);
            } else if let Some(modulation_slot) = modulation_slot {
                let table = if *modulation_slot < MAX_METERED_TRACKS {
                    writer.monitor.tracks.get(*modulation_slot).map(|row| &row.modulations)
                } else {
                    writer.monitor.extra_modulations.get(modulation_slot - MAX_METERED_TRACKS)
                };
                if let Some(table) = table {
                    publish_modulations(table, chain, modulation_clock);
                }
            }
            if let Some(row) = slot.and_then(|slot| writer.monitor.tracks.get(slot)) {
                publish_sample_positions(row, chain);
                let mut entries = row.readouts.iter();
                chain.readouts(&mut |device, values| {
                    let Some(entry) = entries.next() else { return };
                    for (slot, value) in entry.values.iter().zip(values) {
                        slot.store(value.to_bits(), Ordering::Relaxed);
                    }
                    entry.device.store(device, Ordering::Release);
                });
                entries.for_each(|entry| entry.device.store(0, Ordering::Release));
            }
        }
        for (chain, slot) in chains.iter().zip(&self.chain_slots) {
            let Some(slot) = *slot else { continue };
            let Some(&(gain_left, gain_right)) = self.chained.get(slot) else { continue };
            let at = slot * MAX_BLOCK * 2;
            let Some(to) = self.buffer.get_mut(at..at + frames * 2) else { continue };
            // Keep the strip local: downstream group and Main gains belong to their own meters.
            let pairs = to.as_chunks_mut::<2>().0.iter_mut().zip(chain.output(frames).as_chunks::<2>().0);
            let (left, right) = chain.pan;
            if chain.mix.is_none() && chain.live.steady() && left.steady() && right.steady() {
                let volume = chain.live.at(0);
                let gains = (gain_left * volume * left.at(0), gain_right * volume * right.at(0));
                for ([l, r], [cl, cr]) in pairs {
                    *l += cl * gains.0;
                    *r += cr * gains.1;
                }
            } else {
                for (frame, ([l, r], [cl, cr])) in pairs.enumerate() {
                    let (ll, lr) = chain.mix.as_ref().map_or((1.0, 1.0), |mix| mix.gains(frame));
                    let volume = chain.live.at(frame);
                    *l += cl * gain_left * ll * volume * left.at(frame);
                    *r += cr * gain_right * lr * volume * right.at(frame);
                }
            }
            if let Some(touched) = self.touched.get_mut(slot) {
                *touched = true;
            }
        }
        for &slot in &self.order {
            let Some(Some((group, volume))) = self.parent.get(slot).copied() else { continue };
            if !self.touched.get(slot).copied().unwrap_or(false) {
                continue;
            }
            for i in 0..frames * 2 {
                let sample = self.buffer.get(slot * MAX_BLOCK * 2 + i).copied().unwrap_or(0.0);
                if let Some(to) = self.buffer.get_mut(group * MAX_BLOCK * 2 + i) {
                    *to += sample * volume;
                }
            }
            if let Some(touched) = self.touched.get_mut(group) {
                *touched = true;
            }
        }
        for slot in 0..self.tracks.len() {
            let touched = self.touched.get_mut(slot).map(std::mem::take).unwrap_or(false);
            if !touched {
                writer.measure(MeterTarget::Track(slot), &[], frames);
                continue;
            }
            let at = slot * MAX_BLOCK * 2;
            if let Some(block) = self.buffer.get_mut(at..at + frames * 2) {
                writer.measure(MeterTarget::Track(slot), block, frames);
                block.fill(0.0);
            }
        }
    }
}

/// Publishes every active sample device of `chain`, inside groups too, into `row`'s fixed table.
/// The keys are cleared first so a device that stopped has no stale head. Never allocates.
fn publish_sample_positions(row: &Row, chain: &Chain) {
    let table = &row.sample_positions;
    let sequence = table.begin_write();
    for entry in &table.slots {
        entry.clear();
    }
    let mut next = 0usize;
    chain.visit_sample_positions(&mut |path, positions| {
        let Some(entry) = table.slots.get(next) else { return };
        entry.publish(path, positions);
        next += 1;
    });
    table.end_write(sequence);
}

/// Which meter a block is measured for.
#[derive(Debug, Clone, Copy)]
pub(crate) enum MeterTarget {
    Main,
    Track(usize),
}

/// One meter's ballistics, per channel.
#[derive(Debug, Clone, Copy, Default)]
struct Ballistics {
    peak: [f32; 2],
    /// The averaged mean square.
    mean_square: [f32; 2],
}

/// The renderer's half of the meters: the ballistics of every meter and the monitor it
/// publishes them to. Owned by the renderer; nothing else may write to the monitor's levels.
pub(crate) struct MeterWriter {
    pub(crate) monitor: Arc<MeterMonitor>,
    sample_rate: f64,
    main: Ballistics,
    tracks: Vec<Ballistics>,
    /// The block length the falls below were worked out for, and the factors themselves:
    /// how much a peak keeps and how far the mean square moves towards the block's.
    frames: usize,
    peak_keep: f32,
    rms_move: f32,
}

impl MeterWriter {
    /// Allocates: call it off the audio thread.
    pub(crate) fn new(sample_rate: u32) -> Self {
        let monitor = Arc::new(MeterMonitor::default());
        monitor.spectrum.set_rate(sample_rate);
        let history_frames = (f64::from(sample_rate.max(1)) * MODULATION_HISTORY_SECONDS).round().max(1.0) as u64;
        monitor.modulation_history_frames.store(history_frames, Ordering::Relaxed);
        Self {
            monitor,
            sample_rate: f64::from(sample_rate.max(1)),
            main: Ballistics::default(),
            tracks: vec![Ballistics::default(); MAX_METERED_TRACKS],
            frames: 0,
            peak_keep: 0.0,
            rms_move: 1.0,
        }
    }

    /// Shows the tracks of a new graph, slot by slot. A slot that now meters another track
    /// starts from silence with its clip indicator off, and no device is watched any more:
    /// the panels claim their rows again next frame. Never allocates.
    #[cfg(test)]
    pub(crate) fn assign(&mut self, tracks: &[TrackId]) {
        self.assign_with_modulations(tracks, tracks);
    }

    /// Like `MeterWriter::assign`, also assigning the modulation tables of tracks after the
    /// metered ones (the project's full track order).
    pub(crate) fn assign_with_modulations(&mut self, tracks: &[TrackId], modulation_tracks: &[TrackId]) {
        self.monitor.spectrum.clear();
        self.monitor.main_modulations.clear();
        for (slot, row) in self.monitor.tracks.iter().enumerate() {
            row.sample_positions.clear();
            row.readouts.iter().for_each(|entry| entry.device.store(0, Ordering::Relaxed));
            row.modulations.clear();
            let id = tracks.get(slot).map_or(NO_TRACK, |t| t.0);
            if row.track.load(Ordering::Relaxed) == id {
                continue;
            }
            row.track.store(id, Ordering::Relaxed);
            row.store([0.0; 2], [0.0; 2]);
            row.clipped.store(false, Ordering::Relaxed);
            if let Some(state) = self.tracks.get_mut(slot) {
                *state = Ballistics::default();
            }
        }
        for (slot, entries) in self.monitor.extra_modulations.iter().enumerate() {
            entries.clear();
            let id = modulation_tracks.get(MAX_METERED_TRACKS + slot).map_or(NO_TRACK, |t| t.0);
            self.monitor.extra_tracks[slot].store(id, Ordering::Relaxed);
        }
    }

    /// Advances the monitor's rendered-frame clock by one block and returns the new value.
    /// Never allocates.
    fn advance_modulation_clock(&mut self, frames: usize) -> u64 {
        let clock = self.monitor.modulation_clock.load(Ordering::Relaxed).saturating_add(frames as u64);
        self.monitor.modulation_clock.store(clock, Ordering::Relaxed);
        clock
    }

    /// Measures `block` (interleaved stereo; empty for silence) of `frames` frames for `meter`
    /// and publishes the result. Never allocates.
    pub(crate) fn measure(&mut self, meter: MeterTarget, block: &[f32], frames: usize) {
        if frames == 0 {
            return;
        }
        if frames != self.frames {
            let seconds = frames as f64 / self.sample_rate;
            self.frames = frames;
            self.peak_keep = 10f64.powf(-PEAK_FALL_DB_PER_SECOND * seconds / 20.0) as f32;
            self.rms_move = (1.0 - (-seconds / RMS_SECONDS).exp()) as f32;
        }
        let (peak, sum) = suhina_dsp::measurement::block_levels(block);
        let (state, row) = match meter {
            MeterTarget::Main => (&mut self.main, &self.monitor.main),
            MeterTarget::Track(slot) => match (self.tracks.get_mut(slot), self.monitor.tracks.get(slot)) {
                (Some(state), Some(row)) => (state, row),
                _ => return,
            },
        };
        let mut rms = [0.0f32; 2];
        for side in 0..2 {
            let (Some(p), Some(m), Some(&block_peak), Some(&block_sum), Some(r)) = (
                state.peak.get_mut(side),
                state.mean_square.get_mut(side),
                peak.get(side),
                sum.get(side),
                rms.get_mut(side),
            ) else {
                continue;
            };
            *p = block_peak.max(*p * self.peak_keep);
            if *p < FLOOR {
                *p = 0.0;
            }
            let block_mean = (block_sum / frames as f64) as f32;
            *m += (block_mean - *m) * self.rms_move;
            if *m < FLOOR * FLOOR {
                *m = 0.0;
            }
            // The average falls more slowly than the peak once the sound stops; the RMS level of
            // a sound is never above its peak.
            *r = m.sqrt().min(*p);
        }
        row.store(state.peak, rms);
        if peak.iter().any(|&p| p > 1.0) {
            row.clipped.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
#[path = "meters_monitor_tests.rs"]
mod sample_position_tests;
