// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The audio half of a hosted plug-in, as the engine runs it on the audio thread: its events
//! put in order, its block sent and its answer read within the deadline.

use super::*;

/// How a hosted plug-in keeps up with the engine: the blocks it was given and the ones it did
/// not answer in time (sent late, or not sent because the host was still busy), counted on
/// the audio thread and read by the session for the device panel.
#[derive(Debug, Default)]
pub struct BlockCounts {
    blocks: AtomicU32,
    late: AtomicU32,
    /// The longest a block's round trip took, in microseconds.
    longest_us: AtomicU32,
    /// Blocks that came with no time left before the deadline (an earlier plug-in used it).
    no_time: AtomicU32,
    /// The longest the plug-in itself took to process a block, in microseconds, as its host
    /// measured it (#1262): beside `longest_us`, it tells a slow plug-in from a host that woke
    /// late.
    longest_process_us: AtomicU32,
    /// The plug-in's processing times added up, and how many blocks they are, for the average.
    process_sum_us: AtomicU64,
    timed: AtomicU32,
}

impl BlockCounts {
    /// Blocks given and blocks not answered in time, so far.
    pub fn read(&self) -> (u32, u32) {
        (self.blocks.load(Ordering::Relaxed), self.late.load(Ordering::Relaxed))
    }

    /// The longest a block's round trip took, in microseconds.
    pub fn longest_us(&self) -> u32 {
        self.longest_us.load(Ordering::Relaxed)
    }

    /// Blocks that came with no time left before the deadline.
    pub fn no_time(&self) -> u32 {
        self.no_time.load(Ordering::Relaxed)
    }

    /// The longest the plug-in itself took to process a block, in microseconds.
    pub fn longest_process_us(&self) -> u32 {
        self.longest_process_us.load(Ordering::Relaxed)
    }

    /// The plug-in's average processing time a block, in microseconds; 0 before any was timed.
    pub fn average_process_us(&self) -> u32 {
        let timed = u64::from(self.timed.load(Ordering::Relaxed));
        let sum = self.process_sum_us.load(Ordering::Relaxed);
        sum.checked_div(timed).map_or(0, |average| u32::try_from(average).unwrap_or(u32::MAX))
    }

    /// Counts one block's processing time, as the host measured it. Never allocates.
    pub(crate) fn processed(&self, process_us: u32) {
        self.longest_process_us.fetch_max(process_us, Ordering::Relaxed);
        self.process_sum_us.fetch_add(u64::from(process_us), Ordering::Relaxed);
        self.timed.fetch_add(1, Ordering::Relaxed);
    }
}

/// The audio half of a hosted plug-in, as the engine runs it: real-time safe.
pub struct Hosted {
    parameter_identity_matches: bool,
    /// Parameters whose values are not sent: imported lanes' that the plug-in standing in does not
    /// have.
    unmatched: Vec<u32>,
    gate: Option<super::transport_gate::TransportGate>,
    continuation: suhina_engine::SongPosition,
    rate: u32,
    /// Live notes arriving during the stop fade wait for the first stopped block, so
    /// its transport transition cannot reset a newly started voice.
    /// Each with the MIDI channel it is on.
    stop_notes: Vec<(DeviceEvent, u8)>,
    stop_notes_overflow: bool,
    audio: PluginAudio,
    input: Vec<f32>,
    output: Vec<f32>,
    /// The link carries four channels: the sound in the first two, the key (sidechain) in the
    /// next two (`docs/spec/sidechain.md` › Plug-in buses).
    wide: bool,
    /// The key for the next block, and how many of its samples were set (0: none, silence).
    key: Vec<f32>,
    keyed: usize,
    /// The block's events as sent: parameter values and notes merged in frame order.
    events: Vec<Event>,
    /// The block's notes and its parameter values, before they are merged.
    notes: Vec<Event>,
    /// Host note ids for identified notes (ADR 0039).
    note_ids: NoteIds,
    params: Vec<Event>,
    /// The parameter values the engine gave for the next block ([`PluginProcessor::automate`]).
    automated: Vec<Event>,
    /// Releases and parameter values (the latest of each) from blocks that were not sent (the
    /// host still busy with an earlier one), sent at the start of the next block that is, so
    /// no note is left hanging and no automation is lost.
    carried: Vec<Event>,
    counts: Arc<BlockCounts>,
    /// When the block out was sent, for `longest_us`: the engine may look at other chains'
    /// plug-ins before it waits for this one's answer (#151), so the round trip is timed from
    /// here, not from the wait.
    sent_at: Option<std::time::Instant>,
    /// Where the song is, as the plug-in is told with the next block: its tempo-synced parts
    /// and an ARA renderer (ADR 0033) follow it.
    song: suhina_engine::SongPosition,
    /// Its own last block was not answered in time: its processing time comes with the late
    /// answer, read before the next block goes (#1262).
    late_time: bool,
}

impl Hosted {
    /// The link's samples for a block of `buffer`'s (stereo) frames: twice as many on a wide
    /// link, which carries the key beside the sound.
    fn link_len(&self, buffer: &[f32]) -> usize {
        if self.wide { buffer.len() * 2 } else { buffer.len() }
    }

    pub fn new(audio: PluginAudio) -> Self {
        Self {
            parameter_identity_matches: true,
            unmatched: Vec::new(),
            gate: None,
            continuation: suhina_engine::SongPosition::default(),
            rate: 1,
            stop_notes: Vec::with_capacity(MAX_EVENTS / 2),
            stop_notes_overflow: false,
            wide: audio.channels() >= 4,
            input: vec![0.0; MAX_BLOCK_FRAMES * audio.channels().clamp(2, 4) as usize],
            output: vec![0.0; MAX_BLOCK_FRAMES * audio.channels().clamp(2, 4) as usize],
            key: vec![0.0; MAX_BLOCK_FRAMES * 2],
            keyed: 0,
            audio,
            events: Vec::with_capacity(MAX_EVENTS),
            notes: Vec::with_capacity(MAX_EVENTS),
            note_ids: NoteIds::new(),
            params: Vec::with_capacity(MAX_EVENTS),
            automated: Vec::with_capacity(MAX_BLOCK_PARAMS),
            carried: Vec::with_capacity(MAX_EVENTS),
            counts: Arc::new(BlockCounts::default()),
            sent_at: None,
            song: suhina_engine::SongPosition::default(),
            late_time: false,
        }
    }

    /// Keep notes and audio running when an imported parameter identity cannot be mapped.
    pub fn with_parameter_identity(mut self, matches: bool) -> Self {
        self.parameter_identity_matches = matches;
        self
    }

    /// Send no values of the parameters `unmatched`; every other one plays.
    pub fn without_parameters(mut self, unmatched: &[(u32, String)]) -> Self {
        self.unmatched = unmatched.iter().map(|(id, _)| *id).collect();
        self
    }

    /// The counts this keeps while the engine runs it.
    pub fn counts(&self) -> Arc<BlockCounts> {
        Arc::clone(&self.counts)
    }

    /// Instruments fade before a transport stop; downstream effects keep their tails.
    pub fn with_instrument_transport(mut self, instrument: bool, rate: u32) -> Self {
        self.gate = instrument.then(|| super::transport_gate::TransportGate::new(rate));
        self.rate = rate.max(1);
        self
    }
}

/// The events of the song's place sent with every block (transport, tempo, beat, bar, the loop
/// in beats and in seconds): room for them is kept in a block's parameter events.
pub(super) const SONG_EVENTS: usize = 6;

/// The events [`all_notes_off_everywhere`] adds: the pedal up and all notes off on each of the
/// 16 channels. A block keeps room for them among its notes.
pub(super) const RELEASE_EVERYWHERE: usize = 32;

/// Moves what earlier blocks could not send from `carried` to the start of this block, at its
/// first frame: parameter values into `params` while `reserve` places are left for the song's
/// place, the rest into `notes` while it has room. What does not fit stays carried for the next
/// block. Never allocates.
pub(super) fn take_carried(carried: &mut Vec<Event>, params: &mut Vec<Event>, notes: &mut Vec<Event>, reserve: usize) {
    let params_room = params.capacity().saturating_sub(reserve);
    let notes_room = notes.capacity();
    carried.retain(|event| {
        let event = Event { frame: 0, ..*event };
        let (to, room) = match event.kind {
            EventKind::Param { .. } => (&mut *params, params_room),
            _ => (&mut *notes, notes_room),
        };
        if to.len() < room {
            to.push(event);
            false
        } else {
            true
        }
    });
}

/// Keeps the releases among `events` in `carried`, and the latest value of each parameter and
/// of each channel's pitch bend and pressure, within its capacity: a wheel let go in a block
/// that was not sent still comes back to rest. Never allocates.
pub(super) fn carry_releases(events: &[Event], carried: &mut Vec<Event>) {
    let room = carried.capacity();
    let latest = |e: &Event| {
        matches!(e.kind, EventKind::Param { .. } | EventKind::PitchBend { .. } | EventKind::Pressure { .. })
    };
    for event in events.iter().filter(|e| releases(e) || latest(e)) {
        let same = |c: &Event| match (c.kind, event.kind) {
            (EventKind::Param { id: a, .. }, EventKind::Param { id: b, .. }) => a == b,
            (EventKind::PitchBend { channel: a, .. }, EventKind::PitchBend { channel: b, .. }) => a == b,
            (EventKind::Pressure { channel: a, .. }, EventKind::Pressure { channel: b, .. }) => a == b,
            _ => false,
        };
        if let Some(older) = carried.iter_mut().find(|c| same(c)) {
            *older = *event;
            continue;
        }
        if carried.len() < room {
            carried.push(*event);
        }
    }
}

/// `params` and `notes`, each in frame order, into `out` in frame order, a parameter value
/// before a note at the same frame (so a note starts with the sound it is set to), within
/// `out`'s capacity. Returns how many of `params` and of `notes` went in: the rest are the
/// last of each, which did not fit. Never allocates.
pub(super) fn merge(params: &[Event], notes: &[Event], out: &mut Vec<Event>) -> (usize, usize) {
    let room = out.capacity().min(MAX_EVENTS);
    let (mut from_params, mut from_notes) = (0, 0);
    while out.len() < room {
        let next = match (params.get(from_params), notes.get(from_notes)) {
            (Some(p), Some(n)) if p.frame <= n.frame => {
                from_params += 1;
                p
            }
            (_, Some(n)) => {
                from_notes += 1;
                n
            }
            (Some(p), None) => {
                from_params += 1;
                p
            }
            (None, None) => break,
        };
        out.push(*next);
    }
    (from_params, from_notes)
}

/// Whether `event` lets go of something (a note, the sustain pedal, all notes), so it must
/// not be lost with a block that was not sent.
pub(super) fn releases(event: &Event) -> bool {
    match event.kind {
        EventKind::NoteOff { .. } => true,
        EventKind::Controller { number, .. } => number == SUSTAIN || number == ALL_NOTES_OFF,
        _ => false,
    }
}

/// The block's events with the MIDI channel (0 to 15) of each: the one a
/// [`DeviceEvent::Channel`] right before it at the same frame gives, else 0. A `Channel`
/// applies to the one next event only, and only at its own frame: a second event of that frame
/// needs a `Channel` of its own, or it is on channel 0. The `Channel` events themselves are left
/// out. Never allocates.
pub(super) fn with_channels(events: &[(usize, DeviceEvent)]) -> impl Iterator<Item = (usize, DeviceEvent, u8)> + '_ {
    let mut channel: Option<(usize, u8)> = None;
    events.iter().filter_map(move |&(frame, event)| {
        if let DeviceEvent::Channel(c) = event {
            channel = Some((frame, c.min(15)));
            return None;
        }
        let own = channel.take().filter(|&(at, _)| at == frame).map_or(0, |(_, c)| c);
        Some((frame, event, own))
    })
}

/// The release of the notes a held stop dropped: an all-notes-off (and the pedal up) on every
/// channel, since a dropped note may have been on any of them (notes other tracks send keep
/// theirs). Within `out`'s capacity, channel 0 first. Never allocates.
pub(super) fn all_notes_off_everywhere(out: &mut Vec<Event>) {
    for channel in 0..16 {
        push_event(out, 0, DeviceEvent::AllNotesOff, channel);
    }
}

/// `event` at `frame` on MIDI `channel` (0 to 15) as the plug-in host takes it, into `out`
/// (within its capacity).
pub(super) fn push_event(out: &mut Vec<Event>, frame: u32, event: DeviceEvent, channel: u8) {
    let channel = channel.min(15);
    let mut push = |kind: EventKind| {
        if out.len() < out.capacity().min(MAX_EVENTS) {
            out.push(Event { frame, note: -1, kind });
        }
    };
    match event {
        // Only a direct caller reaches these; the live path goes through
        // [`push_event_with_ids`]. A slot that takes identified notes gets that path, and the
        // format adapters keep ordinary compatibility until #927.
        DeviceEvent::Instance { event: suhina_device_api::NoteInstanceEvent::On { key, velocity, .. }, .. }
            if key < 128 && velocity.is_finite() =>
        {
            push(EventKind::NoteOn { channel, key, velocity: velocity.clamp(0., 1.) });
        }
        DeviceEvent::Instance { event: suhina_device_api::NoteInstanceEvent::Off { key, velocity }, .. }
            if key < 128 && velocity.is_finite() =>
        {
            push(EventKind::NoteOff { channel, key, velocity: velocity.clamp(0., 1.) });
        }
        DeviceEvent::Instance { event: suhina_device_api::NoteInstanceEvent::Choke { key }, .. } if key < 128 => {
            push(EventKind::NoteOff { channel, key, velocity: 0. });
        }
        DeviceEvent::Instance { .. } => {}
        DeviceEvent::On { key, velocity } if key < 128 => {
            push(EventKind::NoteOn { channel, key, velocity: velocity.clamp(0.0, 1.0) });
        }
        DeviceEvent::Off { key, velocity } if key < 128 => {
            push(EventKind::NoteOff { channel, key, velocity: velocity.clamp(0.0, 1.0) });
        }
        DeviceEvent::Controller { number, value } if number < 128 => {
            push(EventKind::Controller { channel, number, value: value.clamp(0.0, 1.0) });
        }
        DeviceEvent::PitchBend(value) => push(EventKind::PitchBend { channel, value: value.clamp(-1.0, 1.0) }),
        DeviceEvent::Pressure(value) => push(EventKind::Pressure { channel, value: value.clamp(0.0, 1.0) }),
        DeviceEvent::AllNotesOff => {
            push(EventKind::Controller { channel, number: SUSTAIN, value: 0.0 });
            push(EventKind::Controller { channel, number: ALL_NOTES_OFF, value: 0.0 });
        }
        // A plug-in has no use for the scale the notes are in.
        // A channel is taken by the caller, with the event it comes before.
        DeviceEvent::On { .. }
        | DeviceEvent::Off { .. }
        | DeviceEvent::Controller { .. }
        | DeviceEvent::Scale(_)
        | DeviceEvent::Channel(_) => {}
    }
}

/// Most identified notes one hosted device keeps a host note id for at once.
const HOST_NOTES: usize = 256;

/// One identified occurrence, the host note id it was given, and whether its release has gone
/// by.
struct HostNote {
    instance: suhina_device_api::NoteInstanceId,
    host: i32,
    released: bool,
}

/// Host note ids for identified notes (ADR 0039): the engine's occurrence pair mapped to the
/// plug-in protocol's `i32` note field. Preallocated, so the audio thread never allocates.
struct NoteIds {
    slots: Vec<HostNote>,
    next: i32,
}

impl NoteIds {
    fn new() -> Self {
        Self { slots: Vec::with_capacity(HOST_NOTES), next: 1 }
    }

    fn clear(&mut self) {
        self.slots.clear();
        self.next = 1;
    }

    fn find(&self, id: suhina_device_api::NoteInstanceId) -> Option<i32> {
        self.slots.iter().find(|slot| slot.instance == id).map(|slot| slot.host)
    }

    /// Gives `id` a host note id, reusing a released slot; `None` when every slot holds a
    /// sounding note or a duplicate pair is already present.
    fn open(&mut self, id: suhina_device_api::NoteInstanceId) -> Option<i32> {
        if self.find(id).is_some() {
            return None;
        }
        let at = self.slots.iter().position(|slot| slot.released);
        let next = self.next;
        self.next = if next == i32::MAX { 1 } else { next + 1 };
        match at {
            Some(at) => {
                self.slots[at] = HostNote { instance: id, host: next, released: false };
            }
            None if self.slots.len() < HOST_NOTES => {
                self.slots.push(HostNote { instance: id, host: next, released: false });
            }
            None => return None,
        }
        Some(next)
    }

    fn release(&mut self, id: suhina_device_api::NoteInstanceId) {
        if let Some(slot) = self.slots.iter_mut().find(|slot| slot.instance == id) {
            slot.released = true;
        }
    }

    /// Lets every occurrence's slot be reused: an all-notes-off ended all of them.
    fn release_all(&mut self) {
        for slot in &mut self.slots {
            slot.released = true;
        }
    }
}

/// The event kind number of an expression dimension in the plug-in protocol.
fn expression_code(kind: suhina_device_api::NoteExpressionKind) -> u8 {
    match kind {
        suhina_device_api::NoteExpressionKind::Pitch => 0,
        suhina_device_api::NoteExpressionKind::Pressure => 1,
        suhina_device_api::NoteExpressionKind::Timbre => 2,
    }
}

/// [`push_event`] for a block that may carry identified notes: an identified note keeps its
/// host note id through its on, expressions and off, so the host can address one voice among
/// several on a key. An occurrence with no free id falls back to an ordinary note.
fn push_event_with_ids(out: &mut Vec<Event>, ids: &mut NoteIds, frame: u32, event: DeviceEvent, channel: u8) {
    let DeviceEvent::Instance { id, event } = event else {
        // An all-notes-off ends every identified note too: their host ids are free for the
        // notes that come after a stop.
        if matches!(&event, DeviceEvent::AllNotesOff) {
            ids.release_all();
        }
        push_event(out, frame, event, channel);
        return;
    };
    let mut push = |note: i32, kind: EventKind| -> bool {
        if out.len() < out.capacity().min(MAX_EVENTS) {
            out.push(Event { frame, note, kind });
            true
        } else {
            false
        }
    };
    match event {
        suhina_device_api::NoteInstanceEvent::On { key, velocity, expression } if key < 128 && velocity.is_finite() => {
            let Some(note) = ids.open(id) else {
                push(-1, EventKind::NoteOn { channel, key, velocity: velocity.clamp(0.0, 1.0) });
                return;
            };
            if !push(note, EventKind::NoteOn { channel, key, velocity: velocity.clamp(0.0, 1.0) }) {
                // The note never went out: let the next occurrence take the slot.
                ids.release(id);
                return;
            }
            for kind in [
                suhina_device_api::NoteExpressionKind::Pitch,
                suhina_device_api::NoteExpressionKind::Pressure,
                suhina_device_api::NoteExpressionKind::Timbre,
            ] {
                let value = expression.value(kind);
                let neutral =
                    matches!(kind, suhina_device_api::NoteExpressionKind::Timbre).then_some(0.5).unwrap_or(0.0);
                if value != neutral {
                    push(note, EventKind::Expression { kind: expression_code(kind), value: value as f32 });
                }
            }
        }
        suhina_device_api::NoteInstanceEvent::Off { key, velocity } if key < 128 && velocity.is_finite() => {
            let note = ids.find(id);
            // An occurrence that found no host id at its on went out as an ordinary note, so
            // its release goes out as one too.
            if push(note.unwrap_or(-1), EventKind::NoteOff { channel, key, velocity: velocity.clamp(0.0, 1.0) })
                && note.is_some()
            {
                ids.release(id);
            }
        }
        suhina_device_api::NoteInstanceEvent::Choke { key } if key < 128 => {
            let note = ids.find(id);
            // The host frees the voice on a zero-velocity release; a tail is not kept for a
            // choke (the host's release segment is short).
            if push(note.unwrap_or(-1), EventKind::NoteOff { channel, key, velocity: 0.0 }) && note.is_some() {
                ids.release(id);
            }
        }
        suhina_device_api::NoteInstanceEvent::Expression { kind, value } => {
            if let Some(note) = ids.find(id) {
                push(note, EventKind::Expression { kind: expression_code(kind), value: value as f32 });
            }
        }
        _ => {}
    }
}

impl Hosted {
    /// Copies the block and its events in, ready to send; `false` for a block too big.
    fn take(&mut self, buffer: &[f32], events: &[(usize, DeviceEvent)]) -> bool {
        if self.wide {
            // The sound in the first two channels, the key (or silence) in the next two.
            let keyed = std::mem::take(&mut self.keyed);
            let Some(input) = self.input.get_mut(..buffer.len() * 2) else { return false };
            for (frame, (to, [l, r])) in
                input.as_chunks_mut::<4>().0.iter_mut().zip(buffer.as_chunks::<2>().0).enumerate()
            {
                let key = self.key.get(frame * 2..frame * 2 + 2).filter(|_| frame * 2 + 1 < keyed);
                let (kl, kr) =
                    key.map_or((0.0, 0.0), |k| (k.first().copied().unwrap_or(0.0), k.get(1).copied().unwrap_or(0.0)));
                *to = [*l, *r, kl, kr];
            }
        } else {
            let Some(input) = self.input.get_mut(..buffer.len()) else { return false };
            input.copy_from_slice(buffer);
        }
        self.notes.clear();
        self.params.clear();
        // What earlier blocks could not send goes first.
        take_carried(&mut self.carried, &mut self.params, &mut self.notes, SONG_EVENTS);
        let holding_stop = self.gate.as_ref().is_some_and(|g| g.holds_transport());
        if !holding_stop {
            // Room is kept for the release of every channel after the held notes: a held note
            // that does not fit is dropped and that release lets go of it.
            let room = self.notes.capacity().min(MAX_EVENTS);
            for (event, channel) in self.stop_notes.drain(..) {
                if self.notes.len() + 2 + RELEASE_EVERYWHERE > room {
                    self.stop_notes_overflow = true;
                    continue;
                }
                if matches!(event, DeviceEvent::On { .. })
                    && let Some(gate) = &mut self.gate
                {
                    gate.live_note(0);
                }
                push_event_with_ids(&mut self.notes, &mut self.note_ids, 0, event, channel);
            }
            // Only once all of it fits: what earlier blocks carried may have filled this one, and
            // then the release goes with the next.
            if self.stop_notes_overflow && self.notes.len() + RELEASE_EVERYWHERE <= room {
                all_notes_off_everywhere(&mut self.notes);
                self.note_ids.release_all();
                self.stop_notes_overflow = false;
            }
        }
        for (frame, event, channel) in with_channels(events) {
            if holding_stop && (!self.stop_notes.is_empty() || matches!(event, DeviceEvent::On { .. })) {
                // Reserve room for a final release if hostile input exhausts the bound.
                if self.stop_notes.len() + 1 < self.stop_notes.capacity() {
                    self.stop_notes.push((event, channel));
                } else {
                    self.stop_notes_overflow = true;
                }
                continue;
            }
            if matches!(event, DeviceEvent::On { .. })
                && let Some(gate) = &mut self.gate
            {
                gate.live_note(frame);
            }
            push_event_with_ids(
                &mut self.notes,
                &mut self.note_ids,
                u32::try_from(frame).unwrap_or(u32::MAX),
                event,
                channel,
            );
        }
        // Where the song is, with every block: tempo-synced effects and instruments lock to it,
        // an ARA renderer plays by it.
        // During the short stop fade the instrument still renders a continuing transport.
        // In particular, Stop's jump back to the start marker must wait with the stop flag.
        let song = if self.gate.as_ref().is_some_and(|g| g.holds_transport()) { self.continuation } else { self.song };
        self.continuation = song;
        self.continuation.position = song.position.saturating_add((buffer.len() / 2) as u64);
        self.continuation.beat += (buffer.len() / 2) as f64 * song.tempo / (60.0 * f64::from(self.rate));
        let tempo = if song.tempo.is_finite() { song.tempo.clamp(1.0, 999.0) as f32 } else { 120.0 };
        self.params.push(Event::transport(
            song.playing || self.gate.as_ref().is_some_and(|g| g.holds_transport()),
            song.position,
        ));
        self.params.push(Event::tempo(tempo));
        self.params.push(Event::beat(song.beat));
        self.params.push(Event::bar(song.bar, song.bar_start, song.numerator, song.denominator));
        let (start, end) = song.cycle.unwrap_or((0.0, 0.0));
        self.params.push(Event::cycle(song.cycle.is_some(), start as f32, end as f32));
        let (start, end) = song.cycle_seconds.unwrap_or((0.0, 0.0));
        self.params.push(Event::cycle_seconds(start as f32, end as f32));
        let room = self.params.capacity().saturating_sub(self.params.len());
        let automated = self.automated.len().min(room);
        self.params.extend(self.automated.drain(..automated));
        self.automated.clear();
        self.events.clear();
        let (params_sent, notes_sent) = merge(&self.params, &self.notes, &mut self.events);
        // What did not fit in the block goes with the next: releases and the latest values, so
        // no note is left hanging under a full buffer.
        carry_releases(self.params.get(params_sent..).unwrap_or_default(), &mut self.carried);
        carry_releases(self.notes.get(notes_sent..).unwrap_or_default(), &mut self.carried);
        self.counts.blocks.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Takes in what a block's round trip gave: the output into `buffer` when it was answered.
    fn outcome(&mut self, outcome: suhina_plugins::Outcome, buffer: &mut [f32]) -> bool {
        match outcome {
            suhina_plugins::Outcome::Done => {
                if self.wide {
                    // The plug-in's sound is the first two channels; the others carry nothing.
                    let output = self.output.get(..buffer.len() * 2).unwrap_or_default();
                    for (to, [l, r, _, _]) in buffer.as_chunks_mut::<2>().0.iter_mut().zip(output.as_chunks::<4>().0) {
                        *to = [*l, *r];
                    }
                } else if let Some(output) = self.output.get(..buffer.len()) {
                    buffer.copy_from_slice(output);
                }
                if let Some(gate) = &mut self.gate {
                    gate.process(buffer);
                }
                true
            }
            // Sent, but late: the host still gets its events.
            suhina_plugins::Outcome::Missed => {
                self.counts.late.fetch_add(1, Ordering::Relaxed);
                false
            }
            // Not sent: its releases wait for the next block; new notes are dropped.
            suhina_plugins::Outcome::Busy => {
                self.counts.late.fetch_add(1, Ordering::Relaxed);
                carry_releases(&self.events, &mut self.carried);
                false
            }
        }
    }

    /// Waits for the block out, noting how long it took and whether any time was left.
    fn wait_for(&mut self, buffer: &mut [f32], timeout: Duration) -> bool {
        if timeout.is_zero() {
            self.counts.no_time.fetch_add(1, Ordering::Relaxed);
        }
        let started = self.sent_at.take().unwrap_or_else(std::time::Instant::now);
        let len = self.link_len(buffer);
        let outcome = match self.output.get_mut(..len) {
            Some(output) => self.audio.finish(output, timeout),
            None => suhina_plugins::Outcome::Busy,
        };
        let took = u32::try_from(started.elapsed().as_micros()).unwrap_or(u32::MAX);
        self.counts.longest_us.fetch_max(took, Ordering::Relaxed);
        match outcome {
            suhina_plugins::Outcome::Done => {
                if let Some(process_us) = self.audio.process_us() {
                    self.counts.processed(process_us);
                }
            }
            suhina_plugins::Outcome::Missed => self.late_time = true,
            suhina_plugins::Outcome::Busy => {}
        }
        self.outcome(outcome, buffer)
    }

    /// The processing time of its last block when that block was late and its answer has come
    /// since; called before a new block goes, which takes the old answer's place. Never
    /// allocates.
    fn late_answer(&mut self) {
        if self.late_time
            && let Some(process_us) = self.audio.process_us()
        {
            self.counts.processed(process_us);
            self.late_time = false;
        }
    }
}

impl PluginProcessor for Hosted {
    fn reset_audio(&mut self, timeout: Duration) -> Result<(), String> {
        self.audio.reset_audio(timeout).map_err(|e| e.to_string())?;
        self.events.clear();
        self.notes.clear();
        self.note_ids.clear();
        self.params.clear();
        // A parameter edit waiting for a busy host is still the user's edit.
        self.carried.retain(|event| matches!(event.kind, EventKind::Param { .. }));
        self.stop_notes.clear();
        self.stop_notes_overflow = false;
        self.sent_at = None;
        self.input.fill(0.0);
        self.output.fill(0.0);
        self.key.fill(0.0);
        self.keyed = 0;
        self.song.playing = false;
        self.continuation.playing = false;
        if let Some(gate) = &mut self.gate {
            gate.suspend();
        }
        Ok(())
    }
    fn smooth_transport_stop(&self) -> bool {
        self.gate.is_some()
    }
    fn reconfigure(&mut self, sample_rate: u32, timeout: Duration) -> Result<u32, String> {
        let latency = self.audio.reconfigure(f64::from(sample_rate), timeout).map_err(|e| e.to_string())?;
        self.events.clear();
        self.notes.clear();
        self.note_ids.clear();
        self.params.clear();
        self.carried.clear();
        self.stop_notes.clear();
        self.stop_notes_overflow = false;
        self.sent_at = None;
        self.late_time = false;
        self.rate = sample_rate.max(1);
        if self.gate.is_some() {
            self.gate = Some(super::transport_gate::TransportGate::new(sample_rate));
        }
        Ok(latency)
    }
    fn process(&mut self, buffer: &mut [f32], events: &[(usize, DeviceEvent)], timeout: Duration) -> bool {
        if self.send(buffer, events, timeout) != Sent::Out {
            return false;
        }
        self.wait_for(buffer, timeout)
    }

    /// Never [`Sent::Unsupported`]: a block that cannot go (the host still busy with an earlier
    /// block after `patience`) is refused, so the chain must not run it again (#188). It counts
    /// once as a late block here and in the engine; when it was the host that was busy, once as
    /// unanswered too (`PluginAudio::send`).
    fn send(&mut self, buffer: &[f32], events: &[(usize, DeviceEvent)], patience: Duration) -> Sent {
        self.send_joint(buffer, events, &[], patience)
    }

    fn wait(&mut self, buffer: &mut [f32], timeout: Duration) -> bool {
        self.wait_for(buffer, timeout)
    }

    /// The key (sidechain) for the next block: it rides in the link's third and fourth channels,
    /// which the host hands the plug-in's first auxiliary input. A narrow link has no room for it.
    fn set_key(&mut self, key: &[f32]) {
        let len = key.len().min(self.key.len());
        if let (Some(to), Some(from)) = (self.key.get_mut(..len), key.get(..len)) {
            to.copy_from_slice(from);
        }
        self.keyed = len;
    }

    fn poll(&mut self, until: std::time::Instant) -> bool {
        self.audio.poll(until)
    }

    fn ready(&mut self, until: std::time::Instant) -> bool {
        self.audio.ready(until)
    }

    fn watch(&self) -> Option<suhina_engine::Watch<'_>> {
        self.audio.watch()
    }

    fn watch_ready(&self) -> Option<suhina_engine::Watch<'_>> {
        self.audio.watch_ready()
    }

    /// Its host process and number there, unless releases from a block it could not take wait
    /// to be sent (they go on its own link first) or its link still has a block out.
    fn joint(&self) -> Option<Joint> {
        if !self.carried.is_empty() || self.gate.as_ref().is_some_and(|g| !g.unity()) {
            return None;
        }
        self.audio.seat().map(|seat| Joint { process: seat.process, member: seat.instance })
    }

    /// As [`Hosted::send`]; the followers run in the same host process (ADR 0006, decision 2).
    fn send_joint(
        &mut self,
        buffer: &[f32],
        events: &[(usize, DeviceEvent)],
        followers: &[u32],
        patience: Duration,
    ) -> Sent {
        self.late_answer();
        // A block longer than the link holds (none is, today) cannot be taken in at all.
        let len = self.link_len(buffer);
        let Some(input) = self.take(buffer, events).then(|| self.input.get(..len)).flatten() else {
            self.counts.late.fetch_add(1, Ordering::Relaxed);
            return Sent::Refused;
        };
        if self.audio.send_joint(input, &self.events, followers, len, patience) {
            self.sent_at = Some(std::time::Instant::now());
            // A late answer that came after the look above is gone with the new block.
            self.late_time = false;
            return Sent::Out;
        }
        // The host is still busy with an earlier block: this one is lost to it, as a miss; its
        // note releases go with the next block.
        self.counts.late.fetch_add(1, Ordering::Relaxed);
        carry_releases(&self.events, &mut self.carried);
        Sent::Refused
    }

    /// Counts a block it followed in like one of its own: given, late unless answered, and
    /// a refused one's releases kept for its next block.
    fn followed(&mut self, events: &[(usize, DeviceEvent)], how: Followed) {
        self.counts.blocks.fetch_add(1, Ordering::Relaxed);
        let outcome = match how {
            Followed::Answered => suhina_plugins::Outcome::Done,
            Followed::Late => suhina_plugins::Outcome::Missed,
            Followed::Refused => suhina_plugins::Outcome::Busy,
        };
        self.audio.followed(outcome);
        if how == Followed::Answered {
            return;
        }
        self.counts.late.fetch_add(1, Ordering::Relaxed);
        if how == Followed::Refused {
            self.events.clear();
            for (frame, event, channel) in with_channels(events) {
                push_event_with_ids(
                    &mut self.events,
                    &mut self.note_ids,
                    u32::try_from(frame).unwrap_or(u32::MAX),
                    event,
                    channel,
                );
            }
            carry_releases(&self.events, &mut self.carried);
        }
    }

    fn follower_process_us(&self, index: usize) -> Option<u32> {
        self.audio.follower_process_us(index)
    }

    fn followed_process_us(&mut self, process_us: u32) {
        self.counts.processed(process_us);
    }

    fn transport(&mut self, song: &suhina_engine::SongPosition) {
        if let Some(gate) = &mut self.gate {
            gate.transport(song.playing);
        }
        self.song = *song;
    }

    fn automate(&mut self, params: &[ParamEvent]) {
        self.automated.clear();
        if !self.parameter_identity_matches {
            return;
        }
        let room = self.automated.capacity();
        for param in params.iter().filter(|p| !self.unmatched.contains(&p.id)).take(room) {
            let frame = u32::try_from(param.frame).unwrap_or(u32::MAX);
            // Kept finite: the host hands no plug-in a value that is not a number.
            let value = if param.value.is_finite() {
                param.value.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32
            } else {
                0.0
            };
            self.automated.push(Event::param(frame, param.id, value));
        }
    }
}

#[cfg(test)]
mod overflow_tests {
    use super::*;

    #[test]
    fn identified_notes_keep_their_host_id_and_carry_expression() {
        let id = suhina_device_api::NoteInstanceId::from_parts(1, 1).unwrap();
        let second = suhina_device_api::NoteInstanceId::from_parts(1, 2).unwrap();
        let expression = suhina_device_api::NoteExpressionState::new(12.0, 0.5, 0.25).unwrap();
        let neutral = suhina_device_api::NoteExpressionState::NEUTRAL;
        let on = |key| suhina_device_api::NoteInstanceEvent::On { key, velocity: 1.0, expression };
        let mut ids = NoteIds::new();
        let mut out = Vec::with_capacity(8);
        push_event_with_ids(&mut out, &mut ids, 0, DeviceEvent::Instance { id, event: on(60) }, 2);
        let note = out.first().expect("the note").note;
        assert!(note > 0, "an identified note has a host id");
        assert!(matches!(out[0].kind, EventKind::NoteOn { channel: 2, key: 60, .. }));
        for (kind, value) in [(0, 12.0), (1, 0.5), (2, 0.25)] {
            assert!(
                out.iter().any(|event| matches!(
                    event.kind,
                    EventKind::Expression { kind: at, value: got }
                        if at == kind && (got - value).abs() < 1e-6
                )),
                "{kind:?} at its note-on: {out:?}"
            );
        }

        // A second note on the same key is its own occurrence and has its own host id.
        let mut second_out = Vec::with_capacity(8);
        push_event_with_ids(
            &mut second_out,
            &mut ids,
            1,
            DeviceEvent::Instance {
                id: second,
                event: suhina_device_api::NoteInstanceEvent::On { key: 60, velocity: 1.0, expression: neutral },
            },
            2,
        );
        let second_note = second_out.first().expect("the second note").note;
        assert!(second_note > 0 && second_note != note, "{note} and {second_note}");
        assert_eq!(second_out.len(), 1, "neutral expression adds no event");

        // Expression after the note-on goes to the occurrence it names, not the key.
        let mut update = Vec::with_capacity(1);
        push_event_with_ids(
            &mut update,
            &mut ids,
            2,
            DeviceEvent::Instance {
                id,
                event: suhina_device_api::NoteInstanceEvent::Expression {
                    kind: suhina_device_api::NoteExpressionKind::Pressure,
                    value: 0.75,
                },
            },
            2,
        );
        assert_eq!(update.first().map(|event| event.note), Some(note));
        assert!(matches!(update[0].kind, EventKind::Expression { kind: 1, value } if (value - 0.75).abs() < 1e-6));

        let mut off = Vec::with_capacity(1);
        push_event_with_ids(
            &mut off,
            &mut ids,
            3,
            DeviceEvent::Instance { id, event: suhina_device_api::NoteInstanceEvent::Off { key: 60, velocity: 0.5 } },
            2,
        );
        assert_eq!(off.first().map(|event| event.note), Some(note));
        assert!(matches!(off[0].kind, EventKind::NoteOff { channel: 2, key: 60, .. }));
        // The second occurrence still has its id after the first one's release.
        let mut still = Vec::with_capacity(1);
        push_event_with_ids(
            &mut still,
            &mut ids,
            4,
            DeviceEvent::Instance {
                id: second,
                event: suhina_device_api::NoteInstanceEvent::Expression {
                    kind: suhina_device_api::NoteExpressionKind::Timbre,
                    value: 0.75,
                },
            },
            2,
        );
        assert_eq!(still.first().map(|event| event.note), Some(second_note));
    }

    #[test]
    fn an_all_notes_off_releases_identified_slots() {
        let audio = suhina_plugins::PluginAudio::unhosted(2, MAX_BLOCK_FRAMES as u32).unwrap();
        let mut hosted = Hosted::new(audio);
        let id = suhina_device_api::NoteInstanceId::from_parts(1, 1).unwrap();
        assert!(hosted.note_ids.open(id).is_some());
        hosted.stop_notes_overflow = true;
        let buffer = [0.0; 64];
        assert!(hosted.take(&buffer, &[]));
        assert!(hosted.note_ids.slots.iter().all(|slot| slot.released), "all notes off frees every slot");
    }

    #[test]
    fn an_ordinary_all_notes_off_releases_every_identified_slot() {
        let mut out = Vec::with_capacity(8);
        let mut ids = NoteIds::new();
        for serial in 1..=4 {
            let id = suhina_device_api::NoteInstanceId::from_parts(2, serial).unwrap();
            assert!(ids.open(id).is_some());
        }
        push_event_with_ids(&mut out, &mut ids, 0, DeviceEvent::AllNotesOff, 0);
        assert!(ids.slots.iter().all(|slot| slot.released), "a stop frees the notes it ended");
        // A new occurrence can take a released slot and keep its own host id.
        let next = suhina_device_api::NoteInstanceId::from_parts(2, 9).unwrap();
        assert!(ids.open(next).is_some());
    }

    #[test]
    fn a_dropped_stop_releases_every_channel() {
        let mut out = Vec::with_capacity(MAX_EVENTS);
        all_notes_off_everywhere(&mut out);
        let channels: Vec<u8> = out
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Controller { channel, number: ALL_NOTES_OFF, .. } => Some(channel),
                _ => None,
            })
            .collect();
        assert_eq!(channels, (0..16).collect::<Vec<u8>>());
    }

    #[test]
    fn a_dropped_stop_releases_every_channel_when_the_block_is_full() {
        let audio = suhina_plugins::PluginAudio::unhosted(2, MAX_BLOCK_FRAMES as u32).unwrap();
        let mut hosted = Hosted::new(audio);
        // Earlier blocks that were not sent carried a full block of releases, and the held
        // stop dropped notes: the release of every channel must still reach the plug-in.
        let carried: Vec<(u8, u8)> = (0..MAX_EVENTS).map(|i| ((i / 128) as u8, (i % 128) as u8)).collect();
        for &(channel, key) in &carried {
            hosted.carried.push(Event { frame: 0, note: -1, kind: EventKind::NoteOff { channel, key, velocity: 0.0 } });
        }
        hosted.stop_notes.push((DeviceEvent::Off { key: 60, velocity: 0.0 }, 3));
        hosted.stop_notes_overflow = true;
        let buffer = [0.0; 64];
        let (mut offs, mut everywhere) = (Vec::new(), Vec::new());
        for _ in 0..4 {
            assert!(hosted.take(&buffer, &[]));
            for event in &hosted.events {
                match event.kind {
                    EventKind::NoteOff { channel, key, .. } => offs.push((channel, key)),
                    EventKind::Controller { channel, number: ALL_NOTES_OFF, .. } => everywhere.push(channel),
                    _ => {}
                }
            }
        }
        offs.sort_unstable();
        assert_eq!(offs, carried, "every carried release reaches the plug-in once");
        assert_eq!(everywhere, (0..16).collect::<Vec<u8>>());
    }
}
