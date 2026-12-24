// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Plug-in parameters from the engine (#109): the values a project sets on a plug-in device,
//! values set while it plays (`device.setParam`), and its automation lanes, turned into
//! parameter events at their frames in the block a plug-in slot hands over (ADR 0006,
//! decision 3), so automation is sample-accurate where the format allows.
//!
//! Each block a slot plans its events once ([`SlotParams::plan_delayed`]), before any of the block
//! runs, and hands each span it runs the ones that fall in it ([`SlotParams::span`]). Nothing
//! here allocates after the graph is built.
//!
//! - **Set values** (the project's `Device::params`, by the plug-in's parameter id) go at the
//!   start of the first blocks a processor runs, [`BASE_PER_BLOCK`] a block, and again after a
//!   processor is replaced (a restart), over the state the plug-in loaded.
//! - **A value set while playing** goes at the start of the next block.
//! - **A lane** sends its value at the start of every block while the transport runs (so a
//!   jump or a loop lands at once), then, inside the block, a value at every point and every
//!   [`RAMP_STEP`] frames while it moves. A VST3 plug-in ramps between the values itself; a
//!   CLAP plug-in gets them as steps. While the transport is stopped a lane sends its value at
//!   the playhead when the playhead moves or the lanes change, so the plug-in's editor shows what
//!   plays there (#1205); otherwise it sends nothing. A processor that starts (the project
//!   opened, a restart) keeps the state it was given until then: opening a project changes
//!   nothing in its plug-ins.

use suhina_device_api::ParamShape;
use suhina_model::{Device, DeviceId, DeviceParam};

use crate::automation::{Envelope, Position, modulated_value};

/// A parameter value for a plug-in at a frame of the block it goes with, in the plug-in's own
/// range (a VST3 plug-in's normalized, a CLAP plug-in's plain): automation, or a value set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamEvent {
    pub frame: usize,
    pub id: u32,
    pub value: f64,
}

/// Most parameter events one block of a slot carries. Span starts have priority over extra
/// lane points; when even the required values do not fit, later ones are dropped.
pub const MAX_BLOCK_PARAMS: usize = 512;
/// Frames between the values a moving lane sends inside a block.
pub const RAMP_STEP: usize = 64;
/// Set values sent in one block when a processor starts; the rest go in the blocks after.
pub(crate) const BASE_PER_BLOCK: usize = 128;
/// Most values one lane sends in a block (a VST3 queue holds 16 points; more lose the middle).
const MAX_LANE_EVENTS: usize = 32;
/// Values set while playing that wait for the next block; more are dropped.
const MAX_QUEUED: usize = 256;
/// Most lanes and set values a slot keeps (a project's numbers are not trusted).
const MAX_LANES: usize = 256;
/// Most LFO-modulated parameters one chain can map to a plug-in slot.
const MAX_MODULATED: usize = crate::modulation::MAX_CHAIN_MODULATIONS;
const MAX_BASE: usize = 4096;
/// One automation lane, in arrangement frames.
struct Lane {
    id: u32,
    envelope: Envelope,
}

/// One plug-in parameter driven by an LFO: its base value stays in the set values or its lane,
/// while the normalized delta is added on top for the event sent to the plug-in.
struct ModulatedParam {
    id: u32,
    device_id: DeviceId,
    shape: ParamShape,
    /// The base used when neither a set value nor a lane gives one.
    fallback: f64,
    /// The delta carried into this block from the previous one.
    start_delta: f64,
    /// The delta after the last change pushed into this block.
    delta: f64,
    /// This block's delta changes, in block frames, in frame order.
    changes: Vec<(usize, f64)>,
    /// The effective value last published for the panel.
    live: f64,
    clamped: u8,
}

/// Delta capacity per modulated parameter for one block (a change at every control step).
const MAX_MOD_CHANGES: usize = 64;

/// The parameter values a plug-in slot sends: what the project sets, what is set while it
/// plays, and its automation lanes.
pub(crate) struct SlotParams {
    /// The project's values, by parameter id.
    base: Vec<(u32, f64)>,
    /// How many of `base` have gone to the running processor.
    base_sent: usize,
    lanes: Vec<Lane>,
    queued: Vec<(u32, f64)>,
    /// This block's events, in frame order (frames from the block's start).
    block: Vec<ParamEvent>,
    /// The events of the span running now, frames from the span's start.
    span: Vec<ParamEvent>,
    /// What the lanes sent while the transport was stopped.
    parked: Parked,
    /// This plug-in's LFO-modulated parameters, in the order mapped.
    modulated: Vec<ModulatedParam>,
}

/// What a slot's lanes sent while the transport was stopped (#1205).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Parked {
    /// A processor just started with the state it was given: the first place the transport
    /// stands at is taken as sent, so starting changes nothing in the plug-in's state (and a
    /// project just opened has no unsaved changes).
    Fresh,
    /// The lanes' values where the transport stands at this frame went out.
    Sent(u64),
    /// Playing, or the lanes changed: the next stopped block sends their values.
    Due,
}

impl Parked {
    /// Whether a span needs a first value, also advancing the stopped-editor state. Used
    /// both to reserve the block's required events and to emit those same events.
    fn starts(&mut self, time: Option<u64>, parked: u64) -> bool {
        let send = time.is_some()
            || match *self {
                Self::Fresh => false,
                Self::Sent(at) => at != parked,
                Self::Due => true,
            };
        *self = if time.is_some() { Self::Due } else { Self::Sent(parked) };
        send
    }
}

/// The plug-in parameter id a project names, `None` when it is not one.
pub fn param_id(id: &str) -> Option<u32> {
    id.trim().parse().ok()
}

impl SlotParams {
    /// The values and lanes of `device`, its lanes in frames at `frames_per_beat`; the lanes of
    /// the parameters in `stepped` hold each value until the next point. Allocates: call it off
    /// the audio thread.
    pub(crate) fn new(device: &Device, frames_per_beat: f64, stepped: &[u32]) -> Self {
        let mut base: Vec<(u32, f64)> = Vec::new();
        for DeviceParam { id, value } in &device.params {
            let (Some(id), true) = (param_id(id), value.is_finite()) else { continue };
            if let Some(entry) = base.iter_mut().find(|(i, _)| *i == id) {
                entry.1 = *value;
            } else if base.len() < MAX_BASE {
                base.push((id, *value));
            }
        }
        let mut lanes: Vec<Lane> = Vec::new();
        for lane in &device.automation {
            let Some(id) = param_id(&lane.param) else { continue };
            if lanes.len() >= MAX_LANES || lanes.iter().any(|l| l.id == id) {
                continue;
            }
            // A lane that is off (#395) or has no points is left out.
            if let Some(envelope) = Envelope::new(lane, frames_per_beat, stepped.contains(&id), Position::Value) {
                lanes.push(Lane { id, envelope });
            }
        }
        // Room for every value set while playing, so setting one never allocates.
        base.reserve(MAX_QUEUED);
        Self {
            base,
            base_sent: 0,
            lanes,
            queued: Vec::with_capacity(MAX_QUEUED),
            block: Vec::with_capacity(MAX_BLOCK_PARAMS),
            span: Vec::with_capacity(MAX_BLOCK_PARAMS),
            parked: Parked::Fresh,
            modulated: Vec::new(),
        }
    }

    /// Marks parameter `id` as LFO-modulated, with its shape, base fallback and owning device for
    /// the live monitor. Allocates: call off the audio thread.
    pub(crate) fn add_modulated(&mut self, id: u32, shape: ParamShape, fallback: f64, device_id: DeviceId) {
        if self.modulated.iter().any(|m| m.id == id) {
            return;
        }
        let (live, clamped) = modulated_value(shape, fallback, 0.0);
        self.modulated.push(ModulatedParam {
            id,
            device_id,
            shape,
            fallback,
            start_delta: 0.0,
            delta: 0.0,
            changes: Vec::with_capacity(MAX_MOD_CHANGES),
            live,
            clamped,
        });
    }

    /// Starts a new block of modulation changes for every modulated parameter: keeps the last
    /// delta as this block's starting delta and clears the previous block's changes. Never
    /// allocates.
    pub(crate) fn begin_modulation_block(&mut self) {
        for m in &mut self.modulated {
            m.start_delta = m.delta;
            m.changes.clear();
        }
    }

    /// Pushes a normalized modulation delta change for parameter `id` at `frame` of the block.
    /// Returns whether it was kept; when the reserved change list is full the previous delta stays
    /// current so the caller retries instead of losing the change. Never allocates.
    pub(crate) fn push_modulation(&mut self, id: u32, frame: usize, delta: f64) -> bool {
        let Some(m) = self.modulated.iter_mut().find(|m| m.id == id) else { return false };
        if m.changes.len() < m.changes.capacity().min(MAX_MOD_CHANGES) {
            m.changes.push((frame, delta));
            m.delta = delta;
            true
        } else {
            false
        }
    }

    /// Calls `visit` with each modulated parameter's device id, parameter key, live effective
    /// value, normalized modulation delta and clamp state. The key is the plug-in parameter's full
    /// decimal id.
    pub(crate) fn modulation_values(&self, visit: &mut dyn FnMut(DeviceId, usize, f32, f32, u8)) {
        for m in &self.modulated {
            visit(m.device_id, m.id as usize, m.live as f32, m.delta as f32, m.clamped);
        }
    }

    /// A new processor runs the slot: it gets the set values again; the lanes, while stopped,
    /// once the transport moves. Never allocates.
    pub(crate) fn restart(&mut self) {
        self.base_sent = 0;
        self.parked = Parked::Fresh;
    }

    /// Sets parameter `id` to `value` from the next block, and keeps it for a restart. Never
    /// allocates.
    pub(crate) fn set(&mut self, id: u32, value: f64) {
        if !value.is_finite() {
            return;
        }
        // A value new to the list goes out with the queued ones, not again as a set value.
        let all_sent = self.base_sent >= self.base.len();
        set_in(&mut self.base, id, value);
        if all_sent {
            self.base_sent = self.base.len();
        }
        if is_modulated(&self.modulated, id) {
            // Modulated set values are combined with the LFO delta and sent by the modulation
            // plan; while stopped, the effective value still has to reach the plug-in once.
            self.parked = Parked::Due;
        } else if self.queued.len() < self.queued.capacity().min(MAX_QUEUED)
            || self.queued.iter().any(|(i, _)| *i == id)
        {
            set_in(&mut self.queued, id, value);
        }
    }

    /// Takes the values and lanes of `fresh` (the same device in a graph built after an edit)
    /// while keeping what this one sent: values that changed, and the set values of
    /// parameters whose lane is gone, go at the start of the next block. Never allocates.
    pub(crate) fn adopt(&mut self, fresh: &mut SlotParams) {
        let all_sent = self.base_sent >= self.base.len();
        let mut modulated_changed = self.modulated.len() != fresh.modulated.len();
        for (old, new) in self.modulated.iter().zip(&fresh.modulated) {
            if old.id != new.id
                || old.device_id != new.device_id
                || old.shape != new.shape
                || old.fallback != new.fallback
            {
                modulated_changed = true;
                break;
            }
        }
        for &(id, value) in &fresh.base {
            let same = self.base.iter().any(|&(i, v)| i == id && v == value);
            if !same {
                if is_modulated(&fresh.modulated, id) {
                    modulated_changed = true;
                } else if self.queued.len() < self.queued.capacity().min(MAX_QUEUED) {
                    set_in(&mut self.queued, id, value);
                }
            }
        }
        // A parameter whose lane is gone goes back to its set value.
        for lane in &self.lanes {
            let kept = fresh.lanes.iter().any(|l| l.id == lane.id);
            let set = fresh.base.iter().find(|(id, _)| *id == lane.id);
            if let (false, Some(&(id, value))) = (kept, set)
                && self.queued.len() < self.queued.capacity().min(MAX_QUEUED)
            {
                set_in(&mut self.queued, id, value);
            }
        }
        // A graph built again for another reason keeps the same lanes: they send nothing new.
        let same_lanes = self.lanes.len() == fresh.lanes.len()
            && self.lanes.iter().zip(&fresh.lanes).all(|(a, b)| a.id == b.id && a.envelope.same_line(&b.envelope));
        // A parameter that is no longer modulated goes back to its base (or its lane, if it has
        // one) at the start of the next block. Its stored base lives in `fresh.base`.
        for old in &self.modulated {
            if fresh.modulated.iter().any(|m| m.id == old.id) {
                continue;
            }
            if fresh.lanes.iter().any(|l| l.id == old.id) {
                self.parked = Parked::Due;
            } else {
                let value = fresh.base.iter().find(|(id, _)| *id == old.id).map_or(old.fallback, |(_, value)| *value);
                if self.queued.len() < self.queued.capacity().min(MAX_QUEUED) {
                    set_in(&mut self.queued, old.id, value);
                }
            }
        }
        std::mem::swap(&mut self.base, &mut fresh.base);
        std::mem::swap(&mut self.lanes, &mut fresh.lanes);
        std::mem::swap(&mut self.modulated, &mut fresh.modulated);
        self.base_sent = if all_sent { self.base.len() } else { self.base_sent.min(self.base.len()) };
        // Stopped, lanes that changed send their values at the playhead.
        if !same_lanes || modulated_changed {
            self.parked = Parked::Due;
        }
    }

    /// Plans the events of a block of `frames` frames that starts at arrangement frame `time`
    /// (`None` while the transport is stopped, standing at arrangement frame `parked`). Never
    /// allocates.
    #[cfg(test)]
    pub(crate) fn plan(&mut self, time: Option<u64>, parked: u64, frames: usize) {
        self.plan_spans(std::iter::once(crate::plugin::AutomationSpan {
            offset: 0,
            frames,
            time,
            parked,
            advancing: time.is_some(),
        }));
    }

    /// Plans lanes at the time of the input audio, while set/manual values still go at the
    /// current block's start. History can split a block at a delayed transport transition.
    pub(crate) fn plan_delayed(&mut self, songs: &crate::plugin::SongHistory, delay: u32, frames: usize) {
        if self.lanes.is_empty() && self.modulated.is_empty() {
            // Most slots have no lanes or modulation. Send their set/manual values without
            // walking history.
            self.plan_spans(std::iter::empty());
            return;
        }
        let current = songs.heard(0);
        self.plan_spans(songs.spans(delay, frames).map(|mut span| {
            // Once stopped audio reaches the device, scrubbing the stopped playhead is an
            // immediate editor update. It must not wait through silent history. Playing
            // spans still follow the delayed input, including the tail of a transport stop.
            if !current.playing && span.time.is_none() {
                span.parked = current.position;
            }
            span
        }));
    }

    fn plan_spans(&mut self, spans: impl Iterator<Item = crate::plugin::AutomationSpan> + Clone) {
        let Self { base, base_sent, lanes, queued, block, parked: parked_state, modulated, .. } = self;
        block.clear();
        let room = block.capacity().min(MAX_BLOCK_PARAMS);
        let end = base.len().min(base_sent.saturating_add(BASE_PER_BLOCK));
        let mut push = |event: ParamEvent| {
            if block.len() < room {
                block.push(event);
            }
        };
        for &(id, value) in base.get(*base_sent..end).unwrap_or_default() {
            if !is_modulated(modulated, id) {
                push(ParamEvent { frame: 0, id, value });
            }
        }
        *base_sent = end.max(*base_sent);
        for (id, value) in queued.drain(..) {
            if !is_modulated(modulated, id) {
                push(ParamEvent { frame: 0, id, value });
            }
        }
        let mut spans = spans.peekable();
        let active_lanes = lanes.iter().filter(|lane| !is_modulated(modulated, lane.id)).count();
        let participants = active_lanes + modulated.len();
        let total_frames = spans.clone().map(|span| span.frames).sum::<usize>().max(1);
        let mut counted_state = *parked_state;
        let starts_total = spans
            .clone()
            .filter(|span| counted_state.starts(span.time, span.parked))
            .count()
            .saturating_mul(participants);
        let mut starts_left = starts_total;
        let available = room.saturating_sub(block.len());
        let extra_budget = available.saturating_sub(starts_total.min(available));
        let per_param_extra = extra_budget.checked_div(participants).unwrap_or(0);
        // Intermediate events are shared fairly among the lanes and modulated parameters:
        // without a per-parameter share, the first few parameters can fill the block's event
        // list and starve every later parameter. Each parameter still gets its span-start
        // events, which `starts_left` reserves above.
        let mut extra_counts = [0usize; MAX_LANES + MAX_MODULATED];
        let next_extra_at = |count: usize| -> f64 {
            if per_param_extra == 0 {
                f64::INFINITY
            } else {
                count as f64 * total_frames as f64 / per_param_extra as f64
            }
        };
        while let Some(span) = spans.next() {
            // VST3 joins parameter points with straight lines. Close a historical span
            // before the next one starts, even if its last value has not changed.
            let boundary_end = span.frames.checked_sub(1).filter(|_| spans.peek().is_some());
            let (time, parked) = (span.time, span.parked);
            let frames = if span.advancing { span.frames } else { span.frames.min(1) };
            let fresh = *parked_state == Parked::Fresh;
            let starts = parked_state.starts(time, parked);
            let mut push = |event: ParamEvent, start: bool| -> bool {
                // Intermediate and closing points must not consume later spans' first
                // values. Keep the existing cap even when required values alone exceed it.
                if start {
                    starts_left = starts_left.saturating_sub(1);
                }
                let limit = if start { room } else { room.saturating_sub(starts_left) };
                let pushed = block.len() < limit;
                if pushed {
                    block.push(event);
                }
                pushed
            };
            match time {
                Some(time) => {
                    for (lane_index, lane) in lanes.iter().enumerate() {
                        if is_modulated(modulated, lane.id) {
                            continue;
                        }
                        let mut extras = extra_counts.get(lane_index).copied().unwrap_or(0);
                        lane_events(&lane.envelope, time, frames, boundary_end, |frame, value| {
                            if frame == 0 {
                                return push(ParamEvent { frame: span.offset, id: lane.id, value }, true);
                            }
                            if extras >= per_param_extra {
                                return false;
                            }
                            let boundary = boundary_end == Some(frame);
                            if !boundary && ((span.offset + frame) as f64) < next_extra_at(extras) {
                                return false;
                            }
                            let pushed = push(ParamEvent { frame: span.offset + frame, id: lane.id, value }, false);
                            if pushed {
                                extras += 1;
                            }
                            pushed
                        });
                        if let Some(count) = extra_counts.get_mut(lane_index) {
                            *count = extras;
                        }
                    }
                    // Modulated parameters: the base comes from the lane or the set value and
                    // the LFO delta is added on top; the effective value is what reaches the
                    // plug-in. A change arrives at the block's first frame, at automation
                    // points and ramp steps, and wherever the delta changes.
                    for (modulated_index, m) in modulated.iter_mut().enumerate() {
                        let lane = lanes.iter().find(|lane| lane.id == m.id).map(|lane| &lane.envelope);
                        let base_constant = base_value(base, m.fallback, m.id);
                        let participant_index = lanes.len() + modulated_index;
                        let mut extras = extra_counts.get(participant_index).copied().unwrap_or(0);
                        let mut delta = m.start_delta;
                        let mut change_index = 0usize;
                        let mut next_point = lane.map_or(0, |envelope| envelope.first_after(time));
                        let mut last_emitted = f64::NAN;
                        let mut local = 0usize;
                        while local < frames {
                            let global = span.offset + local;
                            let mut delta_here = false;
                            while let Some(&(frame, value)) = m.changes.get(change_index) {
                                if frame <= global {
                                    delta = value;
                                    if frame == global {
                                        delta_here = true;
                                    }
                                    change_index += 1;
                                } else {
                                    break;
                                }
                            }
                            let mut candidate = local == 0 || delta_here;
                            let absolute = time.saturating_add(local as u64);
                            if let Some(envelope) = lane {
                                if RAMP_STEP > 0 && local.is_multiple_of(RAMP_STEP) {
                                    candidate = true;
                                }
                                while let Some(frame) = envelope.frame(next_point) {
                                    if frame < absolute {
                                        next_point += 1;
                                    } else if frame == absolute {
                                        candidate = true;
                                        next_point += 1;
                                    } else {
                                        break;
                                    }
                                }
                            }
                            if Some(local) == boundary_end {
                                candidate = true;
                            }
                            if candidate {
                                let base_value = lane.map_or(base_constant, |envelope| envelope.value_at(absolute));
                                let (effective, clamped) = modulated_value(m.shape, base_value, delta);
                                m.live = effective;
                                m.clamped = clamped;
                                let start = local == 0;
                                let boundary = Some(local) == boundary_end;
                                if start || boundary || effective != last_emitted {
                                    let allowed = if start {
                                        true
                                    } else {
                                        extras < per_param_extra && (boundary || global as f64 >= next_extra_at(extras))
                                    };
                                    if allowed && push(ParamEvent { frame: global, id: m.id, value: effective }, start)
                                    {
                                        last_emitted = effective;
                                        if !start {
                                            extras += 1;
                                        }
                                    }
                                }
                            }
                            local += 1;
                        }
                        if let Some(count) = extra_counts.get_mut(participant_index) {
                            *count = extras;
                        }
                    }
                }
                // Stopped: each lane's value where the transport stands, once, so the plug-in and
                // its editor show what plays there (#1205); a processor that just started keeps its
                // state until the transport moves. A modulated parameter follows its base and the
                // stopped LFO display at once, including over a loaded state.
                None => {
                    if !fresh && (starts || boundary_end.is_some()) {
                        for lane in lanes.iter() {
                            if is_modulated(modulated, lane.id) {
                                continue;
                            }
                            let value = lane.envelope.value_at(parked);
                            if starts {
                                push(ParamEvent { frame: span.offset, id: lane.id, value }, true);
                            }
                            if let Some(frame) = boundary_end.filter(|&frame| frame > 0 || !starts) {
                                push(ParamEvent { frame: span.offset + frame, id: lane.id, value }, false);
                            }
                        }
                    }
                    for m in modulated.iter_mut() {
                        let lane = lanes.iter().find(|lane| lane.id == m.id).map(|lane| &lane.envelope);
                        let base_constant = base_value(base, m.fallback, m.id);
                        let base_at_parked = lane.map_or(base_constant, |envelope| envelope.value_at(parked));
                        let mut delta = m.start_delta;
                        for &(frame, value) in &m.changes {
                            if frame <= span.offset {
                                delta = value;
                            }
                        }
                        let (effective, clamped) = modulated_value(m.shape, base_at_parked, delta);
                        m.live = effective;
                        m.clamped = clamped;
                        let changed =
                            m.changes.iter().any(|&(frame, _)| frame >= span.offset && frame < span.offset + frames);
                        let send_start = starts || fresh;
                        if fresh || starts || boundary_end.is_some() || changed {
                            if send_start || changed {
                                push(ParamEvent { frame: span.offset, id: m.id, value: effective }, starts);
                            }
                            if let Some(frame) = boundary_end.filter(|&frame| frame > 0 || !send_start) {
                                push(ParamEvent { frame: span.offset + frame, id: m.id, value: effective }, false);
                            }
                        }
                    }
                }
            }
        }
        // In frame order, keeping the order of events at one frame (a lane after a set value).
        // An insertion sort: no allocation, and nearly sorted already.
        for i in 1..block.len() {
            let mut j = i;
            while j > 0 && block.get(j - 1).zip(block.get(j)).is_some_and(|(a, b)| a.frame > b.frame) {
                block.swap(j - 1, j);
                j -= 1;
            }
        }
    }

    /// The events of the block that fall in its frames `from..to`, with frames counted from
    /// `from`. Never allocates.
    pub(crate) fn span(&mut self, from: usize, to: usize) -> &[ParamEvent] {
        self.span.clear();
        for event in self.block.iter().filter(|e| e.frame >= from && e.frame < to) {
            if self.span.len() < self.span.capacity() {
                self.span.push(ParamEvent { frame: event.frame - from, ..*event });
            }
        }
        &self.span
    }

    #[cfg(test)]
    pub(crate) fn block(&self) -> &[ParamEvent] {
        &self.block
    }
}

/// Whether parameter `id` is LFO-modulated in this slot.
fn is_modulated(modulated: &[ModulatedParam], id: u32) -> bool {
    modulated.iter().any(|m| m.id == id)
}

/// The set value of parameter `id`, or `fallback` when the project has none.
fn base_value(base: &[(u32, f64)], fallback: f64, id: u32) -> f64 {
    base.iter().find(|(i, _)| *i == id).map_or(fallback, |(_, value)| *value)
}

/// Sets `id` to `value` in `list`, within its capacity.
fn set_in(list: &mut Vec<(u32, f64)>, id: u32, value: f64) {
    if let Some(entry) = list.iter_mut().find(|(i, _)| *i == id) {
        entry.1 = value;
    } else if list.len() < list.capacity() {
        list.push((id, value));
    }
}

/// A lane's value at arrangement frame `time`: a straight line between the points around it,
/// the first point's before it and the last's after.
#[cfg(test)]
pub(crate) fn value_at(points: &[(u64, f64)], time: u64) -> Option<f64> {
    Envelope::linear(points).map(|e| e.value_at(time))
}

/// The values a lane sends in a block of `frames` frames from arrangement frame `time`: its
/// value at the first frame, then at each point inside the block and every [`RAMP_STEP`]
/// frames, where it changed. Reserve a point at `boundary_end` before another historical
/// span; a priming span has one source frame but holds it through that boundary.
fn lane_events(
    envelope: &Envelope,
    time: u64,
    frames: usize,
    boundary_end: Option<usize>,
    mut emit: impl FnMut(usize, f64) -> bool,
) {
    let first = envelope.value_at(time);
    let mut sent = usize::from(emit(0, first));
    let mut last = first;
    let mut last_frame = 0;
    let mut grid = RAMP_STEP;
    let mut next_point = envelope.first_after(time);
    let limit = MAX_LANE_EVENTS - usize::from(boundary_end.is_some());
    while sent < limit {
        let point = envelope.frame(next_point).map_or(usize::MAX, |f| usize::try_from(f - time).unwrap_or(usize::MAX));
        let frame = grid.min(point);
        if frame >= frames {
            break;
        }
        if grid == frame {
            grid += RAMP_STEP;
        }
        while envelope.frame(next_point).is_some_and(|f| f - time <= frame as u64) {
            next_point += 1;
        }
        let value = envelope.value_at(time.saturating_add(frame as u64));
        if value != last && emit(frame, value) {
            last = value;
            last_frame = frame;
            sent += 1;
        }
    }
    if let Some(frame) = boundary_end.filter(|&frame| frame > last_frame) {
        let at = time.saturating_add(frame.min(frames.saturating_sub(1)) as u64);
        let _ = emit(frame, envelope.value_at(at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use suhina_model::{AutomationLane, AutomationPoint, DeviceKind};

    fn device(params: &[(&str, f64)], lanes: &[(&str, &[(f64, f64)])]) -> Device {
        Device {
            params: params.iter().map(|(id, v)| DeviceParam::new(*id, *v)).collect(),
            automation: lanes
                .iter()
                .map(|(param, points)| AutomationLane {
                    param: (*param).into(),
                    points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
                    enabled: true,
                })
                .collect(),
            ..Device::new("P", DeviceKind::Clap { id: "x".into() })
        }
    }

    #[test]
    fn a_lane_is_a_line_between_its_points() {
        let points = [(100, 0.0), (200, 1.0), (200, 0.25), (300, 0.25)];
        assert_eq!(value_at(&points, 0), Some(0.0));
        assert_eq!(value_at(&points, 150), Some(0.5));
        // Two points at one frame: a jump, the later wins from there on.
        assert_eq!(value_at(&points, 199), Some(0.99));
        assert_eq!(value_at(&points, 200), Some(0.25));
        assert_eq!(value_at(&points, 1_000), Some(0.25));
        assert_eq!(value_at(&[], 5), None);
    }

    #[test]
    fn set_values_go_first_then_the_lanes_at_their_frames() {
        // 1 beat = 100 frames.
        let mut params =
            SlotParams::new(&device(&[("7", 0.5), ("x", 1.0)], &[("3", &[(1.0, 0.0), (2.0, 1.0)])]), 100.0, &[]);
        params.plan(None, 0, 256);
        // Stopped: the set value only (the id that is not a number is left out); the lane waits
        // for the transport to move.
        assert_eq!(params.block(), [ParamEvent { frame: 0, id: 7, value: 0.5 }]);
        params.plan(None, 0, 256);
        assert!(params.block().is_empty(), "sent once");
        // Playing from frame 0: flat until frame 100, then a ramp to frame 200, sent every
        // RAMP_STEP frames and at the points.
        params.plan(Some(0), 0, 256);
        let frames: Vec<usize> = params.block().iter().map(|e| e.frame).collect();
        assert_eq!(frames, [0, 128, 192, 200]);
        let values: Vec<f64> = params.block().iter().map(|e| e.value).collect();
        assert_eq!(values, [0.0, 0.28, 0.92, 1.0]);
        // A span of the block gets its own events, from its start.
        assert_eq!(
            params.span(150, 256),
            [ParamEvent { frame: 42, id: 3, value: 0.92 }, ParamEvent { frame: 50, id: 3, value: 1.0 }]
        );
        // A restart sends the set values again; a value set while playing goes next block.
        params.restart();
        params.set(9, 0.75);
        params.plan(None, 150, 64);
        assert_eq!(
            params.block(),
            [
                ParamEvent { frame: 0, id: 7, value: 0.5 },
                ParamEvent { frame: 0, id: 9, value: 0.75 },
                ParamEvent { frame: 0, id: 9, value: 0.75 }
            ]
        );
    }

    /// A parameter that takes steps holds each point's value until the next, as drawn (#1205).
    #[test]
    fn a_stepped_parameters_lane_holds_each_value() {
        let lane: &[(f64, f64)] = &[(0.0, 0.0), (2.0, 1.0)];
        for (stepped, value) in [(&[4][..], 0.0), (&[][..], 0.75)] {
            let mut params = SlotParams::new(&device(&[], &[("4", lane)]), 100.0, stepped);
            params.plan(None, 50, 64);
            params.plan(None, 150, 64);
            assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value }], "{stepped:?}");
        }
    }

    /// Stopped, a lane sends its value where the transport stands when the transport is moved
    /// and when the lanes change, so the plug-in's editor follows the lane while stopped too; a
    /// processor that just started keeps the state it was given until then, so opening a
    /// project changes nothing in its plug-ins (#1205).
    #[test]
    fn a_stopped_lane_sends_its_value_at_the_playhead_when_it_changes() {
        let lane: &[(f64, f64)] = &[(0.0, 0.0), (2.0, 1.0)];
        let mut params = SlotParams::new(&device(&[], &[("4", lane)]), 100.0, &[]);
        params.plan(None, 50, 64);
        assert!(params.block().is_empty(), "a processor just started keeps its state");
        params.plan(None, 150, 64);
        assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value: 0.75 }], "the playhead moved");
        params.plan(None, 150, 64);
        assert!(params.block().is_empty(), "standing still sends nothing more");
        // A graph built again with the same lane sends nothing; an edit of the lane sends the new
        // line's value there.
        let mut same = SlotParams::new(&device(&[], &[("4", lane)]), 100.0, &[]);
        params.adopt(&mut same);
        params.plan(None, 150, 64);
        assert!(params.block().is_empty(), "the same lane");
        let mut fresh = SlotParams::new(&device(&[], &[("4", &[(0.0, 1.0)])]), 100.0, &[]);
        params.adopt(&mut fresh);
        params.plan(None, 150, 64);
        assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value: 1.0 }]);
        // A new processor keeps the state it starts with until the transport moves.
        params.restart();
        params.plan(None, 150, 64);
        assert!(params.block().is_empty());
        params.plan(None, 50, 64);
        assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value: 1.0 }]);
        // Stopping where it played to sends the value there once more.
        params.plan(Some(150), 150, 64);
        params.plan(None, 214, 64);
        assert_eq!(params.block().len(), 1);
    }

    #[test]
    fn an_edit_sends_only_what_changed() {
        let mut running = SlotParams::new(&device(&[("1", 0.5), ("2", 0.5)], &[]), 100.0, &[]);
        running.plan(None, 0, 64);
        let mut fresh = SlotParams::new(&device(&[("1", 0.5), ("2", 0.9)], &[("1", &[(0.0, 0.1)])]), 100.0, &[]);
        running.adopt(&mut fresh);
        running.plan(Some(0), 0, 64);
        assert_eq!(
            running.block(),
            [ParamEvent { frame: 0, id: 2, value: 0.9 }, ParamEvent { frame: 0, id: 1, value: 0.1 }]
        );
    }

    #[test]
    fn hostile_lanes_stay_within_bounds() {
        let many: Vec<(f64, f64)> = (0..5_000).map(|i| (f64::from(i) * 0.001, f64::from(i % 2))).collect();
        let wild: &[(f64, f64)] = &[(f64::NAN, 1.0), (-5.0, f64::INFINITY), (1e300, 0.5)];
        let lanes: Vec<(String, &[(f64, f64)])> =
            (0..300).map(|i| (i.to_string(), if i == 0 { wild } else { many.as_slice() })).collect();
        let lanes: Vec<(&str, &[(f64, f64)])> = lanes.iter().map(|(p, l)| (p.as_str(), *l)).collect();
        let mut params = SlotParams::new(&device(&[], &lanes), 22_050.0, &[]);
        for time in [0, 1, u64::MAX / 2, u64::MAX - 10] {
            params.plan(Some(time), time, 1024);
            assert!(params.block().len() <= MAX_BLOCK_PARAMS);
            assert!(params.block().windows(2).all(|w| w[0].frame <= w[1].frame));
            assert!(params.block().iter().all(|e| e.frame < 1024 && e.value.is_finite()));
        }
    }
    /// A paced-out lane point keeps the previous emitted value, so the same value at the next
    /// eligible grid point is retried instead of being suppressed.
    #[test]
    fn a_rejected_lane_point_is_retried_at_the_next_eligible_frame() {
        let mut plug = device(&[], &[]);
        plug.automation = (0..32)
            .map(|id| {
                let points: &[(f64, f64)] =
                    if id == 0 { &[(0.0, 0.0), (64.0, 1.0), (65.0, 2.0), (1024.0, 2.0)] } else { &[(0.0, 0.0)] };
                AutomationLane {
                    param: id.to_string(),
                    points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
                    enabled: true,
                }
            })
            .collect();
        let mut params = SlotParams::new(&plug, 1.0, &[]);
        params.plan(Some(0), 0, 1024);
        let event = params
            .block()
            .iter()
            .find(|event| event.id == 0 && event.frame == 128)
            .unwrap_or_else(|| panic!("the held value is retried at frame 128: {:?}", params.block()));
        assert_eq!(event.value, 2.0);
    }
}
