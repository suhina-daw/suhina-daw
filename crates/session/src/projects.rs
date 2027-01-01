// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Several open projects, one of them active, like tabs. Commands go to the active project
//! unless a caller names another; only the active project plays (ADR 0007).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};

use suhina_plugins::library::Library;

use crate::commands::{CommandKind, CommandSpec, Param, ParamType, commands, param};
use crate::extensions::programs;
use crate::plugins::plugin_commands;
use crate::{Agents, CommandError, Policy, Session};

/// How [`Projects::open_path`] opens a project.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OpenOptions {
    /// Decode the audio its clips play: off for a frontend that only reads or edits it.
    pub audio: bool,
}

/// Projects that may be open at once; opening more is refused. Each holds its own undo history.
pub const MAX_OPEN_PROJECTS: usize = 32;

/// Identifies an open project for as long as it stays open. Ids are never reused within one
/// [`Projects`], so a stale id cannot reach a project opened later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProjectId(pub u32);

struct Open {
    id: ProjectId,
    name: String,
    session: Session,
}

/// The open projects, in tab order, and which one is active.
#[derive(Default)]
struct Tabs {
    open: Vec<Open>,
    active: Option<ProjectId>,
    last_id: u32,
}

/// The plug-in library and how the open projects' plug-ins run and show their editors.
#[derive(Default)]
struct PluginHost {
    library: Library,
    /// What sessions start plug-ins with, made from the library when first needed and again
    /// after a scan or a change of how plug-ins are hosted.
    env: Option<std::sync::Arc<crate::PluginEnv>>,
    /// The window plug-in editors open over, for the active project's session.
    editor_owner: Option<u64>,
    /// Editors open embedded in that window's device panel (the window's setting).
    editor_embed: bool,
}

/// The browser's library and the sample map made from it.
#[derive(Default)]
pub(crate) struct Browser {
    /// The browser's library (ADR 0012); kept nowhere until one is given with
    /// [`Projects::set_file_library`].
    pub(crate) files: suhina_library::Library,
    /// The sample map's analysis (ADR 0013), made when first needed.
    pub(crate) sound_map: Option<suhina_soundmap::SoundMap>,
    /// Analysis runs only once started ([`Projects::start_sound_map`]), as indexing does.
    pub(crate) sound_map_started: bool,
    /// The library revision the sound map was last brought in line with.
    pub(crate) sound_map_revision: Option<u64>,
    /// Counts the polls that found the analysis changed ([`Projects::sound_map_changes`]).
    pub(crate) sound_map_changes: u64,
    /// Raised by every [`Projects::set_file_library`]: a view's kept state keys on this
    /// when a replaced library could read as the same place and revisions ([#1254]
    /// review).
    pub(crate) library_generation: u64,
    /// What the library's preset files say about themselves.
    pub(crate) preset_details: crate::preset_folders::DetailsCache,
    /// The Trash a deleted user preset and its assets go to (`device.deletePreset`): the
    /// system's when `None`, or a stand-in in tests that touches no real Trash.
    pub(crate) preset_trash: Option<crate::library::PresetTrash>,
    /// The changes to presets and collections `preset.undo` takes back.
    pub(crate) preset_history: crate::collections::PresetHistory,
}

/// How many audio devices keep an input and a default track input of their own.
pub const MAX_DEVICE_INPUTS: usize = 64;

/// Whether a track could hear `input`: none, or channels from 1 to
/// [`suhina_model::MAX_INPUT_CHANNEL`] (a pair's right channel too), as `track.setAudioInput` takes them.
pub(crate) fn valid_track_input(input: suhina_model::InputChannels) -> bool {
    use suhina_model::{InputChannels, MAX_INPUT_CHANNEL};
    match input {
        InputChannels::None => true,
        InputChannels::Mono(c) => (1..=MAX_INPUT_CHANNEL).contains(&c),
        InputChannels::Stereo(c) => (1..MAX_INPUT_CHANNEL).contains(&c),
    }
}

/// What an audio device (a sound card, by [`crate::OutputChoice::device_key`]) keeps for itself,
/// so choosing it again brings both back (ADR 0017, Amendment: default track input).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeviceInputs {
    /// The input device chosen while it played (`audio.setOutput`'s `input`).
    pub input: crate::InputChoice,
    /// The default track input chosen for it (`audio.setTrackInput`).
    pub track_input: suhina_model::InputChannels,
}

/// The audio and MIDI devices the open projects play through.
#[derive(Default)]
struct Devices {
    /// The continuously open device while no project renderer is attached.
    idle: Option<crate::Player>,
    /// The system's audio devices, when this program plays out loud (the desktop app, the MCP
    /// server with `--audio`).
    audio: Option<std::sync::Arc<dyn crate::AudioSystem>>,
    /// The output the user chose (`audio.setOutput`, the window's settings).
    output_choice: crate::OutputChoice,
    /// The input and the default track input each audio device keeps, by
    /// [`crate::OutputChoice::device_key`] (ADR 0017): choosing a device again brings back its
    /// input, and new audio tracks take its default track input.
    device_inputs: std::collections::BTreeMap<String, DeviceInputs>,
    /// When a failed output was last opened again, so a device that keeps failing is tried
    /// every [`OUTPUT_RETRY`], not every frame.
    output_retried: Option<std::time::Instant>,
    /// When the audio system was last asked whether the chosen device is back, while the
    /// output plays in its place.
    output_watched: Option<std::time::Instant>,
    /// How many times an output was opened: each opening asked an ASIO driver for its sizes
    /// anew, so Settings › Audio lists the devices again when this changes.
    outputs_opened: u64,
    /// The MIDI input ports and where they send their notes (ADR 0017).
    midi: crate::midi::MidiInputs,
    /// Projects opened read their audio wherever it is on a local disk ([`Projects::read_local_audio`]).
    local_audio: bool,
    /// The library's root, handed to every session ([`Projects::set_library_base`], ADR 0036).
    library_base: Option<PathBuf>,
}

/// The open projects in tab order, and which one is active; and the plug-in library, which
/// belongs to Suhina rather than to any one project.
#[derive(Default)]
pub struct Projects {
    /// Dropping the current grant cancels in-flight audio responses, including across re-enabling.
    mcp_audio: Option<std::sync::Arc<()>>,
    playback_history: Option<(ProjectId, suhina_engine::PlaybackHistory)>,
    /// Host-owned MCP write permissions, never exposed through project commands.
    mcp_write_folders: Vec<PathBuf>,
    /// Defaults to allowing the saved project's folder, preserving attached MCP behavior.
    mcp_project_writes_disabled: bool,
    tabs: Tabs,
    plugin_host: PluginHost,
    pub(crate) browser: Browser,
    devices: Devices,
    /// Extensions (ADR 0015): the store and the surface programs running (ADR 0019 › 10).
    pub(crate) extensions: crate::extensions::Extensions,
    /// Backups of the open projects: the settings and the thread that writes them.
    pub(crate) backups: crate::backup::Backups,
    /// With no project open, previews use an empty session on the retained output
    /// (ADR 0011). Its renderer is retired when a project becomes active.
    preview: Option<Session>,
    /// A track with no instrument plays its notes as sine tones (#1384): the user's setting, off
    /// by default; every project opened gets it.
    implicit_tones: bool,
    freeze_cleanup: FreezeCleanup,
}

/// The cleanup of the frozen tracks' files (`docs/spec/track-freeze.md` › The cache).
#[derive(Default)]
struct FreezeCleanup {
    /// The most bytes they may take; `None` is no limit, and no cleanup.
    limit: Option<u64>,
    /// The limit is new, or a file was written: there may be too many.
    due: bool,
}

/// How often an output whose device reported an error is opened again.
const OUTPUT_RETRY: std::time::Duration = std::time::Duration::from_secs(2);
/// How often an output playing in place of the chosen device looks whether it is back.
const OUTPUT_WATCH: std::time::Duration = std::time::Duration::from_secs(3);
const PROJECT: Param = param("project", ParamType::Integer, "project id, from project.list");

static PROJECT_COMMANDS: &[CommandSpec<Projects>] = &[
    CommandSpec {
        id: "project.list",
        label: "List the open projects in tab order with id, name, source and whether each is active",
        params: &[],
        kind: CommandKind::on(crate::commands::Target::Projects, crate::commands::Effect::Read),
        run: list,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "project.switch",
        label: "Make an open project the active one; the previous one stops playing",
        params: &[PROJECT],
        kind: CommandKind::on(crate::commands::Target::Projects, crate::commands::Effect::Change),
        run: switch,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "project.next",
        label: "Make the next open project active, wrapping around after the last",
        params: &[],
        kind: CommandKind::on(crate::commands::Target::Projects, crate::commands::Effect::Change),
        run: next,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "project.previous",
        label: "Make the previous open project active, wrapping around before the first",
        params: &[],
        kind: CommandKind::on(crate::commands::Target::Projects, crate::commands::Effect::Change),
        run: previous,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "project.close",
        label: "Close an open project and its undo history; a neighbour becomes active if it was",
        params: &[PROJECT],
        kind: CommandKind::on(crate::commands::Target::Projects, crate::commands::Effect::Change),
        run: close,
        policy: Policy {
            critical: true,
            agents: Agents::NotWhenAttached(
                "agents never close a tab: closing loses its unsaved changes and its undo history; the person closes tabs",
            ),
            ..Policy::DEFAULT
        },
    },
    CommandSpec {
        id: "surface.clearWindow",
        label: "Remove the Launcher window a control surface reported in every open project, so its outline goes away when its device is unplugged or it no longer shows that part",
        params: &[param("id", ParamType::Text, "the surface's extension id, such as apc40-mkii")],
        kind: CommandKind::on(crate::commands::Target::Projects, crate::commands::Effect::Change),
        run: clear_surface_window,
        policy: Policy::DEFAULT,
    },
];

/// The commands that run on the open projects rather than on one project.
pub fn project_commands() -> &'static [CommandSpec<Projects>] {
    PROJECT_COMMANDS
}

/// The commands on the person's presets and collections, which need no project (`preset.export`,
/// `collection.create` ...).
pub fn library_preset_commands() -> impl Iterator<Item = &'static str> {
    crate::collections::COMMANDS.iter().chain(crate::preset_export::COMMANDS).map(|command| command.id)
}

/// What saving `session`'s project keeps in the person's `library`: the audio and the devices'
/// files (NAM models and IRs) it plays are trusted from then on, so the project opens with them
/// again even from outside its folder, and the folders its audio came from outside its own are
/// kept for it. Returns the project's file, absolute. The window and the MCP server keep it
/// through `project.save`; `suhina-cli play --launcher`, which runs a session of its own, calls
/// this after a save there.
pub fn keep_saved_trust(library: &mut suhina_library::Library, session: &Session) -> Option<PathBuf> {
    let files = session.loaded_audio_paths();
    let source = session.source().and_then(|s| std::path::absolute(s).ok());
    // The folders the audio came from outside the project's own, kept for this project.
    let own = source.as_deref().and_then(Path::parent).map(Path::to_path_buf);
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in files.iter().filter_map(|f| f.parent()) {
        if own.as_deref().is_none_or(|own| !folder.starts_with(own)) && !folders.iter().any(|f| f == folder) {
            folders.push(folder.to_path_buf());
        }
    }
    // The devices' files are the person's choice as well, and the files an imported package
    // carried stay readable after a native save.
    let files: Vec<PathBuf> = files
        .into_iter()
        .chain(session.loaded_device_files())
        .chain(session.imported_media().iter().cloned())
        .collect();
    if let Err(e) = library.trust_audio(files) {
        suhina_plugins::trace!("trusted audio not kept: {e}");
    }
    if let Some(source) = &source
        && let Err(e) = library.add_project_folders(source, folders)
    {
        suhina_plugins::trace!("project folders not kept: {e}");
    }
    source
}

impl Projects {
    /// Sets permissions from the person's settings, not from an agent command.
    pub fn set_mcp_write_folders(&mut self, include_project: bool, folders: &[PathBuf]) {
        self.mcp_project_writes_disabled = !include_project;
        if self.mcp_write_folders != folders {
            self.mcp_write_folders = folders.to_vec();
        }
    }

    /// The host's current permissions; checked anew for each MCP operation.
    pub fn mcp_write_folders(&self) -> (bool, &[PathBuf]) {
        (!self.mcp_project_writes_disabled, &self.mcp_write_folders)
    }

    pub fn set_mcp_audio(&mut self, enabled: bool) {
        if enabled {
            self.mcp_audio.get_or_insert_with(Default::default);
        } else {
            self.mcp_audio = None;
        }
        let active = self.active().filter(|_| enabled);
        if self
            .playback_history
            .as_ref()
            .is_some_and(|(id, _)| Some(*id) == active && self.recent_playback(*id).is_some())
        {
            return;
        }
        self.playback_history = None;
        if let Some(id) = active
            && let Some(player) = self.get(id).and_then(Session::player)
            && let Some(history) =
                suhina_engine::PlaybackHistory::start(player.meter_monitor_arc(), player.sample_rate())
        {
            self.playback_history = Some((id, history));
        }
    }

    /// Reject stale taps immediately, even between a player change and the next UI frame.
    pub fn recent_playback(&self, id: ProjectId) -> Option<&suhina_engine::PlaybackHistory> {
        let (owner, history) = self.playback_history.as_ref()?;
        let player = self.get(id)?.player()?;
        (*owner == id && self.active() == Some(id) && history.belongs_to(player.meter_monitor())).then_some(history)
    }

    pub fn mcp_audio_grant(&self) -> Option<std::sync::Weak<()>> {
        self.mcp_audio.as_ref().map(std::sync::Arc::downgrade)
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Lets the projects play out loud through `system`'s devices (`audio.*` commands,
    /// [`Projects::open_output`]).
    pub fn set_audio_system(&mut self, system: std::sync::Arc<dyn crate::AudioSystem>) {
        self.devices.audio = Some(system);
    }

    pub fn audio_system(&self) -> Option<std::sync::Arc<dyn crate::AudioSystem>> {
        self.devices.audio.clone()
    }

    /// Lets the projects hear MIDI controllers through `system`'s input ports (`midi.*`
    /// commands, ADR 0017), and opens every port that is on. Returns what the user should
    /// hear about: ports that could not be opened.
    pub fn set_midi_system(&mut self, system: std::sync::Arc<dyn crate::MidiSystem>) -> Vec<String> {
        self.devices.midi.system = Some(system);
        self.look_at_ports()
    }

    /// The MIDI input ports turned off, by name (the window keeps them in its settings).
    pub fn midi_inputs_off(&self) -> Vec<String> {
        self.devices.midi.off.iter().cloned().collect()
    }

    /// Saved expression configuration by physical MIDI input name.
    pub fn midi_mpe(&self) -> std::collections::BTreeMap<String, crate::MpeConfig> {
        self.devices.midi.mpe.clone()
    }

    /// Restores bounded, validated input settings before opening ports at startup.
    pub fn set_midi_mpe(&mut self, settings: std::collections::BTreeMap<String, crate::MpeConfig>) {
        self.devices.midi.mpe = settings
            .into_iter()
            .filter(|(name, config)| !name.is_empty() && name.len() <= 1024 && config.is_valid())
            .take(256)
            .collect();
    }

    /// Turns the ports `off` names off and every other one on, opening and closing them.
    pub fn set_midi_inputs_off(&mut self, off: impl IntoIterator<Item = String>) -> Vec<String> {
        self.devices.midi.off = off.into_iter().collect();
        self.look_at_ports()
    }

    /// Where the open MIDI ports send what they play: the active project's engine.
    pub fn live_input(&self) -> std::sync::Arc<crate::LiveInput> {
        std::sync::Arc::clone(&self.devices.midi.input)
    }

    /// The MIDI input ports there were when they were last looked at (every two seconds while
    /// the window polls), by name: what a track's MIDI input can be set to.
    pub fn midi_ports(&self) -> &[String] {
        &self.devices.midi.ports
    }

    /// The MIDI output ports there were at the last look, which a track's MIDI To can name.
    pub fn midi_output_ports(&self) -> &[String] {
        self.devices.midi.output_ports()
    }

    pub(crate) fn midi_mut(&mut self) -> &mut crate::midi::MidiInputs {
        &mut self.devices.midi
    }

    /// Looks at the MIDI ports again — the rescan the `midi.*` commands and the frame call —
    /// with the running programs' claims: claimed ports open raw for their programs, their
    /// output ports open for their send-backs. The scan also starts the surface programs
    /// whose device is here (`Extensions::start_for_ports`), so a controller's script runs
    /// when the device for it is connected, and its ports open in the same look.
    pub(crate) fn midi_sync(&mut self) -> Vec<String> {
        self.look_at_ports()
    }

    /// One look at the ports: the scan, the surface programs started on what it found, and
    /// the claims — a program started now has its ports opened in the same look.
    fn look_at_ports(&mut self) -> Vec<String> {
        let Ok(scanned) = self.devices.midi.scan() else { return Vec::new() };
        let name = |(name, _): &(String, String)| name.clone();
        let input_names: Vec<String> = scanned.inputs.iter().map(name).collect();
        let output_names: Vec<String> = scanned.outputs.iter().map(name).collect();
        self.extensions.start_for_ports(&input_names, &output_names);
        let epoch = self.extensions.claims_epoch;
        let claims = self.extensions.claims();
        self.devices.midi.sync(&claims, epoch, scanned)
    }

    /// The running programs' business, where the frame drains: the states the supervisors
    /// reported are applied, their send-backs are written out, their commands and reads run
    /// and are answered, and their subscriptions are re-read — a `state` pushed when one
    /// changed. The `extensions.*` commands call it too, so a pending request is serviced
    /// wherever the next look comes from, never dropped.
    pub(crate) fn poll_programs(&mut self) {
        let drained = self.extensions.drain_events();
        // A window belongs to a running surface program: a removed, crashed or stopped-at-its-
        // boundary one leaves no outline behind. The next report brings a restart's back.
        let running = self.extensions.running_programs();
        for open in &mut self.tabs.open {
            open.session.retain_control_surface_windows(&running);
        }
        // The commands of one gesture stream: the newest stands for the run — the earlier
        // values of a fader's move are history the moment the next one lands, and the undo
        // step they shared is unchanged — while each of them is answered either way, so the
        // runner's handler completes and the storm drains in one look instead of one round
        // trip each.
        let mut dropped: Vec<(String, u64, String)> = Vec::new();
        let mut kept: Vec<(String, programs::Event)> = Vec::new();
        for (program, event) in drained {
            match &event {
                programs::Event::Command { token: _, id, params, gesture } => {
                    let same_stream = |(kept_program, kept_event): &(String, programs::Event)| match kept_event {
                        // Only a stream that can stand for itself coalesces: a command whose
                        // calls replace each other — one that takes the `gesture` parameter
                        // (a value set: the newest value is the truth) — on the same target,
                        // the parameters but the gesture. An adjust adds to the step, so its
                        // calls are each their own, whatever the protocol named; a drag on
                        // another track is another target; and a gesture-less command (a
                        // controller's toggle press) is a standalone event — every one
                        // matters, and dropping the middle ones made a second solo press
                        // vanish from the session.
                        programs::Event::Command {
                            id: kept_id, params: kept_params, gesture: kept_gesture, ..
                        } => {
                            kept_program == &program
                                && kept_id == id
                                && gesture.is_some()
                                && kept_gesture.as_deref() == gesture.as_deref()
                                && takes_gesture(id)
                                && same_parameters(kept_params, params)
                                && same_target(id, kept_params, params)
                        }
                        _ => false,
                    };
                    match kept.iter().position(same_stream) {
                        Some(at) => {
                            // This value supersedes the one waiting: the older token is
                            // answered at once, and the newest dispatches in its place.
                            if let (_, programs::Event::Command { token: old_token, .. }) = kept.remove(at) {
                                dropped.push((program.clone(), old_token, id.clone()));
                            }
                            kept.push((program, event));
                        }
                        None => kept.push((program, event)),
                    }
                }
                _ => kept.push((program, event)),
            }
        }
        for (program, token, id) in dropped {
            if let Some(handle) = self.extensions.program(&program) {
                handle.command_answer(token, &id, true, None);
            }
        }
        for (program, event) in kept {
            match event {
                programs::Event::SendBack { port, bytes } => self.devices.midi.send_back(&program, &port, &bytes),
                programs::Event::Command { token, id, params, gesture } => {
                    let params = with_gesture(&id, params, gesture.as_deref());
                    suhina_plugins::trace!("programs dispatch {id} {params}");
                    let (ok, error) = match self.dispatch_for_program(&id, &params) {
                        Ok(_) => (true, None),
                        Err(e) => (false, Some(String::from(e))),
                    };
                    if let Some(handle) = self.extensions.program(&program) {
                        handle.command_answer(token, &id, ok, error);
                    }
                }
                programs::Event::Read { token, id, params } => {
                    let (ok, value, error) = match self.read_for_program(&id, &params) {
                        Ok(value) => (true, Some(value), None),
                        Err(e) => (false, None, Some(String::from(e))),
                    };
                    if let Some(handle) = self.extensions.program(&program) {
                        handle.read_answer(token, &id, ok, value, error);
                    }
                }
                // A subscription the store registers in the drain; its reads run below.
                programs::Event::Subscribe { .. } | programs::Event::Unsubscribe { .. } => {}
                programs::Event::Running
                | programs::Event::Crashed(_)
                | programs::Event::ScriptError(_)
                | programs::Event::Dropped(_) => {}
            }
        }
        // The subscriptions: re-read each one's command, push what changed — the first read
        // after a subscribe always has.
        let reads = self.extensions.sub_reads();
        if reads.is_empty() {
            return;
        }
        let mut results = Vec::new();
        for (program, token, id, params) in reads {
            let result = self.read_for_program(&id, &params);
            results.push((program, token, result.map_err(String::from)));
        }
        for (program, token, id, value) in self.extensions.apply_sub_results(results) {
            if let Some(handle) = self.extensions.program(&program) {
                handle.state_update(token, &id, &value);
            }
        }
    }

    /// Runs a program's command or read: the same command the window, CLI and MCP dispatch, on
    /// the active session. No poll bracket of its own — this dispatch already runs inside one.
    fn dispatch_for_program(&mut self, id: &str, params: &Value) -> Result<Value, CommandError> {
        if let Some(result) = self.listed_or_projects_command(None, id, params) {
            return result;
        }
        self.dispatch_command(None, id, params, policy(id))
    }

    /// A read the program asked for, or a subscription's re-read: only a reading command runs
    /// — the protocol's reads and subscriptions read (docs/spec/surface-programs.md › The
    /// session's commands), so a subscription to an edit cannot make the edit happen on every
    /// look; the edits go through command messages. An id no command has is the dispatch's
    /// own refusal.
    fn read_for_program(&mut self, id: &str, params: &Value) -> Result<Value, CommandError> {
        let kind = projects_commands()
            .find(|c| c.id == id)
            .map(|c| c.kind)
            .or_else(|| crate::commands::commands().iter().find(|c| c.id == id).map(|c| c.kind));
        match kind {
            Some(kind) if kind.effect == crate::commands::Effect::Read => self.dispatch_for_program(id, params),
            Some(_) => Err(format!("{id:?} is not a read; a program's reads and subscriptions read").into()),
            None => self.dispatch_for_program(id, params),
        }
    }
    /// Sends the MIDI inputs' notes to the active project's engine when it is a new one, and
    /// looks at the ports again now and then, so a controller plugged in later is heard. The
    /// running programs' business is [`Self::poll_programs`], called ahead of this from the
    /// frame.
    fn poll_midi(&mut self) -> Vec<String> {
        // The buffer and the engine are picked together: a note from the driver's thread sees
        // one project's pair, never one project's capture beside another's engine.
        let capture = self.active_capture();
        let sender = self.session_mut(None).ok().and_then(Session::take_live_input);
        self.devices.midi.input.route(capture, sender);
        // The tracks' MIDI output (docs/spec/midi-output.md): the new player's queue, and the
        // ports the active project's tracks send to, opened as soon as one is chosen.
        if let Some(receiver) = self.session_mut(None).ok().and_then(Session::take_midi_out) {
            self.devices.midi.track_out.connect(receiver);
        }
        let wanted = self.session_mut(None).map(|s| s.midi_output_ports()).unwrap_or_default();
        let mut notices = Vec::new();
        if wanted != self.devices.midi.track_out.wanted() {
            notices = self.devices.midi.sync_track_outputs(&wanted);
        }
        // The writing thread opens the ports: a port it could not open is said once it tried.
        notices.extend(self.devices.midi.track_out.take_notices());
        if self.devices.midi.system.is_some()
            && (self.devices.midi.synced_epoch != self.extensions.claims_epoch
                || self.devices.midi.checked.is_none_or(|t| t.elapsed() >= crate::midi::MIDI_RESCAN))
        {
            notices.extend(self.look_at_ports());
        }
        notices
    }

    pub fn output_choice(&self) -> &crate::OutputChoice {
        &self.devices.output_choice
    }

    /// Takes the window actions the active project's commands asked for, for the window's next
    /// frame.
    pub fn take_view_actions(&mut self) -> Vec<(String, Value)> {
        self.session_mut(None).map(Session::take_view_actions).unwrap_or_default()
    }

    /// The Launcher windows control surfaces show in the active project.
    pub fn control_surface_windows(&self) -> Vec<crate::ControlSurfaceWindow> {
        self.tabs
            .active
            .and_then(|id| self.get(id))
            .map(|session| session.control_surface_windows().to_vec())
            .unwrap_or_default()
    }

    /// Chooses the output players open on from now on; [`Projects::reopen_output`] moves the
    /// playing one there. The device keeps the input chosen with it, for the next time it is
    /// chosen ([`Projects::remembered_input`]).
    pub fn set_output_choice(&mut self, choice: crate::OutputChoice) {
        let key = choice.device_key();
        let inputs = &mut self.devices.device_inputs;
        if inputs.len() < MAX_DEVICE_INPUTS || inputs.contains_key(&key) {
            inputs.entry(key).or_default().input = choice.input.clone();
        }
        self.devices.output_choice = choice;
        self.devices.output_watched = None;
        self.share_track_input();
    }

    /// The input device `device` was last chosen with, when it was chosen before.
    pub fn remembered_input(&self, device: &crate::OutputChoice) -> Option<crate::InputChoice> {
        self.devices.device_inputs.get(&device.device_key()).map(|kept| kept.input.clone())
    }

    /// The default track input of the audio device chosen: none while Input is off or when
    /// none was chosen for this device.
    pub fn track_input(&self) -> suhina_model::InputChannels {
        let choice = &self.devices.output_choice;
        if choice.input == crate::InputChoice::Off {
            return suhina_model::InputChannels::None;
        }
        self.devices.device_inputs.get(&choice.device_key()).map(|kept| kept.track_input).unwrap_or_default()
    }

    /// The input and default track input every audio device keeps, by
    /// [`crate::OutputChoice::device_key`]; the settings keep them.
    pub fn device_inputs(&self) -> &std::collections::BTreeMap<String, DeviceInputs> {
        &self.devices.device_inputs
    }

    /// Takes what each audio device keeps (the settings, at start): at most
    /// [`MAX_DEVICE_INPUTS`] devices. The device chosen keeps the input it is chosen with.
    pub fn set_device_inputs(&mut self, inputs: std::collections::BTreeMap<String, DeviceInputs>) {
        self.devices.device_inputs = inputs
            .into_iter()
            .filter(|(key, _)| !key.trim().is_empty())
            .map(|(key, mut kept)| {
                if !valid_track_input(kept.track_input) {
                    kept.track_input = suhina_model::InputChannels::None;
                }
                (key.trim().to_lowercase(), kept)
            })
            .take(MAX_DEVICE_INPUTS)
            .collect();
        let choice = self.devices.output_choice.clone();
        self.set_output_choice(choice);
    }

    /// Chooses the audio input new audio tracks take from now on, and armed tracks that hear
    /// none, on the audio device chosen; the tracks that are there keep theirs, and another
    /// device keeps its own. Refused while Input is off, since nothing opens a microphone
    /// unasked (ADR 0017). Returns the device's key.
    pub fn set_track_input(&mut self, input: suhina_model::InputChannels) -> Result<String, CommandError> {
        if !valid_track_input(input) {
            return Err(
                format!("a default track input is channels from 1 to {}", suhina_model::MAX_INPUT_CHANNEL).into()
            );
        }
        let choice = &self.devices.output_choice;
        if choice.input == crate::InputChoice::Off {
            return Err("no input device is chosen: choose one first (audio.setOutput's input)".into());
        }
        let key = choice.device_key();
        let chosen_input = choice.input.clone();
        let inputs = &mut self.devices.device_inputs;
        if inputs.len() >= MAX_DEVICE_INPUTS && !inputs.contains_key(&key) {
            return Err(format!("inputs are kept for at most {MAX_DEVICE_INPUTS} audio devices").into());
        }
        let kept = inputs.entry(key.clone()).or_default();
        kept.input = chosen_input;
        kept.track_input = input;
        self.share_track_input();
        Ok(key)
    }

    /// Gives every open project the default track input of the input device chosen.
    fn share_track_input(&mut self) {
        let input = self.track_input();
        for open in &mut self.tabs.open {
            open.session.set_default_input(input);
        }
    }

    /// Opens the chosen output for project `id` (the active one when `None`), with its
    /// transport stopped. Returns a notice when the chosen device was not there and the default
    /// plays instead.
    pub fn open_output(&mut self, id: Option<ProjectId>) -> Result<Option<String>, CommandError> {
        self.ensure_output_can_close()?;
        if id.is_some() && id != self.tabs.active {
            return Err("only the active project can open the audio output".into());
        }
        if self.session_mut(id)?.player().is_some() {
            return Ok(None);
        }
        if let Some(player) = self.session_mut(id)?.sync.suspended.as_mut() {
            match player.reset_ready() {
                Ok(false) => return Ok(None),
                Ok(true) => {}
                Err(error) => {
                    self.session_mut(id)?.release_player();
                    return Err(CommandError::new(error));
                }
            }
        }
        if let Some(mut idle) = self.devices.idle.take() {
            let cue_gain = self.devices.output_choice.cue_gain;
            let session = self.session_mut(id)?;
            let result = session.resume_output(&mut idle, cue_gain);
            if result.is_err() && !session.sync.output_open_failed {
                self.devices.idle = Some(idle);
            }
            return result.map(|()| None);
        }
        let system = self.devices.audio.clone().ok_or("no audio output here")?;
        let choice = self.devices.output_choice.clone();
        let session = self.session_mut(id)?;
        let (mut notice, mut kept) = (None, false);
        session
            .replace_player(|project, audio, assets, previous| {
                system.open(project, audio, assets, &choice, previous).map(|opened| {
                    notice = opened.notice;
                    kept = opened.plugins_kept;
                    opened.player
                })
            })
            .map_err(|e| {
                suhina_plugins::trace!("audio output open failed: choice {choice:?}, error {e}");
                CommandError::new(format!("no audio output: {e}"))
            })?;
        if kept {
            session.retain_plugins_at_player_rate();
        } else {
            session.restart_plugins();
        }
        self.devices.outputs_opened = self.devices.outputs_opened.wrapping_add(1);
        Ok(notice)
    }

    /// How many times an output was opened in this run ([`Projects::open_output`],
    /// [`Projects::reopen_output`]): a list of the devices made before the last opening may be
    /// out of date.
    pub fn outputs_opened(&self) -> u64 {
        self.devices.outputs_opened
    }

    /// Moves the active project's output to the one chosen now, keeping the transport where
    /// it is (the playhead, playing or stopped, and the metronome) and the plug-ins running.
    /// After a failed opening, a new choice opens a stopped output; an intentionally detached
    /// project stays detached.
    /// Returns a notice as [`Projects::open_output`].
    pub fn reopen_output(&mut self) -> Result<Option<String>, CommandError> {
        self.ensure_output_can_close()?;
        if self.tabs.active.and_then(|id| self.get(id)).is_some_and(|s| s.sync.suspended.is_some()) {
            self.open_output(None)?;
            if self.tabs.active.and_then(|id| self.get(id)).is_some_and(|s| s.sync.suspended.is_some()) {
                return Err("the project audio is still stopping; retry the device change when it is ready".into());
            }
        }
        // The preview output opens on the new choice when next needed.
        self.close_preview_output();
        self.devices.idle = None;
        let Some(system) = self.devices.audio.clone() else { return Ok(None) };
        let choice = self.devices.output_choice.clone();
        let Ok(session) = self.session_mut(None) else { return Ok(None) };
        let metronome = session.live.metronome.0;
        let Some(transport) =
            session.player().map(|player| crate::audio::Transport::of(player, metronome)).transpose()?
        else {
            return if session.sync.output_open_failed { self.open_output(None) } else { Ok(None) };
        };
        let began = std::time::Instant::now();
        suhina_plugins::trace!("audio reopen begin: choice {choice:?}, transport {transport:?}");
        let (mut notice, mut kept) = (None, false);
        session
            .replace_player(|project, audio, assets, previous| {
                system.open(project, audio, assets, &choice, previous).map(|opened| {
                    notice = opened.notice;
                    kept = opened.plugins_kept;
                    opened.player
                })
            })
            .map_err(|e| {
                suhina_plugins::trace!("audio output open failed: choice {choice:?}, error {e}");
                CommandError::new(format!("no audio output: {e}"))
            })?;
        if kept {
            session.retain_plugins_at_player_rate();
        } else {
            session.restart_plugins();
        }
        if let Ok(player) = session.player_mut() {
            transport.restore(player)?;
        }
        suhina_plugins::trace!(
            "audio reopen complete: {:.1} ms, plugins_kept={kept}, output {:?}, restored {transport:?}",
            began.elapsed().as_secs_f64() * 1000.0,
            session.player().and_then(crate::Player::output_info)
        );
        // Plug-ins that could not carry over start again; retained instances stay alive.
        session.sync_plugins();
        self.devices.outputs_opened = self.devices.outputs_opened.wrapping_add(1);
        Ok(notice)
    }

    pub fn len(&self) -> usize {
        self.tabs.open.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.open.is_empty()
    }

    /// Adds `session` after the last tab and makes it active. The previously active project
    /// stops playing. `name` defaults to the source file's name, or "Untitled N".
    pub fn add(&mut self, session: Session, name: Option<String>) -> Result<ProjectId, CommandError> {
        self.ensure_output_can_close()?;
        if self.tabs.open.len() >= MAX_OPEN_PROJECTS {
            return Err(format!("at most {MAX_OPEN_PROJECTS} projects can be open; close one first").into());
        }
        self.tabs.last_id = self.tabs.last_id.checked_add(1).ok_or("too many projects opened in this session")?;
        let id = ProjectId(self.tabs.last_id);
        let name = name
            .or_else(|| session.source().and_then(|s| s.file_stem()).map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| format!("Untitled {}", id.0));
        if let Some(preview) = self.preview.as_mut()
            && let Some(idle) = preview.suspend_output()?
        {
            self.devices.idle = Some(idle);
        }
        self.preview = None;
        let mut session = session;
        // Every project plays as the user set it (#1384).
        session.set_implicit_tones(self.implicit_tones);
        if session.trusted() == &suhina_media::Trusted::default() {
            let source = session.source().map(Path::to_path_buf);
            session.set_trusted(self.trusted_audio_for(source.as_deref()));
        }
        session.set_default_input(self.track_input());
        if let Some(base) = &self.devices.library_base {
            session.set_library_base(base.clone());
        }
        self.suspend_active()?;
        self.tabs.open.push(Open { id, name, session });
        self.tabs.active = Some(id);
        // Opening a project is an active-project change like a tab switch: even a reading that
        // matches the previous project's must reach the surface programs again.
        self.extensions.forget_subscription_values();
        self.sync_capture();
        Ok(id)
    }

    /// The session previews play in: the active project's, or with none open the empty one of
    /// the previews' own, once it has been made ([`Projects::preview_session_mut`]).
    pub fn preview_session(&self) -> Option<&Session> {
        match self.tabs.active {
            Some(id) => self.get(id),
            None => self.preview.as_ref(),
        }
    }

    /// The session previews play in, as [`Projects::preview_session`]; with no project open,
    /// the previews' own empty session is made and its player opened on the chosen output
    /// when there is none yet. Only one output is ever open: this one exists only while no
    /// project is, and a project's output opens after it is closed (ADR 0011).
    pub fn preview_session_mut(&mut self) -> Result<&mut Session, CommandError> {
        if self.tabs.active.is_some() {
            return self.session_mut(None);
        }
        if self.preview.as_ref().is_none_or(|s| s.player().is_none()) {
            let system = self.devices.audio.clone().ok_or("no audio output here: open or make a project to preview")?;
            let choice = self.devices.output_choice.clone();
            let mut session = Session::new(suhina_model::Project::default());
            if let Some(mut idle) = self.devices.idle.take() {
                if let Err(error) = session.resume_output(&mut idle, choice.cue_gain) {
                    if !session.sync.output_open_failed {
                        self.devices.idle = Some(idle);
                    }
                    return Err(error);
                }
            } else {
                session
                    .replace_player(|project, audio, assets, previous| {
                        system.open(project, audio, assets, &choice, previous).map(|opened| opened.player)
                    })
                    .map_err(|e| {
                        suhina_plugins::trace!("audio output open failed: choice {choice:?}, error {e}");
                        CommandError::new(format!("no audio output: {e}"))
                    })?;
            }
            self.preview = Some(session);
        }
        if let Some(session) = self.preview.as_mut()
            && let Some(base) = &self.devices.library_base
        {
            session.set_library_base(base.clone());
        }
        self.preview.as_mut().ok_or_else(no_project)
    }

    /// Closes the output previews play on while no project is open, so a project can open its
    /// own (a device may only be open once). The desktop app calls it before opening a project's
    /// output; adding a project and choosing another output do too.
    pub fn close_preview_output(&mut self) {
        // The preview cannot currently open a panel, but keep a future panel from
        // blocking this infallible cleanup entry point too.
        if self.preview.as_ref().and_then(Session::player).is_none_or(|p| !p.control_panel_open()) {
            self.preview = None;
        }
    }

    /// Output replacement and tab changes must not join an owner blocked in its native dialog.
    pub fn ensure_output_can_close(&self) -> Result<(), CommandError> {
        let panel_open =
            self.tabs.open.iter().any(|o| o.session.player().is_some_and(crate::Player::control_panel_open))
                || self.preview.as_ref().and_then(Session::player).is_some_and(crate::Player::control_panel_open)
                || self.devices.idle.as_ref().is_some_and(crate::Player::control_panel_open);
        if panel_open { Err(CommandError::new("close the ASIO control panel first".into())) } else { Ok(()) }
    }

    pub fn active(&self) -> Option<ProjectId> {
        self.tabs.active
    }

    /// The ids of the open projects in tab order.
    pub fn ids(&self) -> Vec<ProjectId> {
        self.tabs.open.iter().map(|o| o.id).collect()
    }

    /// The name `id` is shown with, as in its tab.
    pub fn name(&self, id: ProjectId) -> Option<&str> {
        self.tabs.open.iter().find(|o| o.id == id).map(|o| o.name.as_str())
    }

    pub fn get(&self, id: ProjectId) -> Option<&Session> {
        self.tabs.open.iter().find(|o| o.id == id).map(|o| &o.session)
    }

    pub fn get_mut(&mut self, id: ProjectId) -> Option<&mut Session> {
        self.tabs.open.iter_mut().find(|o| o.id == id).map(|o| &mut o.session)
    }

    /// Gives every other open project what `from` (the active one for `None`) copied: tracks,
    /// clips, devices and notes, so a copy in one tab pastes into any tab (#919). Pastes give
    /// what they place ids of the project they paste into. The tracks copied clips came from are
    /// that project's own, so elsewhere a clip paste names its track. [`Projects::execute`] does
    /// it after a copy or a cut; a caller that runs those on a session directly, as the window
    /// does, calls it after them.
    pub fn share_clipboards(&mut self, from: Option<ProjectId>) {
        let from = from.or(self.tabs.active);
        let Some(copied) = from.and_then(|t| self.tabs.open.iter().find(|o| o.id == t)) else { return };
        let mut clipboards = copied.session.clipboards.clone();
        clipboards.tracks.clear();
        // A copied sender's route to a track left behind names a track of this project only.
        clipboards.whole_tracks.forget_routes_left_behind();
        // A file the person chose for a copied device goes with the copy, so the Amp Modeler
        // pasted in another project runs its model there (`Session::resolve_device_file`). Only
        // the files the copied devices name, and only for a paste: another project naming the
        // same path reads it from where its own audio may be.
        let named = clipboards.file_states();
        clipboards.chosen_files =
            copied.session.device_files.chosen.iter().filter(|path| named.contains(*path)).cloned().collect();
        for open in self.tabs.open.iter_mut().filter(|o| Some(o.id) != from) {
            open.session.clipboards = clipboards.clone();
        }
    }

    /// Whether `id` is a command that fills a clipboard, after which [`Projects::share_clipboards`]
    /// gives every tab what it copied.
    pub fn copies(id: &str) -> bool {
        policy(id).is_some_and(|p| p.after == crate::After::Copies)
    }

    /// The session `id` names, or the active one when `id` is `None`.
    pub fn session_mut(&mut self, id: Option<ProjectId>) -> Result<&mut Session, CommandError> {
        let id = match id.or(self.tabs.active) {
            Some(id) => id,
            None => return Err(no_project()),
        };
        self.get_mut(id).ok_or_else(|| unknown_project(id))
    }

    /// Makes `id` active. The previous project's engine is suspended while its
    /// device stays open for the destination, so only one project plays at a time.
    pub fn switch(&mut self, id: ProjectId) -> Result<(), CommandError> {
        self.ensure_output_can_close()?;
        if self.get(id).is_none() {
            return Err(unknown_project(id));
        }
        self.activate(id)?;
        Ok(())
    }

    /// Moves `step` tabs from the active project, wrapping around. Returns the new active id.
    pub fn cycle(&mut self, step: isize) -> Result<ProjectId, CommandError> {
        self.ensure_output_can_close()?;
        let len = self.tabs.open.len();
        let current =
            self.tabs.active.and_then(|a| self.tabs.open.iter().position(|o| o.id == a)).ok_or_else(no_project)?;
        let distance = step.unsigned_abs() % len;
        let target = if step >= 0 { (current + distance) % len } else { (current + len - distance) % len };
        let id = self.tabs.open.get(target).map(|o| o.id).ok_or_else(no_project)?;
        self.activate(id)?;
        Ok(id)
    }

    /// Closes `id` and returns its session. If it was active, the tab to its right becomes
    /// active (or the one to its left when it was the last).
    /// Closing is a critical operation: with backups before critical operations, a project with
    /// unsaved changes is backed up first.
    pub fn close(&mut self, id: ProjectId) -> Result<Session, CommandError> {
        self.ensure_output_can_close()?;
        if self.get(id).is_none() {
            return Err(unknown_project(id));
        }
        self.back_up_critical(id);
        if self.tabs.active == Some(id) {
            self.suspend_active()?;
        }
        self.backups_after_close(id);
        let index = self.tabs.open.iter().position(|o| o.id == id).ok_or_else(|| unknown_project(id))?;
        let mut closed = self.tabs.open.remove(index);
        // The device has already moved to the idle engine. Retire this session's
        // cached engine and plug-ins independently of the neighbouring project.
        closed.session.release_player();
        if self.tabs.active == Some(id) {
            self.tabs.active = None;
            let neighbour = self.tabs.open.get(index).or_else(|| self.tabs.open.last()).map(|o| o.id);
            if let Some(next) = neighbour {
                self.activate(next)?;
            }
        }
        self.sync_capture();
        Ok(closed.session)
    }

    /// Closes every open project, as quitting does, and lets their sessions go at once, each on
    /// a thread of its own ([`let_go`]): their names and threads, to wait for. A window shows
    /// the projects still going meanwhile.
    pub fn let_go_all(&mut self) -> Vec<(String, std::thread::JoinHandle<()>)> {
        self.devices.idle = None;
        self.preview = None;
        self.tabs.active = None;
        self.devices.midi.input.set_capture(None);
        self.tabs.open.drain(..).filter_map(|o| Some((o.name, let_go(o.session)?))).collect()
    }

    /// [`Projects::let_go_all`], then waits up to `timeout` for them. Returns whether every one
    /// was let go in time: a plug-in still busy then is left to its host, which ends when this
    /// process does. A timeout the clock cannot add (`Duration::MAX`) is no deadline, not an
    /// overflow: the quit waits for the reset and the projects however long they take.
    pub fn close_all(&mut self, timeout: std::time::Duration) -> bool {
        // A controller keeps its last lights after the app closes its output: turn every claimed
        // controller dark before the projects, and the app, go. The reset and the wait share
        // one deadline, so quit is bounded by `timeout`, not by twice it.
        let deadline = std::time::Instant::now().checked_add(timeout);
        self.devices.midi.reset_outputs(deadline);
        let started = std::time::Instant::now();
        let going = self.let_go_all();
        if going.is_empty() {
            return true;
        }
        while going.iter().any(|(_, g)| !g.is_finished()) {
            if deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
                suhina_plugins::trace!("quit: projects not let go after {timeout:?}; their plug-ins end with the app");
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        suhina_plugins::trace!("quit: projects let go in {:?}", started.elapsed());
        true
    }

    /// Whether a track with no instrument plays its notes as sine tones (#1384), the user's
    /// setting: every open project and every one opened later plays so, off by default. The
    /// browser's preview of a MIDI file is its own and keeps its instrument.
    pub fn set_implicit_tones(&mut self, on: bool) {
        self.implicit_tones = on;
        for open in &mut self.tabs.open {
            open.session.set_implicit_tones(on);
        }
    }

    /// The most bytes the files of frozen tracks may take in the settings folder (the user's
    /// setting); `None` is no limit. Until it is set, as in the CLI and the MCP server, none is
    /// removed.
    pub fn set_freeze_limit(&mut self, limit: Option<u64>) {
        if self.freeze_cleanup.limit != limit {
            self.freeze_cleanup = FreezeCleanup { limit, due: true };
        }
    }

    /// What [`Self::set_freeze_limit`] set.
    pub fn freeze_limit(&self) -> Option<u64> {
        self.freeze_cleanup.limit
    }

    /// The cleanup to run now, off this thread: there is a limit, there may be too many files,
    /// and it is known which ones the open projects use.
    pub(crate) fn freeze_cleanup(&mut self, settings: &Path) -> Option<impl FnOnce() -> usize + Send + 'static> {
        for open in &mut self.tabs.open {
            self.freeze_cleanup.due |= open.session.take_freeze_written();
        }
        let limit = self.freeze_cleanup.limit.filter(|_| self.freeze_cleanup.due)?;
        let in_use: Option<Vec<Vec<String>>> = self.tabs.open.iter().map(|open| open.session.freeze_keys()).collect();
        let in_use = in_use?.into_iter().flatten().collect();
        self.freeze_cleanup.due = false;
        let settings = settings.to_path_buf();
        Some(move || crate::freeze_cache::clean(&settings, limit, &in_use, std::time::SystemTime::now()))
    }

    /// Uses `library` for the `plugin.*` commands instead of the one in Suhina's settings
    /// folder (for tests, or a portable setup).
    pub fn with_library(library: Library) -> Self {
        Self { plugin_host: PluginHost { library, ..PluginHost::default() }, ..Self::default() }
    }

    /// Points the extensions store at `root`, over `SUHINA_EXTENSIONS` too, so a test's store
    /// is its own whatever the developer's environment names, and reads what is there.
    pub fn with_extensions_root(mut self, root: &Path) -> Self {
        self.extensions.force_root(root);
        self
    }

    /// The extensions store's root: `root` itself, unless `SUHINA_EXTENSIONS` named a root, in
    /// which case that one wins (ADR 0015). The app gives its data folder's at start-up; the
    /// CLI and the standalone MCP server rely on [`Projects::new`]'s default.
    pub fn set_extensions_root(&mut self, root: &Path) {
        self.extensions.set_root(root);
    }

    /// Installs every shipped surface program into the extensions store when it is not there,
    /// and updates the copies Suhina installed ([`crate::shipped_scripts`],
    /// docs/spec/shipped-scripts.md); the store's port scan runs what it finds. The start
    /// calls it once the store's root is set. Returns the lines a start-up failure should say.
    pub fn install_shipped_scripts(&mut self) -> Vec<String> {
        crate::shipped_scripts::install(&mut self.extensions).1
    }

    /// The one program running, for the tests: this slice's store starts none by itself, so
    /// the tests start exactly one and know which one it is. Not `cfg(test)`: the integration
    /// tests in `tests/extension_programs.rs` reach these through the compiled lib. The MIDI
    /// slice will use the by-id accessors on the store instead.
    pub fn test_extensions_program(&self) -> Option<&crate::extensions::programs::Handle> {
        self.extensions.programs()
    }

    /// Drains the running programs' events through the store's one drain, blocking until an
    /// event answers `which`: the states are applied and the event comes back, so the tests
    /// see events without stealing them from the session, on a signal rather than a clock.
    /// The error is the terminal reason: the supervisor is over and the event cannot come.
    pub fn test_extensions_wait_for(
        &mut self,
        which: impl Fn(&crate::extensions::programs::Event) -> bool,
    ) -> Result<crate::extensions::programs::Event, String> {
        self.extensions.wait_for_event(which).map(|(_, event)| event)
    }

    /// Blocks until a running program's queue holds an event that answers `which`, and leaves
    /// it queued for the frame's drain: the router's tests wait for a send-back this way, then
    /// let `poll_plugins` take it and write it out. The error is the terminal reason.
    pub fn test_extensions_peek_for(
        &mut self,
        which: impl Fn(&crate::extensions::programs::Event) -> bool,
    ) -> Result<(), String> {
        self.extensions.peek_for_event(which)
    }

    /// The deadlines the programs started from now on are supervised with. The end-to-end
    /// tests give [`crate::extensions::programs::Deadlines::NEVER`]: a runner on a loaded
    /// machine is never ended by a clock there, so a crash is a failure the test says at once
    /// instead of a restart it must ride out (AGENTS.md rule 7). Not `cfg(test)`: the
    /// integration tests in other crates call it.
    pub fn test_extensions_deadlines(&mut self, deadlines: crate::extensions::programs::Deadlines) {
        self.extensions.deadlines = deadlines;
    }

    /// Why the running program's supervisor is over, for the tests' pump: `None` while it can
    /// still report an event.
    pub fn test_extensions_reason(&self) -> Option<String> {
        let shared = self.extensions.event_queue()?;
        shared.terminal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The plug-in library. Taking it for changing counts as changing it: sessions get a new
    /// catalog the next time they start a plug-in.
    pub fn library_mut(&mut self) -> &mut Library {
        self.plugin_host.env = None;
        &mut self.plugin_host.library
    }

    /// What sessions start plug-ins with (ADR 0006): the catalog, the host executable and how
    /// plug-ins share host processes.
    pub fn plugin_env(&mut self) -> std::sync::Arc<crate::PluginEnv> {
        if let Some(env) = &self.plugin_host.env {
            return std::sync::Arc::clone(env);
        }
        let env = std::sync::Arc::new(crate::PluginEnv::from_library(&mut self.plugin_host.library));
        self.plugin_host.env = Some(std::sync::Arc::clone(&env));
        env
    }

    /// Uses `library` for the browser and the `library.*` commands: the desktop app and the
    /// MCP server give it Suhina's settings folder.
    pub fn set_file_library(&mut self, library: suhina_library::Library) {
        self.browser.files = library;
        // The sound map keeps its caches beside the library's indexes.
        self.browser.sound_map = None;
        self.browser.sound_map_revision = None;
        self.browser.library_generation = self.browser.library_generation.wrapping_add(1);
    }

    /// Raised at every library replacement, whoever asked for it ([#1254] review): a view
    /// whose kept state could read as the new library's own keys on this instead.
    pub fn library_generation(&self) -> u64 {
        self.browser.library_generation
    }

    /// The library's root (`Documents/Suhina`, [ADR 0036]): where the user's own presets are
    /// saved, and where the library's folders sit. Given to every project open now and from
    /// now on, like the default track input is.
    /// The library's root, when it was set ([`Projects::set_library_base`], ADR 0036).
    pub fn library_base(&self) -> Option<&Path> {
        self.devices.library_base.as_deref()
    }

    pub fn set_library_base(&mut self, base: PathBuf) {
        self.devices.library_base = Some(base.clone());
        for open in &mut self.tabs.open {
            open.session.set_library_base(base.clone());
        }
        if let Some(session) = self.preview.as_mut() {
            session.set_library_base(base);
        }
    }

    /// Every open project's session.
    pub(crate) fn sessions_mut(&mut self) -> impl Iterator<Item = &mut Session> {
        self.tabs.open.iter_mut().map(|open| &mut open.session)
    }

    /// The browser's library.
    pub fn file_library_mut(&mut self) -> &mut suhina_library::Library {
        &mut self.browser.files
    }

    /// Who made the preset at `path` and what it is for, read from the file once until it changes.
    pub fn preset_details(&mut self, path: &Path) -> &suhina_device_registry::PresetDetails {
        self.browser.preset_details.of(path)
    }

    /// Moves `paths` to the Trash for `device.deletePreset`: the system's, or the one
    /// [`Projects::test_set_preset_trash`] gave. The returned handle puts them back if clearing
    /// the library's records fails.
    pub(crate) fn trash_preset_paths(&self, paths: &[PathBuf]) -> Result<crate::library::Trashed, String> {
        match self.browser.preset_trash {
            Some(crate::library::PresetTrash::Simple(trash)) => trash(paths).map(|()| crate::library::Trashed::none()),
            #[cfg(test)]
            Some(crate::library::PresetTrash::Restorable(trash)) => trash(paths),
            None => crate::library::system_trash(paths),
        }
    }

    /// Sets the Trash `device.deletePreset` moves presets to, so tests do not touch the real
    /// one. Not `cfg(test)`: the integration tests in other crates reach it through the
    /// compiled lib.
    pub fn test_set_preset_trash(&mut self, trash: fn(&[PathBuf]) -> Result<(), String>) {
        self.browser.preset_trash = Some(crate::library::PresetTrash::Simple(trash));
    }

    /// Lets the projects opened from now on read their audio wherever it is on a local disk, as
    /// the desktop app and the CLI do for a project the person names
    /// (`docs/spec/missing-files.md` › Project file boundaries); off, only the trusted files and
    /// folders outside a project's folder are read (the MCP server).
    pub fn read_local_audio(&mut self, on: bool) {
        self.devices.local_audio = on;
    }

    /// The audio outside a project's folder that opening it may read: the files the person
    /// loaded into a project and saved it with, and the browser's library folders
    /// (`docs/spec/missing-files.md` › Project file boundaries).
    pub fn trusted_audio(&mut self) -> suhina_media::Trusted {
        self.trusted_audio_for(None)
    }

    /// Opens the project at `path` in a session, a `.suhina` file read or a Live Set imported,
    /// and with `options.audio` decodes the audio its clips play ([`Projects::load_audio`]). The
    /// one way the window, the CLI and the MCP server open a project from disk (#764 › 3). The
    /// session is not added to the open projects: the caller adds it ([`Projects::add`]) or shows
    /// it. Its frozen tracks' files are looked for in the cache beside the file library, where
    /// this Suhina renders them (`docs/spec/track-freeze.md` › The cache). Returns the session and
    /// what could not be read.
    pub fn open_path(&mut self, path: &Path, options: OpenOptions) -> Result<(Session, Vec<String>), CommandError> {
        // The library's base is the session's before its first loads ([ADR 0036]): a device's
        // file state may be a library-relative path, which resolves against it, and a load
        // that ran without it is built again when the base arrives ([ADR 0036] › 4, the
        // review).
        let mut trusted = self.trusted_audio_for(Some(path));
        let (mut session, mut warnings) =
            Session::open_with_import_samples(path, self.devices.library_base.as_deref(), &trusted, |files| {
                self.browser.files.resolve_import_samples(files)
            })?;
        // The files an imported package carried are the importer's own, trusted whether or not
        // audio is decoded in this frontend.
        trusted.files.extend(session.imported_media().iter().cloned());
        session.set_trusted(trusted);
        // An export before the first frame, or by a frontend that renders no freezes (the CLI),
        // plays the files the window and the MCP server wrote there.
        if let Some(settings) = self.browser.files.settings() {
            session.set_freeze_folder(settings);
        }
        if options.audio {
            warnings.extend(self.load_audio(&mut session));
        }
        Ok((session, warnings))
    }

    /// Decodes the audio `session`'s project plays, from its folder and, outside it, from what
    /// this Suhina trusts ([`Projects::trusted_audio_for`]: the library's folders, the project's
    /// own folders and the files the person saved; `docs/spec/missing-files.md` › Project file
    /// boundaries). Every frontend trusts the same (#764 › 3, decided 2026-11-02). The session keeps
    /// the audio and what it trusts, for files decoded later. Returns the files that could not be
    /// read.
    pub fn load_audio(&mut self, session: &mut Session) -> Vec<String> {
        let folder = session
            .audio_folder()
            .map(Path::to_path_buf)
            .or_else(|| session.source().and_then(Path::parent).map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let source = session.source().map(Path::to_path_buf);
        let mut trusted = self.trusted_audio_for(source.as_deref());
        // The files an imported DAWproject package carried are the importer's own, vouched for
        // by the exact paths it extracted (`docs/spec/missing-files.md` › Project file boundaries).
        trusted.files.extend(session.imported_media().iter().cloned());
        let decoded = suhina_media::decode_project_audio_found(session.project(), &folder, &trusted);
        session.set_trusted(trusted);
        // With where each file was read from, which saving uses for it (#617).
        session.set_audio_found(decoded.pool, decoded.found);
        decoded.warnings
    }

    /// [`Projects::trusted_audio`] for the project saved as `project`: with the folders outside
    /// it that its audio was loaded from (kept on this machine, not in the project).
    pub fn trusted_audio_for(&mut self, project: Option<&Path>) -> suhina_media::Trusted {
        let mut folders: Vec<PathBuf> = self.browser.files.folders().into_iter().map(|f| f.path).collect();
        if let Some(project) = project {
            folders.extend(self.browser.files.project_folders(&std::path::absolute(project).unwrap_or_default()));
        }
        suhina_media::Trusted {
            folders,
            files: self.browser.files.trusted_audio().into_iter().collect(),
            local: self.devices.local_audio,
        }
    }

    /// The window plug-in editors open over (a Win32 `HWND`, an X11 window id): the desktop
    /// app's main window, so editors float above it. `None` gives them windows of their own.
    pub fn set_editor_owner(&mut self, owner: Option<u64>) {
        self.plugin_host.editor_owner = owner;
    }

    /// Whether plug-in editors open embedded in the owner window's device panel rather than
    /// in windows of their own (nothing without an owner window).
    pub fn set_editor_embedding(&mut self, embed: bool) {
        self.plugin_host.editor_embed = embed;
    }

    /// The ports a program holds now, by extension id, for a restart's handshake: what the
    /// old process held, which the router keeps until its next look opens the same ports
    /// for the new one.
    pub(crate) fn program_ports(&self, id: &str) -> (Vec<String>, Vec<String>) {
        self.devices.midi.held(id)
    }

    /// Keeps the active project's plug-ins in line with it (ADR 0006): starts new ones in the
    /// background, takes in the ones that have started, notices crashes. Call it often from the
    /// thread that owns the projects (the window calls it every frame); commands call it too.
    /// Returns what the user should hear about. It also lets the playing engine catch up with
    /// a drag that outran it ([`Session::catch_up_player`]).
    pub fn poll_plugins(&mut self) -> Vec<String> {
        let mut notices = Vec::new();
        // Let subscriptions read what the takes are now; the notices stay queued until the
        // window's own poll below, so a program's `record.state` cannot take them first.
        if let Some(session) = self.tabs.active.and_then(|id| self.get_mut(id)) {
            session.poll_recording_keeping_notices();
        }
        self.poll_programs();
        if let Some(session) = self.tabs.active.and_then(|id| self.get_mut(id)) {
            // Every subscription has read the notices up to here. A take finished by the poll
            // below queues a new notice for the next frame's readings while the window gets it
            // now, so neither consumer can take one from the other.
            session.clear_surface_recording_notices();
            session.catch_up_player();
            notices.extend(session.poll_recording());
        }
        // A tab can return before its retained plug-ins finish clearing their tails.
        // Keep the device silent until the worker completes; never join a busy worker.
        if self.devices.idle.is_some()
            && self.tabs.active.and_then(|id| self.get(id)).is_some_and(|s| s.sync.suspended.is_some())
            && let Err(error) = self.open_output(None)
        {
            notices.push(error.to_string());
        }
        notices.extend(self.check_output());
        // First, so a frozen track whose file is there starts no plug-ins.
        notices.extend(self.sync_active_freezes());
        notices.extend(self.sync_active_plugins());
        notices.extend(self.poll_midi());
        notices
    }

    /// Opens the active project's output again when its device reported an error: a driver
    /// that asked to be reset (ASIO, after its buffer size or sample rate changed in its own
    /// panel), or a device unplugged, which then falls back to the default one. While the
    /// output plays in place of the chosen device, looks every few seconds whether that device
    /// is back and, when it is, moves the output there, keeping the transport (as
    /// `audio.setOutput` does). Returns what the user should hear about.
    pub fn check_output(&mut self) -> Vec<String> {
        let Some(info) = self.session_mut(None).ok().and_then(|s| s.player()).and_then(crate::Player::output_info)
        else {
            return Vec::new();
        };
        if info.failed {
            if self.devices.output_retried.is_some_and(|t| t.elapsed() < OUTPUT_RETRY) {
                return Vec::new();
            }
            self.devices.output_retried = Some(std::time::Instant::now());
            let why = info.failure.unwrap_or("the audio device reported an error");
            suhina_plugins::trace!("audio output failed: {why} ({} on {})", info.device, info.host);
            return match self.reopen_output() {
                Ok(notice) => {
                    let mut said = vec![format!("{why}; the audio output was opened again")];
                    said.extend(notice);
                    said
                }
                Err(e) => vec![e.message],
            };
        }
        if info.fallback { self.return_to_chosen() } else { Vec::new() }
    }

    /// Moves the output back to the chosen device when the audio system says it is there,
    /// asking at most every [`OUTPUT_WATCH`].
    fn return_to_chosen(&mut self) -> Vec<String> {
        let Some(system) = self.devices.audio.clone() else { return Vec::new() };
        if self.devices.output_watched.is_some_and(|t| t.elapsed() < OUTPUT_WATCH) {
            return Vec::new();
        }
        self.devices.output_watched = Some(std::time::Instant::now());
        if system.chosen_present(&self.devices.output_choice) != Some(true) {
            return Vec::new();
        }
        if let Err(e) = self.reopen_output() {
            return vec![e.message];
        }
        // Gone again meanwhile: it plays in place of it again, and the next look tries again.
        let now = self.session_mut(None).ok().and_then(|s| s.player()).and_then(crate::Player::output_info);
        match now {
            Some(info) if !info.fallback => vec![format!("the audio device {} is back; it plays again", info.device)],
            _ => Vec::new(),
        }
    }

    fn sync_active_plugins(&mut self) -> Vec<String> {
        let Some(active) = self.tabs.active else { return Vec::new() };
        // The catalog is handed over even when the project has no player (a stopped headless
        // session, an agent's): the device commands look the installed plug-ins up in it, and
        // a sync without a player only keeps the rack stopped.
        let env = self.plugin_env();
        let (owner, embed) = (self.plugin_host.editor_owner, self.plugin_host.editor_embed);
        let Some(session) = self.get_mut(active) else { return Vec::new() };
        session.rack_mut().set_env(env);
        session.rack_mut().set_owner(owner);
        session.rack_mut().set_embedding(embed);
        let notices = session.sync_plugins();
        // A plug-in that turned out to edit clips is remembered, so the catalog lists it as one
        // (in every project); its devices stay inserts unless they are clip hosts.
        let learned = session.rack_mut().take_ara_learned();
        for spec in learned {
            if let Ok(true) = self.plugin_host.library.mark_ara(&spec) {
                self.plugin_host.env = None;
            }
        }
        notices
    }

    /// Renders what the active project's frozen tracks need ([`Session::sync_freezes`]) at its
    /// output's sample rate, into the settings folder the file library is kept in: nothing is
    /// rendered for a project without an output, or where Suhina keeps no settings.
    fn sync_active_freezes(&mut self) -> Vec<String> {
        let Some(settings) = self.browser.files.settings().map(Path::to_path_buf) else { return Vec::new() };
        // An export of any open project looks there.
        for open in &mut self.tabs.open {
            open.session.set_freeze_folder(&settings);
        }
        if let Some(clean) = self.freeze_cleanup(&settings) {
            // Without a thread for it, the next file that is written tries again.
            let _ = std::thread::Builder::new().name("suhina-freeze-cleanup".into()).spawn(clean);
        }
        let Some(session) = self.tabs.active.and_then(|id| self.get_mut(id)) else { return Vec::new() };
        let Some(sample_rate) = session.player().map(crate::Player::sample_rate) else { return Vec::new() };
        session.sync_freezes(&settings, sample_rate)
    }

    /// Runs command `id`: a `project.*` (on the open projects) or `plugin.*` command on the open projects (and the
    /// plug-in library), anything else on the active project. `command.list` lists every kind.
    pub fn execute(&mut self, id: &str, params: &Value) -> Result<Value, CommandError> {
        self.execute_in(None, id, params)
    }

    /// Like [`Projects::execute`], but a project command runs on `project` instead of the active
    /// one. Transport commands only work on the active project, the one that plays.
    pub fn execute_in(&mut self, project: Option<ProjectId>, id: &str, params: &Value) -> Result<Value, CommandError> {
        if let Some(result) = self.listed_or_projects_command(project, id, params) {
            return result;
        }
        // With no project open, previews play in the previews' own session.
        let policy = policy(id);
        if let Some(result) = self.preview_dispatch(project, id, params, policy) {
            return result;
        }
        // A command may need a plug-in that has started meanwhile, or add one.
        self.poll_plugins();
        let result = self.dispatch_command(project, id, params, policy);
        self.poll_plugins();
        result
    }

    /// `command.list`, and a `project.*`/`plugin.*` command on the open projects: the part of
    /// [`Self::execute_in`] that is not one project's command, shared with the program
    /// dispatch. `Some` when one of them took the call.
    fn listed_or_projects_command(
        &mut self,
        project: Option<ProjectId>,
        id: &str,
        params: &Value,
    ) -> Option<Result<Value, CommandError>> {
        if id == "command.list" {
            return Some(crate::commands::check_params(id, &[], params).map(|()| all_commands()));
        }
        let spec = projects_commands().find(|c| c.id == id)?;
        if project.is_some() {
            return Some(Err(format!("{id} does not run on one project; it takes no target project").into()));
        }
        let checked = crate::commands::check_params(id, spec.params, params);
        Some(checked.and_then(|()| (spec.run)(self, params)))
    }

    /// With no project open, previews play in the previews' own session: the part of
    /// [`Self::execute_in`] before a project's command. `Some` when a preview took the call.
    fn preview_dispatch(
        &mut self,
        project: Option<ProjectId>,
        id: &str,
        params: &Value,
        policy: Option<Policy>,
    ) -> Option<Result<Value, CommandError>> {
        if !(project.is_none() && self.tabs.active.is_none() && policy.is_some_and(|p| p.previews)) {
            return None;
        }
        // Nothing plays yet: stopping opens no output.
        if id == "preview.stop" && self.preview.is_none() {
            return Some(Ok(json!({ "stopped": true })));
        }
        match self.preview_session_mut() {
            Ok(preview) => Some(preview.execute(id, params)),
            Err(e) => Some(Err(e)),
        }
    }

    /// One project command run, with the command's policies — a critical one's backup before
    /// it, and its `Policy.after` after (a copy's clipboards shared with the other tabs, a
    /// save's bookkeeping). The core of [`Self::execute_in`], with no poll bracket of its own:
    /// [`Self::execute_in`] brackets it, and the program dispatch already runs inside one.
    fn dispatch_command(
        &mut self,
        project: Option<ProjectId>,
        id: &str,
        params: &Value,
        policy: Option<Policy>,
    ) -> Result<Value, CommandError> {
        let target = project.or(self.tabs.active);
        if let Some(target) = target
            && policy.is_some_and(|p| p.critical)
        {
            self.back_up_critical(target);
        }
        if policy.is_some_and(|p| p.after == crate::After::PresetSaved) {
            let author = self.browser.files.preset_author();
            self.session_mut(project)?.preset_author = author;
        }
        let result = self.session_mut(project)?.execute(id, params);
        let Ok(value) = &result else { return result };
        match policy.map_or(crate::After::Nothing, |p| p.after) {
            crate::After::Nothing => {}
            crate::After::Copies => self.share_clipboards(target),
            crate::After::Recent(recent) => crate::library::record_use(&mut self.browser.files, recent, params, value),
            crate::After::PresetSaved => crate::library::preset_written(self, value, params),
            crate::After::Saves => self.after_save(target, value),
        }
        result
    }

    /// After `project.save`: a project saved under a new name is shown by it and its backups need
    /// no offering, and the audio it plays is the person's own choice from then on.
    fn after_save(&mut self, target: Option<ProjectId>, saved: &Value) {
        if saved.get("copy") == Some(&Value::Bool(false))
            && let Some(target) = target
        {
            if let Some(open) = self.tabs.open.iter_mut().find(|o| o.id == target)
                && let Some(stem) = open.session.source().and_then(|s| s.file_stem())
            {
                open.name = stem.to_string_lossy().into_owned();
            }
            self.backups_after_save(target);
        }
        // The audio a saved project plays is the person's own choice: it opens with it again,
        // even from outside the project's folder.
        let saved_session = target.and_then(|t| self.tabs.open.iter().find(|o| o.id == t)).map(|o| &o.session);
        if let Some(session) = saved_session {
            let source = keep_saved_trust(&mut self.browser.files, session);
            let trusted = self.trusted_audio_for(source.as_deref());
            if let Some(session) = target.and_then(|t| self.get_mut(t)) {
                session.set_trusted(trusted);
            }
        }
    }

    fn activate(&mut self, id: ProjectId) -> Result<(), CommandError> {
        if self.tabs.active == Some(id) {
            return Ok(());
        }
        self.suspend_active()?;
        self.tabs.active = Some(id);
        // A surface program's subscriptions follow the active project: the first look after
        // the switch pushes each reading again, even one that reads the same as before.
        self.extensions.forget_subscription_values();
        self.sync_capture();
        Ok(())
    }

    /// Points the MIDI input's capture buffer at the active project, so `clip.capture` sees what
    /// was played there since its last capture, and at none while no project is open.
    fn sync_capture(&mut self) {
        let capture = self.active_capture();
        self.devices.midi.input.set_capture(capture);
    }

    /// The active project's capture buffer, or none while no project is open.
    fn active_capture(&self) -> Option<Arc<crate::capture::Capture>> {
        self.tabs.active.and_then(|id| self.get(id)).map(Session::capture_sink)
    }

    fn suspend_active(&mut self) -> Result<(), CommandError> {
        self.playback_history = None;
        // The pads held on mapped notes are let go in the project they were pressed in, so a
        // gate clip does not play on behind another tab.
        let mapped = self.devices.midi.input.hand_off_mapped();
        let sender = self.devices.midi.input.disconnect();
        if let Some(previous) = self.tabs.active.and_then(|a| self.get_mut(a)) {
            previous.run_mapped_notes(&mapped);
            // A preset is tried in the project that is heard, and not left behind in another tab.
            previous.drop_trial();
            if let Some(player) = previous.sync.player.as_mut()
                && let Some(sender) = sender
            {
                player.retain_live_input(sender);
            }
            if let Some(idle) = previous.suspend_output()? {
                self.devices.idle = Some(idle);
            }
        }
        Ok(())
    }
}

/// Every command, project commands first, as `command.list` shows them.
pub fn all_commands() -> Value {
    let projects = projects_commands().map(CommandSpec::describe);
    Value::Array(projects.chain(commands().iter().map(CommandSpec::describe)).collect())
}

/// The commands that run on [`Projects`] rather than on one project's session: the ones
/// [`Projects::execute_in`] runs, in the order [`all_commands`] and [`commands_markdown`] list them.
/// The [`Policy`] of command `id`, whichever registry holds it; `None` for an unknown id.
pub fn policy(id: &str) -> Option<Policy> {
    projects_commands()
        .find(|c| c.id == id)
        .map(|c| c.policy)
        .or_else(|| crate::commands().iter().find(|c| c.id == id).map(|c| c.policy))
}

/// The parameters of command `id`, whichever registry holds it; `None` for an unknown id.
pub fn params_of(id: &str) -> Option<&'static [Param]> {
    projects_commands()
        .find(|c| c.id == id)
        .map(|c| c.params)
        .or_else(|| crate::commands().iter().find(|c| c.id == id).map(|c| c.params))
}

fn projects_commands() -> impl Iterator<Item = &'static CommandSpec<Projects>> {
    PROJECT_COMMANDS
        .iter()
        .chain(plugin_commands())
        .chain(crate::library_commands())
        .chain(crate::collections::COMMANDS)
        .chain(crate::preset_export::COMMANDS)
        .chain(crate::sound_map_commands())
        .chain(crate::audio_commands())
        .chain(crate::backup::backup_commands())
        .chain(crate::midi_commands())
        .chain(crate::extensions::extensions_commands())
}

/// `docs/commands.md`: every command in the order of [`all_commands`], as `suhina-cli commands
/// --markdown` prints it.
pub fn commands_markdown() -> String {
    let mut out = String::from(
        "# Commands\n\n\
         Every command Suhina has, generated from the command registry in `crates/session` by\n\
         `suhina-cli commands --markdown`; do not edit by hand. A workflow regenerates it on `main`\n\
         after every merge, so pull requests leave it alone. The CLI, the MCP server and the UI run\n\
         these same commands ([ADR 0002](decisions/0002-commands.md), [`mcp.md`](mcp.md)).\n\n\
         | Command | Runs on, does | What it does | Parameters |\n\
         |---|---|---|---|\n",
    );
    let rows =
        projects_commands().map(CommandSpec::markdown_row).chain(commands().iter().map(CommandSpec::markdown_row));
    for row in rows {
        out.push_str(&row);
        out.push('\n');
    }
    out
}

fn no_project() -> CommandError {
    CommandError::new("no project is open".into())
}

fn unknown_project(id: ProjectId) -> CommandError {
    CommandError::new(format!("no open project has id {}; project.list shows them", id.0))
}

pub(crate) fn project_param(params: &Value) -> Result<ProjectId, CommandError> {
    params
        .get("project")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .map(ProjectId)
        .ok_or_else(|| "project must be a project id from project.list".into())
}

fn list(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    Ok(json!({
        "active": projects.tabs.active.map(|a| a.0),
        "projects": projects.tabs.open.iter().map(|o| json!({
            "project": o.id.0,
            "name": o.name,
            "source": o.session.source().map(|s| s.display().to_string()),
            "active": projects.tabs.active == Some(o.id),
            "playing": o.session.player().is_some(),
            "can_undo": o.session.can_undo(),
        })).collect::<Vec<_>>(),
    }))
}

fn switch(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let id = project_param(params)?;
    projects.switch(id)?;
    Ok(json!({ "active": id.0 }))
}

fn next(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    Ok(json!({ "active": projects.cycle(1)?.0 }))
}

fn previous(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    Ok(json!({ "active": projects.cycle(-1)?.0 }))
}

/// A physical surface's Launcher window belongs to the device, not one tab: clear it in every
/// open project, so an unplug while another tab is active leaves no outline behind.
fn clear_surface_window(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let args = crate::commands::Args::new(params);
    let id = args.text("id")?;
    let mut cleared = false;
    for open in &mut projects.tabs.open {
        cleared |= open.session.clear_control_surface_window(id);
    }
    Ok(json!({ "id": id, "cleared": cleared }))
}

fn close(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let id = project_param(params)?;
    let_go(projects.close(id)?);
    Ok(json!({ "closed": id.0, "active": projects.tabs.active.map(|a| a.0) }))
}

/// Lets a closed project's `session` go on a thread of its own: its plug-ins are unloaded there,
/// one host after another, so one that takes its time does not hold up the caller (the window).
/// An ARA plug-in finishing an analysis held its host 16 s, and with it the window, when a
/// project was closed or the app quit without saving. Returns the thread, or `None` when none
/// could be started and the session was let go here.
pub fn let_go(session: Session) -> Option<std::thread::JoinHandle<()>> {
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .name("closing project".into())
        .spawn(move || {
            drop(session);
            suhina_plugins::trace!("closed project let go in {:?}", started.elapsed());
        })
        .ok()
}

/// Merges a program's gesture into its command's parameters, for the commands that take one:
/// a stream of calls with one gesture is one undo step, ended by `history.endGesture` like
/// any caller's. A command without the parameter runs without it.
fn with_gesture(id: &str, mut params: Value, gesture: Option<&str>) -> Value {
    let Some(gesture) = gesture else { return params };
    if !takes_gesture(id) {
        return params;
    }
    if params.is_null() {
        params = json!({});
    }
    params["gesture"] = json!(gesture);
    params
}

/// Whether the command takes the `gesture` parameter: the calls of one drag that replace each
/// other, by the command's own design — the ones whose stream may coalesce, and whose
/// `with_gesture` merge means anything.
fn takes_gesture(id: &str) -> bool {
    let takes = |params: &[crate::commands::Param]| params.iter().any(|p| p.name == "gesture");
    crate::commands::commands().iter().any(|c| c.id == id && takes(c.params))
        || projects_commands().any(|c| c.id == id && takes(c.params))
}

/// Whether a parameter carries a value the stream's calls set — a level, a pan, a shape's
/// depth, what a drag moves — as against the references that name what the calls act on. The
/// stream's key is what a call acts on; what it sets is the newest value's say.
fn is_value(ty: &crate::commands::ParamType) -> bool {
    use crate::commands::ParamType;
    matches!(
        ty,
        ParamType::Number | ParamType::Integer | ParamType::Bool | ParamType::Decibels | ParamType::AutomationValue
    )
}

/// A stream's key: the parameters but the gesture and the values the calls set — what the
/// calls act on. Two calls of one gesture on the same target stand for each other; a drag on
/// another track, another clip, is another stream.
fn stream_target(id: &str, params: &Value) -> Value {
    let mut copy = params.clone();
    let value_names: Vec<&str> = {
        let spec = crate::commands::commands()
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.params)
            .or_else(|| projects_commands().find(|c| c.id == id).map(|c| c.params));
        match spec {
            Some(spec) => spec.iter().filter(|p| is_value(&p.ty)).map(|p| p.name).collect(),
            None => Vec::new(),
        }
    };
    if let Some(object) = copy.as_object_mut() {
        object.remove("gesture");
        for name in value_names {
            object.remove(name);
        }
    }
    copy
}

/// Whether two calls give the same parameter names, whatever their values: a call that leaves
/// an optional value out does not stand for one that sets it, so a loop's `enabled` is not
/// dropped when a later call only moves its ends.
fn same_parameters(a: &Value, b: &Value) -> bool {
    let names = |value: &Value| -> Vec<String> {
        let mut names: Vec<String> = value
            .as_object()
            .map(|object| object.keys().filter(|name| *name != "gesture").cloned().collect())
            .unwrap_or_default();
        names.sort();
        names
    };
    names(a) == names(b)
}

/// Whether two calls act on the same target: the parameters but the gesture and the values
/// the calls set, so one drag's values stand for each other and a drag on another track does
/// not.
fn same_target(id: &str, a: &Value, b: &Value) -> bool {
    stream_target(id, a) == stream_target(id, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opening a project forgets every subscription's last value, so a reading equal to the
    /// previous project's still reaches the surface programs.
    #[test]
    fn opening_a_project_forgets_subscription_values() {
        let mut projects = Projects::default();
        projects.add(Session::new(suhina_model::Project::default()), None).unwrap();
        projects.extensions.remember_subscription_value("apc40-mkii", 1, json!({ "same": true }));
        assert!(projects.extensions.subscription_value_is_remembered("apc40-mkii", 1));
        projects.add(Session::new(suhina_model::Project::default()), None).unwrap();
        assert!(!projects.extensions.subscription_value_is_remembered("apc40-mkii", 1));
    }

    /// A call that leaves an optional value out is another stream from one that sets it: a
    /// loop's later end move keeps the earlier call's `enabled` rather than coalescing it away.
    #[test]
    fn a_partial_call_does_not_stand_for_one_that_sets_every_value() {
        let full = json!({ "start": 0, "end": 8, "enabled": true });
        let moved = json!({ "start": 1, "end": 8 });
        assert!(!same_parameters(&full, &moved));
        assert!(same_parameters(&full, &json!({ "start": 1, "end": 8, "enabled": false })));
        assert!(same_target("transport.setLoop", &full, &moved), "the calls still act on the loop");
    }

    /// A window whose surface program is no longer running is dropped; nothing draws an
    /// outline for a removed or stopped controller.
    #[test]
    fn a_stopped_surface_loses_its_window() {
        let mut session = Session::new(suhina_model::Project::default());
        session
            .set_control_surface_window(crate::ControlSurfaceWindow {
                id: "apc40-mkii".into(),
                name: "APC40 MkII".into(),
                track: 0,
                scene: 0,
                tracks: 8,
                scenes: 5,
            })
            .unwrap();
        let mut projects = Projects::default();
        projects.add(session, None).unwrap();
        assert_eq!(projects.control_surface_windows().len(), 1);
        projects.poll_plugins();
        assert!(projects.control_surface_windows().is_empty(), "no running surface keeps it");
    }
}
