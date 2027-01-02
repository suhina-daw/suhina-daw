// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Edits reaching a playing renderer (ADR 0005).
//!
//! [`Controller::update`] builds a new [`Graph`] for the edited project on the calling thread,
//! picks a frame a little ahead of the playhead, moves the graph's stretch voices there and sends
//! the graph to the audio thread. [`Renderer::process`] splits its block at that frame, carries
//! its state over to the new graph and sends the old one back, so nothing is allocated or freed
//! on the audio thread. Every graph whose frame falls in a block is taken in that block.
//!
//! A device parameter does not need a new graph: [`Controller::set_device_param`] sends it as a
//! message, applied at the start of the next block. Messages are numbered and every graph
//! records the last number it already contains, so a graph built before a message (still on
//! its way to the audio thread) gets the message again when it takes over.
//!
//! A running plug-in reaches the audio thread the same way, as a message
//! ([`Controller::send_plugin`]): its processor goes into its slot in the playing graph, or
//! waits until a graph with that slot takes over, and every later graph takes it over from the
//! one before (ADR 0006). The processor it replaces, and those of slots that are gone, go back
//! to be dropped off the audio thread.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use rtrb::{Consumer, Producer, RingBuffer};
use suhina_model::{DeviceId, Project, TrackId};

use crate::ahead::StretchThread;
use crate::audio::AudioPool;
use crate::chain::Placed;
use crate::launcher::{Controller, SceneShift};
use crate::plugin::{PluginProcessor, PluginSlotInfo, Plugins};
use crate::{Graph, MAX_AUDIO_VOICES, Renderer};

/// How far ahead of the playhead a new graph with stretched clips takes over, in seconds: time
/// to move its stretch voices and fill their rings before the audio thread reaches it. A graph
/// without stretched clips takes over at the next block.
const SWAP_AHEAD_SECONDS: f64 = 0.08;
/// How far, in frames, a swap may land from where its stretch voices were rendered for and
/// still play them as they are.
const SWAP_TOLERANCE: u64 = 1024;
/// Graphs that can wait in either direction.
const QUEUE: usize = 16;
/// Parameter messages that can wait for the audio thread.
const PARAM_QUEUE: usize = 1024;
/// Parameter messages the audio thread remembers, to apply again to a graph built before them.
const RECENT_PARAMS: usize = 256;
/// LFO mapping range messages that can wait for the audio thread.
const MAPPING_QUEUE: usize = 1024;
/// Mapping messages the audio thread remembers, to apply again to a graph built before them.
/// Matches [`suhina_model::MAX_MODULATIONS`], so every mapping a project permits keeps its latest
/// range across a pending graph swap.
const RECENT_MAPPINGS: usize = suhina_model::MAX_MODULATIONS;
/// Plug-in processors that can wait in either direction, and wait for their slot.
const PLUGIN_QUEUE: usize = 64;

type Processor = Box<dyn PluginProcessor>;

/// A new value for one parameter of a device on a track (ADR 0005, amendment).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ParamChange {
    seq: u64,
    track: TrackId,
    /// The device's index among the track channel's devices in the project.
    device: usize,
    param: usize,
    value: f64,
    /// The plug-in device's key, for a [`crate::MIXER_PLUGIN`] message; 0 for any other.
    key: u64,
}

/// A new range and polarity for one LFO mapping, applied without rebuilding the graph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MappingChange {
    seq: u64,
    track: TrackId,
    source: DeviceId,
    /// The LFO's mapping slot, 1 to 8.
    slot: u8,
    min: f64,
    max: f64,
    bipolar: bool,
}

/// A clip's new gain envelope, sent as a message (`Controller::set_clip_envelope`): the clip by
/// its lane and its index on the lane in the arrangement, as the graph keys its events.
pub(crate) struct EnvelopeChange {
    seq: u64,
    lane: usize,
    clip: usize,
    envelope: Option<Arc<crate::audio::Envelope>>,
}

/// Envelope messages that can wait; and envelopes on their way back to be freed.
const ENVELOPE_QUEUE: usize = 64;
const RETIRED_ENVELOPES: usize = 256;

/// A graph and the renderer frame it takes over at.
pub(crate) struct Swap {
    graph: Box<Graph>,
    at: u64,
    /// The last parameter message the graph's project already holds.
    param_seq: u64,
    /// The last envelope message the graph's project already holds.
    envelope_seq: u64,
    /// The last mapping range message the graph's project already holds.
    mapping_seq: u64,
    /// The arrangement frame the graph's stretch voices were moved to for `at`, or `None` if the
    /// transport was stopped (they are at the start).
    arrangement: Option<u64>,
    /// How the graph's scenes line up with the graph before it, when a scene was inserted or
    /// removed.
    scenes: Option<SceneShift>,
}

/// The renderer's end of the swap queues.
#[derive(Default)]
pub(crate) struct SwapState {
    incoming: Option<Consumer<Swap>>,
    retired: Option<Producer<Box<Graph>>>,
    pending: Option<Swap>,
    /// An old graph the controller has not taken back yet; no new graph is taken until it has.
    held: Option<Box<Graph>>,
    params: Option<Consumer<ParamChange>>,
    /// The last parameter messages, oldest overwritten first.
    recent: Vec<ParamChange>,
    recent_next: usize,
    /// Parameter messages through this sequence are already represented by the active graph.
    params_through: u64,
    mappings: Option<Consumer<MappingChange>>,
    /// The latest mapping range message per `(track, source, slot)`, bounded by
    /// [`RECENT_MAPPINGS`]; when full, the oldest distinct mapping gives way.
    recent_mappings: Vec<MappingChange>,
    plugins: Option<Consumer<(u64, Processor)>>,
    retired_plugins: Option<Producer<Processor>>,
    /// Processors whose slot no graph has had yet; allocated with room for `PLUGIN_QUEUE`.
    parked: Vec<(u64, Processor)>,
    envelopes: Option<Consumer<EnvelopeChange>>,
    /// Envelopes replaced, back to the controller, which frees them.
    retired_envelopes: Option<Producer<Option<Arc<crate::audio::Envelope>>>>,
}

impl SwapState {
    /// The old graph held until the controller takes it back, if any.
    pub(crate) fn held_graph(&mut self) -> Option<&mut Box<Graph>> {
        self.held.as_mut()
    }
}

/// The controller's end: builds graphs and takes old ones back to free them.
pub(crate) struct Updater {
    swaps: Producer<Swap>,
    retired: Consumer<Box<Graph>>,
    audio: Arc<AudioPool>,
    /// The file-backed devices' files ([docs/spec/nam-amp-and-cab.md]), for every graph built.
    assets: Arc<crate::DeviceAssets>,
    frozen: crate::FrozenTracks,
    /// What makes the devices of every graph built (#1147).
    devices: crate::Devices,
    sample_rate: u32,
    stretch: Option<StretchThread>,
    params: Producer<ParamChange>,
    param_seq: u64,
    mappings: Producer<MappingChange>,
    mapping_seq: u64,
    /// What is known about the project's plug-in devices; every graph is built with it.
    plugin_info: HashMap<u64, PluginSlotInfo>,
    plugin_steps: crate::PluginSteps,
    plugin_params: crate::PluginParams,
    plugin_held: crate::PluginHeld,
    plugins: Producer<(u64, Processor)>,
    retired_plugins: Consumer<Processor>,
    /// The tempo map of the last graph sent, which plays once the swaps before it are done.
    tempo: Arc<suhina_model::TempoMap>,
    /// The tracks whose chain in the last graph sent takes a live volume.
    live_volumes: Vec<TrackId>,
    /// The sends (track, return) a knob's turn reaches without a new graph.
    live_sends: Vec<(TrackId, TrackId)>,
    /// The tracks whose pan a knob's turn reaches without a new graph.
    live_pans: Vec<TrackId>,
    envelopes: Producer<EnvelopeChange>,
    retired_envelopes: Consumer<Option<Arc<crate::audio::Envelope>>>,
    envelope_seq: u64,
}

impl Updater {
    fn collect(&mut self) {
        while let Ok(graph) = self.retired.pop() {
            drop(graph);
        }
        while let Ok(envelope) = self.retired_envelopes.pop() {
            drop(envelope);
        }
        while let Ok(processor) = self.retired_plugins.pop() {
            drop(processor);
        }
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        self.collect();
    }
}

impl Renderer {
    /// Finishes queued graph edits while this renderer is exclusively owned by
    /// its control thread. No audio or plug-in processing runs here. Collecting
    /// retired graphs between swaps prevents a paused renderer's queues filling.
    pub fn settle_suspended(&mut self, controller: &mut Controller) {
        self.suspend_project();
        for _ in 0..=QUEUE {
            controller.collect();
            self.path_fade_left = 0;
            self.receive_swap();
            if self.swap_at().is_none() {
                break;
            }
            self.apply_swap();
        }
        self.receive_plugins();
        self.receive_params();
        self.receive_mappings();
        self.suspend_project();
        controller.collect();
    }

    /// Connects a new pair of swap queues; the controller gets the other ends.
    pub(crate) fn updater(&mut self) -> Updater {
        let (swaps, incoming) = RingBuffer::new(QUEUE);
        let (retired_producer, retired) = RingBuffer::new(QUEUE);
        let (params, param_consumer) = RingBuffer::new(PARAM_QUEUE);
        let (mappings, mapping_consumer) = RingBuffer::new(MAPPING_QUEUE);
        let (plugins, plugin_consumer) = RingBuffer::new(PLUGIN_QUEUE);
        let (retired_plugins_producer, retired_plugins) = RingBuffer::new(PLUGIN_QUEUE);
        let (envelopes, envelope_consumer) = RingBuffer::new(ENVELOPE_QUEUE);
        let (retired_envelopes_producer, retired_envelopes) = RingBuffer::new(RETIRED_ENVELOPES);
        self.swap.envelopes = Some(envelope_consumer);
        self.swap.retired_envelopes = Some(retired_envelopes_producer);
        // A staged graph belongs to the previous controller and its sequence counters.
        self.swap.pending = None;
        self.swap.incoming = Some(incoming);
        self.swap.retired = Some(retired_producer);
        self.swap.params = Some(param_consumer);
        self.swap.recent = Vec::with_capacity(RECENT_PARAMS);
        self.swap.recent_next = 0;
        self.swap.params_through = 0;
        self.swap.mappings = Some(mapping_consumer);
        self.swap.recent_mappings = Vec::with_capacity(RECENT_MAPPINGS);
        self.swap.plugins = Some(plugin_consumer);
        self.swap.retired_plugins = Some(retired_plugins_producer);
        self.swap.parked = Vec::with_capacity(PLUGIN_QUEUE);
        Updater {
            swaps,
            retired,
            audio: Arc::clone(&self.audio),
            assets: Arc::clone(&self.assets),
            frozen: self.frozen.clone(),
            devices: Arc::clone(&self.devices),
            sample_rate: self.sample_rate,
            stretch: None,
            params,
            param_seq: 0,
            mappings,
            mapping_seq: 0,
            plugin_info: self.plugin_info.clone(),
            plugin_steps: self.plugin_steps.clone(),
            plugin_params: self.plugin_params.clone(),
            plugin_held: self.plugin_held.clone(),
            plugins,
            retired_plugins,
            tempo: Arc::clone(&self.graph.tempo),
            live_volumes: live_volumes(&self.graph),
            live_sends: live_sends(&self.graph.chains),
            live_pans: self.graph.chains.iter().filter(|c| c.built_pan.is_some()).map(|c| c.track).collect(),
            envelopes,
            retired_envelopes,
            envelope_seq: 0,
        }
    }

    /// Puts the gain envelopes that have arrived in place on their clips' events (read directly
    /// and stretched alike): a playing clip glides to its new gain, as at a swap. The envelopes
    /// replaced, and each message's own, go back to the controller to be freed; a message waits
    /// until there is room for them. Never allocates or frees.
    pub(crate) fn receive_envelopes(&mut self) {
        let time = self.time();
        let running = self.transport.running;
        let frames = crate::audio::ENVELOPE_GLIDE_SECONDS * f64::from(self.sample_rate);
        let (Some(incoming), Some(retired)) = (self.swap.envelopes.as_mut(), self.swap.retired_envelopes.as_mut())
        else {
            return;
        };
        let graph = &mut self.graph;
        while let Ok(change) = incoming.peek() {
            let (lane, clip) = (change.lane, change.clip);
            let ours = |key: (usize, usize, usize)| key.0 == lane && key.1 == clip;
            let count = graph.audio_events.iter().filter(|a| ours(a.key)).count()
                + graph.stretch_events.iter().filter(|e| ours(e.key)).count();
            if retired.slots() < count + 1 {
                break;
            }
            let Ok(change) = incoming.pop() else { break };
            let since = |start: u64, end: u64| (running && start <= time && time < end).then(|| (time - start) as f64);
            for arranged in graph.audio_events.iter_mut().filter(|a| ours(a.key)) {
                let at = since(arranged.event.start, arranged.event.end);
                let old = arranged.event.fades_mut().replace_envelope(change.envelope.clone(), at, frames);
                let _full = retired.push(old);
            }
            for event in graph.stretch_events.iter_mut().filter(|e| ours(e.key)) {
                let at = since(event.start, event.end);
                let old = event.fades.replace_envelope(change.envelope.clone(), at, frames);
                let _full = retired.push(old);
            }
            let _full = retired.push(change.envelope);
            remember_envelope(&mut graph.envelope_messages, (change.seq, lane, clip));
        }
    }

    /// After a swap: the clips whose envelope arrived as a message after the new graph was built
    /// (`envelope_seq`, the last its project held) take that envelope from `old`, the graph
    /// replaced, which has it on its events, so a graph built before the message never plays the
    /// envelope before it. Never allocates: the envelopes are shared, and those replaced go back
    /// to the controller (a clip is left as built when there is no room for them).
    fn carry_envelopes(&mut self, old: &crate::graph::Graph, envelope_seq: u64, time: u64) {
        let Some(retired) = self.swap.retired_envelopes.as_mut() else { return };
        let running = self.transport.running;
        let frames = crate::audio::ENVELOPE_GLIDE_SECONDS * f64::from(self.sample_rate);
        let graph = &mut self.graph;
        for &(seq, lane, clip) in old.envelope_messages.iter().filter(|(seq, ..)| *seq > envelope_seq) {
            let ours = |key: (usize, usize, usize)| key.0 == lane && key.1 == clip;
            // The envelope the old graph plays for the clip: the message's.
            let newest = old
                .audio_events
                .iter()
                .find(|a| ours(a.key))
                .map(|a| a.event.fades().envelope())
                .or_else(|| old.stretch_events.iter().find(|e| ours(e.key)).map(|e| e.fades.envelope()));
            let Some(newest) = newest else { continue };
            let count = graph.audio_events.iter().filter(|a| ours(a.key)).count()
                + graph.stretch_events.iter().filter(|e| ours(e.key)).count();
            if retired.slots() < count {
                continue;
            }
            let since = |start: u64, end: u64| (running && start <= time && time < end).then(|| (time - start) as f64);
            for arranged in graph.audio_events.iter_mut().filter(|a| ours(a.key)) {
                let at = since(arranged.event.start, arranged.event.end);
                let replaced = arranged.event.fades_mut().replace_envelope(newest.clone(), at, frames);
                let _full = retired.push(replaced);
            }
            for event in graph.stretch_events.iter_mut().filter(|e| ours(e.key)) {
                let at = since(event.start, event.end);
                let replaced = event.fades.replace_envelope(newest.clone(), at, frames);
                let _full = retired.push(replaced);
            }
            remember_envelope(&mut graph.envelope_messages, (seq, lane, clip));
        }
    }

    /// Takes the plug-in processors that have arrived: each goes into its slot in the graph
    /// waiting to take over when one waits (so a restarted plug-in does not run in the old graph
    /// before a held-lane change it came with is in force), or else in the playing graph (the one
    /// it replaces goes back), or waits for a graph that has its slot. Never allocates: the
    /// waiting list was allocated with its full capacity, and a processor is taken only when
    /// there is room for whatever it displaces.
    pub(crate) fn receive_plugins(&mut self) {
        let swap = &mut self.swap;
        let (Some(incoming), Some(retired)) = (swap.plugins.as_mut(), swap.retired_plugins.as_mut()) else { return };
        while retired.slots() > 0 && swap.parked.len() < swap.parked.capacity() {
            let Ok((key, processor)) = incoming.pop() else { break };
            let chains = match swap.pending.as_mut() {
                Some(pending) => &mut pending.graph.chains,
                None => &mut self.graph.chains,
            };
            match place(chains, key, processor) {
                Placed::Replaced(Some(old)) => {
                    let _full = retired.push(old);
                }
                Placed::Replaced(None) => {}
                Placed::NoSlot(processor) => park(&mut swap.parked, retired, key, processor),
            }
        }
    }

    /// Takes the next graph from the queue, once any old graph has gone back. Never blocks.
    pub(crate) fn receive_swap(&mut self) {
        // The old graph plays on in the fades between ways of playing (`PathFade`) until they end.
        if self.path_fade_left > 0 && self.swap.held.is_some() {
            return;
        }
        if let Some(old) = self.swap.held.take()
            && let Some(retired) = self.swap.retired.as_mut()
            && let Err(rtrb::PushError::Full(old)) = retired.push(old)
        {
            self.swap.held = Some(old);
        }
        if self.swap.held.is_none()
            && self.swap.pending.is_none()
            && let Some(incoming) = self.swap.incoming.as_mut()
        {
            self.swap.pending = incoming.pop().ok();
        }
    }

    /// Applies the parameter messages that have arrived. Never allocates: the list of recent
    /// messages was allocated with its full capacity.
    pub(crate) fn receive_params(&mut self) {
        let Some(consumer) = self.swap.params.as_mut() else { return };
        while let Ok(change) = consumer.pop() {
            // If edit and undo both arrived between callbacks, a newer graph can
            // precede the old message. Do not replay it over the undo.
            if change.seq <= self.swap.params_through {
                apply_covered_param(&mut self.graph, change);
                continue;
            }
            apply_param(&mut self.graph, change);
            let recent = &mut self.swap.recent;
            if recent.len() < RECENT_PARAMS {
                recent.push(change);
            } else if let Some(slot) = recent.get_mut(self.swap.recent_next) {
                *slot = change;
            }
            self.swap.recent_next = (self.swap.recent_next + 1) % RECENT_PARAMS;
        }
    }

    /// Applies the LFO mapping range messages that have arrived. Never allocates: the list of
    /// recent messages was allocated with its full capacity.
    pub(crate) fn receive_mappings(&mut self) {
        let Some(consumer) = self.swap.mappings.as_mut() else { return };
        while let Ok(change) = consumer.pop() {
            apply_mapping(&mut self.graph, change);
            remember_mapping(&mut self.swap.recent_mappings, change);
        }
    }

    /// After an edit while playing, the arrangement notes that sound follow the new graph
    /// (#916): one whose note is gone (deleted, or its clip deleted or moved away) is released,
    /// one still there ends where its note now ends. Arranged time `time`. Never allocates.
    fn follow_arranged_notes(&mut self, time: u64) {
        let position = self.transport.position;
        let Self { graph, voices, next_event, .. } = self;
        let started = graph.events.get(..*next_event).unwrap_or_default();
        let launcher = &graph.launcher;
        // The renderer frame a sounding note on `bus` and `key` now ends at, if one still sounds.
        let wanted = |bus: u32, key: u8| {
            started
                .iter()
                .filter(|e| e.bus == bus && e.key == key && e.end > time && !launcher.overrides(e.column))
                .map(|e| position + (e.end - time))
                .max()
        };
        let (curves, map) = (graph.curves.as_slice(), &*graph.tempo);
        for (index, chain) in graph.chains.iter_mut().enumerate() {
            let bus = u32::try_from(index + 1).unwrap_or(u32::MAX);
            chain.follow_arranged(0, |key| wanted(bus, key));
            // A note sounding on an MPE member channel follows its curves in the new graph, from
            // where they are now (an edit to the points is heard at once).
            for key in 0..=127u8 {
                if !chain.mpe.sounds(key) {
                    continue;
                }
                let note = started
                    .iter()
                    .rfind(|e| e.bus == bus && e.key == key && e.end > time && !launcher.overrides(e.column));
                if let Some(curve) = note.and_then(|e| e.curve_at(time, position)) {
                    chain.rebind_curve(0, position, key, crate::chain::mpe::StartCurve { curve, list: curves, map });
                }
            }
        }
        for voice in voices.iter_mut().filter(|v| v.active && v.arranged) {
            match wanted(voice.bus, voice.key) {
                Some(end) => voice.end = end,
                None => voice.end = voice.end.min(position),
            }
        }
    }

    /// The frame the pending graph takes over at, if one is waiting.
    pub(crate) fn swap_at(&self) -> Option<u64> {
        self.swap.pending.as_ref().map(|s| s.at)
    }

    /// Swaps in the pending graph and carries the state over (ADR 0005). Never allocates.
    pub(crate) fn apply_swap(&mut self) {
        let Some(swap) = self.swap.pending.take() else { return };
        let old_time = self.time();
        let param_seq = swap.param_seq;
        self.swap.params_through = param_seq;
        let envelope_seq = swap.envelope_seq;
        let mapping_seq = swap.mapping_seq;
        let mut old = std::mem::replace(&mut self.graph, swap.graph);
        // The new chains hear the implicit tones as the old did (#1384).
        for chain in &mut self.graph.chains {
            chain.tones_off = !self.implicit_tones;
        }
        // The playhead stays on the same beat when the tempo map changed.
        if self.transport.running && *old.tempo != *self.graph.tempo {
            self.transport.time_at_origin = crate::tempo::rescale(old_time, &old.tempo, &self.graph.tempo);
            self.transport.origin = self.transport.position;
        }
        let was_on_map = old.launcher.follows_map();
        self.graph.launcher.adopt(&mut old.launcher, swap.scenes);
        // An edited tempo map takes the clock back from a scene's tempo, to the playhead's beat.
        if !was_on_map && self.graph.launcher.follows_map() {
            self.clock_to_map();
        }
        // A track that plays its file from this graph on has it in its delays too; where the
        // old graph's delay was as long, that one carries on below.
        if self.transport.running {
            let time = self.time();
            let Graph { chains, launcher, .. } = &mut *self.graph;
            for chain in chains.iter_mut().filter(|c| !launcher.overrides(c.column)) {
                chain.prime_frozen(time);
            }
        }
        // A chain with the same devices on the same track keeps them running, so held notes,
        // envelopes and tails carry on; the new parameter values apply (ADR 0004).
        for chain in &mut self.graph.chains {
            for old_chain in &mut old.chains {
                if chain.adopt(old_chain) {
                    break;
                }
            }
        }
        // What plays moves to the edit's levels as a fader does, from where they stand; a send added or
        // taken away comes in and goes without a click. Stopped, the next start has them at once.
        if self.transport.running {
            // The main volume, when it is built into every chain's gains: its own fader glides it.
            let mut main = 1.0;
            if let (Some((is, fader)), Some((was, old_fader))) = (&mut self.graph.main_fader, &old.main_fader)
                && let Some(from) = old_fader.carried(*was, *is)
            {
                main = (*was / *is) as f32;
                fader.start_at(from);
            }
            let into =
                |chains: &[crate::chain::Chain], target: Option<usize>| target.map(|i| chains.get(i).map(|c| c.track));
            for i in 0..self.graph.chains.len() {
                let Some((track, target)) = self.graph.chains.get(i).map(|c| (c.track, c.target)) else { continue };
                let to = into(&self.graph.chains, target);
                if let (Some(chain), Some(before)) =
                    (self.graph.chains.get_mut(i), old.chains.iter().find(|c| c.track == track))
                {
                    chain.glide_from(before, (into(&old.chains, before.target) == to).then_some(main));
                }
            }
            crate::sends::join(&mut self.graph.chains, &old.chains);
        }
        // A MIDI output that changed lets go of what it held where it went (midi-output.md).
        self.midi_routes_changed(&old);
        // Running plug-ins carry over to their slots in the new graph wherever the chain around
        // them changed, and waiting ones take theirs if it has them now.
        for chain in &mut self.graph.chains {
            for slot in chain.plugin_slots().filter(|s| s.processor.is_none()) {
                if let Some(running) = old
                    .chains
                    .iter_mut()
                    .flat_map(|c| c.plugin_slots())
                    .find(|o| o.key == slot.key && o.processor.is_some())
                {
                    slot.processor = running.processor.take();
                    // The running plug-in keeps what it was sent: only values the edit changed
                    // go to it, not every set value again, which would undo what was turned in
                    // its own window meanwhile (#916).
                    std::mem::swap(&mut slot.params, &mut running.params);
                    slot.params.adopt(&mut running.params);
                    // Off there (switched off, or kept in a switched-off group) and on here, it
                    // missed the note offs meanwhile.
                    let off = !running.enabled;
                    slot.release = running.release || off;
                    std::mem::swap(&mut slot.sounding, &mut running.sounding);
                    std::mem::swap(&mut slot.pending_release, &mut running.pending_release);
                    if off {
                        slot.begin_release();
                    }
                }
                if slot.processor.is_none()
                    && let Some(index) = self.swap.parked.iter().position(|(key, _)| *key == slot.key)
                {
                    slot.processor = Some(self.swap.parked.swap_remove(index).1);
                }
            }
        }
        self.graph.direct_delay.adopt(&mut old.direct_delay);
        self.graph.click_delay.adopt(&mut old.click_delay);
        self.graph.click_cue_delay.adopt(&mut old.click_cue_delay);
        self.meters.assign_with_modulations(self.graph.levels.tracks(), self.graph.levels.modulation_tracks());
        // The new graph's chains capture their watched devices' output into the meter
        // monitor's spectrum rings, on every path that runs them
        // (docs/spec/eq.md › The panel › The analyser).
        for chain in &mut self.graph.chains {
            chain.spectrum = Some(Arc::clone(&self.meters.monitor.spectrum));
            chain.scope = Some(Arc::clone(&self.meters.monitor.scope));
        }
        // Parameter messages newer than the new graph's project apply to it again, in order.
        let mut newer = [usize::MAX; RECENT_PARAMS];
        let mut count = 0;
        for (index, change) in self.swap.recent.iter().enumerate() {
            if change.seq > param_seq
                && let Some(slot) = newer.get_mut(count)
            {
                *slot = index;
                count += 1;
            }
        }
        let order = newer.get_mut(..count).unwrap_or_default();
        order.sort_unstable_by_key(|&i| self.swap.recent.get(i).map_or(0, |c| c.seq));
        for &i in order.iter() {
            if let Some(&change) = self.swap.recent.get(i) {
                apply_param(&mut self.graph, change);
            }
        }
        // Mapping range messages newer than the new graph's project apply to it again, in order.
        let mut newer = [usize::MAX; RECENT_MAPPINGS];
        let mut count = 0;
        for (index, change) in self.swap.recent_mappings.iter().enumerate() {
            if change.seq > mapping_seq
                && let Some(slot) = newer.get_mut(count)
            {
                *slot = index;
                count += 1;
            }
        }
        let order = newer.get_mut(..count).unwrap_or_default();
        order.sort_unstable_by_key(|&i| self.swap.recent_mappings.get(i).map_or(0, |c| c.seq));
        for &i in order.iter() {
            if let Some(&change) = self.swap.recent_mappings.get(i) {
                apply_mapping(&mut self.graph, change);
            }
        }
        // Sounding voices follow their track: its mix (volume, pan, mute) and its chain in the
        // new graph. A voice whose track is gone ends.
        for voice in self.voices.iter_mut().filter(|v| v.active) {
            match self.graph.routes.iter().position(|(track, _, _)| track.0 == voice.track) {
                Some(index) => {
                    let Some(&(_, bus, (left, right))) = self.graph.routes.get(index) else { continue };
                    voice.bus = bus;
                    // The routes are in the project's track order, as the meter slots are.
                    voice.meter = if index < crate::MAX_METERED_TRACKS {
                        u32::try_from(index).unwrap_or(crate::meters::NO_METER)
                    } else {
                        crate::meters::NO_METER
                    };
                    voice.gain_left = left * voice.velocity;
                    voice.gain_right = right * voice.velocity;
                    // A track move changes the column Stop releases the voice through.
                    voice.column = self
                        .graph
                        .launcher
                        .column_of_track(TrackId(voice.track))
                        .and_then(|i| u32::try_from(i).ok())
                        .unwrap_or(crate::NO_COLUMN);
                }
                None => voice.active = false,
            }
        }
        let time = self.time();
        // Cursors into the new lists: what has started by now has been handled.
        self.next_event = self.graph.events.partition_point(|e| e.start < time);
        if self.transport.running {
            self.follow_arranged_notes(time);
        }
        self.next_audio = self.graph.audio_events.partition_point(|a| a.event.start < time);
        self.active_audio_count = 0;
        if self.transport.running {
            for (index, arranged) in self.graph.audio_events.iter_mut().enumerate().take(self.next_audio) {
                if arranged.event.end > time && self.active_audio_count < MAX_AUDIO_VOICES {
                    if let Some(slot) = self.active_audio.get_mut(self.active_audio_count) {
                        *slot = index;
                    }
                    self.active_audio_count += 1;
                    // An unwarped clip plays at its own speed, not the beat's: it carries on from
                    // the file position it was at, whatever the tempo now.
                    if !arranged.event.warped()
                        && let Some(before) = old
                            .audio_events
                            .iter()
                            .find(|a| a.key == arranged.key && a.event.start <= old_time && old_time < a.event.end)
                    {
                        arranged.event.continue_from(time, before.event.file_seconds(old_time));
                    }
                }
            }
        }
        // The unchanged clips' rings go on in the new graph (#743); the others start afresh,
        // moved to where the playhead was expected.
        let shift = i64::try_from(time).unwrap_or(i64::MAX).saturating_sub(i64::try_from(old_time).unwrap_or(i64::MAX));
        self.graph.ahead.adopt_from(&mut old.ahead, shift);
        self.underruns_before += old.ahead.underruns();
        if self.transport.running {
            // A swap a few frames off where it was expected keeps the voices rendered for it: the
            // reader drops the frames already past or waits out the few not yet due. Moving them
            // emptied every stretched clip's ring at each edit, and a large project dropped out
            // while a fader moved. The fades from the old voices go on through a move: their
            // rings play where the playhead is.
            let near = swap.arrangement.is_some_and(|expected| expected.abs_diff(time) <= SWAP_TOLERANCE);
            if !near {
                self.graph.ahead.move_voices(time);
                self.graph.launcher.monitor.stretch_moves.fetch_add(1, Ordering::Relaxed);
            }
            self.stretch_fresh = false;
        } else {
            // The new graph's voices are at the start; the next start is at the marker.
            let start = self.start_frame();
            if swap.arrangement.is_some() || start > 0 {
                self.graph.ahead.move_to(start);
            }
            self.stretch_fresh = true;
        }
        self.path_fades(&old, old_time, time);
        self.carry_envelopes(&old, envelope_seq, time);
        self.glide_envelopes(&old, old_time, time);
        self.swap.held = Some(old);
        self.receive_swap();
    }

    /// Finds the clips playing at arrangement frame `time` (`old_time` in `old`, the graph
    /// swapped out) whose sound goes from the file directly to a stretch voice or back, and fades
    /// them (`PathFade`). Never allocates: at most [`crate::PATH_FADES`].
    fn path_fades(&mut self, old: &Graph, old_time: u64, time: u64) {
        self.path_fades.clear();
        self.path_fade_left = 0;
        if !self.transport.running {
            return;
        }
        let playing = |start: u64, end: u64, at: u64| start <= at && at < end;
        for (new, event) in self.graph.stretch_events.iter().enumerate() {
            if !playing(event.start, event.end, time) || self.path_fades.len() >= crate::PATH_FADES {
                continue;
            }
            if let Some(old) = old
                .audio_events
                .iter()
                .position(|a| a.key == event.key && playing(a.event.start, a.event.end, old_time))
            {
                self.path_fades.push(crate::PathFade::FromDirect { old, new });
            }
        }
        for &new in self.active_audio.get(..self.active_audio_count).unwrap_or_default() {
            let Some(arranged) = self.graph.audio_events.get(new) else { continue };
            if self.path_fades.len() >= crate::PATH_FADES {
                break;
            }
            if let Some(old) =
                old.stretch_events.iter().position(|e| e.key == arranged.key && playing(e.start, e.end, old_time))
            {
                self.path_fades.push(crate::PathFade::FromStretch { old, new });
            }
        }
        if !self.path_fades.is_empty() {
            self.path_fade_at = time;
            self.path_fade_left = (crate::PATH_FADE_SECONDS * f64::from(self.sample_rate)) as u64;
        }
    }

    /// The clips playing at arrangement frame `time` (`old_time` in `old`, the graph swapped out)
    /// glide from the gain their old envelope had there to the new one's, so an envelope dragged
    /// while it plays moves smoothly rather than in a step at each swap. Never allocates.
    fn glide_envelopes(&mut self, old: &Graph, old_time: u64, time: u64) {
        if !self.transport.running {
            return;
        }
        let frames = crate::audio::ENVELOPE_GLIDE_SECONDS * f64::from(self.sample_rate);
        let playing = |start: u64, end: u64, at: u64| start <= at && at < end;
        let since = |start: u64, at: u64| at.saturating_sub(start) as f64;
        for arranged in self.graph.audio_events.iter_mut().filter(|a| playing(a.event.start, a.event.end, time)) {
            if let Some(before) =
                old.audio_events.iter().find(|a| a.key == arranged.key && playing(a.event.start, a.event.end, old_time))
            {
                let was = before.event.fades().envelope_gain(since(before.event.start, old_time), 0.0);
                let start = arranged.event.start;
                arranged.event.fades_mut().glide_from(was, since(start, time), frames);
            }
        }
        for event in self.graph.stretch_events.iter_mut().filter(|e| playing(e.start, e.end, time)) {
            if let Some(before) =
                old.stretch_events.iter().find(|e| e.key == event.key && playing(e.start, e.end, old_time))
            {
                let was = before.fades.envelope_gain(since(before.start, old_time), 0.0);
                event.fades.glide_from(was, since(event.start, time), frames);
            }
        }
    }

    /// Publishes the playhead for the controller.
    pub(crate) fn publish_position(&self) {
        let monitor = &self.graph.launcher.monitor;
        let (loop_start, loop_end) = self.loop_frames().unwrap_or((0, 0));
        let arrangement = self.time();
        let arrangement_beat = crate::tempo::beat_at(&self.graph.tempo, arrangement);
        monitor.published.fetch_add(1, Ordering::AcqRel);
        monitor.position.store(self.transport.position, Ordering::Release);
        monitor.arrangement.store(arrangement, Ordering::Release);
        monitor.loop_start.store(loop_start, Ordering::Release);
        monitor.loop_end.store(loop_end, Ordering::Release);
        monitor.frames_per_beat.store(self.graph.tempo.start_per_beat().to_bits(), Ordering::Release);
        monitor.published.fetch_add(1, Ordering::AcqRel);
        monitor.stretch_underruns.store(self.stretch_underruns(), Ordering::Relaxed);
        monitor.start_beat.store(self.transport.start_beat.to_bits(), Ordering::Relaxed);
        monitor.arrangement_beat.store(arrangement_beat.to_bits(), Ordering::Relaxed);
        monitor.arrangement_tempo.store(self.graph.tempo.bpm_at(arrangement_beat).to_bits(), Ordering::Relaxed);
    }
}

/// The arrangement frame `ahead` frames after `arrangement`, through the wrap of the loop
/// `looping` (start and end frames) when the playhead is before its end.
fn after_loop(arrangement: u64, ahead: u64, looping: Option<(u64, u64)>) -> u64 {
    let at = arrangement.saturating_add(ahead);
    match looping {
        Some((start, end)) if end > start && arrangement < end && at >= end => start + (at - end) % (end - start),
        _ => at,
    }
}

/// Remembers an envelope message on a graph, in the room it was built with: the oldest gives way.
/// Never allocates.
fn remember_envelope(messages: &mut Vec<(u64, usize, usize)>, message: (u64, usize, usize)) {
    if messages.len() < messages.capacity() {
        messages.push(message);
    } else if let Some(oldest) = messages.iter_mut().min_by_key(|m| m.0) {
        *oldest = message;
    }
}

/// Puts `processor` into the slot of plug-in `key` among `chains`.
fn place(chains: &mut [crate::chain::Chain], key: u64, mut processor: Processor) -> Placed {
    for chain in chains.iter_mut() {
        match chain.place(key, processor) {
            Placed::NoSlot(back) => processor = back,
            placed => return placed,
        }
    }
    Placed::NoSlot(processor)
}

/// Keeps `processor` until a graph with its slot takes over; one for the same plug-in that was
/// already waiting goes back. Never allocates: the caller checked there is room.
/// What a renderer gives back of its plug-ins: each device's processor, and what its slot
/// knew about it (instrument, latency).
#[derive(Default)]
pub(crate) struct Taken {
    pub(crate) processors: HashMap<u64, Processor>,
    pub(crate) info: HashMap<u64, PluginSlotInfo>,
}

impl Taken {
    /// Takes every plug-in processor out of `graph`'s chains, and what each slot knows.
    fn take_graph(&mut self, graph: &mut Graph) {
        for chain in &mut graph.chains {
            for slot in chain.plugin_slots() {
                self.info.insert(
                    slot.key,
                    PluginSlotInfo {
                        instrument: slot.instrument,
                        note_instances: slot.note_instances,
                        latency: slot.latency,
                    },
                );
                if let Some(processor) = slot.processor.take() {
                    self.processors.insert(slot.key, processor);
                }
            }
        }
    }
}

impl SwapState {
    /// Takes every processor the renderer holds: in the graph not taken back yet, the
    /// `current` one, parked without a slot, in graphs waiting to be swapped in and still in
    /// their queue. A device found twice keeps the newest, the one found last; so does what its
    /// slots knew about it.
    pub(crate) fn take_processors(&mut self, current: &mut Graph, taken: &mut Taken) {
        if let Some(held) = self.held.as_mut() {
            taken.take_graph(held);
        }
        taken.take_graph(current);
        for (key, processor) in self.parked.drain(..) {
            taken.processors.insert(key, processor);
        }
        if let Some(pending) = self.pending.as_mut() {
            taken.take_graph(&mut pending.graph);
        }
        if let Some(incoming) = self.incoming.as_mut() {
            while let Ok(mut swap) = incoming.pop() {
                taken.take_graph(&mut swap.graph);
            }
        }
        if let Some(queue) = self.plugins.as_mut() {
            while let Ok((key, processor)) = queue.pop() {
                taken.processors.insert(key, processor);
            }
        }
    }
}

fn park(parked: &mut Vec<(u64, Processor)>, retired: &mut Producer<Processor>, key: u64, processor: Processor) {
    if let Some(index) = parked.iter().position(|(k, _)| *k == key) {
        let (_, old) = parked.swap_remove(index);
        let _full = retired.push(old);
    }
    if parked.len() < parked.capacity() {
        parked.push((key, processor));
    } else {
        let _full = retired.push(processor);
    }
}

/// The tracks whose fader a move reaches as a message: those whose chain was built with its
/// volume, and the main channel's when the graph has its fader.
fn live_volumes(graph: &Graph) -> Vec<TrackId> {
    let chains = graph.chains.iter().filter(|c| c.built_volume.is_some()).map(|c| c.track);
    chains.chain(graph.main_fader.is_some().then_some(TrackId::MAIN)).collect()
}

/// The sends of `chains` a knob's turn reaches as a message: (track, return).
fn live_sends(chains: &[crate::chain::Chain]) -> Vec<(TrackId, TrackId)> {
    chains.iter().flat_map(|c| c.live_sends().map(move |target| (c.track, target))).collect()
}

/// Keeps the latest mapping range message per mapping (`track`, `source`, `slot`), bounded to
/// [`RECENT_MAPPINGS`] distinct mappings. A newer message for a known mapping replaces it; when
/// the table is full, the oldest distinct mapping gives way. Never allocates.
fn remember_mapping(recent: &mut Vec<MappingChange>, change: MappingChange) {
    if let Some(existing) = recent
        .iter_mut()
        .find(|old| old.track == change.track && old.source == change.source && old.slot == change.slot)
    {
        *existing = change;
        return;
    }
    if recent.len() < RECENT_MAPPINGS {
        recent.push(change);
        return;
    }
    if let Some(oldest) = recent.iter_mut().min_by_key(|old| old.seq)
        && change.seq >= oldest.seq
    {
        *oldest = change;
    }
}

/// Applies one LFO mapping range message to the matching chain without a graph rebuild.
fn apply_mapping(graph: &mut Graph, change: MappingChange) {
    if let Some(chain) = graph.chains.iter_mut().find(|chain| chain.track == change.track) {
        chain.set_mapping_range(change.source, change.slot, change.min, change.max, change.bipolar);
    }
}

/// Takes a message that `graph` was built after. A mixer value is in the graph already. A device
/// gets the value the graph holds, which after an undo is not the message's. Never allocates.
fn apply_covered_param(graph: &mut Graph, change: ParamChange) {
    if matches!(
        change.device,
        crate::MIXER_VOLUME
            | crate::MIXER_PAN
            | crate::MIXER_SEND
            | crate::MIXER_PAD_SEND
            | crate::MIXER_CROSSFADE
            | crate::MIXER_BRANCH
            | crate::MIXER_NESTED
    ) {
        return;
    }
    let Some(chain) = graph.chains.iter_mut().find(|c| c.track == change.track) else { return };
    if change.device != crate::MIXER_PLUGIN {
        chain.set_covered_param(change.device, change.param, change.value);
    } else if let (Ok(id), Some(slot)) =
        (u32::try_from(change.param), chain.plugin_slots().find(|slot| slot.key == change.key))
    {
        slot.params.set_covered(id, change.value);
    }
}

fn apply_param(graph: &mut Graph, change: ParamChange) {
    // The crossfader scales every chain that carries an assign of its own.
    if change.device == crate::MIXER_CROSSFADE {
        for chain in &mut graph.chains {
            chain.set_live_crossfade(change.value);
        }
        return;
    }
    // The main fader of a main channel with no chain scales the whole mix.
    if change.track == TrackId::MAIN
        && change.device == crate::MIXER_VOLUME
        && let Some((built, fader)) = graph.main_fader.as_mut()
    {
        if change.value.is_finite()
            && change.value >= 0.0
            && let Some(ratio) = crate::chain::live_ratio(change.value, *built)
        {
            fader.target = ratio;
        }
        return;
    }
    if let Some(chain) = graph.chains.iter_mut().find(|c| c.track == change.track) {
        if change.device == crate::MIXER_VOLUME {
            chain.set_live_volume(change.value);
        } else if change.device == crate::MIXER_PAN {
            chain.set_live_pan(change.value);
        } else if change.device == crate::MIXER_BRANCH {
            if let Some((group, branch, value)) = crate::branch_of_param(change.param) {
                chain.set_live_branch(group, branch, value, change.value);
            }
        } else if change.device == crate::MIXER_SEND {
            chain.set_live_send(TrackId(u32::try_from(change.param).unwrap_or(u32::MAX)), change.value);
        } else if change.device == crate::MIXER_PLUGIN {
            if let (Ok(id), Some(slot)) =
                (u32::try_from(change.param), chain.plugin_slots().find(|slot| slot.key == change.key))
            {
                slot.params.set(id, change.value);
            }
        } else if change.device == crate::MIXER_NESTED {
            let (group, branch, device, param) = crate::nested_of_param(change.param);
            chain.set_nested_param(group, branch, device, param, change.value);
        } else if change.device == crate::MIXER_PAD_SEND
            && let Some((group, pad, return_index)) = crate::pad_send_of_param(change.param)
        {
            chain.set_live_pad_send(group, pad, return_index, change.value);
        } else {
            chain.set_param(change.device, change.param, change.value);
        }
    }
}

impl Controller {
    /// Makes the renderer play `project` from now on, keeping what is playing (ADR 0005): builds
    /// it on this thread and swaps it in about [`SWAP_AHEAD_SECONDS`] from now. Fails if the
    /// project cannot be rendered or the renderer has not taken the previous updates yet.
    pub fn update(&mut self, project: &Project) -> Result<(), crate::ControlError> {
        self.update_with_scenes(project, None)
    }

    /// Like [`Controller::update`], for a project whose launcher differs from the one sent
    /// before by the inserted or removed scene `scenes` ([`SceneShift::between`]): what each
    /// column plays and has queued moves with its slot.
    pub fn update_with_scenes(
        &mut self,
        project: &Project,
        scenes: Option<SceneShift>,
    ) -> Result<(), crate::ControlError> {
        let updater = &mut self.updater;
        let collect_began = std::time::Instant::now();
        updater.collect();
        let collect_took = collect_began.elapsed();
        let mut plugins = Plugins {
            info: updater.plugin_info.clone(),
            steps: updater.plugin_steps.clone(),
            param_info: updater.plugin_params.clone(),
            held: updater.plugin_held.clone(),
            processors: HashMap::new(),
            carried: false,
        };
        let mut graph = Graph::build(
            project,
            &updater.audio,
            &updater.assets,
            &*updater.devices,
            updater.sample_rate,
            &mut plugins,
            None,
            &updater.frozen,
        )
        .map_err(crate::ControlError::Build)?;
        crate::build_report::add(&format!("old graphs dropped {:.1} ms", collect_took.as_secs_f64() * 1000.0));
        let sent = Arc::clone(&graph.tempo);
        updater.live_volumes = live_volumes(&graph);
        updater.live_sends = live_sends(&graph.chains);
        updater.live_pans = graph.chains.iter().filter(|c| c.built_pan.is_some()).map(|c| c.track).collect();
        let monitor = &self.monitor;
        let (at, arrangement) = if monitor.running() {
            let ahead =
                if graph.ahead.is_empty() { 0 } else { (SWAP_AHEAD_SECONDS * f64::from(updater.sample_rate)) as u64 };
            let (position, arrangement, looping, playing) = monitor.playhead();
            // Arrangement frames are in the playing graph's tempo map; the swap keeps the beat, so
            // the new graph's voices go to the same beat in its own map. At constant tempos the
            // playing graph's frames per beat come from the monitor, exact even with an edit
            // still on its way; a changing map is the last one sent.
            let at = after_loop(arrangement, ahead, looping);
            let moved = if updater.tempo.is_constant() && graph.tempo.is_constant() {
                crate::tempo::rescale_constant(at, playing, graph.tempo.start_per_beat())
            } else {
                crate::tempo::rescale(at, &updater.tempo, &graph.tempo)
            };
            (position + ahead, Some(moved))
        } else {
            (0, None)
        };
        if let Some(arrangement) = arrangement {
            graph.ahead.move_to(arrangement);
        }
        // The worker may take voices over from the playing graph: it goes to the stretch thread
        // only when the swap is sure to be queued (this is the queue's one producer), or those
        // voices would go with this graph.
        if updater.swaps.is_full() {
            return Err(crate::ControlError::Full("edits"));
        }
        if let Some(thread) = updater.stretch.as_mut() {
            let began = std::time::Instant::now();
            // The thread takes the unchanged clips' voices over and renders the rest (#743).
            // The launcher's stretch voices are built there too, not here (#793). First: should
            // the worker below not get in, this one costs nothing to lose.
            if let Some(preparer) = graph.launcher.take_preparer() {
                thread.add_preparer(preparer)?;
            }
            if let Some(worker) = graph.ahead.take_worker_unfilled() {
                thread.add(worker)?;
            }
            crate::build_report::add(&format!("rings filled {:.1} ms", began.elapsed().as_secs_f64() * 1000.0));
        }
        updater
            .swaps
            .push(Swap {
                graph,
                at,
                arrangement,
                param_seq: updater.param_seq,
                envelope_seq: updater.envelope_seq,
                mapping_seq: updater.mapping_seq,
                scenes,
            })
            .map_err(|_| crate::ControlError::Full("edits"))
            .map(|()| updater.tempo = sent)
    }

    /// Sets parameter `param` (its index in the device's info) of the device at index `device`
    /// among `track`'s channel's devices, from the start of the next audio block, without
    /// building a new graph. The project should hold the new value already, so the next graph
    /// built from it keeps it. Fails if the message queue is full.
    pub fn set_device_param(
        &mut self,
        track: TrackId,
        device: usize,
        param: usize,
        value: f64,
    ) -> Result<(), crate::ControlError> {
        let updater = &mut self.updater;
        // A fader move ([`crate::MIXER_VOLUME`]) only reaches a track whose chain can take it.
        if device == crate::MIXER_VOLUME && !updater.live_volumes.contains(&track) {
            return Err(crate::ControlError::NeedsGraph("the track's volume"));
        }
        // A send's turn only reaches a send the playing graph has.
        let target = TrackId(u32::try_from(param).unwrap_or(u32::MAX));
        if device == crate::MIXER_SEND && !updater.live_sends.contains(&(track, target)) {
            return Err(crate::ControlError::NeedsGraph("the send"));
        }
        // A pan on a lane, or a group's, takes a new graph.
        if device == crate::MIXER_PAN && (!updater.live_pans.contains(&track) || !value.is_finite()) {
            return Err(crate::ControlError::NeedsGraph("the track's pan"));
        }
        // The crossfader reaches every chain on its own assign; it needs no new graph.
        let seq = updater.param_seq + 1;
        updater
            .params
            .push(ParamChange { seq, track, device, param, value, key: 0 })
            .map_err(|_| crate::ControlError::Full("parameter changes"))?;
        updater.param_seq = seq;
        Ok(())
    }

    /// Sets parameter `id` of the plug-in device `key` on `track`'s chain (at its top or inside
    /// a device group) to `value`, in the plug-in's own range, from the start of the next audio
    /// block, without building a new graph; the slot keeps it for a restart. Unlike
    /// [`Controller::set_device_param`] inside a group, it holds any parameter id. The project
    /// should hold the value already. Fails if the message queue is full.
    pub fn set_plugin_param(
        &mut self,
        track: TrackId,
        key: u64,
        id: u32,
        value: f64,
    ) -> Result<(), crate::ControlError> {
        let updater = &mut self.updater;
        let seq = updater.param_seq + 1;
        let param = usize::try_from(id).map_err(|_| crate::ControlError::NeedsGraph("the plug-in parameter"))?;
        updater
            .params
            .push(ParamChange { seq, track, device: crate::MIXER_PLUGIN, param, value, key })
            .map_err(|_| crate::ControlError::Full("parameter changes"))?;
        updater.param_seq = seq;
        Ok(())
    }

    /// Sets the range and polarity of one LFO mapping on `track` from `source`'s `slot` from the
    /// start of the next audio block, without building a new graph. The project should hold the
    /// new values already, so the next graph built from it keeps them. Fails if the message queue
    /// is full.
    pub fn set_mapping_range(
        &mut self,
        track: TrackId,
        source: DeviceId,
        slot: u8,
        min: f64,
        max: f64,
        bipolar: bool,
    ) -> Result<(), crate::ControlError> {
        let updater = &mut self.updater;
        let seq = updater.mapping_seq + 1;
        updater
            .mappings
            .push(MappingChange { seq, track, source, slot, min, max, bipolar })
            .map_err(|_| crate::ControlError::Full("mapping range changes"))?;
        updater.mapping_seq = seq;
        Ok(())
    }

    /// Puts `clip`'s gain envelope, the clip at index `index` on arrangement lane `lane`, in place
    /// on what plays from the next audio block, without building a new graph: an envelope is not
    /// how a clip is read or stretched, and a new graph for each frame of a drag handed every
    /// stretched voice over, which a voice in the middle of a jump (a loop's wrap) did not survive.
    /// The project should hold the envelope already, so the next graph built from it keeps it.
    /// Fails if the message queue is full.
    pub fn set_clip_envelope(
        &mut self,
        lane: usize,
        index: usize,
        clip: &suhina_model::Clip,
    ) -> Result<(), crate::ControlError> {
        let updater = &mut self.updater;
        updater.collect();
        let envelope = crate::audio::Envelope::of(clip, &crate::tempo::TempoClock::of(&updater.tempo));
        let seq = updater.envelope_seq + 1;
        updater
            .envelopes
            .push(EnvelopeChange { seq, lane, clip: index, envelope })
            .map_err(|_| crate::ControlError::Full("envelope changes"))?;
        updater.envelope_seq = seq;
        Ok(())
    }

    /// Tells the graphs built from now on what is known about the project's plug-in devices
    /// (ADR 0006): which have a slot, which are instruments, the delay each adds. Takes effect
    /// with the next [`Controller::update`].
    pub fn set_plugin_info(&mut self, info: HashMap<u64, PluginSlotInfo>) {
        self.updater.plugin_info = info;
    }

    /// Tells the graphs built from now on which parameters of each plug-in device take steps
    /// ([`Plugins::steps`]). Takes effect with the next [`Controller::update`].
    pub fn set_plugin_steps(&mut self, steps: crate::PluginSteps) {
        self.updater.plugin_steps = steps;
    }

    /// Tells the graphs built from now on the shapes and listed values of each plug-in device's
    /// parameters ([`Plugins::param_info`]). Takes effect with the next [`Controller::update`].
    pub fn set_plugin_params(&mut self, params: crate::PluginParams) {
        self.updater.plugin_params = params;
    }

    /// Tells the graphs built from now on which imported lanes of each plug-in device wait for
    /// their plug-in ([`crate::PluginHeld`]). Takes effect with the next [`Controller::update`].
    pub fn set_plugin_held(&mut self, held: crate::PluginHeld) {
        self.updater.plugin_held = held;
    }

    /// What the graphs are built with about plug-in devices.
    pub fn plugin_info(&self) -> &HashMap<u64, PluginSlotInfo> {
        &self.updater.plugin_info
    }

    /// The step-held parameters the graphs are built with.
    pub fn plugin_steps(&self) -> &crate::PluginSteps {
        &self.updater.plugin_steps
    }

    /// The parameter shapes and stable base values the graphs are built with.
    pub fn plugin_params(&self) -> &crate::PluginParams {
        &self.updater.plugin_params
    }

    /// Which imported lanes of each plug-in device the graphs are built without.
    pub fn plugin_held(&self) -> &crate::PluginHeld {
        &self.updater.plugin_held
    }

    /// Puts into `plugins` the lists, parameter shapes and held-back lanes the controller has
    /// handed the engine since the renderer they come from was built
    /// ([`Renderer::into_plugins`] carries only what that renderer was built with). Without it
    /// a renderer built from them, for a new audio output or another sample rate, would play an
    /// imported lane held back in the meantime or lose parameter shapes (#1810). Off the audio
    /// thread.
    pub fn carry_over(&self, plugins: &mut Plugins) {
        plugins.steps.clone_from(&self.updater.plugin_steps);
        plugins.param_info.clone_from(&self.updater.plugin_params);
        plugins.held.clone_from(&self.updater.plugin_held);
    }

    /// Sends the running plug-in `processor` for the plug-in device `key` to the audio thread:
    /// it plays from the next block in which a graph has its slot, replacing any processor
    /// there (a restarted plug-in replaces its crashed one). When the queue is full (it holds
    /// `PLUGIN_QUEUE`, and the audio thread empties it block by block) the processor comes
    /// back, to be sent again later: a full queue passes, and the plug-in runs meanwhile.
    pub fn send_plugin(&mut self, key: u64, processor: Box<dyn PluginProcessor>) -> Result<(), crate::PluginNotTaken> {
        let updater = &mut self.updater;
        updater.collect();
        updater
            .plugins
            .push((key, processor))
            .map_err(|rtrb::PushError::Full((_, processor))| crate::PluginNotTaken(processor))
    }

    /// Drops processors the audio thread has given back (replaced, or of removed devices), and
    /// what the preview voice and metronome let go of.
    pub fn collect(&mut self) {
        self.updater.collect();
        self.preview.collect();
        self.clicks.collect();
    }

    /// Builds the graphs from now on with `audio` (ADR 0011): the session's pool after files
    /// were added. Takes effect with the next [`Controller::update`].
    pub fn set_audio(&mut self, audio: Arc<AudioPool>) {
        self.updater.audio = audio;
    }

    /// The audio the graphs are built with.
    pub fn audio(&self) -> &Arc<AudioPool> {
        &self.updater.audio
    }

    /// Builds the graphs from now on with `assets` ([docs/spec/nam-amp-and-cab.md]): the
    /// session's parsed models and IRs after a device's file changed. Takes effect with the
    /// next [`Controller::update`].
    pub fn set_assets(&mut self, assets: Arc<crate::DeviceAssets>) {
        self.updater.assets = assets;
    }

    /// Builds the graphs from now on with `frozen`, the sounds of the frozen tracks
    /// (`docs/spec/track-freeze.md` › The player). Takes effect with the next
    /// [`Controller::update`].
    pub fn set_frozen(&mut self, frozen: crate::FrozenTracks) {
        self.updater.frozen = frozen;
    }

    /// The files the graphs are built with.
    pub fn assets(&self) -> &Arc<crate::DeviceAssets> {
        &self.updater.assets
    }

    /// Previews `data` from `from` seconds at `gain` (linear), replacing any preview (ADR 0011).
    /// Fails if the queue is full.
    pub fn preview_sample(
        &mut self,
        data: Arc<crate::AudioData>,
        from: f64,
        gain: f32,
    ) -> Result<(), crate::ControlError> {
        let from = if from.is_finite() { from.max(0.0) } else { 0.0 };
        let gain = if gain.is_finite() { gain.clamp(0.0, 4.0) } else { 0.0 };
        self.preview.send(crate::preview::PreviewCommand::Sample { data, from, gain })
    }

    /// Previews notes ([`crate::preview_notes`] makes them) through their track's instrument,
    /// or through their fallback instrument when the track has none; the fallback plays at
    /// `gain` (linear). Replaces any preview. Fails if the queue is full.
    pub fn preview_notes(&mut self, notes: crate::PreviewNotes, gain: f32) -> Result<(), crate::ControlError> {
        let gain = if gain.is_finite() { gain.clamp(0.0, 4.0) } else { 0.0 };
        self.preview.send(crate::preview::PreviewCommand::Notes { notes: Box::new(notes), gain })
    }

    /// Starts the notes ([`crate::preview_notes`] makes them) and holds them until
    /// [`Controller::preview_note_off`]: the piano roll's key column (`preview.noteOn`).
    /// Replaces any preview. Fails if the queue is full.
    pub fn preview_note_on(&mut self, notes: crate::PreviewNotes, gain: f32) -> Result<(), crate::ControlError> {
        let gain = if gain.is_finite() { gain.clamp(0.0, 4.0) } else { 0.0 };
        self.preview.send(crate::preview::PreviewCommand::Hold { notes: Box::new(notes), gain, add: false })
    }

    /// Holds `notes` as [`Self::preview_note_on`] does, but alongside the notes already held on
    /// the same track, which go on sounding; with nothing held there it is the same as
    /// [`Self::preview_note_on`]. Fails if the queue is full.
    pub fn preview_note_add(&mut self, notes: crate::PreviewNotes, gain: f32) -> Result<(), crate::ControlError> {
        let gain = if gain.is_finite() { gain.clamp(0.0, 4.0) } else { 0.0 };
        self.preview.send(crate::preview::PreviewCommand::Hold { notes: Box::new(notes), gain, add: true })
    }

    /// Releases the held note of `key`, or every held note when `key` is `None`. Fails if the
    /// queue is full.
    pub fn preview_note_off(&mut self, key: Option<u8>) -> Result<(), crate::ControlError> {
        self.preview.send(crate::preview::PreviewCommand::Release { key })
    }

    /// A fallback instrument for [`crate::preview_notes`]: the device factory's preview
    /// instrument, made at the renderer's rate.
    pub fn preview_instrument(&self) -> Option<Box<dyn suhina_device_api::Device>> {
        self.updater.devices.preview_instrument(f64::from(self.updater.sample_rate))
    }

    /// Changes the level of what is previewed now to `gain` (linear), gliding there without a
    /// click. Fails if the queue is full.
    pub fn preview_gain(&mut self, gain: f32) -> Result<(), crate::ControlError> {
        let gain = if gain.is_finite() { gain.clamp(0.0, 4.0) } else { 0.0 };
        self.preview.send(crate::preview::PreviewCommand::Gain(gain))
    }

    /// Stops the preview. Fails if the queue is full.
    pub fn preview_stop(&mut self) -> Result<(), crate::ControlError> {
        self.preview.send(crate::preview::PreviewCommand::Stop)
    }

    /// Whether a preview plays, and where.
    pub fn preview_monitor(&self) -> &crate::PreviewMonitor {
        &self.preview_monitor
    }

    /// The renderer's sample rate.
    pub fn sample_rate(&self) -> u32 {
        self.updater.sample_rate
    }

    /// Runs the renderer's stretch worker on a thread of its own (ADR 0003), for this graph and
    /// every graph [`Controller::update`] sends later, and builds the launcher's stretch voices
    /// there. Call it before the renderer goes to the audio thread; the thread stops when the
    /// controller is dropped.
    pub fn run_stretch_worker(&mut self, renderer: &mut Renderer) -> std::io::Result<()> {
        let mut thread = StretchThread::spawn()?;
        if let Some(worker) = renderer.take_stretch_worker() {
            thread.add(worker).map_err(std::io::Error::other)?;
        }
        if let Some(preparer) = renderer.graph.launcher.take_preparer() {
            thread.add_preparer(preparer).map_err(std::io::Error::other)?;
        }
        self.updater.stretch = Some(thread);
        Ok(())
    }

    /// A test barrier for the real stretch thread's queued work, outside audio processing.
    #[cfg(test)]
    pub(crate) fn sync_stretch_worker(&self) {
        self.updater.stretch.as_ref().expect("stretch thread was started").sync();
    }

    /// Frames of stretched clips that were not ready in time and played as silence.
    pub fn stretch_underruns(&self) -> u64 {
        self.monitor.stretch_underruns.load(Ordering::Relaxed)
    }

    /// Graph swaps while playing that moved the stretch voices, so far.
    pub fn stretch_moves(&self) -> u64 {
        self.monitor.stretch_moves.load(Ordering::Relaxed)
    }

    /// Plug-in blocks the playing graph's plug-ins did not answer in time, and the plug-in (its
    /// key) that missed most with its count.
    pub fn plugin_misses(&self) -> (u64, u64, u64) {
        let m = &self.monitor;
        (
            m.plugin_misses.load(Ordering::Relaxed),
            m.worst_plugin.load(Ordering::Relaxed),
            m.worst_misses.load(Ordering::Relaxed),
        )
    }

    /// Blocks a chain came back from a render worker after its deadline, and the track (its id)
    /// that missed most with its count (ADR 0038 › 3).
    pub fn render_misses(&self) -> (u64, u64, u64) {
        let m = &self.monitor;
        (
            m.render_misses.load(Ordering::Relaxed),
            m.worst_render_track.load(Ordering::Relaxed),
            m.worst_render_misses.load(Ordering::Relaxed),
        )
    }

    /// Plug-in blocks that were not sent at all (their host was still busy with an earlier
    /// one), and the longest round trip a plug-in answered in, in microseconds.
    pub fn plugin_time(&self) -> (u64, u32) {
        let m = &self.monitor;
        (m.plugin_blocked.load(Ordering::Relaxed), m.worst_trip.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod after_loop_tests {
    use super::after_loop;

    #[test]
    fn a_swap_past_the_loop_end_lands_after_the_wrap() {
        let looping = Some((1_000, 5_000));
        assert_eq!(after_loop(4_000, 500, looping), 4_500);
        assert_eq!(after_loop(4_800, 500, looping), 1_300);
        assert_eq!(after_loop(4_800, 500, None), 5_300);
        // A playhead past the loop end plays on without wrapping.
        assert_eq!(after_loop(6_000, 500, looping), 6_500);
    }

    #[test]
    fn mapping_replay_keeps_the_latest_range_for_each_mapping() {
        use super::{MappingChange, RECENT_MAPPINGS, remember_mapping};
        use suhina_model::{DeviceId, TrackId};
        let change = |seq: u64, source: u32, slot: u8, max: f64| MappingChange {
            seq,
            track: TrackId(1),
            source: DeviceId(source),
            slot,
            min: 0.0,
            max,
            bipolar: true,
        };
        let mut recent = Vec::with_capacity(RECENT_MAPPINGS);
        remember_mapping(&mut recent, change(1, 1, 1, 0.25));
        remember_mapping(&mut recent, change(2, 1, 1, 0.75));
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].seq, 2);
        assert_eq!(recent[0].max, 0.75, "a later range replaces the same mapping");
        // Repeating one mapping more than the table holds keeps only its latest message.
        let mut repeatedly = Vec::with_capacity(RECENT_MAPPINGS);
        for seq in 1..=(RECENT_MAPPINGS as u64 * 2) {
            remember_mapping(&mut repeatedly, change(seq, 9, 1, seq as f64));
        }
        assert_eq!(repeatedly.len(), 1);
        assert_eq!(repeatedly[0].seq, RECENT_MAPPINGS as u64 * 2);
        assert_eq!(repeatedly[0].max, (RECENT_MAPPINGS * 2) as f64);
        // A full project's worth of distinct mappings (MAX_MODULATIONS = RECENT_MAPPINGS) keeps
        // the first mapping's latest message instead of evicting it after a smaller fixed cap.
        let mut full = Vec::with_capacity(RECENT_MAPPINGS);
        for i in 1..=RECENT_MAPPINGS as u32 {
            remember_mapping(&mut full, change(u64::from(i), i, 1, 0.5));
        }
        assert_eq!(full.len(), RECENT_MAPPINGS);
        remember_mapping(&mut full, change(RECENT_MAPPINGS as u64 + 1, 1, 1, 0.75));
        assert_eq!(full.len(), RECENT_MAPPINGS);
        assert!(full.iter().any(|c| c.source == DeviceId(1) && c.max == 0.75));
        // More distinct mappings than the table holds: the original mapping's latest message
        // remains until a newer one replaces it, never its stale first message.
        for i in 2..=(RECENT_MAPPINGS as u32 + 1) {
            remember_mapping(&mut recent, change(u64::from(i) + 1, i, 1, 0.5));
        }
        assert_eq!(recent.len(), RECENT_MAPPINGS);
        assert!(
            !recent.iter().any(|c| c.source == DeviceId(1)),
            "the oldest distinct mapping gives way when the bounded table is full"
        );
        remember_mapping(&mut recent, change(1_000, 2, 1, 0.9));
        let updated = recent.iter().find(|c| c.source == DeviceId(2)).expect("mapping kept");
        assert_eq!((updated.seq, updated.max), (1_000, 0.9));
    }
}

#[cfg(test)]
mod receive_plugins_tests {
    use super::*;
    use crate::{AudioPool, RenderInputs, RenderOptions, chain_tests, plugin_devices};
    use std::time::Duration;
    use suhina_model::DeviceKind;

    struct Marker;

    impl PluginProcessor for Marker {
        fn process(
            &mut self,
            _buffer: &mut [f32],
            _events: &[(usize, suhina_device_api::NoteEvent)],
            _timeout: Duration,
        ) -> bool {
            true
        }
    }

    /// A processor arriving while a graph waits to take over goes into that graph, not into the
    /// one it replaces: a restarted plug-in must not run there before the held-lane change it
    /// came with is in force (#1810).
    #[test]
    fn a_processor_arriving_with_a_pending_graph_goes_into_that_graph() {
        let mut plug = chain_tests::device("plug-in", &[]);
        plug.kind = DeviceKind::Vst3 { id: "565354416263646566".into() };
        let p = chain_tests::project(vec![chain_tests::note(0.0, 8.0, 69)], 8.0, vec![plug]);
        let key = plugin_devices(&p)[0].key;
        let mut plugins = Plugins::new();
        plugins.set_info(key, PluginSlotInfo::default());
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
            chain_tests::SR,
            RenderOptions::STOPPED,
        )
        .unwrap();
        let mut controller = renderer.controller();
        controller.update(&p).unwrap();
        controller.send_plugin(key, Box::new(Marker)).unwrap();
        renderer.receive_swap();
        assert!(renderer.swap.pending.is_some());
        renderer.receive_plugins();
        let has_processor = |chains: &mut Vec<crate::chain::Chain>| {
            chains
                .iter_mut()
                .flat_map(|chain| chain.plugin_slots())
                .any(|slot| slot.key == key && slot.processor.is_some())
        };
        assert!(!has_processor(&mut renderer.graph.chains), "the old graph must not get the new processor");
        let pending = renderer.swap.pending.as_mut().unwrap();
        assert!(has_processor(&mut pending.graph.chains), "the graph waiting to take over gets it");
    }
}
