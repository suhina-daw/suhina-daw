// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Automation of built-in and `.sd` device parameters and of a track's mixer (#395,
//! `docs/spec/automation.md`). Plug-in parameters have their own events (`plugin_params`) but
//! share the [`Envelope`].
//!
//! Lanes are turned into arrangement frames when the graph is built. While the transport runs:
//!
//! - **A built-in or `.sd` device's lane** sets its parameter at the block's first frame, at every point
//!   inside the block and at every [`STEP`] frames of the arrangement while it moves, where the
//!   value changed. The chain splits the device's block there (ADR 0004, decision 5: the host
//!   splits, the device smooths).
//! - **A mixer lane** (volume, pan, mute) gives the track's gains at every [`MIX_STEP`] frames of
//!   the arrangement, and the gain moves in a straight line between them, frame by frame, so a
//!   fader move or a mute never clicks. A track with mixer lanes runs through a chain (one with
//!   no devices when it has none), whose gains apply after its devices.
//!
//! While the transport is stopped, device parameters keep their last value and mixer lanes give
//! their value at the play start marker. The grid is the arrangement's, not the block's, so the
//! sound does not depend on the block size. Nothing here allocates after the graph is built.

use suhina_device_api::{Device, ParamKind, ParamShape, ProcessContext, Role, ShapeKind};
use suhina_model::automation::{self as model, Curve, MAX_POINTS, MUTE, PAN, Taper, VOLUME, VolumeTaper};
use suhina_model::{AutomationLane, Channel, DeviceId, Project, TrackId};

/// Frames between the values a moving lane gives (1.3 ms at 48 kHz).
pub const STEP: usize = 64;
/// Frames between the gains a mixer lane gives (a third of a millisecond at 48 kHz), fine enough
/// for a smoothed jump to be an S rather than a few straight pieces.
pub const MIX_STEP: usize = 16;
/// How long a jump of a track's volume lane takes, in seconds: an S-shaped ramp centered on the
/// jump, in the fader's position (`docs/spec/automation.md` › How the engine plays them).
pub const VOLUME_SMOOTHING: f64 = 0.0044;
/// Most built-in and `.sd` device lanes one chain plays; more are left out. An EQ saved with two
/// curves whose mode was automated alone brings 24 (docs/spec/eq.md › Projects saved with two
/// curves), and its 24 band slots have many parameters, so a chain of a few such EQs still plays
/// every lane.
const MAX_DEVICE_LANES: usize = 256;
/// Most parameter changes one block of a chain holds: each lane's at its first frame, its
/// [`STEP`]s in the longest block and up to [`MAX_LANE_POINTS`] points.
const MAX_LANE_POINTS: usize = 16;
const MAX_EVENTS: usize = MAX_DEVICE_LANES * (1 + crate::chain::MAX_BLOCK / STEP + MAX_LANE_POINTS);

/// Where a lane's values sit on the travel of their control, 0 to 1: a segment moves evenly
/// there, so what the lane draws straight is what plays (`docs/spec/automation.md` › Lanes and
/// points).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Position {
    /// The value itself: pan, plug-in parameters.
    Value,
    /// The volume fader, for a linear gain.
    Volume,
    /// A device parameter (a built-in's or a `.sd` graph's), as its knob turns.
    Param(ParamShape),
}

impl Position {
    /// What the parameter takes when the lane is at `value`: a whole-number parameter's value
    /// with its fraction cut off toward zero (`ParamInfo::played`), anything else as it is.
    fn played(&self, value: f64) -> f64 {
        match self {
            Self::Param(info) if matches!(info.kind, ShapeKind::Integer) => info.played(value),
            _ => value,
        }
    }
}

impl Taper for Position {
    fn position(&self, value: f64) -> f64 {
        match self {
            Self::Value => value,
            Self::Volume => VolumeTaper.position(value),
            Self::Param(info) => info.to_normalized(value),
        }
    }
    fn value(&self, position: f64) -> f64 {
        match self {
            Self::Value => position,
            Self::Volume => VolumeTaper.value(position),
            // A whole-number parameter moves along the line; `played` cuts the fraction off.
            Self::Param(info) if matches!(info.kind, ShapeKind::Integer) => {
                info.min + position.clamp(0.0, 1.0) * (info.max - info.min)
            }
            Self::Param(info) => info.from_normalized(position),
        }
    }
}

/// A lane in arrangement frames.
pub(crate) struct Envelope {
    points: Vec<Point>,
    stepped: bool,
    taper: Position,
}

#[derive(Debug, Clone, Copy)]
struct Point {
    frame: u64,
    value: f64,
    /// Where `value` sits on its control (`Position`).
    position: f64,
    curve: Curve,
}

impl Envelope {
    /// Whether `other` draws the same line: the same points at the same frames, with the same
    /// values and curves (#1205). Never allocates.
    pub(crate) fn same_line(&self, other: &Envelope) -> bool {
        self.stepped == other.stepped
            && self.points.len() == other.points.len()
            && self
                .points
                .iter()
                .zip(&other.points)
                .all(|(a, b)| a.frame == b.frame && a.value.to_bits() == b.value.to_bits() && a.curve == b.curve)
    }

    /// `lane` at `frames_per_beat`, moving evenly in `taper`'s position, or `None` when it is
    /// off or has no point with finite numbers. With `stepped`, each value holds until the next
    /// point (on/off and choices). Allocates.
    pub(crate) fn new(lane: &AutomationLane, frames_per_beat: f64, stepped: bool, taper: Position) -> Option<Self> {
        if !lane.enabled {
            return None;
        }
        let mut points: Vec<Point> = lane
            .points
            .iter()
            .filter(|p| p.beat.is_finite() && p.value.is_finite())
            .take(MAX_POINTS)
            .map(|p| Point {
                // A float cast saturates, so a beat far out lands at the end of time.
                frame: (p.beat.max(0.0) * frames_per_beat).round() as u64,
                value: p.value,
                position: taper.position(p.value),
                curve: p.curve.held(),
            })
            .collect();
        // Stable, so two points at one beat keep their order (a jump).
        points.sort_by_key(|p| p.frame);
        (!points.is_empty()).then_some(Self { points, stepped, taper })
    }

    /// Straight lines through `(frame, value)` points, for tests.
    #[cfg(test)]
    pub(crate) fn linear(points: &[(u64, f64)]) -> Option<Self> {
        let points: Vec<Point> = points
            .iter()
            .map(|&(frame, value)| Point { frame, value, position: value, curve: Curve::STRAIGHT })
            .collect();
        (!points.is_empty()).then_some(Self { points, stepped: false, taper: Position::Value })
    }

    /// The value at arrangement frame `time`: the first point's before it, the last's after it,
    /// along the curve of the segment between, evenly in position; at a frame with two points,
    /// the later one's. A whole-number parameter takes it with its fraction cut off toward zero.
    pub(crate) fn value_at(&self, time: u64) -> f64 {
        let after = self.points.partition_point(|p| p.frame <= time);
        let before = after.checked_sub(1).and_then(|i| self.points.get(i));
        let value = match (before, self.points.get(after)) {
            (None, next) => next.map_or(0.0, |p| p.value),
            (Some(a), None) => a.value,
            (Some(a), Some(_)) if self.stepped => a.value,
            (Some(a), Some(b)) if a.value == b.value => a.value,
            (Some(a), Some(b)) => {
                // b.frame > time >= a.frame.
                let t = (time - a.frame) as f64 / (b.frame - a.frame) as f64;
                self.taper.value(a.position + (b.position - a.position) * a.curve.shape(t))
            }
        };
        self.taper.played(value)
    }

    /// The position (`Position`) at arrangement frame `time`, as [`Self::value_at`] moves.
    fn position_at(&self, time: u64) -> f64 {
        let after = self.points.partition_point(|p| p.frame <= time);
        let before = after.checked_sub(1).and_then(|i| self.points.get(i));
        match (before, self.points.get(after)) {
            (None, next) => next.map_or(0.0, |p| p.position),
            (Some(a), None) => a.position,
            (Some(a), Some(_)) if self.stepped => a.position,
            (Some(a), Some(b)) => {
                let t = (time - a.frame) as f64 / (b.frame - a.frame) as f64;
                a.position + (b.position - a.position) * a.curve.shape(t)
            }
        }
    }

    /// The value at `time` with its jumps smoothed: each jump within half of `length` frames of
    /// `time` becomes an S-shaped ramp (smootherstep) in position, `length` frames long and
    /// centered on the jump; everything else plays as drawn. Never allocates.
    pub(crate) fn smoothed_at(&self, time: u64, length: u64) -> f64 {
        if length < 2 || self.stepped {
            return self.value_at(time);
        }
        let half = length / 2;
        let from = self.points.partition_point(|p| p.frame < time.saturating_sub(half));
        let to = self.points.partition_point(|p| p.frame <= time.saturating_add(half));
        let mut position = self.position_at(time);
        let mut moved = false;
        for i in from..to {
            let (Some(a), Some(b)) = (self.points.get(i), self.points.get(i + 1)) else { break };
            if a.frame != b.frame || a.position == b.position {
                continue;
            }
            // How far through the ramp `time` is, 0 to 1, and how far the jump has gone there.
            let start = a.frame as f64 - length as f64 / 2.0;
            let u = ((time as f64 - start) / length as f64).clamp(0.0, 1.0);
            let ramp = u * u * u * (u * (6.0 * u - 15.0) + 10.0);
            let done = if time >= a.frame { 1.0 } else { 0.0 };
            position += (b.position - a.position) * (ramp - done);
            moved = true;
        }
        if moved { self.taper.played(self.taper.value(position)) } else { self.value_at(time) }
    }

    /// The index of the first point after arrangement frame `time`.
    pub(crate) fn first_after(&self, time: u64) -> usize {
        self.points.partition_point(|p| p.frame <= time)
    }

    /// The frame of point `index`.
    pub(crate) fn frame(&self, index: usize) -> Option<u64> {
        self.points.get(index).map(|p| p.frame)
    }
}

/// Calls `emit` with the frames (from the block's start) and values of an envelope in a block
/// of `frames` frames from arrangement frame `time`: each point inside the block and every
/// [`STEP`] frames of the arrangement, at most `most` in all, and the first frame when the
/// block does not follow on from the last (`jumped`: the transport started or moved), so the
/// sound does not depend on where blocks start. `last` is the value sent before; only changes
/// are sent.
fn changes(
    envelope: &Envelope,
    time: u64,
    frames: usize,
    most: usize,
    jumped: bool,
    last: &mut f64,
    mut emit: impl FnMut(usize, f64),
) {
    let mut sent = 0;
    let mut send = |frame: usize, value: f64| {
        if value != *last {
            emit(frame, value);
            *last = value;
            return 1;
        }
        0
    };
    let step = STEP as u64;
    let on_point = time.checked_sub(1).is_some_and(|before| envelope.frame(envelope.first_after(before)) == Some(time));
    if jumped || time.is_multiple_of(step) || on_point {
        sent += send(0, envelope.value_at(time));
    }
    // The next frame of the arrangement's grid after `time`, from the block's start.
    let mut grid = usize::try_from(step - time % step).unwrap_or(STEP);
    let mut next_point = envelope.first_after(time);
    while sent < most {
        let point = envelope
            .frame(next_point)
            .map_or(usize::MAX, |f| usize::try_from(f.saturating_sub(time)).unwrap_or(usize::MAX));
        let frame = grid.min(point);
        if frame >= frames {
            break;
        }
        if grid == frame {
            grid += STEP;
        }
        while envelope.frame(next_point).is_some_and(|f| f.saturating_sub(time) <= frame as u64) {
            next_point += 1;
        }
        sent += send(frame, envelope.value_at(time.saturating_add(frame as u64)));
    }
}

/// A device parameter change at a frame of the block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DeviceChange {
    pub(crate) frame: usize,
    /// The device's index among the chain's slots, and the parameter's index.
    pub(crate) slot: usize,
    pub(crate) param: usize,
    pub(crate) value: f64,
}

struct DeviceLane {
    slot: usize,
    param: usize,
    envelope: Envelope,
    last: f64,
    /// Cumulative device latency before this lane's device, excluding the chain input.
    delay: u32,
    next: Option<u64>,
}

/// One audio effect's transport plan, even when the device has no parameter lanes.
struct DeviceTime {
    slot: usize,
    delay: u32,
    /// At most one record per frame; allocated with the graph, filled before worker dispatch.
    spans: Vec<(usize, usize, ProcessContext)>,
}

/// The effective value and clamp state of a modulated parameter: `base` and `delta` are combined
/// on its normalized travel and the result is mapped back to its unit. Returns `(value, clamp)`
/// where clamp is 0 in bounds, 1 at the minimum, 2 at the maximum.
pub(crate) fn modulated_value(shape: suhina_device_api::ParamShape, base: f64, delta: f64) -> (f64, u8) {
    let raw = shape.to_normalized(base) + delta;
    let (clamped, norm) = if raw < 0.0 {
        (1, 0.0)
    } else if raw > 1.0 {
        (2, 1.0)
    } else {
        (0, raw)
    };
    let value = match shape.kind {
        // Whole-number parameters cut their fraction toward zero; from_normalized would round it
        // first, so build the unrounded unit value and let played() cut it.
        ShapeKind::Integer => shape.min + norm * (shape.max - shape.min),
        _ => shape.from_normalized(norm),
    };
    (shape.played(value), clamped)
}

/// One LFO-modulated target parameter: its base/automated value stays here, separate from the
/// effective value sent to the device, and its last published feedback for the panel.
pub(crate) struct ModulatedParam {
    pub(crate) slot: usize,
    pub(crate) param: usize,
    pub(crate) device_id: DeviceId,
    pub(crate) shape: ParamShape,
    /// The base/automation value in the parameter's own unit.
    pub(crate) base: f64,
    /// The normalized modulation delta applied on top of `base`.
    pub(crate) delta: f64,
    /// The normalized delta for the panel's live feedback. It equals `delta` while playing,
    /// and follows the display-only waveform while the transport is stopped.
    pub(crate) feedback_delta: f64,
    /// The last effective value sent to the device, `NaN` before the first.
    pub(crate) last: f64,
    /// The last effective value in the parameter's own unit, for the panel.
    pub(crate) live: f64,
    /// 0 for in bounds, 1 clamped at the parameter minimum, 2 clamped at its maximum.
    pub(crate) clamped: u8,
    /// A base edit set from the control thread since the last block (`device.setParam`), applied
    /// as a frame-0 base change on top of the LFO delta so the device never sees the bare base
    /// while mapped. `None` when no edit waits.
    pub(crate) pending_base: Option<f64>,
}

/// Gives `list` room for at least `wanted` elements without allocating later on the audio thread.
fn reserve_capacity<T>(list: &mut Vec<T>, wanted: usize) {
    if list.capacity() < wanted {
        list.reserve_exact(wanted.saturating_sub(list.len()));
    }
}

fn device_at(slot: Option<&crate::chain::DeviceSlot>) -> Option<&dyn Device> {
    match slot? {
        crate::chain::DeviceSlot::Device(device) | crate::chain::DeviceSlot::MidiDevice(device) => {
            Some(device.as_ref())
        }
        _ => None,
    }
}

fn device_at_mut(slot: Option<&mut crate::chain::DeviceSlot>) -> Option<&mut Box<dyn Device>> {
    match slot? {
        crate::chain::DeviceSlot::Device(device) | crate::chain::DeviceSlot::MidiDevice(device) => Some(device),
        _ => None,
    }
}

/// Native parameter lanes and audio-effect contexts at each device's input time.
pub(crate) struct DeviceLanes {
    lanes: Vec<DeviceLane>,
    /// This block's automation changes, in frame order.
    block: Vec<DeviceChange>,
    /// This block's LFO modulation delta changes, in frame order.
    modulation: Vec<DeviceChange>,
    /// Parameters an LFO drives, with their base/automation values kept separate from the
    /// effective values sent to devices.
    modulated: Vec<ModulatedParam>,
    /// The block's effective parameter changes after automation and modulation are combined.
    resolved: Vec<DeviceChange>,
    resolved_ready: bool,
    times: Vec<DeviceTime>,
}

impl DeviceLanes {
    pub(crate) fn none() -> Self {
        Self {
            lanes: Vec::new(),
            block: Vec::new(),
            modulation: Vec::new(),
            modulated: Vec::new(),
            resolved: Vec::new(),
            resolved_ready: false,
            times: Vec::new(),
        }
    }

    /// Marks parameter `param` of slot `slot` as LFO-driven and records its base value (from the
    /// built device or its lane's start) and shape; returns its index among the modulated targets.
    pub(crate) fn add_modulated(
        &mut self,
        slot: usize,
        param: usize,
        device_id: DeviceId,
        shape: ParamShape,
        base: f64,
    ) -> usize {
        if let Some(index) = self.modulated.iter().position(|m| m.slot == slot && m.param == param) {
            return index;
        }
        let live = shape.played(base.clamp(shape.min, shape.max));
        self.modulated.push(ModulatedParam {
            slot,
            param,
            device_id,
            shape,
            base,
            delta: 0.0,
            feedback_delta: 0.0,
            last: f64::NAN,
            live,
            clamped: 0,
            pending_base: None,
        });
        self.modulated.len() - 1
    }

    /// Queues a base edit for modulated parameter `param` of slot `slot` (`device.setParam`):
    /// the next resolved block recomputes the effective value from the new base plus its LFO
    /// delta, even when the delta itself did not change. Returns whether the parameter is
    /// modulated, so the caller leaves the base to the modulation plan instead of writing it
    /// straight to the device. Never allocates.
    pub(crate) fn set_base(&mut self, slot: usize, param: usize, value: f64) -> bool {
        let Some(target) = self.modulated.iter_mut().find(|m| m.slot == slot && m.param == param) else {
            return false;
        };
        // An active automation lane owns the base while it plays; the lane keeps winning.
        let automated = self.lanes.iter().any(|lane| lane.slot == slot && lane.param == param);
        target.pending_base = if automated { None } else { Some(value) };
        true
    }

    /// Makes room for a block's modulation changes (at most `count`), frame-0 base edits and the
    /// resolved changes without allocating later.
    pub(crate) fn reserve_modulation(&mut self, count: usize) {
        reserve_capacity(&mut self.modulation, count);
        if !self.modulated.is_empty() {
            // Room for every pending base edit above the lanes' own maximum, so a live drag can
            // never drop its frame-0 base change in a block full of automation points.
            let block_room = if self.lanes.is_empty() {
                self.modulated.len()
            } else {
                MAX_EVENTS.saturating_add(self.modulated.len())
            };
            reserve_capacity(&mut self.block, block_room);
            let needed = count.saturating_add(block_room.max(self.block.capacity()));
            reserve_capacity(&mut self.resolved, needed);
        }
    }

    /// Clears this block's modulation changes before the modulation plan adds its own.
    pub(crate) fn clear_modulation(&mut self) {
        self.modulation.clear();
        self.resolved_ready = false;
    }

    /// Adds one normalized modulation delta change; dropped when the block's reserved room is
    /// full. Returns whether it was kept.
    pub(crate) fn push_modulation(&mut self, frame: usize, slot: usize, param: usize, delta: f64) -> bool {
        if self.modulation.len() < self.modulation.capacity() {
            self.modulation.push(DeviceChange { frame, slot, param, value: delta });
            if let Some(target) = self.modulated.iter_mut().find(|m| m.slot == slot && m.param == param) {
                target.feedback_delta = delta;
            }
            true
        } else {
            false
        }
    }

    /// Sets the normalized delta the panel's live feedback shows without sending anything to the
    /// device. Used while stopped, where the scope's display waveform sweeps the feedback while
    /// the device keeps the LFO's last output. Never allocates.
    pub(crate) fn set_modulation_feedback(&mut self, slot: usize, param: usize, delta: f64) -> bool {
        match self.modulated.iter_mut().find(|m| m.slot == slot && m.param == param) {
            Some(target) => {
                target.feedback_delta = delta;
                true
            }
            None => false,
        }
    }

    /// How many automation changes slot `slot` has in this block.
    pub(crate) fn slot_change_count(&self, slot: usize) -> usize {
        self.block.iter().filter(|change| change.slot == slot).count()
    }

    /// The `index`th automation change of slot `slot` in this block, in frame order.
    pub(crate) fn slot_change_at(&self, slot: usize, index: usize) -> Option<DeviceChange> {
        self.block.iter().filter(|change| change.slot == slot).nth(index).copied()
    }

    /// Combines this block's automation and modulation into effective values: each modulated
    /// parameter's base follows automation changes, modulation adds its normalized delta, the
    /// result is clamped to the parameter's bounds and only effective changes are sent to devices.
    /// Non-modulated automation passes through unchanged. Never allocates.
    pub(crate) fn resolve_modulation(&mut self) {
        self.resolved.clear();
        if self.modulated.is_empty() {
            self.resolved_ready = false;
            return;
        }
        let room = self.resolved.capacity();
        // Base edits from the control thread (`device.setParam`) join this block's automation
        // changes at frame 0. They run in the same pass as modulation deltas, so the effective
        // value always combines the new base with the current delta and never snaps back to a
        // stale base when the next LFO step lands.
        for target in &mut self.modulated {
            let Some(value) = target.pending_base.take() else { continue };
            if self.lanes.iter().any(|lane| lane.slot == target.slot && lane.param == target.param) {
                continue;
            }
            target.base = value;
            let (effective, _) = modulated_value(target.shape, target.base, target.delta);
            let (live, clamped) = modulated_value(target.shape, target.base, target.feedback_delta);
            target.live = live;
            target.clamped = clamped;
            if effective != target.last && self.resolved.len() < room {
                target.last = effective;
                self.resolved.push(DeviceChange { frame: 0, slot: target.slot, param: target.param, value: effective });
            }
        }
        // The modulation plan emits mapping by mapping, so its changes arrive as sorted runs.
        // An in-place unstable sort joins them in O(n log n) without allocating; changes at one
        // frame target different parameters (one source per target), so their order is immaterial.
        self.modulation.sort_unstable_by_key(|change| change.frame);
        let (mut a, mut m) = (0usize, 0usize);
        while a < self.block.len() || m < self.modulation.len() {
            let next_a = self.block.get(a).copied();
            let next_m = self.modulation.get(m).copied();
            let take_automation = match (next_a, next_m) {
                (Some(auto), Some(modu)) => auto.frame <= modu.frame,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            let change = if take_automation {
                let Some(change) = next_a else { break };
                a += 1;
                change
            } else {
                let Some(change) = next_m else { break };
                m += 1;
                change
            };
            if let Some(target) = self.modulated.iter_mut().find(|t| t.slot == change.slot && t.param == change.param) {
                if take_automation {
                    target.base = change.value;
                } else {
                    target.delta = change.value;
                }
                let (effective, _) = modulated_value(target.shape, target.base, target.delta);
                let (live, clamped) = modulated_value(target.shape, target.base, target.feedback_delta);
                target.live = live;
                target.clamped = clamped;
                if effective != target.last && self.resolved.len() < room {
                    target.last = effective;
                    self.resolved.push(DeviceChange {
                        frame: change.frame,
                        slot: change.slot,
                        param: change.param,
                        value: effective,
                    });
                }
            } else if take_automation && self.resolved.len() < room {
                self.resolved.push(change);
            }
        }
        // Live feedback can move without a target change (the display-only stopped sweep), so
        // refresh every modulated target from its base and feedback delta.
        for target in &mut self.modulated {
            let (live, clamped) = modulated_value(target.shape, target.base, target.feedback_delta);
            target.live = live;
            target.clamped = clamped;
        }
        self.resolved_ready = true;
    }

    /// Carries the modulated bases of surviving native targets across a graph swap and restores
    /// the base of a parameter whose LFO mapping was removed while its lane kept covering it.
    /// Never allocates.
    pub(crate) fn adopt_modulation(
        &mut self,
        old: &Self,
        slots: &mut [crate::chain::DeviceSlot],
        device_ids: &[DeviceId],
    ) {
        let lanes = &self.lanes;
        for target in &mut self.modulated {
            let automated = lanes.iter().any(|lane| lane.slot == target.slot && lane.param == target.param);
            let previous = old.modulated.iter().find(|m| m.device_id == target.device_id && m.param == target.param);
            // A target that kept its modulation keeps its last applied delta too, so a graph swap
            // while stopped does not step it to another value.
            if let Some(previous) = previous {
                target.delta = previous.delta;
                target.feedback_delta = previous.feedback_delta;
            }
            // A parameter with a lane is left untouched by `Chain::settle`, so its running base is
            // the pre-edit held value rather than the project's stored or arrangement-start value.
            if !automated {
                // A changed project base (an undo or another edit) needs an effective event even
                // though the mapping's applied delta is retained and no modulation change is sent.
                if let Some(previous) = previous
                    && previous.base != target.base
                {
                    target.pending_base = Some(target.base);
                }
                continue;
            }
            if let Some(previous) = previous {
                target.base = previous.base;
            } else if let Some(device) = device_at(slots.get(target.slot))
                && let Some(value) = device.param(target.param)
            {
                target.base = value;
            }
            target.live = target.shape.played(target.base.clamp(target.shape.min, target.shape.max));
        }
        for previous in &old.modulated {
            if self.modulated.iter().any(|m| m.device_id == previous.device_id && m.param == previous.param) {
                continue;
            }
            let Some(slot) = device_ids.iter().position(|id| *id == previous.device_id) else { continue };
            if !lanes.iter().any(|lane| lane.slot == slot && lane.param == previous.param) {
                continue;
            }
            if let Some(device) = device_at_mut(slots.get_mut(slot)) {
                device.set_param(
                    previous.param,
                    previous.shape.played(previous.base.clamp(previous.shape.min, previous.shape.max)),
                );
            }
        }
    }

    /// Calls `visit` with each modulated target's device id, parameter index, live displayed
    /// value, normalized modulation delta, clamp state (0 none, 1 minimum, 2 maximum) and the
    /// last effective value actually sent (for native targets, the same as the displayed value).
    pub(crate) fn modulation_values(&self, visit: &mut dyn FnMut(DeviceId, usize, f32, f32, u8, f64)) {
        for target in &self.modulated {
            visit(
                target.device_id,
                target.param,
                target.live as f32,
                target.feedback_delta as f32,
                target.clamped,
                target.live,
            );
        }
    }

    /// Adds the lanes of the device in slot `slot`, matched to its parameters by id (a lane of
    /// an unknown parameter is left out). Allocates.
    pub(crate) fn add(&mut self, slot: usize, device: &dyn Device, lanes: &[AutomationLane], frames_per_beat: f64) {
        let info = device.info();
        // Instruments and MIDI effects still follow their source-time events. Move their
        // contexts only with the future event-alignment work, not independently of notes.
        if info.role == Role::Effect && !self.times.iter().any(|time| time.slot == slot) {
            self.times.push(DeviceTime { slot, delay: 0, spans: Vec::with_capacity(crate::chain::MAX_BLOCK) });
        }
        for lane in lanes {
            let Some(param) = info.param_index(&lane.param) else { continue };
            let Some(parameter) = info.params.get(param) else { continue };
            if !parameter.automatable {
                continue;
            }
            if self.lanes.len() >= MAX_DEVICE_LANES || self.lanes.iter().any(|l| l.slot == slot && l.param == param) {
                continue;
            }
            let stepped = matches!(parameter.kind, ParamKind::Toggle | ParamKind::Choice(_));
            if let Some(envelope) = Envelope::new(lane, frames_per_beat, stepped, Position::Param(parameter.shape())) {
                self.lanes.push(DeviceLane { slot, param, envelope, last: f64::NAN, delay: 0, next: None });
            }
        }
        if self.block.capacity() < MAX_EVENTS && !self.lanes.is_empty() {
            self.block.reserve_exact(MAX_EVENTS);
        }
    }

    /// Makes room for a slot at `slot`: the lanes of that slot and the ones after it move up
    /// one.
    pub(crate) fn insert_slot(&mut self, slot: usize) {
        for time in self.times.iter_mut().filter(|time| time.slot >= slot) {
            time.slot += 1;
        }
        for lane in self.lanes.iter_mut().filter(|l| l.slot >= slot) {
            lane.slot += 1;
        }
    }

    /// Ensures slot `slot` has a transport-time plan, for an effect or a hosted plug-in target
    /// whose input time modulation follows.
    pub(crate) fn add_time(&mut self, slot: usize) {
        if !self.times.iter().any(|time| time.slot == slot) {
            self.times.push(DeviceTime { slot, delay: 0, spans: Vec::with_capacity(crate::chain::MAX_BLOCK) });
        }
    }

    /// Set the latency before this device while building its chain or branch.
    pub(crate) fn delay_slot(&mut self, slot: usize, delay: u32) {
        for time in self.times.iter_mut().filter(|time| time.slot == slot) {
            time.delay = delay;
        }
        for lane in self.lanes.iter_mut().filter(|lane| lane.slot == slot) {
            lane.delay = delay;
        }
    }

    /// A group's outer chain contributes this much latency to every lane inside it.
    pub(crate) fn add_delay(&mut self, delay: u32) {
        for time in &mut self.times {
            time.delay = time.delay.saturating_add(delay);
        }
        for lane in &mut self.lanes {
            lane.delay = lane.delay.saturating_add(delay);
        }
    }

    /// How many historical transport spans slot `slot` has for this block.
    pub(crate) fn span_count(&self, slot: usize) -> usize {
        self.times.iter().find(|time| time.slot == slot).map_or(0, |time| time.spans.len())
    }

    /// The `index`th historical transport span of slot `slot`: block frames and context.
    pub(crate) fn span_at(&self, slot: usize, index: usize) -> Option<(usize, usize, ProcessContext)> {
        self.times.iter().find(|time| time.slot == slot).and_then(|time| time.spans.get(index)).copied()
    }

    /// Drops the previous block's transport spans before a new block starts.
    pub(crate) fn clear_spans(&mut self) {
        for time in &mut self.times {
            time.spans.clear();
        }
    }

    /// Whether parameter `param` of slot `slot` follows a lane.
    pub(crate) fn covers(&self, slot: usize, param: usize) -> bool {
        self.lanes.iter().any(|l| l.slot == slot && l.param == param)
            || self.modulated.iter().any(|m| m.slot == slot && m.param == param)
    }

    /// The value of parameter `param` of slot `slot` at arrangement frame 0, when it follows a
    /// lane: where a fresh device starts.
    pub(crate) fn initial(&self, slot: usize, param: usize) -> Option<f64> {
        self.lanes.iter().find(|l| l.slot == slot && l.param == param).map(|l| l.envelope.value_at(0))
    }

    /// Plans the changes of a block of `frames` frames from arrangement frame `time` (`None`
    /// while the transport is stopped: none). Never allocates.
    #[cfg(test)]
    pub(crate) fn plan(&mut self, time: Option<u64>, frames: usize) {
        self.plan_spans(|_| {
            std::iter::once(crate::plugin::AutomationSpan {
                offset: 0,
                frames,
                time,
                parked: 0,
                advancing: time.is_some(),
            })
        });
    }

    /// Plans each lane at its own device's input time, including the chain's incoming sum.
    pub(crate) fn plan_delayed(&mut self, songs: &crate::plugin::SongHistory, input: u32, frames: usize) {
        for time in &mut self.times {
            time.spans.clear();
            for (span, context) in songs.contexts(input.saturating_add(time.delay), frames) {
                if time.spans.len() < time.spans.capacity() {
                    time.spans.push((span.offset, span.offset + span.frames, context));
                }
            }
        }
        self.plan_spans(|delay| songs.spans(input.saturating_add(delay), frames));
    }

    /// Context at `frame` and the next historical boundary, capped by `end`. An unplanned
    /// device (including an instrument) uses the current block's source-time context.
    pub(crate) fn context_span(
        &self,
        slot: usize,
        frame: usize,
        end: usize,
        fallback: &ProcessContext,
        sample_rate: f64,
    ) -> (ProcessContext, usize) {
        let planned = self.times.iter().find(|time| time.slot == slot).and_then(|time| {
            let after = time.spans.partition_point(|(from, _, _)| *from <= frame);
            after.checked_sub(1).and_then(|i| time.spans.get(i)).filter(|(_, to, _)| frame < *to)
        });
        let (from, to, mut context) = planned.copied().unwrap_or((0, end, *fallback));
        if context.playing {
            context.beat += frame.saturating_sub(from) as f64 * context.tempo / (60.0 * sample_rate);
        }
        (context, to.min(end))
    }

    /// Whether this slot has an audio-effect transport plan. Instruments keep their existing
    /// source-time event context until their events and contexts can be aligned together.
    pub(crate) fn has_context(&self, slot: usize) -> bool {
        self.times.iter().any(|time| time.slot == slot)
    }

    fn plan_spans<I: Iterator<Item = crate::plugin::AutomationSpan>>(&mut self, spans: impl Fn(u32) -> I) {
        let Self { lanes, block, modulation, resolved_ready, .. } = self;
        block.clear();
        modulation.clear();
        *resolved_ready = false;
        let room = block.capacity();
        for lane in lanes.iter_mut() {
            let DeviceLane { slot, param, envelope, last, delay, next } = lane;
            for span in spans(*delay) {
                let Some(time) = span.time else {
                    *next = None;
                    continue;
                };
                let jumped = *next != Some(time);
                *next = Some(time.saturating_add(if span.advancing { span.frames as u64 } else { 0 }));
                let frames = if span.advancing { span.frames } else { span.frames.min(1) };
                let most = 1 + frames / STEP + MAX_LANE_POINTS;
                changes(envelope, time, frames, most, jumped, last, |frame, value| {
                    if block.len() < room {
                        block.push(DeviceChange { frame: span.offset + frame, slot: *slot, param: *param, value });
                    }
                });
            }
        }
        // In frame order, keeping the order at one frame. An insertion sort: no allocation.
        for i in 1..block.len() {
            let mut j = i;
            while j > 0 && block.get(j - 1).zip(block.get(j)).is_some_and(|(a, b)| a.frame > b.frame) {
                block.swap(j - 1, j);
                j -= 1;
            }
        }
    }

    /// The changes of slot `slot` in the block's frames `from..to`, in frame order: its
    /// automation and modulation changes merged.
    pub(crate) fn changes(&self, slot: usize, from: usize, to: usize) -> Changes<'_> {
        Changes {
            automation: &self.block,
            modulation: &self.modulation,
            resolved: &self.resolved,
            resolved_ready: self.resolved_ready,
            slot,
            from,
            to,
            next_automation: 0,
            next_modulation: 0,
            next_resolved: 0,
        }
    }
}

/// The automation and modulation changes of one slot in a run of frames, merged in frame order.
pub(crate) struct Changes<'a> {
    automation: &'a [DeviceChange],
    modulation: &'a [DeviceChange],
    resolved: &'a [DeviceChange],
    resolved_ready: bool,
    slot: usize,
    from: usize,
    to: usize,
    next_automation: usize,
    next_modulation: usize,
    next_resolved: usize,
}

impl Changes<'_> {
    fn next_in<'a>(
        changes: &'a [DeviceChange],
        next: &mut usize,
        slot: usize,
        from: usize,
        to: usize,
    ) -> Option<&'a DeviceChange> {
        while let Some(change) = changes.get(*next) {
            if change.slot == slot && change.frame >= from && change.frame < to {
                return Some(change);
            }
            *next += 1;
        }
        None
    }
}

impl<'a> Iterator for Changes<'a> {
    type Item = &'a DeviceChange;

    fn next(&mut self) -> Option<Self::Item> {
        if self.resolved_ready {
            let change = Self::next_in(self.resolved, &mut self.next_resolved, self.slot, self.from, self.to)?;
            self.next_resolved += 1;
            return Some(change);
        }
        let automation = Self::next_in(self.automation, &mut self.next_automation, self.slot, self.from, self.to);
        let modulation = Self::next_in(self.modulation, &mut self.next_modulation, self.slot, self.from, self.to);
        match (automation, modulation) {
            (Some(a), Some(m)) if m.frame < a.frame => {
                self.next_modulation += 1;
                Some(m)
            }
            (Some(a), _) => {
                self.next_automation += 1;
                Some(a)
            }
            (None, Some(m)) => {
                self.next_modulation += 1;
                Some(m)
            }
            (None, None) => None,
        }
    }
}

/// The gains of a track whose mixer follows lanes: the gains the rest of its way applies (its
/// own channel's automated parameters at their neutral values: volume 1, centered, not muted),
/// scaled frame by frame by the lanes.
///
/// The lanes are read at the time of the audio they scale, from the blocks played
/// ([`crate::plugin::SongHistory`]), as device lanes are (`docs/spec/plugin-delay-compensation.md`):
/// a loop's wrap, a jump or a stop inside a delayed block keeps its place in it.
pub(crate) struct MixLanes {
    curves: MixCurves,
    /// This block's factors for the chain's output, after its latency compensation delay,
    /// interleaved left and right per frame.
    gains: Vec<f32>,
    /// This block's factors at the fader itself, right after the chain's devices, for what is
    /// taken there before the compensation delay (a key's post-fader tap).
    fader: Vec<f32>,
    /// This block's mute factor at the fader, one value a frame: 0 while the mute lane is on,
    /// interpolated over the same brief ramp as the other lanes.
    mute: Vec<f32>,
}

/// The lanes of one channel's mixer, in arrangement frames.
struct MixCurves {
    volume: Option<Envelope>,
    /// How many frames a jump of the volume is smoothed over ([`VOLUME_SMOOTHING`]).
    smoothing: u64,
    pan: Option<Envelope>,
    mute: Option<Envelope>,
    /// Whether the pan applies (not on a group's bus, as for a group without lanes).
    pan_applies: bool,
}

impl MixLanes {
    /// Whether a lane carries the pan: the pan knob is then the lane's, not live.
    pub(crate) fn has_pan(&self) -> bool {
        self.curves.pan.is_some()
    }

    /// The lanes of `channel` at `frames_per_beat` and `sample_rate`; `None` when none plays.
    /// Allocates.
    pub(crate) fn new(channel: &Channel, frames_per_beat: f64, pan_applies: bool, sample_rate: f64) -> Option<Self> {
        let lane = |param: &str, stepped: bool, taper: Position| {
            channel.lane(param).and_then(|lane| Envelope::new(lane, frames_per_beat, stepped, taper))
        };
        let volume = lane(VOLUME, false, Position::Volume);
        // A soloed track is heard whatever its mute says, its mute lane too.
        let mute = if channel.solo { None } else { lane(MUTE, true, Position::Value) };
        let pan = lane(PAN, false, Position::Value);
        if volume.is_none() && pan.is_none() && mute.is_none() {
            return None;
        }
        let smoothing = (VOLUME_SMOOTHING * sample_rate).round();
        let smoothing = if smoothing.is_finite() && smoothing >= 0.0 { smoothing as u64 } else { 0 };
        Some(Self {
            curves: MixCurves { volume, smoothing, pan, mute, pan_applies },
            gains: vec![1.0; crate::chain::MAX_BLOCK * 2],
            fader: vec![1.0; crate::chain::MAX_BLOCK * 2],
            mute: vec![1.0; crate::chain::MAX_BLOCK],
        })
    }

    /// Fills the factors of a block of `frames` frames: at the fader, for the audio `fader`
    /// frames behind the block's source time (the chain's input latency and its devices'), and
    /// at the output, `output` frames behind it (the compensation delay added after the
    /// fader). Each span of the delayed audio is read at its own place in the arrangement and
    /// with its own running state: a stopped span holds the lanes' value where the transport
    /// stood, and the pre-roll before arrangement zero holds the value at zero. Never
    /// allocates.
    pub(crate) fn plan(&mut self, songs: &crate::plugin::SongHistory, fader: u32, output: u32, frames: usize) {
        let frames = frames.min(self.gains.len() / 2);
        let Self { curves, gains, fader: at_fader, mute: at_fader_mute } = self;
        curves.fill(gains, songs.spans(output, frames));
        curves.fill_mute(at_fader_mute, songs.spans(fader, frames));
        if fader == output {
            let end = (frames * 2).min(gains.len()).min(at_fader.len());
            if let (Some(to), Some(from)) = (at_fader.get_mut(..end), gains.get(..end)) {
                to.copy_from_slice(from);
            }
        } else {
            curves.fill(at_fader, songs.spans(fader, frames));
        }
    }

    /// Fills both sets of factors of a block of `frames` frames from arrangement frame `time`,
    /// as [`MixCurves::fill_span`] does, for tests of the lanes' shape.
    #[cfg(test)]
    pub(crate) fn plan_at(&mut self, time: u64, frames: usize, running: bool) {
        let frames = frames.min(self.gains.len() / 2);
        self.curves.fill_span(&mut self.gains, 0, frames, time, running);
        self.curves.fill_span(&mut self.fader, 0, frames, time, running);
        self.curves.fill_mute_span(&mut self.mute, 0, frames, time, running);
    }

    /// The output's factors of frame `frame` of the block.
    pub(crate) fn gains(&self, frame: usize) -> (f32, f32) {
        pair(&self.gains, frame)
    }

    /// Whether the mute lane silences frame `frame` at the fader, as a smooth factor.
    pub(crate) fn mute_gains(&self, frame: usize) -> f32 {
        self.mute.get(frame).copied().unwrap_or(1.0)
    }

    /// The fader's factors of frame `frame` of the block, before the compensation delay.
    pub(crate) fn fader_gains(&self, frame: usize) -> (f32, f32) {
        pair(&self.fader, frame)
    }
}

/// The left and right factors of frame `frame` in interleaved `gains`.
fn pair(gains: &[f32], frame: usize) -> (f32, f32) {
    match gains.get(frame * 2..frame * 2 + 2) {
        Some(&[l, r]) => (l, r),
        _ => (0.0, 0.0),
    }
}

impl MixCurves {
    /// Fills `gains` span by span: a playing span from its place in the arrangement on, a
    /// stopped one at the place the transport stood, the pre-roll at zero. Never allocates.
    fn fill(&self, gains: &mut [f32], spans: impl Iterator<Item = crate::plugin::AutomationSpan>) {
        for span in spans {
            let (time, running) = match span.time {
                Some(time) => (time, span.advancing),
                None => (span.parked, false),
            };
            self.fill_span(gains, span.offset, span.frames, time, running);
        }
    }

    /// The left and right factors at arrangement frame `time`.
    fn factors(&self, time: u64) -> (f32, f32) {
        let value = |envelope: &Option<Envelope>| envelope.as_ref().map(|e| e.value_at(time));
        if value(&self.mute).is_some_and(|m| m >= 0.5) {
            return (0.0, 0.0);
        }
        let volume =
            self.volume.as_ref().map_or(1.0, |e| e.smoothed_at(time, self.smoothing).clamp(0.0, model::MAX_VOLUME));
        let (left, right) = match value(&self.pan).filter(|_| self.pan_applies) {
            // Equal power, relative to the center the rest of the gains were taken at.
            Some(pan) => {
                let (left, right) = suhina_dsp::pan::gains(pan);
                (left * std::f64::consts::SQRT_2, right * std::f64::consts::SQRT_2)
            }
            None => (1.0, 1.0),
        };
        ((volume * left) as f32, (volume * right) as f32)
    }

    /// Fills frames `offset..offset + frames` of `gains` from arrangement frame `time`: at every
    /// [`MIX_STEP`] frames of the arrangement the lanes' value, in a straight line between, so a
    /// frame's factor depends on its time only. When the span does not run (`running` false:
    /// stopped, or the pre-roll before arrangement zero), every frame gets the factor at
    /// `time`. Never allocates.
    fn fill_span(&self, gains: &mut [f32], offset: usize, frames: usize, time: u64, running: bool) {
        let step = MIX_STEP as u64;
        let mut frame = 0usize;
        while frame < frames {
            let at = if running { time.saturating_add(frame as u64) } else { time };
            let grid = at - at % step;
            let (a, b) = (self.factors(grid), self.factors(grid.saturating_add(step)));
            let until =
                if running { frame.saturating_add(MIX_STEP - (at % step) as usize).min(frames) } else { frames };
            for f in frame..until {
                let t = if running { time.saturating_add(f as u64) } else { time };
                let x = t.saturating_sub(grid) as f32 / MIX_STEP as f32;
                let i = (offset + f) * 2;
                if let Some([l, r]) = gains.get_mut(i..i + 2).and_then(|s| <&mut [f32; 2]>::try_from(s).ok()) {
                    *l = a.0 + (b.0 - a.0) * x;
                    *r = a.1 + (b.1 - a.1) * x;
                }
            }
            frame = until.max(frame + 1);
        }
    }

    /// Fills the mute factor of frames `offset..offset + frames` from arrangement frame `time`.
    /// The mute is a step, so every frame reads its own value rather than interpolating.
    fn fill_mute(&self, mute: &mut [f32], spans: impl Iterator<Item = crate::plugin::AutomationSpan>) {
        for span in spans {
            let (time, running) = match span.time {
                Some(time) => (time, span.advancing),
                None => (span.parked, false),
            };
            self.fill_mute_span(mute, span.offset, span.frames, time, running);
        }
    }

    fn fill_mute_span(&self, mute: &mut [f32], offset: usize, frames: usize, time: u64, running: bool) {
        let step = MIX_STEP as u64;
        let start = offset.min(mute.len());
        let end = offset.saturating_add(frames).min(mute.len());
        let mut frame = start;
        while frame < end {
            let at = if running { time.saturating_add((frame - start) as u64) } else { time };
            let grid = at - at % step;
            let a = self.mute_factor(grid);
            let b = self.mute_factor(grid.saturating_add(step));
            let until = if running { frame.saturating_add(MIX_STEP - (at % step) as usize).min(end) } else { end };
            for f in frame..until {
                let t = if running { time.saturating_add((f - start) as u64) } else { time };
                let x = t.saturating_sub(grid) as f32 / MIX_STEP as f32;
                if let Some(slot) = mute.get_mut(f) {
                    *slot = a + (b - a) * x;
                }
            }
            frame = until.max(frame + 1);
        }
    }

    fn mute_factor(&self, time: u64) -> f32 {
        if self.mute.as_ref().is_some_and(|envelope| envelope.value_at(time) >= 0.5) { 0.0 } else { 1.0 }
    }
}

/// Whether `track`'s own channel has a mixer lane that plays.
pub(crate) fn mixer_automated(project: &Project, track: TrackId) -> bool {
    channel_of(project, track).is_some_and(|c| c.automation.iter().any(|l| l.enabled && !l.points.is_empty()))
}

pub(crate) fn channel_of(project: &Project, track: TrackId) -> Option<&Channel> {
    let id = project.track(track)?.channel?;
    project.channel(id)
}

/// `project` with every mixer parameter that follows a lane at its neutral value (volume 1,
/// centered, not muted), so the graph is built with the lanes' tracks heard and their gains
/// applied after their chains; `None` when no lane plays (the project as it is). Every channel
/// counts, the main one too (its lanes play after its chain, #687). Allocates.
pub(crate) fn neutral(project: &Project) -> Option<Project> {
    // The main channel's lanes play after its chain (#687), so it is built neutral as well.
    let automated = |c: &Channel| model::MIXER_PARAMS.iter().any(|p| c.automated(p));
    if !project.channels.iter().any(automated) {
        return None;
    }
    let mut out = project.clone();
    for channel in out.channels.iter_mut().filter(|c| automated(c)) {
        if channel.automated(VOLUME) {
            channel.volume = 1.0;
        }
        if channel.automated(PAN) {
            channel.pan = 0.0;
        }
        if channel.automated(MUTE) {
            channel.mute = false;
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "automation_tests.rs"]
mod tests;
