// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Device chains on tracks (ADR 0004 › 9).
//!
//! A track whose channel holds built-in effects and instruments gets a [`Chain`]: everything the track plays in
//! a block (its sine voices, audio clips, launched clips) is summed into the chain's buffer
//! instead of the output, the devices run over it in order, and only then do the track's pan
//! and volume apply. When the first device is an instrument, the track's notes go to it as
//! [`NoteEvent`]s instead of starting sine voices; the chain runs in pieces split at each event,
//! so a note lands on its frame. A track without devices is mixed straight into the output, as
//! before. MIDI effects before the instrument change those events on the way: each takes the
//! block's events and hands on what it makes of them ([`Device::process_events`]). Before the
//! first note of a clip whose scale differs from the last one sent, the chain sends the clip's
//! scale ([`NoteEvent::Scale`]) for the MIDI effects that follow it.
//!
//! A plug-in device takes a [`PluginSlot`] in the chain (ADR 0006): it gets the block's events
//! with their frames and runs once per block, so the devices run one after another over the
//! whole block, each split at the events, rather than piece by piece. The output is the same
//! for built-in effects and instruments, which only ever see their own input.
//!
//! Consecutive plug-ins that run in the same host process run as one: the first takes the
//! block with the others named after it, and the host runs them all in one round trip
//! ([`PluginProcessor::send_joint`], ADR 0006 decision 2). A disabled plug-in between them is
//! passed over; a built-in device, or a plug-in in another process or not running, ends the run.
//!
//! A group track whose channel holds devices is a bus (see `buses`): the chains of the tracks
//! that play into it add their output to its buffer instead of the output, and its devices run
//! over the sum.

use std::time::{Duration, Instant};

use suhina_device_api::{Device, MusicalScale, NoteEvent, NoteInstanceEvent, NoteInstanceId, ProcessContext};
use suhina_model::{DeviceId, Project, TrackId};

use crate::automation::{DeviceLanes, MixLanes};
use crate::plugin::{
    Delay, Followed, MAX_JOINED, OFFLINE_TIMEOUT, PluginProcessor, PluginSlot, Plugins, Sent, plugin_devices,
};
use crate::scope;
use crate::sends::SendOut;
use crate::sine::{self, SineTones};
use crate::spectrum;

pub(crate) mod mpe;

/// The most frames one block of a chain holds; the renderer splits longer blocks.
pub(crate) const MAX_BLOCK: usize = 1024;
/// Events a chain keeps for one block before it runs up to the frame it has reached.
const MAX_PENDING: usize = 256;
/// The most notes other tracks' MIDI outputs hold on one chain at once.
pub(crate) const MAX_ROUTED_HOLDS: usize = 512;

/// A note another track's MIDI output holds on a chain: the sender, the channel (0 to 15) and
/// the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RoutedHold {
    pub(crate) sender: TrackId,
    pub(crate) channel: u8,
    pub(crate) key: u8,
}
/// The sustain pedal's MIDI controller number.
const SUSTAIN_PEDAL: u8 = 64;

const NOT_HELD: u64 = u64::MAX;

#[derive(Clone, Copy)]
struct LiveInstance {
    id: NoteInstanceId,
    key: u8,
    native: bool,
    released: bool,
}
/// Gain of a centered track at unity volume, which the sources of a chain track are mixed at
/// (see `track_gains`); the track's real gains apply after the chain, divided by this.
pub(crate) const CHAIN_INPUT_GAIN: f32 = 0.25;

/// One device of a chain: built in, or a plug-in in a host process. A plug-in's slot is kept
/// inline, larger than the others: chains hold a few slots each, built off the audio thread, and
/// the audio thread reaches a plug-in's state without another pointer.
#[allow(clippy::large_enum_variant)]
pub(crate) enum DeviceSlot {
    Device(Box<dyn Device>),
    /// A built-in MIDI effect: it changes the chain's events, not its sound.
    MidiDevice(Box<dyn Device>),
    Plugin(PluginSlot),
    /// A device group: branches of slots summed (`docs/spec/device-groups.md`).
    Group(Box<crate::group::GroupSlot>),
}

pub(crate) struct Chain {
    pub(crate) track: TrackId,
    /// The launcher column of the track, or `NO_COLUMN`.
    pub(crate) column: u32,
    slots: Vec<DeviceSlot>,
    /// The slots of the plug-ins inside a switched-off group ([`SlotFactory::device`]), which
    /// never run: a processor keeps its slot, with what it was sent, while the group is off, and
    /// moves to its running slot once the group is on again, as from any other slot.
    ///
    /// [`SlotFactory::device`]: crate::slot_factory::SlotFactory::device
    kept: Vec<DeviceSlot>,
    /// Each device's index among the channel's devices in the project (disabled built-in,
    /// unknown and missing devices have no place in the chain).
    positions: Vec<usize>,
    /// What each slot runs (a built-in's id with its file or sample, a plug-in's key, a graph's
    /// hash), so a graph swap can tell whether a new chain holds the same devices as an old one.
    ids: Vec<String>,
    /// Each slot's device id in the project (#763 › 1), [`DeviceId::NONE`] for the sine tones
    /// and a device without one: a graph swap keeps a running device that has the same id and
    /// runs the same thing, wherever it now is in the chain.
    device_ids: Vec<DeviceId>,
    sample_slices: Vec<Option<std::sync::Arc<[f64]>>>,
    sample_edits: Vec<Option<std::sync::Arc<suhina_device_api::sample_edits::SampleEdits>>>,
    /// Every parameter's value from the project (its default when the project has none), per
    /// device.
    params: Vec<Vec<f64>>,
    pub(crate) instrument: bool,
    /// Its instrument is the sine tones the chain adds itself after MIDI effects, the track having
    /// no instrument of its own: heard only while the renderer plays the implicit tones (#1384).
    pub(crate) implicit_tones: bool,
    /// The renderer does not play the implicit tones now: such a chain takes no notes.
    pub(crate) tones_off: bool,
    /// The delay its devices add together, in frames.
    pub(crate) latency: u32,
    /// How late the sound coming into it is, in frames: 0 for a track's own sources, the latest
    /// of the chains that feed a bus or a return (set with the latency compensation). Its
    /// plug-ins are told the song position of the sound they get ([`PluginSlot::song_delay`]).
    pub(crate) input_latency: u32,
    /// Latency compensation: delays the chain's output so that it lines up with the chain with
    /// the most latency (set by the graph once every chain is built).
    pub(crate) delay: Delay,
    /// The track's gains after the chain.
    post: (f32, f32),
    /// The source channel's own post-fader gain, before downstream output gains.
    key_post: (f32, f32),
    /// The channel's volume `post` was built with, when a live volume may scale it: `None` for
    /// a bus or an automated volume (those take a new graph).
    pub(crate) built_volume: Option<f64>,
    /// The channel's volume `post` was built with, a bus's too, unless a lane carries it: what the next
    /// graph's chain takes up its own from ([`Chain::glide_from`]).
    pub(crate) level: Option<f64>,
    /// The pan it was built at, when its pan is applied live ([`Chain::set_live_pan`]): its gains
    /// and its post-fader sends' are then built centered and [`Chain::pan`] carries the pan. None
    /// for a bus (a group's pan does not apply) or a track with mix lanes, whose gains hold it.
    pub(crate) built_pan: Option<f64>,
    /// The pan's equal-power factors on the left and right gains (1 and 1 centered), smoothed like
    /// a fader as a live pan turns them; 1 and 1 without a live pan.
    pub(crate) pan: (LiveVolume, LiveVolume),
    /// A fader move since the graph was built, as a factor on `post`, its cue and its post-fader
    /// sends, smoothed like a fader in OSS hosts (a one-pole low pass at about 25 Hz).
    pub(crate) live: LiveVolume,
    /// The crossfader side this chain is on, when its own assign applies here; `None` for a
    /// chain the crossfader does not scale (the main channel, or a track inside an assigned
    /// group, whose group carries the assign).
    pub(crate) crossfade_assign: Option<suhina_model::CrossfadeAssign>,
    /// The crossfader's equal-power gain for this chain, smoothed like a fader.
    pub(crate) crossfade: LiveVolume,
    /// The lanes of its built-in devices' parameters.
    device_lanes: DeviceLanes,
    /// Its LFO parameter modulation plan, read at the same frames as the lanes.
    modulation: crate::modulation::Modulation,
    /// Whether this block's modulation plan has been made.
    modulated: bool,
    /// The lanes of the track's mixer, which scale `post` frame by frame (#395).
    pub(crate) mix: Option<MixLanes>,
    /// The index of the bus chain this chain's output goes into, or `None` for the output. Bus
    /// chains come after the chains that feed them, so they run after them in a block.
    pub(crate) target: Option<usize>,
    /// Some chain plays into this one (a group bus, a return, Main). Set with `target`.
    pub(crate) is_bus: bool,
    /// When in a block it runs: after the chains that play into it (#1261), and with how much
    /// of the deadline (see [`crate::sends::Turn`]).
    pub(crate) turn: crate::sends::Turn,
    /// Blocks it came back from a render worker after their deadline (ADR 0038 › 3): what
    /// waiting for it cost, counted for its track.
    pub(crate) missed_blocks: u64,
    /// What it adds to its bus or the output and to the cue bus, staged when it is done
    /// ([`Chain::stage`]) and added in chain order, so a sum never depends on which plug-in
    /// answered first.
    pub(crate) staged: crate::sends::Staged,
    /// The track's cue is on: its output after the chain is also added to the cue bus, at
    /// these gains (its own channel's volume and pan, divided by `CHAIN_INPUT_GAIN`).
    pub(crate) cue: Option<(f32, f32)>,
    /// The returns this chain sends to (see `sends`), each after its devices.
    pub(crate) sends: Vec<SendOut>,
    /// What the sends an edit took away left at this chain's input, faded out ([`crate::sends::join`]).
    pub(crate) leaving: crate::sends::Leaving,
    /// What a send reads through its delay line; empty without sends.
    pub(crate) scratch: Vec<f32>,
    pub(crate) buffer: Vec<f32>,
    pending: Vec<(usize, NoteEvent)>,
    live_instances: [Option<LiveInstance>; 256],
    /// The pending events with their frames counted from the start of the span a plug-in runs.
    span_events: Vec<(usize, NoteEvent)>,
    midi_scratch: Vec<(usize, NoteEvent)>,
    /// The current block's: when plug-ins must have answered (`None` offline), and the
    /// transport.
    deadline: Option<Instant>,
    context: ProcessContext,
    /// The sample rate its devices were prepared for, which turns a span's first frame into its
    /// song position.
    pub(crate) sample_rate: f64,
    /// Frames of the current block the devices have run over.
    done: usize,
    /// When the block runs in stages with other chains ([`Chain::advance`]): the next slot to
    /// run, and the plug-in slot whose block is out, if one is.
    stage: usize,
    waiting: Option<usize>,
    /// When the waiting slot's block went out, for an offline render's patience.
    sent_at: Option<Instant>,
    /// The plug-in slot that is waited for to finish a block it was late with before this
    /// block goes to it (#506); `waiting` names it too while it is.
    behind: Option<usize>,
    /// The plug-in slot that has been waited for that way in this block: it gets the block now,
    /// or has it refused once the deadline is over, without being waited for again.
    caught_up: Option<usize>,
    /// The plug-ins that follow the waiting one in its joint block.
    joined: Joined,
    /// Per key, the renderer frame its note ends at, or `NOT_HELD`.
    held: [u64; 128],
    /// The notes other tracks' MIDI outputs hold on it (`docs/spec/midi-output.md`), each by
    /// sender, channel and key: kept apart from `held`, so the track's own clips, its loop's
    /// wrap and the other tracks sending to it never end those notes. At most
    /// [`MAX_ROUTED_HOLDS`]; made with room for them, so it never allocates.
    routed: Vec<RoutedHold>,
    next_off: u64,
    /// Per key (a bit each), whether its held note is an arrangement note (#916).
    arranged: u128,
    /// The scale last sent to the devices ([`Chain::set_scale`]); `None` before the first.
    scale: Option<Option<MusicalScale>>,
    /// Its notes as MPE on member channels, for a plug-in instrument ([`mpe`]).
    pub(crate) mpe: mpe::MpeOut,
    /// The meter monitor's spectrum rings, given when the graph is installed on the renderer
    /// that owns the monitor: the chain captures its watched devices' output into them on
    /// every path that runs its devices (`advance`, the event overflow's flush and
    /// `complete`'s rest). `None` while there is no monitor — a source render, a test.
    pub(crate) spectrum: Option<std::sync::Arc<spectrum::Spectrum>>,
    /// The meter monitor's LFO scope rings, installed beside the spectrum rings.
    pub(crate) scope: Option<std::sync::Arc<scope::ScopeMonitor>>,
    /// When its first slots are the channel's clip hosts, the ARA plug-ins its clips play through
    /// (ADR 0033 › 2, #990, amendment: several ARA plug-ins on a track): what scales each host's
    /// output frame by frame, their sum, and the other clips' sound, added after them.
    pub(crate) ara: Option<AraHost>,
    /// The keys (sidechains) its devices read, each from a chain's tap point
    /// (`docs/spec/sidechain.md` › Engine); empty for almost every chain.
    pub(crate) key_reads: Vec<KeyRead>,
    /// The chains that read a key from this one: each waits for it in a block.
    pub(crate) key_readers: Vec<usize>,
    /// The chains this one's MIDI output plays (`docs/spec/midi-output.md`), each with the MIDI
    /// channel its track's input listens to (`None`: every channel): each waits for it in a
    /// block, and takes its notes as it starts ([`crate::sends`]).
    pub(crate) midi_readers: Vec<(usize, Option<u8>)>,
    /// A frozen track's chain plays its file here instead of running devices
    /// (`docs/spec/track-freeze.md` › The player); its slots are empty then.
    pub(crate) frozen: Option<crate::frozen::FrozenPlayer>,
    /// Its signal at each tap point another chain reads ([`tap_index`]): empty unless read,
    /// else `MAX_BLOCK` frames of interleaved stereo, filled as the block runs.
    pub(crate) taps: [Vec<f32>; 3],
    /// The track's MIDI output (`docs/spec/midi-output.md`): the buffer its tap fills and where
    /// the renderer sends what it holds; `None` for a track without one.
    pub(crate) midi_out: Option<crate::midi_out::ChainMidiOut>,
}

/// A key a slot of a chain reads (`docs/spec/sidechain.md` › Engine): the slot, the chain it
/// reads and at which tap point, its gain, the delay that lines it up with the reader's own input,
/// and the block's key after both. Made with the graph; never allocates on the audio thread.
pub(crate) struct KeyRead {
    pub(crate) slot: usize,
    pub(crate) source: usize,
    pub(crate) tap: suhina_model::TapPoint,
    pub(crate) gain: f32,
    pub(crate) delay: Delay,
    pub(crate) buffer: Vec<f32>,
}

impl KeyRead {
    pub(crate) fn new(slot: usize, source: usize, tap: suhina_model::TapPoint, gain: f32, delay: usize) -> Self {
        Self { slot, source, tap, gain, delay: Delay::new(delay), buffer: vec![0.0; MAX_BLOCK * 2] }
    }

    /// Takes the block's key from `source` (the tap point's frames): delayed, then at its gain.
    pub(crate) fn take(&mut self, source: &[f32], frames: usize) {
        let end = (frames.min(MAX_BLOCK) * 2).min(self.buffer.len());
        let Some(buffer) = self.buffer.get_mut(..end) else { return };
        match source.get(..end) {
            Some(source) => buffer.copy_from_slice(source),
            None => buffer.fill(0.0),
        }
        self.delay.run(buffer);
        if self.gain != 1.0 {
            for sample in buffer.iter_mut() {
                *sample *= self.gain;
            }
        }
    }
}

/// Where a tap point's signal is kept in [`Chain::taps`].
pub(crate) fn tap_index(tap: suhina_model::TapPoint) -> usize {
    match tap {
        suhina_model::TapPoint::PreFx => 0,
        suhina_model::TapPoint::PostFx => 1,
        suhina_model::TapPoint::PostFader => 2,
    }
}

/// A chain's clip hosts' buffers (#990, ADR 0033 › Amendment: several ARA plug-ins on a track):
/// for each host, the chain's first slots in order, `env`, the gains its output takes frame by
/// frame (its playing ARA clip's gain and fades; zero elsewhere during playback); `align`, the
/// delay that lines its output up with the other hosts' parallel outputs; `sum`, the hosts'
/// scaled, aligned outputs so far; and `bypass`, the sound of the track's other clips, which go
/// through none of them, delayed to the same parallel stage latency (`bypass_delay`). All
/// interleaved stereo, a block long.
pub(crate) struct AraHost {
    env: Vec<Vec<f32>>,
    sum: Vec<f32>,
    bypass: Vec<f32>,
    align: Vec<Delay>,
    bypass_delay: Delay,
    /// The parallel stage latency, in frames: host output and bypass sound are this late.
    latency: u32,
    /// Each host's plug-in key and reported latency, in slot order: a graph swap keeps the
    /// alignment delays only while this layout stays the same.
    layout: Vec<(u64, u32)>,
}

impl AraHost {
    fn new(align: Vec<u32>, bypass_delay: usize, latency: u32, layout: Vec<(u64, u32)>) -> Self {
        Self {
            env: (0..align.len()).map(|_| vec![1.0; MAX_BLOCK * 2]).collect(),
            sum: vec![0.0; MAX_BLOCK * 2],
            bypass: vec![0.0; MAX_BLOCK * 2],
            align: align.into_iter().map(|frames| Delay::new(frames as usize)).collect(),
            bypass_delay: Delay::new(bypass_delay),
            latency,
            layout,
        }
    }

    /// How many clip hosts lead the chain.
    pub(crate) fn hosts(&self) -> usize {
        self.env.len()
    }

    /// The parallel stage latency, in frames.
    pub(crate) fn latency(&self) -> u32 {
        self.latency
    }

    /// Takes the alignment delays of `old` when it has the same hosts, so a graph swap keeps
    /// their buffered audio; a changed host layout or latency starts them afresh.
    fn adopt(&mut self, old: &mut Self) {
        if self.layout != old.layout {
            return;
        }
        for (new, old) in self.align.iter_mut().zip(&mut old.align) {
            new.adopt(old);
        }
        self.bypass_delay.adopt(&mut old.bypass_delay);
    }
}

/// How many of the chain's first slots are the channel's clip hosts that play its ARA clips (#990):
/// plug-ins marked as clip hosts, leading the chain. A disabled host keeps its slot so the enabled
/// hosts after it still run; [`Chain::host_slot`] leaves it out, so its clips play as they are. A
/// missing plug-in has no slot.
fn host_slots(devices: &[suhina_model::Device], positions: &[usize], slots: &[DeviceSlot]) -> usize {
    slots
        .iter()
        .zip(positions)
        .take_while(|(slot, position)| {
            matches!(slot, DeviceSlot::Plugin(_)) && devices.get(**position).is_some_and(|d| d.clip_host)
        })
        .count()
}

/// Whether the chain's slot `index` is one of its clip hosts.
fn is_host(ara: &Option<AraHost>, index: usize) -> bool {
    ara.as_ref().is_some_and(|host| index < host.hosts())
}

/// After clip host `index` (the chain's slot `index`) has run over the block's frames `from..to`:
/// its output, delayed by its share of the parallel hosts' latency and scaled by its ARA clips'
/// gains and fades, is added to the hosts' sum, and the buffer is silent again for the next host,
/// which renders only its own clips; after the last host the buffer is the sum with the other
/// clips' sound, delayed to the same parallel latency, added (#990). Nothing for another slot.
/// Never allocates.
fn after_host(ara: &mut Option<AraHost>, buffer: &mut [f32], from: usize, to: usize, index: usize) {
    let Some(host) = ara else { return };
    let last = host.hosts().saturating_sub(1);
    let span = from * 2..to * 2;
    let AraHost { env, sum, bypass, align, bypass_delay, .. } = host;
    let (Some(out), Some(env), Some(sum), Some(bypass)) = (
        buffer.get_mut(span.clone()),
        env.get(index).and_then(|e| e.get(span.clone())),
        sum.get_mut(span.clone()),
        bypass.get_mut(span),
    ) else {
        return;
    };
    if let Some(delay) = align.get_mut(index) {
        delay.run(out);
    }
    for ((sample, gain), total) in out.iter().zip(env).zip(sum.iter_mut()) {
        *total += *sample * gain;
    }
    if index == last {
        bypass_delay.run(bypass);
        for ((sample, total), dry) in out.iter_mut().zip(sum.iter()).zip(bypass.iter()) {
            *sample = *total + *dry;
        }
    } else {
        out.fill(0.0);
    }
}

/// Whether a running built-in device, with the values of a new graph, still delays by what
/// `fresh` (the copy the graph was built and compensated with) delays: a device may decide its
/// delay when it is built, so the running one must not stay when the two differ, or the graph
/// would compensate a delay the sound no longer has (docs/spec/plugin-delay-compensation.md ›
/// Graph swaps). It must not stay either when the fresh copy was built otherwise (its
/// [`Device::build_key`]: an EQ's transform, which a delay of none does not tell apart from no
/// transform). A plug-in or a group follows its new delay itself. Never allocates.
pub(crate) fn keeps_latency(running: &DeviceSlot, fresh: &DeviceSlot) -> bool {
    match (running, fresh) {
        (
            DeviceSlot::Device(running) | DeviceSlot::MidiDevice(running),
            DeviceSlot::Device(fresh) | DeviceSlot::MidiDevice(fresh),
        ) => running.latency() == fresh.latency() && running.build_key() == fresh.build_key(),
        _ => true,
    }
}

/// The identity of built-in device `id` for graph swaps: a device that holds a file changes with
/// the file, so its identity carries the state's hash, the `.sd` devices' trick, and a model swap
/// rebuilds one device alone; a Sampler's carries its sample (#600). It carries the read of the
/// file too (`asset`'s address), so a file read again (at another rate, or after a rewrite) is a
/// new device and a swap does not keep the running one with the earlier read. A chain and the
/// groups in it give the same device the same identity.
pub(crate) fn device_identity(
    id: &str,
    stored: &suhina_model::Device,
    audio: &crate::AudioPool,
    devices: &dyn suhina_device_sdk::DeviceFactory,
    asset: Option<&suhina_device_sdk::DeviceAsset>,
) -> String {
    if devices.runs_a_file(id) {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        use std::hash::{Hash, Hasher};
        let hashed = match std::str::from_utf8(stored.state.as_deref().unwrap_or(&[])) {
            Ok(text) => {
                text.hash(&mut hasher);
                hasher.finish()
            }
            Err(_) => hasher.finish(),
        };
        let read = asset.map(|asset| std::ptr::from_ref(asset.data()).cast::<()>());
        format!("{id}:{hashed:016x}:{read:?}")
    } else {
        let source = stored.sample_file().map_or_else(
            || id.to_owned(),
            |file| {
                let source = audio.files.get(file).map(std::sync::Arc::as_ptr);
                format!("{id}:{file}:{source:?}")
            },
        );
        let source = if let Some(profile) = stored.instrument_modal_profile() {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            profile.hash(&mut hasher);
            format!("{source}:model:{:016x}", hasher.finish())
        } else {
            source
        };
        if let Some(continuation) = stored.instrument_continuation() {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            continuation.hash(&mut hasher);
            stored.instrument_continuation_morph().hash(&mut hasher);
            stored.instrument_hold_grains().hash(&mut hasher);
            format!("{source}:continuation:{:016x}", hasher.finish())
        } else {
            source
        }
    }
}

impl Chain {
    /// How many branch spans the groups in this chain have processed; test instrumentation.
    #[cfg(test)]
    pub(crate) fn processed_group_branches(&self) -> u64 {
        fn count(slots: &[DeviceSlot]) -> u64 {
            slots
                .iter()
                .map(|slot| match slot {
                    DeviceSlot::Group(group) => {
                        group.processed_branches()
                            + group.branches.iter().map(|branch| count(&branch.slots)).sum::<u64>()
                    }
                    _ => 0,
                })
                .sum()
        }
        count(&self.slots)
    }

    /// How many active branches preparation visited; test instrumentation.
    #[cfg(test)]
    pub(crate) fn visited_group_branches(&self) -> u64 {
        fn count(slots: &[DeviceSlot]) -> u64 {
            slots
                .iter()
                .map(|slot| match slot {
                    DeviceSlot::Group(group) => {
                        group.visited_branches() + group.branches.iter().map(|branch| count(&branch.slots)).sum::<u64>()
                    }
                    _ => 0,
                })
                .sum()
        }
        count(&self.slots)
    }

    /// Drops compensation audio left by the previous active period.
    pub(crate) fn clear_suspended_delays(&mut self) {
        self.delay.clear();
        if let Some(host) = self.ara.as_mut() {
            for delay in &mut host.align {
                delay.clear();
            }
            host.bypass_delay.clear();
        }
        for send in &mut self.sends {
            send.delay.clear();
        }
        for key in &mut self.key_reads {
            key.delay.clear();
        }
        for slot in &mut self.slots {
            match slot {
                DeviceSlot::Device(device) | DeviceSlot::MidiDevice(device) => device.reset(),
                DeviceSlot::Group(group) => group.clear_suspended_delays(),
                DeviceSlot::Plugin(_) => {}
            }
        }
    }

    /// The first device in the chain that has live values for its panel, with its position.
    pub(crate) fn readouts(&self, visit: &mut dyn FnMut(u64, [f32; suhina_device_api::MAX_READOUTS])) {
        crate::group::visit_readouts(&self.slots, &self.positions, crate::meters::READOUT_PATH, visit);
    }

    /// Hands `visit` the active sample read heads of every sample device, inside groups too,
    /// with the device's path key from `crate::meters::READOUT_PATH`. Never allocates.
    pub(crate) fn visit_sample_positions(&self, visit: &mut dyn FnMut(u64, [Option<f32>; 32])) {
        crate::group::visit_sample_positions(&self.slots, &self.positions, crate::meters::READOUT_PATH, visit);
    }

    /// The chain for `track` at `sample_rate`, or `None` when its channel holds no device
    /// Suhina can run (other DAWs' devices and plug-ins that are not installed pass the sound
    /// through). Plug-in devices take their processors from `plugins` (one without a processor
    /// yet gets a slot that waits for it). `post` is the track's gains. A file-backed device
    /// gets its file from `assets` by the path its state holds
    /// ([docs/spec/nam-amp-and-cab.md]). Allocates: call it off the audio thread.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
        project: &Project,
        audio: &crate::AudioPool,
        track: TrackId,
        column: u32,
        post: (f32, f32),
        sample_rate: u32,
        plugins: &mut Plugins,
        (assets, devices): (&crate::DeviceAssets, &dyn suhina_device_sdk::DeviceFactory),
    ) -> Option<Self> {
        // The main channel's chain is built for [`TrackId::MAIN`] (#687).
        let channel = project.channel_of_track(track)?;
        let keys = plugin_devices(project);
        let frames_per_beat = crate::tempo::frames_per_beat(project.transport.tempo_bpm, f64::from(sample_rate));
        let mut slots: Vec<DeviceSlot> = Vec::new();
        let mut positions = Vec::new();
        let mut ids = Vec::new();
        let mut device_ids = Vec::new();
        let mut params = Vec::new();
        let mut latencies: Vec<u32> = Vec::new();
        let mut device_lanes = DeviceLanes::none();
        let mut factory = crate::slot_factory::SlotFactory {
            sample_rate,
            audio,
            assets,
            devices,
            plugins: &mut *plugins,
            keys: &keys,
            channel: channel.id,
            frames_per_beat,
            kept: Vec::new(),
        };
        for (position, stored) in channel.devices.iter().enumerate() {
            let Some(built) = factory.device(stored, 0, &[position], (&mut device_lanes, slots.len())) else {
                continue;
            };
            slots.push(built.slot);
            positions.push(position);
            ids.push(built.id);
            device_ids.push(stored.id);
            params.push(built.values);
            latencies.push(built.latency);
        }
        crate::group::number_groups(&mut slots, &positions, &channel.devices, &mut 0);
        let mut instrument = slots.iter().any(crate::group::is_instrument);
        // A track that sends its notes out (`docs/spec/midi-output.md`) copies them at the end of
        // its MIDI effects, and takes them with a silent instrument when it has none.
        let routed =
            project.track(track).filter(|t| t.content.notes).and_then(|_| crate::midi_out::target_of(project, track));
        let channel_mute = channel.mute && !channel.solo;
        let midi_out = routed.map(|(to, channel)| {
            let tap = std::sync::Arc::new(crate::midi_out::TapBuffer::new());
            let at = slots.iter().take_while(|slot| matches!(slot, DeviceSlot::MidiDevice(_))).count();
            let device = crate::midi_out::MidiTap::new(std::sync::Arc::clone(&tap), channel);
            device_lanes.insert_slot(at);
            slots.insert(at, DeviceSlot::MidiDevice(Box::new(device)));
            positions.insert(at, usize::MAX);
            ids.insert(at, crate::midi_out::tap_identity());
            device_ids.insert(at, DeviceId::NONE);
            params.insert(at, Vec::new());
            latencies.insert(at, 0);
            if !instrument {
                device_lanes.insert_slot(at + 1);
                slots.insert(at + 1, DeviceSlot::Device(Box::new(crate::midi_out::SilentInstrument)));
                positions.insert(at + 1, usize::MAX);
                ids.insert(at + 1, crate::midi_out::SILENT_INFO.id.to_string());
                device_ids.insert(at + 1, DeviceId::NONE);
                params.insert(at + 1, Vec::new());
                latencies.insert(at + 1, 0);
                instrument = true;
            }
            // Its own mute stops what it sends; a solo elsewhere does not (midi-output.md).
            crate::midi_out::ChainMidiOut::new(tap, to, channel, channel_mute)
        });
        // MIDI effects with no instrument after them play the notes they change as the sine
        // tones the track would play without them (ADR 0004 › 14).
        let is_midi = |slot: &DeviceSlot| matches!(slot, DeviceSlot::MidiDevice(_));
        let mut implicit_tones = false;
        if !instrument && slots.iter().any(is_midi) {
            let at = slots.iter().take_while(|slot| is_midi(slot)).count();
            device_lanes.insert_slot(at);
            slots.insert(at, DeviceSlot::Device(Box::new(SineTones::new(sample_rate))));
            positions.insert(at, usize::MAX);
            ids.insert(at, sine::INFO.id.to_string());
            device_ids.insert(at, DeviceId::NONE);
            params.insert(at, Vec::new());
            latencies.insert(at, 0);
            instrument = true;
            implicit_tones = true;
        }
        // The channel's clip hosts lead the chain and render their clips in parallel (#990,
        // ADR 0033 › Amendment: several ARA plug-ins on a track). A disabled host keeps its slot
        // so the hosts after it still run; its own clips play as they are (`host_slot`). The
        // hosts do not delay each other's song position or add up their latencies: their
        // outputs are aligned to the longest one, and the rest of the chain hears that parallel
        // latency once, as does the bypass signal for clips that go past the hosts.
        let hosts = host_slots(&channel.devices, &positions, &slots);
        let host_latencies: Vec<u32> = latencies.iter().take(hosts).copied().collect();
        let host_layout: Vec<(u64, u32)> = slots
            .iter()
            .take(hosts)
            .zip(&host_latencies)
            .filter_map(|(slot, &latency)| match slot {
                DeviceSlot::Plugin(plugin) => Some((plugin.key, latency)),
                _ => None,
            })
            .collect();
        let cap = sample_rate.saturating_mul(crate::MAX_LATENCY_SECONDS);
        let (host_latency, host_align) = crate::group::compensation(host_latencies.iter().copied(), cap);
        let mut latency = host_latency;
        for (index, (slot, &slot_latency)) in slots.iter_mut().zip(&latencies).enumerate() {
            let before = if index < hosts { 0 } else { latency };
            if matches!(slot, DeviceSlot::Plugin(_)) {
                device_lanes.add_time(index);
            }
            set_song_delay(slot, before);
            device_lanes.delay_slot(index, before);
            if index >= hosts {
                latency = latency.saturating_add(slot_latency);
            }
        }
        let ara =
            (hosts > 0).then(|| AraHost::new(host_align, host_latency.min(cap) as usize, host_latency, host_layout));
        let crate::slot_factory::SlotFactory { kept, .. } = factory;
        let modulation = crate::modulation::Modulation::build(
            project,
            channel,
            &mut slots,
            &positions,
            &mut device_lanes,
            &plugins.param_info,
        );
        (!slots.is_empty() || !kept.is_empty()).then(|| Self {
            ara,
            track,
            column,
            slots,
            kept,
            sample_edits: positions
                .iter()
                .map(|&i| channel.devices.get(i).and_then(crate::assets::sample_edits))
                .collect(),
            sample_slices: positions
                .iter()
                .map(|&i| {
                    channel.devices.get(i).and_then(suhina_model::Device::sample_slices).map(std::sync::Arc::from)
                })
                .collect(),
            positions,
            ids,
            device_ids,
            params,
            instrument,
            implicit_tones,
            tones_off: false,
            latency,
            input_latency: 0,
            delay: Delay::new(0),
            post: (post.0 / CHAIN_INPUT_GAIN, post.1 / CHAIN_INPUT_GAIN),
            key_post: (post.0 / CHAIN_INPUT_GAIN, post.1 / CHAIN_INPUT_GAIN),
            device_lanes,
            modulation,
            modulated: false,
            mix: None,
            target: None,
            is_bus: false,
            turn: crate::sends::Turn::default(),
            staged: crate::sends::Staged::new(),
            cue: None,
            sends: Vec::new(),
            leaving: crate::sends::Leaving::default(),
            scratch: Vec::new(),
            buffer: vec![0.0; MAX_BLOCK * 2],
            pending: Vec::with_capacity(MAX_PENDING * 2),
            live_instances: [None; 256],
            span_events: Vec::with_capacity(MAX_PENDING * 2),
            midi_scratch: Vec::with_capacity(MAX_PENDING * 2),
            deadline: None,
            missed_blocks: 0,
            context: ProcessContext::default(),
            sample_rate: f64::from(sample_rate),
            done: 0,
            stage: 0,
            waiting: None,
            sent_at: None,
            behind: None,
            caught_up: None,
            joined: Joined::default(),
            held: [NOT_HELD; 128],
            routed: Vec::with_capacity(MAX_ROUTED_HOLDS),
            next_off: NOT_HELD,
            arranged: 0,
            scale: None,
            mpe: mpe::MpeOut::default(),
            spectrum: None,
            scope: None,
            built_volume: None,
            level: None,
            built_pan: None,
            pan: (LiveVolume::default(), LiveVolume::default()),
            live: LiveVolume::default(),
            crossfade_assign: None,
            crossfade: LiveVolume::default(),
            key_reads: Vec::new(),
            key_readers: Vec::new(),
            midi_readers: Vec::new(),
            frozen: None,
            taps: Default::default(),
            midi_out,
        })
    }

    /// A chain without devices for a track that plays into a bus, so its sound reaches the bus
    /// at its gains and with its share of latency compensation, at `sample_rate` (which its
    /// fader's smoothing follows). Allocates.
    pub(crate) fn passthrough(track: TrackId, column: u32, sample_rate: u32) -> Self {
        Self {
            ara: None,
            track,
            column,
            slots: Vec::new(),
            kept: Vec::new(),
            positions: Vec::new(),
            ids: Vec::new(),
            device_ids: Vec::new(),
            sample_slices: Vec::new(),
            sample_edits: Vec::new(),
            params: Vec::new(),
            instrument: false,
            implicit_tones: false,
            tones_off: false,
            latency: 0,
            input_latency: 0,
            delay: Delay::new(0),
            post: (1.0, 1.0),
            key_post: (1.0, 1.0),
            device_lanes: DeviceLanes::none(),
            modulation: crate::modulation::Modulation::none(),
            modulated: false,
            mix: None,
            target: None,
            is_bus: false,
            turn: crate::sends::Turn::default(),
            staged: crate::sends::Staged::new(),
            cue: None,
            sends: Vec::new(),
            leaving: crate::sends::Leaving::default(),
            scratch: Vec::new(),
            buffer: vec![0.0; MAX_BLOCK * 2],
            pending: Vec::new(),
            live_instances: [None; 256],
            span_events: Vec::new(),
            midi_scratch: Vec::new(),
            deadline: None,
            missed_blocks: 0,
            context: ProcessContext::default(),
            // No devices read it; the live volume's smoothing does.
            sample_rate: f64::from(sample_rate),
            done: 0,
            stage: 0,
            waiting: None,
            sent_at: None,
            behind: None,
            caught_up: None,
            joined: Joined::default(),
            held: [NOT_HELD; 128],
            routed: Vec::with_capacity(MAX_ROUTED_HOLDS),
            next_off: NOT_HELD,
            arranged: 0,
            scale: None,
            mpe: mpe::MpeOut::default(),
            spectrum: None,
            scope: None,
            built_volume: None,
            level: None,
            built_pan: None,
            pan: (LiveVolume::default(), LiveVolume::default()),
            live: LiveVolume::default(),
            crossfade_assign: None,
            crossfade: LiveVolume::default(),
            key_reads: Vec::new(),
            key_readers: Vec::new(),
            midi_readers: Vec::new(),
            frozen: None,
            taps: Default::default(),
            midi_out: None,
        }
    }

    /// The chain of a frozen track, which plays `audio` where its devices would run. Allocates.
    pub(crate) fn frozen(
        track: TrackId,
        column: u32,
        sample_rate: u32,
        audio: std::sync::Arc<crate::FrozenAudio>,
    ) -> Self {
        Self { frozen: Some(crate::frozen::FrozenPlayer::new(audio)), ..Self::passthrough(track, column, sample_rate) }
    }

    /// Puts a frozen track's block in the buffer, over whatever played into it. Never allocates.
    fn put_frozen(&mut self, frames: usize) {
        if let Some(frozen) = &self.frozen
            && let Some(buffer) = self.buffer.get_mut(..frames.min(MAX_BLOCK) * 2)
        {
            frozen.put(buffer);
        }
    }

    /// Fills the delays after a frozen track's player as if it had played up to arrangement frame
    /// `time` ([`crate::frozen::FrozenPlayer::prime`]). Never allocates.
    pub(crate) fn prime_frozen(&mut self, time: u64) {
        let Some(frozen) = &self.frozen else { return };
        frozen.prime(&mut self.delay, time);
        for send in &mut self.sends {
            frozen.prime(&mut send.delay, time);
        }
    }

    /// Takes a fader move to `volume` (the channel's linear volume, at most +6 dB) from the next
    /// block, smoothed; ignored without a [`Chain::built_volume`], and for a volume whose ratio to
    /// the built one is not a finite `f32`. Never allocates.
    pub(crate) fn set_live_volume(&mut self, volume: f64) {
        if let Some(built) = self.built_volume
            && volume.is_finite()
            && volume >= 0.0
            && let Some(ratio) = live_ratio(volume, built)
        {
            self.live.target = ratio;
        }
    }

    /// The gain built into `post` for what comes after this channel's own volume, on a chain whose pan
    /// is live (its gains are alike on both sides); `None` when it cannot be told or is silent.
    fn after(&self) -> Option<f32> {
        let level = self.level.filter(|v| *v > 0.0)? as f32;
        let after = self.built_pan.map(|_| self.post.0 / level)?;
        (after.is_finite() && after > 0.0).then_some(after)
    }

    /// Goes on from where the volume, the pan, the crossfader and the sends of `old`, the same track's
    /// chain in the graph this one's replaces, stand now: an edit that changes them with a new graph,
    /// such as an undo, moves them as a fader does instead of jumping. `main` is what the main fader
    /// glides by itself; with it `None` the chain now plays somewhere else, and only what is its own
    /// glides. Never allocates.
    pub(crate) fn glide_from(&mut self, old: &Chain, main: Option<f32>) {
        if let Some(from) = old.level.zip(self.level).and_then(|(was, is)| old.live.carried(was, is)) {
            self.live.start_at(from);
        }
        if old.built_pan.is_some() && self.built_pan.is_some() {
            self.pan.0.start_at(old.pan.0.now);
            self.pan.1.start_at(old.pan.1.now);
        }
        // The crossfader's gain, and with it the levels after this channel that are built into its
        // gains: a group's or a bus's with no chain of its own.
        let same_side = old.crossfade_assign == self.crossfade_assign;
        let after = match (main, old.after(), self.after()) {
            (Some(main), Some(was), Some(is)) if main > 0.0 => was / is / main,
            _ => 1.0,
        };
        if same_side && after.is_finite() {
            self.crossfade.start_at(old.crossfade.now * after);
        }
        for send in &mut self.sends {
            let same = |s: &&SendOut| s.track == send.track && s.post_fader == send.post_fader;
            if let Some(from) = old.sends.iter().find(same).and_then(|was| was.live.carried(was.level, send.level)) {
                send.live.start_at(from);
            }
        }
    }

    /// Sets the crossfader side this chain's own assign puts it on; `None` when the crossfader
    /// does not scale it (the main channel, or a track inside an assigned group).
    pub(crate) fn set_crossfade_assign(&mut self, assign: Option<suhina_model::CrossfadeAssign>, value: f64) {
        self.crossfade_assign = assign;
        self.crossfade = LiveVolume::fixed(crate::crossfade_gain(assign, value));
    }

    /// Takes the crossfader's move from the next block, smoothed; ignored when this chain has no
    /// own assign. Never allocates.
    pub(crate) fn set_live_crossfade(&mut self, value: f64) {
        if self.crossfade_assign.is_some() {
            self.crossfade.target = crate::crossfade_gain(self.crossfade_assign, value);
        }
    }

    /// Takes a pan knob's turn to `pan` (-1 to 1) from the next block, smoothed: the equal-power
    /// gains of the new pan against those it was built at; ignored without a
    /// [`Chain::built_pan`]. Never allocates.
    pub(crate) fn set_live_pan(&mut self, pan: f64) {
        if self.built_pan.is_none() || !pan.is_finite() {
            return;
        }
        let (left, right) = pan_factors(pan);
        self.pan.0.target = left;
        self.pan.1.target = right;
    }

    /// Builds the chain with its pan applied live from `pan`: its gains are centered.
    pub(crate) fn set_built_pan(&mut self, pan: f64) {
        let (left, right) = pan_factors(pan);
        self.built_pan = Some(pan);
        self.pan = (LiveVolume::fixed(left), LiveVolume::fixed(right));
    }

    /// Sets the gains applied after the devices: the track's gains up to where its sound goes.
    pub(crate) fn set_post(&mut self, post: (f32, f32)) {
        self.post = (post.0 / CHAIN_INPUT_GAIN, post.1 / CHAIN_INPUT_GAIN);
    }

    /// Sets the source's own fader gain for keys, excluding downstream output gains.
    pub(crate) fn set_key_post(&mut self, post: (f32, f32)) {
        self.key_post = (post.0 / CHAIN_INPUT_GAIN, post.1 / CHAIN_INPUT_GAIN);
    }

    /// Sets the gains the chain's output is added to the cue bus at, or `None` for no cue.
    /// The main chain's gain after its devices: the main volume itself, as its input is the mix
    /// at the level it plays at, not a track's sources at [`CHAIN_INPUT_GAIN`] (#687).
    pub(crate) fn set_main_post(&mut self, gain: f32) {
        self.post = (gain, gain);
        self.key_post = (gain, gain);
    }

    pub(crate) fn set_cue(&mut self, gains: Option<(f32, f32)>) {
        self.cue = gains.map(|(left, right)| (left / CHAIN_INPUT_GAIN, right / CHAIN_INPUT_GAIN));
    }

    /// Whether it runs devices (a passthrough chain has none).
    pub(crate) fn has_devices(&self) -> bool {
        !self.slots.is_empty()
    }

    /// The first `frames` frames of the buffer, for the chains that play into this bus to add
    /// their output to.
    pub(crate) fn input(&mut self, frames: usize) -> &mut [f32] {
        let end = (frames.min(MAX_BLOCK) * 2).min(self.buffer.len());
        self.buffer.get_mut(..end).unwrap_or_default()
    }

    /// Clears the buffer for a block of `frames` frames, whose plug-ins must answer by
    /// `deadline` (`None` offline). Events queued since the last block stay, at frame 0: a jump
    /// or a stop releases notes before the block begins, while `done` still counts the previous
    /// block, and a release left at that frame would come after the notes the new block starts.
    /// The slot of the device at `position` among the channel's top-level devices, if it runs.
    pub(crate) fn slot_of(&self, position: usize) -> Option<usize> {
        self.positions.iter().position(|&p| p == position)
    }

    /// Marks the plug-in at `slot` as one that reads a key, from the graph's first block: it then
    /// runs its blocks on its own, never in a joint round trip, where only the leader is handed
    /// its key and a keyed plug-in following another would hear none.
    pub(crate) fn mark_keyed(&mut self, slot: usize) {
        if let Some(DeviceSlot::Plugin(plugin)) = self.slots.get_mut(slot) {
            plugin.keyed = true;
        }
    }

    /// Keeps the chain's signal at `tap` each block, for a key another chain reads. Allocates.
    pub(crate) fn want_tap(&mut self, tap: suhina_model::TapPoint) {
        if let Some(buffer) = self.taps.get_mut(tap_index(tap))
            && buffer.is_empty()
        {
            *buffer = vec![0.0; MAX_BLOCK * 2];
        }
    }

    /// The block's signal at `tap`, as far as it has been kept (empty when nothing reads it).
    pub(crate) fn tap(&self, tap: suhina_model::TapPoint, frames: usize) -> &[f32] {
        let buffer = self.taps.get(tap_index(tap)).map_or(&[][..], Vec::as_slice);
        buffer.get(..(frames.min(MAX_BLOCK) * 2).min(buffer.len())).unwrap_or_default()
    }

    /// Keeps the block's signal before its devices (`PreFx`), when a key reads it: call it once
    /// its sources and its feeders' sound are in, before its devices run. Never allocates.
    pub(crate) fn keep_pre_fx(&mut self, frames: usize) {
        let end = frames.min(MAX_BLOCK) * 2;
        if let (Some(tap), Some(buffer)) =
            (self.taps.get_mut(tap_index(suhina_model::TapPoint::PreFx)), self.buffer.get(..end))
            && let Some(tap) = tap.get_mut(..end)
        {
            tap.copy_from_slice(buffer);
        }
    }

    /// Keeps the block's signal after its devices (`PostFx`) and after its fader, mute and pan
    /// (`PostFader`), when a key reads them: call it once its devices have run the block, before
    /// [`Chain::mix`] delays the buffer. Never allocates.
    pub(crate) fn keep_post(&mut self, frames: usize) {
        let end = frames.min(MAX_BLOCK) * 2;
        let Some(buffer) = self.buffer.get(..end) else { return };
        if let Some(tap) = self.taps.get_mut(tap_index(suhina_model::TapPoint::PostFx)).and_then(|t| t.get_mut(..end)) {
            tap.copy_from_slice(buffer);
        }
        let (gain_left, gain_right) = self.key_post;
        let (live, pan) = (self.live, self.pan);
        let mix = &self.mix;
        if let Some(tap) =
            self.taps.get_mut(tap_index(suhina_model::TapPoint::PostFader)).and_then(|t| t.get_mut(..end))
        {
            for (frame, ([l, r], [bl, br])) in
                tap.as_chunks_mut::<2>().0.iter_mut().zip(buffer.as_chunks::<2>().0).enumerate()
            {
                // The tap is taken before the compensation delay: the lanes at the fader.
                let (lane_left, lane_right) = mix.as_ref().map_or((1.0, 1.0), |m| m.fader_gains(frame));
                let fader = live.at(frame);
                *l = bl * gain_left * lane_left * fader * pan.0.at(frame);
                *r = br * gain_right * lane_right * fader * pan.1.at(frame);
            }
        }
    }

    pub(crate) fn begin(&mut self, frames: usize, deadline: Option<Instant>) {
        if let Some(buffer) = self.buffer.get_mut(..frames.min(MAX_BLOCK) * 2) {
            buffer.fill(0.0);
        }
        if let Some(host) = self.ara.as_mut() {
            let block = ..frames.min(MAX_BLOCK) * 2;
            for buffer in [&mut host.sum, &mut host.bypass] {
                if let Some(buffer) = buffer.get_mut(block) {
                    buffer.fill(0.0);
                }
            }
        }
        self.done = 0;
        self.modulated = false;
        self.device_lanes.clear_spans();
        for (frame, _) in &mut self.pending {
            *frame = 0;
        }
        self.stage = 0;
        self.waiting = None;
        self.sent_at = None;
        self.behind = None;
        self.caught_up = None;
        self.deadline = deadline;
    }

    /// Hands every running plug-in slot in this chain, including those in active group
    /// branches, to `visit`. Never allocates.
    fn visit_plugins_mut(&mut self, visit: &mut dyn FnMut(&mut PluginSlot)) {
        for slot in &mut self.slots {
            match slot {
                DeviceSlot::Plugin(plugin) => visit(plugin),
                DeviceSlot::Group(group) => group.visit_plugins_mut(visit),
                _ => {}
            }
        }
    }

    /// [`Self::visit_plugins_mut`], sharing the slots for reading.
    pub(crate) fn visit_plugins(&self, visit: &mut dyn FnMut(&PluginSlot)) {
        for slot in &self.slots {
            match slot {
                DeviceSlot::Plugin(plugin) => visit(plugin),
                DeviceSlot::Group(group) => group.visit_plugins(visit),
                _ => {}
            }
        }
    }

    /// Tells the chain's plug-ins where the song is as the block starts
    /// ([`PluginProcessor::transport`]): each the song of the sound it hears, as late as the
    /// chain's input and the devices before it, read from the blocks played
    /// ([`crate::plugin::SongHistory`]). Never allocates.
    pub(crate) fn transport(&mut self, songs: &crate::plugin::SongHistory) {
        let input = self.input_latency;
        self.visit_plugins_mut(&mut |slot| {
            if let Some(processor) = slot.processor.as_mut() {
                processor.transport(&songs.heard(input.saturating_add(slot.song_delay)));
            }
        });
    }

    /// Plans device automation and LFO modulation at the time represented by each device's
    /// input audio. Call after [`Chain::begin`], before any of the block runs or goes to a
    /// worker. Never allocates.
    pub(crate) fn automate(&mut self, songs: &crate::plugin::SongHistory, frames: usize, context: &ProcessContext) {
        let frames = frames.min(MAX_BLOCK);
        let input = self.input_latency;
        self.device_lanes.plan_delayed(songs, input, frames);
        // Modulation is planned after native automation lanes and before the plug-in slots plan
        // their events, so each slot sees both its base/lane values and this block's deltas.
        {
            let Self { modulation, device_lanes, slots, positions, sample_rate, .. } = self;
            modulation.plan(device_lanes, slots, positions, context, frames, *sample_rate);
            device_lanes.resolve_modulation();
        }
        self.modulated = true;
        // A switched-off plug-in (or one kept in a switched-off group) gets no block: its values
        // wait, and go to it once it is on again, instead of being planned for blocks it never runs.
        for slot in self.plugin_slots().filter(|slot| slot.enabled) {
            slot.params.plan_delayed(songs, input.saturating_add(slot.song_delay), frames);
        }
        for slot in &mut self.slots {
            if let DeviceSlot::Group(group) = slot {
                group.plan(songs, input, frames);
            }
        }
    }

    /// Fills the track's mixer gains for a block of `frames` frames at the time of the audio
    /// they scale, read from the blocks played: at the fader, as late as the chain's input and
    /// its devices; at the output, as late as that and the compensation delay after the fader
    /// (`docs/spec/plugin-delay-compensation.md` › Mixer automation). Never allocates.
    pub(crate) fn automate_mix(&mut self, songs: &crate::plugin::SongHistory, frames: usize) {
        let fader = self.input_latency.saturating_add(self.latency);
        let output = fader.saturating_add(u32::try_from(self.delay.frames()).unwrap_or(u32::MAX));
        if let Some(mix) = self.mix.as_mut() {
            mix.plan(songs, fader, output, frames.min(MAX_BLOCK));
        }
    }

    /// Runs the devices over the rest of the block as far as it can go without waiting, for
    /// chains that run their plug-ins at the same time: built-in effects and instruments and
    /// `.sd` devices run here, with the block's `context`; at the next plug-in that takes the
    /// block without waiting, the block is handed over and this returns true, for
    /// [`Chain::answered`] to tell when its answer is in and [`Chain::collect`] to take it, after
    /// which this goes on from there. Returns false once every device has run (a plug-in that
    /// cannot take a block that way runs as in [`Chain::complete`]).
    pub(crate) fn advance(&mut self, frames: usize, context: &ProcessContext) -> bool {
        self.context = *context;
        if self.waiting.is_some() {
            return true;
        }
        if !self.modulated {
            self.plan_modulation(context, frames);
            self.modulated = true;
        }
        self.put_frozen(frames);
        let to = frames.min(MAX_BLOCK);
        let capture = self.spectrum.as_deref().map(|spectrum| Capture {
            watched: spectrum.watched(self.track),
            spectrum,
            running: self.context.playing,
        });
        let scope_capture = self.scope.as_deref().map(|scope| scope::Capture::new(scope, self.track));
        let Self {
            slots,
            buffer,
            pending,
            span_events,
            midi_scratch,
            done,
            deadline,
            context,
            sample_rate,
            stage,
            waiting,
            device_lanes,
            joined,
            sent_at,
            behind,
            caught_up,
            positions,
            device_ids,
            ara,
            key_reads,
            ..
        } = self;
        let from = (*done).min(to);
        while *stage < slots.len() {
            let notes_ended = notes_ended(slots, *stage);
            let Some(slot) = slots.get_mut(*stage) else { break };
            let key = key_reads.iter().find(|k| k.slot == *stage).map(|k| k.buffer.as_slice());
            match slot {
                DeviceSlot::Device(device) => {
                    let run = (from, to, *sample_rate);
                    // The input spectrum, where a panel asks for it, before the device runs.
                    if let (Some(capture), Some(&position)) = (&capture, positions.get(*stage)) {
                        capture.append_input(position, buffer, from, to);
                    }
                    run_device_keyed(device, *stage, buffer, run, pending, device_lanes, context, key);
                    if let (Some(scope), Some(&position), Some(&device_id)) =
                        (&scope_capture, positions.get(*stage), device_ids.get(*stage))
                    {
                        scope.take(position, device_id, device.as_mut());
                    }
                    // The analyser hears the device's output, so its line shows what the
                    // device made of the sound (docs/spec/eq.md › The panel › The analyser).
                    // The watch is keyed by the device's position in the project, not its
                    // slot here: `build` omits a disabled device, and its slot then shifts.
                    // `get`, not an index: a slot whose position is missing (a slot `build`
                    // does not track) skips its capture, and the device itself still runs —
                    // the audio callback never panics (AGENTS.md rule 2).
                    if let (Some(capture), Some(&position)) = (&capture, positions.get(*stage)) {
                        capture.append(position, buffer, from, to);
                        capture.respond(position, device.as_ref());
                    }
                    *stage += 1;
                }
                DeviceSlot::Group(group) => {
                    let span = crate::group::Span {
                        from,
                        to,
                        context,
                        sample_rate: *sample_rate,
                        deadline: *deadline,
                        capture: capture.as_ref(),
                        scope: scope_capture.as_ref(),
                    };
                    group.begin(buffer, pending, &span);
                    if group.is_waiting() {
                        *waiting = Some(*stage);
                        return true;
                    }
                    group.finish(buffer, &span);
                    if group.is_waiting() {
                        *waiting = Some(*stage);
                        return true;
                    }
                    *stage += 1;
                }
                DeviceSlot::MidiDevice(device) => {
                    run_midi_device(
                        device,
                        *stage,
                        pending,
                        span_events,
                        midi_scratch,
                        device_lanes,
                        EventSpan { from, to, context },
                    );
                    std::mem::swap(pending, midi_scratch);
                    *stage += 1;
                }
                DeviceSlot::Plugin(plugin) => {
                    // A plug-in still at a block it was late with is waited for like an answer,
                    // until this block's deadline, while the other chains go on (#506).
                    if deadline.is_some() && *caught_up != Some(*stage) && !plugin.ready(crate::clock::now()) {
                        *behind = Some(*stage);
                        *waiting = Some(*stage);
                        return true;
                    }
                    let last = (to - from).saturating_sub(1);
                    span_events.clear();
                    if !notes_ended {
                        span_events
                            .extend(pending.iter().map(|&(at, event)| (at.saturating_sub(from).min(last), event)));
                    }
                    let Some(span) = buffer.get_mut(from * 2..to * 2) else {
                        *stage += 1;
                        continue;
                    };
                    let host = is_host(ara, *stage);
                    if let (Some(key), Some(DeviceSlot::Plugin(plugin))) = (key, slots.get_mut(*stage)) {
                        plugin.set_key(key.get(from * 2..to * 2).unwrap_or_default());
                    }
                    let (sent, next) =
                        send_plugins(slots, *stage, (from, to), span, span_events, *deadline, joined, host);
                    match sent {
                        Sent::Out => {
                            *waiting = Some(*stage);
                            *sent_at = Some(crate::clock::now());
                            return true;
                        }
                        // A miss already counted: running it again would count it twice.
                        Sent::Refused => {}
                        Sent::Unsupported => {
                            if let Some(DeviceSlot::Plugin(plugin)) = slots.get_mut(*stage) {
                                plugin.run(span, span_events, *deadline);
                            }
                        }
                    }
                    if host {
                        after_host(ara, buffer, from, to, *stage);
                    }
                    *stage = next;
                }
            }
        }
        pending.clear();
        *done = to;
        false
    }

    /// Whether a block [`Chain::advance`] handed over is out, waiting for its answer.
    pub(crate) fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// Whether [`Chain::collect`] can take the block out now without waiting: its plug-in has
    /// answered, or the time it is given is over (the block's deadline; offline,
    /// [`OFFLINE_TIMEOUT`] after it went out), and `collect` counts the miss. Waits for the
    /// answer at most until `until` (a time already past only looks). True when no block is
    /// out. For a plug-in that is waited for to finish a block it was late with, whether it has
    /// (or the deadline is over), so [`Chain::advance`] sends it this block. Never allocates.
    pub(crate) fn answered(&mut self, until: Instant) -> bool {
        let Some(index) = self.waiting else { return true };
        if let Some(DeviceSlot::Group(group)) = self.slots.get_mut(index) {
            return group.answered(until, self.deadline);
        }
        let Some(limit) = self.limit() else { return true };
        if crate::clock::now() >= limit {
            return true;
        }
        let behind = self.behind == Some(index);
        match self.slots.get_mut(index) {
            Some(DeviceSlot::Plugin(plugin)) if behind => {
                plugin.ready(until.min(limit)) || crate::clock::now() >= limit
            }
            Some(DeviceSlot::Plugin(plugin)) => plugin.poll(until.min(limit)) || crate::clock::now() >= limit,
            _ => true,
        }
    }

    /// All plug-ins it waits for, including nested groups' leaves, to watch with the other
    /// chains'. `None` if a plug-in cannot be watched or the fixed buffer is too small.
    pub(crate) fn watches<'a>(&'a self, watches: &mut [Option<suhina_ipc::Watch<'a>>]) -> Option<usize> {
        let index = self.waiting?;
        match self.slots.get(index) {
            Some(DeviceSlot::Plugin(plugin)) => {
                *watches.first_mut()? = Some(plugin.watch(self.behind == Some(index))?);
                Some(1)
            }
            Some(DeviceSlot::Group(group)) => group.watches(watches),
            _ => None,
        }
    }

    /// Whether `now` is past this block's deadline (never offline, where there is none).
    pub(crate) fn past_deadline(&self, now: Instant) -> bool {
        self.deadline.is_some_and(|deadline| now > deadline)
    }

    /// Until when the block out may take: the block's deadline, or offline, where there is
    /// none, [`OFFLINE_TIMEOUT`] after it went out.
    pub(crate) fn limit(&self) -> Option<Instant> {
        if let Some(DeviceSlot::Group(group)) = self.waiting.and_then(|index| self.slots.get(index)) {
            return group.limit(self.deadline);
        }
        self.deadline.or_else(|| self.sent_at.and_then(|at| at.checked_add(OFFLINE_TIMEOUT)))
    }

    /// Waits for the block [`Chain::advance`] handed over, if one is out, and takes its result
    /// (a miss when it is not answered in its time, [`Chain::answered`]).
    pub(crate) fn collect(&mut self, frames: usize) {
        let Some(index) = self.waiting.take() else { return };
        if let Some(DeviceSlot::Group(group)) = self.slots.get_mut(index) {
            let to = frames.min(MAX_BLOCK);
            let from = self.done.min(to);
            let capture = self.spectrum.as_deref().map(|spectrum| Capture {
                watched: spectrum.watched(self.track),
                spectrum,
                running: self.context.playing,
            });
            let scope_capture = self.scope.as_deref().map(|scope| scope::Capture::new(scope, self.track));
            let span = crate::group::Span {
                from,
                to,
                context: &self.context,
                sample_rate: self.sample_rate,
                deadline: self.deadline,
                capture: capture.as_ref(),
                scope: scope_capture.as_ref(),
            };
            group.resume(&span);
            if group.is_waiting() {
                self.waiting = Some(index);
            } else {
                group.finish(&mut self.buffer, &span);
                if group.is_waiting() {
                    self.waiting = Some(index);
                } else {
                    self.stage = index + 1;
                }
            }
            return;
        }
        // Nothing went out: the plug-in has finished its late block (or the deadline is over),
        // and `advance` hands it this block now (or counts it refused).
        if self.behind == Some(index) {
            self.behind = None;
            self.caught_up = Some(index);
            return;
        }
        let limit = self.limit();
        self.sent_at = None;
        let to = frames.min(MAX_BLOCK);
        let from = self.done.min(to);
        let Self { slots, buffer, span_events, joined, stage, ara, .. } = self;
        *stage = match buffer.get_mut(from * 2..to * 2) {
            Some(span) => collect_plugins(slots, index, span, span_events, limit, joined),
            None => index + 1,
        };
        if is_host(ara, index) {
            after_host(ara, buffer, from, to, index);
        }
    }

    /// The slot of the clip host that is the channel's device `device` (its index in the chain),
    /// when it runs enabled as one: the ARA clips that name it play through it (#990). A disabled
    /// host has no slot here, so its clips play as they are.
    pub(crate) fn host_slot(&self, device: usize) -> Option<usize> {
        let hosts = self.ara.as_ref()?.hosts();
        let slot = self.positions.iter().take(hosts).position(|&p| p == device)?;
        match self.slots.get(slot) {
            Some(DeviceSlot::Plugin(plugin)) if plugin.enabled => Some(slot),
            _ => None,
        }
    }

    /// The parallel clip-host stage's latency in frames, 0 without clip hosts.
    pub(crate) fn ara_stage_latency(&self) -> u32 {
        self.ara.as_ref().map_or(0, AraHost::latency)
    }

    /// Adds a frame of a clip that does not play through a clip host at `frame` of the block:
    /// after the hosts when the chain has any, else as [`Chain::add`] (#990).
    pub(crate) fn add_past_host(&mut self, frame: usize, left: f32, right: f32) {
        match self.ara.as_mut() {
            Some(host) => {
                if let Some([l, r]) =
                    host.bypass.get_mut(frame * 2..frame * 2 + 2).and_then(|s| <&mut [f32; 2]>::try_from(s).ok())
                {
                    *l += left;
                    *r += right;
                }
            }
            None => self.add(frame, left, right),
        }
    }

    /// Some renderers keep playing after a clip moves to a different editor.
    /// During playback only host_gains opens the assigned renderer for each frame.
    /// While stopped, leave editor auditions audible.
    pub(crate) fn prepare_host_gains(&mut self, frames: usize, running: bool) {
        if let Some(host) = &mut self.ara {
            for env in &mut host.env {
                if let Some(block) = env.get_mut(..frames.min(MAX_BLOCK) * 2) {
                    block.fill(if running { 0.0 } else { 1.0 });
                }
            }
        }
    }

    /// The gains clip host `host` (its slot) takes at `frame` of the block: its playing ARA clip's
    /// (#990). Nothing without such a host.
    pub(crate) fn set_host_gain(&mut self, host: usize, frame: usize, left: f32, right: f32) {
        if let Some(ara) = self.ara.as_mut()
            && let Some([l, r]) = ara
                .env
                .get_mut(host)
                .and_then(|env| env.get_mut(frame * 2..frame * 2 + 2))
                .and_then(|s| <&mut [f32; 2]>::try_from(s).ok())
        {
            *l = left;
            *r = right;
        }
    }

    /// Adds a frame of the track's sound at `frame` of the block.
    pub(crate) fn add(&mut self, frame: usize, left: f32, right: f32) {
        if let Some([l, r]) =
            self.buffer.get_mut(frame * 2..frame * 2 + 2).and_then(|s| <&mut [f32; 2]>::try_from(s).ok())
        {
            *l += left;
            *r += right;
        }
    }

    /// Plays `key` from `frame` of the block (renderer frame `position`) until renderer frame
    /// `end`. A key that is already held is released first.
    pub(crate) fn note_on(&mut self, frame: usize, position: u64, key: u8, velocity: f32, end: u64) {
        self.note_on_with(frame, position, key, velocity, end, None);
    }

    /// [`Chain::note_on`] for a note that may carry expression curves: a chain that plays MPE
    /// starts it on a member channel with its curves ([`mpe`]); any other ignores them.
    pub(crate) fn note_on_with(
        &mut self,
        frame: usize,
        position: u64,
        key: u8,
        velocity: f32,
        end: u64,
        curve: Option<mpe::StartCurve<'_>>,
    ) {
        let Some(held) = self.held.get(usize::from(key)).copied() else { return };
        if held != NOT_HELD {
            if let Some(held) = self.held.get_mut(usize::from(key)) {
                *held = NOT_HELD;
            }
            self.key_off(frame, key);
        }
        self.arranged &= !(1u128 << key.min(127));
        // A note of velocity 0 would be a release.
        let velocity = velocity.clamp(1.0 / 127.0, 1.0);
        if self.mpe.enabled {
            self.mpe_note_on(frame, position, key, velocity, curve);
        } else {
            self.push(frame, NoteEvent::On { key, velocity });
        }
        if let Some(held) = self.held.get_mut(usize::from(key)) {
            *held = end.max(position + 1);
        }
        self.next_off = self.next_off.min(end.max(position + 1));
    }

    /// Identified input uses the canonical event stream when every MIDI transform and the
    /// instrument support it. Otherwise the whole occurrence uses ordinary-note compatibility.
    pub(crate) fn live_instance(&mut self, frame: usize, id: NoteInstanceId, event: NoteInstanceEvent) {
        let found = self.live_instances.iter().position(|n| n.is_some_and(|n| n.id == id));
        let index = if let NoteInstanceEvent::On { key, .. } = event {
            if found.is_some() {
                return;
            }
            let Some(index) = self
                .live_instances
                .iter()
                .position(Option::is_none)
                .or_else(|| self.live_instances.iter().position(|n| n.is_some_and(|n| n.released)))
            else {
                return;
            };
            // Only released entries are reclaimed. An ordinary-compatibility note was already
            // let go by its off; another key-wide off would release a newer note on that key.
            if let Some(old) = self.live_instances[index].take()
                && old.native
            {
                self.push(frame, NoteEvent::Instance { id: old.id, event: NoteInstanceEvent::Choke { key: old.key } });
            }
            let mut native = false;
            for slot in &mut self.slots {
                match slot {
                    DeviceSlot::MidiDevice(device) if device.preserves_note_instances() => {}
                    DeviceSlot::Device(device) if device.info().role == suhina_device_api::Role::Instrument => {
                        native = device.note_instances().is_some();
                        break;
                    }
                    DeviceSlot::Device(_) => {}
                    DeviceSlot::Plugin(plugin) => {
                        native = plugin.instrument && plugin.note_instances;
                        break;
                    }
                    _ => break,
                }
            }
            self.live_instances[index] = Some(LiveInstance { id, key, native, released: false });
            index
        } else {
            match found {
                Some(index) => index,
                None => return,
            }
        };
        let Some(note) = self.live_instances[index] else {
            return;
        };
        if note.native {
            self.push(frame, NoteEvent::Instance { id, event });
        } else if !note.released {
            // Ordinary notes are addressed by key: once this occurrence's off has been sent,
            // a later off or choke for it would end whichever note now holds that key.
            match event {
                NoteInstanceEvent::On { key, velocity, .. } => self.push(frame, NoteEvent::On { key, velocity }),
                NoteInstanceEvent::Off { key, velocity } => self.push(frame, NoteEvent::Off { key, velocity }),
                NoteInstanceEvent::Choke { key } => self.push(frame, NoteEvent::Off { key, velocity: 0. }),
                NoteInstanceEvent::Expression { .. } => {}
            }
        }
        match event {
            NoteInstanceEvent::Choke { .. } => self.live_instances[index] = None,
            NoteInstanceEvent::Off { .. } => {
                if let Some(note) = &mut self.live_instances[index] {
                    note.released = true;
                }
            }
            _ => {}
        }
    }

    /// Tells the devices, at `frame` of the block, that the notes that follow are in `scale`
    /// (`None` for a clip without one), unless that is the scale they were last told. Only an
    /// instrument chain takes notes, so only it is told.
    pub(crate) fn set_scale(&mut self, frame: usize, scale: Option<MusicalScale>) {
        if !self.instrument || self.scale == Some(scale) {
            return;
        }
        self.scale = Some(scale);
        self.push(frame, NoteEvent::Scale(scale));
    }

    /// Releases the notes that end by renderer frame `position`, at `frame` of the block.
    pub(crate) fn release_due(&mut self, frame: usize, position: u64) {
        if position < self.next_off {
            return;
        }
        let mut next = NOT_HELD;
        for key in 0..=127u8 {
            let end = self.held.get(usize::from(key)).copied().unwrap_or(NOT_HELD);
            if end == NOT_HELD {
                continue;
            }
            if end <= position {
                if let Some(held) = self.held.get_mut(usize::from(key)) {
                    *held = NOT_HELD;
                }
                self.key_off(frame, key);
            } else {
                next = next.min(end);
            }
        }
        self.next_off = next;
    }

    /// Sends a performance control that is not a note — a MIDI controller, the pitch bend wheel
    /// or channel pressure — to the chain's devices at `frame` of the block, the way a note is
    /// sent (#812).
    pub(crate) fn live_control(&mut self, frame: usize, event: NoteEvent) {
        self.push(frame, event);
    }

    /// Holds `key`, started by [`Chain::note_on`] or about to start, until it is released by
    /// hand: the piano roll's key column (`preview.noteOn`). `end` is the frame the note would
    /// otherwise end at; `u64::MAX` holds it for good.
    pub(crate) fn hold_key(&mut self, key: u8, end: u64) {
        if let Some(held) = self.held.get_mut(usize::from(key)) {
            *held = end;
        }
    }

    /// Marks the note just started on `key` as an arrangement note.
    pub(crate) fn mark_arranged(&mut self, key: u8) {
        self.arranged |= 1u128 << key.min(127);
    }

    /// After an edit, the arrangement notes this chain holds follow the new graph: `wanted`
    /// gives a held key's new end, in renderer frames, or `None` when its note is gone, and
    /// that note is released at `frame` of the block (#916). Never allocates.
    pub(crate) fn follow_arranged(&mut self, frame: usize, mut wanted: impl FnMut(u8) -> Option<u64>) {
        if self.arranged == 0 {
            return;
        }
        for key in 0..=127u8 {
            if self.arranged & (1u128 << key) == 0 {
                continue;
            }
            let Some(held) = self.held.get_mut(usize::from(key)) else { continue };
            if *held == NOT_HELD {
                self.arranged &= !(1u128 << key);
                continue;
            }
            match wanted(key) {
                Some(end) => {
                    *held = end;
                    self.next_off = self.next_off.min(end);
                }
                None => {
                    *held = NOT_HELD;
                    self.arranged &= !(1u128 << key);
                    self.key_off(frame, key);
                }
            }
        }
    }

    /// Releases `key` now, at `frame` of the block, if it is held.
    pub(crate) fn release_key(&mut self, frame: usize, key: u8) {
        if let Some(held) = self.held.get_mut(usize::from(key))
            && *held != NOT_HELD
        {
            *held = NOT_HELD;
            self.key_off(frame, key);
        }
    }

    /// Sends `event` to the devices at `frame` of the block on MIDI `channel` (0 to 15): a
    /// [`NoteEvent::Channel`] right before it, both in the same run of the devices. Another
    /// track's notes come in as the chain starts its block, after the frame-by-frame events
    /// the block queued: each goes in at its place in frame order, after the events of the same
    /// frame. With no room left for both, neither goes (two senders' worth of a crowded block).
    fn push_on_channel(&mut self, frame: usize, channel: u8, event: NoteEvent) {
        let channel = channel.min(15);
        let needs = 1 + usize::from(channel != 0);
        // In the frame-by-frame part of the block (nothing queued later than `frame`), a
        // crowded block runs its devices up to here first, as [`Chain::push`] does, when there
        // is a span to run: at the frame the block has run to, the events queue up to the
        // queue's room instead, since a run of no frames would hand them to nothing.
        if self.pending.len() + needs > MAX_PENDING
            && frame > self.done
            && self.pending.last().is_none_or(|(f, _)| *f <= frame)
        {
            self.run(frame);
        }
        if self.pending.len() + needs > self.pending.capacity() {
            return;
        }
        let frame = frame.max(self.done);
        let at = self.pending.partition_point(|(f, _)| *f <= frame);
        if channel != 0 {
            self.pending.insert(at, (frame, NoteEvent::Channel(channel)));
            self.pending.insert(at + 1, (frame, event));
        } else {
            self.pending.insert(at, (frame, event));
        }
    }

    /// Whether `sender` holds `key` on `channel` here.
    fn holds(&self, sender: TrackId, channel: u8, key: u8) -> bool {
        self.routed.contains(&RoutedHold { sender, channel, key })
    }

    /// Whether any track holds `key` on `channel` here.
    fn held_by_any(&self, channel: u8, key: u8) -> bool {
        self.routed.iter().any(|h| h.channel == channel && h.key == key)
    }

    /// Plays `key` at `frame` of the block on MIDI `channel`, sent by track `sender`'s MIDI
    /// output, until that track releases it ([`Chain::routed_off`]). A key already sounding on
    /// that channel (from this sender or another) is ended first, so the instrument plays it
    /// again; the key then sounds until the last sender holding it lets go. A key the track
    /// holds itself is left alone. With no room to remember it, the note is not played, so
    /// nothing hangs.
    pub(crate) fn routed_on(&mut self, frame: usize, sender: TrackId, channel: u8, key: u8, velocity: f32) {
        let channel = channel.min(15);
        let mine = self.holds(sender, channel, key);
        if !mine && self.routed.len() >= MAX_ROUTED_HOLDS {
            return;
        }
        if self.held_by_any(channel, key) {
            self.push_on_channel(frame, channel, NoteEvent::Off { key, velocity: 0.5 });
        }
        // A note of velocity 0 would be a release.
        let velocity = velocity.clamp(1.0 / 127.0, 1.0);
        self.push_on_channel(frame, channel, NoteEvent::On { key, velocity });
        if !mine {
            self.routed.push(RoutedHold { sender, channel, key });
        }
    }

    /// Releases `key` on MIDI `channel` at `frame` of the block, for track `sender`'s MIDI
    /// output: the instrument gets the note-off once no other sender holds the key there. A
    /// release of a key the sender does not hold here is dropped.
    pub(crate) fn routed_off(&mut self, frame: usize, sender: TrackId, channel: u8, key: u8, velocity: f32) {
        let channel = channel.min(15);
        let Some(at) = self.routed.iter().position(|h| *h == RoutedHold { sender, channel, key }) else { return };
        self.routed.swap_remove(at);
        if self.held_by_any(channel, key) {
            return;
        }
        let velocity = if velocity.is_finite() { velocity.clamp(0.0, 1.0) } else { 0.5 };
        self.push_on_channel(frame, channel, NoteEvent::Off { key, velocity });
    }

    /// A controller, the pitch bend wheel or channel pressure from another track's MIDI output,
    /// on MIDI `channel`, at `frame` of the block.
    pub(crate) fn routed_control(&mut self, frame: usize, channel: u8, event: NoteEvent) {
        self.push_on_channel(frame, channel, event);
    }

    /// Track `sender`'s all-notes-off on MIDI `channel` at `frame` of the block: each key it
    /// holds on that channel is released on its own (unless another sender holds it too), and
    /// the all-notes-off itself goes on only when no other sender holds a note on the channel.
    /// The track's own notes go on.
    pub(crate) fn routed_all_off(&mut self, frame: usize, sender: TrackId, channel: u8) {
        let channel = channel.min(15);
        self.release_routed(frame, |h| h.sender == sender && h.channel == channel);
        if !self.routed.iter().any(|h| h.channel == channel) {
            self.push_on_channel(frame, channel, NoteEvent::AllNotesOff);
        }
    }

    /// Lets go of every note other tracks hold here for which `which` is true, at `frame` of
    /// the block: a note-off for each key that no other hold keeps sounding.
    pub(crate) fn release_routed(&mut self, frame: usize, mut which: impl FnMut(&RoutedHold) -> bool) {
        let mut index = 0;
        while let Some(hold) = self.routed.get(index).copied() {
            if !which(&hold) {
                index += 1;
                continue;
            }
            self.routed.swap_remove(index);
            if !self.held_by_any(hold.channel, hold.key) {
                self.push_on_channel(frame, hold.channel, NoteEvent::Off { key: hold.key, velocity: 0.5 });
            }
        }
    }

    /// Releases every note now, at `frame` of the block, for a stop: each held key on its own,
    /// then everything, so an instrument that ignores an all-notes-off (many plug-ins do) still
    /// lets go of its notes.
    pub(crate) fn release_all(&mut self, frame: usize) {
        if !self.instrument {
            return;
        }
        self.release_keys(frame);
        self.mpe_all_off(frame);
        self.release_routed(frame, |_| true);
        for index in 0..self.live_instances.len() {
            if let Some(note) = self.live_instances[index] {
                self.live_instance(frame, note.id, NoteInstanceEvent::Choke { key: note.key });
            }
        }
        self.push(frame, NoteEvent::AllNotesOff);
    }

    /// Releases each held key on its own at `frame` of the block and lifts the sustain pedal, with
    /// no all-notes-off: for a jump, a loop's wrap or a launch, where new notes start in the same
    /// block. A plug-in gets an all-notes-off as controller changes, which many apply to the whole
    /// block, so it would silence the notes that start after it in that block (the notes at a
    /// loop's start). The pedal alone stops nothing that starts after it.
    pub(crate) fn release_held(&mut self, frame: usize) {
        if !self.instrument {
            return;
        }
        self.release_keys(frame);
        self.push(frame, NoteEvent::Controller { number: SUSTAIN_PEDAL, value: 0.0 });
    }

    /// A note-off for each held key, at `frame` of the block.
    fn release_keys(&mut self, frame: usize) {
        for key in 0..=127u8 {
            if self.held.get(usize::from(key)).is_some_and(|&end| end != NOT_HELD) {
                self.key_off(frame, key);
            }
        }
        self.held = [NOT_HELD; 128];
        self.next_off = NOT_HELD;
    }

    /// A retained processor has voices whose schedule belonged to the old renderer.
    /// Explicit releases also reach instruments that ignore controller 123 (including
    /// VST3 instruments without that MIDI mapping). This runs only while building.
    pub(crate) fn release_retained(&mut self) {
        if !self.instrument {
            return;
        }
        for key in 0..=127u8 {
            self.push(0, NoteEvent::Off { key, velocity: 0.5 });
        }
        self.mpe_all_off(0);
        self.push(0, NoteEvent::AllNotesOff);
    }

    fn push(&mut self, frame: usize, event: NoteEvent) {
        if self.pending.len() >= MAX_PENDING && frame > self.done {
            // Too many events in one block: run the devices up to here first. Not at the frame
            // the block has run to: a run of no frames hands its events to nothing and drops
            // them all, so there the new event is the one left out.
            self.run(frame);
        }
        if self.pending.len() < MAX_PENDING {
            self.pending.push((frame.max(self.done), event));
        }
    }

    /// Runs the devices over the block up to `frame`, one after another, handing each queued
    /// event over at its frame.
    fn run(&mut self, frame: usize) {
        let to = frame.min(MAX_BLOCK);
        let capture = self.spectrum.as_deref().map(|spectrum| Capture {
            watched: spectrum.watched(self.track),
            spectrum,
            running: self.context.playing,
        });
        let scope_capture = self.scope.as_deref().map(|scope| scope::Capture::new(scope, self.track));
        let Self {
            slots,
            buffer,
            pending,
            span_events,
            midi_scratch,
            done,
            deadline,
            context,
            sample_rate,
            device_lanes,
            joined,
            positions,
            device_ids,
            ara,
            key_reads,
            ..
        } = self;
        let from = (*done).min(to);
        let mut index = 0;
        while index < slots.len() {
            let notes_ended = notes_ended(slots, index);
            let Some(slot) = slots.get_mut(index) else { break };
            let key = key_reads.iter().find(|k| k.slot == index).map(|k| k.buffer.as_slice());
            match slot {
                DeviceSlot::Device(device) => {
                    let run = (from, to, *sample_rate);
                    if let (Some(capture), Some(&position)) = (&capture, positions.get(index)) {
                        capture.append_input(position, buffer, from, to);
                    }
                    run_device_keyed(device, index, buffer, run, pending, device_lanes, context, key);
                    if let (Some(scope), Some(&position), Some(&device_id)) =
                        (&scope_capture, positions.get(index), device_ids.get(index))
                    {
                        scope.take(position, device_id, device.as_mut());
                    }
                    // The watch is keyed by the device's position in the project: `build`
                    // omits a disabled device, and a slot index would shift the row. `get`,
                    // not an index: a slot without a position skips its capture, and the
                    // device itself still runs (AGENTS.md rule 2).
                    if let (Some(capture), Some(&position)) = (&capture, positions.get(index)) {
                        capture.append(position, buffer, from, to);
                        capture.respond(position, device.as_ref());
                    }
                    index += 1;
                }
                DeviceSlot::Group(group) => {
                    group.run(
                        buffer,
                        from,
                        to,
                        pending,
                        context,
                        *sample_rate,
                        *deadline,
                        capture.as_ref(),
                        scope_capture.as_ref(),
                    );
                    index += 1;
                }
                DeviceSlot::MidiDevice(device) => {
                    run_midi_device(
                        device,
                        index,
                        pending,
                        span_events,
                        midi_scratch,
                        device_lanes,
                        EventSpan { from, to, context },
                    );
                    std::mem::swap(pending, midi_scratch);
                    index += 1;
                }
                DeviceSlot::Plugin(plugin) => {
                    // A plug-in still at a block it was late with gets this one as soon as it is
                    // done, within the deadline (#506). A span with nothing left to run (a chain
                    // `advance` has finished) sends nothing, so nothing is waited for.
                    if let Some(deadline) = *deadline
                        && from < to
                    {
                        plugin.ready(deadline);
                    }
                    let last = (to - from).saturating_sub(1);
                    span_events.clear();
                    if !notes_ended {
                        span_events
                            .extend(pending.iter().map(|&(at, event)| (at.saturating_sub(from).min(last), event)));
                    }
                    let Some(span) = buffer.get_mut(from * 2..to * 2) else {
                        index += 1;
                        continue;
                    };
                    let host = is_host(ara, index);
                    let at = index;
                    if let (Some(key), Some(DeviceSlot::Plugin(plugin))) = (key, slots.get_mut(index)) {
                        plugin.set_key(key.get(from * 2..to * 2).unwrap_or_default());
                    }
                    let (sent, next) =
                        send_plugins(slots, index, (from, to), span, span_events, *deadline, joined, host);
                    index = match sent {
                        Sent::Out => collect_plugins(slots, index, span, span_events, *deadline, joined),
                        Sent::Refused => next,
                        Sent::Unsupported => {
                            if let Some(DeviceSlot::Plugin(plugin)) = slots.get_mut(index) {
                                plugin.run(span, span_events, *deadline);
                            }
                            next
                        }
                    };
                    if host {
                        after_host(ara, buffer, from, to, at);
                    }
                }
            }
        }
        pending.clear();
        *done = to;
    }

    /// Runs the devices over the rest of a block of `frames` frames; [`Chain::mix`] then adds
    /// the result to where the track plays into, and the sends read it before that.
    pub(crate) fn complete(&mut self, frames: usize, context: &ProcessContext) {
        self.plan_mix(frames);
        self.run_devices(frames, context);
    }

    /// Plans the mixer at the play position, independently of when the devices run.
    pub(crate) fn plan_mix(&mut self, frames: usize) {
        self.live.plan(frames, self.sample_rate);
        self.crossfade.plan(frames, self.sample_rate);
        self.pan.0.plan(frames, self.sample_rate);
        self.pan.1.plan(frames, self.sample_rate);
        self.plan_sends(frames);
    }

    /// Runs only the devices, leaving the mixer and compensation delay for playback.
    pub(crate) fn run_devices(&mut self, frames: usize, context: &ProcessContext) {
        self.context = *context;
        if !self.modulated {
            self.plan_modulation(context, frames);
            self.modulated = true;
        }
        self.put_frozen(frames);
        self.run(frames);
    }

    /// Plans this block's LFO modulation changes into the native lanes and target plug-in slots.
    /// Never allocates.
    fn plan_modulation(&mut self, context: &ProcessContext, frames: usize) {
        let Self { modulation, device_lanes, slots, positions, sample_rate, .. } = self;
        modulation.plan(device_lanes, slots, positions, context, frames, *sample_rate);
        device_lanes.resolve_modulation();
    }

    /// Calls `visit` with each LFO-modulated target's device id, monitor parameter key, live
    /// displayed value in the parameter's own unit, normalized modulation delta, clamp state and
    /// last effective value actually sent.
    /// Never allocates.
    pub(crate) fn modulation_values(&self, visit: &mut dyn FnMut(DeviceId, usize, f32, f32, u8, f64)) {
        self.device_lanes.modulation_values(visit);
        for slot in &self.slots {
            if let DeviceSlot::Plugin(plugin) = slot {
                plugin.params.modulation_values(visit);
            }
        }
    }

    /// Adds what the devices made of the block, through the latency compensation and at the
    /// track's gains, to `out`, and, when its cue is on, at its cue gains to `cue`.
    pub(crate) fn mix(&mut self, out: &mut [f32], cue: &mut [f32], frames: usize) {
        let (gain_left, gain_right) = self.post;
        let live = self.live;
        let pan = self.pan;
        let Some(buffer) = self.buffer.get_mut(..frames.min(MAX_BLOCK) * 2) else { return };
        self.delay.run(buffer);
        let pairs = out.as_chunks_mut::<2>().0.iter_mut().zip(buffer.as_chunks::<2>().0);
        match &self.mix {
            None if live.steady() && pan.0.steady() && pan.1.steady() && self.crossfade.steady() => {
                let fader = live.at(0) * self.crossfade.at(0);
                let (left, right) = (gain_left * fader * pan.0.at(0), gain_right * fader * pan.1.at(0));
                for ([l, r], [cl, cr]) in pairs {
                    *l += cl * left;
                    *r += cr * right;
                }
            }
            None => {
                for (frame, ([l, r], [cl, cr])) in pairs.enumerate() {
                    let fader = live.at(frame) * self.crossfade.at(frame);
                    *l += cl * gain_left * fader * pan.0.at(frame);
                    *r += cr * gain_right * fader * pan.1.at(frame);
                }
            }
            // A pan or mute lane alone leaves the volume to the fader, which still moves live.
            Some(mix) => {
                for (frame, ([l, r], [cl, cr])) in pairs.enumerate() {
                    let (left, right) = mix.gains(frame);
                    let fader = live.at(frame) * self.crossfade.at(frame);
                    // The pan is (1, 1) unless the chain applies it live.
                    *l += cl * gain_left * left * fader * pan.0.at(frame);
                    *r += cr * gain_right * right * fader * pan.1.at(frame);
                }
            }
        }
        if let Some((cue_left, cue_right)) = self.cue {
            for (frame, ([l, r], [cl, cr])) in
                cue.as_chunks_mut::<2>().0.iter_mut().zip(buffer.as_chunks::<2>().0).enumerate()
            {
                // The cue hears the channel's lanes after its own devices, volume and pan.
                let (lane_left, lane_right) = self.mix.as_ref().map_or((1.0, 1.0), |mix| mix.gains(frame));
                // The pan is (1, 1) unless the chain applies it live.
                let fader = live.at(frame);
                *l += cl * cue_left * lane_left * fader * pan.0.at(frame);
                *r += cr * cue_right * lane_right * fader * pan.1.at(frame);
            }
        }
    }

    /// The gains [`Chain::mix`] puts its output at on frame `frame` of the block: the track's
    /// gains, its mixer lanes, its fader's move and its live pan. For a click that follows the
    /// main channel's fader past its devices ([`crate::ClickRoute::PostFader`]). These are the
    /// output's lane factors ([`MixLanes::gains`], after the compensation delay), not
    /// [`MixLanes::fader_gains`]: the click meets the chain's sound where it leaves, and Main,
    /// its one caller, has no compensation delay after its fader, so the two are the same there.
    pub(crate) fn fader_gains(&self, frame: usize) -> (f32, f32) {
        let (lanes_left, lanes_right) = self.mix.as_ref().map_or((1.0, 1.0), |mix| mix.gains(frame));
        let fader = self.live.at(frame);
        (
            self.post.0 * lanes_left * fader * self.pan.0.at(frame),
            self.post.1 * lanes_right * fader * self.pan.1.at(frame),
        )
    }

    /// The first `frames` frames of the block's output, before the track's gains, once
    /// [`Chain::complete`] has run.
    pub(crate) fn output(&self, frames: usize) -> &[f32] {
        let end = (frames.min(MAX_BLOCK) * 2).min(self.buffer.len());
        self.buffer.get(..end).unwrap_or_default()
    }

    /// Moves a branch of the device group at `position` among the channel's devices from the next
    /// block, smoothed: its volume, pan, mute or solo (`docs/spec/device-groups.md`). Ignored for
    /// a position that holds no group. Never allocates.
    pub(crate) fn set_live_branch(&mut self, group: usize, branch: usize, what: crate::BranchValue, value: f64) {
        if let Some(group) = crate::group::find_group(&mut self.slots, group) {
            group.set_branch(branch, what, value);
        }
    }

    /// Moves a drum kit pad's send to a return, as a [`crate::MIXER_PAD_SEND`] message does.
    /// Never allocates.
    pub(crate) fn set_live_pad_send(&mut self, group: usize, pad: usize, return_index: usize, value: f64) {
        if let Some(group) = crate::group::find_group(&mut self.slots, group) {
            group.set_pad_send(pad, return_index, value);
        }
    }

    /// Sets parameter `param` of the device at index `device` in branch `branch` of the group
    /// numbered `group` ([`crate::group_number`]), as a [`crate::MIXER_NESTED`] message does.
    /// Never allocates.
    pub(crate) fn set_nested_param(&mut self, group: usize, branch: usize, device: usize, param: usize, value: f64) {
        if let Some(group) = crate::group::find_group(&mut self.slots, group) {
            group.set_device_param(branch, device, param, value);
        }
    }

    /// Updates the range and polarity of the LFO mapping from source `source`'s `slot` without
    /// rebuilding the chain. Never allocates.
    pub(crate) fn set_mapping_range(&mut self, source: DeviceId, slot: u8, min: f64, max: f64, bipolar: bool) -> bool {
        self.modulation.set_range(source, slot, min, max, bipolar)
    }

    /// Sets parameter `param` of the device at `position` among the channel's devices, as a
    /// parameter message does (ADR 0005, amendment). Never allocates.
    /// For a plug-in, `param` is its parameter id, and the value goes at the start of the next
    /// block.
    pub(crate) fn set_param(&mut self, position: usize, param: usize, value: f64) {
        let Some(index) = self.positions.iter().position(|&p| p == position) else { return };
        self.modulation.note_param_set(position, param, value);
        // An LFO-modulated native parameter keeps its base in the modulation plan: the edit
        // updates that base and the next resolved block sends base + delta. Writing the bare
        // base to the device here would fight the LFO and snap back on the following modulation
        // step. Plug-ins already carry their base in `SlotParams` the same way.
        let modulated = self.device_lanes.set_base(index, param, value);
        match self.slots.get_mut(index) {
            Some(DeviceSlot::Device(device) | DeviceSlot::MidiDevice(device)) => {
                if !modulated {
                    device.set_param(param, value);
                }
                if let Some(slot) = self.params.get_mut(index).and_then(|values| values.get_mut(param)) {
                    *slot = if modulated { value } else { device.param(param).unwrap_or(value) };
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
                    (self.params.get_mut(index).and_then(|values| values.get_mut(param)), group.values().get(param))
                {
                    *slot = set;
                }
            }
            None => {}
        }
    }

    /// Takes a parameter message `value` that this chain was built after ([`Chain::set_param`]'s
    /// `position` and `param`): the device gets the value the chain holds, as an undo can have
    /// come after the message. Never allocates.
    pub(crate) fn set_covered_param(&mut self, position: usize, param: usize, value: f64) {
        let Some(index) = self.positions.iter().position(|&p| p == position) else { return };
        if let Some(DeviceSlot::Plugin(plugin)) = self.slots.get_mut(index) {
            if let Ok(id) = u32::try_from(param) {
                plugin.params.set_covered(id, value);
            }
            return;
        }
        let Some(&held) = self.params.get(index).and_then(|values| values.get(param)) else { return };
        // A retrigger pressed and let go between two blocks still counts.
        self.modulation.note_param_set(position, param, value);
        self.set_param(position, param, held);
    }

    /// Takes the running devices of `old` for the same track, with this chain's parameter
    /// values and plug-in settings and `old`'s held notes. When `old` holds the same devices
    /// under the same ids in the same order, all of them; otherwise each device of this chain that `old` runs under
    /// the same id ([`DeviceId`]) and runs the same thing, wherever it moved (#763 › 1), so an
    /// insert, a removal or a move keeps the other devices' tails, envelopes and LFOs. A device
    /// group whose devices changed starts again as a whole. Returns whether it took anything.
    /// Never allocates.
    pub(crate) fn adopt(&mut self, old: &mut Chain) -> bool {
        if old.track != self.track {
            return false;
        }
        // The track's late render blocks are its own, whatever its devices (ADR 0038 › 3).
        self.missed_blocks = old.missed_blocks;
        // To a frozen track's file, from it, or on in it: no devices carry over, and the sound
        // in the delays after them does. The modulation sources keep their running state too.
        if self.frozen.is_some() || old.frozen.is_some() {
            self.device_lanes.adopt_modulation(&old.device_lanes, &mut self.slots, &self.device_ids);
            self.modulation.adopt(&mut old.modulation);
            if let (Some(frozen), Some(old)) = (&mut self.frozen, &old.frozen) {
                frozen.adopt(old);
            }
            self.delay.adopt(&mut old.delay);
            self.adopt_sends(old);
            return true;
        }
        // Identified notes reach the instrument through the MIDI effects in front of it. When
        // those change, a held note's later off would pass through effects that never saw its
        // on (a new Pitch drops it), so it is ended at the instrument at the edit instead.
        let same_route = old.same_note_route(self);
        // The same kinds alone is not enough: two identical devices that traded places would
        // each keep the other's running state.
        if old.ids == self.ids && old.device_ids == self.device_ids {
            std::mem::swap(&mut self.slots, &mut old.slots);
            for position in 0..self.slots.len() {
                if let Some(fresh) = old.slots.get_mut(position) {
                    self.settle(position, fresh);
                }
            }
        } else if !self.take_by_id(old) {
            return false;
        }
        self.device_lanes.adopt_modulation(&old.device_lanes, &mut self.slots, &self.device_ids);
        self.modulation.adopt(&mut old.modulation);
        self.held = old.held;
        // The notes other tracks hold here sound on in the devices taken over: a route that
        // changes with this edit ends them by key (`Renderer::midi_routes_changed`).
        std::mem::swap(&mut self.routed, &mut old.routed);
        self.live_instances = old.live_instances;
        if !same_route {
            self.end_routed_instances();
        }
        self.next_off = old.next_off;
        self.arranged = old.arranged;
        self.scale = old.scale;
        self.mpe.adopt(&old.mpe);
        self.delay.adopt(&mut old.delay);
        if let (Some(new), Some(old)) = (&mut self.ara, &mut old.ara) {
            new.adopt(old);
        }
        self.adopt_sends(old);
        true
    }

    /// Whether an identified note passes the same devices on its way to the instrument here as
    /// in `other` ([`Chain::note_route`]). The MIDI output's tap, which passes every note on as
    /// it came and is made anew with each graph, does not count.
    pub(crate) fn same_note_route(&self, other: &Chain) -> bool {
        fn route(chain: &Chain) -> impl Iterator<Item = (DeviceId, &String)> {
            let (devices, ids) = chain.note_route();
            devices.iter().zip(ids).filter(|(_, id)| !crate::midi_out::is_tap_identity(id)).map(|(d, id)| (*d, id))
        }
        route(self).eq(route(other))
    }

    /// The devices an identified note passes on its way to the instrument: every slot up to and
    /// including the first one that is not a MIDI effect, by device id and kind.
    fn note_route(&self) -> (&[DeviceId], &[String]) {
        let end = self
            .slots
            .iter()
            .position(|slot| !matches!(slot, DeviceSlot::MidiDevice(_)))
            .map_or(self.slots.len(), |at| at + 1);
        (self.device_ids.get(..end).unwrap_or(&self.device_ids), self.ids.get(..end).unwrap_or(&self.ids))
    }

    /// Ends each held identified note at the instrument itself, by its id, and forgets it: the
    /// route its on took is gone. Released notes keep their tails, which end on their own.
    /// Ordinary-compatibility notes keep the key-addressed path. Never allocates.
    fn end_routed_instances(&mut self) {
        let instrument = self.slots.iter_mut().find_map(|slot| match slot {
            DeviceSlot::Device(device) if device.info().role == suhina_device_api::Role::Instrument => Some(device),
            _ => None,
        });
        let Some(instrument) = instrument else { return };
        for entry in &mut self.live_instances {
            let Some(note) = entry.filter(|note| note.native) else { continue };
            if !note.released {
                let _ = suhina_device_api::dispatch_note_instance(
                    instrument.as_mut(),
                    note.id,
                    NoteInstanceEvent::Choke { key: note.key },
                );
            }
            *entry = None;
        }
    }

    /// Swaps each slot of this chain with the slot of `old` that has its device id and runs the
    /// same thing, so the running device comes here (and the fresh one goes to `old`, to be
    /// dropped with it), and settles it. Returns whether any slot matched. Never allocates.
    fn take_by_id(&mut self, old: &mut Chain) -> bool {
        let mut taken = false;
        for position in 0..self.slots.len() {
            let (Some(&id), Some(what)) = (self.device_ids.get(position), self.ids.get(position)) else { continue };
            let j = if id.is_some() {
                let is_group = |slots: &[DeviceSlot], at: usize| matches!(slots.get(at), Some(DeviceSlot::Group(_)));
                let this_group = is_group(&self.slots, position);
                old.device_ids
                    .iter()
                    .zip(&old.ids)
                    .enumerate()
                    .position(|(j, (&d, w))| d == id && (w == what || (this_group && is_group(&old.slots, j))))
            } else {
                // A slot the chain adds itself (the sine tones after MIDI effects) has no id: it
                // is the same one when it is in the same place.
                let own = |chain: &Chain| chain.positions.get(position) == Some(&usize::MAX);
                (own(self) && own(old) && old.ids.get(position) == Some(what)).then_some(position)
            };
            let Some(j) = j else { continue };
            let (Some(slot), Some(running)) = (self.slots.get_mut(position), old.slots.get_mut(j)) else { continue };
            std::mem::swap(slot, running);
            // What is in `old` there now is this slot's fresh copy, never matched again.
            if let Some(d) = old.device_ids.get_mut(j) {
                *d = DeviceId::NONE;
            }
            if let Some(fresh) = old.slots.get_mut(j) {
                self.settle(position, fresh);
            }
            taken = true;
        }
        taken
    }

    /// Gives the running device now at `position` what this chain was built with: its
    /// parameter values (except those a lane sets in the next block), its sample slices and
    /// corrections, and for a plug-in or a group the settings of `fresh`, the copy built for it.
    /// A running device that then delays by another amount than `fresh` (an EQ whose band became
    /// Spectral decides its delay when it is built) gives its place to `fresh`, whose delay the
    /// chain was compensated for ([`keeps_latency`]). Never allocates.
    fn settle(&mut self, position: usize, fresh: &mut DeviceSlot) {
        if let (Some(DeviceSlot::Group(running)), DeviceSlot::Group(new_group)) = (self.slots.get(position), &*fresh)
            && !running.can_adopt(new_group)
        {
            if let Some(slot) = self.slots.get_mut(position) {
                std::mem::swap(slot, fresh);
            }
            return;
        }
        let lanes = &self.device_lanes;
        let (Some(slot), Some(values)) = (self.slots.get_mut(position), self.params.get(position)) else { return };
        match (&mut *slot, &mut *fresh) {
            (DeviceSlot::Device(device) | DeviceSlot::MidiDevice(device), _) => {
                if let Some(samples) = device.samples() {
                    if let Some(points) = self.sample_slices.get_mut(position) {
                        samples.swap_sample_slices(points);
                    }
                    if let Some(edits) = self.sample_edits.get_mut(position) {
                        samples.swap_sample_edits(edits);
                    }
                }
                // A parameter that follows a lane keeps its running value until the lane sets
                // it in the next block.
                for (index, &value) in values.iter().enumerate().filter(|&(index, _)| !lanes.covers(position, index)) {
                    device.set_param(index, value);
                }
            }
            (DeviceSlot::Plugin(running), DeviceSlot::Plugin(fresh)) => running.adopt(fresh),
            (DeviceSlot::Plugin(_), _) => {}
            (DeviceSlot::Group(running), DeviceSlot::Group(fresh)) => running.adopt(fresh),
            (DeviceSlot::Group(_), _) => {}
        }
        if !keeps_latency(slot, fresh) {
            std::mem::swap(slot, fresh);
        }
    }

    /// The plug-in slots, inside device groups and the kept ones too, for processors to find
    /// theirs. Never allocates.
    pub(crate) fn plugin_slots(&mut self) -> crate::group::PluginSlots<'_> {
        crate::group::PluginSlots::with_kept(&mut self.slots, &mut self.kept)
    }

    /// Puts `processor` into the slot of plug-in `key`, if this chain has it, and returns the
    /// one it replaces; gives `processor` back when there is no such slot. Never allocates.
    pub(crate) fn place(&mut self, key: u64, processor: Box<dyn PluginProcessor>) -> Placed {
        match self.plugin_slots().find(|slot| slot.key == key) {
            Some(slot) => {
                slot.params.restart();
                Placed::Replaced(slot.processor.replace(processor))
            }
            None => Placed::NoSlot(processor),
        }
    }

    /// Blocks its plug-ins did not answer in time, so far. Never allocates.
    pub(crate) fn plugin_misses(&self) -> u64 {
        let mut total = 0u64;
        self.visit_plugins(&mut |slot| total += slot.missed);
        total
    }

    /// Blocks its plug-ins did not answer in time, for tests.
    #[cfg(test)]
    pub(crate) fn missed(&mut self) -> u64 {
        self.plugin_misses()
    }
}

/// How long the engine waits on one chain's plug-in when none of the blocks out has been
/// answered, before it looks at all of them again ([`crate::sends::run`]): an answer from that
/// plug-in ends the wait at once, one from another is seen at most this late.
pub(crate) const ANSWER_SLICE: Duration = Duration::from_micros(50);

/// The spectrum rings' watched-output capture for one block
/// (docs/spec/eq.md › The panel › The analyser): the rings themselves and the chain's rows
/// among them, with each row's watch as the block began. Built once a block starts and
/// shared by every path that runs the chain's devices — [`Chain::advance`], the event
/// overflow's flush and `complete`'s rest, whose devices run through [`Chain::run`] — so a
/// watched device's every span is appended once, on a bus or a return too.
pub(crate) struct Capture<'a> {
    watched: [Option<spectrum::Watched>; spectrum::ALL_ROWS],
    spectrum: &'a spectrum::Spectrum,
    /// The transport's state for the block. While it is stopped, the chain buffer was
    /// cleared this block: no input but a live monitor's reaches it, so appends of nothing
    /// replace the ring's samples and the analyser's held spectrum decays towards silence
    /// (docs/spec/eq.md › The analyser: the line holds what was last read). A live monitor's
    /// input keeps the buffer from silence, so its appends still go.
    running: bool,
}

impl Capture<'_> {
    /// Appends the output span `from..to` of `buffer` of the device watched as `position` (its
    /// top-level index, or inside a group its [`spectrum::device_key`]) to its row's ring, after
    /// `run_device` ran it. Never allocates.
    pub(crate) fn append(&self, position: usize, buffer: &[f32], from: usize, to: usize) {
        self.append_rows(position, buffer, from, to, false);
    }

    /// Stores the live response of the device at top-level `position`, after it ran, for the panel
    /// that watches it on its own row (the EQ's moving cuts). Never allocates: the response is a
    /// table on the stack.
    pub(crate) fn respond(&self, position: usize, device: &dyn suhina_device_api::Device) {
        let row = position % spectrum::ROWS;
        let Some(watch) = self.watched.get(row).and_then(|watch| watch.as_ref()).filter(|w| w.device == position)
        else {
            return;
        };
        let mut values = [0.0f32; suhina_device_api::MAX_LIVE_RESPONSE];
        if device.live_response(&mut values) {
            self.spectrum.respond(row, watch.generation, &values);
        }
    }

    /// Appends the device at top-level `position`'s input span `from..to` of `buffer` to its rows'
    /// input rings, before `run_device` runs it, where a panel asks for the input. Never
    /// allocates.
    pub(crate) fn append_input(&self, position: usize, buffer: &[f32], from: usize, to: usize) {
        self.append_rows(position, buffer, from, to, true);
    }

    /// The span to every row that watches the device at `position`: its own row and the external
    /// one; `input`, to their input rings where they ask for it.
    fn append_rows(&self, position: usize, buffer: &[f32], from: usize, to: usize, input: bool) {
        let span = buffer.get(from * 2..to * 2).unwrap_or(&[]);
        if !self.running && span.iter().all(|sample| sample.abs() <= 1.0e-6) {
            return;
        }
        for row in [position % spectrum::ROWS, spectrum::EXTERNAL_ROW] {
            let Some(watch) =
                self.watched.get(row).and_then(|watch| watch.as_ref()).filter(|watch| watch.device == position)
            else {
                continue;
            };
            if input {
                if watch.input {
                    self.spectrum.append_input(row, watch.generation, span, to - from);
                }
            } else {
                self.spectrum.append(row, watch.generation, span, to - from);
            }
        }
    }
}

/// The plug-ins that run after another in its joint block, by slot index.
#[derive(Default)]
struct Joined {
    indices: [usize; MAX_JOINED],
    len: usize,
}

impl Joined {
    fn indices(&self) -> &[usize] {
        self.indices.get(..self.len).unwrap_or_default()
    }
}

/// Finds the plug-ins that can run after the one at `at` in the same round trip: the enabled
/// plug-ins after it in the same host process, up to the first built-in device or plug-in that
/// runs elsewhere or cannot take part now (disabled plug-ins pass the sound and are passed
/// over). Their slot indices go to `joined`, their numbers in the process to `members`.
///
/// The plug-in at `at` is handed its parameter events for the block's frames `from..to` first
/// ([`PluginSlot::automate`]), and so is each follower (none). A plug-in that has any runs on
/// its own and ends the run (a follower gets them at its own turn): a joint block carries one
/// event list, the first plug-in's, which every plug-in in it is given, so parameter values of
/// one plug-in would reach the others too, or not reach a follower at all.
///
/// For the same reason a plug-in told another song than the first one ends the run: the song
/// travels in that event list, so a follower after a plug-in with latency would hear the first
/// one's song, not the song of the sound it gets ([`PluginSlot::song_delay`]). Plug-ins with no
/// latency between them hear the same song and still share the round trip.
fn find_joined(
    slots: &mut [DeviceSlot],
    at: usize,
    (from, to): (usize, usize),
    joined: &mut Joined,
    members: &mut [u32; MAX_JOINED],
) {
    joined.len = 0;
    let Some((lead, song_delay)) = (match slots.get_mut(at) {
        Some(DeviceSlot::Plugin(first)) => {
            let automated = first.automate(from, to);
            first.joint().filter(|_| !automated).map(|joint| (joint, first.song_delay))
        }
        _ => None,
    }) else {
        return;
    };
    for (index, slot) in slots.iter_mut().enumerate().skip(at + 1) {
        let DeviceSlot::Plugin(plugin) = slot else { break };
        if !plugin.enabled {
            continue;
        }
        if plugin.has_params(from, to) || plugin.song_delay != song_delay {
            break;
        }
        let Some(joint) = plugin.joint().filter(|j| j.process == lead.process) else { break };
        let (Some(at_index), Some(member)) = (joined.indices.get_mut(joined.len), members.get_mut(joined.len)) else {
            break;
        };
        plugin.automate(from, to);
        *at_index = index;
        *member = joint.member;
        joined.len += 1;
    }
}

/// Whether the plug-in effect at `at` comes after an instrument: the track's notes end at the
/// instrument, and a plug-in effect after it (one with a MIDI input, such as a compressor MIDI
/// notes can trigger) gets none, as an effect on a mixer channel gets none of the notes its
/// instrument plays; another instrument after it still plays them
/// (`docs/spec/device-chains.md` › Instruments and their notes).
pub(crate) fn notes_ended(slots: &[DeviceSlot], at: usize) -> bool {
    let effect = slots.get(at).is_some_and(|s| matches!(s, DeviceSlot::Plugin(p) if !p.instrument));
    effect && slots.get(..at).is_some_and(|before| before.iter().any(crate::group::is_instrument))
}

/// Hands `span` (the block's frames `from..to`) with `events` to the plug-in at `at`, together
/// with the plug-ins after it that run in the same host process when there are any, each with
/// its parameter events for the span ([`find_joined`]). Returns what became of it and the slot to
/// go on with: [`Sent::Out`], wait with [`collect_plugins`]; [`Sent::Refused`], a miss already
/// counted for each (the sound passes, an instrument is silent); [`Sent::Unsupported`], nothing
/// was sent and the plug-in at `at` runs on its own. Never allocates.
#[allow(clippy::too_many_arguments)]
fn send_plugins(
    slots: &mut [DeviceSlot],
    at: usize,
    from_to: (usize, usize),
    span: &mut [f32],
    events: &[(usize, NoteEvent)],
    deadline: Option<Instant>,
    joined: &mut Joined,
    alone: bool,
) -> (Sent, usize) {
    let mut members = [0u32; MAX_JOINED];
    late_follower_times(slots, at);
    // A clip host runs on its own: its output is scaled and mixed before the next plug-in (#990).
    if alone {
        // Clip hosts skip find_joined, which normally delivers the lead slot's
        // parameter events. They still need the same events before processing.
        if let Some(DeviceSlot::Plugin(plugin)) = slots.get_mut(at) {
            plugin.automate(from_to.0, from_to.1);
        }
        joined.len = 0;
    } else {
        find_joined(slots, at, from_to, joined, &mut members);
    }
    if joined.len > 0
        && let Some(DeviceSlot::Plugin(first)) = slots.get_mut(at)
    {
        let followers = members.get(..joined.len).unwrap_or_default();
        match first.send_joint(span, events, followers, deadline) {
            Sent::Out => {
                // A late answer that came after `late_follower_times` looked is gone now.
                first.late_followers.len = 0;
                return (Sent::Out, at + 1);
            }
            Sent::Refused => {
                let next = joined.indices().last().map_or(at + 1, |last| last + 1);
                for &index in joined.indices() {
                    if let Some(DeviceSlot::Plugin(plugin)) = slots.get_mut(index) {
                        plugin.followed(span, events, Followed::Refused);
                    }
                }
                joined.len = 0;
                return (Sent::Refused, next);
            }
            Sent::Unsupported => joined.len = 0,
        }
    }
    joined.len = 0;
    match slots.get_mut(at) {
        Some(DeviceSlot::Plugin(plugin)) => {
            let sent = plugin.send(span, events, deadline);
            if sent == Sent::Out {
                plugin.late_followers.len = 0;
            }
            (sent, at + 1)
        }
        _ => (Sent::Unsupported, at + 1),
    }
}

/// Waits for the block [`send_plugins`] handed to the plug-in at `at`, puts the result in
/// `span` and tells the plug-ins that followed it in the block how it went. Returns the slot
/// to go on with. Never allocates.
fn collect_plugins(
    slots: &mut [DeviceSlot],
    at: usize,
    span: &mut [f32],
    events: &[(usize, NoteEvent)],
    deadline: Option<Instant>,
    joined: &mut Joined,
) -> usize {
    let answered = match slots.get_mut(at) {
        Some(DeviceSlot::Plugin(plugin)) => plugin.finish(span, deadline),
        _ => false,
    };
    let how = if answered { Followed::Answered } else { Followed::Late };
    let next = joined.indices().last().map_or(at + 1, |last| last + 1);
    if answered {
        follower_times(slots, at, joined.indices());
    } else if let Some(DeviceSlot::Plugin(first)) = slots.get_mut(at) {
        // Their times come with the late answer ([`late_follower_times`]).
        for (to, from) in first.late_followers.slots.iter_mut().zip(joined.indices()) {
            *to = *from;
        }
        first.late_followers.len = joined.len.min(MAX_JOINED);
    }
    for &index in joined.indices() {
        if let Some(DeviceSlot::Plugin(plugin)) = slots.get_mut(index) {
            plugin.followed(span, events, how);
        }
    }
    joined.len = 0;
    next
}

/// Hands each plug-in at `followers` (slot indices, in the joint block's order) the time it took
/// to process the answered joint block the plug-in at `at` sent, as the host measured it
/// (#1262). Never allocates.
fn follower_times(slots: &mut [DeviceSlot], at: usize, followers: &[usize]) {
    for (position, &index) in followers.iter().enumerate() {
        let time = match slots.get(at) {
            Some(DeviceSlot::Plugin(first)) => first.processor.as_ref().and_then(|p| p.follower_process_us(position)),
            _ => None,
        };
        if let (Some(time), Some(DeviceSlot::Plugin(plugin))) = (time, slots.get_mut(index))
            && let Some(processor) = plugin.processor.as_mut()
        {
            processor.followed_process_us(time);
        }
    }
}

/// Before the plug-in at `at` sends its next block: when its last joint block was late and its
/// answer has come since, the plug-ins that followed in it get their processing times from it.
/// Once a new block goes they are gone with the old answer, so they are let go of then too.
/// Never allocates.
fn late_follower_times(slots: &mut [DeviceSlot], at: usize) {
    let Some(DeviceSlot::Plugin(first)) = slots.get_mut(at) else { return };
    if first.late_followers.len == 0 {
        return;
    }
    let answered = first.processor.as_ref().is_some_and(|p| p.follower_process_us(0).is_some());
    if answered {
        // Copied out, in place: nothing is allocated.
        let late = *first.late_followers;
        first.late_followers.len = 0;
        follower_times(slots, at, late.slots());
    }
}

/// What [`Chain::place`] did with a processor.
pub(crate) enum Placed {
    /// It went into its slot; the processor that was there, if one was.
    Replaced(Option<Box<dyn PluginProcessor>>),
    /// The chain has no slot for it; here it is back.
    NoSlot(Box<dyn PluginProcessor>),
}

/// Runs a built-in or `.sd` device (slot `slot` of its chain) over the block's frames
/// `from..to`, split where a note event or a change of a parameter that follows a lane falls; at
/// one frame the parameter changes before the note. Each span gets the song position of its own
/// first frame.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_device(
    device: &mut Box<dyn Device>,
    slot: usize,
    buffer: &mut [f32],
    from: usize,
    to: usize,
    pending: &[(usize, NoteEvent)],
    lanes: &DeviceLanes,
    context: &ProcessContext,
    sample_rate: f64,
) {
    run_device_keyed(device, slot, buffer, (from, to, sample_rate), pending, lanes, context, None);
}

/// [`run_device`] for a device that reads `key` (sidechain), the block's frames of it, when it
/// has one: each span hands the device the same frames of the key.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_device_keyed(
    device: &mut Box<dyn Device>,
    slot: usize,
    buffer: &mut [f32],
    (from, to, sample_rate): (usize, usize, f64),
    pending: &[(usize, NoteEvent)],
    lanes: &DeviceLanes,
    context: &ProcessContext,
    key: Option<&[f32]>,
) {
    // Give context-dependent instruments the tempo before an event at frame zero.
    let at_context = |frame| lanes.context_span(slot, frame, to, context, sample_rate).0;
    let timed = lanes.has_context(slot);
    device.set_context(&if timed { at_context(from) } else { *context });
    let run_span = |device: &mut Box<dyn Device>, buffer: &mut [f32], mut from: usize, end: usize| {
        while from < end {
            let (heard, next) = lanes.context_span(slot, from, end, context, sample_rate);
            if timed {
                device.set_context(&heard);
            }
            process(device, buffer, from, next, &heard, key);
            from = next;
        }
    };
    let mut at_done = from;
    let mut changes = lanes.changes(slot, from, to).peekable();
    for &(at, event) in pending {
        let at = at.clamp(at_done, to);
        while let Some(change) = changes.next_if(|c| c.frame <= at) {
            run_span(device, buffer, at_done, change.frame.max(at_done));
            at_done = change.frame.max(at_done);
            if timed {
                device.set_context(&at_context(at_done));
            }
            device.set_param(change.param, change.value);
        }
        run_span(device, buffer, at_done, at);
        at_done = at;
        if timed {
            device.set_context(&at_context(at));
        }
        if let NoteEvent::Instance { id, event } = event {
            let _ = suhina_device_api::dispatch_note_instance(device.as_mut(), id, event);
        } else {
            device.event(event);
        }
    }
    for change in changes {
        run_span(device, buffer, at_done, change.frame.max(at_done));
        at_done = change.frame.max(at_done);
        if timed {
            device.set_context(&at_context(at_done));
        }
        device.set_param(change.param, change.value);
    }
    run_span(device, buffer, at_done, to);
    // MIDI producers conservatively retain protocol tails until bounded reclamation. Device
    // completion still frees its admission storage; adapters with host IDs consume it directly.
    if let Some(notes) = device.note_instances() {
        let mut finished = [None; 256];
        let _ = notes.drain_finished(&mut finished);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct EventSpan<'a> {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) context: &'a ProcessContext,
}

/// Runs a built-in MIDI effect (slot `slot` of its chain) over the block's frames `from..to`:
/// `events` (at block frames) go in, what it sends on goes to `output` (at block frames), split
/// where a parameter that follows a lane changes, a change at a frame coming before the events
/// at that frame. `input` is scratch for each span's events. Never allocates: the device gets
/// the room `output`'s capacity has left, at least as many events as it is handed (the block's
/// events never outnumber that capacity), and leaves out what does not fit, note-ons first.
pub(crate) fn run_midi_device(
    device: &mut Box<dyn Device>,
    slot: usize,
    events: &[(usize, NoteEvent)],
    input: &mut Vec<(usize, NoteEvent)>,
    output: &mut Vec<(usize, NoteEvent)>,
    lanes: &DeviceLanes,
    run: EventSpan<'_>,
) {
    output.clear();
    let mut start = run.from;
    let mut next = 0;
    for change in lanes.changes(slot, run.from, run.to) {
        let end = change.frame.clamp(start, run.to);
        if end > start {
            midi_span(device, events, &mut next, input, output, EventSpan { from: start, to: end, ..run }, false);
        }
        device.set_param(change.param, change.value);
        start = end;
    }
    midi_span(device, events, &mut next, input, output, EventSpan { from: start, ..run }, true);
}

/// One span `from..to` of [`run_midi_device`]: the events from `next` that fall before `to`
/// (all that are left, when `rest`) go through the device. An event outside the span is handed
/// over at its nearest frame, as `run_device` does.
fn midi_span(
    device: &mut Box<dyn Device>,
    events: &[(usize, NoteEvent)],
    next: &mut usize,
    input: &mut Vec<(usize, NoteEvent)>,
    output: &mut Vec<(usize, NoteEvent)>,
    span: EventSpan<'_>,
    rest: bool,
) {
    let EventSpan { from: start, to: end, context } = span;
    let frames = end.saturating_sub(start);
    let final_frame = frames.saturating_sub(1);
    input.clear();
    while let Some(&(at, event)) = events.get(*next)
        && (rest || at < end)
        && input.len() < input.capacity()
    {
        input.push((at.saturating_sub(start).min(final_frame), event));
        *next += 1;
    }
    let written = output.len();
    // The events of the block's later spans keep their room, so every span has room for at
    // least as many events as it hands over (ADR 0004 › 14).
    let later = events.len().saturating_sub(*next);
    output.resize(output.capacity().saturating_sub(later).max(written), (0, NoteEvent::AllNotesOff));
    let sent = match output.get_mut(written..) {
        Some(room) => device.process_events(context, frames, input, room),
        None => 0,
    };
    output.truncate(written + sent);
    for event in output.iter_mut().skip(written) {
        event.0 = (event.0 + start).min(start + final_frame);
    }
}

/// Adds `before` frames to hosted timing and to native automation inside a group. Added to
/// what each already has: a device inside a group was told the devices before it in its branch
/// as the group was built
/// (`SlotFactory::group`), and the group's own place adds the devices before the group.
pub(crate) fn set_song_delay(slot: &mut DeviceSlot, before: u32) {
    match slot {
        DeviceSlot::Plugin(plugin) => plugin.song_delay = plugin.song_delay.saturating_add(before),
        DeviceSlot::Group(group) => group.add_song_delay(before),
        DeviceSlot::Device(_) | DeviceSlot::MidiDevice(_) => {}
    }
}

fn process(
    device: &mut Box<dyn Device>,
    buffer: &mut [f32],
    from: usize,
    to: usize,
    context: &ProcessContext,
    key: Option<&[f32]>,
) {
    if to <= from {
        return;
    }
    let Some(span) = buffer.get_mut(from * 2..to * 2) else { return };
    match key.and_then(|key| key.get(from * 2..to * 2)) {
        Some(key) => device.process_keyed(context, key, span),
        None => device.process(context, span),
    }
}

/// A live fader factor over one block: from `from` at its first frame to `to` at its last, the
/// one-pole low pass a fader is smoothed with in OSS hosts (about 25 Hz), worked out per block.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LiveVolume {
    pub(crate) target: f32,
    now: f32,
    from: f32,
    to: f32,
    frames: usize,
}

impl Default for LiveVolume {
    fn default() -> Self {
        Self { target: 1.0, now: 1.0, from: 1.0, to: 1.0, frames: 1 }
    }
}

/// The equal-power factors of pan `pan` (-1 to 1) on centered gains: 1 and 1 centered, √2 and 0 at
/// the left end.
/// A live level's factor against the level a graph was built at: `level` clamped to the most a
/// fader or a send can be (+6 dB), or `None` when the ratio is not a finite `f32` (a built level
/// so small that the division overflows), so a hostile value never reaches the mix.
pub(crate) fn live_ratio(level: f64, built: f64) -> Option<f32> {
    let ratio = (level.min(suhina_model::automation::MAX_VOLUME) / built) as f32;
    ratio.is_finite().then_some(ratio)
}

pub(crate) fn pan_factors(pan: f64) -> (f32, f32) {
    let (left, right) = suhina_dsp::pan::gains(pan);
    ((left * std::f64::consts::SQRT_2) as f32, (right * std::f64::consts::SQRT_2) as f32)
}

impl LiveVolume {
    /// Moves to its target from `value`.
    pub(crate) fn start_at(&mut self, value: f32) {
        (self.now, self.from, self.to) = (value, value, value);
    }

    /// Where a level built at `was` and moved to by this factor stands against one built at `is`;
    /// `None` when that one is silent, or too low for the ratio to be a finite `f32`.
    pub(crate) fn carried(&self, was: f64, is: f64) -> Option<f32> {
        (is > 0.0).then(|| live_ratio(was * f64::from(self.now), is)).flatten()
    }

    /// A factor that comes up from silence to 1.
    pub(crate) fn rising() -> Self {
        Self { target: 1.0, now: 0.0, from: 0.0, to: 0.0, frames: 1 }
    }

    /// A factor at `value`, not moving.
    pub(crate) fn fixed(value: f32) -> Self {
        Self { target: value, now: value, from: value, to: value, frames: 1 }
    }

    /// Plans the next block of `frames` frames at `sample_rate`.
    pub(crate) fn plan(&mut self, frames: usize, sample_rate: f64) {
        self.from = self.now;
        let coefficient = (156.825 / sample_rate.max(1.0)).min(1.0);
        let left = (1.0 - coefficient).powi(i32::try_from(frames).unwrap_or(i32::MAX));
        let to = self.target + (self.now - self.target) * left as f32;
        self.to = if (to - self.target).abs() < 1e-5 { self.target } else { to };
        self.now = self.to;
        self.frames = frames.max(1);
    }

    /// The factor at frame `frame` of the block.
    pub(crate) fn at(&self, frame: usize) -> f32 {
        self.from + (self.to - self.from) * (frame as f32 / self.frames as f32)
    }

    /// Whether it is 1 through the block: nothing moved, or a move came back and settled.
    pub(crate) fn unity(&self) -> bool {
        self.from == 1.0 && self.to == 1.0
    }

    /// Whether it stays the same through the block.
    pub(crate) fn steady(&self) -> bool {
        self.from == self.to
    }
}

#[cfg(test)]
#[path = "chain_wait_tests.rs"]
mod wait_tests;

#[cfg(test)]
mod ara_adopt_tests {
    use super::*;

    /// Alignment tails move only between the same plug-in hosts in the same slots.
    #[test]
    fn adopt_keeps_alignment_only_for_the_same_host_layout() {
        let make = |layout: Vec<(u64, u32)>| AraHost::new(vec![8, 8, 0], 8, 8, layout);
        let fill = |host: &mut AraHost| {
            let mut sound = [1.0f32; 16];
            host.align[0].run(&mut sound);
        };
        let layout = vec![(1, 0), (2, 0), (3, 8)];
        let mut old = make(layout.clone());
        fill(&mut old);
        let mut same = make(layout);
        same.adopt(&mut old);
        let mut out = [0.0f32; 2];
        same.align[0].run(&mut out);
        assert_eq!(out, [1.0, 1.0], "the same host layout keeps its buffered tail");

        let mut old = make(vec![(1, 0), (2, 0), (3, 8)]);
        fill(&mut old);
        let mut reordered = make(vec![(2, 0), (1, 0), (3, 8)]);
        reordered.adopt(&mut old);
        let mut out = [0.0f32; 2];
        reordered.align[0].run(&mut out);
        assert_eq!(out, [0.0, 0.0], "reordered hosts start their alignment afresh");
    }
}

#[cfg(test)]
mod live_volume_tests {
    use super::*;
    use suhina_model::{AutomationLane, AutomationPoint, Channel, ChannelId};

    /// The left output of a passthrough chain fed ones, after a fader move to `volume` has
    /// settled, with a pan lane at the center when `pan_lane`.
    fn settled(volume: f64, pan_lane: bool) -> f32 {
        let mut chain = Chain::passthrough(TrackId(1), 0, 48_000);
        if pan_lane {
            let mut channel = Channel::new(ChannelId(1), "C1");
            channel.automation.push(AutomationLane {
                param: suhina_model::automation::PAN.into(),
                points: vec![AutomationPoint::new(0.0, 0.0)].into(),
                enabled: true,
            });
            chain.mix = MixLanes::new(&channel, 24_000.0, true, 48_000.0);
            assert!(chain.mix.is_some());
        }
        chain.built_volume = Some(1.0);
        chain.set_live_volume(volume);
        let mut out = vec![0.0; 256 * 2];
        for _ in 0..200 {
            chain.buffer.fill(1.0);
            chain.complete(256, &ProcessContext::default());
            out.fill(0.0);
            chain.mix(&mut out, &mut [], 256);
        }
        out.get(255 * 2).copied().unwrap_or_default()
    }

    /// The left output of a passthrough chain at `sample_rate`, fed ones, 2 ms after a fader
    /// move from 1 to 0: the first frame of the block after a 2 ms one.
    fn after_2_ms(sample_rate: u32) -> f32 {
        let mut chain = Chain::passthrough(TrackId(1), 0, sample_rate);
        chain.built_volume = Some(1.0);
        chain.set_live_volume(0.0);
        let frames = sample_rate as usize / 500;
        let mut out = vec![0.0; frames * 2];
        for _ in 0..2 {
            chain.buffer.fill(1.0);
            chain.complete(frames, &ProcessContext::default());
            out.fill(0.0);
            chain.mix(&mut out, &mut [], frames);
        }
        out[0]
    }

    /// A fader move fades in the same time whatever the device's rate.
    #[test]
    fn a_passthrough_fader_fades_in_the_same_time_at_any_rate() {
        let at_48k = after_2_ms(48_000);
        assert!(at_48k > 0.1 && at_48k < 0.9, "{at_48k}");
        for rate in [44_100, 96_000] {
            let other = after_2_ms(rate);
            assert!((other - at_48k).abs() < 1e-3, "{rate} Hz: {other} against {at_48k}");
        }
    }

    #[test]
    fn a_fader_move_is_heard_with_and_without_a_pan_lane() {
        assert!((settled(0.5, false) - 0.5).abs() < 1e-3);
        assert!((settled(0.5, true) - 0.5).abs() < 1e-3, "{}", settled(0.5, true));
    }
}

#[cfg(test)]
mod sd_tests {
    use super::*;

    #[test]
    fn midi_effect_preserves_block_offsets_after_a_partial_flush() {
        use suhina_device_sdk::{Connection, DeviceGraph, DeviceRole, Node, NodeKind};
        let mut graph = DeviceGraph::new("test.transpose", "Transpose", DeviceRole::MidiEffect);
        graph.nodes = vec![
            Node::new("in", NodeKind::MidiInput),
            Node::new("transpose", NodeKind::MidiTranspose { semitones: 12 }),
            Node::new("out", NodeKind::MidiOutput),
        ];
        graph.connections = vec![Connection::new("in", "transpose"), Connection::new("transpose", "out")];
        let mut effect: Box<dyn Device> = Box::new(suhina_device_sdk::GraphDevice::midi(&graph).unwrap());
        let events = [(150, NoteEvent::On { key: 60, velocity: 0.8 })];
        let mut input = Vec::with_capacity(1);
        let mut output = Vec::with_capacity(1);
        run_midi_device(
            &mut effect,
            0,
            &events,
            &mut input,
            &mut output,
            &DeviceLanes::none(),
            EventSpan { from: 100, to: 200, context: &ProcessContext::default() },
        );
        assert_eq!(output, [(150, NoteEvent::On { key: 72, velocity: 0.8 })]);
    }
}

#[cfg(test)]
mod span_tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use suhina_device_api::{DeviceError, DeviceInfo, Role};

    const SR: f64 = 48_000.0;
    /// Two beats per second: one beat is 24 000 frames.
    const PLAYING: ProcessContext = ProcessContext { tempo: 120.0, beat: 8.0, playing: true };
    const NOTE: NoteEvent = NoteEvent::On { key: 60, velocity: 0.8 };

    static RECORDER: DeviceInfo = DeviceInfo::new("test.recorder", "Recorder", Role::Effect, &[]);

    /// Notes the song position and length of every span it is given.
    struct Recorder(Arc<Mutex<Vec<(f64, usize)>>>);

    impl Device for Recorder {
        fn info(&self) -> &DeviceInfo {
            &RECORDER
        }
        fn prepare(&mut self, _sample_rate: f64) -> Result<(), DeviceError> {
            Ok(())
        }
        fn reset(&mut self) {}
        fn set_param(&mut self, _index: usize, _value: f64) {}
        fn param(&self, _index: usize) -> Option<f64> {
            None
        }
        fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
            if let Ok(mut spans) = self.0.lock() {
                spans.push((context.beat, buffer.len() / 2));
            }
        }
    }

    /// The spans a device is run over for frames 100..400 of a block with notes at 200 and 300.
    fn spans(context: &ProcessContext) -> Vec<(f64, usize)> {
        let spans = Arc::new(Mutex::new(Vec::new()));
        let mut device: Box<dyn Device> = Box::new(Recorder(Arc::clone(&spans)));
        let mut buffer = vec![0.0; 400 * 2];
        let pending = [(200, NOTE), (300, NOTE)];
        run_device(&mut device, 0, &mut buffer, 100, 400, &pending, &DeviceLanes::none(), context, SR);
        spans.lock().map(|s| s.clone()).unwrap_or_default()
    }

    #[test]
    fn each_span_gets_the_song_position_of_its_first_frame() {
        let beat = |frame: f64| 8.0 + frame / 24_000.0;
        assert_eq!(spans(&PLAYING), [(beat(100.0), 100), (beat(200.0), 100), (beat(300.0), 100)]);
    }

    #[test]
    fn a_stopped_transport_keeps_the_song_position_for_every_span() {
        let stopped = ProcessContext { playing: false, ..PLAYING };
        assert_eq!(spans(&stopped), [(8.0, 100), (8.0, 100), (8.0, 100)]);
    }

    /// The delay with its LFO synced to sixteenth notes at full depth on the time and the band,
    /// over a block of clicks, its frames split at `splits` by notes it ignores.
    fn synced_delay(splits: &[usize]) -> Vec<f32> {
        let Some(mut device) = suhina_device_registry::create("delay", 48_000.0) else { panic!("no delay") };
        let info = device.info().clone();
        let index = |id: &str| info.params.iter().position(|p| p.id == id).unwrap_or_else(|| panic!("{id}"));
        // Synced mode, 1/16 per cycle, the shortest time so the repeats are heard in one block.
        device.set_param(index("lfoMode"), 2.0);
        device.set_param(index("lfoSynced"), 17.0);
        device.set_param(index("lfoToTime"), 1.0);
        device.set_param(index("lfoToFilter"), 1.0);
        device.set_param(index("syncLeft"), 0.0);
        device.set_param(index("syncRight"), 0.0);
        device.set_param(index("timeLeft"), 0.002);
        device.set_param(index("timeRight"), 0.002);
        device.reset();
        let mut buffer: Vec<f32> = (0..2_048).map(|n| if n % 200 < 2 { 1.0 } else { 0.0 }).collect();
        let pending: Vec<_> = splits.iter().map(|&at| (at, NOTE)).collect();
        run_device(&mut device, 0, &mut buffer, 0, 1_024, &pending, &DeviceLanes::none(), &PLAYING, SR);
        buffer
    }

    #[test]
    fn a_split_block_sounds_like_a_whole_one() {
        let whole = synced_delay(&[]);
        let split = synced_delay(&[300, 700]);
        for (n, (a, b)) in whole.iter().zip(&split).enumerate() {
            assert!((a - b).abs() < 1e-5, "sample {n}: {a} whole against {b} split");
        }
    }
}

#[cfg(test)]
mod sampler_regressions {
    use super::*;
    #[test]
    fn sampler_fit_beats_follows_project_tempo_during_a_held_note() {
        let mut sampler = suhina_device_registry::create("sampler", 48_000.0).unwrap();
        sampler.samples().unwrap().load_sample(48000, 1, vec![0.2; 48000].into());
        for (id, value) in [("warp", 1.), ("warp_beats", 4.), ("attack", 0.), ("sustain", 1.)] {
            sampler.set_param(sampler.info().param_index(id).unwrap(), value);
        }
        let mut buffer = vec![0.; 960];
        let mut context = ProcessContext { tempo: 120., playing: true, ..ProcessContext::default() };
        run_device(
            &mut sampler,
            0,
            &mut buffer,
            0,
            480,
            &[(0, NoteEvent::On { key: 60, velocity: 1. })],
            &DeviceLanes::none(),
            &context,
            48_000.0,
        );
        assert!((sampler.samples_ref().unwrap().sample_position().unwrap() - 0.005).abs() < 1e-6);
        context.tempo = 60.;
        run_device(&mut sampler, 0, &mut buffer, 0, 480, &[], &DeviceLanes::none(), &context, 48_000.0);
        assert!((sampler.samples_ref().unwrap().sample_position().unwrap() - 0.0075).abs() < 1e-6);
        sampler.set_param(sampler.info().param_index("warp_beats").unwrap(), 2.);
        run_device(&mut sampler, 0, &mut buffer, 0, 480, &[], &DeviceLanes::none(), &context, 48_000.0);
        assert!((sampler.samples_ref().unwrap().sample_position().unwrap() - 0.0125).abs() < 1e-6);
    }
    #[test]
    fn first_beat_slice_uses_context_before_frame_zero_note() {
        let mut sampler = suhina_device_registry::create("sampler", 48_000.0).unwrap();
        let source =
            std::sync::Arc::new(crate::AudioData { sample_rate: 48000, channels: 1, samples: vec![0.5; 96000] });
        sampler.samples().unwrap().load_shared_sample(48000, 1, source.clone());
        assert_eq!(std::sync::Arc::strong_count(&source), 2, "PCM must be shared");
        for (id, value) in [("playback", 3.), ("slice_by", 1.), ("sensitivity", 0.4), ("attack", 0.), ("sustain", 1.)] {
            sampler.set_param(sampler.info().param_index(id).unwrap(), value);
        }
        let mut context = ProcessContext { tempo: 60., ..ProcessContext::default() };
        let mut buffer = vec![0.; 2048];
        run_device(
            &mut sampler,
            0,
            &mut buffer,
            0,
            1024,
            &[(0, NoteEvent::On { key: 60, velocity: 1. })],
            &DeviceLanes::none(),
            &context,
            48_000.0,
        );
        for _ in 0..28 {
            run_device(&mut sampler, 0, &mut buffer, 0, 1024, &[], &DeviceLanes::none(), &context, 48_000.0);
        }
        assert!(buffer.iter().any(|s| *s > 0.1), "one-beat slice at 60 BPM must outlast half a second");
        context.tempo = 120.;
        sampler.reset();
        run_device(
            &mut sampler,
            0,
            &mut buffer,
            0,
            1024,
            &[(0, NoteEvent::On { key: 60, velocity: 1. })],
            &DeviceLanes::none(),
            &context,
            48_000.0,
        );
        for _ in 0..28 {
            run_device(&mut sampler, 0, &mut buffer, 0, 1024, &[], &DeviceLanes::none(), &context, 48_000.0);
        }
        assert!(buffer.iter().all(|s| *s == 0.), "one-beat slice at 120 BPM ends after half a second");
    }
}

#[cfg(test)]
mod jump_tests {
    use super::*;

    /// A jump releases the notes between two blocks, when `done` is still where the previous
    /// block ended; the notes it starts come in the next block. The releases must come first.
    #[test]
    fn a_release_before_a_block_comes_before_the_notes_the_block_starts() {
        let mut chain = Chain::passthrough(TrackId(0), 0, 48_000);
        chain.instrument = true;
        chain.note_on(0, 0, 60, 1.0, 1_000_000);
        chain.pending.clear();
        chain.done = 1023;
        chain.release_all(0);
        chain.begin(1024, None);
        chain.note_on(0, 0, 60, 1.0, 1_000_000);
        assert!(chain.pending.iter().all(|&(frame, _)| frame == 0), "{:?}", chain.pending);
        assert!(matches!(chain.pending.last(), Some((_, NoteEvent::On { key: 60, .. }))));
    }
}

#[cfg(test)]
mod capture_position_tests {
    use super::*;

    /// A passthrough chain with one sine slot and no position entry for it: with the capture
    /// indexing `positions` this panicked inside the audio callback; the `.get` skips the
    /// capture instead and the device itself still runs.
    fn chain_with_untracked_slot() -> Chain {
        let mut chain = Chain::passthrough(TrackId(0), 0, 48_000);
        chain.slots.push(DeviceSlot::Device(Box::new(SineTones::new(48_000))));
        chain.spectrum = Some(std::sync::Arc::new(spectrum::Spectrum::new()));
        chain.instrument = true;
        chain.note_on(0, 0, 60, 1.0, 1_000_000);
        chain
    }

    fn assert_sine_ran(chain: &Chain, pass: &str) {
        let peak = chain.buffer.iter().fold(0.0f32, |max, &sample| max.max(sample.abs()));
        assert!(peak > 0.01, "{pass}: the device did not run (peak {peak})");
    }

    #[test]
    fn a_slot_without_a_position_skips_its_capture_and_still_runs_in_advance() {
        let mut chain = chain_with_untracked_slot();
        chain.begin(1024, None);
        chain.advance(1024, &ProcessContext::default());
        assert_sine_ran(&chain, "advance");
    }

    #[test]
    fn a_slot_without_a_position_skips_its_capture_and_still_runs_in_run() {
        let mut chain = chain_with_untracked_slot();
        chain.run(1024);
        assert_sine_ran(&chain, "run");
    }
}
