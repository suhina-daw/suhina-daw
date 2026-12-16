// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The audio output a project plays on: which host (WASAPI, ASIO, ALSA…), device, sample rate
//! and buffer size, and the `audio.*` commands that list, choose and report it. The session
//! only describes the choice; the output layer (`suhina-output`) enumerates devices and opens
//! streams through [`AudioSystem`], which the app or the MCP server hands to [`Projects`]. Like
//! the `plugin.*` commands they belong to Suhina, not to one project.

use std::sync::Arc;

use serde_json::{Value, json};
use suhina_engine::{AudioPool, DeviceAssets};
use suhina_model::Project;

use crate::commands::Args;
use crate::commands::{CommandKind, CommandSpec, ParamType, optional, param};
use crate::{Agents, CommandError, Player, Policy, Projects};

/// Smallest and largest buffer size, in frames, a choice may ask for; the engine renders in
/// blocks of the chosen size (`docs/architecture.md` › Threads). The output layer fits the
/// choice to what the device declares and asks the device for one of those sizes only: a
/// driver whose sizes all fall outside this span is asked for none and keeps its own
/// (`suhina-output` › `devices`), and WASAPI shared mode, where Windows sets the device's
/// buffer, renders in blocks of the chosen size alone.
pub const MIN_BUFFER_FRAMES: u32 = 64;
pub const MAX_BUFFER_FRAMES: u32 = 4096;
/// Highest sample rate a choice may ask for.
pub const MAX_SAMPLE_RATE: u32 = 384_000;
/// Highest output pair the cue can play on: pair 31 is channels 63 and 64.
pub const MAX_CUE_PAIR: u16 = 31;
/// Loudest cue volume, in dB (the engine's `MAX_CUE_GAIN`).
pub const MAX_CUE_DB: f64 = 12.0;

/// The output the user chose. `None` means the host's or device's own default, so an empty
/// choice plays on the system's default output as it is set up.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputChoice {
    /// A host's name as [`AudioSystem::hosts`] lists it ("WASAPI", "ASIO").
    pub host: Option<String>,
    /// An output device's name on that host.
    pub device: Option<String>,
    pub sample_rate: Option<u32>,
    /// Frames per buffer; the engine renders in blocks of this size. The output layer fits it
    /// to the sizes the device allows and asks the device for one of those only, saying so in a
    /// notice when that is not the size asked for; where the device's own buffer is not ours to
    /// set (WASAPI shared mode) it is the engine's block alone.
    pub buffer_frames: Option<u32>,
    /// WASAPI only: take the device for Suhina alone (exclusive mode) when it allows it.
    /// Other programs are not heard on it meanwhile, so it is off unless asked for.
    pub exclusive: bool,
    /// The output pair of the same device the cue (headphones) plays on: pair 1 is channels 3
    /// and 4, pair 2 channels 5 and 6, and so on. `None` plays the cue with the main output on
    /// channels 1 and 2, as a device with two channels must.
    pub cue_pair: Option<u16>,
    /// The cue volume, linear (1.0 is 0 dB), from 0 to the engine's `MAX_CUE_GAIN`.
    pub cue_gain: f32,
    /// The audio input device the tracks' audio inputs hear (ADR 0017): off unless chosen, so
    /// nothing opens a microphone unasked.
    pub input: InputChoice,
}

impl Default for OutputChoice {
    fn default() -> Self {
        Self {
            host: None,
            device: None,
            sample_rate: None,
            buffer_frames: None,
            exclusive: false,
            cue_pair: None,
            cue_gain: 1.0,
            input: InputChoice::Off,
        }
    }
}

/// The channels, counted from 1, of output pair `pair` (1 is channels 3 and 4); the main output
/// is pair 0.
pub fn cue_channels(pair: u16) -> (u32, u32) {
    let first = u32::from(pair) * 2 + 1;
    (first, first + 1)
}

/// The input channels `text` names, as `audio.setTrackInput` takes them: "none", a channel
/// from 1 ("3") or a pair of neighbouring channels ("1/2"); `None` for anything else.
pub fn input_channels_from_text(text: &str) -> Option<suhina_model::InputChannels> {
    crate::commands::parse_input_channels(&Value::String(text.to_string())).ok()
}

/// Input channels as `audio.setTrackInput` takes them and the settings keep them: "none", "3"
/// or "1/2".
pub fn input_channels_text(channels: suhina_model::InputChannels) -> String {
    crate::commands::input_channels_text(channels)
}

/// A gain in dB, rounded to a hundredth; silence is `None` (JSON null).
fn gain_db(gain: f32) -> Option<f64> {
    (gain > 0.0).then(|| (20.0 * f64::from(gain).log10() * 100.0).round() / 100.0)
}

/// The audio input device chosen, on the output's host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum InputChoice {
    /// No input device is opened.
    #[default]
    Off,
    /// The host's default input device.
    Default,
    /// An input device by name.
    Named(String),
}

impl InputChoice {
    /// As `audio.setOutput` takes it and the settings keep it: "off", "default" or a name.
    pub fn as_text(&self) -> &str {
        match self {
            Self::Off => "off",
            Self::Default => "default",
            Self::Named(name) => name,
        }
    }

    /// From "off" (or empty), "default" or a device's name.
    pub fn from_text(text: &str) -> Self {
        match text.trim() {
            "" | "off" => Self::Off,
            "default" => Self::Default,
            name => Self::Named(name.to_string()),
        }
    }
}

impl OutputChoice {
    pub fn to_json(&self) -> Value {
        json!({
            "host": self.host,
            "device": self.device,
            "sample_rate": self.sample_rate,
            "buffer_frames": self.buffer_frames,
            "exclusive": self.exclusive,
            "cue_pair": self.cue_pair,
            "cue_db": gain_db(self.cue_gain),
            "input": self.input.as_text(),
        })
    }

    /// The same device and format as this choice, with the cue's pair and volume of `cue`.
    pub fn with_cue_of(&self, cue: &OutputChoice) -> Self {
        Self { cue_pair: cue.cue_pair, cue_gain: cue.cue_gain, ..self.clone() }
    }

    /// The same device and format without the cue's settings, to compare two choices by the
    /// device they open.
    /// The audio device (sound card) this choice plays on, as what it keeps is filed under
    /// ([`crate::Projects::device_inputs`]): "host|device" in lower case, "default" for a part
    /// not chosen.
    pub fn device_key(&self) -> String {
        let part = |name: &Option<String>| {
            name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("default").to_lowercase()
        };
        format!("{}|{}", part(&self.host), part(&self.device))
    }

    pub fn device_only(&self) -> Self {
        Self { cue_pair: None, cue_gain: 1.0, ..self.clone() }
    }

    /// This choice with the parts `params` gives changed (`audio.setOutput`): an empty text or
    /// 0 goes back to the default, and a new host forgets the device chosen on the old one.
    pub fn with_params(&self, params: &Value) -> Result<Self, CommandError> {
        let mut next = self.clone();
        let text = |key: &str| -> Result<Option<Option<String>>, CommandError> {
            match Args::new(params).value(key) {
                None => Ok(None),
                Some(Value::String(s)) if s.trim().is_empty() => Ok(Some(None)),
                Some(Value::String(s)) => Ok(Some(Some(s.trim().to_string()))),
                Some(_) => Err(format!("{key} must be a text").into()),
            }
        };
        let number = |key: &str, max: u32| -> Result<Option<Option<u32>>, CommandError> {
            match Args::new(params).value(key) {
                None => Ok(None),
                Some(v) => match v.as_u64() {
                    Some(0) => Ok(Some(None)),
                    Some(n) if n <= u64::from(max) => Ok(Some(u32::try_from(n).ok())),
                    _ => Err(format!("{key} must be a whole number from 0 (the default) to {max}").into()),
                },
            }
        };
        if let Some(host) = text("host")? {
            if host != next.host {
                next.device = None;
            }
            next.host = host;
        }
        if let Some(device) = text("device")? {
            next.device = device;
        }
        if let Some(rate) = number("sampleRate", MAX_SAMPLE_RATE)? {
            next.sample_rate = rate;
        }
        if let Some(frames) = number("bufferFrames", MAX_BUFFER_FRAMES)? {
            if frames.is_some_and(|f| f < MIN_BUFFER_FRAMES) {
                return Err(
                    format!("bufferFrames must be from {MIN_BUFFER_FRAMES} to {MAX_BUFFER_FRAMES}, or 0").into()
                );
            }
            next.buffer_frames = frames;
        }
        if let Some(exclusive) = Args::new(params).value("exclusive") {
            next.exclusive = exclusive.as_bool().ok_or("exclusive must be true or false")?;
        }
        if let Some(pair) = number("cue_pair", u32::from(MAX_CUE_PAIR))? {
            next.cue_pair = pair.and_then(|p| u16::try_from(p).ok());
        }
        if let Some(input) = Args::new(params).value("input") {
            next.input = InputChoice::from_text(input.as_str().ok_or("input must be a text")?);
        }
        Ok(next)
    }

    /// Whether `hosts` lists the host and device this choice names (the default host when it
    /// names none; any device when it names none). Names compare as the output layer compares
    /// them: without surrounding spaces, ignoring ASCII case.
    pub fn found_in(&self, hosts: &[HostInfo]) -> bool {
        let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        let host = match &self.host {
            Some(name) => hosts.iter().find(|h| same(&h.name, name)),
            None => hosts.iter().find(|h| h.default),
        };
        match (host, &self.device) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(host), Some(device)) => host.devices.iter().any(|d| same(&d.name, device)),
        }
    }

    /// This choice with the cue volume `params.db` gives (`output.setCueVolume`): from silence
    /// (-inf, or below -150) to [`MAX_CUE_DB`].
    pub fn with_cue_volume(&self, params: &Value) -> Result<Self, CommandError> {
        let db = match Args::new(params).value("db") {
            Some(Value::String(s)) if s.trim().eq_ignore_ascii_case("-inf") => f64::NEG_INFINITY,
            Some(v) => v.as_f64().ok_or("db must be a number, or \"-inf\" for silence")?,
            None => return Err("db must be a number, or \"-inf\" for silence".into()),
        };
        if db.is_nan() || db > MAX_CUE_DB {
            return Err(format!("db must be at most +{MAX_CUE_DB}, got {db}").into());
        }
        let cue_gain = if db < -150.0 { 0.0 } else { 10f64.powf(db / 20.0) as f32 };
        Ok(Self { cue_gain, ..self.clone() })
    }

    /// Checks that the chosen cue pair is one of `device_channels` (when the device is known):
    /// the main output's channels 1 and 2 are not a cue pair of their own.
    pub fn check_cue_pair(&self, device_channels: Option<u16>) -> Result<(), CommandError> {
        let (Some(pair), Some(channels)) = (self.cue_pair, device_channels) else { return Ok(()) };
        let (_, last) = cue_channels(pair);
        if last > u32::from(channels) {
            let most = channels / 2;
            let offer = if most >= 2 {
                format!("pairs 1 to {} (channels 3/4 to {}/{})", most - 1, most * 2 - 1, most * 2)
            } else {
                "none: the cue plays with the main output (pair 0)".to_string()
            };
            return Err(format!(
                "the device has {channels} output channels, so pair {pair} (channels {}/{last}) is not there; it has {offer}",
                last - 1
            )
            .into());
        }
        Ok(())
    }

    /// The channels the device this choice names has, as `hosts` lists it (the default host
    /// and device when it names none); `None` when it is not listed.
    pub fn device_channels(&self, hosts: &[HostInfo]) -> Option<u16> {
        let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        let host = match &self.host {
            Some(name) => hosts.iter().find(|h| same(&h.name, name)),
            None => hosts.iter().find(|h| h.default),
        }?;
        let device = match &self.device {
            Some(name) => host.devices.iter().find(|d| same(&d.name, name)),
            None => host.devices.iter().find(|d| d.default),
        }?;
        Some(device.channels)
    }
}

/// An audio host on this system and its output devices.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HostInfo {
    pub name: String,
    /// The one used when no host is chosen.
    pub default: bool,
    pub devices: Vec<DeviceInfo>,
    /// Its input devices (microphones, interfaces' inputs).
    pub inputs: Vec<InputInfo>,
    /// Why the host's devices could not be listed, when they could not.
    pub error: Option<String>,
}

/// An output device and what it can be opened with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeviceInfo {
    pub name: String,
    /// The host's default output device.
    pub default: bool,
    pub channels: u16,
    pub sample_rates: Vec<u32>,
    pub default_sample_rate: Option<u32>,
    /// The buffer sizes it can be asked for, smallest first (the driver's allowed values,
    /// within [`MIN_BUFFER_FRAMES`] … [`MAX_BUFFER_FRAMES`]). Empty when the driver declared a
    /// range with no size in that span: it is then asked for no size and keeps its own. On
    /// WASAPI shared mode these are the engine's own sizes, since Windows sets the device's
    /// buffer there.
    pub buffer_sizes: Vec<u32>,
    /// The driver's own range, when it reports one.
    pub buffer_range: Option<(u32, u32)>,
    /// The buffer size that plays when none is chosen, when the driver says: the one an ASIO
    /// driver prefers, which is the size set in its control panel.
    pub default_buffer: Option<u32>,
    /// Whether it can be opened in exclusive mode (WASAPI).
    pub exclusive: bool,
}

/// An audio input device and what it can be opened with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputInfo {
    pub name: String,
    /// The host's default input device.
    pub default: bool,
    /// Its input channels; a track's audio input names them from 1.
    pub channels: u16,
    pub sample_rates: Vec<u32>,
}

/// What an open output runs with now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutputInfo {
    pub host: String,
    pub device: String,
    pub sample_rate: u32,
    /// Frames the device asks for per callback, as last measured (0 before the first).
    pub buffer_frames: u32,
    /// Frames the engine renders per block.
    pub engine_block: u32,
    pub exclusive: bool,
    /// Measured time from the engine rendering a frame to the device playing it, in ms.
    pub latency_ms: f64,
    /// A track is armed, so the engine keeps less queued ahead of the device (ADR 0017).
    pub live: bool,
    /// The time from a key pressed on a MIDI controller to the speaker, in ms: the measured
    /// latency and the fixed delay a stamped note plays after (ADR 0017, #269).
    pub live_latency_ms: f64,
    /// Device buffers the engine had not filled in time.
    pub underruns: u64,
    /// The device reported an error (unplugged, taken by another program).
    pub failed: bool,
    /// Why, in words, when it said: "the driver asked for a reset", "the driver's buffer sizes
    /// changed"…
    pub failure: Option<&'static str>,
    /// The chosen host or device was not there when the output opened, so another one (the
    /// default) plays in its place until it is back.
    pub fallback: bool,
    /// The output channels the device is opened with.
    pub channels: u16,
    /// The pair the cue plays on (1 is channels 3 and 4), or `None` when it plays with the main
    /// output.
    pub cue_pair: Option<u16>,
    /// The audio input device open beside it, and its channels (ADR 0017).
    pub input: Option<String>,
    pub input_channels: u16,
    /// Blocks the engine found too little input for.
    pub input_underruns: u64,
    /// Recent short reads and cumulative backlog drops; sampled independently.
    pub input_diagnostics: suhina_engine::InputSnapshot,
    /// Output cycles, ASIO input callbacks, render blocks, maximum blocks per cycle,
    /// extra blocks in a cycle, and input-grace expirations. Reset on output reopen.
    pub render_diagnostics: [u64; 6],
    /// The threads that render each block, the render thread included (ADR 0038 › 1).
    pub render_threads: u16,
    /// Blocks a chain came back from a render worker after its deadline, and the track (its
    /// id) that missed most with its count (ADR 0038 › 3). Filled in by the player.
    pub render_misses: u64,
    pub worst_render_track: Option<u32>,
    pub worst_render_misses: u64,
}

impl OutputInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "host": self.host,
            "device": self.device,
            "sample_rate": self.sample_rate,
            "buffer_frames": self.buffer_frames,
            "engine_block": self.engine_block,
            "exclusive": self.exclusive,
            "latency_ms": (self.latency_ms * 100.0).round() / 100.0,
            "live": self.live,
            "live_latency_ms": (self.live_latency_ms * 100.0).round() / 100.0,
            "underruns": self.underruns,
            "failed": self.failed,
            "failure": self.failure,
            "fallback": self.fallback,
            "channels": self.channels,
            "cue_pair": self.cue_pair,
            "input": self.input,
            "input_channels": self.input_channels,
            "input_underruns": self.input_underruns,
            "input_short_reads": self.input_diagnostics.short_reads,
            "input_backlog_drops": self.input_diagnostics.backlog_drops,
            "input_backlog_frames": self.input_diagnostics.backlog_frames,
            "render_diagnostics": self.render_diagnostics,
            "render_threads": self.render_threads,
            "render_misses": self.render_misses,
            "worst_render_track": self.worst_render_track,
            "worst_render_misses": self.worst_render_misses,
        })
    }

    /// One line for the window: device, host, rate and buffer.
    pub fn describe(&self) -> String {
        let mode = if self.exclusive && self.host == "WASAPI" { ", exclusive" } else { "" };
        let cue = match self.cue_pair {
            Some(pair) => {
                let (first, second) = cue_channels(pair);
                format!(", cue on {first}/{second}")
            }
            None => String::new(),
        };
        format!(
            "{} ({}{mode}, {} Hz, {} frames{cue})",
            self.device,
            self.host,
            self.sample_rate,
            if self.buffer_frames > 0 { self.buffer_frames } else { self.engine_block }
        )
    }
}

/// A playing output's live numbers, read from the main thread.
pub trait LiveOutput: Send + Sync {
    fn info(&self) -> OutputInfo;
    /// Whether a native panel request still owns the audio thread.
    fn control_panel_open(&self) -> bool {
        false
    }
    /// Requests the active driver's own panel without reopening the output.
    fn open_control_panel(&self) -> Result<(), String> {
        Err("this output has no native control panel".into())
    }
    /// Asks the active ASIO driver for its buffer sizes again, on the thread that holds it: when
    /// they changed without the driver saying so (a size set in its control panel), the output
    /// reports a failure and is opened again. Nothing to ask on other hosts.
    fn check_driver(&self) {}
}

/// A player on the output a choice names.
pub struct Opened {
    pub player: Player,
    /// What the user should hear about: the chosen device was not there and the default
    /// plays instead, or a part of the choice could not be had.
    pub notice: Option<String>,
    /// The previous player's plug-ins run on in the new one; when false the session starts
    /// them again (the old output did not give them back).
    pub plugins_kept: bool,
}

/// The audio devices of the system, and opening a project on one of them; made by the output
/// layer, which is the only code that opens an audio device.
pub trait AudioSystem: Send + Sync {
    /// The hosts and their output devices.
    fn hosts(&self) -> Vec<HostInfo>;

    /// Plays `project` with its transport stopped on the output `choice` names, or on the
    /// default one, with a notice, when that is not there. `previous` is the player it
    /// replaces: it is closed first (a device may only be open once), and its running plug-ins
    /// carry over after any required sample-rate reconfiguration has succeeded.
    fn open(
        &self,
        project: &Project,
        audio: &AudioPool,
        assets: &DeviceAssets,
        choice: &OutputChoice,
        previous: Option<Player>,
    ) -> Result<Opened, String>;

    /// Whether the host and device `choice` names are there now, so an output playing in their
    /// place can go back to them; `None` while that is not known yet. Asked every few seconds
    /// from the thread that owns the projects, so it must answer at once: the output layer
    /// looks in the background and gives the last answer. This one lists the hosts.
    fn chosen_present(&self, choice: &OutputChoice) -> Option<bool> {
        Some(choice.found_in(&self.hosts()))
    }

    /// The names of the devices there now, so a list on screen can follow what is plugged in or
    /// connected later; `None` while that is not known yet. Asked on every frame such a list
    /// shows, so it must answer at once, as [`AudioSystem::chosen_present`] does: the output layer
    /// looks in the background every few seconds. This one lists the hosts.
    fn device_names(&self) -> Option<Vec<String>> {
        let names = self.hosts().into_iter().flat_map(|host| {
            let inputs = host.inputs.into_iter().map(|input| input.name);
            host.devices.into_iter().map(|device| device.name).chain(inputs).collect::<Vec<_>>()
        });
        Some(names.collect())
    }
}

/// Follows the answers of [`AudioSystem::device_names`]: says when the devices are no longer the
/// ones the last answer named. The first answer only sets what is known: the list it would be
/// compared with was made when the list first showed.
pub type DeviceWatch = Watch<Vec<String>>;

/// Follows a value read again and again, such as the devices there or the output playing: says
/// when it is no longer the one last read. The first answer only sets what is known.
#[derive(Debug)]
pub struct Watch<T> {
    known: Option<T>,
}

impl<T> Default for Watch<T> {
    fn default() -> Self {
        Self { known: None }
    }
}

impl<T: PartialEq> Watch<T> {
    /// Takes an answer (`None` when there is none to take); true when it differs from the last.
    pub fn changed(&mut self, answer: Option<T>) -> bool {
        let Some(names) = answer else { return false };
        let changed = self.known.as_ref().is_some_and(|known| *known != names);
        self.known = Some(names);
        changed
    }
}

static AUDIO_COMMANDS: &[CommandSpec<Projects>] = &[
    CommandSpec {
        id: "audio.openControlPanel",
        label: "Open the active ASIO driver's native control panel",
        params: &[],
        kind: CommandKind::on(crate::commands::Target::Audio, crate::commands::Effect::Change),
        run: open_control_panel,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "audio.checkDriver",
        label: "Ask the active ASIO driver for its buffer sizes again; when a size set in its control panel changed them, the output opens again at the new size. Does nothing on other hosts",
        params: &[],
        kind: CommandKind::on(crate::commands::Target::Audio, crate::commands::Effect::Change),
        run: check_driver,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "audio.devices",
        label: "List the audio hosts (WASAPI, ASIO, ALSA…), each one's output devices with their sample rates and buffer sizes and its input devices with their channels, and the output chosen",
        params: &[],
        kind: CommandKind::on(crate::commands::Target::Audio, crate::commands::Effect::Read),
        run: devices,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "audio.setOutput",
        label: "Choose the audio output: host, device, sample rate, buffer size (the block the engine renders in, fitted to the sizes the device allows; on WASAPI shared mode the engine's block alone, since Windows sets the device's buffer), WASAPI exclusive mode and the audio input device the tracks' audio inputs hear; parts left out stay, an empty text or 0 goes back to the default. Another device brings back the input it was last chosen with, unless input is given. Reopens the active project's output, keeping the transport where it is",
        params: &[
            optional("host", ParamType::Text, "a host from audio.devices, \"\" for the default"),
            optional("device", ParamType::Text, "an output device of that host, \"\" for its default"),
            optional("sampleRate", ParamType::Integer, "Hz, one the device lists; 0 for its default"),
            optional(
                "bufferFrames",
                ParamType::Integer,
                "frames per buffer, 64 to 4096, fitted to the sizes the device allows; 0 for the default",
            ),
            optional("exclusive", ParamType::Bool, "WASAPI: open the device for Suhina alone (default false)"),
            optional(
                "input",
                ParamType::Text,
                "the audio input device on that host, from audio.devices' inputs: \"off\" (the default), \"default\" or a name",
            ),
        ],
        kind: CommandKind::on(crate::commands::Target::Audio, crate::commands::Effect::Change),
        run: set_output,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "audio.setTrackInput",
        label: "Choose the default track input of the audio device chosen: the channels of its input a new audio track hears, and an armed track that hears none (none, one channel or a stereo pair). Each audio device keeps its own, with the input chosen for it, and choosing that device again (audio.setOutput) brings both back. Refused while no input device is chosen; tracks that are there keep their own input",
        params: &[param(
            "input",
            ParamType::Text,
            "\"none\" (the default), a channel from 1 (\"3\"), or a pair (\"1/2\")",
        )],
        kind: CommandKind::on(crate::commands::Target::Audio, crate::commands::Effect::Change),
        run: set_track_input,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "output.setCuePair",
        label: "Choose the output pair of the same device the cue plays on: previews and tracks whose cue is on are heard there (headphones) and not on the main output's channels 1 and 2. Pair 0 plays the cue with the main output. Reopens the output, keeping the transport where it is",
        params: &[param("pair", ParamType::Integer, "1 for channels 3/4, 2 for 5/6 … up to 31; 0 for the main output")],
        kind: CommandKind::on(crate::commands::Target::Audio, crate::commands::Effect::Change),
        run: set_cue_pair,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "output.setCueVolume",
        label: "Set the cue volume: the level of previews and cued tracks on the cue, from silence to +12 dB. The main output does not change, except for previews while the cue plays with it",
        params: &[param("db", ParamType::Decibels, "dB, -inf (or below -150) for silence, at most +12; 0 is unity")],
        kind: CommandKind::on(crate::commands::Target::Audio, crate::commands::Effect::Change),
        run: set_cue_volume,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "audio.setRenderThreads",
        label: "Choose how many threads render each block, the render thread included (ADR 0038): 1 renders on the render thread alone (the default), 0 lets Suhina choose from the processor's cores, 2 to 9 that many. Off by default until rendering on several threads is measured on every platform. The output in use opens again so the choice is heard at once; SUHINA_RENDER_THREADS, when set, wins over it",
        params: &[param("threads", ParamType::Integer, "0 for automatic, 1 for the render thread alone, 2 to 9")],
        kind: CommandKind::on(crate::commands::Target::Audio, crate::commands::Effect::Change),
        run: set_render_threads,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "audio.info",
        label: "Say what the active project plays on now: host, device, sample rate, buffer frames, the engine's block, measured latency, the longest a key on a MIDI controller takes to be heard, whether a track is armed (which keeps less queued) and underruns, and whether it plays in place of a chosen device that is not there",
        params: &[],
        kind: CommandKind::on(crate::commands::Target::Audio, crate::commands::Effect::Read),
        run: info,
        policy: Policy::DEFAULT,
    },
];

/// The commands for the audio output.
pub fn audio_commands() -> &'static [CommandSpec<Projects>] {
    AUDIO_COMMANDS
}

fn system(projects: &Projects) -> Result<Arc<dyn AudioSystem>, CommandError> {
    projects.audio_system().ok_or_else(|| {
        CommandError::new("no audio output here; the desktop app has one, and suhina-cli mcp with --audio".into())
    })
}

pub(crate) fn hosts_json(hosts: &[HostInfo]) -> Value {
    Value::Array(
        hosts
            .iter()
            .map(|h| {
                json!({
                    "name": h.name,
                    "default": h.default,
                    "error": h.error,
                    "devices": h.devices.iter().map(|d| json!({
                        "name": d.name,
                        "default": d.default,
                        "channels": d.channels,
                        "sample_rates": d.sample_rates,
                        "default_sample_rate": d.default_sample_rate,
                        "buffer_sizes": d.buffer_sizes,
                        "buffer_range": d.buffer_range.map(|(min, max)| json!({ "min": min, "max": max })),
                        "default_buffer": d.default_buffer,
                        "exclusive": d.exclusive,
                    })).collect::<Vec<_>>(),
                    "inputs": h.inputs.iter().map(|d| json!({
                        "name": d.name,
                        "default": d.default,
                        "channels": d.channels,
                        "sample_rates": d.sample_rates,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

fn devices(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    let hosts = system(projects)?.hosts();
    Ok(json!({ "hosts": hosts_json(&hosts), "chosen": chosen_json(projects) }))
}

/// The output chosen, with the default track input.
fn chosen_json(projects: &Projects) -> Value {
    let mut chosen = projects.output_choice().to_json();
    chosen["track_input"] = json!(crate::commands::input_channels_text(projects.track_input()));
    chosen
}

fn set_track_input(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let input = crate::commands::parse_input_channels(Args::new(params).value("input").unwrap_or(&Value::Null))?;
    let device = projects.set_track_input(input)?;
    Ok(json!({
        "track_input": crate::commands::input_channels_text(input),
        "input_device": device,
    }))
}

/// `audio.setRenderThreads`: the process's render pool from now on; the output in use opens
/// again, so its renderer takes a lane of the new pool.
fn set_render_threads(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let choice = Args::new(params).index("threads", "from 0 to 9")?;
    if choice > suhina_engine::MAX_RENDER_THREADS {
        return Err(format!("threads must be from 0 to {}", suhina_engine::MAX_RENDER_THREADS).into());
    }
    projects.ensure_output_can_close()?;
    let threads = suhina_engine::render_threads_for(choice);
    suhina_engine::set_process_render_threads(threads);
    let notice = projects.reopen_output()?;
    Ok(json!({
        "threads": choice,
        "render_threads": suhina_engine::process_render_threads(),
        "from_environment": std::env::var_os(suhina_engine::RENDER_THREADS_VAR).is_some(),
        "notice": notice,
    }))
}

fn set_output(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    projects.ensure_output_can_close()?;
    let mut choice = projects.output_choice().with_params(params)?;
    // Another audio device brings back the input it was last chosen with, unless one is given.
    if choice.device_key() != projects.output_choice().device_key()
        && !Args::new(params).has("input")
        && let Some(input) = projects.remembered_input(&choice)
    {
        choice.input = input;
    }
    projects.set_output_choice(choice);
    let notice = projects.reopen_output()?;
    let mut result = info(projects, &Value::Null)?;
    result["notice"] = json!(notice);
    Ok(result)
}

fn set_cue_pair(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    projects.ensure_output_can_close()?;
    if !Args::new(params).has("pair") {
        return Err("pair must be a whole number from 0 (the main output) to 31".into());
    }
    let choice = projects.output_choice().with_params(&json!({ "cue_pair": Args::new(params).value("pair") }))?;
    // Checked against the device when there is an audio system; else only chosen, as
    // `audio.setOutput` chooses.
    if let Some(system) = projects.audio_system() {
        choice.check_cue_pair(choice.device_channels(&system.hosts()))?;
    }
    projects.set_output_choice(choice);
    let notice = projects.reopen_output()?;
    let mut result = info(projects, &Value::Null)?;
    result["notice"] = json!(notice);
    Ok(result)
}

fn set_cue_volume(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let choice = projects.output_choice().with_cue_volume(params)?;
    let gain = choice.cue_gain;
    projects.set_output_choice(choice);
    // The playing output takes the new volume at once; nothing is reopened.
    if let Ok(session) = projects.session_mut(None)
        && let Ok(player) = session.player_mut()
    {
        player.send(suhina_engine::LaunchCommand::SetCue { gain: Some(gain), separate: None })?;
    }
    Ok(json!({ "cue_db": gain_db(gain) }))
}

fn info(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    let chosen = chosen_json(projects);
    let playing = projects.session_mut(None).ok().and_then(|s| s.player()).and_then(Player::output_info);
    Ok(match playing {
        Some(info) => {
            let mut value = info.to_json();
            value["playing"] = json!(true);
            value["chosen"] = chosen;
            value
        }
        None => json!({ "playing": false, "chosen": chosen }),
    })
}

fn open_control_panel(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    let session = projects.session_mut(None)?;
    let player = session.player().ok_or_else(|| CommandError::new("no audio output is open".into()))?;
    player.open_control_panel().map_err(CommandError::new)?;
    Ok(json!({ "requested": true }))
}

/// `audio.checkDriver`: the playing output asks its driver on its own thread; a change shows as a
/// failure, and the output is opened again as after one ([`Projects::check_output`]).
fn check_driver(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    let session = projects.session_mut(None)?;
    let player = session.player().ok_or_else(|| CommandError::new("no audio output is open".into()))?;
    player.check_driver();
    Ok(json!({ "requested": true }))
}

/// Where the transport was, to put it back on a new output: the play start marker, the
/// playhead, and what the launcher plays and has queued.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Transport {
    running: bool,
    beat: f64,
    marker: f64,
    metronome: bool,
    tempo_bpm: f64,
    /// The launcher clock followed the tempo map: no scene had taken it off.
    follows_map: bool,
    quantization: Option<suhina_engine::Quantization>,
    /// Columns that play launched clips or have a launch or stop queued.
    columns: Vec<ColumnState>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ColumnState {
    track: suhina_model::TrackId,
    status: suhina_engine::ColumnStatus,
    elapsed_beats: f64,
}

impl Transport {
    pub(crate) fn of(player: &Player, project: &suhina_model::Project) -> Self {
        let monitor = player.monitor();
        let running = monitor.running();
        let columns = if running {
            (0..monitor.columns())
                .filter_map(|column| {
                    let status = monitor.column(column)?;
                    let elapsed_beats = monitor.elapsed_beats(column).unwrap_or(0.0);
                    if !(status.overrides_arrangement || status.playing.is_some() || status.queued.is_some()) {
                        return None;
                    }
                    let track = project.launcher.columns.get(column)?.track;
                    Some(ColumnState { track, status, elapsed_beats })
                })
                .collect()
        } else {
            Vec::new()
        };
        Self {
            running,
            beat: monitor.beat(),
            marker: monitor.start_beat(),
            metronome: monitor.metronome(),
            tempo_bpm: monitor.tempo_bpm(),
            follows_map: monitor.meter().follows_map,
            quantization: player.quantization(),
            columns,
        }
    }

    /// Sends `player` the commands that bring it to this state, all applied before its first
    /// block: the quantisation, the metronome and the marker; while playing, the start, a jump
    /// to the playhead that leaves the marker where it is, the launcher's tempo, each column's
    /// launched clip as far into it as it was (or the column's arrangement kept silent), and the
    /// launches and stops that were waiting, which wait for the next boundary again.
    pub(crate) fn restore(&self, player: &mut Player) -> Result<(), CommandError> {
        use suhina_engine::{LaunchCommand, Queued};
        if let Some(quantization) = self.quantization {
            player.send(LaunchCommand::SetQuantization(quantization))?;
        }
        if self.metronome {
            player.send(LaunchCommand::SetMetronome { on: true, gain: None })?;
        }
        if self.marker.is_finite() && self.marker > 0.0 {
            player.send(LaunchCommand::SetPosition { beat: self.marker })?;
        }
        if !self.running {
            return Ok(());
        }
        player.send(LaunchCommand::Play)?;
        if self.beat.is_finite() && self.beat != self.marker {
            player.send(LaunchCommand::Locate { beat: self.beat })?;
        }
        // A scene's tempo took the clock off the tempo map: the new output plays it too. On the
        // map, the new output reads the tempo from the map at the playhead.
        if !self.follows_map && self.tempo_bpm.is_finite() {
            player.send(LaunchCommand::SetLaunchTempo { bpm: self.tempo_bpm })?;
        }
        for state in &self.columns {
            let track = state.track;
            if state.status.overrides_arrangement {
                let slot = state.status.playing;
                player.send(LaunchCommand::ResumeTrack { track, slot, elapsed_beats: state.elapsed_beats })?;
            }
            match state.status.queued {
                Some(Queued::Launch(slot)) => player.send(LaunchCommand::LaunchClipOnTrack { track, slot })?,
                Some(Queued::Stop) => player.send(LaunchCommand::StopTrack { track })?,
                None => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_panel_command_requires_an_active_output() {
        let mut projects = Projects::new();
        projects.add(crate::Session::new(crate::blank_project()), None).unwrap();
        let error = projects.execute("audio.openControlPanel", &json!({})).unwrap_err();
        assert_eq!(error.to_string(), "no audio output is open");
    }

    #[test]
    fn checking_the_driver_requires_an_active_output() {
        let mut projects = Projects::new();
        projects.add(crate::Session::new(crate::blank_project()), None).unwrap();
        let error = projects.execute("audio.checkDriver", &json!({})).unwrap_err();
        assert_eq!(error.to_string(), "no audio output is open");
    }

    #[test]
    fn a_choice_changes_only_what_is_given() {
        let start = OutputChoice {
            host: Some("WASAPI".into()),
            device: Some("Speakers".into()),
            sample_rate: Some(48_000),
            buffer_frames: Some(256),
            exclusive: false,
            ..OutputChoice::default()
        };
        let same = start.with_params(&json!({})).unwrap();
        assert_eq!(same, start);

        let buffer = start.with_params(&json!({ "bufferFrames": 512 })).unwrap();
        assert_eq!(buffer.buffer_frames, Some(512));
        assert_eq!(buffer.device.as_deref(), Some("Speakers"));

        // A new host forgets the device; an empty text and 0 go back to the default.
        let asio = start.with_params(&json!({ "host": "ASIO" })).unwrap();
        assert_eq!((asio.host.as_deref(), asio.device), (Some("ASIO"), None));
        let same_host = start.with_params(&json!({ "host": "WASAPI" })).unwrap();
        assert_eq!(same_host.device.as_deref(), Some("Speakers"));
        let reset = start.with_params(&json!({ "device": "", "sampleRate": 0, "bufferFrames": 0 })).unwrap();
        assert_eq!((reset.device, reset.sample_rate, reset.buffer_frames), (None, None, None));
        let both = start.with_params(&json!({ "host": "ASIO", "device": "Interface", "exclusive": true })).unwrap();
        assert_eq!((both.device.as_deref(), both.exclusive), (Some("Interface"), true));
        // The input: off until chosen, the default or one by name, off again.
        assert_eq!(start.input, InputChoice::Off);
        let mic = start.with_params(&json!({ "input": "default" })).unwrap();
        assert_eq!(mic.input, InputChoice::Default);
        let named = mic.with_params(&json!({ "input": " Line In (Interface) " })).unwrap();
        assert_eq!(named.input, InputChoice::Named("Line In (Interface)".into()));
        assert_eq!(named.with_params(&json!({ "input": "off" })).unwrap().input, InputChoice::Off);
        assert_eq!(named.with_params(&json!({ "input": "" })).unwrap().input, InputChoice::Off);
        assert_eq!(named.with_params(&json!({ "bufferFrames": 128 })).unwrap().input, named.input, "kept");
        for choice in [InputChoice::Off, InputChoice::Default, InputChoice::Named("Mic".into())] {
            assert_eq!(InputChoice::from_text(choice.as_text()), choice);
        }
    }

    #[test]
    fn a_choice_refuses_nonsense() {
        let start = OutputChoice::default();
        for bad in [
            json!({ "bufferFrames": 32 }),
            json!({ "bufferFrames": 8192 }),
            json!({ "bufferFrames": -1 }),
            json!({ "bufferFrames": 1.5 }),
            json!({ "sampleRate": 10_000_000 }),
            json!({ "host": 5 }),
            json!({ "exclusive": "yes" }),
            json!({ "input": 3 }),
        ] {
            assert!(start.with_params(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn output_info_describes_itself() {
        let info = OutputInfo {
            host: "WASAPI".into(),
            device: "Speakers".into(),
            sample_rate: 44_100,
            buffer_frames: 0,
            engine_block: 512,
            exclusive: true,
            latency_ms: 23.456,
            ..OutputInfo::default()
        };
        assert_eq!(info.describe(), "Speakers (WASAPI, exclusive, 44100 Hz, 512 frames)");
        let cued = OutputInfo { cue_pair: Some(1), ..info.clone() };
        assert_eq!(cued.describe(), "Speakers (WASAPI, exclusive, 44100 Hz, 512 frames, cue on 3/4)");
        assert_eq!(info.to_json()["latency_ms"], json!(23.46));
        let diagnostics = OutputInfo {
            input_diagnostics: suhina_engine::InputSnapshot {
                short_reads: vec![[1, 256, 1024]],
                backlog_drops: 2,
                backlog_frames: 4096,
            },
            render_diagnostics: [100, 99, 104, 3, 4, 1],
            ..OutputInfo::default()
        }
        .to_json();
        assert_eq!(diagnostics["input_short_reads"], json!([[1, 256, 1024]]));
        assert_eq!(diagnostics["input_backlog_drops"], json!(2));
        assert_eq!(diagnostics["input_backlog_frames"], json!(4096));
        assert_eq!(diagnostics["render_diagnostics"], json!([100, 99, 104, 3, 4, 1]));
    }
}
