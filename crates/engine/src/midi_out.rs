// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A track's MIDI output (`docs/spec/midi-output.md`): the notes it plays after its MIDI
//! effects — its clips' and the ones played through it — also go to a MIDI output port or to
//! another track's input.
//!
//! The chain of such a track holds a [`MidiTap`] at the end of its MIDI effects: a MIDI effect
//! that passes the events on unchanged and keeps a copy, as MIDI bytes with their frame in the
//! block, in a [`TapBuffer`] of atomics the renderer reads once the chain has run. A track with
//! no instrument gets a [`SilentInstrument`] after the tap, so its chain takes notes at all (and
//! sounds nothing, whatever *Tone without instrument* says).
//!
//! The renderer then hands each port's messages to the [`MidiOutReceiver`] with the time they
//! are to be sent, on the live clock ([`crate::live_now`]): when the block's frame is heard,
//! the output's latency after it was rendered. A track's notes for another track are played
//! on that track in the same block, at the same frame, as if played on its input (its channel
//! filter applies): the sending chain is one more feeder of the destination's chain, which
//! starts once the sender is done ([`crate::sends`]), so a render is the same in every block
//! size. They reach its instrument on the channel they were sent on ([`NoteEvent::Channel`]),
//! and are held apart from the track's own notes, per sender, channel and key, so one sender
//! never ends another's note. A muted track sends no new notes; its note-offs still go.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use suhina_device_api::{Device, DeviceError, DeviceInfo, NoteEvent, NoteInstanceEvent, ProcessContext, Role};
use suhina_model::{MidiTarget, Project, TrackId};

/// Messages one tap holds for one block; past that, the rest of the block's are dropped,
/// note-offs too, so the bound is far above what a block plays.
pub(crate) const TAP_CAPACITY: usize = 1024;
/// Messages waiting for the MIDI output thread; past that, the newest are dropped.
pub const MIDI_OUT_QUEUE: usize = 8192;

pub(crate) static TAP_INFO: DeviceInfo = DeviceInfo::new("midi-out-tap", "MIDI output", Role::MidiEffect, &[]);
pub(crate) static SILENT_INFO: DeviceInfo = DeviceInfo::new("midi-out-silent", "MIDI output", Role::Instrument, &[]);

/// A MIDI message for an output port, with when to send it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MidiOutMessage {
    /// The port, by [`crate::port_id`] of its name.
    pub port: u64,
    /// When to send it, on the live clock ([`crate::live_now`]); 0 for at once.
    pub time: u64,
    pub bytes: [u8; 3],
    /// How many of `bytes` the message takes, 2 or 3.
    pub len: u8,
}

impl MidiOutMessage {
    /// The message's bytes.
    pub fn data(&self) -> &[u8] {
        self.bytes.get(..usize::from(self.len)).unwrap_or(&self.bytes)
    }
}

/// The reading end of the renderer's MIDI output queue, for the thread that writes to the
/// ports. Messages come in the order the renderer made them, each block's in time order per
/// track.
pub struct MidiOutReceiver {
    consumer: rtrb::Consumer<MidiOutMessage>,
}

impl MidiOutReceiver {
    /// The next message, if one is waiting.
    pub fn pop(&mut self) -> Option<MidiOutMessage> {
        self.consumer.pop().ok()
    }

    /// Whether the renderer that fed it is gone.
    pub fn is_abandoned(&self) -> bool {
        self.consumer.is_abandoned()
    }
}

/// The new MIDI output queue: the renderer's end and the reader's.
pub(crate) fn queue() -> (rtrb::Producer<MidiOutMessage>, MidiOutReceiver) {
    let (producer, consumer) = rtrb::RingBuffer::new(MIDI_OUT_QUEUE);
    (producer, MidiOutReceiver { consumer })
}

/// The MIDI bytes of `event` on `channel` (0 to 15), or `None` for an event MIDI 1.0 has no
/// message for (a scale, an expression of one note).
pub fn encode(event: NoteEvent, channel: u8) -> Option<([u8; 3], u8)> {
    let ch = channel & 0x0F;
    let unit = |v: f32| if v.is_finite() { (v.clamp(0.0, 1.0) * 127.0).round() as u8 } else { 0 };
    let key_ok = |key: u8| key <= 127;
    match event {
        NoteEvent::On { key, velocity }
        | NoteEvent::Instance { event: NoteInstanceEvent::On { key, velocity, .. }, .. }
            if key_ok(key) =>
        {
            // Only 0.0 (or less, or not a number) counts as a release (`NoteEvent::On`): a soft
            // note stays a note at the lowest velocity MIDI has.
            if velocity.is_finite() && velocity > 0.0 {
                Some(([0x90 | ch, key, unit(velocity).max(1)], 3))
            } else {
                Some(([0x80 | ch, key, 64], 3))
            }
        }
        NoteEvent::Off { key, velocity }
        | NoteEvent::Instance { event: NoteInstanceEvent::Off { key, velocity }, .. }
            if key_ok(key) =>
        {
            Some(([0x80 | ch, key, unit(velocity)], 3))
        }
        NoteEvent::Instance { event: NoteInstanceEvent::Choke { key }, .. } if key_ok(key) => {
            Some(([0x80 | ch, key, 0], 3))
        }
        NoteEvent::Controller { number, value } if number <= 127 => Some(([0xB0 | ch, number, unit(value)], 3)),
        NoteEvent::PitchBend(value) if value.is_finite() => {
            let bend = ((f64::from(value.clamp(-1.0, 1.0)) + 1.0) * 8192.0).round().clamp(0.0, 16383.0) as u16;
            Some(([0xE0 | ch, (bend & 0x7F) as u8, (bend >> 7) as u8], 3))
        }
        NoteEvent::Pressure(value) => Some(([0xD0 | ch, unit(value), 0], 2)),
        NoteEvent::AllNotesOff => Some(([0xB0 | ch, 123, 0], 3)),
        _ => None,
    }
}

/// One block's messages of one tap, as frame-and-bytes packed in atomics: written by the tap on
/// whichever thread runs its chain, read by the renderer once the chain is done, never both at
/// once. Never allocates after it is made.
pub(crate) struct TapBuffer {
    /// Each: the frame in the block in the high 32 bits, then the length and up to three bytes.
    slots: Box<[AtomicU64]>,
    len: AtomicUsize,
    /// Frames the tap has been run over since the renderer last read it: where its next span
    /// starts in the block.
    elapsed: AtomicUsize,
}

impl TapBuffer {
    pub(crate) fn new() -> Self {
        Self {
            slots: (0..TAP_CAPACITY).map(|_| AtomicU64::new(0)).collect(),
            len: AtomicUsize::new(0),
            elapsed: AtomicUsize::new(0),
        }
    }

    fn push(&self, frame: usize, bytes: [u8; 3], len: u8) {
        let at = self.len.load(Ordering::Relaxed);
        let Some(slot) = self.slots.get(at) else { return };
        let frame = u64::try_from(frame).unwrap_or(u64::from(u32::MAX)).min(u64::from(u32::MAX));
        let packed = (frame << 32)
            | (u64::from(len) << 24)
            | (u64::from(bytes[0]) << 16)
            | (u64::from(bytes[1]) << 8)
            | u64::from(bytes[2]);
        slot.store(packed, Ordering::Relaxed);
        self.len.store(at + 1, Ordering::Release);
    }

    /// Hands each message of the block to `each` (its frame, bytes and length) in order, and
    /// empties the buffer for the next block.
    pub(crate) fn drain(&self, mut each: impl FnMut(usize, [u8; 3], u8)) {
        let len = self.len.load(Ordering::Acquire).min(self.slots.len());
        for slot in self.slots.iter().take(len) {
            let packed = slot.load(Ordering::Relaxed);
            let frame = usize::try_from(packed >> 32).unwrap_or(usize::MAX);
            let len = ((packed >> 24) & 0xFF) as u8;
            each(frame, [(packed >> 16) as u8, (packed >> 8) as u8, packed as u8], len);
        }
        self.len.store(0, Ordering::Release);
        self.elapsed.store(0, Ordering::Relaxed);
    }

    /// Hands each message of the block so far to `each`, as [`TapBuffer::drain`] does, and
    /// keeps them: every chain the tap's track plays reads them before the block's end empties
    /// the buffer.
    pub(crate) fn each(&self, mut each: impl FnMut(usize, [u8; 3], u8)) {
        let len = self.len.load(Ordering::Acquire).min(self.slots.len());
        for slot in self.slots.iter().take(len) {
            let packed = slot.load(Ordering::Relaxed);
            let frame = usize::try_from(packed >> 32).unwrap_or(usize::MAX);
            let len = ((packed >> 24) & 0xFF) as u8;
            each(frame, [(packed >> 16) as u8, (packed >> 8) as u8, packed as u8], len);
        }
    }
}

/// Where a chain's tap sends: a port by id, or a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutTarget {
    Port(u64),
    Track(TrackId),
}

/// A chain's MIDI output: its tap's buffer, where it goes, and on which channel (0 to 15, or
/// `None` for every channel, which a port takes as channel 1).
pub(crate) struct ChainMidiOut {
    pub(crate) tap: Arc<TapBuffer>,
    pub(crate) to: OutTarget,
    pub(crate) channel: Option<u8>,
    /// The track is muted: it sends no note-ons, and the note-offs of the notes it holds still go.
    pub(crate) muted: bool,
    /// For a port: the keys it holds there, a bit per channel, so a route that changes ends each.
    pub(crate) held: [u16; 128],
    /// For a port: the time of the last message it was sent, so what ends its notes goes after it.
    pub(crate) last_time: u64,
}

impl ChainMidiOut {
    /// The output to `to` on `channel`, muted or not, holding nothing yet.
    pub(crate) fn new(tap: Arc<TapBuffer>, to: OutTarget, channel: Option<u8>, muted: bool) -> Self {
        Self { tap, to, channel, muted, held: [0; 128], last_time: 0 }
    }

    /// Whether the message `bytes` goes out: everything but a note-on while the track is muted.
    pub(crate) fn passes(&self, bytes: [u8; 3]) -> bool {
        !(self.muted && bytes[0] & 0xF0 == 0x90 && bytes[2] > 0)
    }

    /// Whether `bytes` is a note-off (or a note-on of velocity 0) for a key the port holds on
    /// its channel, or no note-off at all.
    pub(crate) fn holds(&self, bytes: [u8; 3]) -> bool {
        let off = bytes[0] & 0xF0 == 0x80 || (bytes[0] & 0xF0 == 0x90 && bytes[2] == 0);
        !off || self.held.get(usize::from(bytes[1] & 0x7F)).is_some_and(|h| h & (1 << (bytes[0] & 0x0F)) != 0)
    }

    /// Notes a message for a port held or let go of on it, and when it goes.
    pub(crate) fn sent(&mut self, bytes: [u8; 3], time: u64) {
        self.last_time = self.last_time.max(time);
        let bit = 1u16 << (bytes[0] & 0x0F);
        let Some(held) = self.held.get_mut(usize::from(bytes[1] & 0x7F)) else { return };
        match bytes[0] & 0xF0 {
            0x90 if bytes[2] > 0 => *held |= bit,
            0x90 | 0x80 => *held &= !bit,
            0xB0 if bytes[1] == 123 => {
                for key in &mut self.held {
                    *key &= !bit;
                }
            }
            _ => {}
        }
    }

    /// The channels the output can send on: its own, or all 16 with *All channels* (notes
    /// routed in keep their channels).
    pub(crate) fn channels(&self) -> std::ops::Range<u8> {
        match self.channel {
            Some(channel) => channel..channel + 1,
            None => 0..16,
        }
    }
}

/// Where `track`'s MIDI output goes in `project`, or `None`: no output, a track that is missing,
/// itself, or would send its notes back round to it.
pub(crate) fn target_of(project: &Project, track: TrackId) -> Option<(OutTarget, Option<u8>)> {
    let output = &project.track(track)?.midi_output;
    let channel = output.channel.and_then(|c| c.checked_sub(1)).map(|c| c.min(15));
    match &output.target {
        MidiTarget::Nothing => None,
        MidiTarget::Port(name) if !name.trim().is_empty() => Some((OutTarget::Port(crate::port_id(name)), channel)),
        MidiTarget::Port(_) => None,
        MidiTarget::Track(to) if project.track(*to).is_some() && !project.midi_route_cycles(track, *to) => {
            Some((OutTarget::Track(*to), channel))
        }
        MidiTarget::Track(_) => None,
    }
}

/// Whether `id` is a tap's identity ([`tap_identity`]).
pub(crate) fn is_tap_identity(id: &str) -> bool {
    id.strip_prefix(TAP_INFO.id.as_ref()).is_some_and(|rest| rest.starts_with(':'))
}

/// A unique identity for each tap made, so a graph swap never hands a new chain the tap (and
/// buffer) of an old one: the chain reads the buffer it was built with.
pub(crate) fn tap_identity() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!("{}:{}", TAP_INFO.id, NEXT.fetch_add(1, Ordering::Relaxed))
}

/// The MIDI effect that copies the events passing it into a [`TapBuffer`], as MIDI on
/// `channel`, and hands them on unchanged. With `None` (*All channels*) each event keeps its
/// own channel: the one a [`NoteEvent::Channel`] right before it gives, else channel 0.
pub(crate) struct MidiTap {
    buffer: Arc<TapBuffer>,
    channel: Option<u8>,
}

impl MidiTap {
    pub(crate) fn new(buffer: Arc<TapBuffer>, channel: Option<u8>) -> Self {
        Self { buffer, channel: channel.map(|c| c.min(15)) }
    }
}

impl Device for MidiTap {
    fn info(&self) -> &DeviceInfo {
        &TAP_INFO
    }

    /// It passes every event on as it came, so identified notes keep their identity (and
    /// per-note expression) on the way to the instrument after it.
    fn preserves_note_instances(&self) -> bool {
        true
    }

    fn prepare(&mut self, _: f64) -> Result<(), DeviceError> {
        Ok(())
    }

    fn reset(&mut self) {}

    fn set_param(&mut self, _: usize, _: f64) {}

    fn param(&self, _: usize) -> Option<f64> {
        None
    }

    /// Never asked: a MIDI effect has no sound.
    fn process(&mut self, _: &ProcessContext, _: &mut [f32]) {}

    fn process_events(
        &mut self,
        _: &ProcessContext,
        frames: usize,
        input: &[(usize, NoteEvent)],
        output: &mut [(usize, NoteEvent)],
    ) -> usize {
        let start = self.buffer.elapsed.fetch_add(frames, Ordering::Relaxed);
        let mut own: Option<(usize, u8)> = None;
        for &(at, event) in input {
            if let NoteEvent::Channel(channel) = event {
                own = Some((at, channel));
                continue;
            }
            let own = own.take().filter(|&(frame, _)| frame == at).map_or(0, |(_, c)| c);
            if let Some((bytes, len)) = encode(event, self.channel.unwrap_or(own)) {
                self.buffer.push(start + at, bytes, len);
            }
        }
        let written = input.len().min(output.len());
        if let (Some(to), Some(from)) = (output.get_mut(..written), input.get(..written)) {
            to.copy_from_slice(from);
        }
        written
    }
}

/// The instrument of a track that has none but sends its notes out: it takes the notes and
/// sounds nothing.
pub(crate) struct SilentInstrument;

impl Device for SilentInstrument {
    fn info(&self) -> &DeviceInfo {
        &SILENT_INFO
    }

    fn prepare(&mut self, _: f64) -> Result<(), DeviceError> {
        Ok(())
    }

    fn reset(&mut self) {}

    fn set_param(&mut self, _: usize, _: f64) {}

    fn param(&self, _: usize) -> Option<f64> {
        None
    }

    /// Adds nothing: what else reaches the track (an audio input it monitors) goes on.
    fn process(&mut self, _: &ProcessContext, _: &mut [f32]) {}
}

/// Whether a track whose input listens to `filter` (0 to 15, `None` for every channel) takes a
/// note sent on `sent` (`None`: every channel).
pub(crate) fn channel_takes(filter: Option<u8>, sent: Option<u8>) -> bool {
    match (filter, sent) {
        (None, _) | (_, None) => true,
        (Some(f), Some(s)) => f == s,
    }
}

/// The event a routed message plays on its destination track.
pub(crate) fn decode(bytes: [u8; 3]) -> Option<NoteEvent> {
    let unit = |v: u8| f32::from(v.min(127)) / 127.0;
    match bytes[0] & 0xF0 {
        0x90 if bytes[2] > 0 => Some(NoteEvent::On { key: bytes[1] & 0x7F, velocity: unit(bytes[2]) }),
        0x90 | 0x80 => Some(NoteEvent::Off { key: bytes[1] & 0x7F, velocity: unit(bytes[2]) }),
        0xB0 if bytes[1] == 123 => Some(NoteEvent::AllNotesOff),
        0xB0 => Some(NoteEvent::Controller { number: bytes[1] & 0x7F, value: unit(bytes[2]) }),
        0xE0 => {
            let bend = (u16::from(bytes[2] & 0x7F) << 7) | u16::from(bytes[1] & 0x7F);
            Some(NoteEvent::PitchBend(((f32::from(bend) / 8192.0) - 1.0).clamp(-1.0, 1.0)))
        }
        0xD0 => Some(NoteEvent::Pressure(unit(bytes[1]))),
        _ => None,
    }
}
