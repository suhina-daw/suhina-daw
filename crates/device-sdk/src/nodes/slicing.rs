// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Slice index selection; region maps and PCM stay in prepared resources.
use super::{NodeInfo, PortInfo};
use crate::{NodeKind, ProcessContext, native_node::NativeNode};
use suhina_device_api::NoteEvent;
pub(crate) const KEY_TO_SLICE: NodeInfo = NodeInfo {
    kind: "key_to_slice",
    name: "KeyToSlice",
    rust_variant: "KeyToSlice",
    inputs: &[
        PortInfo { name: "key", default: Some(60.0), unit: "signal" },
        PortInfo { name: "root", default: Some(60.0), unit: "signal" },
        PortInfo { name: "count", default: Some(16.0), unit: "signal" },
        PortInfo { name: "wrap", default: Some(0.0), unit: "signal" },
    ],
    outputs: &["out", "left", "right"],
    description: "Key-to-index mapping with optional wrap.",
    configuration: "see slicing contracts",
    example: r#"{"kind":"key_to_slice"}"#,
};
pub(crate) const SLICE_SEQUENCE: NodeInfo = NodeInfo {
    kind: "slice_sequence",
    name: "SliceSequence",
    rust_variant: "SliceSequence",
    inputs: &[
        PortInfo { name: "count", default: Some(16.0), unit: "signal" },
        PortInfo { name: "trigger", default: Some(0.0), unit: "signal" },
        PortInfo { name: "step", default: Some(1.0), unit: "signal" },
        PortInfo { name: "start", default: Some(0.0), unit: "signal" },
        PortInfo { name: "events", default: Some(0.0), unit: "midi" },
    ],
    outputs: &["out", "left", "right"],
    description: "Signed slice sequence advanced by triggers or note-ons.",
    configuration: "see slicing contracts",
    example: r#"{"kind":"slice_sequence"}"#,
};
pub(crate) const RANDOM_SLICE: NodeInfo = NodeInfo {
    kind: "random_slice",
    name: "RandomSlice",
    rust_variant: "RandomSlice",
    inputs: &[
        PortInfo { name: "count", default: Some(16.0), unit: "signal" },
        PortInfo { name: "trigger", default: Some(0.0), unit: "signal" },
        PortInfo { name: "events", default: Some(0.0), unit: "midi" },
    ],
    outputs: &["out", "left", "right"],
    description: "Seeded random slice index, bounded by count.",
    configuration: "see slicing contracts",
    example: r#"{"kind":"random_slice","seed":1}"#,
};

struct Kernel {
    kind: NodeKind,
    initial: u32,
    seed: u32,
    current: i32,
    started: bool,
    trigger: bool,
    note: bool,
}
pub(crate) fn prepare(kind: &NodeKind) -> Option<Box<dyn NativeNode>> {
    if !matches!(kind, NodeKind::KeyToSlice | NodeKind::SliceSequence | NodeKind::RandomSlice { .. }) {
        return None;
    }
    let seed = if let NodeKind::RandomSlice { seed } = kind { *seed } else { 0 };
    Some(Box::new(Kernel {
        kind: kind.clone(),
        initial: seed,
        seed,
        current: -1,
        started: false,
        trigger: false,
        note: false,
    }))
}
impl NativeNode for Kernel {
    fn prepare_block(&mut self, _: &ProcessContext) {}
    fn process(&mut self, inputs: [&[f32]; 5], output: &mut [f32]) {
        for (frame, pair) in output.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let x: [f64; 5] = std::array::from_fn(|p| {
                let v = inputs[p].get(frame * 2).copied().unwrap_or(0.);
                if v.is_finite() { f64::from(v) } else { 0. }
            });
            let value = if matches!(self.kind, NodeKind::KeyToSlice) {
                let count = x[2].clamp(0., 4096.).floor() as i32;
                let index = (x[0] - x[1]).round().clamp(-8192., 8192.) as i32;
                if count <= 0 {
                    -1
                } else if x[3] > 0. {
                    index.rem_euclid(count)
                } else if (0..count).contains(&index) {
                    index
                } else {
                    -1
                }
            } else {
                let count = x[0].clamp(0., 4096.).floor() as i32;
                let trigger = x[1] > 0.;
                let fire = self.note || (trigger && !self.trigger);
                self.trigger = trigger;
                self.note = false;
                if count <= 0 {
                    self.current = -1;
                } else if fire {
                    self.current = if matches!(self.kind, NodeKind::RandomSlice { .. }) {
                        (((super::random::bipolar(&mut self.seed) + 1.) * 0.5 * f64::from(count)).floor() as i32)
                            .min(count - 1)
                    } else if self.started {
                        (self.current + x[2].round().clamp(-4096., 4096.) as i32).rem_euclid(count)
                    } else {
                        (x[3].round().clamp(-4096., 4096.) as i32).rem_euclid(count)
                    };
                    self.started = true;
                } else if self.current >= count {
                    self.current = self.current.rem_euclid(count);
                }
                self.current
            };
            *pair = [value as f32; 2];
        }
    }
    fn event(&mut self, event: NoteEvent) {
        if matches!(super::events::normalized(event), Some(NoteEvent::On { .. })) {
            self.note = true;
        }
    }
    fn reset(&mut self) {
        self.seed = self.initial;
        self.current = -1;
        self.started = false;
        self.trigger = false;
        self.note = false;
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// Seconds between two readings of a source's level.
const HOP: f64 = 0.005;
/// A rise is measured over the loudest level in this many seconds before it: longer than the
/// cycle of the lowest note (20 Hz), so a held note never rises.
const LOOKBACK: f64 = 0.05;
/// The shortest time between two hits, and from a hit to the source region's edges.
const MIN_GAP: f64 = 0.05;
/// A hit's start is where the rises before it fall under this share of its own: smaller ones
/// belong to something slower under it, such as a fade.
const ONSET_SHARE: f64 = 0.1;
/// The bands a source's hits are looked for in, low and high edge in Hz (0: none).
const BANDS: [(f64, f64); 4] = [(0., 200.), (200., 1200.), (1200., 5000.), (5000., 0.)];

/// A band's filter state and its peak in the current reading.
#[derive(Default, Clone)]
struct Band {
    high_pass: f64,
    low_pass: f64,
    high: f64,
    low: f64,
    peak: f64,
}

/// Levels this many decibels under the source's loudest are silence: no hit starts there.
const SILENCE: f64 = -45.;

fn decibels(level: f64) -> f64 {
    20. * level.max(1e-9).log10()
}

/// Source analysis happens on loading, never on the audio thread.
#[derive(Clone)]
pub struct SliceAnalysis {
    attacks: [(f64, f64); 127],
}
impl Default for SliceAnalysis {
    fn default() -> Self {
        Self { attacks: [(1., 0.); 127] }
    }
}
impl SliceAnalysis {
    /// Identity of a candidate before applying user corrections.
    pub fn identity(p: &[f64], frames: usize, rate: f64, point: f64) -> i64 {
        let value = |i: usize, default| p.get(i).copied().unwrap_or(default);
        match value(60, 0.) as u8 {
            1 => {
                let division = crate::sample_axis::SampleAxis::division(
                    value(88, 3.) as usize,
                    value(91, 4.),
                    value(92, 1.) as usize,
                );
                crate::sample_axis::SampleAxis::new(frames, rate, value(83, 0.), value(85, 0.))
                    .map_or(0, |axis| (axis.beat(point) / division).round() as i64)
            }
            2 => (point * value(89, 16.).round().clamp(1., 128.)).round() as i64,
            _ => (point * frames as f64).round() as i64,
        }
    }

    /// Merge prepared corrections without allocating; only points inside the trim are emitted.
    pub fn edited_points<'a>(
        &self,
        p: &[f64],
        frames: usize,
        rate: f64,
        tempo: f64,
        edits: &'a suhina_device_api::sample_edits::SampleEdits,
    ) -> EditedPoints<'a> {
        let start = p.get(1).copied().unwrap_or(0.);
        let end = p.get(2).copied().unwrap_or(1.);
        let method = p.get(60).copied().unwrap_or(0.) as u8;
        let mut automatic = self.points(p, frames, rate, tempo);
        for point in &mut automatic {
            if method == 3
                || *point <= start
                || *point >= end
                || edits.excludes(method, Self::identity(p, frames, rate, *point))
            {
                *point = end;
            }
        }
        automatic.sort_unstable_by(f64::total_cmp);
        EditedPoints {
            automatic,
            pins: edits.pins(),
            auto_index: 0,
            pin_index: edits.pins().partition_point(|point| *point <= start),
            end,
            last: start,
        }
    }
    /// Finds the hits in a source: where its level rises clearly over the loudest it was in the
    /// moment before, in any of four bands (`BANDS`), so a new chord or a hat over a held bass
    /// counts as well as a louder hit. A band's level is its peak in each `HOP`, and a rise is
    /// measured against the loudest of the last `LOOKBACK` seconds, which holds a whole cycle of
    /// the lowest note, so the cycles of a low note or a decaying tail never read as hits. A hit's
    /// strength is the sum of its bands' rises; only one hit is kept in `MIN_GAP`, and nothing
    /// near silence counts.
    pub fn new(source: &[f32], channels: usize, rate: f64) -> Self {
        let mut result = Self::default();
        let channels = channels.max(1);
        let frames = source.len() / channels;
        if frames == 0 || !(rate.is_finite() && rate > 0.) {
            return result;
        }
        let hop = ((rate * HOP) as usize).max(1);
        let pole = |hz: f64| if hz > 0. { (-std::f64::consts::TAU * hz / rate).exp() } else { 0. };
        // Each band: a one-pole high-pass at its low edge and low-pass at its high edge.
        // Filtered per channel: a hit in opposite phase on the two sides is no quieter for it.
        let start: Vec<Band> = BANDS
            .iter()
            .map(|&(low, high)| Band { high_pass: pole(low), low_pass: pole(high), ..Band::default() })
            .collect();
        let mut bands: Vec<Vec<Band>> = vec![start; channels];
        let mut levels: Vec<Vec<f64>> = BANDS.iter().map(|_| Vec::with_capacity(frames / hop + 1)).collect();
        let mut previous = vec![0f64; channels];
        let mut flush = |bands: &mut [Vec<Band>]| {
            for (b, level) in levels.iter_mut().enumerate() {
                let mut peak = 0f64;
                for band in bands.iter_mut().filter_map(|channel| channel.get_mut(b)) {
                    peak = peak.max(band.peak);
                    band.peak = 0.;
                }
                level.push(decibels(peak));
            }
        };
        for (i, frame) in source.chunks(channels).enumerate() {
            for ((sample, last), channel) in frame.iter().zip(&mut previous).zip(&mut bands) {
                let x = if sample.is_finite() { f64::from(*sample) } else { 0. };
                for band in channel {
                    let high = if band.high_pass > 0. { x - *last + band.high_pass * band.high } else { x };
                    band.high = high;
                    band.low =
                        if band.low_pass > 0. { (1. - band.low_pass) * high + band.low_pass * band.low } else { high };
                    band.peak = band.peak.max(band.low.abs());
                }
                *last = x;
            }
            if (i + 1) % hop == 0 {
                flush(&mut bands);
            }
        }
        // The last, shorter hop counts too: a rise can end in it.
        if !frames.is_multiple_of(hop) {
            flush(&mut bands);
        }
        let floor = levels.iter().flatten().copied().fold(f64::NEG_INFINITY, f64::max) + SILENCE;
        let lookback = ((rate * LOOKBACK) as usize / hop).max(1);
        let count = levels.first().map_or(0, Vec::len);
        let rises: Vec<f64> = (0..count)
            .map(|n| {
                levels
                    .iter()
                    .map(|band| {
                        let now = band.get(n).copied().unwrap_or(f64::NEG_INFINITY);
                        let before = band
                            .get(n.saturating_sub(lookback)..n)
                            .unwrap_or_default()
                            .iter()
                            .copied()
                            .fold(f64::NEG_INFINITY, f64::max);
                        if n == 0 || now < floor { 0. } else { (now - before.max(floor + SILENCE)).max(0.) }
                    })
                    .sum()
            })
            .collect();
        let gap = ((rate * MIN_GAP) as usize / hop).max(1);
        for (n, &rise) in rises.iter().enumerate() {
            let around = rises.get(n.saturating_sub(gap)..(n + gap + 1).min(rises.len())).unwrap_or_default();
            // The strongest rise near it, the first of equal ones.
            let strongest = around.iter().enumerate().all(|(i, &other)| {
                let at = n.saturating_sub(gap) + i;
                other < rise || (other == rise && at >= n)
            });
            if rise <= 0. || !strongest {
                continue;
            }
            // The hit starts where the level began to rise, one step before it, at most the gap
            // back: two hits over one long rise keep a boundary each.
            let mut first = n;
            while first > 0 && n - first < gap && rises.get(first - 1).is_some_and(|r| *r >= rise * ONSET_SHARE) {
                first -= 1;
            }
            let at = first.saturating_sub(1).saturating_mul(hop) as f64 / frames as f64;
            if let Some(slot) = result.attacks.iter_mut().min_by(|a, b| a.1.total_cmp(&b.1))
                && rise > slot.1
            {
                *slot = (at, rise);
            }
        }
        result
    }
    pub fn points(&self, p: &[f64], frames: usize, rate: f64, tempo: f64) -> [f64; 129] {
        let value = |i: usize, default| p.get(i).copied().unwrap_or(default);
        let start = value(1, 0.);
        let end = value(2, 1.);
        let sensitivity = value(59, 0.5).clamp(0., 1.);
        let mut points = [end; 129];
        points[0] = start;
        let mut n = 1;
        let mut add = |point: f64| {
            if point > start && point < end && n < 128 {
                points[n] = point;
                n += 1;
            }
        };
        match value(60, 0.) as u8 {
            0 => {
                // Sensitivity sets how many decibels a hit's bands must rise together: 40 at none,
                // 13.75 at half, 5 at full.
                let needed = 5. + 35. * (1. - sensitivity).powi(2);
                let near = MIN_GAP * rate / frames.max(1) as f64;
                for &(point, rise) in &self.attacks {
                    if rise >= needed && point - start >= near && end - point >= near {
                        add(point);
                    }
                }
            }
            1 => {
                let beats = [4., 2., 1., 0.5, 0.25, 0.125];
                let beat = beats.get((sensitivity * 5.).round() as usize).copied().unwrap_or(1.);
                if value(0, 0.) == 2. {
                    if let Some(axis) = crate::sample_axis::SampleAxis::new(frames, rate, value(83, 0.), value(85, 0.))
                    {
                        let division = crate::sample_axis::SampleAxis::division(
                            value(88, 3.) as usize,
                            value(91, 4.),
                            value(92, 1.) as usize,
                        );
                        let first = (axis.beat(start) / division).floor() + 1.;
                        for i in 0..127 {
                            add(axis.point((first + f64::from(i)) * division));
                        }
                    }
                } else {
                    // Saved legacy playback retains its project-tempo slicing behavior.
                    let step = beat * 60. / tempo.max(1.) * rate / frames.max(1) as f64;
                    for i in 1..128 {
                        add(start + i as f64 * step);
                    }
                }
            }
            2 => {
                let count = if value(0, 0.) == 2. {
                    value(89, 16.).round().clamp(1., 128.) as usize
                } else {
                    1 + (sensitivity * 31.).round() as usize
                };
                for i in 1..count {
                    add(if value(0, 0.) == 2. {
                        i as f64 / count as f64
                    } else {
                        start + (end - start) * i as f64 / count as f64
                    });
                }
            }
            _ => {
                for i in 61..77 {
                    add(value(i, 1.));
                }
            }
        }
        points.sort_unstable_by(f64::total_cmp);
        let mut unique = [end; 129];
        let mut count = 0;
        for point in points {
            if count == 0 || unique[count - 1] != point {
                unique[count] = point;
                count += 1;
            }
        }
        unique
    }
}

pub struct EditedPoints<'a> {
    automatic: [f64; 129],
    pins: &'a [f64],
    auto_index: usize,
    pin_index: usize,
    end: f64,
    last: f64,
}
impl Iterator for EditedPoints<'_> {
    type Item = f64;
    fn next(&mut self) -> Option<f64> {
        loop {
            let automatic = self.automatic.get(self.auto_index).copied().unwrap_or(self.end);
            let pinned = self.pins.get(self.pin_index).copied().unwrap_or(self.end);
            let point = automatic.min(pinned);
            if point >= self.end {
                return None;
            }
            if automatic <= pinned {
                self.auto_index += 1;
            }
            if pinned <= automatic {
                self.pin_index += 1;
            }
            if point > self.last {
                self.last = point;
                return Some(point);
            }
        }
    }
}

#[cfg(test)]
#[path = "slicing_tests.rs"]
mod tests;
