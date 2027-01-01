// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A Suhina session: an open project, where it came from, and its undo history. Every change
//! goes through a command (see `docs/decisions/0002-commands.md`), so the CLI, the MCP server and
//! later the UI all drive the project the same way.
//!
//! In detail: An open project with its undo history (`Session`) and its decoded audio (ADR 0011),
//! the open projects with one active, like tabs (`Projects`, ADR 0007), the command registry (ADR
//! 0002), the `Player` that connects a session to a running engine, the audio output chosen and the
//! `audio.*` commands (`audio`: the `AudioSystem` the output layer implements, reopening the active
//! project's output with the transport where it was), the MIDI inputs and the `midi.*` commands
//! (`midi`: the `MidiSystem` the MIDI layer implements, the ports turned off, and the `LiveInput`
//! that hands their notes to the engine that plays; ADR 0017), the armed tracks (`track.setArm`,
//! kept beside the project), the project's running plug-ins (`rack`: each plug-in device found in
//! the catalog, started with its saved state off the audio thread, handed to the engine, watched
//! and restarted; `start_offline` for renders; the states it reads compared with the ones last
//! saved, `plugin_edits`, so a change in a plug-in's editor is an unsaved change), adding tracks
//! and placing files (`files`: `track.add`, `clip.addFiles`), splitting and consolidating clips
//! (`editing`: `clip.split`, `clip.consolidate`, which renders audio with the engine's
//! `render_track` and writes it as a WAV file with hound), previews (`preview.*`) and the browser's
//! commands (`library.*`, on the `Library` `Projects` holds) and the sample map's (`soundmap.*`, on
//! its `SoundMap`), missing files (`relink`: `project.missingFiles`, `project.relinkFiles`), the
//! device commands (`devices`), sends and return tracks (`sends`: `track.setSend`,
//! `track.setSendMode`, `return.*`) the blank project (`blank`) and backups (`backup`: when each
//! project is copied, the backup thread that writes the copies and cleans up, the journal the offer
//! after a crash reads, `project.autosave`; spec (`docs/spec/backups.md`)).

mod ara;
mod ara_render;
pub mod audio;
mod audio_timing;
mod automation;
mod automation_fit;
mod automation_range;
pub mod backup;
mod blank;
mod capture;
mod clip_ara;
pub use ara_render::{AraCache, AraCapture, AraRender, AraRenderJob};
mod clip_audio;
mod clip_color;
mod clip_edges;
mod clip_edits;
mod clip_shape;
mod clipboards;
mod collections;
pub mod colors;
mod commands;
mod demo;
mod device_files;
mod device_groups;
mod devices;
mod editing;
pub mod excerpt;
mod execute;
mod export;
pub mod extensions;
mod files;
mod follow;
mod freeze;
mod freeze_cache;
mod freeze_lock;
mod freeze_render;
mod group_presets;
mod history;
mod instrument_analysis;
mod instrument_folder;
mod instrument_presets;
pub(crate) mod instrument_profile;
mod lane_layout;
mod launch;
mod library;
mod live_input;
mod macros;
mod mapping;
mod meters;
mod metronome_sounds;
mod midi;
mod modulation;
mod mpe_config;
mod named;
mod note_expression;
mod note_tools;
mod notes;
mod player;
mod player_sync;
mod plugin_edits;
mod plugins;
mod preset_folders;
mod preview;
mod project_audio;
mod projects;
mod rack;
mod range;
mod record_writer;
mod recording;
mod relink;
pub use instrument_presets::{InstrumentPresetReference, instrument_preset_references};
mod reverse;
pub use reverse::{REVERSED_FOLDER, is_reversed};
mod preset_export;
mod preset_trial;
mod presets;
mod sample_audition;
mod scales;
mod selection;
mod sends;
pub mod shipped_scripts;
mod soundmap;
mod swing;
mod take_carry;
mod tempo;
mod track_copy;
mod track_kind;
mod track_midi_out;
mod zipped;

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use suhina_engine::Quantization;
use suhina_model::{Project, TrackId};

pub use ara::ClipNotes;
pub use audio::{AudioSystem, InputChoice, LiveOutput, OutputChoice, OutputInfo, audio_commands};
pub use automation_range::{SHAPES as AUTOMATION_SHAPES, shape_points as automation_shape};
pub use blank::{blank_project, blank_project_with};
pub use clip_audio::{clip_tempo_candidates, transient_seconds};
pub use collections::{Collection, CollectionPreset, ListedCollection, MAX_COLLECTION_PRESETS, imported_presets};
pub use commands::{
    After, Agents, CommandKind, CommandSpec, Effect, Param, ParamType, PathKind, Policy, Recent, Run, Target, commands,
    parse_quantization,
};
pub use demo::{demo_project, grouped_project};
pub use devices::{VALUE_EDITS, faust_instrument, reads_a_key};
pub use export::{
    EXPORT_CANCELLED, ExportData, ExportGather, ExportProgress, ExportProgressSnapshot, ExportStage, export_from,
    export_from_with_progress,
};
pub use files::stage_and_rename;
pub use files::{MAX_FILES, file_tempo};
pub use freeze::FreezeState;
pub use freeze_render::FrozenFiles;
pub use group_presets::{group_preset_audio_files, group_preset_sample_files};
pub use instrument_analysis::{AnalysisKind, AnalysisPhase, AnalysisView, ContinuationSummary};
pub use instrument_folder::{FileOutcome as FolderFileOutcome, FolderFile, FolderReport, folder_audio_files};
pub use library::{
    Category, Found, PreparedSearch, UserPreset, file_info, library_commands, prepare_search, search_items,
    user_preset, user_presets,
};
pub use mapping::{MAX_MAPPINGS, mapped_command, target_exists};
pub use metronome_sounds::{MetronomeState, library_folder as metronome_folder};
pub use midi::{
    LiveInput, MappedNote, MappedWaker, MidiOut, MidiSystem, ObservedMidi, PAD_CONTROLLER_NOTES, PadBankKeys, RawSink,
    midi_commands,
};
pub use mpe_config::{MpeConfig, MpeMode};
pub use note_expression::{Lfo, Wave as LfoWave};
pub use notes::{MAX_NOTES_PER_CLIP, MAX_NOTES_PER_COMMAND, midi_velocity};
pub use player::{OutputHandle, Player};
pub use plugins::{device_plugin, plugin_commands};
pub use preset_export::ExportFault;
pub use preset_folders::{SHIPPED_FOLDER, USER_FOLDER, move_old_presets, preset_file_details, unpack_stock_presets};
pub use preset_trial::TriedPreset;
pub use presets::{HeldPreset, PresetSource};
pub use projects::{DeviceInputs, MAX_DEVICE_INPUTS};
pub use projects::{
    MAX_OPEN_PROJECTS, OpenOptions, ProjectId, Projects, all_commands, commands_markdown, keep_saved_trust,
    library_preset_commands, params_of, policy, project_commands,
};
pub use rack::{
    BlockCounts, Hosted, LoadedPlugin, OfflineDevice, OfflinePlugins, ParamTexts, PluginEnv, PluginProgress,
    PluginReport, PluginStatus, ProcessGroup, Rack, START_TIMEOUT, is_instrument, plugin_group, start_offline,
    start_offline_device,
};
pub use recording::{COUNT_IN_BARS, LiveTake, RECORDED_FOLDER};
pub use relink::COLLECTED;
pub use relink::{MAX_RELINK, search as find_candidates};
pub use sample_audition::SampleReplacement;
pub use soundmap::{scope_files, sound_map_commands};
pub use suhina_instrument_analysis::Outcome as SampleAnalysisOutcome;
pub use suhina_instrument_analysis::modal::Engine as ModalFitEngine;
pub use suhina_instrument_analysis::modal::Outcome as ModalFitOutcome;
pub use suhina_instrument_analysis::{KeyCandidate as SampleKey, KeyMode as SampleKeyMode};
pub use suhina_plugins::Placement;
pub use suhina_project_file::{EXTENSION as PROJECT_EXTENSION, is_project_file};
pub use track_kind::takes_any_kind;
pub use zipped::{ZippedProject, default_extract_folder, extract_zipped_project, zipped_project};

/// What makes the devices a project names: the device registry, handed to every renderer the
/// session, the app, the CLI and the MCP server build (#1147). The engine knows no device itself.
pub fn devices() -> suhina_engine::Devices {
    suhina_device_registry::factory()
}

/// The exact file `project.save` writes for `path` (absent means the project's own `.suhina`
/// file) and an optional explicit `format`, and the format it writes. The command and the MCP
/// confinement share this, so the file confinement checks is the file the writer replaces.
pub fn save_destination(
    source: Option<&Path>,
    path: Option<&str>,
    format: Option<&str>,
) -> Result<(PathBuf, &'static str), String> {
    let explicit = match format {
        None => None,
        Some(format) if !format.trim().is_empty() => match format.trim().to_ascii_lowercase().as_str() {
            "suhina" => Some("suhina"),
            "dawproject" => Some("dawproject"),
            _ => return Err("format must be suhina or dawproject".into()),
        },
        Some(_) => return Err("format must be suhina or dawproject".into()),
    };
    let given = path.filter(|path| !path.trim().is_empty());
    let defaulted = given.is_none();
    let mut path = match given {
        Some(path) => PathBuf::from(path.trim()),
        None => match source {
            Some(source) if is_project_file(source) => source.to_path_buf(),
            _ => return Err("the project has no .suhina file yet; give a path to save it to".into()),
        },
    };
    let extension = path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase);
    let format = match explicit {
        Some("suhina") if extension.as_deref() == Some("dawproject") => {
            return Err("a .dawproject path needs format dawproject".into());
        }
        Some(format) => format,
        // A .dawproject suffix picks the format; every other suffix, including one that only
        // looks like a format, keeps the Suhina default (`Song.v2` becomes `Song.v2.suhina`).
        None if extension.as_deref() == Some("dawproject") => "dawproject",
        None => "suhina",
    };
    if format == "dawproject" && extension.as_deref() != Some("dawproject") {
        if defaulted && is_project_file(&path) {
            // The project's own `Song.suhina` becomes `Song.dawproject`, not
            // `Song.suhina.dawproject`.
            path.set_extension("dawproject");
        } else {
            let mut name = path.file_name().map(|name| name.to_os_string()).unwrap_or_default();
            if name.is_empty() {
                return Err("give the file a name".into());
            }
            name.push(".dawproject");
            path.set_file_name(name);
        }
    } else if format == "suhina" && !is_project_file(&path) {
        let mut name = path.file_name().map(|name| name.to_os_string()).unwrap_or_default();
        if name.is_empty() {
            return Err("give the project a file name".into());
        }
        name.push(".");
        name.push(PROJECT_EXTENSION);
        path.set_file_name(name);
    }
    Ok((path, format))
}

/// Where projects are saved and templates kept until the settings say otherwise: `Suhina`
/// in the user's documents folder, or the folder made under the program's old name while only
/// that one exists (projects there stay where recent lists and links expect them).
pub fn documents_base() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    let documents = home.map(|h| h.join("Documents")).unwrap_or_default();
    let (new, old) = (documents.join("Suhina"), documents.join(OLD_LIBRARY_ROOT));
    if !new.exists() && old.is_dir() { old } else { new }
}

/// The library's root made under the program's old name, while only that one exists.
const OLD_LIBRARY_ROOT: &str = "Loopwerk"; // rename_suhina: keep

/// Undo steps kept per session; the oldest are dropped first.
const MAX_UNDO: usize = 256;

/// Why a command did not run. The session is unchanged when this is returned. Its text is read
/// with [`CommandError::message`] or taken with `String::from` (#764 › 12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandError {
    message: String,
    group_processing: Vec<TrackId>,
    frozen: Option<TrackId>,
}

impl CommandError {
    fn new(message: String) -> Self {
        Self { message, group_processing: Vec::new(), frozen: None }
    }

    /// Groups whose processing this failed edit would remove. The project is unchanged;
    /// a desktop can ask the person, then retry with these ids in `removeGroupProcessing`.
    /// A client must make its own decision, independent of the desktop's preference.
    pub fn group_processing(&self) -> &[TrackId] {
        &self.group_processing
    }

    fn removing_group_processing(groups: Vec<TrackId>) -> Self {
        let ids: Vec<u32> = groups.iter().map(|id| id.0).collect();
        Self {
            message: format!(
                "removing these groups would remove their processing or routing: {ids:?}; confirm with removeGroupProcessing: {ids:?}, or cancel"
            ),
            group_processing: groups,
            frozen: None,
        }
    }

    /// The frozen track that kept the command from running (`docs/spec/track-freeze.md` › The
    /// lock): a desktop can ask the person, unfreeze it and run the command again.
    pub fn frozen_track(&self) -> Option<TrackId> {
        self.frozen
    }

    fn frozen(track: &suhina_model::Track, action: &str) -> Self {
        Self {
            frozen: Some(track.id),
            ..Self::new(format!("track {:?} is frozen: unfreeze it to {action}", track.name))
        }
    }

    /// What went wrong, as a person reads it.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl From<CommandError> for String {
    fn from(error: CommandError) -> Self {
        error.message
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CommandError {}

/// Why the playing engine did not follow an edit ([`Session::follow_player`]).
struct PlayerLag {
    error: CommandError,
    /// The engine was busy; a later try can get through.
    transient: bool,
}

impl From<String> for CommandError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<&str> for CommandError {
    fn from(message: &str) -> Self {
        Self::new(message.to_string())
    }
}

impl From<suhina_media::MediaError> for CommandError {
    fn from(e: suhina_media::MediaError) -> Self {
        Self::new(e.0)
    }
}

impl From<suhina_engine::ControlError> for CommandError {
    fn from(e: suhina_engine::ControlError) -> Self {
        Self::new(e.to_string())
    }
}

impl From<suhina_model::IdsExhausted> for CommandError {
    fn from(e: suhina_model::IdsExhausted) -> Self {
        Self::new(e.to_string())
    }
}

/// The part of the Launcher a control surface shows: its first track and scene and the size of
/// its window, in tracks and scenes. A surface program reports it (`surface.setWindow`), and the
/// window draws its outline over the slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlSurfaceWindow {
    pub id: String,
    pub name: String,
    pub track: usize,
    pub scene: usize,
    pub tracks: usize,
    pub scenes: usize,
}

/// The window's detail area, for a controller's Detail View and Clip/Device View LEDs: whether it
/// is open and whether it shows the track's devices rather than the clip. Window state, not saved
/// and not an undo step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewState {
    pub detail_open: bool,
    pub detail_devices: bool,
}

/// An edit that is only a device parameter's new value, which a playing engine can take
/// without a new graph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamEdit {
    pub track: suhina_model::TrackId,
    /// The device's index among the track channel's devices.
    pub device: usize,
    /// The parameter's index in the device's info.
    pub param: usize,
    pub value: f64,
    /// The plug-in device's key for a message to [`suhina_engine::MIXER_PLUGIN`], whose `param`
    /// is the plug-in's own parameter id; 0 for any other.
    pub key: u64,
}

/// A range/polarity change for one LFO mapping, for the playing engine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MappingEdit {
    pub(crate) track: suhina_model::TrackId,
    pub(crate) source: suhina_model::DeviceId,
    pub(crate) slot: u8,
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) bipolar: bool,
}

/// A DAWproject copy prepared on the session's thread, ready to be packaged on a worker
/// ([`Session::prepare_dawproject`]).
pub struct PreparedDawproject {
    path: PathBuf,
    project: Project,
}

impl PreparedDawproject {
    /// The file [`PreparedDawproject::write`] writes.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes the package, away from the session thread. Returns what the format could not keep.
    pub fn write(self) -> Result<Vec<String>, String> {
        suhina_dawproject::write_file(&self.path, &self.project, None)
            .map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

pub struct Session {
    analysis: instrument_analysis::Jobs,
    project: Project,
    /// This open project's identity, counted from the process's first session: a reading that
    /// must be told apart from another tab's (`project.info`), never saved.
    identity: u64,
    source: Option<PathBuf>,
    /// Media extracted from an imported DAWproject package, which this session vouches for
    /// reading (`docs/spec/missing-files.md` › Project file boundaries).
    imported_media: Vec<PathBuf>,
    history: history::History,
    /// Files an editing command wrote outside the project, waiting to join its undo step once
    /// the command has passed validation and commit.
    pending_disk_changes: Vec<history::DiskChange>,
    clipboards: clipboards::Clipboards,
    /// How long the fades of a part comped from a take are, in milliseconds (Settings ›
    /// Arrangement › Take lanes, #1078): the crossfade where it meets a part of another take.
    take_crossfade_ms: f64,
    /// Every new track gets [`colors::MIDI`] rather than the default for its kind
    /// ([`Session::set_one_new_track_color`]).
    one_new_track_color: bool,
    /// A new clip takes its track's color rather than the MIDI or audio default.
    new_clips_take_track_color: bool,
    /// The audio engine and its output. Declared before the plug-ins, so a closed project's
    /// output goes quiet at once when the session is let go: the fields drop in this order, and
    /// with the plug-ins first each went silent in turn while the output played on.
    pub(crate) sync: player_sync::PlayerSync,
    /// The project's plug-ins, running while it plays (ADR 0006).
    pub(crate) plugins: rack::Rack,
    pending_ara_render: Option<AraRender>,
    audio: project_audio::ProjectAudio,
    device_files: device_files::DeviceFiles,
    /// The frozen tracks' renders (`freeze.rs`).
    freezes: freeze::Freezes,
    /// Plug-in parameters the user moved in a plug-in's own editor since the window last asked
    /// (track, device on the track's chain, parameter id), for its lanes to show them (#1205).
    pub(crate) touched: Vec<(suhina_model::TrackId, usize, u32)>,
    /// Plug-in editor reports held back while the modulation feedback table was mid-write, for
    /// [`crate::devices::keep_plugin_params_in_step`] to classify on a later frame.
    pub(crate) deferred_plugin_edits: Vec<(u64, u32, f64)>,
    /// Recent modulation effective values sent to hosted plug-in parameters, kept briefly after
    /// a mapping is unmapped so delayed host echoes are not mistaken for manual edits.
    pub(crate) modulation_sent: Vec<crate::devices::SentModulation>,
    /// The plug-in parameters a macro maps whose editor moves were sent back, while the plug-in
    /// keeps reporting them: the value each reported and the macro's (`devices::macro_restores`).
    pub(crate) macro_restored: Vec<(u64, u32, f64, f64)>,
    /// When the project was last backed up and where (`backup.rs`).
    pub(crate) backup: backup::SessionBackups,
    pub(crate) live: live_input::LiveInput,
    /// The pads held on mapped MIDI notes, each with the target its press ran, so its release
    /// lets go of that target (`mapping.rs`). Not saved, not an undo step.
    pub(crate) mapped_held: Vec<mapping::HeldPad>,
    /// Temporary sample replacement on a drum kit pad (#1900); not saved, not an undo step.
    pub(crate) sample_audition: Option<sample_audition::SampleAudition>,
    /// The preset being tried on a track (docs/spec/presets.md › Trying a preset).
    pub(crate) preset_trial: Option<preset_trial::PresetTrial>,
    /// Counts the changes of `preset_trial`, for what a view keeps of it.
    pub(crate) preset_trials: u64,
    /// The first object id no tried preset has used. What is added to the project during a trial
    /// gets ids from here, and the project's own counter is not moved by trying alone.
    pub(crate) trial_ids: u32,
    /// The take lane heard in place of its track's clips (`take.solo`, #989): its track and its
    /// index in `arrangement.takes`. Not saved, not an undo step.
    pub(crate) take_solo: Option<(suhina_model::TrackId, usize)>,
    /// The selection (`docs/spec/selection.md`, #1679): the selected track and the selected
    /// device of its chain — what controllers, mappings and agents point at. Not saved, not an
    /// undo step.
    pub(crate) selection: selection::Selection,
    /// Whether the window shows the Arrangement: a surface's sequencer Play/Stop then follows
    /// the transport, not the selected Launcher clip. Not saved, not an undo step.
    pub(crate) arrangement_shown: bool,
    /// The Arrangement's zoom as the window shows it: points per beat, and the selected track's
    /// lane height in points (0 until the first frame). Not saved, not an undo step.
    pub(crate) arrangement_zoom: (f32, f32),
    /// The notes the MIDI inputs played since the last `clip.capture`, shared with the MIDI
    /// layer's live input (not saved, not an undo step).
    pub(crate) capture: Arc<capture::Capture>,
    /// Window actions a command asked for (`view.detail`, `view.devices`, `view.clip`), for the
    /// window to run at its next frame: a surface program's buttons reach the detail area this
    /// way. Not saved, not an undo step.
    pub(crate) view_actions: Vec<(String, serde_json::Value)>,
    /// What the window's detail area shows (`view.state`), for a controller's Detail View and
    /// Clip/Device View LEDs. The window publishes it each frame; not saved, not an undo step.
    pub(crate) view_state: ViewState,
    /// The Launcher windows control surfaces show (`surface.setWindow`), for the window to draw
    /// their outlines. Not saved, not an undo step.
    pub(crate) control_surfaces: Vec<ControlSurfaceWindow>,
    /// The audio input a new audio track takes, and an armed one that hears none: the
    /// default track input of Settings › Audio while an input device is chosen, else none
    /// ([`Session::set_default_input`], ADR 0017).
    default_input: suhina_model::InputChannels,
    /// The tracks of a new project still unchanged that took the default track input when it
    /// was made or since: they follow the default while the project stays unchanged
    /// ([`Session::set_default_input`]).
    defaulted: Vec<suhina_model::TrackId>,
    /// The library's root (`Documents/Suhina`, [ADR 0036]), where `device.savePreset` writes.
    library_base: Option<PathBuf>,
    /// The author a preset saved under a new name gets when the save gives none: the one the
    /// person last gave a preset (`Projects` hands it over before each save).
    pub(crate) preset_author: String,
    /// The file the last save of a preset replaced, as it was, for the presets' history.
    pub(crate) replaced_preset: Option<(PathBuf, Vec<u8>)>,
}

/// Whether `track` records audio from an input: an audio track on a regular mixer strip (a return
/// or a group records nothing), as the default track input is given to (ADR 0017).
pub(crate) fn records_audio(track: &suhina_model::Track, channels: &[suhina_model::Channel]) -> bool {
    let role = track.channel.and_then(|id| channels.iter().find(|c| c.id == id)).map(|c| c.role);
    track.content.audio && !track.content.notes && matches!(role, None | Some(suhina_model::ChannelRole::Regular))
}

/// Where a session reads the files its project names ([`Session::file_access`]): the folder
/// their relative paths start from, and what it trusts outside it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileAccess {
    folder: Option<PathBuf>,
    trusted: suhina_media::Trusted,
}

/// Files kept decoded ahead of the commands that use them.
const MAX_DECODED: usize = 16;
/// Most control surfaces whose Launcher windows one project keeps.
const MAX_CONTROL_SURFACES: usize = 16;
/// A device panel's note for a file the project names outside where its audio may be read from.
const DEVICE_FILE_OUTSIDE: &str =
    "the file is outside the project's folder and what Suhina trusts: choose it again to load it";

/// The next open project's identity: starting at 1 so a missing reading is never mistaken for
/// a real one.
static NEXT_IDENTITY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Session {
    /// A session on `project`. Its lanes, clips and scenes without an id get one, so commands can
    /// name them (ADR 0025).
    pub fn new(mut project: Project) -> Self {
        // A project that has used every id there is still opens; only adding objects then fails.
        let _ = project.assign_ids();
        // A track saved without a color of its own (before tracks stored one) is given the
        // color it shows, once. Not an edit: nothing to undo.
        project.fill_track_colors();
        // A file saved before tracks and their Launcher columns shared an order opens with the
        // columns in track order, as the view and surface programs show them.
        project.order_launcher_columns();
        Self {
            analysis: instrument_analysis::Jobs::default(),
            project,
            identity: NEXT_IDENTITY.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            source: None,
            imported_media: Vec::new(),
            history: history::History::default(),
            pending_disk_changes: Vec::new(),
            clipboards: clipboards::Clipboards::default(),
            take_crossfade_ms: Project::COMP_CROSSFADE_MS,
            one_new_track_color: false,
            new_clips_take_track_color: true,
            plugins: rack::Rack::default(),
            pending_ara_render: None,
            audio: project_audio::ProjectAudio::default(),
            device_files: device_files::DeviceFiles::default(),
            freezes: freeze::Freezes::default(),
            sync: player_sync::PlayerSync::default(),
            touched: Vec::new(),
            deferred_plugin_edits: Vec::new(),
            modulation_sent: Vec::new(),
            macro_restored: Vec::new(),
            backup: backup::SessionBackups::default(),
            live: live_input::LiveInput::default(),
            mapped_held: Vec::new(),
            sample_audition: None,
            preset_trial: None,
            preset_trials: 0,
            trial_ids: 0,
            replaced_preset: None,
            take_solo: None,
            selection: selection::Selection::default(),
            arrangement_shown: false,
            arrangement_zoom: (0.0, 0.0),
            capture: Arc::new(capture::Capture::default()),
            view_actions: Vec::new(),
            view_state: ViewState::default(),
            control_surfaces: Vec::new(),
            default_input: suhina_model::InputChannels::None,
            defaulted: Vec::new(),
            library_base: None,
            preset_author: String::new(),
        }
    }

    /// The library's root (`Documents/Suhina`, [ADR 0036]): where the user's own presets are
    /// kept and the library's folders sit under (`Sounds/NAM` …). The app sets the library's
    /// base below, since defaults are built beside it; a session without one cannot save into
    /// the library. The library-relative device file states load against it from here on:
    /// what opening tried without the base is tried again.
    pub fn set_library_base(&mut self, base: PathBuf) {
        // The same base again: the loads that ran with it stand (a reassignment clears the
        // relative assets, so a project opened before the base was set keeps them from the
        // base it was set with once).
        if self.library_base.as_ref().is_some_and(|current| *current == base) {
            return;
        }
        self.library_base = Some(base);
        self.find_metronome_sounds();
        // A load that missed the base left its marks keyed by the relative text; those entries
        // are built again with the base set (a shipped key and an absolute path stand either
        // way, so they keep what they have).
        self.device_files.modified.clear();
        let keyed = |path: &str| std::path::Path::new(path).is_absolute() || path.starts_with("builtin:");
        self.device_files.notes.retain(|path, _| keyed(path));
        self.device_files.assets.entries.retain(|path, _| keyed(path.as_ref()));
        crate::devices::sync_parameter_maps(self);
    }

    /// The library's root, when it was set ([`Session::set_library_base`]).
    pub fn library_base(&self) -> Option<&Path> {
        self.library_base.as_deref()
    }

    /// Stages a library-file change for an editing command; [`Session::execute`] writes it only
    /// after the project edit passes validation, and attaches it to the undo step.
    pub(crate) fn stage_disk_change(&mut self, change: history::DiskChange) {
        self.pending_disk_changes.push(change);
    }

    /// Takes the window actions a command asked for, for the window to run this frame.
    pub fn take_view_actions(&mut self) -> Vec<(String, serde_json::Value)> {
        std::mem::take(&mut self.view_actions)
    }

    /// What the window's detail area shows, for a controller's view LEDs.
    pub fn view_state(&self) -> ViewState {
        self.view_state
    }

    /// Publishes the window's detail area for a controller's view LEDs. Not an edit.
    pub fn set_view_state(&mut self, state: ViewState) {
        self.view_state = state;
    }

    /// Sets or moves the Launcher window a control surface shows, by its id. At most
    /// [`MAX_CONTROL_SURFACES`] windows are kept; one past that is refused rather than silently
    /// left without an outline.
    pub fn set_control_surface_window(&mut self, window: ControlSurfaceWindow) -> Result<(), CommandError> {
        if let Some(known) = self.control_surfaces.iter_mut().find(|known| known.id == window.id) {
            *known = window;
        } else if self.control_surfaces.len() >= MAX_CONTROL_SURFACES {
            return Err(format!("at most {MAX_CONTROL_SURFACES} control surfaces can report a window").into());
        } else {
            self.control_surfaces.push(window);
        }
        Ok(())
    }

    /// The Launcher windows control surfaces show.
    pub fn control_surface_windows(&self) -> &[ControlSurfaceWindow] {
        &self.control_surfaces
    }

    /// Removes the Launcher window a control surface reported, by its id, when its device
    /// leaves or it no longer shows that part. Returns whether a window was there.
    pub fn clear_control_surface_window(&mut self, id: &str) -> bool {
        let before = self.control_surfaces.len();
        self.control_surfaces.retain(|window| window.id != id);
        before != self.control_surfaces.len()
    }

    /// Drops the windows of surfaces whose programs are no longer running, so an outline
    /// disappears with its controller and while a stopped script has not reported again.
    pub fn retain_control_surface_windows(&mut self, running: &[String]) {
        self.control_surfaces.retain(|window| running.iter().any(|id| id == &window.id));
    }

    /// Sets the audio input new audio tracks take from now on ([`Projects`] keeps it in line
    /// with Settings › Audio). Tracks that are there already keep theirs, except in a new project
    /// nothing has changed yet (blank or from a template, never saved, no edit made): there its
    /// audio tracks that hear nothing take the default too, and keep following it while the
    /// project stays unchanged, so a new project is ready to record on the sound card chosen
    /// (#1191). Giving it is not an edit: no undo step, nothing to save.
    pub fn set_default_input(&mut self, input: suhina_model::InputChannels) {
        self.default_input = input;
        let unchanged = self.source.is_none() && !self.has_unsaved_changes() && !self.can_undo();
        if !unchanged {
            self.defaulted.clear();
            return;
        }
        let given = self.default_input().unwrap_or_default();
        let (tracks, channels) = (&mut self.project.tracks, &self.project.channels);
        let mut changed = false;
        for track in tracks.iter_mut().filter(|t| records_audio(t, channels)) {
            let ours = self.defaulted.contains(&track.id);
            if track.audio_input.channels != suhina_model::InputChannels::None && !ours {
                continue;
            }
            if track.audio_input.channels != given {
                track.audio_input.channels = given;
                changed = true;
            }
            match (given == suhina_model::InputChannels::None, ours) {
                (true, true) => self.defaulted.retain(|id| *id != track.id),
                (false, false) => self.defaulted.push(track.id),
                _ => {}
            }
        }
        if changed && let Err(e) = self.update_player(None) {
            suhina_plugins::trace!("default track input: the playing engine could not follow: {}", e.message);
        }
    }

    /// The audio input a new audio track takes now: the default set, when there is one and the
    /// open input device has its channels. With no output open the channels are not known, and
    /// the default is taken as it is.
    pub fn default_input(&self) -> Option<suhina_model::InputChannels> {
        use suhina_model::InputChannels;
        let last = match self.default_input {
            InputChannels::None => return None,
            InputChannels::Mono(c) => c,
            InputChannels::Stereo(c) => c.checked_add(1)?,
        };
        if !crate::projects::valid_track_input(self.default_input) || last == 0 {
            return None;
        }
        let channels = self.player().and_then(Player::output_info).map(|i| i.input_channels);
        channels.is_none_or(|n| last <= n).then_some(self.default_input)
    }

    /// Sets how long the fades of parts comped from now on are, in milliseconds.
    pub fn set_take_crossfade_ms(&mut self, ms: f64) {
        if ms.is_finite() && ms > 0.0 {
            self.take_crossfade_ms = ms;
        }
    }

    /// How long the fades of a part comped now are, in beats at the project's tempo.
    pub(crate) fn take_crossfade_beats(&self) -> f64 {
        self.take_crossfade_ms * self.project.transport.tempo_bpm / 60_000.0
    }

    /// The take lane heard in place of its track's clips (`take.solo`), by its track and its
    /// number on the track, from 1.
    pub fn take_solo(&self) -> Option<(suhina_model::TrackId, usize)> {
        let (track, index) = self.take_solo?;
        self.project.arrangement.takes.get(index).filter(|t| t.track == track)?;
        Some((track, self.project.take_number(index)?))
    }

    /// The project as the engine plays it: with a soloed take lane's clips in place of its
    /// track's (#989), a temporary sample-replacement candidate on its pad (#1900) and the preset
    /// being tried on its track, without writing any into the project the person saves or undoes.
    fn heard_project(&self) -> Option<Project> {
        let take = self.take_solo.and_then(|(track, index)| {
            self.project.arrangement.takes.get(index).filter(|t| t.track == track).map(|_| (track, index))
        });
        let replacement =
            self.sample_audition.as_ref().and_then(|audition| Some((audition, audition.heard_branch(&self.project)?)));
        let tried = self.tried_preset().is_some();
        if take.is_none() && replacement.is_none() && !tried {
            return None;
        }
        let mut heard = self.project.clone();
        if let Some((track, index)) = take
            && let Some(take) = self.project.arrangement.takes.get(index)
            && let Some(lane) = heard.arrangement.lanes.iter_mut().find(|l| l.track == Some(track))
        {
            lane.clips = take.clips.clone();
        }
        if let Some((audition, branch)) = replacement
            && let Some(path) = crate::sample_audition::find_kit(&heard, audition.track, audition.kit)
            && let Some(channel) = heard.channel_of_track_mut(audition.track)
            && let Some(group) =
                suhina_model::device_at_mut(&mut channel.devices, &path).and_then(suhina_model::Device::as_group_mut)
            && let Some(slot) = group.branches.get_mut(audition.pad)
        {
            *slot = branch;
        }
        // Last, so the tried preset is heard on the pad's kit too.
        if tried {
            self.hear_trial(&mut heard);
        }
        let _ = heard.assign_ids();
        Some(heard)
    }

    /// Whether the clips copied for `clip.paste` play audio: `Some(true)` for audio, `Some(false)`
    /// for notes, `None` when nothing has been copied. The window uses it to pick the stacking
    /// setting a paste follows.
    pub fn copied_clip_is_audio(&self) -> Option<bool> {
        let (_, content) = self.clipboards.clips.first()?;
        Some(content.lanes.iter().any(|l| matches!(l.data, suhina_model::LaneData::Audio(_))))
    }

    /// How many notes `note.paste` would add; `None` when no notes have been copied. The piano
    /// roll uses it to select the pasted notes.
    pub fn copied_notes(&self) -> Option<usize> {
        self.clipboards.notes.as_ref().map(notes::NoteClipboard::len)
    }

    /// How many arrangement clips are copied for `clip.paste`.
    pub fn copied_clips(&self) -> usize {
        self.clipboards.clips.len()
    }

    /// Whether the copied clips came from more than one track, so a paste puts each back on its
    /// own track rather than all on one.
    /// How many devices `device.paste` would add.
    pub fn copied_devices(&self) -> usize {
        self.clipboards.devices.len()
    }

    /// Whether a range of automation is copied for `automation.paste`.
    pub fn copied_automation(&self) -> bool {
        self.clipboards.automation.is_some()
    }

    /// How many tracks `track.paste` would add (a group's tracks counted).
    pub fn copied_tracks(&self) -> usize {
        self.clipboards.whole_tracks.len()
    }

    pub fn copied_from_tracks(&self) -> bool {
        // A time selection's copy, its automation with it, goes back to its own tracks (#1205).
        self.clipboards.span.is_some()
            || (self.clipboards.tracks.len() == self.clipboards.clips.len()
                && self.clipboards.tracks.iter().any(|t| Some(t) != self.clipboards.tracks.first()))
    }

    /// The project's decoded audio, which players are started with (ADR 0011).
    pub fn audio(&self) -> &suhina_engine::AudioPool {
        &self.audio.pool
    }

    /// The audio outside the project's folder that it may read (› Project file boundaries in
    /// `docs/spec/missing-files.md`); the app gives it before the audio is decoded.
    pub fn set_trusted(&mut self, trusted: suhina_media::Trusted) {
        self.audio.trusted = trusted;
        // The devices' files the old trust left unread may be read now, and run by a playing
        // engine without waiting for an edit.
        self.follow_device_files();
    }

    /// Where this session reads the files its project names: the folder their relative paths
    /// start from, and what it trusts outside it.
    pub fn file_access(&self) -> FileAccess {
        FileAccess { folder: self.audio.folder.clone(), trusted: self.audio.trusted.clone() }
    }

    /// Reads the files the project names as the session `access` was taken from does: for a
    /// session made from a project another one opened (`suhina-cli play --launcher`), whose
    /// devices' files would otherwise be looked for in the working folder.
    pub fn set_file_access(&mut self, access: FileAccess) {
        self.audio.folder = access.folder;
        self.set_trusted(access.trusted);
    }

    /// The file the audio the project names as `file` (with its `absolute` path) was decoded
    /// from: where opening read it, or the person's own load, relink, recording or
    /// consolidation. A name decoded with no record of where (audio handed to
    /// [`Session::set_audio`] alone) is found the way opening finds it
    /// ([`suhina_media::locate`]). `None` while nothing is decoded for the name, and for a path
    /// neither reaches, which is never touched (a network share a project names; #617).
    pub(crate) fn loaded_path(&self, file: &str, absolute: Option<&str>) -> Option<PathBuf> {
        // A recorded origin is where the file was read, even if this frontend did not decode
        // it: an imported package's extracted files are trusted without being decoded.
        if let Some(path) = self.audio.origins.get(file) {
            return Some(path.clone());
        }
        if !self.decodes(file) {
            return None;
        }
        suhina_media::locate(file, absolute, &self.audio_from(), &self.audio.trusted)
    }

    /// Where the audio under `file` was actually decoded from, when that is known: saving uses
    /// it rather than a file that appeared at the name's path since (#617).
    pub(crate) fn recorded_origin(&self, file: &str) -> Option<PathBuf> {
        self.audio.origins.get(file).cloned()
    }

    /// Whether audio is decoded for the file a clip or device names as `file` (all of a Stems
    /// file's tracks are, when one is).
    fn decodes(&self, file: &str) -> bool {
        let files = &self.audio.pool.files;
        files.contains_key(file) || files.contains_key(&suhina_model::stream_key(file, 0))
    }

    pub fn trusted(&self) -> &suhina_media::Trusted {
        &self.audio.trusted
    }

    /// The absolute paths of the audio files the project names that are decoded now: what the
    /// person loaded or relinked, or what was trusted when it opened. Saving keeps them as
    /// trusted, so the project opens with them again.
    pub fn loaded_audio_paths(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for (_, path) in self.loaded_audio() {
            if !out.contains(&path) {
                out.push(path);
            }
        }
        out
    }

    /// The files the project's devices run now (NAM models and IRs), where they were read
    /// from, for saving them as trusted with the audio: only those a device still names, not one
    /// a removed device or an earlier choice left read.
    pub(crate) fn loaded_device_files(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self
            .device_file_paths()
            .into_keys()
            .filter(|path| self.device_files.assets.entries.contains_key(path.as_str()))
            .filter_map(|path| self.resolve_device_file(&path))
            .filter(|file| file.is_absolute())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// [`Session::loaded_audio_paths`] with the name the clips and devices give each (the key
    /// of its decoded audio), each name once.
    pub(crate) fn loaded_audio(&self) -> Vec<(String, PathBuf)> {
        let mut out: Vec<(String, PathBuf)> = Vec::new();
        let devices = suhina_media::sampler_devices(&self.project);
        let named = devices.into_iter().filter_map(|d| d.sample_file().map(|f| (f, d.sample_absolute_file()))).chain(
            self.project.contents.iter().flat_map(|c| &c.lanes).filter_map(|l| match &l.data {
                suhina_model::LaneData::Audio(region) if !region.file.is_empty() => {
                    Some((region.file.as_str(), region.absolute_file.as_deref()))
                }
                _ => None,
            }),
        );
        for (file, absolute) in named {
            if !out.iter().any(|(f, _)| f == file) {
                // The file that was decoded, not whatever the project's absolute path names.
                if let Some(path) = self.loaded_path(file, absolute).filter(|p| p.is_absolute()) {
                    out.push((file.to_string(), path));
                }
            }
        }
        out
    }

    /// Gives the session its project's decoded audio (`media::load_project_audio`), before a
    /// player is started with [`Session::audio`]. Where each name still decoded was read from
    /// is kept; [`Session::set_audio_found`] says it for audio decoded now.
    pub fn set_audio(&mut self, audio: suhina_engine::AudioPool) {
        self.audio.pool = audio;
        let files = &self.audio.pool.files;
        self.audio
            .origins
            .retain(|name, _| files.contains_key(name) || files.contains_key(&suhina_model::stream_key(name, 0)));
        self.audio.changed = true;
    }

    /// [`Session::set_audio`] with the file each name was decoded from
    /// ([`suhina_media::decode_project_audio_found`]): saving, Collect and save and the trust a
    /// save keeps use that file, not another one found at the name's path since (#617).
    pub fn set_audio_found(&mut self, audio: suhina_engine::AudioPool, found: HashMap<String, PathBuf>) {
        self.set_audio(audio);
        self.audio.origins.extend(found);
    }

    /// The parsed model or decoded IR for a file-backed device's file, from the assets already
    /// held, or `None` while a load failed or is still to run
    /// ([docs/spec/nam-amp-and-cab.md]).
    pub fn device_asset(&self, path: &str) -> Option<&suhina_device_registry::DeviceAsset> {
        self.device_files.assets.get(path)
    }

    /// What the session's NAM devices run, by path, for a renderer's construction (a `render`
    /// through `render_offline_from`) and the app's output open.
    pub fn device_assets(&self) -> &suhina_engine::DeviceAssets {
        &self.device_files.assets
    }

    /// What a device's file is called, for a device panel: the model's own name (its metadata)
    /// for a NAM Amp Modeler, the IR file's own stem for a NAM Cab Loader — a shipped key's
    /// stem is its file's, the same name the lists' rows carry ([ADR 0036]). `None` while the
    /// file is not in the assets.
    pub fn device_asset_name(&self, path: &str) -> Option<String> {
        let asset = self.device_files.assets.get(path)?;
        suhina_device_registry::asset_name(asset, std::path::Path::new(path))
    }

    /// Why a device's file is not in the assets, by the path: what a read gave, for a device
    /// panel's note.
    pub fn device_asset_note(&self, path: &str) -> Option<&str> {
        self.device_files.notes.get(path).map(String::as_str)
    }

    /// How many device-file loads the syncs have made since the session was made: a parse
    /// and, for an IR, a resample each, on the session's thread. A diagnostic — an open loads
    /// each file once, and a test counts them to keep it that way.
    pub fn device_file_loads(&self) -> u64 {
        self.device_files.loads
    }

    /// Whether the audio of `region` is in the pool, decoding it first when its file is found:
    /// for a file the project remembers without a clip that plays it.
    pub(crate) fn load_region(&mut self, region: &suhina_model::AudioRegion) -> bool {
        let key = region.pool_key();
        if self.audio.pool.files.contains_key(key.as_ref()) {
            return true;
        }
        let absolute = region.absolute_file.as_deref();
        let Some(path) = suhina_media::locate(&region.file, absolute, &self.audio_from(), &self.audio.trusted) else {
            return false;
        };
        let data = match region.stream {
            None => suhina_media::decode_file(&path).ok(),
            Some(stream) => {
                suhina_media::stems::decode_streams(&path).ok().and_then(|all| all.into_iter().nth(usize::from(stream)))
            }
        };
        let Some(data) = data else { return false };
        self.audio.origins.insert(region.file.clone(), path);
        self.audio.pool.files.insert(key.into_owned(), std::sync::Arc::new(data));
        self.audio.changed = true;
        true
    }

    /// Takes back what [`Session::add_audio`] put in the pool under `key`.
    pub(crate) fn drop_audio(&mut self, key: &str) {
        self.audio.origins.remove(key);
        self.audio.pool.files.remove(key);
    }

    /// Puts audio made by a command (a consolidated range) into the pool under `key`, for the
    /// player to hear with the next edit.
    pub(crate) fn add_audio(&mut self, key: String, data: suhina_engine::AudioData) {
        // Its key is the file it was written to.
        if Path::new(&key).is_absolute() {
            self.audio.origins.insert(key.clone(), PathBuf::from(&key));
        }
        self.audio.pool.files.insert(key, std::sync::Arc::new(data));
        self.audio.changed = true;
    }

    /// Hands over a file decoded ahead (on another thread), so a command that uses `path` next
    /// (`clip.addFiles`, `preview.play`) need not decode it. Only the latest few are kept.
    pub fn provide_audio(&mut self, path: &Path, data: std::sync::Arc<suhina_engine::AudioData>) {
        self.provide_key(files::absolute(path).display().to_string(), data);
    }

    /// Hands over one audio track of a Stems file decoded ahead (track 0 is the master), as
    /// [`Session::provide_audio`] does for a sample.
    pub fn provide_stream(&mut self, path: &Path, stream: u16, data: std::sync::Arc<suhina_engine::AudioData>) {
        self.provide_key(suhina_model::stream_key(&files::absolute(path).display().to_string(), stream), data);
    }

    fn provide_key(&mut self, key: String, data: std::sync::Arc<suhina_engine::AudioData>) {
        self.audio.decoded.retain(|(k, _)| *k != key);
        if self.audio.decoded.len() >= MAX_DECODED {
            self.audio.decoded.remove(0);
        }
        self.audio.decoded.push((key, data));
    }

    /// The decoded audio of the file at `path` (absolute): from the pool, from what was
    /// provided, or decoded now.
    pub(crate) fn decoded_audio(&mut self, path: &Path) -> Result<std::sync::Arc<suhina_engine::AudioData>, String> {
        let key = path.display().to_string();
        if let Some(data) = self.audio.pool.files.get(&key).cloned() {
            self.audio.origins.insert(key, path.to_path_buf());
            return Ok(data);
        }
        let data = if let Some((_, data)) = self.audio.decoded.iter().find(|(k, _)| *k == key) {
            std::sync::Arc::clone(data)
        } else {
            std::sync::Arc::new(suhina_media::decode_file(path)?)
        };
        // Only once it decoded: a file that does not was read from nowhere.
        self.audio.origins.insert(key.clone(), path.to_path_buf());
        self.audio.pool.files.insert(key, std::sync::Arc::clone(&data));
        self.audio.changed = true;
        Ok(data)
    }

    /// Every audio track of the Stems file at `path` (absolute), the master first: from the
    /// pool, from what was provided, or decoded now. Each joins the pool under its
    /// [`suhina_model::stream_key`].
    pub(crate) fn decoded_streams(
        &mut self,
        path: &Path,
        tracks: usize,
    ) -> Result<Vec<std::sync::Arc<suhina_engine::AudioData>>, String> {
        let file = path.display().to_string();
        let keys: Vec<String> =
            (0..tracks).map(|n| suhina_model::stream_key(&file, u16::try_from(n).unwrap_or(u16::MAX))).collect();
        let known: Vec<Option<std::sync::Arc<suhina_engine::AudioData>>> = keys
            .iter()
            .map(|key| {
                self.audio
                    .pool
                    .files
                    .get(key)
                    .or_else(|| self.audio.decoded.iter().find(|(k, _)| k == key).map(|(_, d)| d))
                    .map(std::sync::Arc::clone)
            })
            .collect();
        let all: Vec<std::sync::Arc<suhina_engine::AudioData>> = if known.iter().all(Option::is_some) {
            known.into_iter().flatten().collect()
        } else {
            suhina_media::stems::decode_streams(path)?.into_iter().map(std::sync::Arc::new).collect()
        };
        if all.len() != tracks {
            return Err(format!("{} audio tracks where {tracks} were expected", all.len()));
        }
        self.audio.origins.insert(file, path.to_path_buf());
        for (key, data) in keys.into_iter().zip(&all) {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.audio.pool.files.entry(key) {
                slot.insert(std::sync::Arc::clone(data));
                self.audio.changed = true;
            }
        }
        Ok(all)
    }

    /// Decoded audio for a preview, which does not join the project's pool.
    pub(crate) fn preview_audio(&mut self, path: &Path) -> Result<std::sync::Arc<suhina_engine::AudioData>, String> {
        let key = path.display().to_string();
        if let Some(data) = self.audio.pool.files.get(&key) {
            return Ok(std::sync::Arc::clone(data));
        }
        if let Some((_, data)) = self.audio.decoded.iter().find(|(k, _)| *k == key) {
            return Ok(std::sync::Arc::clone(data));
        }
        let data = std::sync::Arc::new(suhina_media::decode_file(path)?);
        self.provide_audio(path, std::sync::Arc::clone(&data));
        Ok(data)
    }

    /// Whether a track with no instrument of its own plays its notes as sine tones (#1384), the
    /// user's setting: off by default, heard at once while playing and in every export.
    pub fn set_implicit_tones(&mut self, on: bool) {
        self.live.implicit_tones = on;
        if let Some(player) = self.sync.player.as_mut() {
            let _ = player.send(suhina_engine::LaunchCommand::SetImplicitTones(on));
        }
    }

    /// Whether a track with no instrument plays its notes as sine tones ([`Session::set_implicit_tones`]).
    pub fn implicit_tones(&self) -> bool {
        self.live.implicit_tones
    }

    /// Connects an audio engine playing this session's project; transport and launcher commands
    /// go to it from now on. Replaces (and so closes) any previous player. It should have been
    /// started with [`Session::audio`]; audio added later reaches it with the next edit.
    pub fn attach_player(&mut self, mut player: Player) {
        self.sync.suspended = None;
        self.sync.output_open_failed = false;
        self.configure_player(&mut player);
        // Takes of the engine this one replaces end where it was; a new engine records anew.
        self.end_takes_now();
        let sample_rate = player.sample_rate();
        self.live.recording.attach(player.take_recorder(), sample_rate);
        self.sync.player = Some(player);
        self.audio.changed = false;
        // The files were read before this output opened, at the rate known then: an output at
        // another rate has them read again, and the engine gets the new reads.
        self.sync_device_files();
        self.freezes.resend();
        if self.device_files.changed || self.freezes.changed() {
            // The engine's first graph holds the earlier reads, and no frozen track's sound:
            // build and send it again, and retry like any edit the engine could not take.
            let sent = self.follow_player(None);
            self.sync.behind = sent.as_ref().is_err_and(|lag| lag.transient);
        }
        // A new engine hears the tracks armed before it.
        self.send_armed();
    }

    /// A new or resumed engine hears settings changed while it was inactive.
    fn configure_player(&self, player: &mut Player) {
        let _ = player.send(suhina_engine::LaunchCommand::SetQuantization(self.live.quantization));
        let (on, db, _) = self.live.metronome;
        let gain = if db.is_finite() { 10f64.powf(db / 20.0) as f32 } else { 0.0 };
        let _ = player.send(suhina_engine::LaunchCommand::SetMetronome { on, gain: Some(gain) });
        let _ = player.set_clicks(std::sync::Arc::clone(&self.live.clicks));
        let _ = player.send(suhina_engine::LaunchCommand::SetClickRoute(self.live.click_route));
        let _ = player.send(suhina_engine::LaunchCommand::SetImplicitTones(self.live.implicit_tones));
    }

    /// Synchronizes recording and monitoring targets after a new player, arm, edit or undo.
    /// Previous targets are included so switching In off, or deleting a track, clears it too.
    fn send_armed(&mut self) {
        let armed = self.armed();
        let active: Vec<_> = self
            .project
            .tracks
            .iter()
            .filter(|t| armed.contains(&t.id) || (t.content.notes && t.midi_input.monitor == suhina_model::Monitor::In))
            .map(|t| t.id)
            .collect();
        let mut targets = std::mem::replace(&mut self.live.targets, active.clone());
        for track in &active {
            if !targets.contains(track) {
                targets.push(*track);
            }
        }
        if let Some(player) = self.sync.player.as_mut() {
            for track in targets {
                let is_armed = armed.contains(&track);
                let monitoring = self.project.track(track).is_some_and(|t| {
                    if !t.content.notes {
                        return is_armed;
                    }
                    match t.midi_input.monitor {
                        suhina_model::Monitor::Auto => is_armed,
                        suhina_model::Monitor::In => true,
                        suhina_model::Monitor::Off => false,
                    }
                });
                let input = live_filter(&self.project, track);
                // A full queue means an engine that does not run; it has nothing to arm.
                let _ = player.send(suhina_engine::LaunchCommand::SetMidiInput {
                    track,
                    armed: is_armed,
                    monitoring,
                    input,
                });
            }
        }
    }

    /// The armed tracks that are in the project, in the order they were armed.
    pub fn armed(&self) -> Vec<suhina_model::TrackId> {
        self.live.armed.iter().copied().filter(|id| self.project.tracks.iter().any(|t| t.id == *id)).collect()
    }

    pub fn is_armed(&self, track: suhina_model::TrackId) -> bool {
        self.live.armed.contains(&track) && self.project.tracks.iter().any(|t| t.id == track)
    }

    /// Whether live input from `source` is heard on `track`: the track is monitored from its
    /// controller (armed under Auto, always under In) and its MIDI input port and channel take
    /// the source, as the engine routes live notes.
    pub fn track_hears_live(&self, track: suhina_model::TrackId, source: suhina_engine::LiveSource) -> bool {
        let Some(t) = self.project.track(track) else { return false };
        let armed = self.is_armed(track);
        let monitored = if !t.content.notes {
            armed
        } else {
            match t.midi_input.monitor {
                suhina_model::Monitor::Auto => armed,
                suhina_model::Monitor::In => true,
                suhina_model::Monitor::Off => false,
            }
        };
        monitored && live_filter(&self.project, track).takes(source)
    }

    /// The selected track (`docs/spec/selection.md`, #1679): what the window, controllers,
    /// mappings and agents point at. `None` when nothing is selected or the track is gone. A
    /// presentation folder is a track without a channel, and Main is a channel without a track.
    pub fn selected_track(&self) -> Option<suhina_model::TrackId> {
        self.selection
            .track()
            .filter(|track| self.project.track(*track).is_some() || self.project.channel_of_track(*track).is_some())
    }

    /// The selected device's path on the selected track, when one is: an index on the track's
    /// chain, or a path through device groups (`"2/1/0"`). `None` when nothing is selected or
    /// the device is gone.
    pub fn selected_device_path(&self) -> Option<Vec<usize>> {
        self.selection.device_path(&self.project)
    }

    /// The selected clip and its track, when one is: what the piano roll and a surface's
    /// sequencer edit. `None` when nothing is selected, the clip is gone, or it moved to
    /// another track.
    pub fn selected_clip(&self) -> Option<(suhina_model::TrackId, suhina_model::ClipId)> {
        self.selection.clip(&self.project)
    }

    /// The selected Launcher slot and its track, filled or empty: where a surface's sequencer
    /// creates a clip when the slot has none.
    pub fn selected_slot(&self) -> Option<(suhina_model::TrackId, usize)> {
        self.selection.slot(&self.project).map(|(track, scene, _)| (track, scene))
    }

    /// Arms `track` or disarms it; `exclusive` also disarms every other track. The playing
    /// engine hears it from its next block.
    pub(crate) fn set_armed(&mut self, track: suhina_model::TrackId, armed: bool, exclusive: bool) {
        // Tracks removed since they were armed are forgotten.
        let tracks = &self.project.tracks;
        self.live.armed.retain(|id| *id != track && !exclusive && tracks.iter().any(|t| t.id == *id));
        if armed {
            self.live.armed.push(track);
        }
        self.send_armed();
    }

    /// The sending end of the playing engine's live-note queue, the first time it is asked for.
    pub(crate) fn take_live_input(&mut self) -> Option<suhina_engine::LiveSender> {
        self.sync.player.as_mut().and_then(Player::take_live_input)
    }

    /// The notes the MIDI inputs played since the last `clip.capture`, for the MIDI layer to fill.
    pub(crate) fn capture_sink(&self) -> Arc<capture::Capture> {
        Arc::clone(&self.capture)
    }

    /// Tells the session whether the window shows the Arrangement, so a surface program's
    /// sequencer Play/Stop can follow the transport there instead of the selected clip.
    pub fn set_arrangement_shown(&mut self, shown: bool) {
        self.arrangement_shown = shown;
    }

    /// Tells the session the Arrangement's zoom, for a surface's Transport screens.
    pub fn set_arrangement_zoom(&mut self, horizontal: f32, vertical: f32) {
        self.arrangement_zoom = (horizontal, vertical);
    }

    /// The reading end of the playing engine's MIDI output queue, the first time it is asked
    /// for: `None` once it has been taken, or with no player. Each new player makes a new
    /// queue, to be taken again.
    pub(crate) fn take_midi_out(&mut self) -> Option<suhina_engine::MidiOutReceiver> {
        self.sync.player.as_mut().and_then(Player::take_midi_out)
    }

    /// The MIDI output ports the project's tracks send to, by name, sorted and once each.
    pub(crate) fn midi_output_ports(&self) -> Vec<String> {
        let mut ports: Vec<String> = self
            .project
            .tracks
            .iter()
            .filter_map(|t| match &t.midi_output.target {
                suhina_model::MidiTarget::Port(name) => Some(name.clone()),
                _ => None,
            })
            .collect();
        ports.sort();
        ports.dedup();
        ports
    }

    /// The launch quantisation `launcher.setQuantization` set last (1 bar until then).
    pub fn quantization(&self) -> Quantization {
        self.live.quantization
    }

    pub(crate) fn set_quantization(&mut self, quantization: Quantization) -> Result<(), CommandError> {
        if let Some(player) = self.sync.player.as_mut() {
            player.send(suhina_engine::LaunchCommand::SetQuantization(quantization))?;
        }
        self.live.quantization = quantization;
        Ok(())
    }

    /// Replaces the player with the one `open` makes from the old one, keeping the project's
    /// plug-ins running (their processors move to the new engine when the output can carry
    /// them over; otherwise they start again). Without a player, `open` gets `None`. On an
    /// error the session has no player.
    pub fn replace_player<E>(
        &mut self,
        open: impl FnOnce(
            &Project,
            &suhina_engine::AudioPool,
            &suhina_engine::DeviceAssets,
            Option<Player>,
        ) -> Result<Player, E>,
    ) -> Result<(), E> {
        // A take ends where the engine it records from was (a lost device keeps what it had).
        self.end_takes_now();
        self.sync_device_files();
        let old = self.sync.player.take();
        match open(&self.project, &self.audio.pool, &self.device_files.assets, old) {
            Ok(player) => {
                self.attach_player(player);
                Ok(())
            }
            Err(e) => {
                self.sync.output_open_failed = true;
                self.plugins.stop_all();
                Err(e)
            }
        }
    }

    /// Stops the project's plug-ins so the next [`Session::sync_plugins`] starts them again
    /// (each with its last state): for a new player that has none of them.
    pub fn restart_plugins(&mut self) {
        self.plugins.stop_all();
    }

    pub(crate) fn retain_plugins_at_player_rate(&mut self) {
        if let Some(player) = &self.sync.player {
            self.plugins.retain_at_rate(player.sample_rate());
        }
    }

    /// Disconnects the audio engine; the project's plug-ins stop (each keeps its last state for
    /// when the project plays again).
    pub fn detach_player(&mut self) -> Option<Player> {
        self.sync.output_open_failed = false;
        self.plugins.stop_all();
        self.end_takes_now();
        self.sync.player.take()
    }

    /// Lets the audio engine go, its output first, so the project goes quiet at once, and then
    /// its plug-ins (each keeps its last state for when the project plays again). Stopping the
    /// plug-ins with the output still on silenced them one after another.
    pub fn release_player(&mut self) {
        self.sync.output_open_failed = false;
        self.end_takes_now();
        drop(self.sync.player.take());
        if let Some(suspended) = self.sync.suspended.take() {
            // A retained processor may wait for its sandbox during destruction.
            let _ =
                std::thread::Builder::new().name("suhina-project-audio-close".into()).spawn(move || drop(suspended));
        }
        self.plugins.stop_all();
    }

    /// Parks a project's renderer while handing its open device to the caller.
    pub(crate) fn suspend_output(&mut self) -> Result<Option<Player>, CommandError> {
        if self.sync.player.is_none() {
            return Ok(None);
        }
        if !self.sync.player.as_ref().is_some_and(Player::can_park) {
            self.release_player();
            return Ok(None);
        }
        self.end_takes_now();
        let parked = match self.sync.player.as_mut() {
            Some(player) => player.park(),
            None => return Ok(None),
        };
        let idle = match parked {
            Ok(idle) => idle,
            Err(error) => {
                self.release_player();
                self.sync.output_open_failed = true;
                return Err(CommandError::new(error));
            }
        };
        self.finish_suspended_recording();
        self.sync.suspended = self.sync.player.take();
        self.plugins.place_editors(&[]);
        Ok(Some(idle))
    }

    /// Uses the already open device, preserving this session's plug-in instances.
    pub(crate) fn resume_output(&mut self, idle: &mut Player, cue_gain: f32) -> Result<(), CommandError> {
        self.sync.output_open_failed = false;
        // Build every destination graph with assets at the device's rate, including
        // projects edited while suspended and first opens on a retained device.
        self.sync_device_files_at(idle.sample_rate());
        let changed_rate =
            self.sync.suspended.as_ref().is_some_and(|player| player.sample_rate() != idle.sample_rate());
        if changed_rate && let Some(player) = self.sync.suspended.take() {
            match player.reconfigure_suspended(
                &self.project,
                &self.audio.pool,
                &self.device_files.assets,
                idle.sample_rate(),
            ) {
                Ok(player) => self.sync.suspended = Some(player),
                Err(error) => {
                    self.plugins.stop_all();
                    return Err(CommandError::new(error));
                }
            }
        }
        let retained = self.sync.suspended.is_some();
        if !retained {
            self.sync.suspended = Some(
                Player::prepare(&self.project, &self.audio.pool, &self.device_files.assets, idle.sample_rate())
                    .map_err(CommandError::new)?,
            );
        }
        if let Some(player) = self.sync.suspended.as_mut() {
            if retained && !changed_rate {
                player.settle_suspended();
                player.set_audio(std::sync::Arc::new(self.audio.pool.clone()));
                player.set_device_assets(std::sync::Arc::new(self.device_files.assets.clone()));
            }
            let devices = suhina_engine::plugin_devices(&self.project);
            let mut notices = Vec::new();
            let changed = self.plugins.sync_player_maps(&self.project, &devices, player, &mut notices);
            self.plugins.push_notices(notices);
            // A changed rate rebuilds the parked graph from the carried maps: refresh it too when
            // imported marks moved while suspended.
            if changed || (retained && !changed_rate) {
                player.update(&self.project)?;
            }
            self.plugins.graph_updated();
            if let Err(error) = player.resume(idle, cue_gain) {
                self.release_player();
                self.sync.output_open_failed = true;
                return Err(CommandError::new(error));
            }
        }
        if let Some(mut player) = self.sync.suspended.take() {
            if retained && !changed_rate {
                self.configure_player(&mut player);
                self.sync.player = Some(player);
                self.audio.changed = false;
                self.device_files.changed = false;
                self.sync.behind = false;
                self.send_armed();
            } else {
                self.attach_player(player);
            }
        }
        if changed_rate {
            self.retain_plugins_at_player_rate();
        }
        self.sync.output_open_failed = false;
        Ok(())
    }

    /// The project's running plug-ins (`Rack`): their progress, ARA state and edits.
    pub fn rack(&self) -> &Rack {
        &self.plugins
    }

    /// The project's running plug-ins, to set how they are hosted and to read their edits.
    pub fn rack_mut(&mut self) -> &mut Rack {
        &mut self.plugins
    }

    /// Brings the project's running plug-ins in line with it (starts new ones in the
    /// background, stops removed ones, takes in started ones, notices crashes). Call it often
    /// from the session's thread, as the window does every frame. Returns what the user should
    /// hear about.
    pub fn sync_plugins(&mut self) -> Vec<String> {
        if self.sync.suspended.is_some() {
            return Vec::new();
        }
        self.rest_frozen_plugins();
        let mut notices = self.plugins.sync(&self.project, &self.audio.pool, self.sync.player.as_mut());
        notices.extend(self.end_lingering_freezes());
        crate::devices::keep_plugin_params_in_step(self);
        notices
    }

    /// Where the window shows the embedded plug-in editors this frame, each by its device
    /// (`track`, index among the track's channel's devices) and in the owner window's own
    /// pixels; every other embedded editor is hidden. Never waits for a host; the window says
    /// it every frame.
    pub fn place_editors(&mut self, shown: &[(suhina_model::TrackId, usize, suhina_plugins::Placement)]) {
        let keyed: Vec<(u64, suhina_plugins::Placement)> = shown
            .iter()
            .filter_map(|(track, device, placement)| Some((plugin_key_at(&self.project, *track, *device)?, *placement)))
            .collect();
        self.plugins.place_editors(&keyed);
    }

    /// Tells the plug-ins on `track` that edit clips (ARA, ADR 0033) which of its arrangement
    /// clips is selected, so their editors show it; `None` selects none. Never waits for a host.
    pub fn select_ara_clip(&mut self, track: suhina_model::TrackId, clip: Option<suhina_model::ClipId>) {
        let owner = clip.and_then(|id| self.clip_ara_device(track, id));
        self.select_ara_stage(track, clip, owner);
    }

    /// Focus a retained editor without changing which stage plays.
    pub fn select_ara_stage(
        &mut self,
        track: suhina_model::TrackId,
        clip: Option<suhina_model::ClipId>,
        owner: Option<usize>,
    ) {
        let Some(channel) = self.project.track(track).and_then(|t| t.channel) else { return };
        let region = clip.map(|c| format!("clip-{}", c.0));
        for device in suhina_engine::plugin_devices(&self.project).into_iter().filter(|d| d.channel == channel) {
            let selected = if device.path.len() == 1 && owner == Some(device.position) { region.clone() } else { None };
            self.plugins.select_ara(device.key, selected);
        }
    }

    /// The first device on `track` that runs a plug-in bound to its audio clips (ARA), by its
    /// index in the track's chain.
    pub fn ara_device(&self, track: suhina_model::TrackId) -> Option<usize> {
        self.ara_tracks().into_iter().find(|(t, _)| *t == track).map(|(_, device)| device)
    }

    /// Takes the editor of the plug-in device `device` on `track`, one that edits clips, out of
    /// the window to float in one of its own, or back into the clip's place (`float` false).
    pub fn set_ara_floating(
        &mut self,
        track: suhina_model::TrackId,
        device: usize,
        float: bool,
    ) -> Result<(), CommandError> {
        let key = plugin_key_at(&self.project, track, device).ok_or("no such plug-in device")?;
        self.plugins.set_ara_floating(key, float)
    }

    /// The installed plug-in a clip is opened in when its track has none that edits clips (ARA):
    /// its name, and what `device.addPlugin` takes for it. One the scan marked as ARA, Melodyne
    /// first; else a VST3 Melodyne, which `clip.setAra` adds as the clip host all the same and the
    /// host binds when it loads (teaching the catalog). `None` without a catalog or such a
    /// plug-in.
    pub fn ara_plugin(&self) -> Option<(String, String)> {
        let catalog = &self.plugins.env()?.catalog;
        let melodyne = |p: &&suhina_plugins::scan::PluginInfo| {
            p.name.as_bytes().windows(8).any(|w| w.eq_ignore_ascii_case(b"melodyne"))
        };
        let chosen = catalog
            .plugins()
            .filter(|p| p.ara)
            .find(melodyne)
            .or_else(|| catalog.plugins().find(|p| p.ara))
            .or_else(|| {
            catalog.plugins().filter(|p| p.spec().starts_with("vst3:") && catalog.ara_enabled(&p.spec())).find(melodyne)
        })?;
        Some((chosen.name.clone(), chosen.spec()))
    }

    /// Changes whenever the plug-in catalog or the plug-ins found to edit clips changes.
    pub fn ara_plugins_revision(&self) -> u64 {
        self.plugins.ara_plugins_revision()
    }

    /// The installed plug-ins that edit clips (ARA), by name and spec, as a clip's menu lists them
    /// (ADR 0033 › Amendment: several ARA plug-ins on a track): the ones the scan marked and the
    /// ones a host found to, by name; when there are none, [`Session::ara_plugin`]'s Melodyne.
    /// Plug-ins of the same display name carry their format and vendor to tell them apart.
    pub fn ara_plugins(&self) -> Vec<(String, String)> {
        let Some(env) = self.plugins.env() else { return Vec::new() };
        let mut found: Vec<(String, String, String, String, Option<std::path::PathBuf>)> = env
            .catalog
            .plugins()
            .filter(|p| p.ara || self.plugins.found_to_edit_clips(&p.spec()))
            .map(|p| (p.name.clone(), p.spec(), p.format().to_uppercase(), p.vendor.clone(), Some(p.path.clone())))
            .collect();
        if found.is_empty()
            && let Some((name, spec)) = self.ara_plugin()
        {
            let plugin = env.catalog.plugins().find(|p| p.spec() == spec);
            let format = plugin
                .map(|p| p.format().to_uppercase())
                .unwrap_or_else(|| spec.split_once(':').map_or_else(String::new, |(format, _)| format.to_uppercase()));
            let vendor = plugin.map(|p| p.vendor.clone()).unwrap_or_default();
            found.push((name, spec, format, vendor, None));
        }
        found.sort_by_cached_key(|(name, spec, ..)| (name.to_lowercase(), spec.clone()));
        found.dedup_by(|a, b| a.1 == b.1);
        let mut counts = std::collections::HashMap::new();
        for (name, ..) in &found {
            *counts.entry(name.clone()).or_insert(0usize) += 1;
        }
        let mut seen = std::collections::HashSet::new();
        found
            .into_iter()
            .map(|(name, spec, format, vendor, path)| {
                let label = if counts.get(&name).copied().unwrap_or(0) > 1 {
                    let detail = if vendor.is_empty() { format } else { format!("{format} · {vendor}") };
                    let mut label = format!("{name} ({detail})");
                    if !seen.insert(label.clone()) {
                        let file = path
                            .as_deref()
                            .and_then(std::path::Path::file_name)
                            .and_then(|name| name.to_str())
                            .unwrap_or(spec.as_str());
                        label = format!("{name} ({detail} · {file})");
                        if !seen.insert(label.clone()) {
                            label = format!("{name} ({detail} · {spec})");
                            seen.insert(label.clone());
                        }
                    }
                    label
                } else {
                    name
                };
                (label, spec)
            })
            .collect()
    }

    /// The index in `track`'s chain of the plug-in that edits `clip` (ARA): the clip host it names,
    /// or on a track with no clip host, the plug-in from before clips named theirs that edits all
    /// of its clips ([`Session::ara_device`]).
    pub fn clip_ara_device(&self, track: suhina_model::TrackId, clip: suhina_model::ClipId) -> Option<usize> {
        let p = &self.project;
        if p.clip_hosts(track).is_empty() {
            return self.ara_device(track);
        }
        let clip = p
            .arrangement
            .lanes
            .iter()
            .filter(|l| l.track == Some(track))
            .flat_map(|l| &l.clips)
            .find(|c| c.id == clip)?;
        p.clip_host_of(track, clip).or_else(|| {
            let last = clip.audio.ara_stages.last()?;
            p.channel_of_track(track)?.devices.iter().position(|d| d.clip_host && d.id == last.host)
        })
    }

    /// The spec of the installed plug-in of the device at `device` in `track`'s chain, as
    /// `device.addPlugin` and `clip.setAra` take it.
    pub fn device_spec(&self, track: suhina_model::TrackId, device: usize) -> Option<String> {
        let env = self.plugins.env()?;
        let device = self.project.channel_of_track(track)?.devices.get(device)?;
        crate::plugins::device_plugin(&env.catalog, device).map(|(found, _)| found.plugin.spec())
    }

    /// The project's plug-in devices that the rack has an instance for, in the project's order,
    /// each with the track or channel it is on: what the trace lists as loaded plug-ins. Never
    /// waits for a host.
    pub fn loaded_plugins(&self) -> Vec<LoadedPlugin> {
        suhina_engine::plugin_devices(&self.project)
            .into_iter()
            .filter_map(|device| {
                let mut loaded = self.plugins.loaded(device.key)?;
                let track = device.track.and_then(|id| self.project.track(id)).map(|track| track.name.clone());
                let channel = || self.project.channel(device.channel).map(|channel| channel.name.clone());
                loaded.place = track.or_else(channel).unwrap_or_default();
                Some(loaded)
            })
            .collect()
    }

    /// The tracks whose chain runs a plug-in bound to their audio clips (ARA), each with the
    /// first such device's index in its chain.
    pub fn ara_tracks(&self) -> Vec<(suhina_model::TrackId, usize)> {
        let mut found: Vec<(suhina_model::TrackId, usize)> = Vec::new();
        for device in suhina_engine::plugin_devices(&self.project) {
            let Some(track) = device.track else { continue };
            if !self.plugins.edits_clips(device.key) {
                continue;
            }
            match found.iter_mut().find(|(t, _)| *t == track) {
                Some(entry) => entry.1 = entry.1.min(device.position),
                None => found.push((track, device.position)),
            }
        }
        found
    }

    /// The room in pixels the window has for these plug-in devices' embedded editors (track,
    /// device, width and height), which they are asked to fit.
    pub fn fit_editors(&mut self, wanted: &[(suhina_model::TrackId, usize, (u32, u32))]) {
        let keyed: Vec<(u64, (u32, u32))> = wanted
            .iter()
            .filter_map(|(track, device, size)| Some((plugin_key_at(&self.project, *track, *device)?, *size)))
            .collect();
        self.plugins.fit_editors(&keyed);
    }

    /// Waits until none of the project's plug-ins is still starting: each start answers within
    /// its launch's timeout, and this waits for those answers rather than a clock of its own.
    pub fn wait_for_plugins(&mut self) -> Vec<String> {
        match self.sync.player.as_mut() {
            Some(player) => self.plugins.wait_started(&self.project, &self.audio.pool, player),
            None => Vec::new(),
        }
    }

    /// The parameters of the hosted plug-in device `key` for a read such as `lfo.list`, allowing
    /// a frozen track's plug-in to be queried from its host when no listing survives a project
    /// reopen yet.
    pub(crate) fn plugin_params_for_read(&mut self, key: u64) -> Result<Vec<suhina_plugins::ParamInfo>, CommandError> {
        self.plugins.params_for_project(&self.project, key)
    }

    /// The parameters of the hosted plug-in device `key` for a mapping edit `mapping`, requiring
    /// a fresh listing for that request when it will write a base for an undriven parameter.
    pub(crate) fn plugin_params_for_mapping(
        &mut self,
        key: u64,
        mapping: crate::rack::MappingKey,
        needs_fresh: bool,
    ) -> Result<Vec<suhina_plugins::ParamInfo>, CommandError> {
        self.plugins.params_for_mapping(&self.project, key, mapping, needs_fresh)
    }

    /// The parameters of the hosted plug-in device `key` for the explicit listing command,
    /// waiting for a running plug-in's answer while a resting frozen one still probes in the
    /// background.
    pub(crate) fn plugin_params_for_listing_command(
        &mut self,
        key: u64,
    ) -> Result<Vec<suhina_plugins::ParamInfo>, CommandError> {
        self.plugins.params_for_listing_command(&self.project, key)
    }

    /// The cached parameter listing of the plug-in device at `path` on `track`, without asking
    /// its host; used for mapping metadata while the device is not running or between listings.
    pub fn cached_plugin_params_at(
        &self,
        track: suhina_model::TrackId,
        path: &[usize],
    ) -> Option<Vec<suhina_plugins::ParamInfo>> {
        let key = plugin_key_at_path(&self.project, track, path)?;
        self.plugins.cached_params(key)
    }

    /// What is known about the plug-in device at `device` among `track`'s channel's devices;
    /// `None` for devices that are not plug-ins or while the project does not play.
    pub fn plugin_report(&mut self, track: suhina_model::TrackId, device: usize) -> Option<PluginReport> {
        let key = plugin_key_at(&self.project, track, device)?;
        let mut report = self.plugins.report(key)?;
        self.adjust_modulated_report(key, &mut report);
        Some(report)
    }

    /// The report of the plug-in device with key `key` ([`suhina_engine::plugin_key`]), such as
    /// the one the engine names as missing the most blocks.
    pub fn plugin_report_by_key(&mut self, key: u64) -> Option<PluginReport> {
        let mut report = self.plugins.report(key)?;
        self.adjust_modulated_report(key, &mut report);
        Some(report)
    }

    /// The report of the plug-in device at `path` on `track`, inside device groups too.
    pub fn plugin_report_at(&mut self, track: suhina_model::TrackId, path: &[usize]) -> Option<PluginReport> {
        let key = plugin_key_at_path(&self.project, track, path)?;
        let mut report = self.plugins.report(key)?;
        self.adjust_modulated_report(key, &mut report);
        Some(report)
    }

    /// Reports a mapped plug-in parameter at its stable base value while its live listed value is
    /// the modulated effective value, when the project stores no base of its own.
    fn adjust_modulated_report(&self, key: u64, report: &mut PluginReport) {
        if self.project.modulations.is_empty() {
            return;
        }
        let Some(found) = suhina_engine::plugin_devices(&self.project).into_iter().find(|d| d.key == key) else {
            return;
        };
        let Some(channel) = self.project.channels.iter().find(|c| c.id == found.channel) else { return };
        let Some(device) = suhina_model::device_at(&channel.devices, &found.path) else { return };
        let mapped: Vec<u32> = self
            .project
            .modulations
            .iter()
            .filter(|m| m.target == device.id)
            .filter_map(|m| suhina_engine::param_id(&m.param))
            .filter(|id| !device.params.iter().any(|p| suhina_engine::param_id(&p.id) == Some(*id)))
            .collect();
        if mapped.is_empty() {
            return;
        }
        let Some(params) = report.params.as_ref() else { return };
        let mut list = params.to_vec();
        let mut changed = false;
        for param in &mut list {
            if mapped.contains(&param.id)
                && let Some(base) = self.plugins.param_base(key, param.id)
                && base.is_finite()
                && param.value != base
            {
                param.value = base;
                param.text.clear();
                changed = true;
            }
        }
        if changed {
            report.params = Some(list.into());
        }
    }

    /// Sets parameter `id` of the hosted plug-in at `device` on `track`'s chain to `value` for
    /// now, from the next audio block, leaving the project and its lanes alone (#1205): while a
    /// point of the parameter's lane is dragged, the plug-in and its editor follow the line where
    /// the transport stands. The command that lets go of the point puts the lane in for good. Does
    /// nothing for a device that is not a hosted plug-in or without a player. Returns whether the
    /// value went to the engine.
    pub fn preview_plugin_param(&mut self, track: suhina_model::TrackId, device: usize, id: u32, value: f64) -> bool {
        let hosted = self.project.channel_of_track(track).and_then(|c| c.devices.get(device)).is_some_and(|d| {
            matches!(
                d.kind,
                suhina_model::DeviceKind::Clap { .. }
                    | suhina_model::DeviceKind::Vst3 { .. }
                    | suhina_model::DeviceKind::Vst2 { .. }
                    | suhina_model::DeviceKind::Au { .. }
                    | suhina_model::DeviceKind::Au3 { .. }
                    | suhina_model::DeviceKind::Faust { .. }
            )
        });
        let Ok(param) = usize::try_from(id) else { return false };
        if hosted
            && crate::freeze_lock::refuse(&self.project, track, "devices").is_ok()
            && value.is_finite()
            && let Some(player) = self.sync.player.as_mut()
        {
            return player.set_device_param(ParamEdit { track, device, param, value, key: 0 }).is_ok();
        }
        false
    }

    /// What the project plays on parameter `id` of the plug-in device at `device` on `track`'s
    /// chain at `beat`: its enabled lane's value there (held until the next point when `stepped`),
    /// else the value set; `None` for a device or parameter the project does not hold.
    pub fn plugin_param_now(
        &self,
        track: suhina_model::TrackId,
        device: usize,
        id: u32,
        beat: f64,
        stepped: bool,
    ) -> Option<f64> {
        let device = self.project.channel_of_track(track)?.devices.get(device)?;
        let lane = device
            .automation
            .iter()
            .find(|l| suhina_engine::param_id(&l.param) == Some(id) && l.enabled && !l.points.is_empty());
        if let Some(value) = lane.and_then(|l| l.value_at(beat.max(0.0), stepped, &suhina_model::automation::Plain)) {
            return Some(value);
        }
        device.params.iter().rev().find(|p| suhina_engine::param_id(&p.id) == Some(id)).map(|p| p.value)
    }

    /// The plug-in parameters the user moved in a plug-in's own editor since the last call
    /// (track, device on the track's own chain, parameter id), each once, for the window to show
    /// them in the track's lanes (#1205). A value a lane sent there and the plug-in reported back
    /// is not one.
    pub fn take_touched_params(&mut self) -> Vec<(suhina_model::TrackId, usize, u32)> {
        std::mem::take(&mut self.touched)
    }

    /// The plug-in devices on the own chains of `tracks` (not inside a device group), for their
    /// automation lanes (#1205): each one's track and place on the chain, the parameters it
    /// listed last (asked for again in the background once a couple of seconds old) and its
    /// texts. The project's plug-in devices are looked up once, whatever the number of tracks.
    #[allow(clippy::type_complexity)]
    pub fn lane_plugin_lists(
        &mut self,
        tracks: &[suhina_model::TrackId],
    ) -> Vec<(
        suhina_model::TrackId,
        usize,
        Option<std::sync::Arc<[suhina_plugins::ParamInfo]>>,
        Option<std::sync::Arc<ParamTexts>>,
    )> {
        let mut found = Vec::new();
        for device in suhina_engine::plugin_devices(&self.project) {
            let (Some(track), [index]) = (device.track, device.path.as_slice()) else { continue };
            if !tracks.contains(&track) {
                continue;
            }
            self.plugins.list_params(device.key);
            found.push((track, *index, self.plugins.listed(device.key), self.plugins.texts(device.key)));
        }
        found
    }

    /// The plug-in device at `path` on `track`'s own texts for values it was asked about
    /// ([`Session::ask_plugin_texts_at`], #1205).
    pub fn plugin_texts_at(&self, track: suhina_model::TrackId, path: &[usize]) -> Option<std::sync::Arc<ParamTexts>> {
        self.plugins.texts(plugin_key_at_path(&self.project, track, path)?)
    }

    /// Asks the plug-in device at `path` on `track` in the background for its own texts of
    /// `values` of parameter `id`, for automation lanes to show (#1205).
    pub fn ask_plugin_texts_at(&mut self, track: suhina_model::TrackId, path: &[usize], id: u32, values: &[f64]) {
        if let Some(key) = plugin_key_at_path(&self.project, track, path) {
            self.plugins.ask_texts(key, id, values);
        }
    }

    /// Whether a plug-in's answer to a request for its texts is awaited
    /// ([`Session::ask_plugin_texts_at`]): the window keeps drawing until it comes (#1482).
    pub fn plugin_texts_pending(&self) -> bool {
        self.plugins.texts_pending()
    }

    /// Has the plug-in device at `path` on `track` list its parameters again in the background,
    /// for its generated panel, when its list is a couple of seconds old
    /// ([`rack::Rack::list_params`]).
    pub fn list_plugin_params_at(&mut self, track: suhina_model::TrackId, path: &[usize]) {
        if let Some(key) = plugin_key_at_path(&self.project, track, path) {
            self.plugins.list_params(key);
        }
    }

    pub fn player(&self) -> Option<&Player> {
        self.sync.player.as_ref()
    }

    /// The retained project is still preparing to return to the audio device.
    /// It stays stopped until preparation finishes; this is not a missing device.
    pub fn audio_preparing(&self) -> bool {
        self.sync.suspended.as_ref().is_some_and(Player::reset_pending)
    }

    pub(crate) fn player_mut(&mut self) -> Result<&mut Player, CommandError> {
        let preparing = self.audio_preparing();
        self.sync.player.as_mut().ok_or_else(|| {
            CommandError::new(
                if preparing {
                    "Preparing audio for playback. Please wait, then press Play again."
                } else {
                    "no audio engine is playing this project: choose an available device in Audio settings; headless sessions need audio enabled"
                }
                    .into(),
            )
        })
    }

    /// Opens a project (`.suhina`) or imports a project (`.als`, `.flp`, `.dawproject`). Returns
    /// the session and the importer's warnings. Any other file is refused by its extension.
    /// The NAM devices' files are read here, so the session is ready for the planned audio
    /// before a player is attached.
    ///
    /// The session has no library root ([`Session::set_library_base`]), so a device file the
    /// project names relative to the library does not load. Callers that play or render the
    /// project open it through `Projects` with the root set, as the window, `suhina-cli render`
    /// and `suhina-cli mcp` do; the remaining caller, `suhina-cli plugins check`, only lists the
    /// plug-ins a project uses and runs no device files (#1368).
    pub fn open(path: &Path) -> Result<(Self, Vec<String>), CommandError> {
        Self::open_with_base(path, None)
    }

    /// [`Session::open`] with the library's root the caller knows ([ADR 0036]): the base is
    /// the session's before its first loads, so a device's file state that is a
    /// library-relative path resolves against it at once, and no load runs to be built again
    /// when the base arrives later — a load that ran without it is a parse and, for an IR, a
    /// resample the session's thread spends twice ([`Session::set_library_base`], the review).
    pub fn open_with_base(path: &Path, base: Option<&Path>) -> Result<(Self, Vec<String>), CommandError> {
        Self::open_with_import_samples(path, base, &suhina_media::Trusted::default(), |files| vec![None; files.len()])
    }

    fn open_with_import_samples(
        path: &Path,
        base: Option<&Path>,
        trusted: &suhina_media::Trusted,
        resolve: impl FnOnce(&[String]) -> Vec<Option<PathBuf>>,
    ) -> Result<(Self, Vec<String>), CommandError> {
        let mut imported_media = Vec::new();
        let (project, warnings) = if suhina_project_file::is_project_file(path) {
            let mut project = suhina_project_file::read_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
            suhina_project_file::resolve_faust(&mut project, path.parent().unwrap_or(Path::new(".")));
            (project, Vec::new())
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("flp")) {
            let mut import = suhina_flp::import_file_with_samples(path, trusted, resolve)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            // FL Studio has no scenes: the Launcher gets a new project's empty ones.
            crate::blank::give_empty_scenes(&mut import.project);
            (import.project, import.warnings)
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dawproject")) {
            let import = suhina_dawproject::read_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
            imported_media = import.media;
            let mut project = import.project;
            // DAWproject has no scenes in an arrangement-only package; give it the blank
            // project's, as the other importer without scenes does.
            crate::blank::give_empty_scenes(&mut project);
            (project, import.warnings)
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            // A zipped project opens once it is unpacked into a folder the person chose
            // (`extract_zipped_project`): the window asks where, the CLI takes --extract-to.
            return Err(format!(
                "{}: a zipped project; unpack it first (the window asks where, suhina-cli takes --extract-to)",
                path.display()
            )
            .into());
        } else if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("als")) {
            return Err(format!(
                "{}: Suhina opens a project (.{}) or imports .als, .flp and .dawproject files, not this file",
                path.display(),
                suhina_project_file::EXTENSION
            )
            .into());
        } else {
            let import = suhina_als::read_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
            (import.project, import.warnings)
        };
        let mut session = Self::new(project);
        session.source = Some(path.to_path_buf());
        session.imported_media = imported_media;
        // The extracted files are the identities the clips now carry; an origin lets a native
        // save collect them even when this frontend did not decode audio.
        for media in &session.imported_media {
            session.audio.origins.insert(media.display().to_string(), media.clone());
        }
        session.audio.folder = path.parent().map(Path::to_path_buf);
        if let Some(base) = base {
            session.set_library_base(base.to_path_buf());
        }
        session.sync_device_files();
        Ok((session, warnings))
    }

    /// A new, untitled project made from the template file `path` (any project Suhina opens).
    /// Its audio is still found where the template's is. `base` is the library's root, as
    /// [`Session::open_with_base`] takes it.
    pub fn from_template(path: &Path, base: Option<&Path>) -> Result<(Self, Vec<String>), CommandError> {
        let (mut session, warnings) = Self::open_with_base(path, base)?;
        session.source = None;
        Ok((session, warnings))
    }

    /// Opens a backup (`docs/spec/backups.md` › The offer on start) as an unsaved project tied
    /// to `file`, the project file it is a backup of: saving writes `file`, and the backup is
    /// left as it is. Without `file` (a project never saved) it opens untitled. `base` is the
    /// library's root, as [`Session::open_with_base`] takes it.
    pub fn recover(
        backup: &Path,
        file: Option<&Path>,
        base: Option<&Path>,
    ) -> Result<(Self, Vec<String>), CommandError> {
        if !suhina_project_file::is_project_file(backup) {
            return Err(format!("{} is not a Suhina project", backup.display()).into());
        }
        let (mut session, warnings) = Self::open_with_base(backup, base)?;
        session.source = file.map(Path::to_path_buf);
        // The changes since the project file was saved are in the backup only.
        session.history.changes = 1;
        // ...and the backup holds them, so it is not written again until something changes.
        session.backup.backed_at = 1;
        Ok((session, warnings))
    }

    /// The newest backup of the project written in this run.
    pub fn last_backup(&self) -> Option<&backup::Backup> {
        self.backup.last.as_ref()
    }

    /// The folder the project's relative audio paths start from, as the audio is loaded.
    pub fn audio_folder(&self) -> Option<&Path> {
        self.audio.folder.as_deref()
    }

    /// The media files extracted from an imported DAWproject package, which this session
    /// vouches for reading, beyond what the project folder and the browser's library allow
    /// (`docs/spec/missing-files.md` › Project file boundaries).
    pub fn imported_media(&self) -> &[PathBuf] {
        &self.imported_media
    }

    /// Whether the project changed since it was opened or last saved, by a command or in a
    /// plug-in's editor (noticed as its state is read now and then; see
    /// [`Rack::check_edits`]).
    pub fn has_unsaved_changes(&self) -> bool {
        self.history.changes != self.history.saved_at || self.plugins.edited()
    }

    /// Saves the project as a Suhina project at `path` (`.suhina` is added when it does not end
    /// in it), with the running plug-ins' state as it is now and audio paths written relative to the new
    /// file. The session then belongs to that file, unless `copy` (a template, a backup), which
    /// leaves the session as it was. Returns the path written.
    pub fn save(&mut self, path: &Path, copy: bool) -> Result<PathBuf, CommandError> {
        let mut path = path.to_path_buf();
        if !suhina_project_file::is_project_file(&path) {
            let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
            if name.is_empty() {
                return Err("give the project a file name".into());
            }
            name.push(".");
            name.push(suhina_project_file::EXTENSION);
            path.set_file_name(name);
        }
        let to = path.parent().map_or_else(PathBuf::new, Path::to_path_buf);
        // A package's embedded audio lives in the temporary cache; a native project must name
        // files that last. Collect those files beside the project before it is written.
        if !copy && !self.imported_media.is_empty() {
            crate::relink::collect_imported(self, &to)?;
            self.imported_media.clear();
        }
        let (mut project, states) = self.heard();
        suhina_project_file::rebase_audio(&mut project, &self.audio_from(), &to, &|f, a| self.loaded_path(f, a));
        suhina_project_file::rebase_faust(&mut project, &to);
        suhina_project_file::write_file(&path, &project).map_err(|e| CommandError::new(e.0))?;
        if !copy {
            self.source = Some(path.clone());
            self.history.saved_at = self.history.changes;
            self.plugins.saved(&states);
        }
        Ok(path)
    }

    /// The project as it would be saved into `folder`: with the running plug-ins' state as it
    /// is now ([`Session::project_as_heard`]) and audio paths relative to `folder`.
    pub(crate) fn snapshot(&mut self, folder: &Path) -> Project {
        // The plug-in states last read, not asked for now: asking waited up to a second for a
        // busy plug-in on the window's thread at every backup.
        let states = self.plugins.known_states();
        let mut project = self.with_states(&states);
        suhina_project_file::rebase_audio(&mut project, &self.audio_from(), folder, &|f, a| self.loaded_path(f, a));
        // Faust sources stay absolute in a backup: it lives in another folder, so a relative
        // source would resolve against the wrong one. Saving the project makes it relative.
        project
    }

    /// The folder the project's relative audio paths start from: its audio folder, or the
    /// current one.
    fn audio_from(&self) -> PathBuf {
        match &self.audio.folder {
            Some(folder) => folder.clone(),
            None => std::env::current_dir().unwrap_or_default(),
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    /// A copy of the project with each running plug-in's state as it is now (what its editor
    /// changed since the project was opened), for a save or a render that should play what is
    /// heard (ADR 0006 decision 5). The component state goes into `Device::state` and a VST3
    /// controller's into its extension. Each host process is asked on a thread of its own and
    /// the answers are waited for at most a second, as a save does; a plug-in that is not running
    /// keeps the state it was last given. The open project is not changed: reading a plug-in's
    /// state is neither a change nor an undo step.
    pub fn project_as_heard(&mut self) -> Project {
        self.heard().0
    }

    /// A DAWproject copy taken on the session's thread: the project as heard, its instrument
    /// roles resolved and its audio references checked against the session's trust. [`write`]
    /// packages it, so a window can do the disk work on a worker.
    pub fn prepare_dawproject(&mut self, path: PathBuf) -> Result<PreparedDawproject, CommandError> {
        let mut project = self.project_as_heard();
        // A project imported from another format may not say which plug-ins are instruments
        // (an old `.als` import left them all `false`). DAWproject decides the track's kind
        // from the role, so ask the installed plug-ins before writing it.
        if let Some(env) = self.plugins.env() {
            for channel in &mut project.channels {
                suhina_model::visit_devices_mut(&mut channel.devices, &mut |device| {
                    if !device.instrument
                        && let Some((found, _)) = crate::device_plugin(&env.catalog, device)
                    {
                        device.instrument = crate::is_instrument(found.plugin);
                    }
                });
            }
        }
        // Embed only audio the session would read: resolve every reference with the same trust
        // the playback uses, and leave an untrusted one with no absolute file, so the writer
        // keeps it as an external reference instead of copying bytes out of the project.
        let folder = self.audio_folder().map(Path::to_path_buf).unwrap_or_default();
        let trusted = self.trusted();
        for content in &mut project.contents {
            for lane in &mut content.lanes {
                let suhina_model::LaneData::Audio(region) = &mut lane.data else { continue };
                if region.file.is_empty() {
                    continue;
                }
                // The file playback decoded from wins; only a name with no recorded origin is
                // looked up again with the session's trust.
                let key = region.pool_key().into_owned();
                let found = match self.recorded_origin(&key) {
                    Some(origin) => Some(origin),
                    None => suhina_media::locate(&region.file, region.absolute_file.as_deref(), &folder, trusted),
                };
                region.absolute_file = found.map(|path| path.display().to_string());
            }
        }
        Ok(PreparedDawproject { path, project })
    }

    /// [`Session::project_as_heard`] for a copy of `tracks`: only their plug-ins and those in the
    /// groups among them are asked, so the wait is for what is copied.
    pub(crate) fn project_as_heard_on(&mut self, tracks: &[suhina_model::TrackId]) -> Project {
        let tracks = crate::track_copy::with_their_tracks(&self.project, tracks);
        let keys: Vec<u64> = suhina_engine::plugin_devices(&self.project)
            .iter()
            .filter(|d| d.track.is_some_and(|t| tracks.contains(&t)))
            .map(|d| d.key)
            .collect();
        let states = self.plugins.current_states_of(&keys);
        self.with_states(&states)
    }

    /// [`Session::project_as_heard`], with the plug-in states it holds by device key.
    fn heard(&mut self) -> (Project, std::collections::HashMap<u64, suhina_plugins::SavedState>) {
        let states = self.plugins.current_states();
        (self.with_states(&states), states)
    }

    /// A copy of the project with `states` (by device key) in its plug-in devices.
    pub(crate) fn with_states(&self, states: &std::collections::HashMap<u64, suhina_plugins::SavedState>) -> Project {
        let mut project = self.project.clone();
        for device in suhina_engine::plugin_devices(&project) {
            let Some(state) = states.get(&device.key) else { continue };
            let slot = project
                .channels
                .iter_mut()
                .find(|c| c.id == device.channel)
                .and_then(|c| suhina_model::device_at_mut(&mut c.devices, &device.path));
            if let Some(slot) = slot {
                slot.state = Some(state.data.as_slice().into());
                slot.extensions.0.retain(|e| e.key != "Vst3ControllerState");
                if let Some(controller) = &state.controller {
                    slot.extensions.0.push(suhina_model::Extension {
                        format: "vst3".into(),
                        key: "Vst3ControllerState".into(),
                        data: controller.clone(),
                    });
                }
            }
        }
        project
    }

    pub fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    /// The library file the next undo would change, if any. Agents use this to keep the user's
    /// library files out of their reach, since those steps are refused to them.
    pub fn undo_disk_file(&self) -> Option<&Path> {
        self.history.undo.last()?.disk.first().map(|change| change.path.as_path())
    }

    /// The library file the next redo would change, if any.
    pub fn redo_disk_file(&self) -> Option<&Path> {
        self.history.redo.last()?.disk.first().map(|change| change.path.as_path())
    }

    /// How many steps an undo can go back now, and how many undo steps were ever made: with both,
    /// the window keeps a step of its own beside each of the session's, to bring back with an
    /// undo what a step changed in the view (a range moved onto its copy, #1322). At
    /// [`MAX_UNDO`] the oldest step goes as a new one comes, and the depth stays.
    pub fn undo_steps(&self) -> (usize, u64) {
        (self.history.undo.len(), self.history.made)
    }

    /// Whether every new track gets [`colors::MIDI`] (`true`, Settings › *One color*) or the
    /// MIDI or audio default for its kind (`false`, the default).
    pub fn set_one_new_track_color(&mut self, on: bool) {
        self.one_new_track_color = on;
    }

    /// Whether a new clip takes its track's color (`true`) or the MIDI or audio default.
    pub fn set_new_clips_take_track_color(&mut self, on: bool) {
        self.new_clips_take_track_color = on;
    }

    /// After an edit that adds, removes or moves tracks: every track keeps the color it showed
    /// (#690, #709). A track without a color of its own showed its place's [`colors::LEGACY`]
    /// color, so it is given that color now, before the places shift. A new track gets the MIDI
    /// or audio default for its kind, or [`colors::MIDI`] with *One color*. Part of the same
    /// undo step.
    fn keep_track_colors(&mut self, before: &Project) {
        let order = |p: &Project| p.tracks.iter().map(|t| t.id).collect::<Vec<_>>();
        let was = order(before);
        if was == order(&self.project) {
            return;
        }
        // A track an edit left without a color (an older project set in place) keeps the one it
        // showed.
        for (place, track) in before.tracks.iter().enumerate().filter(|(_, t)| t.color.is_none()) {
            if let Some(now) = self.project.tracks.iter_mut().find(|t| t.id == track.id && t.color.is_none()) {
                now.color = Some(colors::track_color(None, place));
            }
        }
        let one = self.one_new_track_color;
        for track in self.project.tracks.iter_mut() {
            if track.color.is_none() && !was.contains(&track.id) {
                let audio = !one && track.content.audio && !track.content.notes;
                track.color = Some(if audio { colors::AUDIO } else { colors::MIDI });
            }
        }
    }

    /// New content takes the creation default once. Existing clips, shared-content copies
    /// and explicit colors never follow later changes to that default.
    fn color_new_clips(&mut self, before: &Project) {
        let (midi, audio) = (colors::MIDI, colors::AUDIO);
        if self.project.contents.len() == before.contents.len() {
            return;
        }
        let old_contents: std::collections::HashSet<_> = before.contents.iter().map(|content| content.id).collect();
        let old_clips: std::collections::HashSet<_> = before
            .arrangement
            .lanes
            .iter()
            .flat_map(|lane| &lane.clips)
            .chain(
                before.launcher.columns.iter().flat_map(|column| &column.slots).filter_map(|slot| slot.clip.as_ref()),
            )
            .map(|clip| clip.id)
            .collect();
        let new_contents: std::collections::HashMap<_, _> = self
            .project
            .contents
            .iter()
            .filter(|content| !old_contents.contains(&content.id))
            .map(|content| {
                (
                    content.id,
                    if content.lanes.iter().any(|lane| matches!(lane.data, suhina_model::LaneData::Audio(_))) {
                        audio
                    } else {
                        midi
                    },
                )
            })
            .collect();
        let take_track = self.new_clips_take_track_color;
        // The color each track shows, a track saved without one included.
        let track_colors: std::collections::HashMap<_, _> = self
            .project
            .tracks
            .iter()
            .enumerate()
            .map(|(place, track)| (track.id, colors::track_color(track.color, place)))
            .collect();
        let lanes = self.project.arrangement.lanes.iter_mut().flat_map(|lane| {
            let track = lane.track;
            lane.clips.iter_mut().map(move |clip| (track, clip))
        });
        let slots = self.project.launcher.columns.iter_mut().flat_map(|column| {
            let track = column.track;
            column.slots.iter_mut().filter_map(move |slot| slot.clip.as_mut().map(|clip| (Some(track), clip)))
        });
        for (track, clip) in lanes.chain(slots) {
            if clip.color.is_none() && !old_clips.contains(&clip.id) {
                let own = track.and_then(|track| track_colors.get(&track)).copied().filter(|_| take_track);
                clip.color = own.or_else(|| new_contents.get(&clip.content).copied());
            }
        }
    }

    /// Sends the project to the playing engine again if a continued edit could not reach it
    /// (its queue was full). The window calls it every frame, through `Projects::poll_plugins`.
    pub fn catch_up_player(&mut self) {
        if self.sync.behind {
            // A failure that is not the engine being busy would come again every frame, so it
            // stops the retries; the next edit reports it.
            let retry = self.follow_player(None);
            self.sync.behind = retry.as_ref().is_err_and(|lag| lag.transient);
        }
    }

    /// Reads the NAM devices' files into the assets ([docs/spec/nam-amp-and-cab.md]): each
    /// file-backed device's state, once per unique path and only when its file's last write is
    /// newer than what a load saw. A file that fails leaves its message in
    /// `device_asset_notes`, where a panel reads it. The reads run in the session's thread.
    pub fn sync_device_files(&mut self) {
        self.sync_device_files_at(self.device_file_rate());
    }

    fn sync_device_files_at(&mut self, rate: u32) {
        let need = self.device_file_paths();
        // Every read was made at the rate before; a file read at another rate is read again
        // whenever a device next needs it, also one that is not in the project now (an undo
        // brings it back), so nothing retained keeps an IR of the wrong rate.
        let mut changed = false;
        if self.device_files.rate != rate {
            self.device_files.rate = rate;
            if !self.device_files.assets.entries.is_empty() {
                self.device_files.assets.entries.clear();
                changed = true;
            }
            self.device_files.notes.clear();
            self.device_files.modified.clear();
        }
        if need.is_empty() {
            self.device_files.changed |= changed;
            return;
        }
        for (path, kind) in need.iter() {
            // A path the project names is not even looked at unless its audio could be read
            // from there (#617): a network share would be asked for the person's sign-in. A
            // shipped key is no file on the disk and is always read.
            let file = self.resolve_device_file(path);
            if file.is_none() && !path.starts_with("builtin:") {
                self.device_files.modified.remove(path);
                if self.device_files.assets.entries.remove(path.as_str()).is_some()
                    || self.device_files.notes.get(path.as_str()).map(String::as_str) != Some(DEVICE_FILE_OUTSIDE)
                {
                    self.device_files.notes.insert(path.clone(), DEVICE_FILE_OUTSIDE.to_string());
                    changed = true;
                }
                continue;
            }
            let mtime = file.and_then(|file| std::fs::metadata(file).ok()).and_then(|m| m.modified().ok());
            if (self.device_files.assets.entries.contains_key(path.as_str())
                || self.device_files.notes.contains_key(path.as_str()))
                && self.device_files.modified.contains_key(path)
                && self.device_files.modified.get(path).and_then(|seen| *seen) == mtime
            {
                continue;
            }
            let result = self.load_device_file_at(kind, path, rate);
            self.device_files.loads = self.device_files.loads.wrapping_add(1);
            self.device_files.modified.insert(path.clone(), mtime);
            match result {
                Ok(asset) => {
                    self.device_files.assets.set(path.clone(), asset);
                    self.device_files.notes.remove(path.as_str());
                }
                Err(e) => {
                    self.device_files.assets.entries.remove(path.as_str());
                    self.device_files.notes.insert(path.clone(), e);
                }
            }
            changed = true;
        }
        if changed {
            self.device_files.changed = true;
        }
    }

    /// [`Session::sync_device_files`], and a playing engine runs what changed without waiting for
    /// an edit: for a change no edit carries there (a new trust, a file chosen again).
    pub(crate) fn follow_device_files(&mut self) {
        self.sync_device_files();
        if self.device_files.changed && self.sync.player.is_some() {
            // A busy engine catches up on a later frame; any other failure the next edit reports.
            self.sync.behind = self.follow_player(None).is_err_and(|lag| lag.transient);
        }
    }

    /// The files the project's devices name (NAM models and IRs), each once, with the kind of
    /// device that runs it.
    fn device_file_paths(&self) -> HashMap<String, String> {
        let mut need: HashMap<String, String> = HashMap::new();
        // Every track's channel and Main's: a file-backed device on Main loads as one on a track.
        let channels = self
            .project
            .tracks
            .iter()
            .filter_map(|track| track.channel.and_then(|ch| self.project.channel(ch)))
            .chain(self.project.main_channel());
        for channel in channels {
            // Inside a group too: a file-backed device in a group runs its file the same
            // ([ADR 0036] › it), and the sync reads it the same way it reads a top-level one.
            for (_, device) in suhina_model::walk_devices(&channel.devices) {
                if let Some((path, id)) = crate::device_files::named_file(device) {
                    need.insert(path.to_string(), id.to_string());
                }
            }
        }
        // A preset being tried runs its file though the project does not have it.
        if let Some(trial) = &self.preset_trial {
            for (_, device) in
                trial.devices().flat_map(|device| suhina_model::walk_devices(std::slice::from_ref(device)))
            {
                if let Some((path, id)) = crate::device_files::named_file(device) {
                    need.insert(path.to_string(), id.to_string());
                }
            }
        }
        need
    }

    /// The active or suspended player's rate, or 48 kHz until the first output opens.
    fn device_file_rate(&self) -> u32 {
        self.sync.player.as_ref().or(self.sync.suspended.as_ref()).map_or(48_000, Player::sample_rate)
    }

    /// What a file-backed device of `kind` runs for the file at `path`, read by the device
    /// through the registry (a model for the Amp Modeler, an IR for the Cab Loader). The reads run
    /// here, at command or project-load time, never on the audio thread. The registry refuses a
    /// path without the device's extension and this anything but a plain file (a named pipe would
    /// block the session).
    ///
    /// A state's text is what the project carries: a shipped file's `builtin:` key, a
    /// library-relative path ([`ADR 0036`] › it — `Sounds/NAM/…` joins the library's base on
    /// this machine), or an absolute one. A library-relative file the disk does not carry still
    /// runs when the pack carries a file of its name: the project opens on another machine
    /// without the file on disk and renders from the pack. The state keeps the text it was
    /// given; the resolution is what the loads hear. Where a project's stored path may point is
    /// decided first ([`Session::resolve_device_file`]): the extension alone does not keep out a
    /// network share (#617).
    pub(crate) fn load_device_file(
        &self,
        kind: &str,
        path: &str,
    ) -> Result<suhina_device_registry::DeviceAsset, String> {
        self.load_device_file_at(kind, path, self.device_file_rate())
    }

    /// Loads the file a preset names, as `device.add {preset}` does. A preset names its file as
    /// it was saved, and one saved from a file kept in an old default folder (`NAM models/…`,
    /// its name taken in the library, ADR 0036 › 4) names that old place. Once that copy is
    /// gone, the old-folder mapping a project's state goes through would load the library's
    /// other file of that name with no note, so a preset's file is read only where it names
    /// and the add says it is missing instead (#1369).
    pub(crate) fn load_preset_device_file(
        &self,
        kind: &str,
        path: &str,
    ) -> Result<suhina_device_registry::DeviceAsset, String> {
        if self.legacy_device_file(kind, path).is_some()
            && !self.resolve_device_file(path).is_some_and(|file| file.is_file())
        {
            return Err(format!(
                "{path} is gone: the preset names a file in an old default folder, so choose the file again"
            ));
        }
        self.load_device_file(kind, path)
    }

    fn load_device_file_at(
        &self,
        kind: &str,
        path: &str,
        rate: u32,
    ) -> Result<suhina_device_registry::DeviceAsset, String> {
        // A shipped file's key rides the same state slot ([ADR 0036]): `builtin:<device
        // id>/<file name>`, run against the pack's bytes through the device's own loader. A
        // key of another device's pack is refused here, as a path of the wrong extension
        // would be.
        if path.starts_with("builtin:") {
            let Some((packed_id, name)) = suhina_device_registry::builtin_file_key_parts(path) else {
                return Err("a shipped file's key is builtin:<device id>/<file name>".into());
            };
            if packed_id != kind {
                return Err(format!("{kind:?} runs a shipped file of its own kind, not {packed_id:?}"));
            }
            return suhina_device_registry::load_builtin_file(kind, name, rate);
        }
        // A path the project names is read only from where its audio may be (#617).
        let resolved = self.resolve_device_file(path).ok_or_else(|| DEVICE_FILE_OUTSIDE.to_string())?;
        if resolved.is_file() {
            return suhina_device_registry::load_file(kind, &resolved, rate);
        }
        // A project that opened before the library's move carries its file by the old place —
        // the old defaults' folder emptied into the library's device folders at start, and the
        // project's state still names it there ([ADR 0036] › 4). The old form reads the file's
        // new place, so the project keeps its sound across the move.
        if let Some(legacy) = self.legacy_device_file(kind, path)
            && legacy != resolved
            && legacy.is_file()
        {
            return suhina_device_registry::load_file(kind, &legacy, rate);
        }
        // The disk does not carry it; the pack may. A file the state names by the shipped
        // pack's own place rides the executable — the on-disk copy's stand-in, so a project
        // that opened on a machine without the file on disk still renders from the pack
        // ([ADR 0036] › 7). The stand-in is honest only there ([ADR 0036] › 7, the review):
        // the state's last components must name `<library folder>/Suhina/<name>` — a file of
        // the same name in the user's own folder proves nothing about the pack, and it would
        // open elsewhere on the pack's different file with no missing-file note. An absolute
        // path is the file's own, and a missing one is a missing file, not a sound of the
        // same name.
        let shipped = if std::path::Path::new(path).is_absolute() { None } else { Self::pack_file(kind, path) };
        if let Some(packed_name) = shipped {
            return suhina_device_registry::load_builtin_file(kind, packed_name, rate);
        }
        // There but not a plain file (a folder, or a named pipe that would block the session).
        if resolved.exists() {
            return Err(format!("{} is not a file", resolved.display()));
        }
        suhina_device_registry::load_file(kind, &resolved, rate)
    }

    /// The shipped pack's file name a relative state's own place names, when it names the
    /// pack's place: the state's last components must be `<library folder>/Suhina/<name>`
    /// ([ADR 0036] › 7, the review) — a file of the same name in the user's own folder proves
    /// nothing about the pack, and it would open elsewhere on the pack's different file with
    /// no missing-file note. Whether the pack carries the name is [`Session::pack_file`]'s
    /// check.
    pub(crate) fn pack_standin(kind: &str, path: &str) -> Option<String> {
        let library = suhina_device_registry::library_folder(kind)?;
        let mut components = std::path::Path::new(path)
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        let name = components.pop()?;
        let pack = components.pop()?;
        let folder = components.pop()?;
        (pack.eq_ignore_ascii_case(suhina_device_registry::SHIPPED_PACK) && folder.eq_ignore_ascii_case(library))
            .then_some(name)
    }

    /// The shipped pack's file a relative state stands for: its place names the pack's
    /// ([`Session::pack_standin`]) and the pack carries that name. The one rule the load's
    /// stand-in and the state's store share, so the two cannot drift apart (#1369).
    pub(crate) fn pack_file(kind: &str, path: &str) -> Option<&'static str> {
        let name = Self::pack_standin(kind, path)?;
        suhina_device_registry::pack_files(kind)
            .into_iter()
            .map(|(packed, _)| packed)
            .find(|packed| packed.eq_ignore_ascii_case(&name))
    }

    /// The file a state's old-form text points at since the library's move: the old defaults
    /// (`NAM models`, `IRs`) emptied into the library's device folders at start, and a project
    /// that opened before it carries its file by the old place. The old form — the old
    /// folder's name as a relative text, or an absolute path inside the base's old folder —
    /// reads the same tail under the library's device folder, so the project keeps its sound
    /// ([ADR 0036] › 4). `None` when the state is no old form or the device ran no files then.
    fn legacy_device_file(&self, kind: &str, path: &str) -> Option<PathBuf> {
        let old = suhina_device_registry::legacy_folder(kind)?;
        let new = suhina_device_registry::library_folder(kind)?;
        let base = self.library_base()?;
        // Component-wise matching (`Path::strip_prefix`), never a display string: the
        // state's separators are whatever the saving platform wrote, and a string match on
        // `/` would miss every Windows one.
        let given = std::path::Path::new(path);
        let tail: PathBuf = if given.is_absolute() {
            given.strip_prefix(base.join(old)).ok()?.to_path_buf()
        } else {
            given.strip_prefix(old).ok()?.to_path_buf()
        };
        (!tail.as_os_str().is_empty()).then(|| base.join("Sounds").join("NAM").join(new).join(tail))
    }

    /// The file a state's text points at, when it may be read there; `None` for a shipped key,
    /// which is no file on the disk, and for a path the project names where its audio may not be
    /// read from (#617), decided before anything outside those places is looked at. A file the
    /// person chose in this session (`device.setNamFile`) is read as named, wherever it is. The
    /// library's folder is Suhina's own: a path in it, or a relative one its base joins to a file
    /// ([ADR 0036] › 4), is read there. Any other path is the file [`suhina_media::locate`] finds
    /// for audio of that name: in the project's folder (a relative path from there, never from
    /// the working folder) or trusted outside it.
    pub(crate) fn resolve_device_file(&self, path: &str) -> Option<PathBuf> {
        if path.starts_with("builtin:") {
            return None;
        }
        if self.device_files.chosen.contains(path) {
            return Some(PathBuf::from(path));
        }
        let given = std::path::Path::new(path);
        if given.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return None;
        }
        let base = self.library_base();
        if given.is_absolute() {
            if base.is_some_and(|base| given.starts_with(base)) {
                return Some(given.to_path_buf());
            }
            return suhina_media::locate(path, Some(path), &self.audio_from(), &self.audio.trusted);
        }
        if let Some(base) = base
            && base.join(given).is_file()
        {
            return Some(base.join(given));
        }
        if let Some(file) = suhina_media::locate(path, None, &self.audio_from(), &self.audio.trusted) {
            return Some(file);
        }
        // Not on the disk where it may be: the library's place, where the load looks for the
        // move's old form and the pack's stand-in, and reports a missing file.
        Some(base.map_or_else(|| self.audio_from().join(given), |base| base.join(given)))
    }

    /// Lets a playing engine hear the project as it is now, with any audio added to the pool.
    /// The edit stays made if this fails.
    /// `scenes` is the scene inserted or removed since the last update, if that is what changed.
    fn update_player(&mut self, scenes: Option<suhina_engine::SceneShift>) -> Result<(), CommandError> {
        self.follow_player(scenes).map_err(|lag| lag.error)
    }

    /// [`Session::update_player`], keeping whether a failure is the engine being busy (its queue
    /// full, its stretch thread not taking work), which a later try can clear, or one that
    /// will come again until the project changes (a graph that cannot be built).
    fn follow_player(&mut self, scenes: Option<suhina_engine::SceneShift>) -> Result<(), PlayerLag> {
        self.sync_device_files();
        self.drop_stale_freezes();
        self.follow_freezes();
        let Some(player) = self.sync.player.as_mut() else { return Ok(()) };
        if self.audio.changed {
            player.set_audio(std::sync::Arc::new(self.audio.pool.clone()));
            self.audio.changed = false;
        }
        if self.device_files.changed {
            player.set_device_assets(std::sync::Arc::new(self.device_files.assets.clone()));
            self.device_files.changed = false;
        }
        if let Some(frozen) = self.freezes.take_unsent() {
            player.set_frozen(frozen);
        }
        let heard = self.heard_project();
        let heard = heard.as_ref().unwrap_or(&self.project);
        let devices = suhina_engine::plugin_devices(heard);
        let Some(player) = self.sync.player.as_mut() else { return Ok(()) };
        let mut notices = Vec::new();
        self.plugins.sync_player_maps(heard, &devices, player, &mut notices);
        self.plugins.push_notices(notices);
        let updated = player.update_with_scenes(heard, scenes);
        if updated.is_ok() {
            self.plugins.graph_updated();
        }
        updated.map_err(|e| PlayerLag {
            transient: matches!(e, suhina_engine::ControlError::Full(_) | suhina_engine::ControlError::StretchBusy),
            error: CommandError::new(format!("the edit was made, but the playing engine could not follow it: {e}")),
        })
    }

    fn push_undo(&mut self, before: Project) {
        self.push_undo_with_disk(before, Vec::new());
    }

    fn push_undo_with_disk(&mut self, before: Project, disk: Vec<history::DiskChange>) {
        self.history.gesture = None;
        if self.history.undo.len() >= MAX_UNDO {
            self.history.undo.remove(0);
        }
        self.history.undo.push(history::Step { project: before, disk });
        self.history.redo.clear();
        self.history.made = self.history.made.wrapping_add(1);
    }

    fn undo(&mut self) -> Result<bool, CommandError> {
        let Some(previous) = self.history.undo.pop() else { return Ok(false) };
        if let Err(error) = history::apply_disk_changes(&previous.disk, false) {
            self.history.undo.push(previous);
            return Err(CommandError::new(error));
        }
        let history::Step { project: previous_project, disk } = previous;
        let undone = std::mem::replace(&mut self.project, previous_project);
        self.keep_counter(&undone);
        self.keep_view(&undone);
        crate::devices::remember_removed_modulations(self, &undone);
        self.history.redo.push(history::Step { project: undone, disk });
        self.history.changes = self.history.changes.wrapping_add(1);
        // The step may map or unmap parameters: the moves sent back under the old mappings end.
        self.macro_restored.clear();
        Ok(true)
    }

    fn redo(&mut self) -> Result<bool, CommandError> {
        let Some(next) = self.history.redo.pop() else { return Ok(false) };
        if let Err(error) = history::apply_disk_changes(&next.disk, true) {
            self.history.redo.push(next);
            return Err(CommandError::new(error));
        }
        let history::Step { project: next_project, disk } = next;
        let undone = std::mem::replace(&mut self.project, next_project);
        self.keep_counter(&undone);
        self.keep_view(&undone);
        crate::devices::remember_removed_modulations(self, &undone);
        self.history.undo.push(history::Step { project: undone, disk });
        self.history.changes = self.history.changes.wrapping_add(1);
        self.macro_restored.clear();
        Ok(true)
    }

    /// Keeps the id counter of the project an undo or redo stepped away from: an id handed out
    /// before the step stays used, so an object added after an undo never gets the id of the one
    /// the undo took away (ADR 0025).
    fn keep_counter(&mut self, left: &Project) {
        self.project.next_id = self.project.next_id.max(left.next_id);
    }

    /// Keeps the view state of the project an undo or redo stepped away from: the pages the
    /// devices' panels show are no undo step, so stepping through the history never turns them.
    fn keep_view(&mut self, left: &Project) {
        self.project.panel_pages.clone_from(&left.panel_pages);
    }
}

/// The key of the plug-in device at `device` among `track`'s channel's devices.
/// The track and name of the plug-in device whose key is `key`, for the trace.
pub fn plugin_device_name(project: &Project, key: u64) -> Option<String> {
    project.tracks.iter().find_map(|track| {
        let channel = project.channels.iter().find(|c| Some(c.id) == track.channel)?;
        (0..channel.devices.len()).find_map(|index| {
            (plugin_key_at(project, track.id, index) == Some(key))
                .then(|| format!("{} on {}", channel.devices.get(index).map_or("?", |d| d.name.as_str()), track.name))
        })
    })
}

pub(crate) fn plugin_key_at(project: &Project, track: suhina_model::TrackId, device: usize) -> Option<u64> {
    plugin_key_at_path(project, track, &[device])
}

/// The key of the plug-in device at `path` on `track`'s channel, inside device groups too.
pub(crate) fn plugin_key_at_path(project: &Project, track: suhina_model::TrackId, path: &[usize]) -> Option<u64> {
    let channel = project.channel_of_track(track)?.id;
    suhina_engine::plugin_devices(project).into_iter().find(|d| d.channel == channel && d.path == path).map(|d| d.key)
}

fn unknown_command(id: &str) -> CommandError {
    let area = id.split('.').next().unwrap_or_default();
    let similar: Vec<&str> = commands().iter().map(|c| c.id).filter(|c| c.starts_with(area)).collect();
    if similar.is_empty() {
        CommandError::new(format!("unknown command {id}; command.list shows them all"))
    } else {
        CommandError::new(format!("unknown command {id}; did you mean one of: {}", similar.join(", ")))
    }
}

/// What `track` hears while armed, for the engine: its MIDI input, by port id (ADR 0017).
fn live_filter(project: &Project, track: suhina_model::TrackId) -> suhina_engine::LiveFilter {
    use suhina_engine::{LiveFilter, LivePorts};
    use suhina_model::MidiPort;
    let Some(input) = project.track(track).map(|t| &t.midi_input) else {
        return LiveFilter::default();
    };
    let ports = match &input.port {
        MidiPort::All => LivePorts::All,
        MidiPort::Named(name) => LivePorts::One(suhina_engine::port_id(name)),
        MidiPort::Nothing => LivePorts::Nothing,
    };
    LiveFilter { ports, channel: input.channel.and_then(|c| c.checked_sub(1)) }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use suhina_plugins::SavedState;

    use super::*;

    /// Two reads of plug-in device `key` that agree, as the rack makes them now and then.
    fn read_twice(session: &mut Session, key: u64, byte: u8) {
        for _ in 0..2 {
            session.plugins.edits.read(key, &SavedState::from(vec![byte]));
        }
    }

    #[test]
    fn a_change_in_a_plug_ins_editor_is_unsaved_until_the_project_is_saved() {
        let dir = std::env::temp_dir().join(format!("suhina-plugin-edits-{}", std::process::id()));
        let mut session = Session::new(blank_project());
        read_twice(&mut session, 7, 1);
        assert!(!session.has_unsaved_changes(), "the state a plug-in runs with is not a change");

        read_twice(&mut session, 7, 2);
        assert!(session.has_unsaved_changes());
        assert_eq!(session.execute("project.info", &json!({})).unwrap()["unsaved_changes"], true);
        assert!(!session.can_undo(), "an editor tweak is not an undo step");

        // A copy (a template, a backup) is not the project saved.
        let path = dir.join("song.suhina").display().to_string();
        session
            .execute("project.save", &json!({ "path": dir.join("copy").display().to_string(), "copy": true }))
            .unwrap();
        assert!(session.has_unsaved_changes());

        session.execute("project.save", &json!({ "path": path })).unwrap();
        assert!(!session.has_unsaved_changes());
        let _clean = std::fs::remove_dir_all(&dir);
    }
}
