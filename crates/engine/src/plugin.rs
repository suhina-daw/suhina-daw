// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Plug-in devices in a track's chain (ADR 0006).
//!
//! The engine never loads a plug-in and does not know how one is hosted: a plug-in device's slot
//! in a [`Chain`](crate::chain::Chain) holds a [`PluginProcessor`], the audio half of a plug-in
//! running in a host process of its own, which the session starts off the audio thread and
//! hands over. A slot runs one round trip per block with the block's notes at their frames, and
//! waits only until the block's deadline: a plug-in that misses it, or whose host has crashed,
//! leaves the chain's sound as it was (an effect) or silent (an instrument) for that block.
//!
//! Consecutive plug-ins of a chain that run in the same host process share one round trip a
//! block (ADR 0006, decision 2): the first takes the block with the others named after it
//! ([`PluginProcessor::send_joint`]), its host runs them all in turn, and the others are told how
//! it went ([`PluginProcessor::followed`]). The sound is the same as one round trip each.
//!
//! Plug-in devices are told apart by a [`plugin_key`], so a processor finds its slot again in
//! every graph built after an edit, and one that arrives while no graph has its slot waits for
//! one.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use suhina_device_api::{NoteEvent, NoteInstanceEvent, NoteInstanceId};
use suhina_model::{ChannelId, DeviceId, DeviceKind, Project, TrackId, walk_devices};

use crate::plugin_params::{ParamEvent, SlotParams};

/// How long a slot waits for a block when rendering offline, where there is no deadline: long
/// enough for any plug-in that still works.
pub const OFFLINE_TIMEOUT: Duration = Duration::from_secs(10);
/// Share of a block's playing time the plug-ins of a block may take together before the engine
/// stops waiting for them; the rest is for the engine itself and the audio device.
pub(crate) const DEADLINE_SHARE: f64 = 0.6;

/// What became of a block handed to a plug-in with [`PluginProcessor::send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// It is with the plug-in; [`PluginProcessor::wait`] takes the answer.
    Out,
    /// The plug-in could not take it (still busy with an earlier block, past the patience it
    /// was given): this round trip is a miss and the block is lost to the plug-in, so an effect
    /// passes the sound through and an instrument is silent for it.
    Refused,
    /// The processor does not split a block into sending and waiting; `process` runs it.
    Unsupported,
}

/// Where a plug-in runs, for running several in one round trip: plug-ins with the same
/// `process` live in one host process, where `member` is this one's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Joint {
    pub process: u64,
    pub member: u32,
}

/// Most plug-ins one joint round trip runs after the first.
pub const MAX_JOINED: usize = 15;

/// How a joint block went, for a plug-in that followed the first in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Followed {
    /// Answered in time: the chain's sound holds its output.
    Answered,
    /// Sent, but not answered in time.
    Late,
    /// Not sent: the first plug-in's host was still busy with an earlier block.
    Refused,
}

/// Where the song is as a block starts, as plug-ins are told it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SongPosition {
    /// The transport runs.
    pub playing: bool,
    /// The arrangement position of the block's first frame, in frames.
    pub position: u64,
    /// The tempo, in beats per minute.
    pub tempo: f64,
    /// The position in beats (quarter notes), through the tempo map.
    pub beat: f64,
    /// The bar it is in: its number from 0, the beat it starts at, its time signature.
    pub bar: u32,
    pub bar_start: f64,
    pub numerator: u8,
    pub denominator: u8,
    /// The arrangement loop, in beats, while it is on.
    pub cycle: Option<(f64, f64)>,
    /// The same loop in seconds through the tempo map.
    pub cycle_seconds: Option<(f64, f64)>,
}

impl SongPosition {
    /// The song `frames` frames earlier at `sample_rate`: what a plug-in hears that late is from
    /// there. The tempo of the block stands for the stretch between; the bar steps back with
    /// the beat. Unchanged while the transport is stopped.
    pub fn earlier(&self, frames: u32, sample_rate: f64) -> Self {
        if !self.playing || frames == 0 || sample_rate <= 0.0 || self.tempo <= 0.0 {
            return *self;
        }
        let mut song = *self;
        song.position = song.position.saturating_sub(u64::from(frames));
        song.beat -= f64::from(frames) * song.tempo / (60.0 * sample_rate);
        let bar_beats = f64::from(song.numerator.max(1)) * 4.0 / f64::from(song.denominator.max(1));
        while song.beat < song.bar_start && song.bar > 0 {
            song.bar -= 1;
            song.bar_start -= bar_beats;
        }
        song
    }

    /// The song `frames` frames later, at this block's tempo and time signature: within the
    /// block this position starts. A loop that ends within it starts again from its start.
    fn later(&self, frames: u64, sample_rate: f64) -> Self {
        if !self.playing || frames == 0 || sample_rate <= 0.0 || self.tempo <= 0.0 {
            return *self;
        }
        let mut song = *self;
        song.position = song.position.saturating_add(frames);
        song.beat += frames as f64 * song.tempo / (60.0 * sample_rate);
        if let (Some((start, end)), Some((start_s, end_s))) = (song.cycle, song.cycle_seconds)
            && end > start
            && self.beat < end
            && song.beat >= end
        {
            song.beat = start + (song.beat - end);
            let frame_of = |seconds: f64| (seconds.max(0.0) * sample_rate).round() as u64;
            song.position = frame_of(start_s).saturating_add(song.position.saturating_sub(frame_of(end_s)));
        }
        let bar_beats = f64::from(song.numerator.max(1)) * 4.0 / f64::from(song.denominator.max(1));
        while song.beat >= song.bar_start + bar_beats {
            song.bar = song.bar.saturating_add(1);
            song.bar_start += bar_beats;
        }
        while song.beat < song.bar_start && song.bar > 0 {
            song.bar -= 1;
            song.bar_start -= bar_beats;
        }
        song
    }
}

/// The song as each recent block started, in the order the blocks played, so a plug-in that
/// hears its sound late is told the song of what it hears as the transport moved then: across a
/// loop's wrap, a jump, a tempo or a time signature change, where the current song stepped back
/// at the current tempo would be wrong. Allocated once; recording and reading never allocate.
pub(crate) struct SongHistory {
    /// `(frames played before the block, the song as it started)`, a ring.
    blocks: Box<[(u64, SongPosition)]>,
    /// Where the next block goes.
    next: usize,
    /// How many blocks it holds.
    len: usize,
    /// Frames played so far, the transport stopped or not.
    played: u64,
    sample_rate: f64,
}

impl SongHistory {
    /// Discards transport from before a project was suspended, keeping its storage.
    pub(crate) fn clear(&mut self) {
        self.next = 0;
        self.len = 0;
        self.played = 0;
    }

    /// An empty history covering the entire compensation horizon, even when every block is
    /// one frame. The extra record is the current block. The graph validates the rate before
    /// construction; cap it here too so this allocation can never follow an unbounded input.
    /// Allocates off the audio thread, once per renderer, not once per graph swap.
    pub(crate) fn new(sample_rate: u32) -> Self {
        let capacity = sample_rate.min(crate::MAX_SAMPLE_RATE) * crate::MAX_LATENCY_SECONDS + 1;
        Self {
            blocks: vec![(0, SongPosition::default()); capacity as usize].into_boxed_slice(),
            next: 0,
            len: 0,
            played: 0,
            sample_rate: f64::from(sample_rate),
        }
    }

    /// Records the song as a block of `frames` frames starts: it is the current block until the
    /// next is recorded. Never allocates.
    pub(crate) fn record(&mut self, song: SongPosition, frames: usize) {
        // No audio elapsed: an empty callback cannot displace a frame of useful history.
        if frames == 0 {
            return;
        }
        let size = self.blocks.len();
        if let Some(slot) = self.blocks.get_mut(self.next) {
            *slot = (self.played, song);
        }
        self.next = (self.next + 1) % size.max(1);
        self.len = (self.len + 1).min(size);
        self.played = self.played.saturating_add(frames as u64);
    }

    /// The `i`th block kept, oldest first.
    fn block(&self, i: usize) -> Option<&(u64, SongPosition)> {
        let size = self.blocks.len().max(1);
        self.blocks.get((self.next + size - self.len + i) % size)
    }

    /// The arrangement spans represented by a device's input audio in this block. History is
    /// addressed in processed frames, so a delayed loop or seek keeps its offset in the block.
    /// This borrows the history only while planning, before chains move to render workers.
    pub(crate) fn spans(&self, delay: u32, frames: usize) -> AutomationSpans<'_> {
        let now = self.len.checked_sub(1).and_then(|i| self.block(i)).map_or(0, |(at, _)| *at);
        AutomationSpans {
            history: self,
            target: i128::from(now) - i128::from(delay),
            offset: 0,
            remaining: frames.min(crate::chain::MAX_BLOCK),
        }
    }

    /// Native audio-effect contexts at their input time. Keep historical record boundaries:
    /// continuous arrangement frames can still have different tempos or musical positions.
    /// The caller copies these bounded spans before dispatching render workers.
    pub(crate) fn contexts(
        &self,
        delay: u32,
        frames: usize,
    ) -> impl Iterator<Item = (AutomationSpan, suhina_device_api::ProcessContext)> + '_ {
        let mut spans = self.spans(delay, frames);
        std::iter::from_fn(move || spans.next_record())
    }

    /// The song `frames` frames before the current block's start: the block that was playing
    /// then, moved on to that frame ([`SongPosition`]'s tempo, signature and loop of that block).
    /// Before playback began, the initial song stepped back ([`SongPosition::earlier`]).
    /// The graph rejects delays beyond the horizon: retained history always covers a
    /// nonnegative target, including across wraparound of the record ring.
    /// Never allocates.
    pub(crate) fn heard(&self, frames: u32) -> SongPosition {
        let Some(&(now, current)) = self.len.checked_sub(1).and_then(|last| self.block(last)) else {
            return SongPosition::default();
        };
        if frames == 0 {
            return current;
        }
        let Some(target) = now.checked_sub(u64::from(frames)) else {
            // Before anything was played: the first block stepped back.
            let (at, first) = self.block(0).copied().unwrap_or((now, current));
            let back = u64::from(frames).saturating_sub(now - at);
            return first.earlier(u32::try_from(back).unwrap_or(u32::MAX), self.sample_rate);
        };
        // The first block kept that started after the target; the one before it played it.
        let (mut low, mut high) = (0, self.len);
        while low < high {
            let mid = low + (high - low) / 2;
            match self.block(mid) {
                Some(&(at, _)) if at <= target => low = mid + 1,
                _ => high = mid,
            }
        }
        if let Some(&(at, song)) = low.checked_sub(1).and_then(|i| self.block(i)) {
            return song.later(target - at, self.sample_rate);
        }
        // Defensive fallback for a caller outside the graph's supported horizon. A valid
        // graph never reaches this: the ring retains at least one record per delayed frame.
        let (at, oldest) = self.block(0).copied().unwrap_or((now, current));
        let back = u64::from(frames).saturating_sub(now - at);
        oldest.earlier(u32::try_from(back).unwrap_or(u32::MAX), self.sample_rate)
    }
}

/// One continuous portion of the arrangement heard by a device, with its offset in this block.
#[derive(Clone, Copy)]
pub(crate) struct AutomationSpan {
    pub(crate) offset: usize,
    pub(crate) frames: usize,
    pub(crate) time: Option<u64>,
    pub(crate) parked: u64,
    /// False before arrangement zero: hold its value rather than replaying its first frames.
    pub(crate) advancing: bool,
}

/// Allocation-free view of a delayed block. Adjacent history records with continuous
/// arrangement positions are joined so old callback boundaries do not create extra events.
#[derive(Clone)]
pub(crate) struct AutomationSpans<'a> {
    history: &'a SongHistory,
    target: i128,
    offset: usize,
    remaining: usize,
}

impl AutomationSpans<'_> {
    fn next_record(&mut self) -> Option<(AutomationSpan, suhina_device_api::ProcessContext)> {
        if self.remaining == 0 {
            return None;
        }
        let (mut low, mut high) = (0, self.history.len);
        while low < high {
            let mid = low + (high - low) / 2;
            match self.history.block(mid) {
                Some(&(at, _)) if i128::from(at) <= self.target => low = mid + 1,
                _ => high = mid,
            }
        }
        let (at, song) = low
            .checked_sub(1)
            .and_then(|i| self.history.block(i))
            .or_else(|| (self.history.len > 0).then(|| self.history.block(0)).flatten())
            .copied()
            .unwrap_or((0, SongPosition::default()));
        let mut frames = self.remaining;
        if low < self.history.len
            && let Some(&(end, _)) = self.history.block(low)
        {
            frames = frames.min(usize::try_from(i128::from(end) - self.target).unwrap_or(usize::MAX));
        }
        let position = i128::from(song.position) + if song.playing { self.target - i128::from(at) } else { 0 };
        // The pre-roll before frame zero holds the first value. Split exactly where zero
        // arrives; saturating the start and then advancing would automate the silent pre-roll.
        if song.playing && position < 0 {
            frames = frames.min(usize::try_from(-position).unwrap_or(usize::MAX));
        }
        let position_frame = u64::try_from(position.max(0)).unwrap_or(u64::MAX);
        let span = AutomationSpan {
            offset: self.offset,
            frames,
            time: song.playing.then_some(position_frame),
            parked: position_frame,
            advancing: song.playing && position >= 0,
        };
        let elapsed = self.target - i128::from(at);
        // A recorded block is one transport segment; loop/seek/tempo changes start a new
        // record. Native effects need only its beat, tempo and playing state, not bar scans.
        let context = suhina_device_api::ProcessContext {
            tempo: song.tempo,
            beat: song.beat
                + if song.playing { elapsed as f64 * song.tempo / (60.0 * self.history.sample_rate) } else { 0.0 },
            playing: song.playing,
        };
        self.target += frames as i128;
        self.offset += frames;
        self.remaining -= frames;
        Some((span, context))
    }
}

impl Iterator for AutomationSpans<'_> {
    type Item = AutomationSpan;

    fn next(&mut self) -> Option<Self::Item> {
        let (mut span, _) = self.next_record()?;
        loop {
            let mut next = self.clone();
            let Some((after, _)) = next.next_record() else { break };
            let end = span.time.map(|at| at.saturating_add(if span.advancing { span.frames as u64 } else { 0 }));
            if span.advancing != after.advancing
                || end != after.time
                || (span.time.is_none() && span.parked != after.parked)
            {
                break;
            }
            span.frames += after.frames;
            *self = next;
        }
        Some(span)
    }
}

impl Default for SongPosition {
    fn default() -> Self {
        Self {
            playing: false,
            position: 0,
            tempo: 120.0,
            beat: 0.0,
            bar: 0,
            bar_start: 0.0,
            numerator: 4,
            denominator: 4,
            cycle: None,
            cycle_seconds: None,
        }
    }
}

/// The audio half of a running plug-in, as the engine sees it. Implemented outside the engine
/// (the session, over `suhina-plugins`); test doubles implement it too.
pub trait PluginProcessor: Send {
    /// Clears voices and buffered audio while retaining the instance and its parameters.
    /// Called only on the control thread after its renderer has left the output.
    fn reset_audio(&mut self, _timeout: Duration) -> Result<(), String> {
        Err("this processor does not support audio reset".into())
    }
    /// The instrument softens its own transport stop before handing audio to effects.
    fn smooth_transport_stop(&self) -> bool {
        false
    }
    /// Reconfigures a retained processor between renderers, with audio fully stopped.
    /// This control operation is NOT real-time safe. Returns its new latency in frames.
    fn reconfigure(&mut self, _sample_rate: u32, _timeout: Duration) -> Result<u32, String> {
        Err("this processor does not support audio reconfiguration".into())
    }
    /// Runs `buffer`, interleaved stereo (the chain's sound so far), through the plug-in in
    /// place, with `events` at frames counted from the start of `buffer`, waiting at most
    /// `timeout`. Returns false when the plug-in did not answer in time or is gone; `buffer` is
    /// then left as it was. Never allocates, locks or does I/O beyond the block's round trip.
    fn process(&mut self, buffer: &mut [f32], events: &[(usize, NoteEvent)], timeout: Duration) -> bool;

    /// The key (sidechain) for the next block it is handed, as many frames as that block,
    /// interleaved stereo: the plug-in's first auxiliary input hears it
    /// (`docs/spec/sidechain.md` › Plug-in buses). A processor without one ignores it. Never
    /// allocates.
    fn set_key(&mut self, key: &[f32]) {
        let _ = key;
    }

    /// The first half of [`PluginProcessor::process`]: hands `buffer` and `events` to the
    /// plug-in without waiting, so the plug-ins of several chains run at the same time and a
    /// block's deadline is shared by the slowest rather than by all of them in turn. A
    /// processor that cannot split a block leaves this saying [`Sent::Unsupported`], and the
    /// chain runs the block with `process`; one that can but whose plug-in cannot take the
    /// block (it has not answered an earlier one) within `patience` says [`Sent::Refused`], and
    /// the block is a miss, counted once, without trying again. `patience` is zero in real time,
    /// where waiting would spend the deadline every chain shares, and [`OFFLINE_TIMEOUT`] in an
    /// offline render, which waits for every block (ADR 0006, decision 4).
    fn send(&mut self, buffer: &[f32], events: &[(usize, NoteEvent)], patience: Duration) -> Sent {
        let _ = (buffer, events, patience);
        Sent::Unsupported
    }

    /// The second half: waits at most `timeout` for the block handed over with
    /// [`PluginProcessor::send`] and puts the result in `buffer`. Returns false when the plug-in
    /// did not answer in time; `buffer` is then left as it was.
    fn wait(&mut self, buffer: &mut [f32], timeout: Duration) -> bool {
        let _ = (buffer, timeout);
        false
    }

    /// Whether the answer to the block handed over with [`PluginProcessor::send`] is in,
    /// waiting for it at most until `until` (a time already past only looks), without taking
    /// it: [`PluginProcessor::wait`] does, without waiting, after `true`. The engine looks at
    /// the chains whose blocks are out in turn and goes on with each as its own plug-in answers
    /// (#151). A processor that cannot tell says `true` (the default), and is waited for with
    /// `wait` at once. Never allocates; never waits past `until`.
    fn poll(&mut self, until: Instant) -> bool {
        let _ = until;
        true
    }

    /// Whether a block can go to the plug-in now, waiting at most until `until` (a time already
    /// past only looks) for it to finish a block it was late with: in real time a plug-in that
    /// missed one block's deadline over a burst of work (the notes of a start, a stop's
    /// all-notes-off) is often done early in the next block, which is then sent as soon as it is
    /// rather than refused at once and lost too (#506). A processor that cannot tell says `true`
    /// (the default), and its block is sent, or refused, at once. Never allocates; never waits
    /// past `until`.
    fn ready(&mut self, until: Instant) -> bool {
        let _ = until;
        true
    }

    /// The block handed over with [`PluginProcessor::send`], to wait for together with other
    /// plug-ins' ([`suhina_ipc::wait_any`]), while it is out and not answered. `None` (the
    /// default) for a processor that cannot tell, which is then looked at in turn as
    /// [`PluginProcessor::poll`] allows (#1256). Never allocates.
    fn watch(&self) -> Option<suhina_ipc::Watch<'_>> {
        None
    }

    /// Like [`PluginProcessor::watch`], for the block it was late with that
    /// [`PluginProcessor::ready`] waits for. Never allocates.
    fn watch_ready(&self) -> Option<suhina_ipc::Watch<'_>> {
        None
    }

    /// Parameter values for the block that [`PluginProcessor::process`] or
    /// [`PluginProcessor::send`] hands over next, at frames counted from the start of its
    /// buffer, in frame order (#109). The engine calls it before every block (with none, too);
    /// a processor keeps them for that block only. One that cannot set parameters ignores them.
    /// Never allocates.
    fn automate(&mut self, params: &[ParamEvent]) {
        let _ = params;
    }

    /// Where the song is as the next block starts ([`SongPosition`]). The engine calls it before
    /// every block; a hosted plug-in is told with the block, so its tempo-synced parts and an
    /// ARA renderer (ADR 0033) follow the song. Never allocates.
    fn transport(&mut self, song: &SongPosition) {
        let _ = song;
    }

    /// Where the plug-in runs while it can take part in a joint round trip now; `None` (the
    /// default) when it cannot, and it runs on its own.
    fn joint(&self) -> Option<Joint> {
        None
    }

    /// [`PluginProcessor::send`] for a block that the plug-ins `followers` (their
    /// [`Joint::member`]s, all in this one's process) run after this one, in order, with the
    /// same events, in the same round trip; [`PluginProcessor::wait`] then takes the last one's
    /// output. A processor that cannot says [`Sent::Unsupported`] (the default) and the chain
    /// runs each plug-in on its own.
    fn send_joint(
        &mut self,
        buffer: &[f32],
        events: &[(usize, NoteEvent)],
        followers: &[u32],
        patience: Duration,
    ) -> Sent {
        let _ = (buffer, events, followers, patience);
        Sent::Unsupported
    }

    /// Tells a plug-in that followed in a joint round trip how it went, with the block's
    /// `events` (which a refused block did not deliver). Never allocates.
    fn followed(&mut self, events: &[(usize, NoteEvent)], how: Followed) {
        let _ = (events, how);
    }

    /// How long the plug-in at `index` among the followers of the last joint block this one
    /// sent ([`PluginProcessor::send_joint`]) took to process it, in microseconds, as its host
    /// measured it, once that block is answered; `None` (the default) before that or when the
    /// processor cannot tell (#1262). Never allocates.
    fn follower_process_us(&self, index: usize) -> Option<u32> {
        let _ = index;
        None
    }

    /// The time a plug-in that followed in a joint block took to process it, in microseconds
    /// ([`PluginProcessor::follower_process_us`] of the first), so it is counted with the
    /// plug-in's own. Never allocates.
    fn followed_process_us(&mut self, process_us: u32) {
        let _ = process_us;
    }
}

/// The slots of the plug-ins that followed in a joint block this plug-in sent and that was not
/// answered in time: their processing times come with the late answer, which this plug-in's link
/// holds until its next block goes (#1262).
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct LateFollowers {
    pub(crate) slots: [usize; MAX_JOINED],
    pub(crate) len: usize,
}

impl LateFollowers {
    pub(crate) fn slots(&self) -> &[usize] {
        self.slots.get(..self.len).unwrap_or_default()
    }
}

/// What the engine needs to know about a plug-in device to place it in a chain: whether it
/// plays notes, whether it takes identified notes (ADR 0039) and the delay it adds, in frames
/// (0 until it has loaded and said so).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PluginSlotInfo {
    pub instrument: bool,
    /// It takes `NoteEvent::Instance` as it comes, with the occurrence id and its expression,
    /// instead of ordinary-note compatibility. A format adapter that has not been taught to
    /// preserve occurrences leaves this false (#927).
    pub note_instances: bool,
    pub latency: u32,
}

/// A plug-in device in a project: where it is and the key its processor goes by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginDevice {
    pub key: u64,
    pub channel: ChannelId,
    /// The device's index among the channel's devices; for a device inside a device group, the
    /// index of the outermost group.
    pub position: usize,
    /// The device's path on the channel: its index, then branch and index for each device group
    /// it is in (`suhina_model::device_at`).
    pub path: Vec<usize>,
    /// The track whose channel it is on, if any.
    pub track: Option<TrackId>,
}

/// The key of the plug-in device `device` of `kind` on `channel`, from its id (#763 › 1): it stays
/// the same while devices are added, removed or moved around it on the channel, identical
/// plug-ins included, so a running plug-in keeps its process and its state through edits. A
/// device moved to another channel gets a new key, and a new process from its saved state.
///
/// A device without an id yet (a project the session has not given ids, as some tests build) is
/// keyed by `nth`, how many plug-ins of `kind` come before it on the channel (counting from 0).
/// `None` for devices that are not plug-ins.
pub fn plugin_key(channel: ChannelId, kind: &DeviceKind, device: DeviceId, nth: u32) -> Option<u64> {
    let (format, id): (u8, String) = match kind {
        DeviceKind::Clap { id } => (1, id.clone()),
        DeviceKind::Vst3 { id } => (2, id.clone()),
        DeviceKind::Vst2 { id, inputs: None } => (3, id.to_string()),
        DeviceKind::Vst2 { id, inputs: Some(inputs) } => (3, format!("{id}/{}", *inputs as u8)),
        DeviceKind::Au { id } => (4, id.clone()),
        DeviceKind::Au3 { id } => (5, id.clone()),
        DeviceKind::Faust { path } => (6, path.clone()),
        DeviceKind::Builtin(_) | DeviceKind::Sd | DeviceKind::Foreign { .. } | DeviceKind::Group(_) => return None,
    };
    // FNV-1a: stable across runs and builds, unlike the standard library's hasher.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    eat(&channel.0.to_le_bytes());
    eat(&[format]);
    eat(id.as_bytes());
    if device.is_some() {
        eat(&[0, 1]);
        eat(&device.0.to_le_bytes());
    } else {
        eat(&[0]);
        eat(&nth.to_le_bytes());
    }
    Some(hash)
}

/// Every plug-in device in `project`, channel by channel, in order, depth-first through device
/// groups, each with its key ([`plugin_key`]): moving a plug-in into or out of a group keeps it.
pub fn plugin_devices(project: &Project) -> Vec<PluginDevice> {
    let mut list = Vec::new();
    for channel in &project.channels {
        let track = project
            .tracks
            .iter()
            .find(|t| t.channel == Some(channel.id))
            .map(|t| t.id)
            .or_else(|| (channel.role == suhina_model::ChannelRole::Master).then_some(suhina_model::TrackId::MAIN));
        let mut seen: Vec<(u64, u32)> = Vec::new();
        for (path, device) in walk_devices(&channel.devices) {
            let position = path.first().copied().unwrap_or(0);
            let Some(first) = plugin_key(channel.id, &device.kind, DeviceId::NONE, 0) else { continue };
            let nth = match seen.iter_mut().find(|(k, _)| *k == first) {
                Some((_, count)) => {
                    *count += 1;
                    *count
                }
                None => {
                    seen.push((first, 0));
                    0
                }
            };
            if let Some(key) = plugin_key(channel.id, &device.kind, device.id, nth) {
                list.push(PluginDevice { key, channel: channel.id, position, path, track });
            }
        }
    }
    list
}

/// The plug-ins a renderer is built with: what is known about each plug-in device (devices
/// without an entry, such as missing plug-ins, have no slot and pass the sound through) and the
/// processors of the ones that run.
#[derive(Default)]
pub struct Plugins {
    pub(crate) info: HashMap<u64, PluginSlotInfo>,
    /// The parameters of each plug-in device that hold (a switch, a list of choices), by id, as
    /// its plug-in listed them: their lanes hold each value until the next point, as they are
    /// drawn (#1205). A knob listed with steps moves along the line (#1482).
    pub(crate) steps: PluginSteps,
    /// The shapes and current values of each plug-in device's parameters, as its plug-in listed
    /// them: LFO modulation uses them to add normalized deltas and clamp effective values.
    pub(crate) param_info: PluginParams,
    /// The imported lanes of each plug-in device that wait for their plug-in
    /// ([`PluginHeld`]): the graphs leave them out, and the device's set values play.
    pub(crate) held: PluginHeld,
    pub(crate) processors: HashMap<u64, Box<dyn PluginProcessor>>,
    /// Processors retained from a closed renderer can still hold its sounding notes.
    pub(crate) carried: bool,
}

impl Plugins {
    /// Reconfigures all retained processors before building a renderer at a new rate.
    /// Never called from rendering. Failure aborts opening the new renderer: mixing
    /// processors configured at different rates would produce incorrect sound.
    pub fn reconfigure(&mut self, sample_rate: u32, timeout: Duration) -> Result<(), crate::ControlError> {
        let deadline = Instant::now() + timeout;
        for (key, processor) in &mut self.processors {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(crate::ControlError::Plugin("plug-in audio reconfiguration timed out".into()));
            }
            let latency = processor
                .reconfigure(sample_rate, left)
                .map_err(|why| crate::ControlError::Plugin(format!("plug-in {key}: {why}")))?;
            if let Some(info) = self.info.get_mut(key) {
                info.latency = latency;
            }
        }
        Ok(())
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Gives the plug-in device `key` a slot, described by `info`; it passes the sound through
    /// (or is silent, for an instrument) until a processor arrives.
    pub fn set_info(&mut self, key: u64, info: PluginSlotInfo) {
        self.info.insert(key, info);
    }

    /// The parameters of the plug-in device `key` whose lanes hold each value, by id
    /// ([`Plugins::steps`]).
    pub fn set_steps(&mut self, key: u64, ids: std::sync::Arc<[u32]>) {
        self.steps.insert(key, ids);
    }

    /// The parameter shapes and listed values of the plug-in device `key` ([`Plugins::param_info`]).
    pub fn set_param_info(&mut self, key: u64, info: std::sync::Arc<[PluginParamInfo]>) {
        self.param_info.insert(key, info);
    }

    /// Replaces the whole parameter map and stepped-parameter map carried to another renderer.
    pub fn set_param_maps(&mut self, steps: crate::PluginSteps, param_info: crate::PluginParams) {
        self.steps = steps;
        self.param_info = param_info;
    }

    /// The imported lanes of the plug-in device `key` that its plug-in is not to play
    /// ([`PluginHeld`]).
    pub fn set_held(&mut self, key: u64, lanes: std::sync::Arc<[HeldLane]>) {
        self.held.insert(key, lanes);
    }

    /// The plug-in device `key`, running in `processor`.
    pub fn insert(&mut self, key: u64, info: PluginSlotInfo, processor: Box<dyn PluginProcessor>) {
        self.info.insert(key, info);
        self.processors.insert(key, processor);
    }

    pub fn info(&self) -> &HashMap<u64, PluginSlotInfo> {
        &self.info
    }

    /// The imported lanes each plug-in device's graphs leave out ([`PluginHeld`]), as they stand
    /// in the renderer they came from; a controller's newest go over them with
    /// [`crate::Controller::carry_over`].
    pub fn held(&self) -> &PluginHeld {
        &self.held
    }
}

/// The parameters of each plug-in device whose lanes hold each value until the next point (a
/// switch, a list of choices), by the device's key and the parameters' ids ([`Plugins::steps`]).
pub type PluginSteps = HashMap<u64, std::sync::Arc<[u32]>>;

/// One plug-in parameter's shape and listed value, as the host's parameter list gave it: its
/// range in the plug-in's own unit, its default and its current value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PluginParamInfo {
    pub id: u32,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub value: f64,
}

/// The parameter shapes and listed values of each plug-in device, by the device's key.
pub type PluginParams = HashMap<u64, std::sync::Arc<[PluginParamInfo]>>;

/// The most events a block hands a plug-in: a chain's span holds as many, and so does a group
/// branch's.
const SLOT_EVENTS: usize = 512;

/// An imported lane that waits for its plug-in: the parameter's id and the
/// [`suhina_model::AutomationLane::fingerprint`] of the lane as it was imported, `None` for any
/// lane of that parameter. A lane of that id with other points (drawn or edited since) plays.
pub type HeldLane = (u32, Option<u64>);

/// Holds back every lane of a device, for one with more imported lanes than are checked one by
/// one. Its id is no parameter's: VST3 (`kNoParamId`) and CLAP (`CLAP_INVALID_ID`) reserve it.
pub const EVERY_LANE: HeldLane = (u32::MAX, None);

/// The imported lanes of each plug-in device that are not played, by the device's key: those of
/// parameters that the plug-in standing in for the one the file named has not listed as the
/// same (`docs/spec/als-format.md` › Plug-in parameters). Its set values and other lanes of the
/// same parameter still play.
pub type PluginHeld = HashMap<u64, std::sync::Arc<[HeldLane]>>;

/// Looks up which of a device's lanes are held back ([`HeldLane`]).
pub struct HeldBack(std::collections::HashSet<HeldLane>);

impl HeldBack {
    pub fn new(held: &[HeldLane]) -> Self {
        Self(held.iter().copied().collect())
    }

    /// Whether `lane` is one of them: the lane as it was imported, not one drawn or edited since.
    pub fn contains(&self, lane: &suhina_model::AutomationLane) -> bool {
        !self.0.is_empty()
            && crate::param_id(&lane.param).is_some_and(|id| {
                self.0.contains(&EVERY_LANE)
                    || self.0.contains(&(id, None))
                    || self.0.contains(&(id, Some(lane.fingerprint())))
            })
    }
}

/// A plug-in device's place in a chain.
pub(crate) struct PluginSlot {
    pub(crate) key: u64,
    pub(crate) processor: Option<Box<dyn PluginProcessor>>,
    pub(crate) instrument: bool,
    /// It takes identified notes and their expression (ADR 0039).
    pub(crate) note_instances: bool,
    pub(crate) latency: u32,
    pub(crate) enabled: bool,
    /// Round trips it did not answer in time or refused; tests read it.
    pub(crate) missed: u64,
    /// Blocks the host refused outright (still busy with an earlier one), of `missed`.
    pub(crate) busy: u64,
    /// The longest trip it answered within a real-time deadline, in microseconds; for the
    /// trace's health line.
    pub(crate) longest_us: u32,
    /// When the block out was sent, for [`PluginSlot::longest_us`].
    pub(crate) sent_at: Option<Instant>,
    /// The parameter values it sends: set ones and automation.
    pub(crate) params: SlotParams,
    /// The followers of its last joint block, while that block's late answer has not given
    /// their processing times yet. Boxed, as it is seldom used, and made with the slot, so the
    /// audio thread only reads and writes it in place.
    pub(crate) late_followers: Box<LateFollowers>,
    /// It reads a key (sidechain): its blocks go on their own, never joined with another
    /// plug-in's, since a joint block carries one plug-in's input.
    pub(crate) keyed: bool,
    /// How late the sound it gets is, in frames, from the devices before it in its chain: the
    /// song position it is told is moved back by this and the chain's input delay, so a plug-in
    /// that follows the song (a tempo-synced shape, an arpeggio) lines up with what it hears.
    pub(crate) song_delay: u32,
    /// It was switched off, or kept in a switched-off group, and is on again: it heard none of
    /// the note offs meanwhile, so the next blocks it runs start by releasing what it may still
    /// hold ([`Sounding`]), and a note that ended while it was off does not sound on.
    pub(crate) release: bool,
    /// The keys and pedals it may hold from the events it has been handed since any release
    /// began; notes that start in the first blocks back stay tracked here, not in the release.
    pub(crate) sounding: Sounding,
    /// What it held when it was switched off, released a batch of [`RELEASE_EVENTS`] per block
    /// until this is empty. Never allocates once the slot is made.
    pub(crate) pending_release: Sounding,
    /// That block's events, the releases first; made with the slot, with room for
    /// [`RELEASE_EVENTS`] and [`SLOT_EVENTS`] after them, so the audio thread only fills it.
    pub(crate) released: Vec<(usize, NoteEvent)>,
}

/// The most events the releases at the start of a slot's first block back take: a note-off and
/// its channel for each held key or identified occurrence, and the pedal of each channel.
const RELEASE_EVENTS: usize = 512;

/// The most identified notes one slot tracks: the most a host's note ids or a chain's live
/// instances hold at once.
const SOUNDING_INSTANCES: usize = 256;

/// One identified note the plug-in was handed and has not ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HeldInstance {
    id: NoteInstanceId,
    key: u8,
    channel: u8,
}

/// The keys and identified notes a plug-in was handed a note-on for and no note-off since, and
/// the sustain pedals it was last handed down, per MIDI channel: what it may still hold. It errs
/// on the side of a note held, since a note-off too many does no harm. `hear` and the release
/// never allocate.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Sounding {
    /// Bit `k` of channel `c`: key `k` on channel `c`.
    keys: [u128; 16],
    /// Bit `c`: the pedal of channel `c` is down.
    pedals: u16,
    /// Identified occurrences still held, by id. Room for [`SOUNDING_INSTANCES`] is reserved
    /// when the slot is made.
    instances: Vec<HeldInstance>,
}

impl Default for Sounding {
    fn default() -> Self {
        Self { keys: [0; 16], pedals: 0, instances: Vec::with_capacity(SOUNDING_INSTANCES) }
    }
}

impl Sounding {
    /// Follows the events of a block handed to the plug-in. When it may not have got them
    /// (`delivered` false), only keys and pedals going down count, so nothing it may hold is
    /// forgotten. A [`NoteEvent::Channel`] sets the channel of the one next event at its frame,
    /// as the plug-in host reads it.
    pub(crate) fn hear(&mut self, events: &[(usize, NoteEvent)], delivered: bool) {
        let mut channel: Option<(usize, u8)> = None;
        for &(frame, event) in events {
            if let NoteEvent::Channel(c) = event {
                channel = Some((frame, c.min(15)));
                continue;
            }
            let c = channel.take().filter(|&(at, _)| at == frame).map_or(0, |(_, c)| c);
            let index = usize::from(c);
            let bit = |key: u8| 1u128.checked_shl(u32::from(key)).unwrap_or(0);
            match event {
                NoteEvent::On { key, velocity } if velocity > 0.0 => {
                    if let Some(keys) = self.keys.get_mut(index) {
                        *keys |= bit(key);
                    }
                }
                NoteEvent::On { key, .. } | NoteEvent::Off { key, .. } if delivered => {
                    if let Some(keys) = self.keys.get_mut(index) {
                        *keys &= !bit(key);
                    }
                }
                NoteEvent::Instance { id, event: NoteInstanceEvent::On { key, .. } } if key < 128 => {
                    self.hold_instance(id, key, c);
                }
                NoteEvent::Instance { id, event: NoteInstanceEvent::Off { .. } | NoteInstanceEvent::Choke { .. } }
                    if delivered =>
                {
                    self.drop_instance(id);
                }
                NoteEvent::Controller { number: SUSTAIN_PEDAL, value } if value >= 0.5 => self.pedals |= 1 << c,
                NoteEvent::Controller { number: SUSTAIN_PEDAL, .. } if delivered => self.pedals &= !(1 << c),
                NoteEvent::AllNotesOff if delivered => {
                    if let Some(keys) = self.keys.get_mut(index) {
                        *keys = 0;
                    }
                    self.pedals &= !(1 << c);
                    // A host frees every identified note's id with an all-notes-off.
                    self.instances.clear();
                }
                _ => {}
            }
        }
    }

    /// Remembers identified occurrence `id` at `key` on `channel`; one already remembered is
    /// just updated. With no room left, falls back to a key release.
    fn hold_instance(&mut self, id: NoteInstanceId, key: u8, channel: u8) {
        if let Some(held) = self.instances.iter_mut().find(|held| held.id == id) {
            held.key = key;
            held.channel = channel;
            return;
        }
        if self.instances.len() < self.instances.capacity() {
            self.instances.push(HeldInstance { id, key, channel });
        } else if let Some(keys) = self.keys.get_mut(usize::from(channel)) {
            *keys |= 1u128.checked_shl(u32::from(key)).unwrap_or(0);
        }
    }

    /// Forgets identified occurrence `id`, which ended or was choked.
    fn drop_instance(&mut self, id: NoteInstanceId) {
        if let Some(index) = self.instances.iter().position(|held| held.id == id) {
            self.instances.remove(index);
        }
    }

    /// Moves everything `other` holds into this one without allocating: keys and pedals are
    /// united, and identified occurrences are added when not already here.
    fn absorb(&mut self, other: &mut Sounding) {
        for (keys, other_keys) in self.keys.iter_mut().zip(&mut other.keys) {
            *keys |= *other_keys;
            *other_keys = 0;
        }
        self.pedals |= other.pedals;
        other.pedals = 0;
        for held in other.instances.drain(..) {
            if self.instances.iter().any(|own| own.id == held.id) {
                continue;
            }
            if self.instances.len() < self.instances.capacity() {
                self.instances.push(held);
            } else if let Some(keys) = self.keys.get_mut(usize::from(held.channel)) {
                *keys |= 1u128.checked_shl(u32::from(held.key)).unwrap_or(0);
            }
        }
    }

    /// Forgets held state that `events`, delivered after a release prefix, supersede: a key a
    /// note on or off addresses, a pedal a sustain controller addresses, identified occurrences
    /// an on, off or choke addresses, and all keys or occurrences an all-notes-off addresses.
    /// Never adds held state and never allocates.
    pub(crate) fn retire(&mut self, events: &[(usize, NoteEvent)]) {
        let mut channel: Option<(usize, u8)> = None;
        for &(frame, event) in events {
            if let NoteEvent::Channel(c) = event {
                channel = Some((frame, c.min(15)));
                continue;
            }
            let c = channel.take().filter(|&(at, _)| at == frame).map_or(0, |(_, c)| c);
            let index = usize::from(c);
            let bit = |key: u8| 1u128.checked_shl(u32::from(key)).unwrap_or(0);
            match event {
                NoteEvent::On { key, .. } | NoteEvent::Off { key, .. } => {
                    if let Some(keys) = self.keys.get_mut(index) {
                        *keys &= !bit(key);
                    }
                }
                NoteEvent::Instance {
                    id,
                    event:
                        NoteInstanceEvent::On { .. } | NoteInstanceEvent::Off { .. } | NoteInstanceEvent::Choke { .. },
                } => self.drop_instance(id),
                NoteEvent::Controller { number: SUSTAIN_PEDAL, .. } => self.pedals &= !(1 << c),
                NoteEvent::AllNotesOff => {
                    if let Some(keys) = self.keys.get_mut(index) {
                        *keys = 0;
                    }
                    self.pedals &= !(1 << c);
                    self.instances.clear();
                }
                _ => {}
            }
        }
    }

    /// Whether this holds no key, pedal or identified occurrence.
    pub(crate) fn is_empty(&self) -> bool {
        self.pedals == 0 && self.instances.is_empty() && self.keys.iter().all(|&keys| keys == 0)
    }
}

/// The MIDI controller of the sustain pedal.
const SUSTAIN_PEDAL: u8 = 64;

/// `events`, after a batch of the release of what `pending` says the plug-in still holds when
/// `release` (copied into `released`, which has the room): the pedal up, a note-off for each
/// key, and an identified note-off for each occurrence, on its own channel, at frame 0, at most
/// [`RELEASE_EVENTS`] entries. Also returns how many events at the front are releases. No
/// all-notes-off: many plug-ins ignore it, and many apply it to the whole block, which would
/// silence the notes that start in this one. Never allocates.
pub(crate) fn released<'a>(
    released: &'a mut Vec<(usize, NoteEvent)>,
    release: bool,
    pending: &Sounding,
    events: &'a [(usize, NoteEvent)],
) -> (&'a [(usize, NoteEvent)], usize) {
    if !release {
        return (events, 0);
    }
    released.clear();
    let mut push = |c: u8, event: NoteEvent| {
        if released.len() + 2 > RELEASE_EVENTS {
            return;
        }
        if c != 0 {
            released.push((0, NoteEvent::Channel(c)));
        }
        released.push((0, event));
    };
    for (c, keys) in (0..16u8).zip(pending.keys) {
        if pending.pedals & (1 << c) != 0 {
            push(c, NoteEvent::Controller { number: SUSTAIN_PEDAL, value: 0.0 });
        }
        for key in (0..128u8).filter(|&key| keys & (1u128 << key) != 0) {
            push(c, NoteEvent::Off { key, velocity: 0.5 });
        }
    }
    for &HeldInstance { id, key, channel } in &pending.instances {
        push(channel, NoteEvent::Instance { id, event: NoteInstanceEvent::Off { key, velocity: 0.5 } });
    }
    let prefix = released.len();
    let room = released.capacity().saturating_sub(released.len());
    released.extend_from_slice(events.get(..room).unwrap_or(events));
    (released, prefix)
}

impl PluginSlot {
    /// Starts, or extends, a release: everything `sounding` holds becomes pending release events
    /// and `sounding` starts empty for the notes that begin from now on. Never allocates.
    pub(crate) fn begin_release(&mut self) {
        self.pending_release.absorb(&mut self.sounding);
        self.release = true;
    }

    /// An empty [`PluginSlot::released`], with its room. Allocates.
    pub(crate) fn released_events() -> Vec<(usize, NoteEvent)> {
        Vec::with_capacity(RELEASE_EVENTS + SLOT_EVENTS)
    }

    /// Takes the settings of `fresh`, the slot built for the same plug-in after an edit, and its
    /// processor when one reached it (a restart), which then gets the set values again. Never
    /// allocates.
    pub(crate) fn adopt(&mut self, fresh: &mut PluginSlot) {
        if !self.enabled && fresh.enabled {
            self.begin_release();
        }
        self.enabled = fresh.enabled;
        self.instrument = fresh.instrument;
        self.note_instances = fresh.note_instances;
        self.latency = fresh.latency;
        // The devices before it may report another latency now (a plug-in tells its own once it
        // has loaded): it hears the song as late as the new graph says.
        self.song_delay = fresh.song_delay;
        self.params.adopt(&mut fresh.params);
        // The slots it remembered may have moved with the edit.
        self.late_followers.len = 0;
        if fresh.processor.is_some() {
            std::mem::swap(&mut self.processor, &mut fresh.processor);
            self.params.restart();
        }
    }

    /// Hands the processor the parameter events of the block's frames `from..to`, the span it
    /// runs next; whether there are any. Never allocates.
    pub(crate) fn automate(&mut self, from: usize, to: usize) -> bool {
        if !self.enabled {
            return false;
        }
        let Some(processor) = self.processor.as_mut() else { return false };
        let params = self.params.span(from, to);
        processor.automate(params);
        !params.is_empty()
    }

    /// Runs `span` through the plug-in with `events` (frames counted from the start of the
    /// span) until `deadline`, or [`OFFLINE_TIMEOUT`] without one. A disabled effect passes the
    /// sound through; a disabled instrument is silent, as when it misses a block.
    pub(crate) fn run(&mut self, span: &mut [f32], events: &[(usize, NoteEvent)], deadline: Option<Instant>) {
        if !self.enabled || span.is_empty() {
            if !self.enabled && self.instrument {
                span.fill(0.0);
            }
            return;
        }
        let timeout = deadline.map_or(OFFLINE_TIMEOUT, |d| d.saturating_duration_since(crate::clock::now()));
        let started = crate::clock::now();
        let (events, prefix) = released(&mut self.released, self.release, &self.pending_release, events);
        let answered = match self.processor.as_mut() {
            Some(processor) => processor.process(span, events, timeout),
            None => false,
        };
        if self.release {
            if answered {
                self.pending_release.hear(&events[..prefix], true);
                self.pending_release.retire(&events[prefix..]);
                self.release = !self.pending_release.is_empty();
            }
            self.sounding.hear(&events[prefix..], answered);
        } else {
            self.sounding.hear(events, answered);
        }
        if deadline.is_some() && answered {
            self.longest_us = self.longest_us.max(u32::try_from(started.elapsed().as_micros()).unwrap_or(u32::MAX));
        }
        self.sent_at = None;
        if !answered {
            if self.processor.is_some() {
                self.missed += 1;
            }
            if self.instrument {
                span.fill(0.0);
            }
        }
    }

    /// Hands `span` with `events` to the plug-in without waiting for its answer
    /// ([`PluginProcessor::send`]); offline (`deadline` `None`) a host still busy with an earlier
    /// block is waited for, up to [`OFFLINE_TIMEOUT`]. [`Sent::Out`]: [`PluginSlot::finish`]
    /// must follow. [`Sent::Refused`]: this round trip is already a miss (the sound passes, or an
    /// instrument is silent) and must not be run again. [`Sent::Unsupported`] (also a disabled
    /// or empty slot, or none running): the chain runs the slot with [`PluginSlot::run`].
    pub(crate) fn send(&mut self, span: &mut [f32], events: &[(usize, NoteEvent)], deadline: Option<Instant>) -> Sent {
        if !self.enabled || span.is_empty() {
            return Sent::Unsupported;
        }
        let Some(processor) = self.processor.as_mut() else { return Sent::Unsupported };
        let patience = if deadline.is_some() { Duration::ZERO } else { OFFLINE_TIMEOUT };
        let (events, prefix) = released(&mut self.released, self.release, &self.pending_release, events);
        let sent = processor.send(span, events, patience);
        let delivered = sent == Sent::Out;
        if self.release {
            if delivered {
                self.pending_release.hear(&events[..prefix], true);
                self.pending_release.retire(&events[prefix..]);
                self.release = !self.pending_release.is_empty();
            }
            self.sounding.hear(&events[prefix..], delivered);
        } else {
            self.sounding.hear(events, delivered);
        }
        if deadline.is_some() {
            self.sent_at = match sent {
                Sent::Out => Some(crate::clock::now()),
                Sent::Refused => {
                    self.busy += 1;
                    None
                }
                Sent::Unsupported => None,
            };
        }
        if sent == Sent::Refused {
            self.missed += 1;
            if self.instrument {
                span.fill(0.0);
            }
        }
        sent
    }

    /// Waits for the block handed over with [`PluginSlot::send`] until `deadline` and puts the
    /// result in `span`; a miss passes the sound through, or is silent for an instrument.
    /// Returns whether it was answered.
    pub(crate) fn finish(&mut self, span: &mut [f32], deadline: Option<Instant>) -> bool {
        let sent_at = deadline.is_some().then(|| self.sent_at.take()).flatten();
        let timeout = deadline.map_or(OFFLINE_TIMEOUT, |d| d.saturating_duration_since(crate::clock::now()));
        let answered = self.processor.as_mut().is_some_and(|processor| processor.wait(span, timeout));
        if let Some(sent_at) = sent_at
            && answered
        {
            self.longest_us = self.longest_us.max(u32::try_from(sent_at.elapsed().as_micros()).unwrap_or(u32::MAX));
        }
        if !answered {
            if self.processor.is_some() {
                self.missed += 1;
            }
            if self.instrument {
                span.fill(0.0);
            }
        }
        answered
    }

    /// Whether the answer to the block handed over with [`PluginSlot::send`] is in, waiting at
    /// most until `until` ([`PluginProcessor::poll`]); true without a processor, as there is
    /// nothing to wait for. Never allocates.
    pub(crate) fn poll(&mut self, until: Instant) -> bool {
        self.processor.as_mut().is_none_or(|processor| processor.poll(until))
    }

    /// Its block out, or with `behind` the block it was late with, to wait for together with
    /// others' ([`PluginProcessor::watch`]). Never allocates.
    pub(crate) fn watch(&self, behind: bool) -> Option<suhina_ipc::Watch<'_>> {
        let processor = self.processor.as_ref()?;
        if behind { processor.watch_ready() } else { processor.watch() }
    }

    /// Whether a block can go to the plug-in now, waiting at most until `until` for one it was
    /// late with ([`PluginProcessor::ready`]); true when disabled or without a processor, as
    /// nothing will be sent. Never allocates.
    pub(crate) fn ready(&mut self, until: Instant) -> bool {
        !self.enabled || self.processor.as_mut().is_none_or(|processor| processor.ready(until))
    }

    /// Whether it has parameter events for the block's frames `from..to`, without handing them
    /// over. Never allocates.
    pub(crate) fn has_params(&mut self, from: usize, to: usize) -> bool {
        self.enabled && !self.params.span(from, to).is_empty()
    }

    /// Hands the plug-in the key (sidechain) for the block it is handed next. Never allocates.
    pub(crate) fn set_key(&mut self, key: &[f32]) {
        self.keyed = true;
        if let Some(processor) = self.processor.as_mut() {
            processor.set_key(key);
        }
    }

    /// Where the plug-in runs, when it is enabled and can take part in a joint round trip now.
    pub(crate) fn joint(&self) -> Option<Joint> {
        // A block that starts with releases is this plug-in's alone: a joint block carries the
        // same events to every plug-in in it.
        if !self.enabled || self.keyed || self.release {
            return None;
        }
        self.processor.as_ref()?.joint()
    }

    /// [`PluginSlot::send`] for a joint block that `followers` run after this plug-in
    /// ([`PluginProcessor::send_joint`]). [`Sent::Unsupported`]: nothing was sent, and the
    /// plug-ins run on their own.
    pub(crate) fn send_joint(
        &mut self,
        span: &mut [f32],
        events: &[(usize, NoteEvent)],
        followers: &[u32],
        deadline: Option<Instant>,
    ) -> Sent {
        if !self.enabled || span.is_empty() {
            return Sent::Unsupported;
        }
        let Some(processor) = self.processor.as_mut() else { return Sent::Unsupported };
        let patience = if deadline.is_some() { Duration::ZERO } else { OFFLINE_TIMEOUT };
        let sent = processor.send_joint(span, events, followers, patience);
        if sent != Sent::Unsupported {
            self.sounding.hear(events, sent == Sent::Out);
        }
        // The lead slot's round trip is recorded as a plain one's is: the wait that follows is
        // timed (`finish`), and a refused one counts as busy.
        if deadline.is_some() {
            self.sent_at = match sent {
                Sent::Out => Some(crate::clock::now()),
                Sent::Refused => {
                    self.busy += 1;
                    None
                }
                Sent::Unsupported => None,
            };
        }
        if sent == Sent::Refused {
            self.missed += 1;
            if self.instrument {
                span.fill(0.0);
            }
        }
        sent
    }

    /// Takes in how a joint block it followed in went: one that was not answered is a miss for
    /// it too, so the sound passes it, or it is silent for an instrument, as when every plug-in
    /// of the joint block misses on its own.
    pub(crate) fn followed(&mut self, span: &mut [f32], events: &[(usize, NoteEvent)], how: Followed) {
        self.sounding.hear(events, how != Followed::Refused);
        if let Some(processor) = self.processor.as_mut() {
            processor.followed(events, how);
        }
        if how != Followed::Answered {
            self.missed += 1;
            if self.instrument {
                span.fill(0.0);
            }
        }
    }
}

/// A delay line for latency compensation: interleaved stereo, `frames` long, allocated when it
/// is made.
pub(crate) struct Delay {
    buffer: Vec<f32>,
    at: usize,
}

impl Delay {
    /// Silences what it holds, so nothing that went in before comes out. Never allocates.
    pub(crate) fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.at = 0;
    }

    pub(crate) fn new(frames: usize) -> Self {
        Self { buffer: vec![0.0; frames * 2], at: 0 }
    }

    /// Delays `samples` (interleaved stereo) in place. Never allocates.
    pub(crate) fn run(&mut self, samples: &mut [f32]) {
        if self.buffer.is_empty() {
            return;
        }
        for frame in samples.as_chunks_mut::<2>().0 {
            if let Some(stored) =
                self.buffer.get_mut(self.at..self.at + 2).and_then(|s| <&mut [f32; 2]>::try_from(s).ok())
            {
                std::mem::swap(stored, frame);
            }
            self.at += 2;
            if self.at >= self.buffer.len() {
                self.at = 0;
            }
        }
    }

    /// Puts `sound` of each of its frames, the next to come out first, in place of what it
    /// holds. Never allocates.
    pub(crate) fn fill(&mut self, sound: impl Fn(usize) -> [f32; 2]) {
        self.at = 0;
        for (frame, stored) in self.buffer.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            *stored = sound(frame);
        }
    }

    /// How many frames it delays by.
    pub(crate) fn frames(&self) -> usize {
        self.buffer.len() / 2
    }

    /// Takes over what `old` holds when it is as long, so a graph swap that keeps the delay
    /// does not drop the sound in it. Never allocates.
    pub(crate) fn adopt(&mut self, old: &mut Delay) {
        if old.buffer.len() == self.buffer.len() {
            std::mem::swap(&mut self.buffer, &mut old.buffer);
            self.at = old.at;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use suhina_model::Device;

    fn plug(kind: DeviceKind) -> Device {
        Device::new("P", kind)
    }

    #[test]
    fn keys_follow_the_plug_in_not_its_position() {
        let vst3 = DeviceKind::Vst3 { id: "ABC".into() };
        let key = |channel: u32, kind: &DeviceKind, id: u32, nth: u32| {
            plugin_key(ChannelId(channel), kind, suhina_model::DeviceId(id), nth)
        };
        let a = key(1, &vst3, 5, 0);
        assert!(a.is_some());
        assert_eq!(a, key(1, &vst3, 5, 3), "an id makes the place irrelevant");
        assert_ne!(a, key(1, &vst3, 6, 0));
        assert_ne!(a, key(2, &vst3, 5, 0));
        assert_ne!(a, key(1, &DeviceKind::Clap { id: "ABC".into() }, 5, 0));
        assert_ne!(key(1, &vst3, 0, 0), key(1, &vst3, 0, 1), "without an id, by place");
        assert_ne!(key(1, &vst3, 0, 1), key(1, &vst3, 1, 0), "an id is never taken for a place");
        assert_eq!(key(1, &DeviceKind::Builtin("utility".into()), 5, 0), None);
        let vst2 = |inputs| key(1, &DeviceKind::Vst2 { id: 7, inputs }, 5, 0);
        assert_ne!(vst2(Some(suhina_model::Vst2Inputs::Mono)), vst2(Some(suhina_model::Vst2Inputs::Stereo)));

        let mut project = crate::chain_tests::empty_project();
        let with_id = |kind: DeviceKind, id: u32| Device { id: suhina_model::DeviceId(id), ..plug(kind) };
        project.channels[0].devices = vec![
            with_id(vst3.clone(), 1),
            with_id(DeviceKind::Builtin("utility".into()), 2),
            with_id(vst3.clone(), 3),
            with_id(DeviceKind::Vst2 { id: 7, inputs: None }, 4),
        ];
        let found = plugin_devices(&project);
        assert_eq!(found.iter().map(|d| d.position).collect::<Vec<_>>(), [0, 2, 3]);
        assert_eq!(Some(found[1].key), key(1, &vst3, 3, 0));
        // A device added in front of them changes no key.
        project.channels[0].devices.insert(0, with_id(DeviceKind::Builtin("utility".into()), 5));
        let after: Vec<u64> = plugin_devices(&project).iter().map(|d| d.key).collect();
        assert_eq!(after, found.iter().map(|d| d.key).collect::<Vec<_>>());
        // The first of the two identical plug-ins is removed: the second keeps its own key, so
        // its own process, not the removed one's.
        project.channels[0].devices.remove(1);
        let after: Vec<u64> = plugin_devices(&project).iter().map(|d| d.key).collect();
        assert_eq!(after, [found[1].key, found[2].key]);
    }

    #[test]
    fn a_plug_in_keeps_its_key_when_it_moves_into_a_device_group() {
        use suhina_model::{Branch, DeviceGroup};
        let vst3 = DeviceKind::Vst3 { id: "ABC".into() };
        let mut project = crate::chain_tests::empty_project();
        project.channels[0].devices =
            vec![plug(vst3.clone()), plug(vst3.clone()), plug(DeviceKind::Clap { id: "c".into() })];
        let before: Vec<u64> = plugin_devices(&project).iter().map(|d| d.key).collect();
        // The second VST3 and the CLAP go into a group of two branches after the first VST3.
        let (first, second, clap) = (plug(vst3.clone()), plug(vst3), plug(DeviceKind::Clap { id: "c".into() }));
        let branches = vec![
            Branch { devices: vec![second], ..Branch::new("A") },
            Branch { devices: vec![clap], ..Branch::new("B") },
        ];
        project.channels[0].devices = vec![first, Device::group("G", DeviceGroup::with_branches(branches))];
        let found = plugin_devices(&project);
        assert_eq!(found.iter().map(|d| d.key).collect::<Vec<_>>(), before);
        assert_eq!(found.iter().map(|d| d.path.clone()).collect::<Vec<_>>(), [vec![0], vec![1, 0, 0], vec![1, 1, 0]]);
        assert_eq!(found.iter().map(|d| d.position).collect::<Vec<_>>(), [0, 1, 1]);
    }

    #[test]
    fn a_delay_line_delays_and_carries_over() {
        let mut delay = Delay::new(2);
        let mut block = [1.0, -1.0, 2.0, -2.0, 3.0, -3.0];
        delay.run(&mut block);
        assert_eq!(block, [0.0, 0.0, 0.0, 0.0, 1.0, -1.0]);
        let mut fresh = Delay::new(2);
        fresh.adopt(&mut delay);
        let mut next = [0.0; 4];
        fresh.run(&mut next);
        assert_eq!(next, [2.0, -2.0, 3.0, -3.0]);
        let mut none = Delay::new(0);
        let mut same = [5.0, 6.0];
        none.run(&mut same);
        assert_eq!(same, [5.0, 6.0]);
    }
}
