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
    /// The delta shown by the panel's live feedback: the same as `delta` while playing, and the
    /// display-only waveform's delta while stopped.
    feedback_delta: f64,
    /// This block's delta changes, in block frames, in frame order.
    changes: Vec<(usize, f64)>,
    /// The effective value last published for the panel.
    live: f64,
    clamped: u8,
    /// The last effective value actually sent to the plug-in (`NaN` before the first), for echo
    /// detection apart from the display-only stopped feedback.
    sent: f64,
    /// A live base edit from the control thread (`device.setParam`), used by a stopped
    /// automation-point drag preview instead of the committed lane until the playhead moves or
    /// playback starts. `None` when no preview waits.
    preview: Option<f64>,
    /// The stopped playhead the preview was first used at.
    preview_parked: Option<u64>,
}

/// Delta capacity per modulated parameter for one block (a change at every control step).
const MAX_MOD_CHANGES: usize = 64;
/// Values a block's queue carries: manual sets plus room reserved for restorations when a
/// mapping is removed.
const QUEUE_CAPACITY: usize = MAX_QUEUED + MAX_MODULATED;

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
    #[cfg(test)]
    pub(crate) fn new(device: &Device, frames_per_beat: f64, stepped: &[u32]) -> Self {
        Self::holding(device, frames_per_beat, stepped, &[])
    }

    /// The slot's parameters, leaving out the lanes in `held`: imported lanes that wait for their
    /// plug-in ([`crate::PluginHeld`]). Allocates: call it off the audio thread.
    pub(crate) fn holding(device: &Device, frames_per_beat: f64, stepped: &[u32], held: &[crate::HeldLane]) -> Self {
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
        let held = crate::HeldBack::new(held);
        for lane in &device.automation {
            let Some(id) = param_id(&lane.param) else { continue };
            if lanes.len() >= MAX_LANES || lanes.iter().any(|l| l.id == id) {
                continue;
            }
            // Its set value plays in its place, as for a lane that is off.
            if held.contains(lane) {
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
            queued: Vec::with_capacity(QUEUE_CAPACITY),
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
            feedback_delta: 0.0,
            changes: Vec::with_capacity(MAX_MOD_CHANGES),
            live,
            clamped,
            sent: f64::NAN,
            preview: None,
            preview_parked: None,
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
            m.feedback_delta = delta;
            true
        } else {
            false
        }
    }

    /// Sets the normalized delta shown by the panel's live feedback without changing the delta
    /// sent to the plug-in. Used while stopped so the display-only waveform sweeps the feedback
    /// while the plug-in keeps the LFO's last output. Never allocates.
    pub(crate) fn set_modulation_feedback(&mut self, id: u32, delta: f64) -> bool {
        match self.modulated.iter_mut().find(|m| m.id == id) {
            Some(m) => {
                m.feedback_delta = delta;
                true
            }
            None => false,
        }
    }

    /// Calls `visit` with each modulated parameter's device id, parameter key, live displayed
    /// value, normalized modulation delta, clamp state and the last effective value actually sent.
    /// The key is the plug-in parameter's full decimal id.
    pub(crate) fn modulation_values(&self, visit: &mut dyn FnMut(DeviceId, usize, f32, f32, u8, f64)) {
        for m in &self.modulated {
            visit(m.device_id, m.id as usize, m.live as f32, m.feedback_delta as f32, m.clamped, m.sent);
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
        if self.modulated.iter().any(|m| m.id == id) {
            let has_lane = self.lanes.iter().any(|lane| lane.id == id);
            if let Some(m) = self.modulated.iter_mut().find(|m| m.id == id) {
                // Modulated set values are combined with the LFO delta and sent by the modulation
                // plan; while stopped, the effective value still has to reach the plug-in once.
                // A value edited against an automation point is a stopped preview overriding the
                // committed lane; an ordinary mapped base edit is not a preview.
                if has_lane {
                    m.preview = Some(value);
                    m.preview_parked = None;
                } else {
                    m.preview = None;
                    m.preview_parked = None;
                }
                self.parked = Parked::Due;
            }
        } else if self.queued.len() < self.queued.capacity().min(MAX_QUEUED)
            || self.queued.iter().any(|(i, _)| *i == id)
        {
            set_in(&mut self.queued, id, value);
        }
    }

    /// Takes a message `value` for parameter `id` that these set values are newer than: the plug-in
    /// gets the project's value again, which its own editor may have moved away from, or nothing
    /// when the project holds none. A parameter with a lane takes the message as it came: it can be
    /// the preview of a point being dragged. Never allocates.
    pub(crate) fn set_covered(&mut self, id: u32, value: f64) {
        if self.lanes.iter().any(|lane| lane.id == id) {
            self.set(id, value);
        } else if let Some(&(_, held)) = self.base.iter().find(|&&(i, _)| i == id) {
            self.set(id, held);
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
        // one) at the start of the next block. Its stored base lives in `fresh.base`. Restorations
        // have their own room past manual set values, so a full queue cannot keep a removed
        // mapping's last effective value on the plug-in.
        for old in &self.modulated {
            if fresh.modulated.iter().any(|m| m.id == old.id) {
                continue;
            }
            if fresh.lanes.iter().any(|l| l.id == old.id) {
                self.parked = Parked::Due;
            } else {
                let value = fresh.base.iter().find(|(id, _)| *id == old.id).map_or(old.fallback, |(_, value)| *value);
                if self.queued.len() < self.queued.capacity().min(QUEUE_CAPACITY) {
                    set_in(&mut self.queued, old.id, value);
                }
            }
        }
        // Keep the sent-value history, applied modulation delta and active stopped preview of
        // parameters that stay modulated across an unrelated swap, provided their lane survived.
        let old_lanes = &self.lanes;
        let old_modulated = &self.modulated;
        let Self { modulated: fresh_modulated, lanes: fresh_lanes, .. } = fresh;
        for new in fresh_modulated.iter_mut() {
            let Some(old) = old_modulated.iter().find(|m| m.id == new.id && m.device_id == new.device_id) else {
                continue;
            };
            new.sent = old.sent;
            new.start_delta = old.start_delta;
            new.delta = old.delta;
            new.feedback_delta = old.feedback_delta;
            new.live = old.live;
            new.clamped = old.clamped;
            let old_lane = old_lanes.iter().find(|lane| lane.id == new.id).map(|lane| &lane.envelope);
            let new_lane = fresh_lanes.iter().find(|lane| lane.id == new.id).map(|lane| &lane.envelope);
            if let (Some(old_lane), Some(new_lane)) = (old_lane, new_lane)
                && old_lane.same_line(new_lane)
            {
                new.preview = old.preview;
                new.preview_parked = old.preview_parked;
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
        self.plan_spans(
            std::iter::once(crate::plugin::AutomationSpan {
                offset: 0,
                frames,
                time,
                parked,
                advancing: time.is_some(),
            }),
            time.is_some(),
        );
    }

    /// Plans lanes at the time of the input audio, while set/manual values still go at the
    /// current block's start. History can split a block at a delayed transport transition.
    pub(crate) fn plan_delayed(&mut self, songs: &crate::plugin::SongHistory, delay: u32, frames: usize) {
        let current = songs.heard(0);
        if self.lanes.is_empty() && self.modulated.is_empty() {
            // Most slots have no lanes or modulation. Send their set/manual values without
            // walking history.
            self.plan_spans(std::iter::empty(), current.playing);
            return;
        }
        self.plan_spans(
            songs.spans(delay, frames).map(|mut span| {
                // Once stopped audio reaches the device, scrubbing the stopped playhead is an
                // immediate editor update. It must not wait through silent history. Playing
                // spans still follow the delayed input, including the tail of a transport stop.
                if !current.playing && span.time.is_none() {
                    span.parked = current.position;
                }
                span
            }),
            current.playing,
        );
    }

    fn plan_spans(&mut self, spans: impl Iterator<Item = crate::plugin::AutomationSpan> + Clone, playing: bool) {
        #[derive(Clone, Copy)]
        enum Slot {
            Start,
            Boundary,
            Extra,
        }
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
        let mut starts_total = 0usize;
        let mut boundaries_total = 0usize;
        let mut boundary_probe = spans.clone().peekable();
        while let Some(span) = boundary_probe.next() {
            let fresh = counted_state == Parked::Fresh;
            let starts = counted_state.starts(span.time, span.parked);
            if starts {
                starts_total = starts_total.saturating_add(participants);
            }
            if span.frames > 0 && boundary_probe.peek().is_some() {
                let boundary = span.frames - 1;
                // A one-frame span's closing frame is its start, so emission folds the two
                // together and no separate closing event is reserved. Stopped spans only emit a
                // boundary when their participant type and state actually close separately.
                if span.time.is_some() {
                    if boundary > 0 {
                        boundaries_total = boundaries_total.saturating_add(participants);
                    }
                } else {
                    if !fresh && (boundary > 0 || !starts) {
                        boundaries_total = boundaries_total.saturating_add(active_lanes);
                    }
                    if boundary > 0 || (!fresh && !starts) {
                        boundaries_total = boundaries_total.saturating_add(modulated.len());
                    }
                }
            }
        }
        let mut starts_left = starts_total;
        let mut boundaries_left = boundaries_total;
        let available = room.saturating_sub(block.len());
        let required = starts_total.saturating_add(boundaries_total);
        let extra_budget = available.saturating_sub(required.min(available));
        // Intermediate events are shared fairly among the lanes and modulated parameters that
        // can actually emit one in this block. Count each participant's potential extra events
        // first and water-fill the available budget by that demand, so constant lanes or
        // parameters do not reserve space away from moving ones and an active parameter can
        // use room its neighbours do not need. Each parameter still gets its span-start and
        // boundary events, which `starts_left` and `boundaries_left` reserve above.
        let mut demand = [0usize; MAX_LANES + MAX_MODULATED];
        if extra_budget > 0 && participants > 0 {
            let mut demand_spans = spans.clone().peekable();
            while let Some(span) = demand_spans.next() {
                let Some(time) = span.time else { continue };
                let boundary_end = span.frames.checked_sub(1).filter(|_| demand_spans.peek().is_some());
                let frames = if span.advancing { span.frames } else { span.frames.min(1) };
                if frames == 0 {
                    continue;
                }
                for (lane_index, lane) in lanes.iter().enumerate() {
                    if is_modulated(modulated, lane.id) {
                        continue;
                    }
                    let mut count = 0usize;
                    lane_events(&lane.envelope, time, frames, boundary_end, |frame, _| {
                        if frame > 0 && boundary_end != Some(frame) {
                            count = count.saturating_add(1);
                        }
                        true
                    });
                    if let Some(entry) = demand.get_mut(lane_index) {
                        *entry = entry.saturating_add(count);
                    }
                }
                for (modulated_index, m) in modulated.iter().enumerate() {
                    let participant_index = lanes.len() + modulated_index;
                    let lane = lanes.iter().find(|lane| lane.id == m.id).map(|lane| &lane.envelope);
                    let base_constant = base_value(base, m.fallback, m.id);
                    let mut delta = m.start_delta;
                    let mut change_index = 0usize;
                    let mut next_point = lane.map_or(0, |envelope| envelope.first_after(time));
                    let mut last_emitted = f64::NAN;
                    let mut count = 0usize;
                    // Count the actual effective-value changes the emission pass can make, not
                    // every candidate grid position of a moving lane: a zero-depth mapping whose
                    // effective value stays constant must not make demand look overloaded.
                    for local in 0..frames {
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
                            let (effective, _) = modulated_value(m.shape, base_value, delta);
                            let start = local == 0;
                            let boundary = Some(local) == boundary_end;
                            if start || boundary {
                                last_emitted = effective;
                            } else if effective != last_emitted {
                                last_emitted = effective;
                                count = count.saturating_add(1);
                            }
                        }
                    }
                    if let Some(entry) = demand.get_mut(participant_index) {
                        *entry = entry.saturating_add(count);
                    }
                }
            }
        }
        let mut extra_limits = [0usize; MAX_LANES + MAX_MODULATED];
        let slots = lanes.len() + modulated.len();
        let mut remaining = extra_budget;
        loop {
            let active = (0..slots).filter(|&index| extra_limits[index] < demand[index]).count();
            if active == 0 || remaining == 0 {
                break;
            }
            let share = remaining / active;
            if share == 0 {
                for index in 0..slots {
                    if remaining == 0 {
                        break;
                    }
                    if extra_limits[index] < demand[index] {
                        extra_limits[index] += 1;
                        remaining -= 1;
                    }
                }
                break;
            }
            let mut used = 0usize;
            for index in 0..slots {
                if extra_limits[index] < demand[index] {
                    let add = share.min(demand[index] - extra_limits[index]);
                    extra_limits[index] += add;
                    used = used.saturating_add(add);
                }
            }
            if used == 0 {
                break;
            }
            remaining = remaining.saturating_sub(used);
        }
        let share = extra_budget / participants.max(1);
        // Pacing spreads a scarce budget across the block, but must not delay or drop points
        // that fit: when every participant's intermediate events fit in the block, emit them all.
        let total_demand = demand.iter().copied().fold(0usize, usize::saturating_add);
        let pacing = total_demand > extra_budget;
        let mut extra_counts = [0usize; MAX_LANES + MAX_MODULATED];
        let next_extra_at = |count: usize, limit: usize| -> f64 {
            if limit == 0 { f64::INFINITY } else { count as f64 * total_frames as f64 / limit as f64 }
        };
        while let Some(span) = spans.next() {
            // VST3 joins parameter points with straight lines. Close a historical span
            // before the next one starts, even if its last value has not changed.
            let boundary_end = span.frames.checked_sub(1).filter(|_| spans.peek().is_some());
            let (time, parked) = (span.time, span.parked);
            let frames = if span.advancing { span.frames } else { span.frames.min(1) };
            let fresh = *parked_state == Parked::Fresh;
            let starts = parked_state.starts(time, parked);
            let mut push = |event: ParamEvent, kind: Slot| -> bool {
                // Intermediate and closing points must not consume later spans' first
                // values. Keep the existing cap even when required values alone exceed it.
                let limit = match kind {
                    Slot::Start => {
                        starts_left = starts_left.saturating_sub(1);
                        room
                    }
                    Slot::Boundary => {
                        boundaries_left = boundaries_left.saturating_sub(1);
                        room.saturating_sub(starts_left)
                    }
                    Slot::Extra => room.saturating_sub(starts_left.saturating_add(boundaries_left)),
                };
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
                        let extra_limit = extra_limits.get(lane_index).copied().unwrap_or(0);
                        let pace_limit = extra_limit.max(share);
                        lane_events(&lane.envelope, time, frames, boundary_end, |frame, value| {
                            if frame == 0 {
                                return push(ParamEvent { frame: span.offset, id: lane.id, value }, Slot::Start);
                            }
                            let boundary = boundary_end == Some(frame);
                            if !boundary {
                                if extras >= extra_limit {
                                    return false;
                                }
                                if pacing && ((span.offset + frame) as f64) < next_extra_at(extras, pace_limit) {
                                    return false;
                                }
                            }
                            let kind = if boundary { Slot::Boundary } else { Slot::Extra };
                            let pushed = push(ParamEvent { frame: span.offset + frame, id: lane.id, value }, kind);
                            if pushed && !boundary {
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
                        if playing {
                            m.preview = None;
                            m.preview_parked = None;
                        }
                        let lane = lanes.iter().find(|lane| lane.id == m.id).map(|lane| &lane.envelope);
                        let base_constant = base_value(base, m.fallback, m.id);
                        let participant_index = lanes.len() + modulated_index;
                        let extra_limit = extra_limits.get(participant_index).copied().unwrap_or(0);
                        let pace_limit = extra_limit.max(share);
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
                                    let kind = if start {
                                        Slot::Start
                                    } else if boundary {
                                        Slot::Boundary
                                    } else {
                                        Slot::Extra
                                    };
                                    let allowed = if start || boundary {
                                        true
                                    } else {
                                        extras < extra_limit
                                            && (!pacing || global as f64 >= next_extra_at(extras, pace_limit))
                                    };
                                    if allowed && push(ParamEvent { frame: global, id: m.id, value: effective }, kind) {
                                        last_emitted = effective;
                                        m.sent = effective;
                                        if matches!(kind, Slot::Extra) {
                                            extras += 1;
                                        }
                                    }
                                }
                            }
                            local += 1;
                        }
                        // A non-advancing pre-roll span holds one frame's value across its whole
                        // duration. Close it at its boundary like an advancing span so a VST3
                        // plug-in does not ramp across into the next span.
                        if !span.advancing
                            && let Some(boundary) = boundary_end.filter(|&boundary| boundary >= frames)
                        {
                            let effective = m.live;
                            if push(
                                ParamEvent { frame: span.offset + boundary, id: m.id, value: effective },
                                Slot::Boundary,
                            ) {
                                m.sent = effective;
                            }
                        }
                        if let Some(count) = extra_counts.get_mut(participant_index) {
                            *count = extras;
                        }
                    }
                }
                // Stopped: each lane's value where the transport stands, once, so the plug-in and
                // its editor show what plays there (#1205); a processor that just started keeps its
                // state until the transport moves. A modulated parameter follows its base and the
                // LFO's held output at once, including over a loaded state, while its live
                // feedback follows the stopped display waveform.
                None => {
                    let mut retry = false;
                    if !fresh && (starts || boundary_end.is_some()) {
                        for lane in lanes.iter() {
                            if is_modulated(modulated, lane.id) {
                                continue;
                            }
                            let value = lane.envelope.value_at(parked);
                            if starts && !push(ParamEvent { frame: span.offset, id: lane.id, value }, Slot::Start) {
                                retry = true;
                            }
                            if let Some(frame) = boundary_end.filter(|&frame| frame > 0 || !starts)
                                && !push(ParamEvent { frame: span.offset + frame, id: lane.id, value }, Slot::Boundary)
                            {
                                retry = true;
                            }
                        }
                    }
                    for m in modulated.iter_mut() {
                        let lane = lanes.iter().find(|lane| lane.id == m.id).map(|lane| &lane.envelope);
                        if m.preview_parked.is_some_and(|at| at != parked) {
                            m.preview = None;
                            m.preview_parked = None;
                        }
                        let preview = m.preview;
                        if preview.is_some() && m.preview_parked.is_none() {
                            m.preview_parked = Some(parked);
                        }
                        let base_constant = base_value(base, m.fallback, m.id);
                        let base_at_parked =
                            preview.or_else(|| lane.map(|envelope| envelope.value_at(parked))).unwrap_or(base_constant);
                        let span_end = span.offset.saturating_add(span.frames);
                        let mut delta = m.start_delta;
                        let mut change_index = 0usize;
                        let mut start_changed = false;
                        while let Some(&(frame, value)) = m.changes.get(change_index) {
                            if frame < span.offset {
                                delta = value;
                                change_index += 1;
                            } else if frame == span.offset {
                                delta = value;
                                start_changed = true;
                                change_index += 1;
                            } else {
                                break;
                            }
                        }
                        let (mut effective, _) = modulated_value(m.shape, base_at_parked, delta);
                        let (feedback_live, feedback_clamped) =
                            modulated_value(m.shape, base_at_parked, m.feedback_delta);
                        m.live = feedback_live;
                        m.clamped = feedback_clamped;
                        let send_start = starts || fresh;
                        let mut next_change =
                            m.changes.get(change_index).copied().filter(|&(frame, _)| frame < span_end);
                        let has_change = start_changed || next_change.is_some();
                        if fresh || starts || boundary_end.is_some() || has_change {
                            let mut last_emitted = f64::NAN;
                            let start_needed = send_start || start_changed;
                            if start_needed {
                                let kind = if starts { Slot::Start } else { Slot::Extra };
                                if push(ParamEvent { frame: span.offset, id: m.id, value: effective }, kind) {
                                    last_emitted = effective;
                                    m.sent = effective;
                                } else {
                                    retry = true;
                                }
                            }
                            let mut boundary_emitted = false;
                            while let Some((frame, value)) = next_change {
                                if frame <= span.offset {
                                    change_index += 1;
                                    next_change = m.changes.get(change_index).copied().filter(|&(f, _)| f < span_end);
                                    continue;
                                }
                                delta = value;
                                let (value_effective, _) = modulated_value(m.shape, base_at_parked, delta);
                                effective = value_effective;
                                let boundary = Some(frame - span.offset) == boundary_end;
                                if effective != last_emitted || boundary {
                                    let kind = if boundary { Slot::Boundary } else { Slot::Extra };
                                    if push(ParamEvent { frame, id: m.id, value: effective }, kind) {
                                        last_emitted = effective;
                                        m.sent = effective;
                                        boundary_emitted |= boundary;
                                    } else {
                                        retry = true;
                                    }
                                }
                                change_index += 1;
                                next_change = m.changes.get(change_index).copied().filter(|&(f, _)| f < span_end);
                            }
                            if let Some(frame) = boundary_end.filter(|&frame| frame > 0 || !send_start)
                                && !boundary_emitted
                                && !push(
                                    ParamEvent { frame: span.offset + frame, id: m.id, value: effective },
                                    Slot::Boundary,
                                )
                            {
                                retry = true;
                            }
                        }
                    }
                    if retry {
                        *parked_state = Parked::Due;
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
#[path = "slot_params_tests.rs"]
mod tests;
