// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Device groups in a chain (`docs/spec/device-groups.md` › Engine).
//!
//! A group is one slot of a [`Chain`](crate::chain::Chain): every branch gets a copy of the
//! group's input, runs its devices over it in order (the track's notes reach every branch's
//! instrument at their frames), and the branches are scaled by their volume and pan and summed.
//! The output is `dry × (1 − mix) + sum × mix`, times the output gain; mix and gain are smoothed
//! over 20 ms, and so are the branches' gains. A muted branch, or one left out while another is soloed, still runs its devices
//! and adds nothing. Every buffer is made when the graph is built, so running a group never
//! allocates, locks or waits beyond what its plug-ins do.
//!
//! The branches' plug-ins run at the same time (ADR 0038 › 4): each branch runs as far as it can
//! without waiting, hands its next plug-in its block and goes on as soon as that plug-in answers,
//! while the other branches' plug-ins are out too, so a group waits for its slowest branch, not
//! the sum of them. Each branch keeps its own events, so the order the answers come in never
//! changes what a branch makes, and the sum is the same, bit for bit.
//!
//! Latency: a branch's is the sum of its devices', the group's the largest of its branches' (at
//! most 2 s). Each branch is delayed by what it lacks of the group's, the dry signal by the
//! group's, so all of them line up, and the group reports its latency to the chain it is in.

#[cfg(test)]
use std::cell::Cell;
use std::time::Instant;

use suhina_device_api::{NoteEvent, ProcessContext, Role};
use suhina_model::{DeviceId, DeviceParam};

use crate::automation::DeviceLanes;
use crate::chain::ANSWER_SLICE;
use crate::chain::{DeviceSlot, MAX_BLOCK};
use crate::plugin::{Delay, OFFLINE_TIMEOUT, PluginSlot, Sent};
use crate::slot_factory::{Built, SlotFactory};

/// The parameters of a device group, by their stable ids, in index order: `(id, min, max,
/// default)`. `mix` is a fraction, `gain` decibels (at or below [`SILENT_DB`] silent), the
/// macros fractions.
pub const GROUP_PARAMS: [(&str, f64, f64, f64); 10] = [
    ("mix", 0.0, 1.0, 1.0),
    ("gain", SILENT_DB, 12.0, 0.0),
    ("macro.1", 0.0, 1.0, 0.0),
    ("macro.2", 0.0, 1.0, 0.0),
    ("macro.3", 0.0, 1.0, 0.0),
    ("macro.4", 0.0, 1.0, 0.0),
    ("macro.5", 0.0, 1.0, 0.0),
    ("macro.6", 0.0, 1.0, 0.0),
    ("macro.7", 0.0, 1.0, 0.0),
    ("macro.8", 0.0, 1.0, 0.0),
];
/// A group gain at or below this many decibels is silence (the knob's −inf).
pub const SILENT_DB: f64 = -96.0;
const MIX: usize = 0;
const GAIN: usize = 1;
/// Events one branch holds for a block, as a chain does.
const MAX_EVENTS: usize = 512;

/// The index of a device group's parameter `id` (`mix`, `gain`, `macro.1` … `macro.8`).
pub fn group_param_index(id: &str) -> Option<usize> {
    GROUP_PARAMS.iter().position(|(name, ..)| *name == id)
}

/// The values of a device group's parameters from its stored `params`, each limited to its
/// range, in [`GROUP_PARAMS`] order.
pub fn group_param_values(params: &[DeviceParam]) -> Vec<f64> {
    GROUP_PARAMS
        .iter()
        .map(|&(id, min, max, default)| {
            params
                .iter()
                .find(|p| p.id == id)
                .map_or(default, |p| if p.value.is_finite() { p.value.clamp(min, max) } else { default })
        })
        .collect()
}

/// Linear gain of `db` decibels, silence at or below [`SILENT_DB`].
fn db_to_gain(db: f64) -> f32 {
    if db <= SILENT_DB { 0.0 } else { 10f64.powf(db.min(12.0) / 20.0) as f32 }
}

/// A value that moves towards its target over about 20 ms, one frame at a time.
#[derive(Clone, Copy)]
struct Smoothed {
    value: f32,
    target: f32,
    coefficient: f32,
}

impl Smoothed {
    fn new(value: f32, sample_rate: u32) -> Self {
        // A one-pole filter whose time constant puts it within 1 % of the target after 20 ms.
        let tau = 0.02 / 4.6 * f64::from(sample_rate.max(1));
        Self { value, target: value, coefficient: (1.0 - (-1.0 / tau).exp()) as f32 }
    }

    fn next(&mut self) -> f32 {
        if self.value != self.target {
            self.value += (self.target - self.value) * self.coefficient;
            if (self.target - self.value).abs() < 1e-6 {
                self.value = self.target;
            }
        }
        self.value
    }
}

fn clear_run_delays(run: &mut BranchRun) {
    for slot in &mut run.slots {
        match slot {
            DeviceSlot::Device(device) | DeviceSlot::MidiDevice(device) => device.reset(),
            DeviceSlot::Group(group) => group.clear_suspended_delays(),
            DeviceSlot::Plugin(_) => {}
        }
    }
}

/// The keys, velocities and choke group a branch plays: a drum kit's pad, or every key and
/// velocity for an ordinary group's branch.
#[derive(Clone, Copy)]
pub(crate) struct Zone {
    key_low: u8,
    key_high: u8,
    velocity_low: u8,
    velocity_high: u8,
    /// The effective choke group: `own_choke` when set, otherwise the branch instrument's
    /// declared group (`Device::choke_group`).
    choke: u8,
    /// The branch's own choke group from the project; 0 lets the instrument supply its group.
    own_choke: u8,
    out_note: Option<u8>,
}

impl Zone {
    const FULL: Self =
        Self { key_low: 0, key_high: 127, velocity_low: 1, velocity_high: 127, choke: 0, own_choke: 0, out_note: None };

    pub(crate) fn of(branch: &suhina_model::Branch) -> Self {
        Self {
            key_low: branch.key_low,
            key_high: branch.key_high,
            velocity_low: branch.velocity_low,
            velocity_high: branch.velocity_high,
            choke: branch.choke,
            own_choke: branch.choke,
            out_note: branch.out_note,
        }
    }

    /// Whether a note at `key` and `velocity` (0 to 1) plays this branch.
    pub(crate) fn plays(&self, key: u8, velocity: f32) -> bool {
        if key < self.key_low || key > self.key_high {
            return false;
        }
        let velocity = suhina_model::velocity_step(velocity);
        (self.velocity_low..=self.velocity_high).contains(&velocity)
    }
}

/// The outgoing notes a branch's instruments hold, in trigger order, so a mapped note-off
/// releases the outgoing note its note-on started; a later edit of the branch's outgoing note
/// keeps the earlier held mapping. A fixed array: routing never allocates.
pub(crate) struct HeldOut {
    entries: [(u8, u8); 512],
    len: usize,
}

impl Default for HeldOut {
    fn default() -> Self {
        Self { entries: [(u8::MAX, u8::MAX); 512], len: 0 }
    }
}

impl HeldOut {
    fn record(&mut self, incoming: u8, outgoing: u8) {
        if let Some(slot) = self.entries.get_mut(self.len) {
            *slot = (incoming, outgoing);
            self.len += 1;
        }
    }

    fn holds_outgoing(&self, outgoing: u8) -> bool {
        self.entries[..self.len].iter().any(|&(_, held)| held == outgoing)
    }

    fn take(&mut self, incoming: u8) -> Option<u8> {
        let at = self.entries[..self.len].iter().position(|&(key, _)| key == incoming)?;
        let (_, outgoing) = self.entries[at];
        self.entries.copy_within(at + 1..self.len, at);
        self.len -= 1;
        Some(outgoing)
    }

    fn clear(&mut self) {
        self.len = 0;
    }
}

/// The choke group the branch's instrument declares, or 0 when it has none. The first
/// instrument among a branch's devices supplies the group; a nested instrument group (such as
/// a layered pad's `Layers` group) supplies the first group declared by its branches in order.
/// A nested drum kit keeps its pads' choke groups inside the kit and declares none.
fn instrument_choke_group(slots: &[DeviceSlot]) -> u8 {
    for slot in slots {
        match slot {
            DeviceSlot::Device(device) if device.info().role == Role::Instrument => {
                return device.choke_group().min(suhina_model::MAX_CHOKE_GROUP);
            }
            DeviceSlot::Group(group) if group.drum_kit => return 0,
            DeviceSlot::Group(group) if group.instrument => {
                return group
                    .branches
                    .iter()
                    .find_map(|branch| {
                        let choke = instrument_choke_group(&branch.slots);
                        (choke != 0).then_some(choke)
                    })
                    .unwrap_or(0);
            }
            _ => {}
        }
    }
    0
}

/// Fills `out` with the events `zone` hears: note-ons only when it plays them, mapped to the
/// branch's outgoing note when one is set, the note-off that releases it, every other event
/// always (so a note-off never hangs), and an all-notes-off before a note-on on a choke group,
/// cutting the branch's own tail and its neighbours'. A [`NoteEvent::Channel`] is kept with the
/// event it belongs to, including the all-notes-off its choke inserts and the note-on after it;
/// a marker for a note-on that is filtered out is dropped with it, so it cannot reach the next
/// event at the same frame. Never allocates: `out` keeps room for [`MAX_EVENTS`], and the excess
/// is left out.
pub(crate) fn route_events(
    zone: Zone,
    zones: &[Zone],
    pending: &[(usize, NoteEvent)],
    held: &mut HeldOut,
    out: &mut Vec<(usize, NoteEvent)>,
) {
    out.clear();
    let mut channel: Option<(usize, u8)> = None;
    for &(frame, event) in pending.iter().take(MAX_EVENTS) {
        if let NoteEvent::Channel(c) = event {
            channel = Some((frame, c.min(15)));
            continue;
        }
        let marker = channel.take().filter(|&(at, _)| at == frame);
        match event {
            NoteEvent::On { key, velocity } if velocity > 0.0 => {
                let choked = zone.choke != 0
                    && zones.iter().any(|other| other.choke == zone.choke && other.plays(key, velocity));
                let played = zone.plays(key, velocity);
                let outgoing = zone.out_note.unwrap_or(key);
                let on = NoteEvent::On { key: outgoing, velocity };
                if choked {
                    // The marker before the inserted all-notes-off and the one before the
                    // note-on, so a multitimbral instrument keeps the note's part for both.
                    let needed = 2 + marker.map_or(0, |_| 2);
                    if out.len() + needed <= MAX_EVENTS {
                        push_marked(out, frame, NoteEvent::AllNotesOff, marker);
                        held.clear();
                        if played && push_marked(out, frame, on, marker) {
                            held.record(key, outgoing);
                        }
                    }
                } else if played && push_marked(out, frame, on, marker) {
                    held.record(key, outgoing);
                }
            }
            NoteEvent::Off { key, velocity } => {
                if let Some(outgoing) = release_key(zone, held, key) {
                    push_marked(out, frame, NoteEvent::Off { key: outgoing, velocity }, marker);
                }
            }
            NoteEvent::On { key, velocity } if velocity <= 0.0 => {
                if let Some(outgoing) = release_key(zone, held, key) {
                    push_marked(out, frame, NoteEvent::Off { key: outgoing, velocity: 0.0 }, marker);
                }
            }
            NoteEvent::AllNotesOff => {
                held.clear();
                push_marked(out, frame, event, marker);
            }
            _ => {
                push_marked(out, frame, event, marker);
            }
        }
    }
}

/// The outgoing pitch a release for `key` takes: the pitch its held trigger started, or the
/// branch's fallback for a key this pad plays but never recorded. An unrelated key does not
/// release an active mapped pitch.
fn release_key(zone: Zone, held: &mut HeldOut, key: u8) -> Option<u8> {
    if let Some(outgoing) = held.take(key) {
        return Some(outgoing);
    }
    if key < zone.key_low || key > zone.key_high {
        return None;
    }
    let fallback = zone.out_note.unwrap_or(key);
    (!held.holds_outgoing(fallback)).then_some(fallback)
}

/// Pushes `event` for `zone`, with the [`NoteEvent::Channel`] marker that belongs to it, when
/// there is room for both. `false` when it does not fit.
fn push_marked(out: &mut Vec<(usize, NoteEvent)>, frame: usize, event: NoteEvent, marker: Option<(usize, u8)>) -> bool {
    let needed = 1 + marker.map_or(0, |_| 1);
    if out.len() + needed > MAX_EVENTS {
        return false;
    }
    if let Some((at, channel)) = marker {
        out.push((at, NoteEvent::Channel(channel)));
    }
    out.push((frame, event));
    true
}

/// The sends of a stored branch, padded to the fixed return slots.
fn sends_of(branch: &suhina_model::Branch, sample_rate: u32) -> [Smoothed; suhina_model::MAX_RETURNS] {
    let mut amounts = [0.0f32; suhina_model::MAX_RETURNS];
    for (slot, &amount) in amounts.iter_mut().zip(&branch.sends) {
        *slot = if amount.is_finite() { amount.clamp(0.0, 1.0) as f32 } else { 0.0 };
    }
    std::array::from_fn(|index| Smoothed::new(amounts[index], sample_rate))
}

/// One branch of a running group.
pub(crate) struct BranchRun {
    pub(crate) slots: Vec<DeviceSlot>,
    /// Each slot's device in the stored branch: one that cannot run has no slot.
    positions: Vec<usize>,
    /// Each slot's watch key ([`crate::spectrum::device_key`] of its path on the channel), for
    /// the analyser of a device inside the group.
    keys: Vec<usize>,
    /// Each slot's stable device id in the project, for its LFO scope watch.
    device_ids: Vec<DeviceId>,
    /// Each slot's parameter values, as the chain keeps them, so a graph swap can set the new
    /// values on running devices.
    values: Vec<Vec<f64>>,
    ids: Vec<String>,
    /// Each slot's manual sample slices, as the chain keeps them, so a graph swap can hand the
    /// new ones to a running Sampler.
    sample_slices: Vec<Option<std::sync::Arc<[f64]>>>,
    sample_edits: Vec<Option<std::sync::Arc<suhina_device_api::sample_edits::SampleEdits>>>,
    /// The lanes of its devices' automated parameters, by slot in the branch.
    lanes: DeviceLanes,
    buffer: Vec<f32>,
    /// Its gains, smoothed: its volume and pan while it is heard, 0 while it is muted or
    /// another branch is soloed.
    left: Smoothed,
    right: Smoothed,
    /// Its volume, pan, mute and solo, which its gains follow: a message moves them while the
    /// group plays (#763 › 4).
    mix: BranchMix,
    /// The keys and velocities it plays, and its choke group (`docs/spec/drum-kit.md`).
    zone: Zone,
    /// Post-fader sends to the group's returns, by return index, smoothed like gains.
    sends: [Smoothed; suhina_model::MAX_RETURNS],
    /// Outgoing notes this branch is holding, by incoming trigger key.
    held_out: HeldOut,
    /// The identities of the branch's devices, in order, so a graph swap can match a branch
    /// that moved to another pad, and tell a changed branch from one that stayed the same.
    identity: String,
    /// The delay its devices add together, in frames.
    pub(crate) latency: u32,
    /// Delays its output by what it lacks of the group's latency, so every branch lines up.
    delay: Delay,
    /// The span's events as they reach its next slot, and those of the plug-in being sent;
    /// room for [`MAX_EVENTS`], so running never allocates.
    events: Vec<(usize, NoteEvent)>,
    span_events: Vec<(usize, NoteEvent)>,
    /// This span: the next slot to run, the plug-in it waits for, and the plug-in that has just
    /// finished a block it was late with, so it is sent this one rather than waited for again.
    at: usize,
    out: Option<BranchOut>,
    caught_up: Option<usize>,
}

/// One shared effect return of a drum kit running in a group.
struct ReturnRun {
    /// The return's device chain, run like a branch over the sum of the pads' sends.
    run: BranchRun,
    /// The identities of the return's devices, in order, for graph swaps.
    identity: String,
}

/// A group's direct (pad and dry) output before its returns are added, delayed by the longest
/// return latency so the returns line up with it. Empty when the group has no returns.
/// The plug-in or nested group a branch waits for in this span.
#[derive(Clone, Copy)]
enum BranchOut {
    Plugin {
        slot: usize,
        /// It is still at a block it was late with (#506): nothing went out yet.
        behind: bool,
        /// When its block went, for an offline render's time limit.
        sent_at: Instant,
    },
    Group {
        slot: usize,
    },
}

/// Gives a running branch (or return) chain the settings of its fresh copy: its delay line,
/// keys, devices' parameters and sample slices, lanes, positions and values. Never allocates.
fn adopt_branch_run(running: &mut BranchRun, new: &mut BranchRun) {
    // A plug-in's latency can change without its identity: take the new delay line, with what
    // the old one holds when it is as long.
    std::mem::swap(&mut running.delay, &mut new.delay);
    running.delay.adopt(&mut new.delay);
    // The group may have moved in its chain: its devices' paths, and so their watch keys, are
    // the new ones.
    std::mem::swap(&mut running.keys, &mut new.keys);
    std::mem::swap(&mut running.device_ids, &mut new.device_ids);
    let lanes = &new.lanes;
    for (position, ((slot, values), new_slot)) in
        running.slots.iter_mut().zip(&new.values).zip(new.slots.iter_mut()).enumerate()
    {
        let replace_group = matches!(
            (&*slot, &*new_slot),
            (DeviceSlot::Group(running), DeviceSlot::Group(fresh)) if !running.can_adopt(fresh)
        );
        if replace_group {
            std::mem::swap(slot, new_slot);
        } else {
            match (&mut *slot, &mut *new_slot) {
                (DeviceSlot::Device(device) | DeviceSlot::MidiDevice(device), _) => {
                    if let Some(samples) = device.samples() {
                        if let Some(points) = new.sample_slices.get_mut(position) {
                            samples.swap_sample_slices(points);
                        }
                        if let Some(edits) = new.sample_edits.get_mut(position) {
                            samples.swap_sample_edits(edits);
                        }
                    }
                    // A parameter that follows a lane keeps its running value until the lane sets
                    // it in the next block.
                    for (index, &value) in
                        values.iter().enumerate().filter(|&(index, _)| !lanes.covers(position, index))
                    {
                        device.set_param(index, value);
                    }
                }
                (DeviceSlot::Group(group), DeviceSlot::Group(new_group)) => group.adopt(new_group),
                (DeviceSlot::Plugin(running), DeviceSlot::Plugin(fresh)) => running.adopt(fresh),
                _ => {}
            }
        }
        // A device that now delays by another amount than the copy the group was compensated
        // for gives its place to that copy (`chain::keeps_latency`).
        if !crate::chain::keeps_latency(slot, new_slot) {
            std::mem::swap(slot, new_slot);
        }
    }
    std::mem::swap(&mut running.lanes, &mut new.lanes);
    std::mem::swap(&mut running.positions, &mut new.positions);
    for (values, new_values) in running.values.iter_mut().zip(&new.values) {
        for (value, &new) in values.iter_mut().zip(new_values) {
            *value = new;
        }
    }
}

/// A device group in a chain.
pub(crate) struct GroupSlot {
    /// Its number among the channel's groups, in depth-first order ([`crate::group_number`]):
    /// what a branch message names it by.
    pub(crate) number: usize,
    pub(crate) branches: Vec<BranchRun>,
    /// A drum kit's shared effect returns, each fed by the pads' post-fader sends.
    returns: Vec<ReturnRun>,
    /// The branches that need audio processing this graph: every branch of an ordinary group,
    /// and the configured or populated pads of a drum kit. Prepared outside the audio callback.
    active: Vec<usize>,
    /// Every branch's zone, indexed as `branches`, so note and choke routing still knows the
    /// silent pads when only `active` branches run.
    zones: Vec<Zone>,
    /// Branch spans processed since this group was built; deterministic instrumentation.
    processed: u64,
    /// Active branch visits during block preparation (tests only).
    #[cfg(test)]
    visits: Cell<u64>,
    /// Whether this group is a drum kit.
    pub(crate) drum_kit: bool,
    mix: Smoothed,
    gain: Smoothed,
    /// Its parameter values, in [`GROUP_PARAMS`] order.
    values: Vec<f64>,
    /// Whether a branch holds an instrument: it plays the notes and has no dry signal.
    pub(crate) instrument: bool,
    /// The dry signal of the current span, delayed by the group's latency.
    dry: Vec<f32>,
    dry_delay: Delay,
    /// Pads and dry signal of the current span before returns are added, delayed by the longest
    /// return latency; empty when the group has no returns.
    direct: Vec<f32>,
    direct_delay: Delay,
    /// Whether the current span's pads have been summed into the returns and the return chains
    /// started. A return with a hosted plug-in can leave the group waiting after `finish`; the
    /// next `finish` applies its delay and mixes once the answers are in.
    returns_started: bool,
    midi_scratch: Vec<(usize, NoteEvent)>,
}

/// A branch device's identity for matching branches across a graph swap. A group keeps a stable
/// key by its device id: edits inside it (a pad sample, a branch identity) are adopted by the
/// nested group itself, not treated as a different device in the enclosing branch.
fn branch_device_identity(device: &suhina_model::Device, built: &str) -> String {
    if device.enabled && matches!(device.kind, suhina_model::DeviceKind::Group(_)) && device.id.is_some() {
        format!("group#{}", device.id.0)
    } else {
        format!("{built}#{}", device.id.0)
    }
}

/// Whether a drum kit pad has anything that can make or carry sound. A default Sampler with no
/// sample is silent and needs no branch span; a loaded Sampler, another instrument, an effect or
/// a nested group keeps its branch processing.
fn drum_pad_active(branch: &suhina_model::Branch) -> bool {
    branch.devices.iter().any(|device| {
        !matches!(&device.kind, suhina_model::DeviceKind::Builtin(id) if id == "sampler")
            || device.sample_file().is_some()
    })
}

impl SlotFactory<'_> {
    /// A group of the stored `group` at `path` on the channel, with its branches built; `depth`
    /// is how many groups it is in. A group never runs deeper than the model allows, so a
    /// malformed one cannot recurse without end.
    pub(crate) fn group(
        &mut self,
        stored: &suhina_model::Device,
        group: &suhina_model::DeviceGroup,
        depth: usize,
        path: &[usize],
    ) -> Option<Built> {
        if depth >= suhina_model::MAX_DEVICE_GROUP_DEPTH {
            return None;
        }
        let any_solo = group.branches.iter().any(|b| b.solo);
        let mut branches = Vec::with_capacity(group.branches.len());
        let mut ids = Vec::with_capacity(group.branches.len());
        let mut active = Vec::new();
        let mut zones = Vec::with_capacity(group.branches.len());
        for (b, branch) in group.branches.iter().enumerate().take(suhina_model::MAX_DRUM_PADS) {
            let mut zone = Zone::of(branch);
            let runs = !group.drum_kit || drum_pad_active(branch);
            let mut run = BranchRun {
                slots: Vec::new(),
                positions: Vec::new(),
                keys: Vec::new(),
                device_ids: Vec::new(),
                values: Vec::new(),
                ids: Vec::new(),
                sample_slices: Vec::new(),
                sample_edits: Vec::new(),
                lanes: DeviceLanes::none(),
                buffer: if runs { vec![0.0; MAX_BLOCK * 2] } else { Vec::new() },
                left: Smoothed::new(0.0, self.sample_rate),
                right: Smoothed::new(0.0, self.sample_rate),
                mix: BranchMix { volume: branch.volume, pan: branch.pan, mute: branch.mute, solo: branch.solo },
                zone,
                sends: sends_of(branch, self.sample_rate),
                held_out: HeldOut::default(),
                identity: String::new(),
                latency: 0,
                delay: Delay::new(0),
                events: if runs { Vec::with_capacity(MAX_EVENTS) } else { Vec::new() },
                span_events: if runs { Vec::with_capacity(MAX_EVENTS) } else { Vec::new() },
                at: 0,
                out: None,
                caught_up: None,
            };
            // What the branch runs, each device with its id: a group whose devices traded
            // places, even two of the same kind, starts again instead of each running device
            // taking the other's settings. A silent drum pad has no slots; its identity still
            // names its devices so a swap can tell an untouched pad from a changed one.
            let mut identity = Vec::new();
            if runs {
                active.push(b);
                for (i, device) in branch.devices.iter().enumerate() {
                    let mut inner = path.to_vec();
                    inner.extend([b, i]);
                    let slot = run.slots.len();
                    if let Some(mut built) = self.device(device, depth + 1, &inner, (&mut run.lanes, slot)) {
                        // The devices before it in its branch delay its sound; the chain adds the
                        // delay before the group.
                        crate::chain::set_song_delay(&mut built.slot, run.latency);
                        run.lanes.delay_slot(slot, run.latency);
                        run.latency = run.latency.saturating_add(built.latency);
                        run.slots.push(built.slot);
                        run.positions.push(i);
                        run.keys.push(crate::spectrum::device_key(&inner));
                        run.device_ids.push(device.id);
                        identity.push(branch_device_identity(device, &built.id));
                        run.ids.push(built.id);
                        run.values.push(built.values);
                        run.sample_slices.push(built.slices);
                        run.sample_edits.push(built.edits);
                    }
                }
            } else {
                for device in &branch.devices {
                    let id = match &device.kind {
                        suhina_model::DeviceKind::Builtin(id) => id.as_str(),
                        _ => "device",
                    };
                    identity.push(branch_device_identity(device, id));
                }
            }
            run.identity = identity.join(",");
            // A pad or branch without a choke group of its own joins the group its instrument
            // declares (the Hi-hat's Choke Group), so Drum Synth instances on different pads
            // choke one another.
            if zone.own_choke == 0 {
                zone.choke = instrument_choke_group(&run.slots);
            }
            run.zone = zone;
            zones.push(zone);
            let (left, right) = run.mix.heard_gains(any_solo);
            (run.left.value, run.left.target, run.right.value, run.right.target) = (left, left, right, right);
            ids.push(run.identity.clone());
            branches.push(run);
        }
        let values = group_param_values(&stored.params);
        let mix = values.get(MIX).copied().unwrap_or(1.0);
        let gain = values.get(GAIN).copied().unwrap_or(0.0);
        // A MIDI effect may lead the instrument in its branch. A drum kit is an instrument even
        // while its pads are empty, so it never passes a track's notes through as an effect.
        let instrument = group.drum_kit || branches.iter().any(|b| b.slots.iter().any(is_instrument));
        let cap = self.sample_rate.saturating_mul(crate::MAX_LATENCY_SECONDS);
        let (latency, delays) = compensation(branches.iter().map(|b| b.latency), cap);
        for (branch, delay) in branches.iter_mut().zip(delays) {
            // An empty pad runs no span, so it needs no alignment delay storage either.
            branch.delay = Delay::new(if branch.buffer.is_empty() { 0 } else { delay as usize });
        }
        // Shared returns are built like branches, fed by the pads' sends. Their longest latency
        // delays the rest of the group so returns and pads line up.
        let mut returns: Vec<ReturnRun> = Vec::new();
        let mut return_latency = 0u32;
        if group.drum_kit {
            for (r, ret) in group.returns.iter().enumerate().take(suhina_model::MAX_RETURNS) {
                let mut run = BranchRun {
                    slots: Vec::new(),
                    positions: Vec::new(),
                    keys: Vec::new(),
                    device_ids: Vec::new(),
                    values: Vec::new(),
                    ids: Vec::new(),
                    sample_slices: Vec::new(),
                    sample_edits: Vec::new(),
                    lanes: DeviceLanes::none(),
                    buffer: vec![0.0; MAX_BLOCK * 2],
                    left: Smoothed::new(0.0, self.sample_rate),
                    right: Smoothed::new(0.0, self.sample_rate),
                    mix: BranchMix { volume: ret.volume, pan: 0.0, mute: ret.mute, solo: false },
                    zone: Zone::FULL,
                    sends: [Smoothed::new(0.0, self.sample_rate); suhina_model::MAX_RETURNS],
                    held_out: HeldOut::default(),
                    identity: String::new(),
                    latency: 0,
                    delay: Delay::new(0),
                    events: Vec::with_capacity(MAX_EVENTS),
                    span_events: Vec::with_capacity(MAX_EVENTS),
                    at: 0,
                    out: None,
                    caught_up: None,
                };
                let mut identity = Vec::new();
                for (i, device) in ret.devices.iter().enumerate() {
                    let mut inner = path.to_vec();
                    inner.extend([suhina_model::MAX_DRUM_PADS + r, i]);
                    let slot = run.slots.len();
                    if let Some(mut built) = self.device(device, depth + 1, &inner, (&mut run.lanes, slot)) {
                        // Return audio arrives after the pads' alignment delay and the return
                        // devices before it, so its automation and context are planned there.
                        let before = run.latency.saturating_add(latency);
                        crate::chain::set_song_delay(&mut built.slot, before);
                        run.lanes.delay_slot(slot, before);
                        run.latency = run.latency.saturating_add(built.latency);
                        run.slots.push(built.slot);
                        run.positions.push(i);
                        run.keys.push(crate::spectrum::device_key(&inner));
                        run.device_ids.push(device.id);
                        identity.push(branch_device_identity(device, &built.id));
                        run.ids.push(built.id);
                        run.values.push(built.values);
                        run.sample_slices.push(built.slices);
                        run.sample_edits.push(built.edits);
                    }
                }
                let identity = identity.join(",");
                run.identity = identity.clone();
                let (left, right) = run.mix.heard_gains(false);
                (run.left.value, run.left.target, run.right.value, run.right.target) = (left, left, right, right);
                return_latency = return_latency.max(run.latency);
                returns.push(ReturnRun { run, identity });
            }
        }
        for ret in &mut returns {
            ret.run.delay = Delay::new((return_latency.saturating_sub(ret.run.latency)).min(cap) as usize);
        }
        let total_latency = latency.saturating_add(return_latency);
        let has_returns = !returns.is_empty();
        let slot = GroupSlot {
            number: usize::MAX,
            branches,
            returns,
            active,
            zones,
            processed: 0,
            #[cfg(test)]
            visits: Cell::new(0),
            drum_kit: group.drum_kit,
            // An instrument group has no dry signal.
            mix: Smoothed::new(if instrument { 1.0 } else { mix as f32 }, self.sample_rate),
            gain: Smoothed::new(db_to_gain(gain), self.sample_rate),
            values: values.clone(),
            instrument,
            dry: vec![0.0; MAX_BLOCK * 2],
            dry_delay: Delay::new(if instrument { 0 } else { latency.min(cap) as usize }),
            direct: if has_returns { vec![0.0; MAX_BLOCK * 2] } else { Vec::new() },
            direct_delay: Delay::new(if has_returns { return_latency.min(cap) as usize } else { 0 }),
            returns_started: false,
            midi_scratch: Vec::with_capacity(MAX_EVENTS),
        };
        Some(Built {
            slot: DeviceSlot::Group(Box::new(slot)),
            id: format!("group[{}]", ids.join("|")),
            values,
            latency: total_latency,
            slices: None,
            edits: None,
        })
    }
}

/// The actual latency of the slowest branch and each branch's alignment delay. Delay storage
/// stays bounded during preparation, but the reported latency does not: graph construction
/// must reject an oversized path, including one hidden inside a nested group.
pub(crate) fn compensation(latencies: impl Iterator<Item = u32>, cap: u32) -> (u32, Vec<u32>) {
    let latencies: Vec<u32> = latencies.collect();
    let most = latencies.iter().copied().max().unwrap_or(0);
    (most, latencies.iter().map(|&l| (most - l).min(cap)).collect())
}

/// Hands `visit` the live values of each device among `slots` and inside their groups, with the
/// device's path (`crate::meters::readout_step`) from `parent`. Never allocates.
pub(crate) fn visit_readouts(
    slots: &[DeviceSlot],
    positions: &[usize],
    parent: u64,
    visit: &mut dyn FnMut(u64, [f32; suhina_device_api::MAX_READOUTS]),
) {
    for (slot, &position) in slots.iter().zip(positions) {
        let path = crate::meters::readout_step(parent, position);
        match slot {
            DeviceSlot::Device(device) => {
                if let Some(values) = device.readouts() {
                    visit(path, values);
                }
            }
            DeviceSlot::Group(group) => {
                for (index, branch) in group.branches.iter().enumerate() {
                    if branch.slots.is_empty() {
                        continue;
                    }
                    let branch_path = crate::meters::readout_step(path, index);
                    visit_readouts(&branch.slots, &branch.positions, branch_path, visit);
                }
                for (index, ret) in group.returns.iter().enumerate() {
                    if ret.run.slots.is_empty() {
                        continue;
                    }
                    let ret_path = crate::meters::readout_step(path, suhina_model::MAX_DRUM_PADS + index);
                    visit_readouts(&ret.run.slots, &ret.run.positions, ret_path, visit);
                }
            }
            _ => {}
        }
    }
}

/// Hands `visit` the active sample read heads of each device among `slots` and inside their
/// groups, with the device's path key from `parent`. Never allocates.
pub(crate) fn visit_sample_positions(
    slots: &[DeviceSlot],
    positions: &[usize],
    parent: u64,
    visit: &mut dyn FnMut(u64, [Option<f32>; 32]),
) {
    for (slot, &position) in slots.iter().zip(positions) {
        let path = crate::meters::readout_step(parent, position);
        match slot {
            DeviceSlot::Device(device) => {
                let Some(positions) = device.samples_ref().map(|source| source.sample_positions()) else { continue };
                if positions.iter().any(Option::is_some) {
                    visit(path, positions);
                }
            }
            DeviceSlot::Group(group) => {
                for (index, branch) in group.branches.iter().enumerate() {
                    if branch.slots.is_empty() {
                        continue;
                    }
                    let branch_path = crate::meters::readout_step(path, index);
                    visit_sample_positions(&branch.slots, &branch.positions, branch_path, visit);
                }
                for (index, ret) in group.returns.iter().enumerate() {
                    if ret.run.slots.is_empty() {
                        continue;
                    }
                    let ret_path = crate::meters::readout_step(path, suhina_model::MAX_DRUM_PADS + index);
                    visit_sample_positions(&ret.run.slots, &ret.run.positions, ret_path, visit);
                }
            }
            _ => {}
        }
    }
}

/// What a branch's gains follow.
#[derive(Debug, Clone, Copy)]
struct BranchMix {
    volume: f64,
    pan: f64,
    mute: bool,
    solo: bool,
}

impl BranchMix {
    /// Its gains while `any_solo` says whether a branch of its group is soloed: 0 while it is
    /// muted or left out by a solo, else [`branch_gains`].
    fn heard_gains(&self, any_solo: bool) -> (f32, f32) {
        if self.mute || (any_solo && !self.solo) { (0.0, 0.0) } else { branch_gains(self.volume, self.pan) }
    }
}

/// A branch's gains: its volume, and its pan by the equal-power law a track's channel uses,
/// centered at unity.
fn branch_gains(volume: f64, pan: f64) -> (f32, f32) {
    let volume = if volume.is_finite() { volume.max(0.0) } else { 0.0 };
    let (left, right) = suhina_dsp::pan::gains(pan);
    let scale = volume * std::f64::consts::SQRT_2;
    ((left * scale) as f32, (right * scale) as f32)
}

pub(crate) fn is_instrument(slot: &DeviceSlot) -> bool {
    match slot {
        DeviceSlot::Device(device) => device.info().role == Role::Instrument,
        DeviceSlot::Plugin(slot) => slot.instrument,
        DeviceSlot::Group(group) => group.instrument,
        DeviceSlot::MidiDevice(_) => false,
    }
}

/// Numbers the groups among `slots` and inside them in depth-first order of the stored
/// `devices` they were built from (`positions` maps a slot to its device), as
/// [`crate::group_number`] counts: a group that does not run still takes its number, and so do
/// those inside it. Never allocates.
pub(crate) fn number_groups(
    slots: &mut [DeviceSlot],
    positions: &[usize],
    devices: &[suhina_model::Device],
    counter: &mut usize,
) {
    for (index, device) in devices.iter().enumerate() {
        let Some(group) = device.as_group() else { continue };
        let number = *counter;
        *counter += 1;
        let slot = positions.iter().position(|&p| p == index).and_then(|slot| slots.get_mut(slot));
        match slot {
            Some(DeviceSlot::Group(running)) => {
                running.number = number;
                for (b, branch) in group.branches.iter().enumerate() {
                    match running.branches.get_mut(b) {
                        Some(run) => number_groups(&mut run.slots, &run.positions, &branch.devices, counter),
                        None => *counter += crate::count_groups(&branch.devices),
                    }
                }
                for (r, ret) in group.returns.iter().enumerate() {
                    match running.returns.get_mut(r) {
                        Some(run) => number_groups(&mut run.run.slots, &run.run.positions, &ret.devices, counter),
                        None => *counter += crate::count_groups(&ret.devices),
                    }
                }
            }
            _ => {
                *counter += group.branches.iter().map(|b| crate::count_groups(&b.devices)).sum::<usize>();
                *counter += group.returns.iter().map(|r| crate::count_groups(&r.devices)).sum::<usize>();
            }
        }
    }
}

/// The running group numbered `number` among `slots` and inside them. Never allocates.
pub(crate) fn find_group(slots: &mut [DeviceSlot], number: usize) -> Option<&mut GroupSlot> {
    for slot in slots {
        if let DeviceSlot::Group(group) = slot {
            if group.number == number {
                return Some(group);
            }
            for branch in &mut group.branches {
                if let Some(found) = find_group(&mut branch.slots, number) {
                    return Some(found);
                }
            }
            for ret in &mut group.returns {
                if let Some(found) = find_group(&mut ret.run.slots, number) {
                    return Some(found);
                }
            }
        }
    }
    None
}

impl GroupSlot {
    /// How many branch spans this group has processed; test instrumentation.
    #[cfg(test)]
    pub(crate) fn processed_branches(&self) -> u64 {
        self.processed
    }

    pub(crate) fn clear_suspended_delays(&mut self) {
        self.dry_delay.clear();
        self.direct_delay.clear();
        for &index in &self.active {
            let Some(branch) = self.branches.get_mut(index) else { continue };
            branch.delay.clear();
            clear_run_delays(branch);
        }
        for ret in &mut self.returns {
            ret.run.delay.clear();
            clear_run_delays(&mut ret.run);
        }
    }

    /// Moves branch `branch`'s volume (linear, at most +6 dB), pan (-1 to 1), mute or solo (on
    /// at 0.5 and above): its gains, and with a solo every branch's, go to their new targets and
    /// get there smoothed. Ignored for a branch it does not have or a value that is not finite.
    /// Never allocates.
    pub(crate) fn set_branch(&mut self, branch: usize, what: crate::BranchValue, value: f64) {
        if !value.is_finite() {
            return;
        }
        if branch >= suhina_model::MAX_DRUM_PADS {
            let Some(ret) = self.returns.get_mut(branch - suhina_model::MAX_DRUM_PADS) else { return };
            let run = &mut ret.run;
            match what {
                crate::BranchValue::Volume => {
                    run.mix.volume = value.clamp(0.0, suhina_model::automation::MAX_VOLUME);
                }
                crate::BranchValue::Mute => run.mix.mute = value >= 0.5,
                crate::BranchValue::Pan | crate::BranchValue::Solo => return,
            }
            let (left, right) = run.mix.heard_gains(false);
            run.left.target = left;
            run.right.target = right;
            return;
        }
        let Some(run) = self.branches.get_mut(branch) else { return };
        match what {
            crate::BranchValue::Volume => run.mix.volume = value.clamp(0.0, suhina_model::automation::MAX_VOLUME),
            crate::BranchValue::Pan => run.mix.pan = value.clamp(-1.0, 1.0),
            crate::BranchValue::Mute => run.mix.mute = value >= 0.5,
            crate::BranchValue::Solo => run.mix.solo = value >= 0.5,
        }
        let any_solo = self.branches.iter().any(|b| b.mix.solo);
        for run in &mut self.branches {
            let (left, right) = run.mix.heard_gains(any_solo);
            run.left.target = left;
            run.right.target = right;
        }
    }

    /// Sets a pad's post-fader send to return `return_index`: its linear level 0 to 1. Ignored
    /// for a pad or return the running kit does not have. Never allocates.
    pub(crate) fn set_pad_send(&mut self, pad: usize, return_index: usize, value: f64) {
        if !value.is_finite() {
            return;
        }
        let Some(run) = self.branches.get_mut(pad) else { return };
        let Some(send) = run.sends.get_mut(return_index) else { return };
        send.target = value.clamp(0.0, 1.0) as f32;
    }

    /// The running pad (or ordinary group branch) or shared return at `branch`: a drum kit's
    /// returns are addressed as `MAX_DRUM_PADS + return_index`, as in device paths.
    fn branch_or_return_mut(&mut self, branch: usize) -> Option<&mut BranchRun> {
        if branch < suhina_model::MAX_DRUM_PADS {
            self.branches.get_mut(branch)
        } else {
            self.returns.get_mut(branch - suhina_model::MAX_DRUM_PADS).map(|ret| &mut ret.run)
        }
    }

    /// Sets parameter `param` of the device at index `position` in branch `branch`, a built-in or a
    /// plug-in (a group inside it has a number of its own, which its messages name): what the
    /// branch keeps of its values follows. Ignored for a branch or a device it does not have.
    /// Never allocates.
    pub(crate) fn set_device_param(&mut self, branch: usize, position: usize, param: usize, value: f64) {
        let Some(run) = self.branch_or_return_mut(branch) else { return };
        let Some(index) = run.positions.iter().position(|&p| p == position) else { return };
        match run.slots.get_mut(index) {
            Some(DeviceSlot::Device(device) | DeviceSlot::MidiDevice(device)) => {
                device.set_param(param, value);
                if let Some(slot) = run.values.get_mut(index).and_then(|values| values.get_mut(param)) {
                    *slot = device.param(param).unwrap_or(value);
                }
            }
            Some(DeviceSlot::Plugin(plugin)) => {
                if let Ok(id) = u32::try_from(param) {
                    plugin.params.set(id, value);
                }
            }
            Some(DeviceSlot::Group(group)) => {
                group.set_param(param, value);
                if let (Some(slot), Some(&set)) =
                    (run.values.get_mut(index).and_then(|values| values.get_mut(param)), group.values().get(param))
                {
                    *slot = set;
                }
            }
            None => {}
        }
    }

    /// Sets its parameter `param` ([`GROUP_PARAMS`] order). Never allocates.
    pub(crate) fn set_param(&mut self, param: usize, value: f64) {
        let Some(&(_, min, max, _)) = GROUP_PARAMS.get(param) else { return };
        if !value.is_finite() {
            return;
        }
        let value = value.clamp(min, max);
        if let Some(slot) = self.values.get_mut(param) {
            *slot = value;
        }
        match param {
            MIX if !self.instrument => self.mix.target = value as f32,
            GAIN => self.gain.target = db_to_gain(value),
            _ => {}
        }
    }

    /// Adds the delay before this group to its hosted contexts and native automation lanes.
    pub(crate) fn add_song_delay(&mut self, before: u32) {
        for branch in &mut self.branches {
            branch.lanes.add_delay(before);
            for slot in &mut branch.slots {
                crate::chain::set_song_delay(slot, before);
            }
        }
        for ret in &mut self.returns {
            ret.run.lanes.add_delay(before);
            for slot in &mut ret.run.slots {
                crate::chain::set_song_delay(slot, before);
            }
        }
    }

    /// Plans device lanes at the time of their input, including the outer chain's input delay.
    pub(crate) fn plan(&mut self, songs: &crate::plugin::SongHistory, input: u32, frames: usize) {
        for &index in &self.active {
            let Some(branch) = self.branches.get_mut(index) else { continue };
            #[cfg(test)]
            self.visits.set(self.visits.get().saturating_add(1));
            branch.lanes.plan_delayed(songs, input, frames);
            for slot in &mut branch.slots {
                if let DeviceSlot::Group(group) = slot {
                    group.plan(songs, input, frames);
                }
            }
        }
        for ret in &mut self.returns {
            ret.run.lanes.plan_delayed(songs, input, frames);
            for slot in &mut ret.run.slots {
                if let DeviceSlot::Group(group) = slot {
                    group.plan(songs, input, frames);
                }
            }
        }
    }

    /// How many active branches preparation visited; test instrumentation.
    #[cfg(test)]
    pub(crate) fn visited_branches(&self) -> u64 {
        self.visits.get()
    }

    /// Its parameter values, in [`GROUP_PARAMS`] order.
    pub(crate) fn values(&self) -> &[f64] {
        &self.values
    }

    /// Hands each plug-in slot the active pads and returns hold to `visit`, skipping inactive
    /// pads. Never allocates.
    pub(crate) fn visit_plugins_mut(&mut self, visit: &mut dyn FnMut(&mut PluginSlot)) {
        for &index in &self.active {
            if let Some(branch) = self.branches.get_mut(index) {
                #[cfg(test)]
                self.visits.set(self.visits.get().saturating_add(1));
                branch.visit_plugins_mut(visit);
            }
        }
        for ret in &mut self.returns {
            ret.run.visit_plugins_mut(visit);
        }
    }

    /// [`Self::visit_plugins_mut`], sharing the slots for reading.
    pub(crate) fn visit_plugins(&self, visit: &mut dyn FnMut(&PluginSlot)) {
        for &index in &self.active {
            if let Some(branch) = self.branches.get(index) {
                #[cfg(test)]
                self.visits.set(self.visits.get().saturating_add(1));
                branch.visit_plugins(visit);
            }
        }
        for ret in &self.returns {
            ret.run.visit_plugins(visit);
        }
    }

    /// Whether this running group can take `fresh`'s edit in place: the same kind and count
    /// of branches. A group whose branches were added or removed is replaced as a whole.
    pub(crate) fn can_adopt(&self, fresh: &GroupSlot) -> bool {
        self.drum_kit == fresh.drum_kit && self.branches.len() == fresh.branches.len()
    }

    /// Takes the settings of `fresh`, a group built for the same devices after an edit: branch
    /// gains, mute and solo, mix and gain (smoothed from where they are), its devices'
    /// parameter values, and its number. Its own running devices stay; branches that did not
    /// change keep running, branches that moved follow their devices, and changed branches take
    /// the fresh slots the graph was built and compensated with. Never allocates: every value
    /// moves between the two groups.
    pub(crate) fn adopt(&mut self, fresh: &mut GroupSlot) {
        // The edit can have added or removed groups before this one: the session names a group
        // by its number in the new project, so the running slot takes the number it is built with.
        self.number = fresh.number;
        self.instrument = fresh.instrument;
        self.drum_kit = fresh.drum_kit;
        std::mem::swap(&mut self.dry_delay, &mut fresh.dry_delay);
        self.dry_delay.adopt(&mut fresh.dry_delay);
        self.mix.target = fresh.mix.target;
        self.gain.target = fresh.gain.target;
        std::mem::swap(&mut self.active, &mut fresh.active);
        std::mem::swap(&mut self.zones, &mut fresh.zones);
        for (value, &new) in self.values.iter_mut().zip(&fresh.values) {
            *value = new;
        }
        let count = self.branches.len().min(fresh.branches.len());
        // Match each unchanged branch, wherever it moved, with the fresh branch built for its
        // new place. Settle it before moving it; its old state, and the fresh placeholders the
        // moves displaced, ride out in `fresh` and are dropped off the audio thread with it.
        let mut claimed = [false; suhina_model::MAX_DRUM_PADS];
        for old_index in 0..count {
            let target = {
                let identity = &self.branches[old_index].identity;
                (0..count).find(|&i| !claimed[i] && fresh.branches[i].identity == *identity)
            };
            let Some(target) = target else { continue };
            claimed[target] = true;
            {
                let running = &mut self.branches[old_index];
                let new = &mut fresh.branches[target];
                running.left.target = new.left.target;
                running.right.target = new.right.target;
                running.mix = new.mix;
                for (running_send, new_send) in running.sends.iter_mut().zip(&new.sends) {
                    running_send.target = new_send.target;
                }
                running.zone = self.zones.get(target).copied().unwrap_or(new.zone);
                adopt_branch_run(running, new);
            }
            std::mem::swap(&mut self.branches[old_index], &mut fresh.branches[target]);
        }
        // Every branch place now holds either its running branch (a matched one) or its fresh
        // placeholder built with the new graph; anything left in `fresh` is old state to dispose.
        for index in 0..count {
            std::mem::swap(&mut self.branches[index], &mut fresh.branches[index]);
        }
        // Returns: match unchanged ones, replace changed ones; when a return was added or
        // removed, the fresh set replaces the old (their effect tails start anew).
        if self.returns.len() != fresh.returns.len() {
            std::mem::swap(&mut self.returns, &mut fresh.returns);
        } else {
            for (running, new) in self.returns.iter_mut().zip(fresh.returns.iter_mut()) {
                if running.identity == new.identity {
                    running.run.left.target = new.run.left.target;
                    running.run.right.target = new.run.right.target;
                    running.run.mix = new.run.mix;
                    adopt_branch_run(&mut running.run, &mut new.run);
                } else {
                    std::mem::swap(running, new);
                }
            }
        }
        std::mem::swap(&mut self.direct, &mut fresh.direct);
        std::mem::swap(&mut self.direct_delay, &mut fresh.direct_delay);
        self.direct_delay.adopt(&mut fresh.direct_delay);
    }

    /// Runs the group over `buffer`'s frames `from..to` (interleaved stereo, frames counted from
    /// the block's start), with `pending`, the notes at their frames in the block. The branches'
    /// plug-ins are out at the same time, each waited for until `deadline` (offline, until
    /// [`OFFLINE_TIMEOUT`] after it went). Never allocates.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run(
        &mut self,
        buffer: &mut [f32],
        from: usize,
        to: usize,
        pending: &[(usize, NoteEvent)],
        context: &ProcessContext,
        sample_rate: f64,
        deadline: Option<Instant>,
        capture: Option<&crate::chain::Capture<'_>>,
        scope: Option<&crate::scope::Capture<'_>>,
    ) {
        if to <= from {
            return;
        }
        let run = Span { from, to, context, sample_rate, deadline, capture, scope };
        self.begin(buffer, pending, &run);
        loop {
            while self.is_waiting() {
                let until = self.limit(deadline).unwrap_or_else(crate::clock::now);
                if self.answered(until, deadline) {
                    self.resume(&run);
                }
            }
            self.finish(buffer, &run);
            if !self.is_waiting() {
                break;
            }
        }
    }

    /// Starts every branch without waiting, including those inside nested groups. Their
    /// answers are collected by the chain's scheduler through `answered` and `resume`.
    pub(crate) fn begin(&mut self, buffer: &[f32], pending: &[(usize, NoteEvent)], run: &Span<'_>) {
        let (from, to) = (run.from, run.to);
        if to <= from {
            return;
        }
        self.returns_started = false;
        let Self { branches, active, zones, processed, midi_scratch, dry, dry_delay, .. } = self;
        // Refresh the instrument-declared choke groups so a Voice or Choke Group change takes
        // effect without rebuilding the graph.
        for (branch, zone) in branches.iter().zip(zones.iter_mut()) {
            if zone.own_choke == 0 {
                zone.choke = instrument_choke_group(&branch.slots);
            }
        }
        let Some(input) = buffer.get(from * 2..to * 2) else { return };
        let Some(dry) = dry.get_mut(from * 2..to * 2) else { return };
        dry.copy_from_slice(input);
        dry_delay.run(dry);
        let mut ran = 0u64;
        for &index in active.iter() {
            let Some(branch) = branches.get_mut(index) else { continue };
            let zone = zones.get(index).copied().unwrap_or(branch.zone);
            let Some(span) = branch.buffer.get_mut(from * 2..to * 2) else { continue };
            span.copy_from_slice(input);
            route_events(zone, zones, pending, &mut branch.held_out, &mut branch.events);
            branch.at = 0;
            branch.out = None;
            branch.caught_up = None;
            branch.advance(midi_scratch, run);
            ran = ran.saturating_add(1);
        }
        *processed = processed.saturating_add(ran);
    }

    /// Takes ready answers and advances their branches and returns, without waiting for the
    /// others.
    pub(crate) fn resume(&mut self, run: &Span<'_>) {
        let Self { branches, active, returns, midi_scratch, .. } = self;
        for index in 0..active.len() {
            let Some(&branch_index) = active.get(index) else { continue };
            let Some(branch) = branches.get_mut(branch_index) else { continue };
            if branch.out.is_some() && branch.answered(crate::clock::now(), run.deadline) {
                branch.collect(run);
                if branch.out.is_none() {
                    branch.advance(midi_scratch, run);
                }
            }
        }
        for ret in returns.iter_mut() {
            let branch = &mut ret.run;
            if branch.out.is_some() && branch.answered(crate::clock::now(), run.deadline) {
                branch.collect(run);
                if branch.out.is_none() {
                    branch.advance(midi_scratch, run);
                }
            }
        }
    }

    pub(crate) fn is_waiting(&self) -> bool {
        self.active.iter().any(|&index| self.branches.get(index).is_some_and(|b| b.out.is_some()))
            || self.returns.iter().any(|ret| ret.run.out.is_some())
    }

    /// Whether any branch or return can advance. A wait is bounded by `until`, even through
    /// nested groups, so a worker can return to its other chains and newly queued jobs.
    pub(crate) fn answered(&mut self, until: Instant, deadline: Option<Instant>) -> bool {
        if !self.is_waiting() {
            return true;
        }
        let now = crate::clock::now();
        let Self { branches, active, returns, .. } = self;
        if active
            .iter()
            .any(|&index| branches.get_mut(index).is_some_and(|b| b.out.is_some() && b.answered(now, deadline)))
            || returns.iter_mut().any(|ret| ret.run.out.is_some() && ret.run.answered(now, deadline))
        {
            return true;
        }
        if until > now {
            wait_for_branches(branches, active, returns, now, deadline, until);
            let now = crate::clock::now();
            return active
                .iter()
                .any(|&index| branches.get_mut(index).is_some_and(|b| b.out.is_some() && b.answered(now, deadline)))
                || returns.iter_mut().any(|ret| ret.run.out.is_some() && ret.run.answered(now, deadline));
        }
        false
    }

    /// The earliest outstanding leaf's limit; offline, each send has its own timeout.
    pub(crate) fn limit(&self, deadline: Option<Instant>) -> Option<Instant> {
        self.active
            .iter()
            .filter_map(|&index| self.branches.get(index)?.limit(deadline))
            .chain(self.returns.iter().filter_map(|ret| ret.run.limit(deadline)))
            .min()
    }

    /// Appends every outstanding leaf's watch, or returns `None` when any cannot be watched
    /// or the fixed buffer is full. Callers then use a bounded wait and poll every branch.
    pub(crate) fn watches<'a>(&'a self, watches: &mut [Option<suhina_ipc::Watch<'a>>]) -> Option<usize> {
        let mut written = 0;
        for &index in &self.active {
            let branch = self.branches.get(index)?;
            if branch.out.is_none() {
                continue;
            }
            written += branch.watches(watches.get_mut(written..)?)?;
        }
        for ret in &self.returns {
            let branch = &ret.run;
            if branch.out.is_none() {
                continue;
            }
            written += branch.watches(watches.get_mut(written..)?)?;
        }
        Some(written)
    }

    /// Delays and sums finished branches in their stored order, just once per span, and runs a
    /// drum kit's returns over the pads' post-fader sends.
    pub(crate) fn finish(&mut self, buffer: &mut [f32], run: &Span<'_>) {
        let (from, to) = (run.from, run.to);
        if to <= from {
            return;
        }
        if self.returns.is_empty() {
            let Self { branches, active, mix, gain, dry, .. } = self;
            let Some(dry) = dry.get(from * 2..to * 2) else { return };
            for &index in active.iter() {
                let Some(branch) = branches.get_mut(index) else { continue };
                if let Some(span) = branch.buffer.get_mut(from * 2..to * 2) {
                    branch.delay.run(span);
                }
            }
            for (frame, at) in (from..to).enumerate() {
                let (mut left, mut right) = (0.0f32, 0.0f32);
                for &index in active.iter() {
                    let Some(branch) = branches.get_mut(index) else { continue };
                    let (gain_left, gain_right) = (branch.left.next(), branch.right.next());
                    if let (Some(&l), Some(&r)) = (branch.buffer.get(at * 2), branch.buffer.get(at * 2 + 1)) {
                        left += l * gain_left;
                        right += r * gain_right;
                    }
                }
                let mix = mix.next();
                let gain = gain.next();
                let (Some([out_left, out_right]), Some(&[dry_left, dry_right])) = (
                    buffer.get_mut(at * 2..at * 2 + 2).and_then(|s| <&mut [f32; 2]>::try_from(s).ok()),
                    dry.get(frame * 2..frame * 2 + 2).and_then(|s| <&[f32; 2]>::try_from(s).ok()),
                ) else {
                    continue;
                };
                *out_left = (dry_left * (1.0 - mix) + left * mix) * gain;
                *out_right = (dry_right * (1.0 - mix) + right * mix) * gain;
            }
            return;
        }
        let Self { branches, active, returns, direct, direct_delay, mix, gain, midi_scratch, returns_started, .. } =
            self;
        let Some(direct_span) = direct.get_mut(from * 2..to * 2) else { return };
        if !*returns_started {
            direct_span.fill(0.0);
            for ret in returns.iter_mut() {
                if let Some(src) = ret.run.buffer.get_mut(from * 2..to * 2) {
                    src.fill(0.0);
                }
            }
            // Align the pads, take each pad post-fader, sum them into the direct output and each
            // return's input through its send.
            for &index in active.iter() {
                let Some(branch) = branches.get_mut(index) else { continue };
                let BranchRun { buffer, delay, left, right, sends, .. } = branch;
                let Some(span) = buffer.get_mut(from * 2..to * 2) else { continue };
                delay.run(span);
                for frame in 0..(to - from) {
                    let (gl, gr) = (left.next(), right.next());
                    let l = span[frame * 2] * gl;
                    let r = span[frame * 2 + 1] * gr;
                    span[frame * 2] = l;
                    span[frame * 2 + 1] = r;
                    if let Some(d) = direct_span.get_mut(frame * 2..frame * 2 + 2) {
                        d[0] += l;
                        d[1] += r;
                    }
                    for (return_index, ret) in returns.iter_mut().enumerate() {
                        let Some(send) = sends.get_mut(return_index) else { continue };
                        let amount = send.next();
                        if amount == 0.0 {
                            continue;
                        }
                        let at = (from + frame) * 2;
                        if let Some(dst) = ret.run.buffer.get_mut(at..at + 2) {
                            dst[0] += l * amount;
                            dst[1] += r * amount;
                        }
                    }
                }
            }
            // Each return chain starts over its input. A hosted plug-in there can leave it waiting;
            // the group then waits like a branch and calls `finish` again once the answers arrive.
            for ret in returns.iter_mut() {
                ret.run.at = 0;
                ret.run.out = None;
                ret.run.caught_up = None;
                ret.run.events.clear();
                ret.run.advance(midi_scratch, run);
            }
            *returns_started = true;
        }
        if returns.iter().any(|ret| ret.run.out.is_some()) {
            return;
        }
        // Each return takes its own gain and mute, then waits for the longest return's latency to
        // line up with the pads.
        for ret in returns.iter_mut() {
            if let Some(span) = ret.run.buffer.get_mut(from * 2..to * 2) {
                ret.run.delay.run(span);
                for frame in 0..(to - from) {
                    let (gl, gr) = (ret.run.left.next(), ret.run.right.next());
                    span[frame * 2] *= gl;
                    span[frame * 2 + 1] *= gr;
                }
            }
        }
        direct_delay.run(direct_span);
        for frame in 0..(to - from) {
            let mix = mix.next();
            let gain = gain.next();
            let mut left = direct_span[frame * 2];
            let mut right = direct_span[frame * 2 + 1];
            for ret in returns.iter() {
                if let Some(span) = ret.run.buffer.get(from * 2..to * 2) {
                    left += span[frame * 2];
                    right += span[frame * 2 + 1];
                }
            }
            let at = (frame + from) * 2;
            if let Some([out_left, out_right]) =
                buffer.get_mut(at..at + 2).and_then(|s| <&mut [f32; 2]>::try_from(s).ok())
            {
                *out_left = (left * mix) * gain;
                *out_right = (right * mix) * gain;
            }
        }
    }
}

/// The plug-in slots among a chain's slots, inside device groups too, depth-first, without
/// allocating: a fixed stack of the lists being walked, deep enough for the deepest group.
pub(crate) struct PluginSlots<'a> {
    stack: [Option<Frame<'a>>; STACK],
    len: usize,
}

/// One list being walked: slots, or a group's branches and shared returns.
enum Frame<'a> {
    Slots(std::slice::IterMut<'a, DeviceSlot>),
    Group { branches: std::slice::IterMut<'a, BranchRun>, returns: std::slice::IterMut<'a, ReturnRun> },
}

/// What a frame yielded: a device slot to return, a group to descend into, or a branch/return
/// whose slots are next.
enum Step<'a> {
    Plugin(&'a mut PluginSlot),
    Group(&'a mut GroupSlot),
    Branch(&'a mut BranchRun),
    Return(&'a mut ReturnRun),
    Continue,
    Done,
}

/// Lists walked at once at most: a chain's kept plug-in slots and its slots, then a group and
/// branch/return slots for each depth.
const STACK: usize = 3 + 2 * suhina_model::MAX_DEVICE_GROUP_DEPTH;

impl<'a> PluginSlots<'a> {
    pub(crate) fn new(slots: &'a mut [DeviceSlot]) -> Self {
        let mut stack: [Option<Frame<'a>>; STACK] = std::array::from_fn(|_| None);
        stack[0] = Some(Frame::Slots(slots.iter_mut()));
        Self { stack, len: 1 }
    }

    /// The plug-in slots of `slots` and then those in `kept`, a chain's slots that never run
    /// ([`crate::chain::Chain::plugin_slots`]).
    pub(crate) fn with_kept(slots: &'a mut [DeviceSlot], kept: &'a mut [DeviceSlot]) -> Self {
        let mut walk = Self::new(kept);
        walk.push(Frame::Slots(slots.iter_mut()));
        walk
    }

    fn push(&mut self, frame: Frame<'a>) {
        // A tree deeper than the model allows is not walked further.
        if let Some(place) = self.stack.get_mut(self.len) {
            *place = Some(frame);
            self.len += 1;
        }
    }
}

impl<'a> Iterator for PluginSlots<'a> {
    type Item = &'a mut PluginSlot;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let top = self.len.checked_sub(1)?;
            let step = match self.stack.get_mut(top)?.as_mut()? {
                Frame::Slots(slots) => match slots.next() {
                    Some(DeviceSlot::Plugin(plugin)) => Step::Plugin(plugin),
                    Some(DeviceSlot::Group(group)) => Step::Group(group),
                    Some(_) => Step::Continue,
                    None => Step::Done,
                },
                Frame::Group { branches, returns } => match branches.next() {
                    Some(branch) => Step::Branch(branch),
                    None => match returns.next() {
                        Some(ret) => Step::Return(ret),
                        None => Step::Done,
                    },
                },
            };
            match step {
                Step::Plugin(plugin) => return Some(plugin),
                Step::Group(group) => {
                    self.push(Frame::Group { branches: group.branches.iter_mut(), returns: group.returns.iter_mut() })
                }
                Step::Branch(branch) => self.push(Frame::Slots(branch.slots.iter_mut())),
                Step::Return(ret) => self.push(Frame::Slots(ret.run.slots.iter_mut())),
                Step::Continue => {}
                Step::Done => {
                    if let Some(frame) = self.stack.get_mut(top) {
                        *frame = None;
                    }
                    self.len = top;
                }
            }
        }
    }
}

/// The frames a branch runs and what it runs them with.
#[derive(Clone, Copy)]
pub(crate) struct Span<'a> {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) context: &'a ProcessContext,
    /// The song's sample rate, for each span's song position.
    pub(crate) sample_rate: f64,
    pub(crate) deadline: Option<Instant>,
    /// The spectrum rings' capture of the chain the group is in: a watched device inside it is
    /// appended as one on the top level is (docs/spec/eq.md › The analyser).
    pub(crate) capture: Option<&'a crate::chain::Capture<'a>>,
    /// The scope rings' capture of the chain the group is in, for an LFO inside a branch.
    pub(crate) scope: Option<&'a crate::scope::Capture<'a>>,
}

/// The most branches' plug-ins one wait watches; past them a branch is looked at in turn.
const MAX_WATCHED: usize = 64;

impl BranchRun {
    fn visit_plugins_mut(&mut self, visit: &mut dyn FnMut(&mut PluginSlot)) {
        for slot in &mut self.slots {
            match slot {
                DeviceSlot::Plugin(plugin) => visit(plugin),
                DeviceSlot::Group(group) => group.visit_plugins_mut(visit),
                _ => {}
            }
        }
    }

    fn visit_plugins(&self, visit: &mut dyn FnMut(&PluginSlot)) {
        for slot in &self.slots {
            match slot {
                DeviceSlot::Plugin(plugin) => visit(plugin),
                DeviceSlot::Group(group) => group.visit_plugins(visit),
                _ => {}
            }
        }
    }

    /// Runs the branch's slots over the span from its next slot, as far as it can without
    /// waiting: built-in devices, MIDI effects and groups run here; at a plug-in that takes the
    /// block without waiting, the block goes out and this returns, for [`BranchRun::answered`]
    /// and [`BranchRun::collect`]. A plug-in still at a block it was late with is waited for
    /// like an answer (#506). Never allocates.
    fn advance(&mut self, midi_scratch: &mut Vec<(usize, NoteEvent)>, run: &Span<'_>) {
        let &Span { from, to, context, sample_rate, deadline, capture, scope } = run;
        let Self { slots, buffer, lanes, events, span_events, at, out, caught_up, keys, device_ids, .. } = self;
        while *at < slots.len() {
            // As in a top-level chain, notes stop at the branch's instrument.
            let notes_ended = crate::chain::notes_ended(slots, *at);
            let Some(slot) = slots.get_mut(*at) else { break };
            match slot {
                DeviceSlot::Device(device) => {
                    // A watched device inside the group: its input before it runs, its output and
                    // live response after, as on the top level.
                    let key = keys.get(*at).copied();
                    let device_id = device_ids.get(*at).copied().unwrap_or(DeviceId::NONE);
                    if let (Some(capture), Some(key)) = (capture, key) {
                        capture.append_input(key, buffer, from, to);
                    }
                    crate::chain::run_device(device, *at, buffer, from, to, events, lanes, context, sample_rate);
                    if let (Some(scope), Some(key)) = (scope, key) {
                        scope.take_key(key, device_id, device.as_mut());
                    }
                    if let (Some(capture), Some(key)) = (capture, key) {
                        capture.append(key, buffer, from, to);
                        capture.respond(key, device.as_ref());
                    }
                }
                // A built-in MIDI effect (#678) changes the branch's events as in a chain.
                DeviceSlot::MidiDevice(device) => {
                    crate::chain::run_midi_device(
                        device,
                        *at,
                        events,
                        span_events,
                        midi_scratch,
                        lanes,
                        crate::chain::EventSpan { from, to, context },
                    );
                    std::mem::swap(events, midi_scratch);
                }
                DeviceSlot::Group(group) => {
                    group.begin(buffer, events, run);
                    if group.is_waiting() {
                        *out = Some(BranchOut::Group { slot: *at });
                        return;
                    }
                    group.finish(buffer, run);
                    if group.is_waiting() {
                        *out = Some(BranchOut::Group { slot: *at });
                        return;
                    }
                }
                DeviceSlot::Plugin(plugin) => {
                    let now = crate::clock::now();
                    if deadline.is_some() && *caught_up != Some(*at) && !plugin.ready(now) {
                        *out = Some(BranchOut::Plugin { slot: *at, behind: true, sent_at: now });
                        return;
                    }
                    *caught_up = None;
                    let last = (to - from).saturating_sub(1);
                    span_events.clear();
                    if !notes_ended {
                        span_events
                            .extend(events.iter().map(|&(frame, event)| (frame.saturating_sub(from).min(last), event)));
                    }
                    plugin.automate(from, to);
                    if let Some(span) = buffer.get_mut(from * 2..to * 2) {
                        match plugin.send(span, span_events, deadline) {
                            Sent::Out => {
                                *out = Some(BranchOut::Plugin { slot: *at, behind: false, sent_at: now });
                                return;
                            }
                            // A miss already counted: running it again would count it twice.
                            Sent::Refused => {}
                            Sent::Unsupported => plugin.run(span, span_events, deadline),
                        }
                    }
                }
            }
            *at += 1;
        }
    }

    /// Until when the plug-in it waits for may take: the block's deadline, or offline
    /// [`OFFLINE_TIMEOUT`] after its block went.
    fn limit(&self, deadline: Option<Instant>) -> Option<Instant> {
        match self.out? {
            BranchOut::Plugin { sent_at, .. } => {
                Some(deadline.unwrap_or_else(|| sent_at.checked_add(OFFLINE_TIMEOUT).unwrap_or(sent_at)))
            }
            BranchOut::Group { slot } => match self.slots.get(slot) {
                Some(DeviceSlot::Group(group)) => group.limit(deadline),
                _ => None,
            },
        }
    }

    /// Whether [`BranchRun::collect`] can go on now: the plug-in it waits for has answered (or
    /// finished the block it was late with), or its time is over. Waits for it at most until
    /// `until` (a time already past only looks). Never allocates.
    fn answered(&mut self, until: Instant, deadline: Option<Instant>) -> bool {
        let Some(out) = self.out else { return true };
        if let BranchOut::Group { slot } = out {
            return match self.slots.get_mut(slot) {
                Some(DeviceSlot::Group(group)) => group.answered(until, deadline),
                _ => true,
            };
        }
        let Some(limit) = self.limit(deadline) else { return true };
        if crate::clock::now() >= limit {
            return true;
        }
        let BranchOut::Plugin { slot, behind, .. } = out else { return true };
        match self.slots.get_mut(slot) {
            Some(DeviceSlot::Plugin(plugin)) if behind => {
                plugin.ready(until.min(limit)) || crate::clock::now() >= limit
            }
            Some(DeviceSlot::Plugin(plugin)) => plugin.poll(until.min(limit)) || crate::clock::now() >= limit,
            _ => true,
        }
    }

    /// Takes the answer of the plug-in it waits for into its buffer (a miss when it is not in by
    /// its time), and goes on after it; for one that has finished a block it was late with, sends
    /// it this one next. Never allocates.
    fn collect(&mut self, run: &Span<'_>) {
        let limit = self.limit(run.deadline);
        let Some(out) = self.out.take() else { return };
        let (from, to) = (run.from, run.to);
        if let BranchOut::Group { slot } = out {
            if let Some(DeviceSlot::Group(group)) = self.slots.get_mut(slot) {
                group.resume(run);
                if group.is_waiting() {
                    self.out = Some(out);
                    return;
                }
                group.finish(&mut self.buffer, run);
                if group.is_waiting() {
                    self.out = Some(out);
                    return;
                }
            }
            self.at = slot + 1;
            return;
        }
        let BranchOut::Plugin { slot, behind, .. } = out else { return };
        if behind {
            self.caught_up = Some(slot);
            return;
        }
        if let (Some(DeviceSlot::Plugin(plugin)), Some(span)) =
            (self.slots.get_mut(slot), self.buffer.get_mut(from * 2..to * 2))
        {
            plugin.finish(span, limit);
        }
        self.at = slot + 1;
    }

    /// What it waits for, to wait for together with the other branches'.
    fn watches<'a>(&'a self, watches: &mut [Option<suhina_ipc::Watch<'a>>]) -> Option<usize> {
        match self.out? {
            BranchOut::Plugin { slot, behind, .. } => match self.slots.get(slot) {
                Some(DeviceSlot::Plugin(plugin)) => {
                    *watches.first_mut()? = Some(plugin.watch(behind)?);
                    Some(1)
                }
                _ => None,
            },
            BranchOut::Group { slot } => match self.slots.get(slot) {
                Some(DeviceSlot::Group(group)) => group.watches(watches),
                _ => None,
            },
        }
    }
}

/// While no branch's plug-in has answered: sleeps until one of them does or the earliest of
/// their limits passes ([`suhina_ipc::wait_any`]); when one cannot be watched, waits on the first
/// branch still out for at most [`ANSWER_SLICE`] and looks at all of them again. Never allocates.
fn wait_for_branches(
    branches: &mut [BranchRun],
    active: &[usize],
    returns: &mut [ReturnRun],
    now: Instant,
    deadline: Option<Instant>,
    mut until: Instant,
) {
    let mut watches: [Option<suhina_ipc::Watch>; MAX_WATCHED] = [None; MAX_WATCHED];
    let mut watched = 0;
    let mut all_watched = true;
    for &index in active {
        let Some(branch) = branches.get(index) else { continue };
        if branch.out.is_none() {
            continue;
        }
        match watches.get_mut(watched..).and_then(|room| branch.watches(room)) {
            Some(count) => watched += count,
            None => all_watched = false,
        }
        if let Some(limit) = branch.limit(deadline) {
            until = until.min(limit);
        }
    }
    for ret in returns.iter() {
        let branch = &ret.run;
        if branch.out.is_none() {
            continue;
        }
        match watches.get_mut(watched..).and_then(|room| branch.watches(room)) {
            Some(count) => watched += count,
            None => all_watched = false,
        }
        if let Some(limit) = branch.limit(deadline) {
            until = until.min(limit);
        }
    }
    if watched > 0 && all_watched {
        suhina_ipc::wait_any(watches.get(..watched).unwrap_or_default(), until);
        return;
    }
    if let Some(index) = active.iter().copied().find(|&index| branches.get(index).is_some_and(|b| b.out.is_some()))
        && let Some(branch) = branches.get_mut(index)
    {
        branch.answered(until.min(now + ANSWER_SLICE), deadline);
        return;
    }
    if let Some(ret) = returns.iter_mut().find(|ret| ret.run.out.is_some()) {
        ret.run.answered(until.min(now + ANSWER_SLICE), deadline);
    }
}
