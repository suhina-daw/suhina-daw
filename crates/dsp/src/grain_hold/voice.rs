// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The generator of a grain hold (`docs/spec/instrument-grain-hold.md` › How it plays): grains of
//! the material chosen where the pitch curve runs on, every harmonic resynthesized from the
//! assembled level and stereo phase on the assembled pitch, plus the assembled residual.
//!
//! [`Prepared`] and [`Generator::new`] allocate (off the audio thread); starting a note and
//! generating do not, and never panic.

use std::f64::consts::TAU;
use std::sync::Arc;

use super::{
    CHOICES, CROSSFADE_SECONDS, GRAIN_SECONDS, GrainHold, HOP_SECONDS, LEVEL_STEP_DB, MAX_PARTIALS, SPACING_SECONDS,
};
use crate::continuation::math::{C, Rng};

/// Control frames per second of the output.
const CONTROL_HZ: f64 = 300.0;
/// How much the output ring holds ahead, for a release splice to look at.
const RING_SECONDS: f64 = 0.35;
/// A partial above this share of the output rate is silent.
const PARTIAL_LIMIT: f64 = 0.48;
/// The harmonic count a transposed note takes at most, as a share of the output rate.
const COUNT_LIMIT: f64 = 0.46;
/// The vibrato depth control's time constant.
const DEPTH_TAU: f64 = 0.6;
/// A grain may start where its mean level is within this of the median grain's, in dB: the
/// held part's first moments after the attack are louder or still rising, and a grain from
/// there is heard as the note starting again.
const LEVEL_TOLERANCE_DB: f64 = 2.0;
/// How much a dB of level difference weighs in a match against a cent of pitch difference.
const LEVEL_WEIGHT: f64 = 4.0;
/// Grains just heard are not chosen again: the last this many, within a hop of their start.
const RECENT: usize = 3;

/// The material dequantized for playing at one output rate, shared by a player's generators.
#[derive(Debug)]
pub struct Prepared {
    rate: f64,
    f0: f64,
    frame_rate: f64,
    recording_rate: f64,
    channels: usize,
    harmonics: usize,
    frames: usize,
    /// Where the join lies in the material, in frames.
    join_frame: f64,
    cents: Vec<f32>,
    feature: Vec<f32>,
    /// Frames a grain may start at.
    candidates: Vec<u32>,
    /// The mid's total level per frame, in dB.
    level: Vec<f32>,
    start_phase: Vec<f32>,
    /// Per channel, harmonic and frame: dB, and the stereo phasor (empty for one channel).
    levels: Vec<f32>,
    phasors: Vec<[f32; 2]>,
    /// Per channel, at the recording's rate.
    residual: Vec<f32>,
    samples: usize,
    /// Output samples of a control frame, the time between grains and the crossfade.
    control: usize,
    hop: usize,
    crossfade: usize,
    /// The same in frames of the material.
    grain_frames: f64,
    hop_frames: f64,
    crossfade_points: usize,
    spacing_frames: f64,
}

impl Prepared {
    pub fn new(hold: &GrainHold, rate: f64) -> Self {
        let rate = if rate.is_finite() && rate > 0.0 { rate } else { 48_000.0 };
        let frame_rate = f64::from(hold.frame_rate).max(1.0);
        let frames = hold.frames;
        let grain_frames = GRAIN_SECONDS * frame_rate;
        let last_start = frames as f64 - 1.0 - grain_frames;
        let mut candidates: Vec<u32> = (0..frames)
            .filter(|&f| (f as f64) <= last_start && hold.eligible.get(f).copied() == Some(1))
            .map(|f| f as u32)
            .collect();
        if candidates.is_empty() {
            candidates = (0..frames).filter(|&f| (f as f64) <= last_start).map(|f| f as u32).collect();
        }
        if candidates.is_empty() {
            candidates.push(0);
        }
        let levels: Vec<f32> = hold.levels.iter().map(|l| (f64::from(*l) * LEVEL_STEP_DB) as f32).collect();
        let level = total_level(&levels, hold.channels, hold.harmonics, frames);
        let candidates = level_candidates(candidates, &level, grain_frames);
        let phasors = hold
            .phases
            .iter()
            .map(|p| {
                let angle = f64::from(*p) / 32767.0 * std::f64::consts::PI;
                [angle.cos() as f32, angle.sin() as f32]
            })
            .collect();
        let samples = hold.residual_samples();
        let residual = hold
            .residual
            .iter()
            .enumerate()
            .map(|(i, r)| f32::from(*r) * hold.residual_scale.get(i / samples.max(1)).copied().unwrap_or(0.0))
            .collect();
        let seconds = |s: f64| ((s * rate).round() as usize).max(1);
        Self {
            rate,
            f0: f64::from(hold.f0),
            frame_rate,
            recording_rate: f64::from(hold.recording_rate),
            channels: hold.channels,
            harmonics: hold.harmonics,
            frames,
            join_frame: (f64::from(hold.join) - f64::from(hold.material_start)) * frame_rate,
            cents: hold.cents.clone(),
            feature: hold.feature.clone(),
            candidates,
            level,
            start_phase: hold.start_phase.clone(),
            levels,
            phasors,
            residual,
            samples,
            control: seconds(1.0 / CONTROL_HZ),
            hop: seconds(HOP_SECONDS),
            crossfade: seconds(CROSSFADE_SECONDS),
            grain_frames,
            hop_frames: HOP_SECONDS * frame_rate,
            crossfade_points: ((CROSSFADE_SECONDS * frame_rate).round() as usize).max(2),
            spacing_frames: SPACING_SECONDS * frame_rate,
        }
    }

    /// A per-frame value at a fractional frame, linearly interpolated, clamped to the material.
    fn lerp(values: &[f32], position: f64) -> f64 {
        let last = values.len().saturating_sub(1);
        let p = if position.is_finite() { position.clamp(0.0, last as f64) } else { 0.0 };
        let i = p as usize;
        let f = p - i as f64;
        let a = f64::from(values.get(i).copied().unwrap_or(0.0));
        let b = f64::from(values.get((i + 1).min(last)).copied().unwrap_or(0.0));
        a + (b - a) * f
    }

    fn path(&self, channel: usize, harmonic: usize) -> &[f32] {
        let start = (channel * self.harmonics + harmonic) * self.frames;
        self.levels.get(start..start + self.frames).unwrap_or(&[])
    }

    fn phasor(&self, channel: usize, harmonic: usize, position: f64) -> C {
        if self.channels < 2 {
            return C::new(1.0, 0.0);
        }
        let start = (channel * self.harmonics + harmonic) * self.frames;
        let Some(path) = self.phasors.get(start..start + self.frames) else { return C::new(1.0, 0.0) };
        let last = self.frames.saturating_sub(1);
        let p = if position.is_finite() { position.clamp(0.0, last as f64) } else { 0.0 };
        let i = p as usize;
        let f = p - i as f64;
        let a = path.get(i).copied().unwrap_or([1.0, 0.0]);
        let b = path.get((i + 1).min(last)).copied().unwrap_or(a);
        let mix = |x: f32, y: f32| f64::from(x) + (f64::from(y) - f64::from(x)) * f;
        C::new(mix(a[0], b[0]), mix(a[1], b[1]))
    }

    fn residual_at(&self, channel: usize, frame_position: f64) -> f64 {
        let channel = channel.min(self.channels.saturating_sub(1));
        let start = channel * self.samples;
        let Some(signal) = self.residual.get(start..start + self.samples) else { return 0.0 };
        let p = frame_position / self.frame_rate * self.recording_rate;
        if p.is_nan() || p < 0.0 {
            return 0.0;
        }
        let i = p as usize;
        let f = p - i as f64;
        let (Some(a), Some(b)) = (signal.get(i), signal.get(i + 1).or(signal.get(i))) else { return 0.0 };
        f64::from(*a) + (f64::from(*b) - f64::from(*a)) * f
    }
}

/// The two grains heard at a moment: the outgoing (or only) grain's material position, the
/// incoming one's and its weight, in frames.
#[derive(Debug, Clone, Copy)]
struct At {
    a: f64,
    b: f64,
    w: f64,
}

/// Per output harmonic: the source harmonics its level comes from, their weight, the nearest's
/// stereo phase, its start phase.
struct Plan {
    count: usize,
    low: [u16; MAX_PARTIALS],
    high: [u16; MAX_PARTIALS],
    weight: [f32; MAX_PARTIALS],
    nearest: [u16; MAX_PARTIALS],
    start: [f32; MAX_PARTIALS],
}

/// Plays one note's grain hold.
pub struct Generator {
    prepared: Arc<Prepared>,
    active: bool,
    rng: Rng,
    /// The note's key ratio, the pitch ratio on top, and the vibrato depth (played and target).
    ratio: f64,
    pitch_ratio: f64,
    depth: f64,
    depth_target: f64,
    /// Output samples since the join.
    time: u64,
    /// Grain starts in material frames, by grain index modulo 4, and the last grain chosen.
    starts: [f64; 4],
    chosen: u64,
    /// The starts of the last grains chosen, most recent first.
    recent: [f64; RECENT],
    /// The pitch track's phase from the join (mod 2 pi) and the frequency at the last frame's end.
    theta: f64,
    frequency: f64,
    plan: Box<Plan>,
    /// Per harmonic: complex levels per channel at the last frame's end.
    coef: Box<[[C; 2]; MAX_PARTIALS]>,
    next_coef: Box<[[C; 2]; MAX_PARTIALS]>,
    /// The candidates' match costs.
    costs: Vec<f32>,
    /// Output `[mid, side]` produced ahead.
    ring: Vec<[f32; 2]>,
    head: usize,
    len: usize,
}

impl Generator {
    pub fn new(prepared: &Arc<Prepared>) -> Self {
        let ring = ((RING_SECONDS * prepared.rate) as usize).saturating_add(2 * prepared.control);
        Self {
            prepared: Arc::clone(prepared),
            active: false,
            rng: Rng::new(1),
            ratio: 1.0,
            pitch_ratio: 1.0,
            depth: 1.0,
            depth_target: 1.0,
            time: 0,
            starts: [0.0; 4],
            chosen: 0,
            recent: [f64::NAN; RECENT],
            theta: 0.0,
            frequency: 0.0,
            plan: Box::new(Plan {
                count: 0,
                low: [0; MAX_PARTIALS],
                high: [0; MAX_PARTIALS],
                weight: [0.0; MAX_PARTIALS],
                nearest: [0; MAX_PARTIALS],
                start: [0.0; MAX_PARTIALS],
            }),
            coef: Box::new([[C::ZERO; 2]; MAX_PARTIALS]),
            next_coef: Box::new([[C::ZERO; 2]; MAX_PARTIALS]),
            costs: vec![0.0; prepared.candidates.len()],
            ring: vec![[0.0; 2]; ring.max(1)],
            head: 0,
            len: 0,
        }
    }

    /// Starts a note `ratio` times the recording's pitch at the join. Allocation-free.
    pub fn start(&mut self, ratio: f64, seed: u64) {
        let p = Arc::clone(&self.prepared);
        let ratio = if ratio.is_finite() && ratio > 0.0 { ratio.clamp(1.0 / 64.0, 64.0) } else { 1.0 };
        self.active = true;
        self.rng = Rng::new(seed);
        self.ratio = ratio;
        self.pitch_ratio = 1.0;
        self.depth = 1.0;
        self.time = 0;
        self.chosen = 0;
        self.recent = [f64::NAN; RECENT];
        self.theta = 0.0;
        self.head = 0;
        self.len = 0;
        let h = p.harmonics as f64;
        let by_rate = (COUNT_LIMIT * p.rate / (p.f0 * ratio)).floor();
        let plan = &mut self.plan;
        plan.count = (by_rate.min((h / ratio).floor()).max(1.0) as usize).min(MAX_PARTIALS);
        for k in 0..plan.count {
            // Harmonic k + 1 takes the level of the fractional harmonic (k + 1) r.
            let u = ((k + 1) as f64 * ratio).clamp(1.0, h);
            let low = (u.floor() as usize).clamp(1, p.harmonics);
            let high = (low + 1).min(p.harmonics);
            let near = (u.round() as usize).clamp(1, p.harmonics);
            if let (Some(l), Some(hi), Some(w), Some(n), Some(s)) = (
                plan.low.get_mut(k),
                plan.high.get_mut(k),
                plan.weight.get_mut(k),
                plan.nearest.get_mut(k),
                plan.start.get_mut(k),
            ) {
                *l = (low - 1) as u16;
                *hi = (high - 1) as u16;
                *w = (u - low as f64) as f32;
                *n = (near - 1) as u16;
                *s = p.start_phase.get(k).copied().unwrap_or(0.0);
            }
        }
        // The first grain: at the join, or matched before it when too little follows.
        let first = if p.join_frame + p.grain_frames <= p.frames as f64 - 1.0 {
            p.join_frame
        } else {
            let points = p.crossfade_points as f64;
            self.choose(p.join_frame - points, -(p.crossfade_points as i64))
        };
        self.starts = [first; 4];
        self.remember(first);
        let at = self.at(0);
        self.frequency = self.frequency_at(at);
        coefficients(&p, &self.plan, self.frequency, at, &mut self.coef);
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn stop(&mut self) {
        self.active = false;
    }

    /// Output samples of a control frame.
    pub fn control_samples(&self) -> usize {
        self.prepared.control
    }

    /// What the note's pitch is moved by on top of its key (the wheel, the LFO, a glide).
    pub fn set_pitch_ratio(&mut self, ratio: f64) {
        if ratio.is_finite() && ratio > 0.0 {
            self.pitch_ratio = ratio.clamp(1.0 / 64.0, 64.0);
        }
    }

    /// The vibrato depth as a factor of the recorded, 0..4, reached with a 0.6 s time constant.
    pub fn set_vibrato(&mut self, depth: f64) {
        if depth.is_finite() {
            self.depth_target = depth.clamp(0.0, 4.0);
        }
    }

    /// The next output sample, `[mid, side]`.
    pub fn next_sample(&mut self) -> [f32; 2] {
        if !self.active {
            return [0.0; 2];
        }
        if self.len == 0 {
            self.produce_frame();
        }
        let Some(value) = self.ring.get(self.head).copied() else { return [0.0; 2] };
        self.head = (self.head + 1) % self.ring.len().max(1);
        self.len = self.len.saturating_sub(1);
        value
    }

    /// The next `out.len()` mid samples (as many as the ring holds), without consuming them.
    pub fn upcoming(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        if !self.active {
            return;
        }
        let capacity = self.ring.len();
        let wanted = out.len().min(capacity.saturating_sub(self.prepared.control));
        while self.len < wanted {
            self.produce_frame();
        }
        for (i, slot) in out.iter_mut().enumerate().take(wanted) {
            if let Some(v) = self.ring.get((self.head + i) % capacity.max(1)) {
                *slot = v[0];
            }
        }
    }

    /// The two grains heard `time` output samples after the join.
    fn at(&self, time: u64) -> At {
        let p = &self.prepared;
        let hop = p.hop as u64;
        let g = time / hop.max(1);
        let offset = time - g * hop;
        let material = |grain: u64, offset: u64| {
            self.starts.get((grain % 4) as usize).copied().unwrap_or(0.0) + offset as f64 / p.rate * p.frame_rate
        };
        if g >= 1 && (offset as usize) < p.crossfade {
            At {
                a: material(g - 1, offset + hop),
                b: material(g, offset),
                w: offset as f64 / p.crossfade.max(1) as f64,
            }
        } else {
            let at = material(g, offset);
            At { a: at, b: at, w: 0.0 }
        }
    }

    /// Chooses the grains up to the one heard at `time`.
    fn choose_through(&mut self, time: u64) {
        let g = time / (self.prepared.hop as u64).max(1);
        while self.chosen < g {
            let previous = self.starts.get((self.chosen % 4) as usize).copied().unwrap_or(0.0);
            let next = self.choose(previous + self.prepared.hop_frames, 0);
            self.chosen += 1;
            if let Some(slot) = self.starts.get_mut((self.chosen % 4) as usize) {
                *slot = next;
            }
            self.remember(next);
        }
    }

    fn remember(&mut self, start: f64) {
        self.recent.rotate_right(1);
        if let Some(first) = self.recent.first_mut() {
            *first = start;
        }
    }

    /// One of the best candidates whose pitch and level from `offset` frames on match those read
    /// from `from` on, over the crossfade's points, leaving out the grains just heard (unless
    /// that leaves none); drawn with the note's seed.
    fn choose(&mut self, from: f64, offset: i64) -> f64 {
        let p = Arc::clone(&self.prepared);
        let points = p.crossfade_points;
        let recent = self.recent;
        let mut open = 0;
        for (cost, &candidate) in self.costs.iter_mut().zip(&p.candidates) {
            let begin = i64::from(candidate) + offset;
            if begin < 0 {
                *cost = f32::INFINITY;
                continue;
            }
            let mut sum = 0.0;
            for i in 0..points {
                let pitch = Prepared::lerp(&p.feature, from + i as f64)
                    - f64::from(p.feature.get(begin as usize + i).copied().unwrap_or(0.0));
                let level = Prepared::lerp(&p.level, from + i as f64)
                    - f64::from(p.level.get(begin as usize + i).copied().unwrap_or(0.0));
                sum += pitch * pitch + LEVEL_WEIGHT * level * level;
            }
            *cost = (sum / points as f64) as f32;
            // The natural continuation is never "just heard"; a grain that starts within a hop
            // of one just played would repeat it.
            let candidate = f64::from(candidate);
            let natural = offset == 0 && (candidate - from).abs() < 1.0;
            let repeat = recent.iter().any(|r| (candidate - r).abs() < p.hop_frames);
            if repeat && !natural {
                *cost = -*cost - 1.0;
            } else {
                open += 1;
            }
        }
        // Grains just heard stay out while any other is open; otherwise they come back.
        for cost in &mut self.costs {
            if *cost < 0.0 {
                *cost = if open > 0 { f32::INFINITY } else { -*cost - 1.0 };
            }
        }
        let mut picked = [0usize; CHOICES];
        let mut count = 0;
        while count < CHOICES {
            let mut best: Option<(usize, f32)> = None;
            for (i, (&cost, &candidate)) in self.costs.iter().zip(&p.candidates).enumerate() {
                if !cost.is_finite() {
                    continue;
                }
                let far = picked.iter().take(count).all(|&j| {
                    p.candidates
                        .get(j)
                        .is_some_and(|&other| (f64::from(candidate) - f64::from(other)).abs() >= p.spacing_frames)
                });
                if far && best.is_none_or(|(_, b)| cost < b) {
                    best = Some((i, cost));
                }
            }
            let Some((index, _)) = best else { break };
            if let Some(slot) = picked.get_mut(count) {
                *slot = index;
            }
            count += 1;
        }
        if count == 0 {
            return p.candidates.first().map_or(0.0, |c| f64::from(*c));
        }
        let draw = ((self.rng.uniform() * count as f64) as usize).min(count - 1);
        picked.get(draw).and_then(|&i| p.candidates.get(i)).map_or(0.0, |c| f64::from(*c))
    }

    /// The assembled cents at a moment.
    fn cents_at(&self, at: At) -> f64 {
        let p = &self.prepared;
        let a = Prepared::lerp(&p.cents, at.a);
        let b = Prepared::lerp(&p.cents, at.b);
        a + (b - a) * at.w
    }

    fn frequency_at(&self, at: At) -> f64 {
        let cents = self.cents_at(at) * self.depth;
        self.prepared.f0 * self.ratio * self.pitch_ratio * (cents / 1200.0).exp2()
    }

    /// Generates one control frame into the ring.
    fn produce_frame(&mut self) {
        let p = Arc::clone(&self.prepared);
        let n = p.control;
        if self.len + n > self.ring.len() {
            return;
        }
        let end = self.time + n as u64;
        self.choose_through(end);
        let alpha = 1.0 - (-(n as f64) / (DEPTH_TAU * p.rate)).exp();
        self.depth += (self.depth_target - self.depth) * alpha;
        let at_end = self.at(end);
        let f_end = self.frequency_at(at_end);
        let previous_frequency = self.frequency;
        self.frequency = f_end;
        coefficients(&p, &self.plan, f_end, at_end, &mut self.next_coef);
        let count = self.plan.count;
        // A constant phase step within the frame, set exactly at its start.
        let step = TAU * (previous_frequency + f_end) / 2.0 / p.rate;
        let base = C::cis(self.theta);
        let rotate = C::cis(step);
        let inv = 1.0 / n as f64;
        let stereo = p.channels == 2;
        let mut z = base;
        let mut zs = [C::ZERO; MAX_PARTIALS];
        let mut rs = [C::ZERO; MAX_PARTIALS];
        let mut r = rotate;
        for k in 0..count {
            if let (Some(zk), Some(rk)) = (zs.get_mut(k), rs.get_mut(k)) {
                *zk = z;
                *rk = r;
            }
            z = z * base;
            r = r * rotate;
        }
        for i in 0..n {
            let t = self.time + i as u64;
            let at = self.at(t);
            let mut out = [0.0_f64; 2];
            for c in 0..p.channels {
                let a = p.residual_at(c, at.a);
                let b = p.residual_at(c, at.b);
                if let Some(o) = out.get_mut(c) {
                    *o = a * (1.0 - at.w).sqrt() + b * at.w.sqrt();
                }
            }
            let f = i as f64 * inv;
            for k in 0..count {
                let (Some(zk), Some(rk), Some(c0), Some(c1)) =
                    (zs.get_mut(k), rs.get(k), self.coef.get(k), self.next_coef.get(k))
                else {
                    continue;
                };
                let l = c0[0].scale(1.0 - f) + c1[0].scale(f);
                out[0] += l.re * zk.re - l.im * zk.im;
                if stereo {
                    let r = c0[1].scale(1.0 - f) + c1[1].scale(f);
                    out[1] += r.re * zk.re - r.im * zk.im;
                }
                *zk = *zk * *rk;
            }
            if !stereo {
                out[1] = out[0];
            }
            let mid = (out[0] + out[1]) / 2.0;
            let side = (out[0] - out[1]) / 2.0;
            let slot = (self.head + self.len) % self.ring.len().max(1);
            if let Some(s) = self.ring.get_mut(slot) {
                *s = [finite(mid), finite(side)];
            }
            self.len += 1;
        }
        self.theta = (self.theta + step * n as f64).rem_euclid(TAU);
        self.time = end;
        std::mem::swap(&mut self.coef, &mut self.next_coef);
    }
}

/// Every output harmonic's complex level per channel at a moment, at `frequency` Hz.
fn coefficients(p: &Prepared, plan: &Plan, frequency: f64, at: At, out: &mut [[C; 2]; MAX_PARTIALS]) {
    let limit = PARTIAL_LIMIT * p.rate;
    for k in 0..plan.count {
        let (Some(&low), Some(&high), Some(&w), Some(&near), Some(&start), Some(slot)) = (
            plan.low.get(k),
            plan.high.get(k),
            plan.weight.get(k),
            plan.nearest.get(k),
            plan.start.get(k),
            out.get_mut(k),
        ) else {
            continue;
        };
        if (k + 1) as f64 * frequency > limit {
            *slot = [C::ZERO; 2];
            continue;
        }
        let (low, high, near, w) = (usize::from(low), usize::from(high), usize::from(near), f64::from(w));
        let turn = C::cis(f64::from(start));
        for (channel, value) in slot.iter_mut().enumerate().take(p.channels) {
            let db = |position: f64| {
                let l = Prepared::lerp(p.path(channel, low), position);
                let h = Prepared::lerp(p.path(channel, high), position);
                l + (h - l) * w
            };
            let (da, db_) = (db(at.a), db(at.b));
            let level = da + (db_ - da) * at.w;
            let ua = p.phasor(channel, near, at.a);
            let ub = p.phasor(channel, near, at.b);
            let u = ua.scale(1.0 - at.w) + ub.scale(at.w);
            let norm = u.abs();
            let u = if norm > 1e-12 { u.scale(1.0 / norm) } else { C::new(1.0, 0.0) };
            *value = (u * turn).scale(10f64.powf(level / 20.0)).finite();
        }
    }
}

/// The mid's total level per frame, in dB: the power of every harmonic of every channel.
fn total_level(levels: &[f32], channels: usize, harmonics: usize, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|n| {
            let power: f64 = (0..channels * harmonics)
                .map(|path| 10f64.powf(f64::from(levels.get(path * frames + n).copied().unwrap_or(-127.0)) / 10.0))
                .sum::<f64>()
                / channels.max(1) as f64;
            (10.0 * power.max(1e-30).log10()) as f32
        })
        .collect()
}

/// Of `candidates`, those whose mean level over a grain is within [`LEVEL_TOLERANCE_DB`] of the
/// median of those means; all of them when that leaves fewer than [`CHOICES`].
fn level_candidates(candidates: Vec<u32>, level: &[f32], grain_frames: f64) -> Vec<u32> {
    let grain = (grain_frames.round() as usize).max(1);
    let mean = |c: u32| {
        let c = c as usize;
        let window = level.get(c..(c + grain).min(level.len())).unwrap_or(&[]);
        window.iter().map(|v| f64::from(*v)).sum::<f64>() / window.len().max(1) as f64
    };
    let mut means: Vec<f64> = candidates.iter().map(|c| mean(*c)).collect();
    means.sort_by(f64::total_cmp);
    let Some(median) = means.get(means.len() / 2).copied() else { return candidates };
    let kept: Vec<u32> =
        candidates.iter().copied().filter(|c| (mean(*c) - median).abs() <= LEVEL_TOLERANCE_DB).collect();
    if kept.len() >= CHOICES { kept } else { candidates }
}

fn finite(value: f64) -> f32 {
    if value.is_finite() { value.clamp(-64.0, 64.0) as f32 } else { 0.0 }
}

#[cfg(test)]
#[path = "voice_tests.rs"]
mod tests;
