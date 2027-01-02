// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Suhina project model: the project as pure data, with no audio or UI dependencies.
//!
//! The model is DAW-neutral (see `docs/decisions/0001-daw-neutral-model.md`): tracks and mixer
//! channels are separate, clip contents live in a pool and are placed by clips, and data a format
//! importer cannot map is kept verbatim in [`Extensions`].

use std::collections::HashSet;
use std::fmt;

mod audio_data;
pub mod automation;
mod build;
mod clip_audio;
mod comping;
mod eq_slots;
pub mod expression;
mod groups;
mod id_list;
mod ids;
mod instrument_profile;
mod lane_layout;
pub mod lfo;
pub mod names;
mod tempo;

pub use tempo::{
    BarPosition, MAX_BPM, MAX_CHANGE_BEAT, MAX_DENOMINATOR, MAX_TEMPO_CHANGES, MAX_TIME_SIGNATURE_CHANGES, MIN_BPM,
    Meter, TempoMap, TempoPoint, TimeSignatureChange, valid_bpm,
};

pub use audio_data::{AudioData, AudioPool};
pub use clip_audio::{
    AraStage, CLIP_GAIN_MAX_DB, CLIP_TEMPO_RANGE, ClipAudio, ENVELOPE_RANGE, FORMANTS_RANGE, GAIN_POINT_RANGE,
    GRAIN_RANGE, GainPoint, MAX_GAIN_POINTS, SCATTER_RANGE, SliceAt, SliceTail, TRANSPOSE_RANGE, TempoSource,
    WarpSettings, db_to_gain, envelope_db_at, gain_to_db, max_clip_gain,
};
pub use expression::{
    ExpressionError, ExpressionKind, ExpressionPoint, JoinError, MAX_CONTENT_EXPRESSION_POINTS, MAX_CURVE_POINTS,
    MAX_PITCH_SEMITONES, NoteExpression,
};
pub use groups::{
    Branch, DeviceGroup, MACROS, MAX_BRANCHES, MAX_CHOKE_GROUP, MAX_DEVICE_GROUP_DEPTH, MAX_DEVICES, MAX_DRUM_PADS,
    MAX_MACRO_MAPPINGS, MAX_RETURNS, Macro, MacroMapping, MappedDevice, ReturnChain, count_devices, device_at,
    device_at_mut, group_depth as device_group_depth, has_groups, velocity_step, visit_devices_mut, walk_devices,
};
pub use lfo::{Lfo, MAX_NOTE_LFOS, NoteLfo, Wave as LfoWave};

/// The extension of a Suhina project file, without the dot.
pub const PROJECT_EXTENSION: &str = "suhina";

/// Whether `path` names a project file by its extension, `.suhina` in either case. A device preset
/// ends the same way and is not one.
pub fn is_project_file(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(PROJECT_EXTENSION)) && !is_preset_file(path)
}

/// Whether `path` names a device preset by its ending, `.preset.suhina` in either case, as in
/// `Warm FM Bass.fm-synth.preset.suhina` ([ADR 0014](docs/decisions/0014-stock-presets.md)).
pub fn is_preset_file(path: &std::path::Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().ends_with(".preset.suhina"))
}
pub use eq_slots::{
    EQ_PASSING, eq_device_legacy_types, eq_device_to_slots, eq_drop_passing, eq_legacy_type, eq_legacy_types,
    eq_slot_id, eq_two_curves_to_slots,
};
pub use id_list::{Entry, IdList, ListId};
pub use ids::{ClipId, ClipPlace, DeviceId, IdsExhausted, LaneId, MarkerId, NoteId, PointId, SceneId, TempoPointId};
pub use lane_layout::{LaneGroup, LaneLayout, LaneRef, MAX_GROUP_NAME, MAX_LAYOUT_GROUPS, MAX_LAYOUT_LANES};

mod instrument_source;
mod launch;
pub use instrument_source::InstrumentSourceIdentity;
mod mapping;
mod modulation;
mod overlap;
mod roll;
mod scale;
mod shared;
mod strings_controls;
mod swing;
pub use launch::{LaunchMode, LaunchQuantization, LaunchSettings};
pub use mapping::{ControllerMapping, KEY_NAME_MAX, MAX_MAPPINGS, MappingSource, MappingTarget};
pub use modulation::{MAX_CHANNEL_MODULATIONS, MAX_LFO_MAPPINGS, MAX_MODULATIONS, ModulationMapping};
pub use overlap::{AudioOverlap, AudioOverlaps, MAX_AUDIO_OVERLAPS, OverlapClip, TOUCH_TOLERANCE};
pub use roll::{RollFor, RollPlace, note_roll, played_velocity};
pub use scale::{ROOT_NAMES, Scale, ScaleMode};
pub use shared::{Bytes, Shared};
pub use strings_controls::{
    STRING_DEVICES, is_string_device, string_device_legacy_controls, string_devices_legacy_controls,
    string_host_legacy_value, string_legacy_label, string_legacy_normalized_value, string_legacy_range,
    string_legacy_value,
};
pub use swing::{ClipSwing, SWING_RANGE, on_eighth, swung};

/// Identifies a [`Track`] within a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrackId(pub u32);

impl TrackId {
    /// The main channel, which has no track of its own: commands, the engine and the views name
    /// it by this id where they name a track ([`Project::channel_of_track`], #687). No track has
    /// it; the largest id is never handed out to one.
    pub const MAIN: Self = Self(u32::MAX);
}

/// Identifies a [`Channel`] within a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChannelId(pub u32);

/// Identifies a [`ClipContent`] within a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContentId(pub u32);

/// How deep groups nest: a track is inside at most this many groups (its parent, the parent's
/// parent and so on). Deep enough for any real project, small enough that walking up a track's
/// groups is always short.
pub const MAX_GROUP_DEPTH: usize = 16;

/// A Suhina project.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Project {
    pub transport: Transport,
    /// The mixer's crossfader: 0 at the A end, 1 at the B end, centered by default
    /// (`docs/spec/crossfader.md`).
    pub crossfader: Crossfader,
    pub tracks: Vec<Track>,
    pub channels: Vec<Channel>,
    /// Shared pool of clip contents; clips refer to these by id.
    pub contents: Vec<ClipContent>,
    pub arrangement: Arrangement,
    pub launcher: Launcher,
    pub extensions: Extensions,
    /// The scale a new MIDI clip takes, if any; clips made before it was set keep theirs
    /// ([ADR 0001](../../docs/decisions/0001-daw-neutral-model.md) › Amendment: clip scales).
    pub default_scale: Option<Scale>,
    /// The project's controller mappings: keys and MIDI notes that run a command, so far the
    /// launch commands of slots, scenes and stop buttons (ADR 0019 › Amendment: launch keys are
    /// controller mappings). A mapping whose track is gone stays, unused, so an undo brings it back
    /// working; deleting a scene removes the mappings on it, and undo restores them.
    pub controller_mappings: Vec<ControllerMapping>,
    /// The project's LFO modulation mappings: each LFO device's slots driving parameters of
    /// built-in, `.sd` or hosted plug-in devices on the same channel (`docs/spec/lfo.md`). A
    /// mapping whose devices are gone is dropped by the session after an edit.
    pub modulations: Vec<ModulationMapping>,
    /// How each channel's automation lanes are laid out in the Arrangement view: the lanes
    /// mounted under its track's top lane and their groups (#1322). A channel with none shows
    /// the lanes that have points; a layout of a channel that is gone stays, unused, so an undo
    /// brings it back.
    pub lane_layouts: Vec<LaneLayout>,
    /// The page each device's panel shows (`#page`, docs/spec/sdk-custom-ui.md › Compact and
    /// expanded panels), for the devices that left the first one, so a panel opens where it was
    /// left. View state: saved with the project, never part of the sound or an undo step.
    pub panel_pages: Vec<PanelPage>,
    /// The devices shown folded to a strip in their chain (#1082), by id: how the device chains
    /// look, saved with the project, nothing the engine plays. A device that is gone stays,
    /// unused, so an undo of its removal brings it back folded.
    pub collapsed_devices: Vec<DeviceId>,
    /// The next id a clip, an arrangement lane or a scene gets: the three kinds share this
    /// counter, and a value is never handed out twice, deleted objects' included
    /// ([ADR 0025](../../docs/decisions/0025-object-identity.md)). Allocate with
    /// [`Project::new_clip_id`] and its neighbours; 0 means nothing was handed out yet.
    pub next_id: u32,
}

/// A device's panel page: the device by its id and the page it shows, 1 to [`MAX_PANEL_PAGE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelPage {
    pub device: DeviceId,
    pub page: u16,
}

/// The highest panel page a device may show (pages run from 0).
pub const MAX_PANEL_PAGE: u16 = 15;
/// Most panel pages a project keeps.
pub const MAX_PANEL_PAGES: usize = 65_536;

impl Project {
    /// The page the panel of `device` shows: 0 unless it was left on another.
    pub fn panel_page(&self, device: DeviceId) -> u16 {
        self.panel_pages.iter().find(|p| p.device == device).map_or(0, |p| p.page)
    }

    /// Keeps `page` (clamped to [`MAX_PANEL_PAGE`]) as the page `device`'s panel shows; the first
    /// page is kept by keeping nothing. Returns whether it changed.
    pub fn set_panel_page(&mut self, device: DeviceId, page: u16) -> bool {
        let page = page.min(MAX_PANEL_PAGE);
        if self.panel_page(device) == page {
            return false;
        }
        self.panel_pages.retain(|p| p.device != device);
        if page > 0 && self.panel_pages.len() < MAX_PANEL_PAGES {
            self.panel_pages.push(PanelPage { device, page });
        }
        true
    }
}

/// The song's tempo and time signature: `tempo_bpm` and `time_signature` hold from the start,
/// and the changes take over later in the song (`docs/spec/tempo-map.md`). Convert beats to time
/// and bars with [`Transport::tempo_map`] and [`Transport::meter`], never with `tempo_bpm` alone.
#[derive(Debug, Clone, PartialEq)]
pub struct Transport {
    pub tempo_bpm: f64,
    pub time_signature: TimeSignature,
    /// The arrangement's loop region, in beats from the start: kept while looping is off, so
    /// turning it on again repeats the same span ([`Transport::looping`]).
    pub loop_range: Option<LoopRange>,
    /// Whether playback repeats the loop region.
    pub loop_enabled: bool,
    /// Tempo changes after beat 0, in order of beat.
    /// In beat order, each with its id (#763 › 1).
    pub tempo_changes: IdList<TempoPointId, TempoPoint>,
    /// Time-signature changes after bar 0, in order of bar.
    pub time_signature_changes: Vec<TimeSignatureChange>,
    /// The project's swing, 0 to 1 ([`SWING_RANGE`]): every MIDI clip that has no swing of its own
    /// plays with it (#1221).
    pub swing: f64,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            tempo_bpm: 120.0,
            time_signature: TimeSignature { numerator: 4, denominator: 4 },
            loop_range: None,
            loop_enabled: false,
            tempo_changes: IdList::new(),
            time_signature_changes: Vec::new(),
            swing: 0.0,
        }
    }
}

impl Transport {
    /// The span playback repeats: the loop region while looping is on and the region is valid.
    pub fn looping(&self) -> Option<LoopRange> {
        self.loop_range.filter(|r| self.loop_enabled && r.is_valid_region())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeSignature {
    pub numerator: u8,
    pub denominator: u8,
}

/// What a track can play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ContentKinds {
    pub notes: bool,
    pub audio: bool,
}

/// A node in the project structure: an instrument or audio track, a group, or a return.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub color: Option<Rgb>,
    pub content: ContentKinds,
    /// The mixer strip this track plays through, if any.
    pub channel: Option<ChannelId>,
    /// The group track this track belongs to, if any. Groups nest: a group's own `parent` is
    /// the group it is inside, at most [`MAX_GROUP_DEPTH`] levels deep and never in a cycle.
    pub parent: Option<TrackId>,
    /// Which MIDI controllers the track hears while it is armed (ADR 0017).
    pub midi_input: MidiInput,
    /// Where the notes the track plays also go: nowhere, a MIDI output port, or another track
    /// (`docs/spec/midi-output.md`).
    pub midi_output: MidiOutput,
    /// Which channels of the audio input the track hears, and when (ADR 0017).
    pub audio_input: AudioInput,
    /// A presentation folder: a track without a channel that only gathers the tracks inside it
    /// (`parent`) in view, playing nothing and changing nothing they play (#1416).
    pub folder: bool,
    /// Which side of the mixer's crossfader this track is on: A, B, or off (heard on both).
    /// A group's assign governs its children until it is off (`docs/spec/crossfader.md`).
    pub crossfade_assign: CrossfadeAssign,
    /// Frozen: its chain before the fader plays from a render kept outside the project instead of
    /// running its devices (`docs/spec/track-freeze.md`). The project records only this flag.
    pub frozen: bool,
    /// A bus (`docs/spec/buses.md`): a track that plays the sum of what other tracks send and
    /// play into it, on a [`ChannelRole::Submix`] channel as a group's. No track is inside it, it
    /// is inside none, and it holds no clips; unlike a group it stays when nothing feeds it.
    pub bus: bool,
    /// An FX track put among the other tracks (`docs/spec/fx-tracks.md`): it scrolls with them even
    /// where only FX tracks follow it, which by themselves stay at the views' edge.
    pub among_tracks: bool,
    pub extensions: Extensions,
}

/// What a track hears of the audio input device (a microphone, a guitar), and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AudioInput {
    pub channels: InputChannels,
    pub monitor: Monitor,
}

/// The channels of the audio input device a track hears, counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputChannels {
    /// None: the track has no audio input.
    #[default]
    None,
    /// One channel, heard in the middle (then panned by the track).
    Mono(u16),
    /// This channel on the left and the next one on the right.
    Stereo(u16),
}

/// When a track's live input is heard through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Monitor {
    /// While the track is armed.
    #[default]
    Auto,
    /// Always.
    In,
    /// Never; the input is only recorded.
    Off,
}

/// The highest audio input channel a track can name.
pub const MAX_INPUT_CHANNEL: u16 = 256;

/// Which MIDI controllers a track records and monitors: a port, or every one, or none,
/// one channel or every one, and when the live input is heard.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MidiInput {
    pub port: MidiPort,
    /// 1 to 16, or `None` for every channel.
    pub channel: Option<u8>,
    pub monitor: Monitor,
}

/// The MIDI input port a track hears.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MidiPort {
    /// Every port that is on.
    #[default]
    All,
    /// One port, by the name the system gives it; a port that is not there plays nothing.
    Named(String),
    /// No port: the track is not played from a controller.
    Nothing,
}

/// Where a track's notes go besides its own instrument (`docs/spec/midi-output.md`): the notes
/// after its MIDI effects, its clips' and the ones played through it, on one channel.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MidiOutput {
    pub target: MidiTarget,
    /// 1 to 16, or `None` for every channel: a port then gets channel 1, and a track takes the
    /// notes whatever channel its input listens to.
    pub channel: Option<u8>,
}

/// The destination of a track's MIDI output.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MidiTarget {
    /// The notes go nowhere else.
    #[default]
    Nothing,
    /// A MIDI output port, by the name the system gives it; a port that is not there gets nothing.
    Port(String),
    /// Another track's input, as if played on it (its input's channel filter applies).
    Track(TrackId),
}

impl MidiOutput {
    /// The MIDI channel a port gets, 0 to 15: the chosen one, or channel 1 for every channel.
    pub fn port_channel(&self) -> u8 {
        self.channel.and_then(|c| c.checked_sub(1)).unwrap_or(0).min(15)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// The color a new MIDI track or clip gets (and every new track with *One color*).
pub const NEW_MIDI_COLOR: Rgb = Rgb(0x57, 0xC0, 0xFF);

/// The color a new audio track or clip gets.
pub const NEW_AUDIO_COLOR: Rgb = Rgb(0xFF, 0x99, 0x39);

/// What a track saved without a color of its own (a project from before tracks stored one)
/// shows, by its place among the tracks: these four in turn. Fixed, since it says what a saved
/// file means: such a track looks the same in every theme and every version.
pub const LEGACY_TRACK_COLORS: [Rgb; 4] =
    [Rgb(0xFF, 0x9A, 0x3C), Rgb(0xF2, 0xD5, 0x41), Rgb(0x4F, 0xC3, 0xF7), Rgb(0xB3, 0x8B, 0xFF)];

impl Project {
    /// Gives every track without a color of its own the one it shows
    /// ([`LEGACY_TRACK_COLORS`] by its place), so every track has its own.
    pub fn fill_track_colors(&mut self) {
        for (place, track) in self.tracks.iter_mut().enumerate() {
            track.color.get_or_insert(LEGACY_TRACK_COLORS[place % LEGACY_TRACK_COLORS.len()]);
        }
    }

    /// Keeps the Launcher's columns in the project's track order, as the Launcher view shows
    /// them. Columns for tracks the project does not list stay at the end in their old order.
    pub fn order_launcher_columns(&mut self) {
        let places: std::collections::HashMap<TrackId, usize> =
            self.tracks.iter().enumerate().map(|(index, track)| (track.id, index)).collect();
        self.launcher.columns.sort_by_key(|column| places.get(&column.track).copied().unwrap_or(usize::MAX));
    }
}

/// Which side of the mixer's crossfader a track is assigned to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CrossfadeAssign {
    A,
    B,
    /// Heard on both sides; the default.
    #[default]
    Off,
}

impl CrossfadeAssign {
    /// The next assign a strip's A/B/off button cycles to: A to B to off to A.
    pub fn next(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::Off,
            Self::Off => Self::A,
        }
    }
}

/// The mixer's crossfader value: 0 at the A end, 1 at the B end, centered by default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossfader(pub f64);

impl Crossfader {
    /// The centered value a new project and a double-clicked crossfader have.
    pub const CENTER: f64 = 0.5;
}

impl Default for Crossfader {
    fn default() -> Self {
        Self(Self::CENTER)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChannelRole {
    #[default]
    Regular,
    Master,
    /// A return/effect channel fed by sends.
    Effect,
    Submix,
}

/// A mixer strip.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub id: ChannelId,
    pub name: String,
    pub role: ChannelRole,
    /// Linear gain; 1.0 is unity.
    pub volume: f64,
    /// -1.0 is hard left, 0.0 center, 1.0 hard right.
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// Also heard on the cue output (headphones), so it can be listened to apart from the main
    /// mix; the main mix does not change.
    pub cue: bool,
    /// Where the channel's output goes; `None` means the audio output (the master).
    pub output: Option<ChannelId>,
    pub sends: Vec<Send>,
    pub devices: Vec<Device>,
    /// The channel's mixer parameters over the arrangement: lanes for `volume` (linear gain, as
    /// `volume`), `pan` (-1 to 1) and `mute` (0 or 1).
    pub automation: Vec<AutomationLane>,
    pub extensions: Extensions,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Send {
    pub target: ChannelId,
    /// Linear gain; 1.0 is unity.
    pub level: f64,
    pub pre_fader: bool,
}

/// The input count distinguishing two builds of a VST2 effect with the same id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vst2Inputs {
    Mono = 1,
    Stereo = 2,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeviceKind {
    /// A Suhina device, by its stable id.
    Builtin(String),
    /// A data-only effect graph, stored as `.sd` JSON in `Device::state`.
    Sd,
    /// A user-authored Faust device (`ADR 0043`), run by the plug-in host: the `.dsp` source's
    /// path as the project stores it.
    Faust {
        path: String,
    },
    Clap {
        id: String,
    },
    /// `id` is the 16-byte class id as 32 hex digits.
    Vst3 {
        id: String,
    },
    /// `id` is the plug-in's 32-bit unique id.
    Vst2 {
        id: u32,
        /// Absent on imports, older projects and plug-ins without a known mono or stereo build.
        inputs: Option<Vst2Inputs>,
    },
    /// An Audio Unit (AUv2), by its component triple (`aufx/lpas/appl`): the type, subtype and
    /// manufacturer codes.
    Au {
        id: String,
    },
    /// An Audio Unit v3 app extension, by its component triple prefixed `au3:`: the type,
    /// subtype and manufacturer codes.
    Au3 {
        id: String,
    },
    /// A device native to another DAW that Suhina cannot run, kept as a placeholder so the
    /// chain keeps its shape. `format` names the source format (`"als"`), `id` the device type.
    Foreign {
        format: String,
        id: String,
    },
    /// Devices of Suhina's own that hold other devices in parallel branches
    /// (`docs/spec/device-groups.md`).
    Group(Box<DeviceGroup>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// Which device this is; [`DeviceId::NONE`] until the project gives it one
    /// ([`Project::assign_ids`]). A copy of a device is a new device and gets a new id.
    pub id: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
    pub enabled: bool,
    /// Plug-in state, handed back to the plug-in unchanged; for `DeviceKind::Sd`, the embedded
    /// validated `.sd` graph JSON. For VST2 it is the standard VST2
    /// bank (an `.fxb` file's contents), which also a VST3 version standing in for the plug-in
    /// reads; for VST3 it is the component's state.
    pub state: Option<Bytes>,
    /// Parameter values set on the device. A built-in effect or instrument's
    /// (`DeviceKind::Builtin`) go by the parameter's stable id; a plug-in's by its parameter id
    /// (the number the plug-in gives it, written in decimal) in the plug-in's own range, and are
    /// set over the state it loads with. Parameters that are not listed keep their defaults (a
    /// plug-in's, what its state says).
    pub params: Vec<DeviceParam>,
    /// The plug-in parameters its generated panel leaves out, by the plug-in's parameter id
    /// (`device.setPluginParamShown`). A hidden parameter keeps its value and automation; only
    /// the panel stops showing it. Empty for every device but a plug-in the user configured.
    /// Kept sorted and without duplicates, as the file and setters write it.
    pub hidden_params: Vec<u32>,
    /// The plug-in parameters its generated panel draws as a knob instead of a slider, by the
    /// plug-in's parameter id (`device.setPluginParamControl`). Empty: every one it draws as a
    /// slider, a switch staying a switch. Kept sorted and without duplicates.
    pub knob_params: Vec<u32>,
    /// The device's parameters over the arrangement, one lane per parameter (by the same id as
    /// in `params`), for plug-ins and built-in effects and instruments alike.
    pub automation: Vec<AutomationLane>,
    /// The channel's ARA plug-in that edits its clips (ADR 0033 › 2, #990): always its first
    /// device, not shown in its device list.
    pub clip_host: bool,
    /// The device's ports that read another channel's signal: its key, or sidechain
    /// (`docs/spec/sidechain.md`). Empty for almost every device; at most one entry.
    pub inputs: Vec<DeviceInput>,
    /// It is an instrument whatever its plug-in is now: a hosted device's role while its plug-in
    /// is missing, or a placeholder (`DeviceKind::Foreign`) that takes notes and plays silence
    /// (#1416). Imports set it; a device added by the user takes its role from its plug-in.
    pub instrument: bool,
    pub extensions: Extensions,
}

/// A port of a device that reads a signal other than the device's own input: a key
/// (`docs/spec/sidechain.md` › Model).
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInput {
    /// Which port reads it: `"key"` for a built-in detector or a plug-in's first auxiliary input,
    /// or the plug-in's own name for that input (`"Stereo Side Chain"`).
    pub port: String,
    pub source: SignalPoint,
    /// The key's level before the device reads it, linear: 1 leaves it as the source has it.
    pub gain: f64,
    /// Whether the device reads it: off, the device hears its own input again, and the source,
    /// tap and gain stay for when it is switched back on.
    pub enabled: bool,
}

impl DeviceInput {
    /// The port every key goes to by default.
    pub const KEY: &'static str = "key";
    /// The highest gain a key takes (+24 dB).
    pub const MAX_GAIN: f64 = 15.848_931_924_611_133;

    /// A key from `channel` at `tap`, at unity gain, on the default port.
    pub fn key(channel: ChannelId, tap: TapPoint) -> Self {
        Self { port: Self::KEY.into(), source: SignalPoint::Channel { channel, tap }, gain: 1.0, enabled: true }
    }
}

/// Where a key is read: a channel at one of its tap points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalPoint {
    Channel { channel: ChannelId, tap: TapPoint },
}

impl SignalPoint {
    /// The channel the point reads.
    pub fn channel(self) -> ChannelId {
        match self {
            Self::Channel { channel, .. } => channel,
        }
    }

    pub fn tap(self) -> TapPoint {
        match self {
            Self::Channel { tap, .. } => tap,
        }
    }
}

/// Where in a channel's signal a key is taken (`docs/spec/sidechain.md` › Tap points).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TapPoint {
    /// What plays on the channel's track, before its devices and its fader.
    PreFx,
    /// The channel's devices' output, before its fader. The default.
    #[default]
    PostFx,
    /// The channel's output after its fader, mute and pan.
    PostFader,
}

impl TapPoint {
    pub const ALL: [Self; 3] = [Self::PreFx, Self::PostFx, Self::PostFader];

    /// The name the commands and the project file use.
    pub fn name(self) -> &'static str {
        match self {
            Self::PreFx => "preFx",
            Self::PostFx => "postFx",
            Self::PostFader => "postFader",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(name))
    }
}

/// Maximum persisted manual slice boundaries per source.
pub const MAX_SAMPLE_SLICES: usize = 4096;

/// How many parameter ids one device may keep out of its generated panel: as many as a plug-in
/// may list (`MAX_PARAMS` in the plug-in protocol), so the parameter manager can hide every
/// parameter it lists.
pub const MAX_HIDDEN_PARAMS: usize = 1 << 16;

/// How many of a device's parameters may be drawn as knobs instead of sliders: the same cap.
pub const MAX_KNOB_PARAMS: usize = 1 << 16;

/// Maximum parameters in a device's persisted controller-dial map.
pub const MAX_PARAMETER_MAP: usize = 512;
/// Maximum named controller-dial configurations stored on one device.
pub const MAX_PARAMETER_MAP_CONFIGS: usize = 32;
/// Longest configuration name stored on a device, in bytes.
pub const MAX_PARAMETER_MAP_NAME_BYTES: usize = 64;
/// Longest parameter id stored in a controller-dial map, in bytes.
const MAX_PARAMETER_ID_BYTES: usize = 128;

/// A device's persisted controller-dial mapping: the current enabled parameters in controller
/// order, the selected saved configuration's name, and every named configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParameterMapState {
    pub current: Vec<String>,
    pub active: Option<String>,
    pub configs: Vec<(String, Vec<String>)>,
}

fn validate_parameter_map_ids(ids: &[String]) -> Result<(), &'static str> {
    if ids.len() > MAX_PARAMETER_MAP {
        return Err("a parameter map holds at most 512 parameters");
    }
    for (index, id) in ids.iter().enumerate() {
        if id.is_empty() || id.len() > MAX_PARAMETER_ID_BYTES {
            return Err("mapped parameter ids are 1 to 128 bytes");
        }
        if ids[..index].contains(id) {
            return Err("a parameter appears twice in a map");
        }
    }
    Ok(())
}

/// Checks a parameter-map configuration name: 1 to 64 trimmed bytes without control characters.
pub fn validate_parameter_map_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty()
        || name.len() > MAX_PARAMETER_MAP_NAME_BYTES
        || name.trim() != name
        || name.chars().any(char::is_control)
    {
        return Err("a parameter map configuration name is 1 to 64 trimmed bytes without control characters");
    }
    Ok(())
}

fn push_map_ids(data: &mut Vec<u8>, ids: &[String]) {
    data.extend_from_slice(&(ids.len() as u16).to_le_bytes());
    for id in ids {
        data.extend_from_slice(&(id.len() as u16).to_le_bytes());
        data.extend_from_slice(id.as_bytes());
    }
}

fn push_map_name(data: &mut Vec<u8>, name: &str) {
    data.extend_from_slice(&(name.len() as u16).to_le_bytes());
    data.extend_from_slice(name.as_bytes());
}

fn decode_map_ids(data: &[u8], at: &mut usize) -> Option<Vec<String>> {
    let count = usize::from(u16::from_le_bytes([*data.get(*at)?, *data.get(*at + 1)?]));
    *at += 2;
    if count > MAX_PARAMETER_MAP {
        return None;
    }
    let mut out: Vec<String> = Vec::with_capacity(count);
    for _ in 0..count {
        let len = usize::from(u16::from_le_bytes([*data.get(*at)?, *data.get(*at + 1)?]));
        *at += 2;
        if len == 0 || len > MAX_PARAMETER_ID_BYTES {
            return None;
        }
        let end = at.checked_add(len)?;
        let id = std::str::from_utf8(data.get(*at..end)?).ok()?.to_owned();
        *at = end;
        if out.contains(&id) {
            return None;
        }
        out.push(id);
    }
    Some(out)
}

fn decode_map_name(data: &[u8], at: &mut usize) -> Option<String> {
    let len = usize::from(u16::from_le_bytes([*data.get(*at)?, *data.get(*at + 1)?]));
    *at += 2;
    if len == 0 || len > MAX_PARAMETER_MAP_NAME_BYTES {
        return None;
    }
    let end = at.checked_add(len)?;
    let name = std::str::from_utf8(data.get(*at..end)?).ok()?.to_owned();
    *at = end;
    validate_parameter_map_name(&name).ok()?;
    Some(name)
}

fn encode_parameter_map_state(state: &ParameterMapState) -> Result<Vec<u8>, &'static str> {
    validate_parameter_map_ids(&state.current)?;
    if state.configs.len() > MAX_PARAMETER_MAP_CONFIGS {
        return Err("a device holds at most 32 parameter map configurations");
    }
    for (index, (name, ids)) in state.configs.iter().enumerate() {
        validate_parameter_map_name(name)?;
        validate_parameter_map_ids(ids)?;
        if state.configs[..index].iter().any(|(earlier, _)| earlier == name) {
            return Err("a parameter map configuration name appears twice");
        }
    }
    if let Some(active) = &state.active
        && !state.configs.iter().any(|(name, _)| name == active)
    {
        return Err("the active parameter map configuration is not saved");
    }
    let mut data = vec![2];
    push_map_ids(&mut data, &state.current);
    match &state.active {
        Some(name) => {
            data.push(1);
            push_map_name(&mut data, name);
        }
        None => data.push(0),
    }
    data.extend_from_slice(&(state.configs.len() as u16).to_le_bytes());
    for (name, ids) in &state.configs {
        push_map_name(&mut data, name);
        push_map_ids(&mut data, ids);
    }
    Ok(data)
}

fn decode_parameter_map_state(data: &[u8]) -> Option<ParameterMapState> {
    let version = *data.first()?;
    let mut at = 1usize;
    match version {
        1 => {
            let current = decode_map_ids(data, &mut at)?;
            (at == data.len()).then_some(ParameterMapState { current, ..Default::default() })
        }
        2 => {
            let current = decode_map_ids(data, &mut at)?;
            let active = match *data.get(at)? {
                0 => {
                    at += 1;
                    None
                }
                1 => {
                    at += 1;
                    Some(decode_map_name(data, &mut at)?)
                }
                _ => return None,
            };
            let count = usize::from(u16::from_le_bytes([*data.get(at)?, *data.get(at + 1)?]));
            at += 2;
            if count > MAX_PARAMETER_MAP_CONFIGS {
                return None;
            }
            let mut configs: Vec<(String, Vec<String>)> = Vec::with_capacity(count);
            for _ in 0..count {
                let name = decode_map_name(data, &mut at)?;
                if configs.iter().any(|(earlier, _)| earlier == &name) {
                    return None;
                }
                let ids = decode_map_ids(data, &mut at)?;
                configs.push((name, ids));
            }
            if at != data.len() {
                return None;
            }
            if let Some(active) = &active
                && !configs.iter().any(|(name, _)| name == active)
            {
                return None;
            }
            Some(ParameterMapState { current, active, configs })
        }
        _ => None,
    }
}

/// Most UTF-8 bytes [`Device::set_preset_of`] stores for [`Device::PRESET_OF`].
const MAX_PRESET_OF_BYTES: usize = 1024;

/// `name`, trimmed, as bytes that fit [`MAX_PRESET_OF_BYTES`] without splitting a UTF-8 character.
fn preset_of_bytes(name: &str) -> &[u8] {
    let name = name.trim();
    let mut end = name.len().min(MAX_PRESET_OF_BYTES);
    while end > 0 && !name.is_char_boundary(end) {
        end -= 1;
    }
    name.as_bytes().get(..end).unwrap_or_default()
}

impl Device {
    /// Whether an imported hosted device is known to generate notes' audio, even before
    /// an installed plugin is available. Used to keep missing instruments silent.
    pub fn is_external_instrument(&self) -> bool {
        matches!(
            self.kind,
            DeviceKind::Clap { .. }
                | DeviceKind::Vst2 { .. }
                | DeviceKind::Vst3 { .. }
                | DeviceKind::Au { .. }
                | DeviceKind::Au3 { .. }
                | DeviceKind::Faust { .. }
        ) && self.instrument
    }

    /// Retain the source's instrument role independently of the installed plugin catalog.
    pub fn mark_external_instrument(&mut self) {
        if matches!(
            self.kind,
            DeviceKind::Clap { .. }
                | DeviceKind::Vst2 { .. }
                | DeviceKind::Vst3 { .. }
                | DeviceKind::Au { .. }
                | DeviceKind::Au3 { .. }
                | DeviceKind::Faust { .. }
        ) {
            self.instrument = true;
        }
    }

    /// An explicitly unavailable instrument consumes notes silently until replaced or removed.
    /// It applies to a placeholder (`DeviceKind::Foreign`) only, never to a runnable device.
    pub fn is_missing_instrument(&self) -> bool {
        matches!(self.kind, DeviceKind::Foreign { .. }) && self.instrument
    }

    /// Preserve an imported instrument as a silent placeholder, including when soloed or bypassed.
    pub fn mark_missing_instrument(&mut self) {
        if matches!(self.kind, DeviceKind::Foreign { .. }) {
            self.instrument = true;
        }
    }

    /// Versioned source corrections; interpreted by the device API, not the project model.
    pub fn sample_edit_data(&self) -> Option<&[u8]> {
        let bytes = &self.extensions.0.iter().find(|e| e.format == "suhina" && e.key == "sample_edits")?.data;
        (bytes.len() <= 8 + MAX_SAMPLE_SLICES * 17).then_some(bytes.as_slice())
    }

    pub fn set_sample_edit_data(&mut self, bytes: Vec<u8>) -> Result<(), &'static str> {
        if bytes.len() > 8 + MAX_SAMPLE_SLICES * 17 {
            return Err("sample corrections exceed the memory budget");
        }
        self.extensions.0.retain(|e| !(e.format == "suhina" && e.key == "sample_edits"));
        self.extensions.0.push(Extension { format: "suhina".into(), key: "sample_edits".into(), data: bytes });
        Ok(())
    }

    pub fn clear_sample_edits(&mut self) {
        self.extensions
            .0
            .retain(|e| !(e.format == "suhina" && matches!(e.key.as_str(), "sample_edits" | "sample_slices")));
    }
    /// Manual source boundaries; None reads legacy fixed slice parameters.
    pub fn sample_slices(&self) -> Option<Vec<f64>> {
        let data = &self.extensions.0.iter().find(|e| e.format == "suhina" && e.key == "sample_slices")?.data;
        if !data.len().is_multiple_of(8) || data.len() > MAX_SAMPLE_SLICES * 8 {
            return None;
        }
        let mut points = Vec::with_capacity(data.len() / 8);
        for bytes in data.as_chunks::<8>().0 {
            let value = f64::from_le_bytes(*bytes);
            if !value.is_finite() || value <= 0. || value >= 1. {
                return None;
            }
            points.push(value);
        }
        points.sort_unstable_by(f64::total_cmp);
        points.dedup();
        Some(points)
    }
    pub fn set_sample_slices(&mut self, points: &[f64]) -> Result<(), &'static str> {
        if points.len() > MAX_SAMPLE_SLICES || points.iter().any(|p| !p.is_finite() || *p <= 0. || *p >= 1.) {
            return Err("slice map needs at most 4096 finite points strictly between 0 and 1");
        }
        self.extensions.0.retain(|e| !(e.format == "suhina" && e.key == "sample_slices"));
        self.extensions.0.push(Extension {
            format: "suhina".into(),
            key: "sample_slices".into(),
            data: points.iter().flat_map(|v| v.to_le_bytes()).collect(),
        });
        Ok(())
    }
    /// The `suhina` device extension holding a built-in device's controller-dial map: the current
    /// enabled parameter ids in dial order and its named configurations (version 2, or the older
    /// version 1 with only the current map).
    pub const PARAMETER_MAP: &'static str = "parameter_map";

    /// A built-in device's controller-dial map state. `None` when the device has no map or the
    /// stored extension is malformed. A version 1 map reads as a current map with no named
    /// configurations.
    pub fn parameter_map_state(&self) -> Option<ParameterMapState> {
        let data = &self.extensions.0.iter().find(|e| e.format == "suhina" && e.key == Self::PARAMETER_MAP)?.data;
        decode_parameter_map_state(data)
    }

    /// A built-in device's enabled controller-dial parameter ids, in order. `None` when the device
    /// has no map (the panel's own order applies) or the stored extension is malformed.
    pub fn parameter_map(&self) -> Option<Vec<String>> {
        Some(self.parameter_map_state()?.current)
    }

    fn write_parameter_map_state(&mut self, state: ParameterMapState) -> Result<(), &'static str> {
        let data = encode_parameter_map_state(&state)?;
        self.extensions.0.retain(|e| !(e.format == "suhina" && e.key == Self::PARAMETER_MAP));
        self.extensions.0.push(Extension { format: "suhina".into(), key: Self::PARAMETER_MAP.into(), data });
        Ok(())
    }

    /// Stores a controller-dial map of enabled parameter ids in order as the current map. A
    /// selected named configuration is left as saved until [`Device::save_parameter_map_config`]
    /// overwrites it. An empty list maps no parameter and stays distinct from having no map.
    pub fn set_parameter_map(&mut self, ids: &[String]) -> Result<(), &'static str> {
        validate_parameter_map_ids(ids)?;
        let mut state = self.parameter_map_state().unwrap_or_default();
        state.current = ids.to_vec();
        self.write_parameter_map_state(state)
    }

    /// Saves `ids` as a named controller-dial configuration, replacing one with the same name,
    /// and makes it the current active configuration.
    pub fn save_parameter_map_config(&mut self, name: &str, ids: &[String]) -> Result<(), &'static str> {
        validate_parameter_map_name(name)?;
        validate_parameter_map_ids(ids)?;
        let mut state = self.parameter_map_state().unwrap_or_default();
        if let Some((_, saved)) = state.configs.iter_mut().find(|(saved, _)| saved == name) {
            saved.clone_from_slice(ids);
        } else {
            if state.configs.len() >= MAX_PARAMETER_MAP_CONFIGS {
                return Err("a device holds at most 32 parameter map configurations");
            }
            state.configs.push((name.to_owned(), ids.to_vec()));
        }
        state.current = ids.to_vec();
        state.active = Some(name.to_owned());
        self.write_parameter_map_state(state)
    }

    /// Deletes the named saved controller-dial configuration, releasing the active selection if
    /// it named it. The current map stays as it is (becoming Custom when the deleted configuration
    /// was active), and an empty map matching `default` clears the extension.
    pub fn delete_parameter_map_config(&mut self, name: &str, default: &[String]) -> Result<(), &'static str> {
        validate_parameter_map_name(name)?;
        let mut state = self.parameter_map_state().ok_or("no parameter map configuration has that name")?;
        let index = state
            .configs
            .iter()
            .position(|(saved, _)| saved == name)
            .ok_or("no parameter map configuration has that name")?;
        state.configs.remove(index);
        if state.active.as_deref() == Some(name) {
            state.active = None;
        }
        if state.configs.is_empty() && state.active.is_none() && state.current == default {
            self.clear_parameter_map();
            Ok(())
        } else {
            self.write_parameter_map_state(state)
        }
    }

    /// Replaces the named saved configurations with those loaded from disk, keeping the device's
    /// current map and active selection when its configuration still exists. With no map yet and
    /// `configs` empty, does nothing; otherwise `default` becomes the current map.
    pub fn replace_parameter_map_configs(
        &mut self,
        configs: Vec<(String, Vec<String>)>,
        default: &[String],
    ) -> Result<(), &'static str> {
        validate_parameter_map_ids(default)?;
        if configs.len() > MAX_PARAMETER_MAP_CONFIGS {
            return Err("a device holds at most 32 parameter map configurations");
        }
        for (index, (name, ids)) in configs.iter().enumerate() {
            validate_parameter_map_name(name)?;
            validate_parameter_map_ids(ids)?;
            if configs[..index].iter().any(|(earlier, _)| earlier == name) {
                return Err("a parameter map configuration name appears twice");
            }
        }
        let Some(mut state) = self.parameter_map_state() else {
            if configs.is_empty() {
                return Ok(());
            }
            return self.write_parameter_map_state(ParameterMapState {
                current: default.to_vec(),
                active: None,
                configs,
            });
        };
        state.configs = configs;
        if state.active.as_ref().is_some_and(|active| !state.configs.iter().any(|(name, _)| name == active)) {
            state.active = None;
        }
        if state.configs.is_empty() && state.active.is_none() && state.current == default {
            self.clear_parameter_map();
            Ok(())
        } else {
            self.write_parameter_map_state(state)
        }
    }

    /// Chooses a saved configuration by name, or restores `default` with `name` `None`. Saved
    /// configurations stay when the default is chosen.
    pub fn activate_parameter_map_config(
        &mut self,
        name: Option<&str>,
        default: &[String],
    ) -> Result<(), &'static str> {
        let Some(mut state) = self.parameter_map_state() else {
            return match name {
                Some(_) => Err("no parameter map configuration has that name"),
                None => Ok(()),
            };
        };
        match name {
            Some(name) => {
                let current = state
                    .configs
                    .iter()
                    .find(|(saved, _)| saved == name)
                    .map(|(_, ids)| ids.clone())
                    .ok_or("no parameter map configuration has that name")?;
                state.current = current;
                state.active = Some(name.to_owned());
            }
            None => {
                validate_parameter_map_ids(default)?;
                state.current = default.to_vec();
                state.active = None;
            }
        }
        if name.is_none() && state.configs.is_empty() {
            self.clear_parameter_map();
            Ok(())
        } else {
            self.write_parameter_map_state(state)
        }
    }

    /// Removes a controller-dial map and all its saved configurations, returning to the panel's
    /// own order.
    pub fn clear_parameter_map(&mut self) {
        self.extensions.0.retain(|e| !(e.format == "suhina" && e.key == Self::PARAMETER_MAP));
    }

    /// The extension key (format `"suhina"`) that keeps a renamed plug-in's own name.
    pub const PLUGIN_NAME: &'static str = "pluginName";

    /// The extension key (format `"suhina"`) that keeps the device's own name when it was added
    /// from a preset, whose name it shows instead: the header's hover text reads "Preset of …".
    pub const PRESET_OF: &'static str = "presetOf";

    /// The device's own name when it was added from a preset ([`Device::PRESET_OF`]); `None` for
    /// a device added without one.
    pub fn preset_of(&self) -> Option<&str> {
        let data = &self.extensions.0.iter().find(|e| e.format == "suhina" && e.key == Self::PRESET_OF)?.data;
        (!data.is_empty() && data.len() <= MAX_PRESET_OF_BYTES).then(|| std::str::from_utf8(data).ok()).flatten()
    }

    /// Records the device's own name before a preset named it, trimmed and bounded to
    /// [`MAX_PRESET_OF_BYTES`] UTF-8 bytes without splitting a character. An empty name clears
    /// the marker.
    pub fn set_preset_of(&mut self, name: &str) {
        self.clear_preset_of();
        let data = preset_of_bytes(name);
        if !data.is_empty() {
            self.extensions.0.push(Extension {
                format: "suhina".into(),
                key: Self::PRESET_OF.into(),
                data: data.to_vec(),
            });
        }
    }

    /// Removes the preset-origin marker ([`Device::PRESET_OF`]).
    pub fn clear_preset_of(&mut self) {
        self.extensions.0.retain(|e| !(e.format == "suhina" && e.key == Self::PRESET_OF));
    }

    /// The extension key (format `"suhina"`, no data) of a plug-in switched from clip host to
    /// insert (`device.setAra` off, ADR 0033 › Amendment: several ARA plug-ins on a track): its
    /// state keeps its ARA edits for when it is switched on again, but they do not bind it.
    pub const ARA_INSERT: &'static str = "araInsert";

    /// Whether the device was switched from clip host to insert and keeps its ARA edits unbound
    /// ([`Device::ARA_INSERT`]).
    pub fn is_ara_insert(&self) -> bool {
        self.extensions.0.iter().any(|e| e.format == "suhina" && e.key == Self::ARA_INSERT)
    }

    /// The name the plug-in itself has, which finding it among the installed plug-ins goes by:
    /// the name it had before it was first renamed (`device.rename`), else its name.
    pub fn plugin_name(&self) -> &str {
        self.extensions
            .0
            .iter()
            .find(|e| e.format == "suhina" && e.key == Self::PLUGIN_NAME)
            .and_then(|e| std::str::from_utf8(&e.data).ok())
            .unwrap_or(&self.name)
    }

    /// Whether the plug-in parameter `id` is left out of this device's generated panel
    /// (`device.setPluginParamShown`). Its value and automation stay in the project.
    pub fn hides_plugin_parameter(&self, id: u32) -> bool {
        self.hidden_params.binary_search(&id).is_ok()
    }

    /// Leaves the plug-in parameter `id` out of this device's generated panel, or shows it again;
    /// one undo step either way. A hidden parameter keeps its value and automation.
    pub fn set_plugin_parameter_hidden(&mut self, id: u32, hidden: bool) -> Result<(), &'static str> {
        match self.hidden_params.binary_search(&id) {
            Ok(at) => {
                if !hidden {
                    self.hidden_params.remove(at);
                }
            }
            Err(at) => {
                if hidden {
                    if self.hidden_params.len() >= MAX_HIDDEN_PARAMS {
                        return Err("a device may hide at most 65536 parameters");
                    }
                    self.hidden_params.insert(at, id);
                }
            }
        }
        Ok(())
    }

    /// Shows every parameter of this device's plug-in in its generated panel again.
    pub fn show_all_plugin_parameters(&mut self) {
        self.hidden_params.clear();
    }

    /// Whether the plug-in parameter `id` is drawn as a knob instead of a slider.
    pub fn draws_plugin_parameter_as_knob(&self, id: u32) -> bool {
        self.knob_params.binary_search(&id).is_ok()
    }

    /// Draws the plug-in parameter `id` as a knob, or as a slider again; the panel's look only,
    /// one undo step. A switch stays a switch.
    pub fn set_plugin_parameter_knob(&mut self, id: u32, knob: bool) -> Result<(), &'static str> {
        match self.knob_params.binary_search(&id) {
            Ok(at) => {
                if !knob {
                    self.knob_params.remove(at);
                }
            }
            Err(at) => {
                if knob {
                    if self.knob_params.len() >= MAX_KNOB_PARAMS {
                        return Err("a device may draw at most 65536 parameters as knobs");
                    }
                    self.knob_params.insert(at, id);
                }
            }
        }
        Ok(())
    }

    /// A sampler's source path, versioned independently of parameter values.
    pub fn sample_file(&self) -> Option<&str> {
        let bytes = if self.kind == DeviceKind::Sd {
            &self.extensions.0.iter().find(|e| e.format == "suhina" && e.key == "sample_reference")?.data
        } else if matches!(&self.kind, DeviceKind::Builtin(id) if matches!(id.as_str(), "sampler" | "instrument")) {
            self.state.as_deref()?
        } else {
            return None;
        };
        std::str::from_utf8(bytes).ok()?.strip_prefix("suhina-sample-v1\n")?.split('\0').next()
    }

    pub fn set_sample_file(&mut self, path: &str) {
        self.set_sample_reference(path, path);
    }

    pub fn sample_absolute_file(&self) -> Option<&str> {
        self.sample_file()?;
        let bytes = if self.kind == DeviceKind::Sd {
            &self.extensions.0.iter().find(|e| e.format == "suhina" && e.key == "sample_reference")?.data
        } else {
            self.state.as_deref()?
        };
        std::str::from_utf8(bytes).ok()?.split_once('\0').map(|(_, absolute)| absolute)
    }

    pub fn set_sample_reference(&mut self, file: &str, absolute: &str) {
        let data = format!("suhina-sample-v1\n{file}\0{absolute}").into_bytes();
        if self.kind == DeviceKind::Sd {
            self.extensions.0.retain(|e| !(e.format == "suhina" && e.key == "sample_reference"));
            self.extensions.0.push(Extension { format: "suhina".into(), key: "sample_reference".into(), data });
        } else {
            self.state = Some(data.into());
        }
    }
}

/// A parameter's value over the arrangement (an envelope): points in beat order, the value
/// moving from one to the next along the first one's curve and holding before the first and
/// after the last. Two points at the same beat make a jump. See `docs/spec/automation.md`.
#[derive(Debug, Clone, PartialEq)]
pub struct AutomationLane {
    /// The parameter, by the id `Device::params` uses, or a mixer parameter of a channel
    /// (`volume`, `pan`, `mute`).
    pub param: String,
    /// In beat order, each with its id (#763 › 1).
    pub points: IdList<PointId, AutomationPoint>,
    /// Whether the lane plays. A manual change to the parameter turns it off, so the value set
    /// by hand holds until the lane is turned on again.
    pub enabled: bool,
}

/// A value at an arrangement beat, in the parameter's own unit or range. Which point it is, its
/// id, is held by its lane ([`AutomationLane::points`]), not by the value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutomationPoint {
    pub beat: f64,
    pub value: f64,
    /// The shape of the segment from this point to the next: two control points of a cubic
    /// Bezier ([`automation::Curve`]), straight by default.
    pub curve: automation::Curve,
}

/// One parameter value of a built-in effect or instrument, by the parameter's stable id (ADR 0004). The value
/// is in the parameter's own unit (decibels, hertz, a fraction for a percentage, an option
/// index for a choice); the device limits it to its range when it loads it.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceParam {
    pub id: String,
    pub value: f64,
}

impl DeviceParam {
    pub fn new(id: impl Into<String>, value: f64) -> Self {
        Self { id: id.into(), value }
    }
}

/// Reusable musical content: the notes of a clip, a pattern shared by several tracks, an audio
/// region. How each source format maps onto it is in `docs/decisions/0001-daw-neutral-model.md`.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipContent {
    pub id: ContentId,
    pub name: String,
    /// Length in beats.
    pub length: f64,
    /// Shared between copies of the project until one of them changes a lane (#763 › 3).
    pub lanes: Shared<Vec<ContentLane>>,
    pub extensions: Extensions,
    /// The scale the notes are written in, if any: the piano roll marks its keys
    /// ([ADR 0001](../../docs/decisions/0001-daw-neutral-model.md) › Amendment: clip scales).
    pub scale: Option<Scale>,
    /// The clips that play it are linked copies on purpose: an edit through one changes them all,
    /// with no copy on write, until a clip is unlinked (`docs/spec/arrangement-editing.md` ›
    /// Linked copies).
    pub linked: bool,
}

/// One lane of a clip content. `target` is `None` when the lane plays on whichever track the
/// clip is placed on (a clip that belongs to one track); it names a track when one content drives
/// several tracks (a shared pattern).
#[derive(Debug, Clone, PartialEq)]
pub struct ContentLane {
    pub target: Option<TrackId>,
    pub data: LaneData,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LaneData {
    /// The notes, each with an id while the project is open (#1182): [`Notes`].
    Notes(Notes),
    Audio(AudioRegion),
}

/// A content's notes, each with its id (#1182). The id belongs to the list, not the [`Note`]: a
/// copied note is a new one, a moved note keeps its id, and the file holds none
/// ([`IdList`], ADR 0025 › Decided since). A content copied whole keeps its notes' ids, which is
/// no clash, since a note is always named with its clip.
pub type Notes = IdList<NoteId, Note>;

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// Start in beats from the start of the content.
    pub time: f64,
    /// Length in beats.
    pub duration: f64,
    /// MIDI key, 0–127.
    pub key: u8,
    /// 0.0–1.0.
    pub velocity: f32,
    /// 0.0–1.0.
    pub release_velocity: f32,
    /// MIDI channel, 0–15.
    pub channel: u8,
    /// A muted note stays in the clip but is not played: the engine emits no voice for it, as if
    /// it were not there ([ADR 0001](../../docs/decisions/0001-daw-neutral-model.md) › Amendment:
    /// muted notes).
    pub muted: bool,
    /// How far above (or, negative, below) its velocity the note may play, in MIDI steps, -127 to
    /// 127: rolled each time it starts, the played velocity kept within 1 to 127; 0 plays the
    /// velocity exactly ([ADR 0037](../../docs/decisions/0037-rolled-note-values.md)).
    pub velocity_range: i8,
    /// The note's own pitch, pressure and timbre curves, if it has any
    /// ([ADR 0039](../../docs/decisions/0039-per-note-expression.md) › 6). Shared between copies
    /// of the project until one of them changes it.
    pub expression: Option<Shared<NoteExpression>>,
}

impl Note {
    /// The note's curves, or `None` when it has none.
    pub fn expression(&self) -> Option<&NoteExpression> {
        self.expression.as_deref().filter(|expression| !expression.is_empty())
    }

    /// The note's curves to change, created empty when it has none.
    pub fn expression_mut(&mut self) -> &mut NoteExpression {
        self.expression.get_or_insert_with(|| Shared::new(NoteExpression::default()))
    }

    /// Drops the curves when none is left, so an emptied note compares equal to one that never
    /// had any.
    pub fn tidy_expression(&mut self) {
        if self.expression.as_deref().is_some_and(NoteExpression::is_empty) {
            self.expression = None;
        }
    }
}

/// An audio file a clip plays: only the source. How it is mapped onto musical time, its gain and
/// its pitch belong to each clip that plays it ([`Clip::audio`], ADR 0001 › Amendment: per-clip
/// audio).
#[derive(Debug, Clone, PartialEq)]
pub struct AudioRegion {
    /// Path relative to the project, as stored in the source file.
    pub file: String,
    /// Absolute path as stored in the source file, used when the relative path does not resolve.
    pub absolute_file: Option<String>,
    /// Sample rate of the file, if the source file records it.
    pub sample_rate: Option<u32>,
    /// Channel count of the file, if the source file records it.
    pub channels: Option<u16>,
    /// Length of the file in seconds, if known.
    pub duration_seconds: Option<f64>,
    /// Which audio track of a file with several plays: in a Stems file 0 is the master and 1, 2,
    /// and so on the stems. `None` for an ordinary file (its first audio track).
    pub stream: Option<u16>,
}

impl AudioRegion {
    /// The key the region's decoded audio has in the engine's audio pool: the file, and for one
    /// audio track of several, `#<stream>` after it. Always derived, never stored, so it follows
    /// the file when saving rewrites its path.
    pub fn pool_key(&self) -> std::borrow::Cow<'_, str> {
        match self.stream {
            None => std::borrow::Cow::Borrowed(&self.file),
            Some(stream) => std::borrow::Cow::Owned(stream_key(&self.file, stream)),
        }
    }
}

/// The audio pool key of one audio track of a file with several (see [`AudioRegion::pool_key`]).
pub fn stream_key(file: &str, stream: u16) -> String {
    format!("{file}#{stream}")
}

/// The time-stretch algorithm for a warped audio region (ADR 0003). The names describe intent;
/// which backend implements each one is decided where audio is prepared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StretchMode {
    /// No stretching: speed and pitch change together.
    Repitch,
    /// Drums and other material where transients matter.
    Rhythmic,
    /// Monophonic, pitched material.
    Tonal,
    /// Pads and noisy material without clear pitch or rhythm.
    Texture,
    /// General-purpose, full-spectrum stretching.
    #[default]
    Smooth,
    /// Best quality for full mixes and large tempo changes, at a higher cost.
    HighQuality,
}

/// Pins a position in the audio file to a position in the content.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WarpMarker {
    /// Beats from the start of the content.
    pub time: f64,
    /// Seconds into the audio file.
    pub audio_time: f64,
}

/// Places a clip content on the arrangement or in a launcher slot.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// Which clip this is; [`ClipId::NONE`] until the project gives it one
    /// ([`Project::assign_ids`]). A copy of a clip is a new clip and gets a new id.
    pub id: ClipId,
    pub content: ContentId,
    /// Start in beats on the arrangement; 0.0 in a launcher slot.
    pub start: f64,
    /// Length in beats.
    pub length: f64,
    /// Where playback starts inside the content, in beats.
    pub offset: f64,
    pub loop_range: Option<LoopRange>,
    pub enabled: bool,
    /// Fade-in and fade-out of an audio clip, on the arrangement or in a launcher slot, in beats
    /// from the clip's start and to its end; 0.0 is no fade. Both are at least 0 and together at
    /// most `length` ([`Clip::fades_valid`]). Notes ignore them.
    pub fade_in: f64,
    pub fade_out: f64,
    /// How the fade-in and the fade-out rise: a shape, bent by a curve. Linear and unbent by
    /// default.
    pub fade_in_curve: FadeCurve,
    pub fade_out_curve: FadeCurve,
    /// What a launched clip does after it has played for a while; arrangement clips ignore it.
    pub follow_action: FollowAction,
    /// How the clip launches from a launcher slot: mode, legato and its own quantisation.
    pub launch: LaunchSettings,
    /// The clip's own color; `None` shows its track's, so a new clip takes the track's color
    /// and follows it. A clip moved to another track keeps the color it had.
    pub color: Option<Rgb>,
    /// The ARA plug-in the clip plays through: its channel's clip host with this device id (ADR
    /// 0033 › 2, #990, amendment: several ARA plug-ins on a track). Its raw audio is edited there,
    /// then its gain and fades follow. [`DeviceId::NONE`] is a clip saved before clips named their
    /// plug-in: it plays through the channel's first clip host. `None`, or a device that is no clip
    /// host of its channel, plays the clip as it is. Arrangement audio clips only
    /// ([`Project::clip_host_of`]).
    pub ara: Option<DeviceId>,
    /// What the clip does with the audio it plays: gain, envelope, transpose, warp. Its own, never
    /// shared with another clip of the same content; a clip without audio ignores it.
    pub audio: ClipAudio,
    /// A MIDI clip's swing: the project's, or its own (#1221).
    pub swing: ClipSwing,
    pub extensions: Extensions,
}

impl Clip {
    /// Whether the fades are finite, not negative and together no longer than the clip, and
    /// their curves within −1 … +1.
    pub fn fades_valid(&self) -> bool {
        let fades = [self.fade_in, self.fade_out];
        fades.iter().all(|f| f.is_finite() && *f >= 0.0)
            && self.fade_in + self.fade_out <= self.length + FADE_EPSILON
            && self.fade_in_curve.is_valid()
            && self.fade_out_curve.is_valid()
    }

    /// Shortens the fades so they fit the clip, as when the clip itself is shortened. See
    /// [`Clip::fitted_fades`].
    pub fn fit_fades(&mut self) {
        (self.fade_in, self.fade_out) = self.fitted_fades();
    }

    /// The fades made to fit the clip: a fade that is negative or not finite is 0, and when
    /// together they are longer than the clip, both shrink in proportion.
    pub fn fitted_fades(&self) -> (f64, f64) {
        let length = if self.length.is_finite() { self.length.max(0.0) } else { 0.0 };
        let fit = |f: f64| if f.is_finite() { f.max(0.0) } else { 0.0 };
        let (fade_in, fade_out) = (fit(self.fade_in), fit(self.fade_out));
        let total = fade_in + fade_out;
        let scale = if total > length && total > 0.0 { length / total } else { 1.0 };
        (fade_in * scale, fade_out * scale)
    }
}

/// How much longer than the clip its fades may be together, for rounding in beat arithmetic.
const FADE_EPSILON: f64 = 1e-9;

/// The shape of a fade's gain over its length (`docs/spec/arrangement-editing.md` › Fades).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FadeShape {
    /// `t`: a straight line in amplitude.
    #[default]
    Linear,
    /// `sin(π t / 2)`: −3 dB half-way, so a fade-out and a fade-in over each other keep the power.
    EqualPower,
    /// `1 − (1 − t)²`: rises quickly, then levels off.
    Fast,
    /// `t²`: stays low, then rises.
    Slow,
    /// `t² (3 − 2t)`: flat at both ends.
    SCurve,
    /// Raised cosine with an exponential tension bend.
    Cosine,
}

impl FadeShape {
    pub const ALL: [FadeShape; 6] =
        [Self::Linear, Self::EqualPower, Self::Fast, Self::Slow, Self::SCurve, Self::Cosine];

    /// The name used in project files and commands.
    pub fn name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::EqualPower => "equal_power",
            Self::Fast => "fast",
            Self::Slow => "slow",
            Self::SCurve => "s_curve",
            Self::Cosine => "cosine",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The gain at `t` raised to `exponent` (a curve's [`FadeCurve::exponent`]), 0 … 1. Never
    /// allocates; the audio thread calls it per frame inside a fade, with the exponent worked
    /// out beforehand.
    pub fn gain_bent(self, t: f64, exponent: f64) -> f64 {
        let shaped = self.gain(t);
        // SPDX-SnippetBegin
        // SPDX-SnippetCopyrightText: 2026 ItsAlphaNeon
        // SPDX-License-Identifier: GPL-3.0-or-later
        // From Lemon Studio crates/os-model/src/lib.rs (fade_curve) at
        // 011a03f23d9db7f10f07cd7d165cc978a9dda263; the tension law written over Suhina's
        // normalized curve, with bounded inputs.
        if self == Self::Cosine && exponent != 1.0 {
            let base = if exponent < 1.0 { 1.0 / exponent } else { exponent };
            let squared = base * base;
            let fourth = squared * squared;
            let eighth = fourth * fourth;
            let q = eighth * eighth;
            if q - 1.0 < 1e-6 {
                return shaped;
            }
            return if exponent < 1.0 {
                (q - q.powf(1.0 - shaped)) / (q - 1.0)
            } else {
                (q.powf(shaped) - 1.0) / (q - 1.0)
            };
        }
        // SPDX-SnippetEnd
        if exponent == 1.0 { shaped } else { shaped.powf(exponent) }
    }

    /// The gain at `t` (0 at the silent end of the fade, 1 at full level), 0 … 1.
    pub fn gain(self, t: f64) -> f64 {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        match self {
            Self::Linear => t,
            Self::EqualPower => (t * std::f64::consts::FRAC_PI_2).sin(),
            Self::Fast => 1.0 - (1.0 - t) * (1.0 - t),
            Self::Slow => t * t,
            Self::SCurve => t * t * (3.0 - 2.0 * t),
            Self::Cosine => (1.0 - (t * std::f64::consts::PI).cos()) * 0.5,
        }
    }
}

/// How one fade rises: a shape, bent by `curve` (−1 … +1, 0 the shape exactly). The gain is
/// `shape(t)^(4^(−curve))`, except cosine's exponential tension: + starts faster, − slower.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FadeCurve {
    pub shape: FadeShape,
    pub curve: f64,
}

impl FadeCurve {
    /// Whether the curve is a number within −1 … +1.
    pub fn is_valid(&self) -> bool {
        (-1.0..=1.0).contains(&self.curve)
    }

    /// The power the shape is raised to, `4^(−curve)`: 1 at curve 0 (and for a curve that is not
    /// a number), ¼ … 4 otherwise. Worked out once per clip, not per frame.
    pub fn exponent(&self) -> f64 {
        if self.curve == 0.0 || !self.curve.is_finite() { 1.0 } else { 4f64.powf(-self.curve.clamp(-1.0, 1.0)) }
    }

    /// The gain at `t` (0 at the silent end of the fade, 1 at full level), 0 … 1.
    pub fn gain(&self, t: f64) -> f64 {
        self.shape.gain_bent(t, self.exponent())
    }

    /// The curve that puts the gain half-way through a fade of `shape` at `gain`: what a curve
    /// handle dragged to that height sets. Within −1 … +1; 0 when `gain` is not a number.
    pub fn through(shape: FadeShape, gain: f64) -> f64 {
        let half = shape.gain(0.5);
        if !gain.is_finite() {
            return 0.0;
        }
        if gain <= 0.0 {
            return -1.0;
        }
        if gain >= 1.0 {
            return 1.0;
        }
        if (gain - half).abs() < 1e-12 {
            return 0.0;
        }
        if shape == FadeShape::Cosine {
            let mut low = -1.0;
            let mut high = 1.0;
            for _ in 0..48 {
                let mid = (low + high) * 0.5;
                if (Self { shape, curve: mid }).gain(0.5) < gain {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            return (low + high) * 0.5;
        }
        // gain = half^(4^(−curve)), so 4^(−curve) = ln gain / ln half.
        let curve = -((gain.ln() / half.ln()).ln() / 4f64.ln());
        if curve.is_finite() { curve.clamp(-1.0, 1.0) } else { 0.0 }
    }
}

/// Loop start and end inside the content, in beats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopRange {
    pub start: f64,
    pub end: f64,
}

impl LoopRange {
    /// Whether it can be the arrangement's loop region: finite, starting at 0 or later and
    /// ending after it starts.
    pub fn is_valid_region(&self) -> bool {
        self.start.is_finite() && self.end.is_finite() && self.start >= 0.0 && self.end > self.start
    }
}

/// The content beat a clip starts playing from: its start marker `offset`, or, for a marker at or
/// past the end of the clip's loop `(start, end)`, the beat the loop turns it into at once. The
/// engine, the piano roll and the clip edits all start a clip here, so they agree on where its
/// content plays.
pub fn played_from(offset: f64, loop_range: Option<(f64, f64)>) -> f64 {
    match loop_range {
        Some((start, end)) if end > start && offset >= end => start + (offset - start) % (end - start),
        _ => offset,
    }
}

/// What a launched clip does after it has played for its follow time: action A or action B,
/// picked by chance with their weights (`docs/spec/clip-launching.md` › Follow actions).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FollowAction {
    pub enabled: bool,
    /// Beats from the launch to the action, when not `linked`.
    pub time: f64,
    /// The follow time is the clip's length instead of `time`.
    pub linked: bool,
    pub action_a: FollowKind,
    pub action_b: FollowKind,
    /// Weights of A and B, 0 to [`FollowAction::MAX_CHANCE`]; both 0 means no action.
    pub chance_a: u32,
    pub chance_b: u32,
}

impl FollowAction {
    pub const MAX_CHANCE: u32 = 100;
    /// The longest follow time, in beats (over 13 hours at 120 bpm).
    pub const MAX_TIME: f64 = 100_000.0;

    /// Whether the time is finite and within 0 (exclusive) … [`FollowAction::MAX_TIME`], the
    /// chances at most [`FollowAction::MAX_CHANCE`].
    pub fn is_valid(&self) -> bool {
        self.time.is_finite()
            && self.time > 0.0
            && self.time <= Self::MAX_TIME
            && self.chance_a <= Self::MAX_CHANCE
            && self.chance_b <= Self::MAX_CHANCE
    }
}

impl Default for FollowAction {
    /// Off; when turned on, the next clip after one clip length.
    fn default() -> Self {
        Self {
            enabled: false,
            time: 4.0,
            linked: true,
            action_a: FollowKind::Next,
            action_b: FollowKind::Nothing,
            chance_a: Self::MAX_CHANCE,
            chance_b: 0,
        }
    }
}

/// One follow action. Slots are 0-based scene indices in the clip's column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowKind {
    /// The clip keeps playing.
    Nothing,
    /// The column stops.
    Stop,
    /// The clip is launched again from its start.
    Again,
    /// The clip above, or the last one at the top of the column.
    Previous,
    /// The clip below, or the first one at the bottom of the column.
    Next,
    First,
    Last,
    /// Any clip in the column, this one included.
    Any,
    /// Any other clip in the column.
    Other,
    /// The clip in this slot.
    Jump(u32),
}

impl FollowKind {
    /// The kinds without a slot, by name.
    pub const NAMED: [FollowKind; 9] = [
        Self::Nothing,
        Self::Stop,
        Self::Again,
        Self::Previous,
        Self::Next,
        Self::First,
        Self::Last,
        Self::Any,
        Self::Other,
    ];

    /// The name in files and commands: `next`, or `jump 3` for the slot of scene 3 (from 1).
    pub fn name(self) -> String {
        match self {
            Self::Nothing => "nothing".into(),
            Self::Stop => "stop".into(),
            Self::Again => "again".into(),
            Self::Previous => "previous".into(),
            Self::Next => "next".into(),
            Self::First => "first".into(),
            Self::Last => "last".into(),
            Self::Any => "any".into(),
            Self::Other => "other".into(),
            Self::Jump(slot) => format!("jump {}", u64::from(slot) + 1),
        }
    }

    /// Reads [`FollowKind::name`]; the case and spaces around are ignored.
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase();
        if let Some(scene) = name.strip_prefix("jump") {
            let scene: u32 = scene.trim().parse().ok()?;
            return scene.checked_sub(1).map(Self::Jump);
        }
        Self::NAMED.into_iter().find(|kind| kind.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Arrangement {
    pub lanes: Vec<ArrangementLane>,
    /// Named positions on the timeline, sorted by beat ([`Arrangement::sort_markers`]).
    /// In beat order, each with its id (#763 › 1).
    pub markers: IdList<MarkerId, Marker>,
    /// Recorded passes kept under their tracks (take lanes), oldest first: what a recording
    /// into the arrangement played, pass by pass, so parts of each can be put together on the
    /// track (comping, ADR 0001 › Amendment: take lanes). They do not play.
    pub takes: Vec<TakeLane>,
}

/// One recorded pass of a track: its clips, on the arrangement's beats. Their clips have no ids
/// ([`ClipId::NONE`]): commands name a take by its track and its number, and comping copies a
/// part of one onto the track as a new clip.
#[derive(Debug, Clone, PartialEq)]
pub struct TakeLane {
    pub track: TrackId,
    /// Its name, as the window shows it ("Take 3").
    pub name: String,
    pub clips: Vec<Clip>,
    /// Its color, set from its menu (Recolor lane, #989); `None` takes the palette's in turn.
    pub color: Option<Rgb>,
}

impl Arrangement {
    /// Puts the markers in order of their beats; markers on the same beat keep their order.
    pub fn sort_markers(&mut self) {
        self.markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    }

    /// Adds a marker after any already on its beat and returns its index.
    pub fn insert_marker(&mut self, marker: Marker) -> usize {
        let at = self.markers.partition_point(|m| m.beat <= marker.beat);
        self.markers.insert(at, marker);
        at
    }

    /// Puts back a marker taken out of the markers ([`IdList::take`]), keeping its id, after any
    /// at its beat, and returns its index.
    pub fn put_marker(&mut self, marker: Entry<MarkerId, Marker>) -> usize {
        let at = self.markers.partition_point(|m| m.beat <= marker.value.beat);
        self.markers.put(at, marker);
        at
    }
}

/// A named position on the arrangement's timeline (a locator): playback can jump to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    /// Beats from the start, at least 0.
    pub beat: f64,
    pub name: String,
}

impl Marker {
    pub fn new(beat: f64, name: impl Into<String>) -> Self {
        Self { beat, name: name.into() }
    }

    /// Whether the beat is a finite number, not negative.
    pub fn is_valid(&self) -> bool {
        self.beat.is_finite() && self.beat >= 0.0
    }
}

/// A row of the arrangement. Bound to a track, or free (a row of a pattern playlist, whose clips
/// carry their own targets).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArrangementLane {
    /// Which lane this is; [`LaneId::NONE`] until the project gives it one.
    pub id: LaneId,
    pub name: String,
    pub track: Option<TrackId>,
    pub clips: Vec<Clip>,
}

/// Clip launching: scenes are rows, columns belong to tracks.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Launcher {
    pub scenes: Vec<Scene>,
    pub columns: Vec<LauncherColumn>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scene {
    /// Which scene this is; [`SceneId::NONE`] until the project gives it one.
    pub id: SceneId,
    pub name: String,
    /// Tempo the scene switches to when launched, if any.
    pub tempo_bpm: Option<f64>,
    /// Time signature the scene switches to when launched, if any.
    pub time_signature: Option<TimeSignature>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LauncherColumn {
    pub track: TrackId,
    /// One slot per scene, in scene order.
    pub slots: Vec<Slot>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Slot {
    pub clip: Option<Clip>,
    /// An empty slot with a stop button stops the track when its scene launches.
    pub has_stop: bool,
}

/// Data a format importer could not map onto the core model, kept verbatim so the same format's
/// exporter can write it back.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Extensions(pub Vec<Extension>);

#[derive(Debug, Clone, PartialEq)]
pub struct Extension {
    /// The format that wrote it, such as `"als"` or `"flp"`.
    pub format: String,
    /// What it is within that format, such as an XML element name.
    pub key: String,
    pub data: Vec<u8>,
}

/// A reference in the project that does not resolve, or an id used twice.
#[derive(Debug, Clone, PartialEq)]
pub enum ValidationError {
    /// A presentation folder that names a channel (#1416).
    FolderWithChannel(TrackId),
    /// A bus without a summing channel, inside a group or folder, with a track inside it, or
    /// with clips (`docs/spec/buses.md`).
    BadBus(TrackId),
    DuplicateTrack(TrackId),
    DuplicateChannel(ChannelId),
    DuplicateContent(ContentId),
    MissingTrack(TrackId),
    MissingChannel(ChannelId),
    MissingContent(ContentId),
    /// Two clips have this id.
    DuplicateClip(ClipId),
    /// Two arrangement lanes have this id.
    DuplicateLane(LaneId),
    /// Two scenes have this id.
    DuplicateScene(SceneId),
    /// Two controller mappings have this source (its name, as the file writes it).
    DuplicateMapping(String),
    /// The project has more than [`MAX_MAPPINGS`] controller mappings.
    TooManyMappings(usize),
    /// Modulation mapping `index` has an invalid range, slot, parameter or device pair, or a
    /// duplicate slot or target.
    BadModulation {
        index: usize,
    },
    /// The project has more than [`MAX_MODULATIONS`] modulation mappings.
    TooManyModulations(usize),
    /// Channel `channel` holds more mappings than one chain can play ([`MAX_CHANNEL_MODULATIONS`]).
    TooManyChannelModulations {
        channel: ChannelId,
        count: usize,
    },
    DuplicateDevice(DeviceId),
    /// Objects of two kinds (a clip, a lane, a scene) have this id; the kinds share one counter,
    /// so a value names at most one object.
    SharedId(u32),
    /// An object has an id the project's counter has not handed out yet: the next new object
    /// would get it too.
    IdAhead(u32),
    /// This clip on this arrangement lane has fades that are negative, not finite, or together
    /// longer than the clip, or a fade curve outside −1 … +1.
    BadFades {
        lane: LaneId,
        clip: ClipId,
    },
    /// The arrangement marker at this index has a beat that is negative or not finite.
    BadMarker(usize),
    /// The transport's loop region is not finite, starts before 0 or does not end after it starts.
    BadLoop,
    /// Following this track's parents leads back to it.
    GroupCycle(TrackId),
    /// This track is inside more than [`MAX_GROUP_DEPTH`] groups.
    GroupTooDeep(TrackId),
    /// The track's MIDI input names an empty port or a channel outside 1 … 16.
    BadMidiInput(TrackId),
    /// The track's audio input names a channel outside 1 … 256.
    BadAudioInput(TrackId),
    /// The track's MIDI output names an empty port, a channel outside 1 … 16, itself, or a
    /// track whose MIDI output leads back to it.
    BadMidiOutput(TrackId),
    /// The channel holds more than [`MAX_DEVICES`] devices, counting every device at every depth.
    TooManyDevices(ChannelId),
    /// The device group at this path on the channel has no branch or more than [`MAX_BRANCHES`].
    GroupBranches {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// The device group at this path does not have [`MACROS`] macros, or a macro has more than
    /// [`MAX_MACRO_MAPPINGS`] mappings.
    GroupMacros {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// The device at this path has more than one key, or one that reads a channel that is not
    /// there (`docs/spec/sidechain.md` › Model).
    BadKey {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// The device at this path reads a key whose source plays into it, through outputs, sends
    /// and other keys, or reads its own channel: it would have to run before itself.
    KeyCycle {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// The device group at this path is inside more than [`MAX_DEVICE_GROUP_DEPTH`] levels of groups,
    /// itself counted.
    DeviceGroupTooDeep {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// A branch of the device group at this path has a volume that is negative or not finite, or a
    /// pan outside -1 … 1.
    BadBranch {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// A branch of the device group at this path has a key range that is reversed or outside
    /// 0 … 127, a velocity range that is reversed or outside 1 … 127, or a choke group over 16.
    BadBranchRange {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// The drum kit at this path does not have exactly [`MAX_DRUM_PADS`] pads.
    DrumKitPads {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// The group at this path has an invalid return setup: more than [`MAX_RETURNS`], a
    /// non-kit with returns, or a return with a negative or non-finite volume.
    GroupReturns {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// A pad at this path has a send list longer than the kit's returns, or a send level
    /// outside 0 to 1 or not finite.
    BadPadSend {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// A macro of the device group at this path maps a device that is not in the group, or has a
    /// range outside 0 … 1.
    BadMacroMapping {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// A macro of the device group at this path maps a parameter another macro maps already.
    MappedTwice {
        channel: ChannelId,
        device: Vec<usize>,
    },
    /// The note at this index of this lane of the content has a curve the file refuses: a point
    /// outside the note or its kind's range, out of order, or more than [`MAX_CURVE_POINTS`]
    /// points ([ADR 0039](../../docs/decisions/0039-per-note-expression.md) › 6).
    BadExpression {
        content: ContentId,
        lane: usize,
        note: usize,
        error: ExpressionError,
    },
    /// The content's notes have this many curve points together, more than
    /// [`MAX_CONTENT_EXPRESSION_POINTS`].
    TooManyExpressionPoints {
        content: ContentId,
        count: usize,
    },
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FolderWithChannel(id) => write!(f, "track {} is a folder and cannot have a mixer channel", id.0),
            Self::BadBus(id) => write!(
                f,
                "track {} is a bus: it needs a summing mixer channel, and holds no tracks or clips and is in no group",
                id.0
            ),
            Self::DuplicateTrack(id) => write!(f, "track id {} is used twice", id.0),
            Self::DuplicateChannel(id) => write!(f, "channel id {} is used twice", id.0),
            Self::DuplicateContent(id) => write!(f, "clip content id {} is used twice", id.0),
            Self::MissingTrack(id) => write!(f, "track {} does not exist", id.0),
            Self::MissingChannel(id) => write!(f, "channel {} does not exist", id.0),
            Self::MissingContent(id) => write!(f, "clip content {} does not exist", id.0),
            Self::DuplicateClip(id) => write!(f, "clip id {id} is used twice"),
            Self::DuplicateLane(id) => write!(f, "arrangement lane id {id} is used twice"),
            Self::DuplicateScene(id) => write!(f, "scene id {id} is used twice"),
            Self::DuplicateMapping(source) => write!(f, "{source} is mapped twice"),
            Self::TooManyMappings(n) => write!(f, "the project has {n} mappings, at most {MAX_MAPPINGS} are kept"),
            Self::BadModulation { index } => {
                write!(f, "modulation mapping {index} is invalid or repeats a slot or target")
            }
            Self::TooManyModulations(n) => {
                write!(f, "the project has {n} modulation mappings, at most {MAX_MODULATIONS} are kept")
            }
            Self::TooManyChannelModulations { channel, count } => write!(
                f,
                "channel {} has {count} modulation mappings, at most {MAX_CHANNEL_MODULATIONS} play on one channel",
                channel.0
            ),
            Self::DuplicateDevice(id) => write!(f, "device id {id} is used twice"),
            Self::SharedId(id) => write!(f, "object id {id} is used by a clip, a lane or a scene at once"),
            Self::IdAhead(id) => write!(f, "object id {id} is not below the project's next id"),
            Self::GroupCycle(id) => write!(f, "track {} is inside itself through its groups", id.0),
            Self::GroupTooDeep(id) => {
                write!(f, "track {} is inside more than {MAX_GROUP_DEPTH} nested groups", id.0)
            }
            Self::BadAudioInput(id) => {
                write!(f, "track {} has an audio input on a channel outside 1 to {MAX_INPUT_CHANNEL}", id.0)
            }
            Self::BadMidiInput(id) => {
                write!(f, "track {} has a MIDI input with an empty port name or a channel outside 1 to 16", id.0)
            }
            Self::BadMidiOutput(id) => write!(
                f,
                "track {} has a MIDI output with an empty port name, a channel outside 1 to 16, \
                 or itself, or a track that sends its notes back to it",
                id.0
            ),
            Self::BadFades { lane, clip } => {
                write!(
                    f,
                    "clip {clip} on arrangement lane {lane} has fades that are negative or longer than the clip, \
                     or a fade curve outside -1 to +1"
                )
            }
            Self::BadMarker(index) => write!(f, "arrangement marker {index} is not at a beat from 0 on"),
            Self::BadLoop => write!(f, "the loop region does not start at a beat from 0 on and end after it starts"),
            Self::TooManyDevices(id) => write!(f, "channel {} holds more than {MAX_DEVICES} devices", id.0),
            Self::GroupBranches { channel, device } => {
                write!(
                    f,
                    "device group {} on channel {} does not have 1 to {MAX_BRANCHES} branches",
                    path(device),
                    channel.0
                )
            }
            Self::GroupMacros { channel, device } => write!(
                f,
                "device group {} on channel {} does not have {MACROS} macros of at most {MAX_MACRO_MAPPINGS} mappings",
                path(device),
                channel.0
            ),
            Self::BadKey { channel, device } => {
                write!(
                    f,
                    "the device at {device:?} on channel {} has more than one key, or one that reads a channel that does not exist",
                    channel.0
                )
            }
            Self::KeyCycle { channel, device } => {
                write!(
                    f,
                    "the key of the device at {device:?} on channel {} reads a channel that plays into it, or its own",
                    channel.0
                )
            }
            Self::DeviceGroupTooDeep { channel, device } => write!(
                f,
                "device group {} on channel {} is inside more than {MAX_DEVICE_GROUP_DEPTH} levels of groups",
                path(device),
                channel.0
            ),
            Self::BadBranch { channel, device } => write!(
                f,
                "device group {} on channel {} has a branch with a negative volume or a pan outside -1 to 1",
                path(device),
                channel.0
            ),
            Self::BadBranchRange { channel, device } => write!(
                f,
                "device group {} on channel {} has a branch with a reversed or out-of-range key or velocity range, or a choke group over 16",
                path(device),
                channel.0
            ),
            Self::DrumKitPads { channel, device } => write!(
                f,
                "drum kit {} on channel {} does not have exactly {MAX_DRUM_PADS} pads",
                path(device),
                channel.0
            ),
            Self::GroupReturns { channel, device } => write!(
                f,
                "device group {} on channel {} has returns only a drum kit can have, more than {MAX_RETURNS} of them, or a return with a negative volume",
                path(device),
                channel.0
            ),
            Self::BadPadSend { channel, device } => write!(
                f,
                "the pads of drum kit {} on channel {} have a send list longer than its returns or a send outside 0 to 1",
                path(device),
                channel.0
            ),
            Self::BadMacroMapping { channel, device } => write!(
                f,
                "device group {} on channel {} maps a device that is not in it, or a range outside 0 to 1",
                path(device),
                channel.0
            ),
            Self::MappedTwice { channel, device } => {
                write!(f, "device group {} on channel {} maps a parameter twice", path(device), channel.0)
            }
            Self::BadExpression { content, lane, note, error } => {
                write!(f, "note {note} of lane {lane} in content {}: {error}", content.0)
            }
            Self::TooManyExpressionPoints { content, count } => write!(
                f,
                "the notes of content {} have {count} expression points, more than {MAX_CONTENT_EXPRESSION_POINTS}",
                content.0
            ),
        }
    }
}

impl std::error::Error for ValidationError {}

/// A device path as the commands write it: `2/1/0`.
fn path(device: &[usize]) -> String {
    device.iter().map(ToString::to_string).collect::<Vec<_>>().join("/")
}

impl Project {
    /// Checks that ids are unique and every reference resolves. Importers call this so a
    /// malformed file becomes an error instead of a crash later.
    /// Whether a key that a device on channel `reader` reads from `point` would close a loop:
    /// `reader` plays into the point's channel through outputs, sends and other keys, or the point
    /// is its own channel after its devices, so neither could run first
    /// (`docs/spec/sidechain.md` › Ordering and cycles). Its own channel before its devices
    /// (`PreFx`) is no loop: that signal exists before the devices run. Bounded by the number of
    /// channels, so a malformed project's own routing loop cannot make it run forever.
    pub fn key_closes_loop(&self, point: SignalPoint, reader: ChannelId) -> bool {
        let source = point.channel();
        if source == reader {
            return point.tap() != TapPoint::PreFx;
        }
        self.channels_after(reader).contains(&source)
    }

    /// The channels `from` plays into, at any depth: through its output, its sends and the keys
    /// read from it (a channel whose device reads a key from one of them runs after it). A key a
    /// device on `from` reads from one of them would close a loop. One walk over the graph, the
    /// key edges gathered once, so a caller can ask for every track at once.
    pub fn channels_after(&self, from: ChannelId) -> Vec<ChannelId> {
        let keyed: Vec<(ChannelId, ChannelId)> = self
            .channels
            .iter()
            .flat_map(|reader| {
                groups::walk_devices(&reader.devices)
                    .into_iter()
                    .flat_map(|(_, d)| d.inputs.iter().map(|i| i.source.channel()).collect::<Vec<_>>())
                    .map(move |source| (source, reader.id))
            })
            .collect();
        let mut seen = vec![from];
        let mut at = 0;
        while let Some(&channel_id) = seen.get(at) {
            at += 1;
            if seen.len() > self.channels.len() + 1 {
                break;
            }
            let Some(channel) = self.channel(channel_id) else { continue };
            let next = channel
                .output
                .into_iter()
                .chain(channel.sends.iter().map(|s| s.target))
                .chain(keyed.iter().filter(|(source, _)| *source == channel_id).map(|(_, reader)| *reader));
            for id in next.collect::<Vec<_>>() {
                if !seen.contains(&id) {
                    seen.push(id);
                }
            }
        }
        seen.remove(0);
        seen
    }

    pub fn validate(&self) -> Result<(), Vec<ValidationError>> {
        let mut errors = Vec::new();

        let tracks = unique(self.tracks.iter().map(|t| t.id), ValidationError::DuplicateTrack, &mut errors);
        let channels = unique(self.channels.iter().map(|c| c.id), ValidationError::DuplicateChannel, &mut errors);
        let contents = unique(self.contents.iter().map(|c| c.id), ValidationError::DuplicateContent, &mut errors);
        // Objects without an id yet (0) are not duplicates of each other.
        let clip_ids = self.all_clips().map(|c| c.id).filter(|id| id.is_some());
        let clip_ids = unique(clip_ids, ValidationError::DuplicateClip, &mut errors);
        let lane_ids = self.arrangement.lanes.iter().map(|l| l.id).filter(|id| id.is_some());
        let lane_ids = unique(lane_ids, ValidationError::DuplicateLane, &mut errors);
        let scene_ids = self.launcher.scenes.iter().map(|s| s.id).filter(|id| id.is_some());
        let scene_ids = unique(scene_ids, ValidationError::DuplicateScene, &mut errors);
        // What the file reader refuses, so a project that validates can be saved and opened again.
        if self.controller_mappings.len() > MAX_MAPPINGS {
            errors.push(ValidationError::TooManyMappings(self.controller_mappings.len()));
        }
        let mut sources = HashSet::new();
        for m in &self.controller_mappings {
            if !sources.insert(&m.source) {
                errors.push(ValidationError::DuplicateMapping(m.source.name()));
            }
        }
        errors.extend(modulation::validate_modulations(self));
        let device_ids = self.all_devices().map(|d| d.id).filter(|id| id.is_some());
        let device_ids = unique(device_ids, ValidationError::DuplicateDevice, &mut errors);
        // The kinds the file holds share one counter, so a value names at most one object of any
        // of them (ADR 0025 › 2): a lane and a clip with the same value are refused as well.
        let mut kinds: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
        let values = clip_ids
            .iter()
            .map(|c| c.0)
            .chain(lane_ids.iter().map(|l| l.0))
            .chain(scene_ids.iter().map(|s| s.0))
            .chain(device_ids.iter().map(|d| d.0));
        for value in values {
            *kinds.entry(value).or_default() += 1;
        }
        errors.extend(kinds.into_iter().filter(|&(_, n)| n > 1).map(|(value, _)| ValidationError::SharedId(value)));
        let highest = self.max_object_id();
        if highest != 0 && highest >= self.next_id {
            errors.push(ValidationError::IdAhead(highest));
        }

        let track_ref = |id: TrackId, errors: &mut Vec<ValidationError>| {
            if !tracks.contains(&id) {
                errors.push(ValidationError::MissingTrack(id));
            }
        };
        let channel_ref = |id: ChannelId, errors: &mut Vec<ValidationError>| {
            if !channels.contains(&id) {
                errors.push(ValidationError::MissingChannel(id));
            }
        };
        let content_ref = |id: ContentId, errors: &mut Vec<ValidationError>| {
            if !contents.contains(&id) {
                errors.push(ValidationError::MissingContent(id));
            }
        };

        for track in &self.tracks {
            if let Some(channel) = track.channel {
                channel_ref(channel, &mut errors);
            }
            // A folder plays nothing: it has no channel of its own.
            if track.folder && track.channel.is_some() {
                errors.push(ValidationError::FolderWithChannel(track.id));
            }
            if track.bus && !self.fits_a_bus(track) {
                errors.push(ValidationError::BadBus(track.id));
            }
            if let Some(parent) = track.parent {
                track_ref(parent, &mut errors);
                match self.group_depth(track.id) {
                    None => errors.push(ValidationError::GroupCycle(track.id)),
                    Some(depth) if depth > MAX_GROUP_DEPTH => errors.push(ValidationError::GroupTooDeep(track.id)),
                    Some(_) => {}
                }
            }
            let bad_port = matches!(&track.midi_input.port, MidiPort::Named(name) if name.trim().is_empty());
            if bad_port || track.midi_input.channel.is_some_and(|c| !(1..=16).contains(&c)) {
                errors.push(ValidationError::BadMidiInput(track.id));
            }
            let output_ok = match &track.midi_output.target {
                MidiTarget::Nothing => true,
                MidiTarget::Port(name) => !name.trim().is_empty(),
                // A track since deleted plays nothing, like a port that is not there.
                MidiTarget::Track(to) => !self.midi_route_cycles(track.id, *to),
            };
            if !output_ok || track.midi_output.channel.is_some_and(|c| !(1..=16).contains(&c)) {
                errors.push(ValidationError::BadMidiOutput(track.id));
            }
            let audio_ok = match track.audio_input.channels {
                InputChannels::None => true,
                InputChannels::Mono(c) => (1..=MAX_INPUT_CHANNEL).contains(&c),
                InputChannels::Stereo(c) => (1..MAX_INPUT_CHANNEL).contains(&c),
            };
            if !audio_ok {
                errors.push(ValidationError::BadAudioInput(track.id));
            }
        }
        for channel in &self.channels {
            if let Some(output) = channel.output {
                channel_ref(output, &mut errors);
            }
            for send in &channel.sends {
                channel_ref(send.target, &mut errors);
            }
            groups::validate_devices(channel.id, &channel.devices, &mut errors);
            for (path, device) in groups::walk_devices(&channel.devices) {
                let bad_source = device.inputs.iter().any(|i| {
                    !channels.contains(&i.source.channel()) || !(0.0..=DeviceInput::MAX_GAIN).contains(&i.gain)
                });
                if device.inputs.len() > 1 || bad_source {
                    errors.push(ValidationError::BadKey { channel: channel.id, device: path.clone() });
                } else if device.inputs.iter().any(|i| self.key_closes_loop(i.source, channel.id)) {
                    errors.push(ValidationError::KeyCycle { channel: channel.id, device: path });
                }
            }
        }
        for content in &self.contents {
            // Each note's curves and the content's total of points, as the file reader checks them.
            let mut points = 0usize;
            for (lane_index, lane) in content.lanes.iter().enumerate() {
                if let Some(target) = lane.target {
                    track_ref(target, &mut errors);
                }
                let LaneData::Notes(notes) = &lane.data else { continue };
                for (note_index, note) in notes.iter().enumerate() {
                    let Some(expression) = note.expression() else { continue };
                    points = points.saturating_add(expression.point_count());
                    if let Err(error) = expression.validate(note.duration) {
                        errors.push(ValidationError::BadExpression {
                            content: content.id,
                            lane: lane_index,
                            note: note_index,
                            error,
                        });
                    }
                }
            }
            if points > MAX_CONTENT_EXPRESSION_POINTS {
                errors.push(ValidationError::TooManyExpressionPoints { content: content.id, count: points });
            }
        }
        for lane in &self.arrangement.lanes {
            if let Some(track) = lane.track {
                track_ref(track, &mut errors);
            }
            for clip in &lane.clips {
                content_ref(clip.content, &mut errors);
                for stage in &clip.audio.ara_stages {
                    content_ref(stage.input, &mut errors);
                }
                if !clip.fades_valid() {
                    errors.push(ValidationError::BadFades { lane: lane.id, clip: clip.id });
                }
            }
        }
        for take in &self.arrangement.takes {
            track_ref(take.track, &mut errors);
            for clip in &take.clips {
                content_ref(clip.content, &mut errors);
                for stage in &clip.audio.ara_stages {
                    content_ref(stage.input, &mut errors);
                }
            }
        }
        for (index, marker) in self.arrangement.markers.iter().enumerate() {
            if !marker.is_valid() {
                errors.push(ValidationError::BadMarker(index));
            }
        }
        if self.transport.loop_range.is_some_and(|r| !r.is_valid_region()) {
            errors.push(ValidationError::BadLoop);
        }
        for column in &self.launcher.columns {
            track_ref(column.track, &mut errors);
            for clip in column.slots.iter().filter_map(|s| s.clip.as_ref()) {
                content_ref(clip.content, &mut errors);
                for stage in &clip.audio.ara_stages {
                    content_ref(stage.input, &mut errors);
                }
            }
        }

        if errors.is_empty() { Ok(()) } else { Err(errors) }
    }

    /// The groups `track` is inside, nearest first: its parent, the parent's parent and so on.
    /// Stops at a parent that does not exist, and at a cycle (the track that would repeat is
    /// left out), so it always ends.
    pub fn ancestors(&self, track: TrackId) -> Vec<TrackId> {
        let mut out = Vec::new();
        let mut next = self.track(track).and_then(|t| t.parent);
        while let Some(id) = next {
            if id == track || out.contains(&id) || out.len() > self.tracks.len() {
                break;
            }
            out.push(id);
            next = self.track(id).and_then(|t| t.parent);
        }
        out
    }

    /// Whether sending `from`'s MIDI output to track `to` makes a loop: `to` is `from` itself,
    /// or `to`'s output leads back to `from` through other tracks (A to B to A). A loop that
    /// does not pass `from` (a malformed project) also counts. Bounded by the track count.
    pub fn midi_route_cycles(&self, from: TrackId, to: TrackId) -> bool {
        let mut next = Some(to);
        for _ in 0..=self.tracks.len() {
            let Some(id) = next else { return false };
            if id == from {
                return true;
            }
            next = match self.track(id).map(|t| &t.midi_output.target) {
                Some(MidiTarget::Track(after)) => Some(*after),
                _ => None,
            };
        }
        true
    }

    /// Whether `bus` is as a bus has to be: on a summing channel, holding no track and no clip.
    pub fn fits_a_bus(&self, bus: &Track) -> bool {
        let sums = bus.channel.and_then(|id| self.channel(id)).is_some_and(|c| c.role == ChannelRole::Submix);
        let clips = self.arrangement.lanes.iter().any(|l| l.track == Some(bus.id) && !l.clips.is_empty())
            || self.arrangement.takes.iter().any(|t| t.track == bus.id)
            || self.launcher.columns.iter().any(|c| c.track == bus.id && c.slots.iter().any(|s| s.clip.is_some()));
        sums && !bus.folder && !clips && !self.tracks.iter().any(|t| t.parent == Some(bus.id))
    }

    /// Whether `track` is an FX track (a return: it plays what other tracks send it) or a bus:
    /// one that holds no clips and stands wherever it is put (`docs/spec/fx-tracks.md`).
    pub fn placed_freely(&self, track: &Track) -> bool {
        track.bus || track.channel.and_then(|id| self.channel(id)).is_some_and(|c| c.role == ChannelRole::Effect)
    }

    /// Takes out the sends that are silent and after the fader: what a project from where every track
    /// has a send to every return leaves of those nobody turned up. Here a track has the sends it was
    /// given (`docs/spec/sends-and-returns.md`).
    pub fn drop_silent_sends(&mut self) {
        // −70 dB, the lowest a send is turned up from.
        const SILENT: f64 = 0.000_316_3;
        for channel in &mut self.channels {
            channel.sends.retain(|s| s.pre_fader || s.level > SILENT);
        }
    }

    /// Puts the FX tracks in no folder after every other track but Main, each in the order they were
    /// in: where every view showed them before their place was their own.
    pub fn returns_last(&mut self) {
        let place = |t: &Track| match t.channel.and_then(|id| self.channel(id)).map(|c| c.role) {
            Some(ChannelRole::Effect) if t.parent.is_none() => 1,
            Some(ChannelRole::Master) => 2,
            _ => 0,
        };
        let places: std::collections::HashMap<TrackId, u8> = self.tracks.iter().map(|t| (t.id, place(t))).collect();
        self.tracks.sort_by_key(|t| places.get(&t.id).copied().unwrap_or(0));
    }

    /// How many tracks come before the last run of FX tracks and buses in no folder (and Main): the
    /// ones the views keep at the edge, and before which a new track goes. FX tracks put right after the
    /// other tracks are of those.
    pub fn regular_tracks_end(&self) -> usize {
        let last = |t: &Track| {
            t.parent.is_none()
                && (self.placed_freely(t)
                    || t.channel.and_then(|id| self.channel(id)).is_some_and(|c| c.role == ChannelRole::Master))
        };
        let end = self.tracks.iter().rposition(|t| !last(t)).map_or(0, |i| i + 1);
        end + self.tracks.iter().skip(end).take_while(|t| t.among_tracks).count()
    }

    /// Whether `track` is one of the FX tracks the list ends with that stay at the views' edge.
    pub fn at_the_edge(&self, track: TrackId) -> bool {
        let role = |t: &Track| t.channel.and_then(|id| self.channel(id)).map(|c| c.role);
        let mut last = self.tracks.iter().rev().filter(|t| role(t) != Some(ChannelRole::Master));
        last.by_ref()
            .take_while(|t| t.parent.is_none() && !t.among_tracks && role(t) == Some(ChannelRole::Effect))
            .any(|t| t.id == track)
    }

    /// Whether the track `track` is a bus (`docs/spec/buses.md`).
    pub fn is_bus(&self, track: TrackId) -> bool {
        self.track(track).is_some_and(|t| t.bus)
    }

    /// How many groups `track` is inside (0 at the top level); `None` when its parents lead
    /// back to a track already passed, a cycle a valid project never has.
    pub fn group_depth(&self, track: TrackId) -> Option<usize> {
        let mut seen = vec![track];
        let mut next = self.track(track).and_then(|t| t.parent);
        while let Some(id) = next {
            if seen.contains(&id) {
                return None;
            }
            seen.push(id);
            next = self.track(id).and_then(|t| t.parent);
        }
        Some(seen.len() - 1)
    }

    /// `track` and every track inside it at any depth (for a group), in project order. Bounded
    /// by the track count, so a parent cycle in a malformed project cannot loop.
    pub fn with_descendants(&self, track: TrackId) -> Vec<TrackId> {
        let mut family = vec![track];
        for _ in 0..self.tracks.len() {
            let before = family.len();
            for t in &self.tracks {
                if t.parent.is_some_and(|parent| family.contains(&parent)) && !family.contains(&t.id) {
                    family.push(t.id);
                }
            }
            if family.len() == before {
                break;
            }
        }
        self.tracks.iter().map(|t| t.id).filter(|id| family.contains(id)).collect()
    }

    /// How many levels of groups hang under `track`: 0 for a track with nothing inside it, 1
    /// for a group of plain tracks, 2 for a group holding a group, and so on.
    pub fn nesting_below(&self, track: TrackId) -> usize {
        let base = self.group_depth(track).unwrap_or(0);
        self.with_descendants(track)
            .iter()
            .filter_map(|&t| self.group_depth(t))
            .map(|d| d.saturating_sub(base))
            .max()
            .unwrap_or(0)
    }

    pub fn content(&self, id: ContentId) -> Option<&ClipContent> {
        self.contents.iter().find(|c| c.id == id)
    }

    /// Every clip, on the arrangement or in a launcher slot, that plays the content `id`.
    pub fn clips_of(&self, id: ContentId) -> impl Iterator<Item = &Clip> {
        self.all_clips().filter(move |c| c.content == id)
    }
}

fn unique<T: Copy + Eq + std::hash::Hash>(
    ids: impl Iterator<Item = T>,
    duplicate: impl Fn(T) -> ValidationError,
    errors: &mut Vec<ValidationError>,
) -> HashSet<T> {
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            errors.push(duplicate(id));
        }
    }
    seen
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
