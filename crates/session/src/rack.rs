// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The plug-ins a project runs (ADR 0006): for each plug-in device, the installed plug-in found
//! for it in the catalog, started in a host process with the state the project saved, off the
//! audio thread, and handed to the playing engine; its health watched, and a restart that gets
//! its last state back.
//!
//! The engine only sees each plug-in's audio half ([`Hosted`], a [`PluginProcessor`]); the
//! control half ([`Plugin`]) stays here, on the session's thread. A plug-in that is not
//! installed is *missing*: the device stays in the project with its state untouched, and the
//! engine passes the sound through it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use suhina_engine::{
    AudioPool, DeviceEvent, Followed, Joint, MAX_BLOCK_FRAMES, MAX_BLOCK_PARAMS, ParamEvent, PluginProcessor,
    PluginSlotInfo, Plugins, Sent, model::DeviceKind, plugin_devices,
};
use suhina_model::{Device, Project};
use suhina_plugins::library::{Hosting, group_for};
use suhina_plugins::scan::{Catalog, PluginInfo};
use suhina_plugins::{
    Event, EventKind, Health, Launch, MAX_EVENTS, Placement, Plugin, PluginAudio, PluginError, SavedState,
};

use crate::plugin_edits::PluginEdits;
use crate::{CommandError, Player};

mod catalog;
mod hosted;
mod offline;
mod transport_gate;

pub use self::catalog::*;
pub use self::hosted::*;
pub use self::offline::*;

/// How long starting a plug-in (the host process, loading it, its state) may take. Generous:
/// a plug-in that reads a large sample library as it loads can take half a minute or more
/// without being hung, and the loading dialog shows which plug-ins are still at it.
pub const START_TIMEOUT: Duration = Duration::from_secs(120);
/// How often the session looks whether its plug-ins still run.
const HEALTH_EVERY: Duration = Duration::from_millis(250);
/// How long a plug-in may stay hung (its host leaving blocks unanswered) before the session gives
/// up on it. A hung host that answers again within this time plays on: an emulator that reboots
/// its DSP when its ROM is switched, or that warms up after loading, stalls for a second or two
/// and then keeps up, while `HUNG_AFTER` blocks last only about 21 ms at 32-frame blocks.
const HUNG_GRACE: Duration = Duration::from_secs(5);

/// Whether a plug-in found hung at `now`, its host having answered `answered` blocks so far
/// ([`suhina_plugins::Plugin::answered`]), is still given time to answer again. The first hung
/// look starts [`HUNG_GRACE`], and so does one that finds the host has answered since the last:
/// it recovered and stalled again between two looks. The grace is up once the plug-in has stayed
/// hung that long without a single answer.
fn still_in_grace(hung_since: &mut Option<(Instant, u64)>, answered: u64, now: Instant) -> bool {
    let since = match *hung_since {
        Some((since, seen)) if seen == answered => since,
        _ => {
            *hung_since = Some((now, answered));
            now
        }
    };
    now.saturating_duration_since(since) < HUNG_GRACE
}

/// How often the state of each running plug-in is read, so a restart after a crash gets back
/// what the user set in its editor (ADR 0006, decision 5).
const SAVE_EVERY: Duration = Duration::from_secs(30);
/// How long saving a project waits for its plug-ins to give their state.
const SAVE_WAIT: Duration = Duration::from_secs(1);
/// MIDI controller numbers an all-notes-off is sent as.
/// How long a track's clips must stay put before a plug-in that edits them is loaded again
/// with them, so dragging a clip does not reload it at every step.
const REBIND_AFTER: Duration = Duration::from_millis(750);
const ALL_NOTES_OFF: u8 = 123;
const SUSTAIN: u8 = 64;

/// The host process group a plug-in runs in (`None`: a process of its own).
pub type ProcessGroup = Box<dyn Fn(&PluginInfo) -> Option<String> + Send + Sync>;

/// What the session needs to start plug-ins: the catalog of installed ones, the host
/// executable, and which plug-ins share a host process (ADR 0006, decision 2).
pub struct PluginEnv {
    pub catalog: Catalog,
    pub host: PathBuf,
    /// The process group of a plug-in (`None`: a process of its own).
    pub group: ProcessGroup,
    /// The plug-in (by spec) chosen for a type of preset (`plugin.setPresetPlugin`), by the
    /// type's key.
    pub presets: std::collections::BTreeMap<String, String>,
}

impl PluginEnv {
    /// A guessed newer version may reject or crash on the original's state. Its trial
    /// must not share the process of genuine instances of the replacement.
    fn launch_group(&self, matched: &suhina_plugins::matching::Match<'_>) -> Option<String> {
        if matched.how == suhina_plugins::matching::How::NewerVersion { None } else { (self.group)(matched.plugin) }
    }

    /// `catalog` with plug-ins run by `host`, every instance of one plug-in file in one process
    /// (the default).
    pub fn new(catalog: Catalog, host: PathBuf) -> Self {
        Self {
            catalog,
            host,
            group: Box::new(|plugin| group_for(Hosting::default(), plugin)),
            presets: Default::default(),
        }
    }

    /// The installed plug-in that opens presets of `kind`: the one chosen for them, else the
    /// first of [`Catalog::preset_openers`], where a VST3 comes before a VST2. A program of plain
    /// parameter `values` goes to the VST2 plug-in unless another was chosen: its numbers follow
    /// that plug-in's own list of parameters.
    pub(crate) fn preset_plugin(
        &self,
        kind: suhina_plugins::preset_file::PresetType,
        values: bool,
    ) -> Option<&PluginInfo> {
        let openers = self.catalog.preset_openers(kind);
        self.choose_opener(kind, values, &openers)
    }

    /// Use the same saved choice and fallback when the manager already has the ordered list.
    pub(crate) fn choose_opener<'a>(
        &self,
        kind: suhina_plugins::preset_file::PresetType,
        values: bool,
        openers: &[&'a PluginInfo],
    ) -> Option<&'a PluginInfo> {
        let chosen = self.presets.get(&kind.key());
        openers
            .iter()
            .find(|p| chosen.is_some_and(|spec| p.spec() == *spec))
            .or_else(|| openers.iter().find(|p| values && p.format() == "vst2"))
            .or_else(|| openers.first())
            .copied()
    }

    /// What `library` gives: its catalog without the plug-ins switched off, its host, and how
    /// each plug-in is hosted (its `plugin.setHosting` choice, else one process per plug-in
    /// file).
    pub fn from_library(library: &mut suhina_plugins::library::Library) -> Self {
        let host = library.host().to_path_buf();
        // Plug-ins switched off are neither offered nor loaded.
        let catalog = library.enabled_catalog();
        let chosen: HashMap<String, Hosting> = catalog
            .plugins()
            .map(PluginInfo::spec)
            .collect::<Vec<_>>()
            .into_iter()
            .map(|spec| {
                let hosting = library.hosting(&spec);
                (spec, hosting)
            })
            .filter(|(_, hosting)| *hosting != Hosting::default())
            .collect();
        let group: ProcessGroup =
            Box::new(move |plugin| group_for(chosen.get(&plugin.spec()).copied().unwrap_or_default(), plugin));
        let presets = library.preset_plugins().clone();
        Self { catalog, host, group, presets }
    }
}

/// Where a plug-in device stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginStatus {
    /// Its host process is starting it.
    Loading,
    Running,
    /// No installed plug-in stands for it; it keeps its state and passes the sound through.
    Missing,
    /// Its host process exited or stopped answering; the engine plays on without it until it
    /// is restarted.
    Crashed(String),
    /// It could not be started.
    Failed(String),
}

/// A plug-in device as the trace lists it ([`Rack::loaded`], [`crate::Session::loaded_plugins`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedPlugin {
    /// The installed plug-in's name; empty when none was found for the device.
    pub name: String,
    /// The installed plug-in it runs (format, file and id); empty when none was found.
    pub spec: String,
    /// How the installed plug-in was found for the device (`same`, `same-name`, `newer-version`
    /// and the like, [`suhina_plugins::matching::How::name`]); empty when none was.
    pub found: &'static str,
    /// [`PluginStatus::name`].
    pub status: &'static str,
    /// The host process it runs in; `None` while it starts, is lent to a thread of its own, or
    /// does not run.
    pub process: Option<u32>,
    /// The track or channel its device is on, by name.
    pub place: String,
}

impl PluginStatus {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Running => "running",
            Self::Missing => "missing",
            Self::Crashed(_) => "crashed",
            Self::Failed(_) => "failed",
        }
    }

    /// Why it crashed or failed.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Crashed(why) | Self::Failed(why) => Some(why),
            _ => None,
        }
    }
}

/// One plug-in device's running plug-in, as the session sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginReport {
    pub status: PluginStatus,
    /// The installed plug-in that stands for it: name, vendor, how it was found.
    pub plugin: Option<(String, String, &'static str)>,
    pub instrument: bool,
    /// Frames of delay it reported.
    pub latency: u32,
    pub editor_open: bool,
    /// The open editor is embedded in the device panel of the session's window (rather than
    /// in a window of its own), and the size of its inside in pixels, as the host last said.
    pub editor_embedded: Option<(u32, u32)>,
    /// Blocks the engine gave it since it started, and how many it did not answer in time
    /// (the chain went on without it for that block).
    pub blocks: u32,
    pub late_blocks: u32,
    /// The longest a block's round trip took, in microseconds.
    pub longest_us: u32,
    /// Blocks that came with no time left before the deadline (an earlier plug-in used it).
    pub no_time: u32,
    /// The longest and the average time the plug-in itself took to process a block, in
    /// microseconds, as its host measured it (#1262).
    pub longest_process_us: u32,
    pub average_process_us: u32,
    /// Why it runs with its own defaults, when it did not take the saved state.
    pub state_refused: Option<String>,
    /// It is bound to an ARA document of its track's audio clips (ADR 0033), so its editor
    /// edits them.
    pub ara: bool,
    /// Its plug-in edits clips over ARA: the scan marked it, or a host found it to; its panel
    /// offers to make it a clip host (`device.setAra`).
    pub can_edit_clips: bool,
    /// Its parameters as it last listed them, for its generated panel (#679); `None` until it
    /// has, or while it does not run.
    pub params: Option<Arc<[suhina_plugins::ParamInfo]>>,
}

/// How far a project's plug-ins have got with starting, for a dialog while they load.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginProgress {
    /// Plug-ins that are installed and should run.
    pub total: usize,
    pub ready: usize,
    /// The names of those still starting.
    pub loading: Vec<String>,
    /// Plug-in devices with no installed plug-in.
    pub missing: usize,
    /// The names of those that could not start or crashed.
    pub failed: Vec<String>,
}

/// A key for a rack's shared ARA documents, unique in this process
/// ([`suhina_plugins::protocol::AraDocument::document`]).
fn next_ara_document() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    format!("{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// The state the project saved for `device`, with a VST3 controller's own state.
fn saved_state(device: &Device) -> Option<SavedState> {
    let controller = device.extensions.0.iter().find(|e| e.key == "Vst3ControllerState").map(|e| e.data.clone());
    device.state.as_deref().map(|data| SavedState { data: data.to_vec(), controller })
}

/// A plug-in started off the session's thread.
struct Started {
    key: u64,
    /// Which start of the device this answers; an older one is dropped.
    generation: u64,
    result: Result<(Plugin, PluginAudio, Option<String>), String>,
    /// Its state read just after it started, for later reads to be compared with (a plug-in may
    /// report a state it was given in a form of its own). On a failed restart this carries the
    /// control half's cached state for the next attempt, without recording a fresh read.
    first_state: Option<SavedState>,
    /// Its parameters listed just after it started, on the same thread, so the engine knows
    /// which hold their lanes' values without the control half being lent out for it later (#1205); `None`
    /// when it did not answer.
    listed: Option<Vec<suhina_plugins::ParamInfo>>,
}

/// A superseded start can own a control connection whose destructor waits for an
/// unload (or a sibling still loading). Never run that destructor on the UI thread.
fn retire_started<T: Send + 'static>(started: T) {
    let _detached = std::thread::Builder::new().name("suhina-plugin-retire".into()).spawn(move || drop(started));
}

/// What a plug-in's control half did on a thread of its own, coming back.
enum Done {
    Opened(Result<(u32, u32), String>),
    Closed(Result<(), String>),
    /// A preset file was handed to its editor's window ([`Rack::hand_file`]).
    FileHanded(Result<(), String>),
    /// Its state was read (now and then, for a restart, and to notice changes made in its
    /// editor); `None` when it did not answer.
    Saved(Option<SavedState>),
    /// It was stopped; its last state, for when it starts again.
    Stopped(Option<SavedState>),
    /// Its ARA document was brought in line with its track's clips.
    AraUpdated(Result<(), String>),
    /// Its parameters were listed for its generated panel; `None` when it did not answer.
    Listed(Option<Vec<suhina_plugins::ParamInfo>>),
    /// It gave its texts for values of a parameter (#1205): the parameter, the values asked
    /// about and the texts, `None` when it did not answer.
    Texts(u32, Vec<f64>, Option<Vec<String>>),
    /// The edits of a clip carried to another track were stored ([`Carry`], by its number).
    AraExported(u64, Result<(String, Vec<u8>), String>),
    /// They were given to the other track's plug-in, or not yet.
    AraImported(u64, Result<(), String>),
}

/// How often a shown plug-in's parameters are listed again, for its generated panel to follow
/// changes made in its own editor.
const LIST_EVERY: Duration = Duration::from_secs(2);

/// How long a listing for the panel waits for the host. It lends out the plug-in's control half
/// meanwhile, so it must not wait for as long as the start-up timeout does: a host that stops
/// answering would keep restarts and health checks away for minutes.
const LIST_TIMEOUT: Duration = Duration::from_secs(2);
/// The message a caller gets while a plug-in is refreshing its parameters in the background.
const LISTING_BACKGROUND: &str =
    "the plug-in is listing its parameters in the background; try again when it has answered";
/// How long a frozen track's host may take to start just to list its parameters for an explicit
/// mapping edit when no cached listing exists after reopening the project.
const LIST_START_TIMEOUT: Duration = Duration::from_secs(10);

/// A plug-in's own texts for values of its parameters (#1205): by parameter id and the value's
/// bits, the text it gave (empty where it gave none, so it is not asked again). Shared with the
/// window and filled in place as the plug-in answers, so an answer neither copies the texts nor
/// makes the window build its lanes' parameters again.
pub type ParamTexts = std::sync::Mutex<std::collections::HashMap<(u32, u64), String>>;

/// How often a plug-in is asked for texts at most: a point dragged or a value under the pointer
/// asks about a new value every frame, and each request lends out the plug-in's control half.
const TEXTS_EVERY: Duration = Duration::from_millis(100);

/// How long a plug-in that did not answer a request for texts is left alone before it is asked
/// again; meanwhile the values show as numbers.
const TEXTS_AGAIN: Duration = Duration::from_secs(30);

/// The texts of `texts`, locked; a poisoned lock is taken as it is.
fn texts_of(texts: &ParamTexts) -> std::sync::MutexGuard<'_, std::collections::HashMap<(u32, u64), String>> {
    texts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Most texts kept for one plug-in; past this the texts are forgotten and asked for again.
const MAX_TEXTS: usize = 8192;

/// Most parameters of one plug-in waiting in line for their texts.
const MAX_TEXTS_WAITING: usize = 64;

/// The ids of a parameter list's parameters whose lanes hold each value until the next point
/// (a switch, a list of choices: [`suhina_plugins::ParamInfo::holds`], #1482), as
/// [`Instance::steps`] keeps them. A knob listed with steps is not one of them.
fn steps(list: &[suhina_plugins::ParamInfo]) -> std::sync::Arc<[u32]> {
    list.iter().filter(|p| p.holds()).map(|p| p.id).collect()
}

/// The step of each parameter of a list that moves in steps without holding (a knob listed
/// with steps, #1482), by id, as [`Instance::step_sizes`] keeps them.
fn step_sizes(list: &[suhina_plugins::ParamInfo]) -> Vec<(u32, f64)> {
    list.iter()
        .filter(|p| p.steps > 1 && !p.holds())
        .filter_map(|p| {
            let step = (p.max - p.min).abs() / f64::from(p.steps);
            (step.is_finite() && step > 0.0).then_some((p.id, step))
        })
        .collect()
}

/// The distance between two values of each stepped parameter of a list (`steps` of them across
/// its range), by id, as [`Instance::grids`] keeps them.
fn grids(list: &[suhina_plugins::ParamInfo]) -> Vec<(u32, f64)> {
    list.iter()
        .filter(|p| p.steps >= 1)
        .filter_map(|p| {
            let grid = (p.max - p.min).abs() / f64::from(p.steps);
            (grid.is_finite() && grid > 0.0).then_some((p.id, grid))
        })
        .collect()
}

/// A parameter list's ids and ranges (lowest, highest), as [`Instance::ranges`] keeps them.
fn ranges(list: &[suhina_plugins::ParamInfo]) -> Vec<(u32, f64, f64)> {
    list.iter().map(|p| (p.id, p.min.min(p.max), p.max.max(p.min))).collect()
}

/// A parameter list's shapes and listed values, for the engine's LFO modulation and its live
/// values. Parameters whose range is not a finite interval are left out.
fn param_info(list: &[suhina_plugins::ParamInfo]) -> std::sync::Arc<[suhina_engine::PluginParamInfo]> {
    list.iter()
        .filter(|p| p.min.is_finite() && p.max.is_finite() && p.min < p.max)
        .filter(|p| p.default.is_finite() && p.value.is_finite())
        .filter(|p| !p.hidden && !p.read_only && !p.holds())
        .map(|p| suhina_engine::PluginParamInfo {
            id: p.id,
            min: p.min,
            max: p.max,
            default: p.default,
            value: p.value,
        })
        .collect()
}

/// Like [`param_info`], keeping the first listed value of each parameter that an enabled
/// automation lane or a modulation mapping drives as its stable base fallback; a fresh listing
/// updates every other parameter's base (a preset change or a manual edit reaches it).
fn merged_param_info(
    previous: Option<&[suhina_engine::PluginParamInfo]>,
    list: &[suhina_plugins::ParamInfo],
    driven: &HashSet<u32>,
) -> std::sync::Arc<[suhina_engine::PluginParamInfo]> {
    let fresh = param_info(list);
    let Some(previous) = previous else { return fresh };
    let mut known: HashMap<u32, f64> = HashMap::with_capacity(previous.len());
    for old in previous {
        known.entry(old.id).or_insert(old.value);
    }
    fresh
        .iter()
        .map(|param| {
            let value = if driven.contains(&param.id) {
                known.get(&param.id).copied().unwrap_or(param.value)
            } else {
                param.value
            };
            suhina_engine::PluginParamInfo { value, ..*param }
        })
        .collect()
}

/// The parameters of the plug-in `device` driven by an enabled automation lane or a modulation
/// mapping: their live listed values are effective values, not a base to refresh.
fn driven_params_of(project: &Project, device: &Device, out: &mut HashSet<u32>) {
    for lane in &device.automation {
        if lane.enabled
            && !lane.points.is_empty()
            && let Some(id) = suhina_engine::param_id(&lane.param)
        {
            out.insert(id);
        }
    }
    for mapping in &project.modulations {
        if mapping.target == device.id
            && let Some(id) = suhina_engine::param_id(&mapping.param)
        {
            out.insert(id);
        }
    }
}

fn device_of_key(project: &Project, key: u64) -> Option<&Device> {
    let found = plugin_devices(project).into_iter().find(|d| d.key == key)?;
    project
        .channels
        .iter()
        .find(|channel| channel.id == found.channel)
        .and_then(|channel| suhina_model::device_at(&channel.devices, &found.path))
}

/// The driven parameters of one plug-in device, from the across-project question `project`.
fn driven_param_set(project: &Project, key: u64) -> HashSet<u32> {
    let mut driven = HashSet::new();
    if let Some(device) = device_of_key(project, key) {
        driven_params_of(project, device, &mut driven);
    }
    driven
}

/// The driven parameters of every plug-in device in `project`, by channel key, for a full sync.
fn driven_param_map(project: &Project, devices: &[suhina_engine::PluginDevice]) -> HashMap<u64, HashSet<u32>> {
    let mut map = HashMap::with_capacity(devices.len());
    for found in devices {
        let mut driven = HashSet::new();
        if let Some(device) = project
            .channels
            .iter()
            .find(|channel| channel.id == found.channel)
            .and_then(|channel| suhina_model::device_at(&channel.devices, &found.path))
        {
            driven_params_of(project, device, &mut driven);
        }
        map.insert(found.key, driven);
    }
    map
}

/// How long a clip's edits wait for the other track's plug-in to run with the clip.
const CARRY_FOR: Duration = Duration::from_secs(60);

/// A clip's ARA edits on their way from one track's plug-in to another's (ADR 0033 step 6): a
/// clip moved or copied there with its edits kept. Stored from the first (`from_key`) at once,
/// then given to the plug-in that edits clips on `to_track` once it runs with the clip.
pub(crate) struct Carry {
    pub(crate) number: u64,
    pub(crate) from_key: u64,
    pub(crate) to_track: suhina_model::TrackId,
    /// The modifications' persistent ids there and here (`content-<id>`), the source's (the
    /// pool key), and the clip's region here (`clip-<id>`), which says the clip has arrived.
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) source: String,
    pub(crate) region: String,
    pub(crate) archive: Option<(String, Vec<u8>)>,
    /// Out to a plug-in now (stored or given): nothing more is asked until it answers.
    pub(crate) busy: bool,
    pub(crate) since: Instant,
}

/// A control half back from a thread, or (stopped) only what it left.
struct Returned {
    key: u64,
    generation: u64,
    control: Option<Plugin>,
    done: Done,
}

/// One state-read round of [`Rack::gather_states`], tracked independently of the live
/// instances: a project's stop while a read is out takes the instances with it, and the
/// round's answers, its fallbacks, the not-answered's names and its completion outlive them.
struct StateGather {
    /// The keys the reads were lent to.
    out: Vec<u64>,
    /// The keys asked for whose control half was out at the launch (a plug-in's editor
    /// closing): their reads go out when the control comes back, and the deadline settles
    /// them with their fallback when it never does.
    deferred: Vec<u64>,
    /// The ones whose answer came back ([`Rack::take_returned`]).
    back: std::collections::HashSet<u64>,
    /// The answers themselves.
    states: HashMap<u64, SavedState>,
    /// What each asked plug-in's state stood at, at the launch: the fallback of the ones
    /// that do not answer.
    fallback: HashMap<u64, SavedState>,
    /// Each asked plug-in's name, as it stood at the launch: the not-answered's report
    /// names it, even after its instance is gone.
    names: HashMap<u64, String>,
}

/// What of an instance's imported parameters its last listing lacked: the parameters, their
/// lanes for the engine, and their ids and names for the notice.
struct Unmatched {
    parameters: Vec<catalog::ImportedParam>,
    lanes: Arc<[suhina_engine::HeldLane]>,
    noticed: Arc<[(u32, String)]>,
}

/// What changed between two plug-in parameter maps for the engine's graphs: nothing, listed
/// values only on unmapped parameters, or graph input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParamMapDiff {
    Same,
    ValuesOnly,
    Graph,
}

/// Identifies one plug-in mapping request: its source LFO, resolved slot and target parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MappingKey {
    pub(crate) source: suhina_model::DeviceId,
    pub(crate) slot: u8,
    pub(crate) param: u32,
}

/// A pending fresh parameter listing requested to write the base of one plug-in target's
/// modulation mapping. Only the host read started for this exact request may answer it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MappingListing {
    token: u64,
    mapping: MappingKey,
    ready: bool,
}

struct Instance {
    status: PluginStatus,
    plugin: Option<(String, String, &'static str)>,
    /// The plug-in it runs ([`PluginInfo::spec`](suhina_plugins::scan::PluginInfo::spec)), empty
    /// before one is found.
    spec: String,
    parameter_identity_matches: bool,
    /// The imported lanes' parameters to look for in a plug-in that stands in.
    imported: Vec<catalog::ImportedParam>,
    /// The `ParameterIds` extension bytes `imported` was read from, when the device has imported
    /// lanes, so a timeline edit that renews their marks (or an undo that restores them) refreshes
    /// `imported` too.
    imported_from: Option<Vec<u8>>,
    /// Those of them its last list does not have; `None` until compared with it
    /// ([`Rack::held_map`]).
    unmatched: Option<Unmatched>,
    info: PluginSlotInfo,
    /// `None` while it starts, or while a thread of its own talks to it.
    control: Option<Plugin>,
    /// The engine plays its track's file instead ([`Rack::rest`]), so its processor goes with the
    /// graph that had it: it stops then, and starts anew if its track is wanted again.
    leaving: bool,
    /// Last completed state read, retained while the control half is on a worker.
    last_state: Option<SavedState>,
    generation: u64,
    state_refused: Option<String>,
    /// Whether its editor is open, as last known.
    editor_open: bool,
    /// The track whose clips it edits, for an ARA plug-in; and how far its analysis of them has
    /// come, 0 to 1, while it runs ([`Rack::ara_activity`]).
    track: Option<suhina_model::TrackId>,
    ara_progress: Option<f32>,
    ara_revision: u64,
    param_revision: u64,
    /// How the editor was opened: embedded in the session's window, or in a window of its
    /// own. Set when it is asked to open, so a placement that comes while it opens is kept.
    editor_embedded: bool,
    /// The size of the open editor's inside in pixels, as last known.
    editor_size: Option<(u32, u32)>,
    /// Where the window wants the embedded editor, and what the host was last told.
    placement_wanted: Option<Placement>,
    placement_sent: Option<Placement>,
    /// Sends the embedded editor's placement and size even while the control half is lent out
    /// (an ARA edit, an editor opening), so the editor never lags behind the window.
    placer: Option<suhina_plugins::EditorPlacer>,
    /// Takes what the user moved in the plug-in's editor while the control half is lent out
    /// (a listing of its parameters, a value's text asked for), so its lane follows the editor
    /// without a pause (#1205). Taken from the control half every time it is lent.
    edits: Option<suhina_plugins::EditWatch>,
    /// An editor asked open (`true`) or closed while the control half was out: done when it is
    /// back, rather than refused as busy.
    editor_wanted: Option<bool>,
    /// The room in pixels the window has for its embedded editor, where the editor is asked to
    /// fit it (an ARA editor in the clip's place), and what the host was last asked.
    fit_wanted: Option<(u32, u32)>,
    fit_sent: Option<(u32, u32)>,
    /// The title the editor's own window opens with, the last one known.
    editor_title: Option<String>,
    /// What the title bar of the editor's own window should say, and what the host was last told.
    title_wanted: Option<String>,
    title_sent: Option<String>,
    /// The editor is being closed to open again the other way (the embedding setting changed).
    reopen_editor: bool,
    /// An embedded editor cannot open on this system (macOS: a view of the host's process
    /// cannot attach to another process's window), so editors open in a window of their own
    /// instead, whatever the setting says.
    force_floating: bool,
    /// How it keeps up with the engine, while its audio half runs there.
    counts: Option<Arc<BlockCounts>>,
    /// Its audio half while the engine has no room for it: the engine's queue to the audio
    /// thread was full when it started, so it waits here and is handed over at a later sync
    /// ([`Rack::send_waiting`], #1831).
    unsent: Option<Box<dyn suhina_engine::PluginProcessor>>,
    /// Since when its host has been hung, while it is, and how many blocks it had answered then
    /// ([`still_in_grace`]).
    hung_since: Option<(Instant, u64)>,
    /// Its parameters' ids and ranges (lowest, highest), once listed ([`Rack::params`]).
    ranges: Option<Vec<(u32, f64, f64)>>,
    /// Its parameter shapes and listed values, once listed, for the engine's modulation.
    param_info: Option<std::sync::Arc<[suhina_engine::PluginParamInfo]>>,
    /// The ids of its parameters that hold (a switch, a list of choices), once listed: the
    /// engine holds their lanes' values until the next point, as the lanes draw them (#1205,
    /// #1482).
    steps: Option<std::sync::Arc<[u32]>>,
    /// The step of each parameter that moves along its lanes' lines in steps (one listed with
    /// steps that does not hold), by id, once listed: a report that far from what a lane sent is
    /// still the lane's own value, rounded onto a step by the plug-in (#1482).
    step_sizes: Option<Vec<(u32, f64)>>,
    /// The distance between two values of each stepped parameter (a switch, a list, a knob listed
    /// with steps), by id, once listed: what a value set on it rounds to.
    grids: Option<Vec<(u32, f64)>>,
    /// Its parameters as last listed in the background for its generated panel, and when.
    listed: Option<(Arc<[suhina_plugins::ParamInfo]>, Instant)>,
    /// A background parameter listing is under way.
    listing: bool,
    /// The mapping request token the listing under way was started for, when it is a mapping
    /// read; panel reads leave it `None`.
    listing_mapping: Option<u64>,
    /// The pending fresh mapping listing request, if any.
    mapping_listing: Option<MappingListing>,
    /// The token of the latest fresh mapping listing request on this instance.
    next_mapping_request: u64,
    /// Its texts for the values automation lanes show (#1205), and whether a request for more
    /// is under way.
    texts: Arc<ParamTexts>,
    texting: bool,
    /// The parameters whose texts are wanted and not asked for yet, each with the values last
    /// wanted, in the order they are asked for: one asked is wanted again behind the others, so
    /// two automated parameters of one plug-in both get their texts (#1482).
    texts_waiting: Vec<(u32, Vec<f64>)>,
    /// When it may be asked for texts again ([`TEXTS_EVERY`], [`TEXTS_AGAIN`]).
    texts_next: Option<Instant>,
    /// When the last listing for the panel ended, answered or not; a plug-in that refuses to
    /// list is asked as seldom as one that answers.
    list_tried: Option<Instant>,
    /// For a plug-in that edits clips (ADR 0033): its track's clips as it was loaded with them.
    ara_layout: Option<crate::ara::Layout>,
    /// The audio sources of the ARA document it was loaded with, kept for as long as it runs;
    /// empty without a document.
    /// By audio pool key; a file's samples go there once and stay while it runs.
    ara_sources: Vec<(String, suhina_plugins::AudioSource)>,
    /// Since when its track's clips differ from its layout, for a plug-in loaded without a
    /// document (its track had no audio clips): it is loaded again with them once they have
    /// stayed put for [`REBIND_AFTER`]. One bound to a document is updated at once instead.
    ara_changed: Option<Instant>,
    /// An update of its document failed: it is loaded again with the clips instead.
    ara_failed: bool,
    /// Its ARA editor was taken out of the window to float in one of its own ([`Rack::set_ara_floating`]);
    /// otherwise an ARA plug-in's editor opens embedded whatever the embedding setting says.
    ara_float: bool,
    /// The region its ARA editor was last told is selected (`None`: not told yet).
    ara_selection_sent: Option<Option<String>>,
}

impl Instance {
    /// Makes it generation `generation`, starting again in a fresh host process ([`Rack::restart`]):
    /// what was the old process's goes with it.
    fn restarted(&mut self, generation: u64) {
        self.generation = generation;
        self.status = PluginStatus::Loading;
        // An audio half still waiting for the engine.
        self.unsent = None;
        // A hang: the new process gets a grace of its own.
        self.hung_since = None;
        // The parameters: the new process may list others, and its panel waits for its own list.
        self.listed = None;
        self.unmatched = None;
        self.listing = false;
        self.listing_mapping = None;
        self.mapping_listing = None;
        self.next_mapping_request = 0;
        self.list_tried = None;
    }

    /// Makes the next mapping or panel listing refresh its parameters first, discarding any
    /// pending or ready mapping listing answer.
    fn mark_listing_stale(&mut self) {
        self.list_tried = None;
        self.mapping_listing = None;
    }

    /// Whether its parameters are to be listed again for the panel: it runs, no listing is under
    /// way and the last one, answered or not, ended [`LIST_EVERY`] ago or never.
    fn list_due(&self, now: Instant) -> bool {
        self.status == PluginStatus::Running
            && !self.listing
            && self.list_tried.is_none_or(|at| now.saturating_duration_since(at) >= LIST_EVERY)
    }

    /// A background listing ended at `now` with `list`, or with nothing when the plug-in did not
    /// answer in time; the old list stays then. Only an answer to the pending mapping request's
    /// own read can mark that request ready; a panel read or a superseded mapping read never does.
    fn list_done(&mut self, list: Option<Vec<suhina_plugins::ParamInfo>>, now: Instant, driven: &HashSet<u32>) {
        let was_listing = self.listing;
        self.listing = false;
        self.list_tried = Some(now);
        let mapping_read = self.listing_mapping.take();
        let mut usable = true;
        if let Some(token) = mapping_read {
            match &mut self.mapping_listing {
                Some(request) if request.token == token => request.ready = list.is_some(),
                _ => usable = false,
            }
        } else if !was_listing && let Some(request) = self.mapping_listing.as_mut() {
            // No background read was recorded as under way, so this reply belongs to the
            // pending request rather than to a panel read that started earlier.
            request.ready = list.is_some();
        }
        if usable && let Some(list) = list {
            self.keep_list(list, now, driven);
        }
    }

    /// The list it gave, from the panel's listing or from one a command asked for
    /// ([`Rack::params`]): the values keep their ranges and steps, the panel shows it, and the
    /// imported lanes of parameters it does not have wait for a later one (#1810).
    fn keep_list(&mut self, list: Vec<suhina_plugins::ParamInfo>, now: Instant, driven: &HashSet<u32>) {
        self.ranges = Some(ranges(&list));
        self.param_info = Some(merged_param_info(self.param_info.as_deref(), &list, driven));
        self.steps = Some(steps(&list));
        self.step_sizes = Some(step_sizes(&list));
        self.grids = Some(grids(&list));
        self.listed = Some((list.into(), now));
        self.unmatched = None;
    }

    /// A request for texts of `values` of parameter `id` ended with `texts`, or with nothing when
    /// the plug-in did not answer: the values without a text keep an empty one, so they are not
    /// asked about again.
    fn texts_done(&mut self, id: u32, values: &[f64], texts: Option<Vec<String>>) {
        self.texting = false;
        // No answer: asked again a while later, the values meanwhile shown as numbers.
        let Some(texts) = texts else {
            self.texts_next = Some(Instant::now() + TEXTS_AGAIN);
            return;
        };
        let mut kept = texts_of(&self.texts);
        if kept.len().saturating_add(values.len()) > MAX_TEXTS {
            kept.clear();
        }
        for (at, value) in values.iter().enumerate() {
            kept.insert((id, value.to_bits()), texts.get(at).cloned().unwrap_or_default());
        }
    }

    /// Parameter `id` wants the texts of `values` it was not given yet (none: it wants none):
    /// it keeps its place in line, or goes to the back of it.
    fn wait_texts(&mut self, id: u32, values: Vec<f64>) {
        match self.texts_waiting.iter().position(|(i, _)| *i == id) {
            Some(at) if values.is_empty() => {
                self.texts_waiting.remove(at);
            }
            Some(at) => {
                if let Some(waiting) = self.texts_waiting.get_mut(at) {
                    waiting.1 = values;
                }
            }
            None if !values.is_empty() && self.texts_waiting.len() < MAX_TEXTS_WAITING => {
                self.texts_waiting.push((id, values));
            }
            None => {}
        }
    }

    /// The parameter first in line for texts and its values the plug-in has not named since,
    /// taken out of the line; parameters whose values were all named meanwhile leave it.
    fn next_texts(&mut self) -> Option<(u32, Vec<f64>)> {
        while !self.texts_waiting.is_empty() {
            let (id, values) = self.texts_waiting.remove(0);
            let known = texts_of(&self.texts);
            let values: Vec<f64> = values.into_iter().filter(|v| !known.contains_key(&(id, v.to_bits()))).collect();
            if !values.is_empty() {
                return Some((id, values));
            }
        }
        None
    }

    /// The request for texts to send at `now`, taken out of the line, when one may be sent: it
    /// runs, no request is under way and the last was [`TEXTS_EVERY`] ago (or [`TEXTS_AGAIN`]
    /// after one it did not answer). The caller sends it when its control half is in.
    fn take_request(&mut self, now: Instant) -> Option<(u32, Vec<f64>)> {
        if self.status != PluginStatus::Running || self.texting || self.texts_next.is_some_and(|next| now < next) {
            return None;
        }
        self.next_texts()
    }

    /// A request for texts went out at `now`.
    fn sent_texts(&mut self, now: Instant) {
        self.texting = true;
        self.texts_next = Some(now + TEXTS_EVERY);
    }

    fn new(status: PluginStatus, plugin: Option<(String, String, &'static str)>, generation: u64) -> Self {
        Self {
            status,
            plugin,
            spec: String::new(),
            parameter_identity_matches: true,
            imported: Vec::new(),
            imported_from: None,
            unmatched: None,
            info: PluginSlotInfo::default(),
            ranges: None,
            param_info: None,
            steps: None,
            step_sizes: None,
            grids: None,
            listed: None,
            listing: false,
            listing_mapping: None,
            mapping_listing: None,
            next_mapping_request: 0,
            texts: Arc::default(),
            texting: false,
            texts_waiting: Vec::new(),
            texts_next: None,
            list_tried: None,
            control: None,
            leaving: false,
            last_state: None,
            generation,
            state_refused: None,
            editor_open: false,
            track: None,
            ara_progress: None,
            ara_revision: 0,
            param_revision: 0,
            editor_embedded: false,
            editor_size: None,
            placement_wanted: None,
            placement_sent: None,
            placer: None,
            edits: None,
            editor_wanted: None,
            fit_wanted: None,
            fit_sent: None,
            editor_title: None,
            title_wanted: None,
            title_sent: None,
            reopen_editor: false,
            force_floating: false,
            counts: None,
            unsent: None,
            hung_since: None,
            ara_layout: None,
            ara_sources: Vec::new(),
            ara_changed: None,
            ara_failed: false,
            ara_float: false,
            ara_selection_sent: None,
        }
    }

    /// The sender of the embedded editor's placement, taken from the control half the first time
    /// it is here; kept while the control half is lent out.
    fn placer(&mut self) -> Option<&suhina_plugins::EditorPlacer> {
        if self.placer.is_none() {
            self.placer = self.control.as_mut().and_then(suhina_plugins::Plugin::placer);
        }
        self.placer.as_ref()
    }

    /// Sends the embedded editor its placement now; `false` when it could not be sent (the
    /// host gone: the placer is let go, and taken again from the next control half).
    fn send_placement(&mut self, placement: Placement) -> bool {
        let Some(placer) = self.placer() else {
            suhina_plugins::trace!("placement waits (no placer): {placement:?}");
            return false;
        };
        let sent = placer.place(placement);
        suhina_plugins::trace!("placement sent {sent}: {placement:?}");
        if !sent {
            self.placer = None;
        }
        sent
    }

    /// Asks the embedded editor to take `fit` pixels now, as [`Instance::send_placement`].
    fn send_fit(&mut self, (width, height): (u32, u32)) -> bool {
        let Some(placer) = self.placer() else { return false };
        let sent = placer.fit(width, height);
        if !sent {
            self.placer = None;
        }
        sent
    }

    /// Tells the editor's window its title now, as [`Instance::send_placement`].
    fn send_title(&mut self, title: &str) -> bool {
        let Some(placer) = self.placer() else { return false };
        let sent = placer.title(title);
        if !sent {
            self.placer = None;
        }
        sent
    }

    /// The editor is closed (or gone with its process).
    fn editor_gone(&mut self) {
        self.title_wanted = None;
        self.title_sent = None;
        self.editor_open = false;
        self.editor_size = None;
        self.placement_wanted = None;
        self.placement_sent = None;
        self.fit_wanted = None;
        self.fit_sent = None;
    }
}

/// The last parameter metadata a stopped plug-in (a resting frozen track's) listed, so mapping
/// edits and parameter lists still know its parameters without starting its host.
#[derive(Clone)]
struct CachedListing {
    listed: Arc<[suhina_plugins::ParamInfo]>,
    param_info: Arc<[suhina_engine::PluginParamInfo]>,
}

/// A resting frozen-track plug-in's kept listing with each parameter's value taken from its
/// stable base when the list has one, so a modulated effective value listed at freeze time is
/// not recorded as the parameter's base when mapping it later.
fn stable_listing(cached: &CachedListing) -> Vec<suhina_plugins::ParamInfo> {
    let mut list = cached.listed.to_vec();
    for param in &mut list {
        if let Some(stable) = cached.param_info.iter().find(|info| info.id == param.id) {
            param.value = stable.value;
        }
    }
    list
}

/// What a background listing probe's answer is sent back on.
struct ProbedListing {
    key: u64,
    result: Result<CachedListing, String>,
}

/// The plug-ins one project runs, while it plays.
pub struct Rack {
    env: Option<std::sync::Arc<PluginEnv>>,
    sample_rate: u32,
    instances: HashMap<u64, Instance>,
    /// The state reads an export gathers with ([`Rack::gather_states`]): a round tracked
    /// independently of the live instances, so a project's stop while a read is out — the
    /// read's answer, its fallback and the round's completion — is not lost with them.
    state_gather: Option<StateGather>,
    /// The last state of plug-ins that were stopped (a device removed, the project no longer
    /// playing), so they come back as they were.
    kept: HashMap<u64, SavedState>,
    /// The tracks whose plug-ins rest, their files playing instead ([`Rack::rest`]), and the ones
    /// whose plug-ins are not started yet.
    frozen: (Vec<suhina_model::TrackId>, Vec<suhina_model::TrackId>),
    /// The plug-in devices on the first, by key.
    resting: std::collections::HashSet<u64>,
    sender: Sender<Started>,
    receiver: Receiver<Started>,
    /// Background listing probes for resting frozen-track plug-ins, their answers and the keys
    /// whose probes are still running.
    probe_sender: Sender<ProbedListing>,
    probes: Receiver<ProbedListing>,
    probing: std::collections::HashSet<u64>,
    /// The last failure of each resting plug-in's background listing probe, by key, so a failed
    /// host is reported rather than started again on every retry.
    probe_failures: HashMap<u64, String>,
    next_generation: u64,
    checked: Instant,
    /// Deadline and read rounds left for a nonblocking quit check.
    edit_check: Option<(Instant, u8)>,
    saved: Instant,
    /// How often running plug-ins' states are read: [`SAVE_EVERY`], shorter in tests.
    save_every: Duration,
    /// The window editors open over (owned by it), when the session runs in one.
    owner: Option<u64>,
    /// Editors open embedded in that window's device panel rather than in windows of their own.
    embed: bool,
    returned_sender: Sender<Returned>,
    returned: Receiver<Returned>,
    /// What happened while the project was saved, for the next [`Rack::sync`] to tell.
    notices: Vec<String>,
    /// The states read compared with the ones last saved: changes made in plug-in editors.
    pub(crate) edits: PluginEdits,
    /// Plug-ins that edit clips, stopped to be loaded again with their track's new clips: each
    /// starts again once its state is back ([`Rack::follow_clips`]).
    rebinding: std::collections::HashSet<u64>,
    /// Of those, the ones whose editor was open: it opens again once the plug-in runs.
    reopen_after_rebind: std::collections::HashSet<u64>,
    /// Preset files only the plug-in itself reads, by plug-in device key: each is handed to the
    /// editor's window once that is open ([`Rack::hand_file`]).
    files: HashMap<u64, PathBuf>,
    /// The key of the ARA documents this rack's plug-ins share in their host processes: one a
    /// plug-in per project, each track a region sequence of it ([`suhina_plugins::protocol::AraDocument::document`]).
    ara_document: String,
    /// The plug-ins (by spec) a host found to support ARA when they loaded although the catalog
    /// did not say so (a scan that missed it). It only says what they can do: a device of one
    /// stays an insert unless it is a clip host ([`crate::ara::binds_clips`]). Taken by
    /// [`Rack::take_ara_learned`] for the catalog.
    ara_plugins: std::collections::HashSet<String>,
    ara_learned: Vec<String>,
    /// Counts changes to the catalog environment and the learned ARA plug-ins, so the window
    /// can cache the ARA plug-in list until they change.
    ara_plugins_revision: u64,
    /// The plug-ins (by spec) `clip.setAra` made a clip host although neither the catalog nor a
    /// host says they support ARA (`Session::ara_plugin`'s Melodyne): their devices keep the mark
    /// until a host answers, by loading one or refusing it ([`crate::clip_ara::drop_false_hosts`]).
    ara_awaited: std::collections::HashSet<String>,
    /// The region each plug-in that edits clips should show as selected (`clip-<id>`), by
    /// plug-in device key; told to it whenever it runs ([`Rack::select_ara`]).
    ara_selection: HashMap<u64, Option<String>>,
    /// The notes ARA plug-ins found in the clips they edit, by clip (#720); none for a plug-in
    /// that is bypassed or not running.
    ara_notes: HashMap<suhina_model::ClipId, crate::ara::ClipNotes>,
    /// Of those, the clips whose plug-in is bypassed: kept, not shown (ADR 0033).
    ara_notes_hidden: std::collections::HashSet<suhina_model::ClipId>,
    /// The last listing of plug-ins whose host is not running (a resting frozen track's), by
    /// device key, for parameter metadata while the plug-in is unloaded.
    resting_listings: HashMap<u64, CachedListing>,
    /// Parameters of each running plug-in device driven by an enabled automation lane or a
    /// modulation mapping, whose fresh listed values must not replace the stable base.
    driven: HashMap<u64, HashSet<u32>>,
    /// Clips' edits on their way to another track's plug-in ([`Rack::carry`]).
    carries: Vec<Carry>,
    next_carry: u64,
    /// The engine was too busy to take the last graph built for a change here: it is sent again.
    graph_due: bool,
    /// The last graph update for a change here failed: wait for a graph update to succeed before
    /// handing over any audio half waiting to play.
    graph_stale: bool,
    /// The unmatched parameter ids and names of each running plug-in device the last notice
    /// named, so a notice follows each change of the policy and is not given again when only a
    /// lane's mark moved with inserted time.
    held_told: HashMap<u64, Arc<[(u32, String)]>>,
    /// The one plug-in device this rack starts, when it is limited to one ([`Rack::only`]).
    only: Option<u64>,
}

impl Default for Rack {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        let (probe_sender, probes) = mpsc::channel();
        let (returned_sender, returned) = mpsc::channel();
        Self {
            returned_sender,
            returned,
            notices: Vec::new(),
            env: None,
            sample_rate: 0,
            instances: HashMap::new(),
            state_gather: None,
            kept: HashMap::new(),
            frozen: Default::default(),
            resting: std::collections::HashSet::new(),
            sender,
            receiver,
            probe_sender,
            probes,
            probing: std::collections::HashSet::new(),
            probe_failures: HashMap::new(),
            next_generation: 0,
            checked: Instant::now(),
            edit_check: None,
            saved: Instant::now(),
            save_every: SAVE_EVERY,
            owner: None,
            embed: false,
            edits: PluginEdits::default(),
            rebinding: std::collections::HashSet::new(),
            reopen_after_rebind: std::collections::HashSet::new(),
            files: HashMap::new(),
            ara_selection: HashMap::new(),
            ara_notes: HashMap::new(),
            ara_notes_hidden: std::collections::HashSet::new(),
            resting_listings: HashMap::new(),
            driven: HashMap::new(),
            ara_document: next_ara_document(),
            ara_plugins: std::collections::HashSet::new(),
            ara_awaited: std::collections::HashSet::new(),
            ara_learned: Vec::new(),
            ara_plugins_revision: 0,
            carries: Vec::new(),
            next_carry: 0,
            graph_due: false,
            graph_stale: false,
            held_told: Default::default(),
            only: None,
        }
    }
}

impl Rack {
    /// Lets the session start the project's plug-ins: the catalog to find them in and how to
    /// host them (ADR 0006). Without it plug-in devices pass the sound through.
    pub fn set_env(&mut self, env: std::sync::Arc<PluginEnv>) {
        if self.env.as_ref().is_some_and(|old| std::sync::Arc::ptr_eq(old, &env)) {
            return;
        }
        self.instances.retain(|_, i| !matches!(i.status, PluginStatus::Missing | PluginStatus::Failed(_)));
        self.env = Some(env);
        self.ara_plugins_revision = self.ara_plugins_revision.wrapping_add(1);
    }

    /// Changes whenever the catalog environment or the plug-ins known to edit clips changes.
    pub fn ara_plugins_revision(&self) -> u64 {
        self.ara_plugins_revision
    }

    /// The plug-ins (by spec) found to edit clips over ARA since the last call although the
    /// catalog did not say so .
    pub fn take_ara_learned(&mut self) -> Vec<String> {
        std::mem::take(&mut self.ara_learned)
    }

    /// Whether a host found the plug-in `spec` to edit clips over ARA in this session, the
    /// catalog maybe not saying so yet.
    pub(crate) fn found_to_edit_clips(&self, spec: &str) -> bool {
        self.ara_plugins.contains(spec) && self.env.as_ref().is_none_or(|env| env.catalog.ara_enabled(spec))
    }

    /// Whether the plug-in `spec` edits clips over ARA: the catalog marks it, or a host found it
    /// to (ADR 0033).
    fn can_edit_clips(&self, spec: &str) -> bool {
        self.found_to_edit_clips(spec)
            || self.env.as_ref().is_some_and(|env| env.catalog.plugins().any(|p| p.ara && p.spec() == spec))
    }

    /// Notes that a device of the plug-in `spec` was made a clip host before anything said it
    /// supports ARA: it keeps the mark until a host answers ([`Rack::awaits_ara`]).
    pub(crate) fn await_ara(&mut self, spec: String) {
        self.ara_awaited.insert(spec);
    }

    /// Whether the plug-in `spec` was made a clip host and no host has answered for it yet.
    pub(crate) fn awaits_ara(&self, spec: &str) -> bool {
        self.ara_awaited.contains(spec)
    }

    pub fn env(&self) -> Option<&PluginEnv> {
        self.env.as_deref()
    }

    /// The environment as a handle ([`std::sync::Arc`]) a worker thread holds while it renders
    /// an export off the window's.
    pub fn env_handle(&self) -> Option<std::sync::Arc<PluginEnv>> {
        self.env.clone()
    }

    /// The state of every plug-in device as it is now, by key, for saving the project. Each
    /// running plug-in is asked on a thread of its own and the answers are waited for at most
    /// [`SAVE_WAIT`], so a host process busy with something else (an editor opening over the
    /// window) cannot hold the window: one that has not answered by then gives the state it last
    /// gave, and a stopped one the state it left.
    pub(crate) fn current_states(&mut self) -> HashMap<u64, SavedState> {
        self.read_states();
        self.known_states()
    }

    /// [`Rack::current_states`], asking only the plug-ins `keys`; the others give what they last
    /// gave, so a busy host elsewhere in the project does not hold the window up.
    pub(crate) fn current_states_of(&mut self, keys: &[u64]) -> HashMap<u64, SavedState> {
        self.read_states_until(Instant::now() + SAVE_WAIT, Some(keys));
        self.known_states()
    }

    /// The parameter ranges of the plug-in `key` (`id`, `min`, `max`) as if a list had answered
    /// them; macro tests use it without a host.
    #[cfg(test)]
    pub(crate) fn set_ranges_for_test(&mut self, key: u64, ranges: Vec<(u32, f64, f64)>) {
        let instance = self.instances.entry(key).or_insert_with(|| Instance::new(PluginStatus::Missing, None, 0));
        instance.ranges = Some(ranges);
    }

    /// A state for the plug-in `key` as if a read had answered it; group preset tests use it
    /// without a host.
    #[cfg(test)]
    pub(crate) fn set_state_for_test(&mut self, key: u64, state: SavedState) {
        self.kept.insert(key, state);
    }

    /// The plug-ins' states as last read (every [`SAVE_EVERY`] and at each save), without asking
    /// them now: for a backup, which must not hold the window up while a busy plug-in answers.
    pub(crate) fn known_states(&self) -> HashMap<u64, SavedState> {
        let mut states = self.kept.clone();
        // A frozen track's file was rendered with the states in the project.
        states.retain(|key, _| !self.resting.contains(key));
        for (key, instance) in &self.instances {
            if let Some(state) = instance.control.as_ref().and_then(Plugin::last_state).or(instance.last_state.as_ref())
            {
                states.insert(*key, state.clone());
            }
        }
        states
    }

    /// The plug-in running as the device `key`, for the trace's list of loaded plug-ins: its
    /// name, the installed plug-in it runs, how that one was found for the device, its status and
    /// the host process it is in. `None` when the rack has no instance for the device (a project
    /// that does not play, a frozen track). Never waits for a host.
    pub fn loaded(&self, key: u64) -> Option<LoadedPlugin> {
        let instance = self.instances.get(&key)?;
        let (name, found) = match &instance.plugin {
            Some((name, _, found)) => (name.clone(), *found),
            None => (String::new(), ""),
        };
        Some(LoadedPlugin {
            name,
            spec: instance.spec.clone(),
            found,
            status: instance.status.name(),
            process: instance.control.as_ref().and_then(Plugin::host_process),
            place: String::new(),
        })
    }

    /// How many copies of plug-in states the rack holds and their bytes together, for the trace's
    /// memory breakdown: the ones kept for stopped plug-ins, each instance's last read, and the
    /// one its control half keeps for a restart. Each is a buffer of its own.
    pub fn state_bytes(&self) -> (usize, u64) {
        let bytes = |state: &SavedState| (state.data.len() + state.controller.as_ref().map_or(0, Vec::len)) as u64;
        let held = self.kept.values().chain(self.instances.values().flat_map(|instance| {
            instance.last_state.iter().chain(instance.control.as_ref().and_then(Plugin::last_state))
        }));
        held.fold((0, 0), |(count, total), state| (count + 1, total + bytes(state)))
    }

    /// Asks every running plug-in for its state, each on a thread of its own, and waits for the
    /// answers: at most [`SAVE_WAIT`] in all, with the time it takes a plug-in lent out for
    /// something else (a read just after it started) to come back first.
    fn read_states(&mut self) {
        self.read_states_until(Instant::now() + SAVE_WAIT, None);
    }

    /// Concurrent reads share a deadline, including control halves already lent out.
    fn read_states_until(&mut self, deadline: Instant, only: Option<&[u64]>) {
        let mut notices = Vec::new();
        let lent = |rack: &Self, keys: Option<&[u64]>| {
            rack.instances.iter().any(|(key, i)| {
                i.control.is_none() && keys.map_or(i.status == PluginStatus::Running, |keys| keys.contains(key))
            })
        };
        while lent(self, only) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
            self.take_returned(&mut notices);
        }
        let running: Vec<u64> = self
            .instances
            .iter()
            .filter(|(k, i)| i.control.is_some() && only.is_none_or(|only| only.contains(k)))
            .map(|(k, _)| *k)
            .collect();
        let asked: Vec<u64> = running.into_iter().filter(|key| self.lend(*key, read_state).is_ok()).collect();
        while lent(self, Some(&asked)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
            self.take_returned(&mut notices);
        }
        // A host that did not answer in time keeps the state it last gave; the save, render or
        // export that waited says so, so a change made in its editor may not be in it.
        let unanswered = self.instances.iter().filter(|(key, i)| asked.contains(key) && i.control.is_none()).count();
        if unanswered > 0 {
            notices.push(format!(
                "{unanswered} plug-in{} did not answer in time; the settings read are the last ones they gave",
                if unanswered == 1 { "" } else { "s" }
            ));
        }
        self.notices.extend(notices);
    }

    /// Reads the running plug-ins' states now, so a change made in a plug-in's editor since
    /// the last read shows in [`crate::Session::has_unsaved_changes`]: before asking whether to save
    /// on close or quit. Waits at most one second for plug-ins that do not answer.
    pub fn check_edits(&mut self) {
        while !self.poll_edits() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Drops a check [`Rack::poll_edits`] has begun, so the next poll starts a fresh one: both
    /// reads and a new second. For a check the window paused (a dialog held it): its second may
    /// have passed meanwhile, and going on would end it on states read before the pause.
    pub fn restart_edit_check(&mut self) {
        self.edit_check = None;
    }

    /// Advances a two-read check of all running plug-ins without waiting. Call each frame
    /// until true before deciding whether to offer saving; processing and MIDI count too.
    /// All rounds share one second, after which the last known states are used.
    pub fn poll_edits(&mut self) -> bool {
        let mut notices = Vec::new();
        self.take_returned(&mut notices);
        self.notices.extend(notices);
        let (deadline, rounds) = *self.edit_check.get_or_insert((Instant::now() + SAVE_WAIT, 2));
        if Instant::now() >= deadline {
            self.edit_check = None;
            return true;
        }
        if self.instances.values().any(|i| i.status == PluginStatus::Running && i.control.is_none()) {
            return false;
        }
        if rounds == 0 || self.instances.is_empty() {
            self.edit_check = None;
            return true;
        }
        let keys: Vec<u64> = self.instances.iter().filter(|(_, i)| i.control.is_some()).map(|(k, _)| *k).collect();
        for key in keys {
            let _busy = self.lend(key, read_state);
        }
        self.edit_check = Some((deadline, rounds - 1));
        false
    }

    /// The state reads an export gathers with, never waiting on the caller's thread: the
    /// caller runs this once per frame and its frames carry the answers, with `deadline`
    /// bounding the round the way a save's [`SAVE_WAIT`] does. `true` settles, and the states
    /// then stand where [`Rack::known_states`] reads them.
    ///
    /// The machine: while a control half is out for another reason (an editor opening, a
    /// track's ARA work), the reads wait for it, as a save's wait does; once lent, the reads
    /// wait for their answers; and past the deadline, whatever came in stands, the
    /// not-answered saying so in the notices. A frame's pumping never sleeps.
    pub(crate) fn gather_states(&mut self, deadline: Instant) -> bool {
        let mut notices = Vec::new();
        // Replies must see the active ledger. Taking the round first loses answers
        // consumed here, particularly after a tab switch removed the live instances.
        self.take_returned(&mut notices);
        // Our own reads, in flight: settled when their answers are all in — counted from the
        // round itself, not from the instances, which a project's stop takes with it.
        let mut round = self.state_gather.take();
        let mut settled = Option::<Vec<(u64, SavedState)>>::None;
        if let Some(gather) = round.as_mut() {
            // The deferred reads whose control half came back go out now, while the deadline
            // still leaves them room to be answered.
            if Instant::now() < deadline {
                let lendable: Vec<u64> = gather
                    .deferred
                    .iter()
                    .filter(|key| self.instances.get(*key).is_some_and(|i| i.control.is_some()))
                    .copied()
                    .collect();
                for key in &lendable {
                    if self.lend(*key, read_state).is_ok() {
                        gather.out.push(*key);
                    }
                }
                gather.deferred.retain(|key| !lendable.contains(key));
            }
            // The round's own count: out and not back, plus the deferred that never went.
            let pending = gather.out.iter().filter(|key| !gather.back.contains(*key)).count() + gather.deferred.len();
            if pending == 0 || Instant::now() >= deadline {
                // What came in stands; the not-answered say so by name, and their states at
                // the launch stand for them, as a save's wait does.
                for key in gather.out.iter().filter(|key| !gather.back.contains(*key)).chain(&gather.deferred) {
                    let name = gather.names.get(key).map(String::as_str).unwrap_or("a plug-in");
                    notices.push(format!("{name} did not answer in time; the settings read are the last ones it gave"));
                }
                for key in gather.back.iter().filter(|key| !gather.states.contains_key(*key)) {
                    let name = gather.names.get(key).map(String::as_str).unwrap_or("a plug-in");
                    notices.push(format!(
                        "{name}: reading its settings failed; the settings read are the last ones it gave"
                    ));
                }
                settled = Some(
                    gather
                        .out
                        .iter()
                        .chain(&gather.deferred)
                        .filter_map(|key| {
                            gather.states.get(key).or_else(|| gather.fallback.get(key)).map(|s| (*key, s.clone()))
                        })
                        .collect(),
                );
            }
        }
        if let Some(states) = settled {
            self.notices.extend(std::mem::take(&mut notices));
            for (key, state) in states {
                self.kept.insert(key, state);
            }
            return true;
        }
        if round.is_some() {
            // The round is not settled yet: its answers come on later frames.
            self.notices.extend(std::mem::take(&mut notices));
            self.state_gather = round;
            return false;
        }
        self.notices.extend(std::mem::take(&mut notices));
        // The reads go out at the first call, whatever may be holding a control half; the
        // round defers those and answers for them later. A plug-in still starting is asked
        // for the same way: its read goes out when it runs, within the round's own deadline.
        let known = self.known_states();
        let running: Vec<u64> = self
            .instances
            .iter()
            .filter(|(_, i)| matches!(i.status, PluginStatus::Running | PluginStatus::Loading))
            .map(|(k, _)| *k)
            .collect();
        if running.is_empty() {
            // Nothing running: the states stand as they are.
            return true;
        }
        let (mut lendable, deferred): (Vec<u64>, Vec<u64>) =
            running.into_iter().partition(|key| self.instances.get(key).is_some_and(|i| i.control.is_some()));
        let out: Vec<u64> = lendable.drain(..).filter(|key| self.lend(*key, read_state).is_ok()).collect();
        self.notices.extend(std::mem::take(&mut notices));
        if out.is_empty() && deferred.is_empty() {
            // No thread to ask on, and nothing that runs: the states stand as they are.
            return true;
        }
        let asked: std::collections::HashSet<u64> = out.iter().chain(&deferred).copied().collect();
        self.state_gather = Some(StateGather {
            names: asked
                .iter()
                .filter_map(|key| self.instances.get(key).and_then(|i| i.plugin.as_ref().map(|p| (*key, p.0.clone()))))
                .collect(),
            fallback: asked.iter().filter_map(|key| known.get(key).map(|s| (*key, s.clone()))).collect(),
            out,
            deferred,
            back: std::collections::HashSet::new(),
            states: HashMap::new(),
        });
        false
    }

    /// Cancels the gather's round, what came in standing where it is: a cancelled export's
    /// late replies change nothing, and the next export gathers its own round.
    pub(crate) fn cancel_gather(&mut self) {
        self.state_gather = None;
    }

    /// Whether a caller already owns the export preparation round.
    pub(crate) fn gathering(&self) -> bool {
        self.state_gather.is_some()
    }

    /// Transfers preparation notices to the export result so an inactive tab cannot hide them.
    pub(crate) fn take_export_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// Whether a plug-in's state changed since the project was last saved or opened, without
    /// a change to the project itself (a setting made in the plug-in's editor).
    pub(crate) fn edited(&self) -> bool {
        self.edits.changed()
    }

    /// The project was saved with `states` (from [`Rack::current_states`]).
    pub(crate) fn saved(&mut self, states: &HashMap<u64, SavedState>) {
        self.edits.saved(states);
    }

    /// Stops every plug-in, keeping each one's last state for when it starts again. The host
    /// processes are told on threads of their own, so this never waits for them.
    pub fn stop_all(&mut self) {
        let instances: Vec<(u64, Instance)> = self.instances.drain().collect();
        for (key, instance) in instances {
            if self.resting.contains(&key) {
                self.remember_listing(key, &instance);
            } else {
                self.resting_listings.remove(&key);
            }
            if let Some(control) = instance.control {
                self.stop(key, control);
            }
        }
    }

    /// Keeps an instance's last parameter listing when its host stops, so a resting frozen
    /// track's plug-in parameters stay available to `lfo.map`, `lfo.list` and the parameter list.
    fn remember_listing(&mut self, key: u64, instance: &Instance) {
        let Some((listed, _)) = &instance.listed else { return };
        let param_info = instance.param_info.clone().unwrap_or_else(|| param_info(listed));
        self.resting_listings.insert(key, CachedListing { listed: Arc::clone(listed), param_info });
    }

    /// The output has acknowledged reconfiguration of the retained audio processors.
    /// Prevent the next sync from replacing their still-live control halves.
    pub(crate) fn retain_at_rate(&mut self, sample_rate: u32) {
        if self.sample_rate == sample_rate {
            return;
        }
        self.sample_rate = sample_rate;
        // A start still in flight has no processor in the returned renderer and therefore
        // was not reconfigured. Retire its old-generation result and start it at the new rate.
        self.instances.retain(|_, instance| !matches!(instance.status, PluginStatus::Loading));
        // Neither has one whose audio half still waits here for the engine's queue
        // ([`Rack::send_waiting`]): it stops, and starts at the new rate once its state is back.
        let waiting: Vec<u64> =
            self.instances.iter().filter(|(_, i)| i.unsent.is_some()).map(|(key, _)| *key).collect();
        for key in waiting {
            self.restart_with_state(key);
        }
    }

    /// Takes plug-in `key` out, to be started again by [`Rack::sync`] once its last state is back
    /// (`rebinding`): it is stopped here, or, while its control half is lent out (a state read,
    /// an editor), when that comes back, since [`Rack::take_returned`] stops one whose instance is
    /// gone. Either way the stop's state reaches `kept` before the new start reads it. An open
    /// editor opens again with it.
    fn restart_with_state(&mut self, key: u64) {
        let Some(instance) = self.instances.remove(&key) else { return };
        if self.resting.contains(&key) {
            self.remember_listing(key, &instance);
        } else {
            self.resting_listings.remove(&key);
        }
        // A save before the stop worker returns must not fall back to an older project state.
        if let Some(state) = instance.control.as_ref().and_then(Plugin::last_state).or(instance.last_state.as_ref()) {
            self.kept.insert(key, state.clone());
        }
        if instance.editor_open {
            self.reopen_after_rebind.insert(key);
        }
        // A plug-in that runs has its control half here or lent out, and its stop brings the
        // state; one with none at all brings nothing, so its start waits for nothing.
        if instance.control.is_some() || instance.status == PluginStatus::Running {
            self.rebinding.insert(key);
        }
        if let Some(control) = instance.control {
            self.stop(key, control);
        }
    }

    /// Reads `control`'s last state and lets it go, on a thread of its own; the state comes
    /// back to be kept for when the device's plug-in starts again.
    fn stop(&self, key: u64, mut control: Plugin) {
        let sender = self.returned_sender.clone();
        suhina_plugins::trace!("rack stops key {key}");
        let _detached = std::thread::Builder::new().name("suhina-plugin-stop".into()).spawn(move || {
            let state = (control.health() == Health::Running).then(|| control.save_state().ok()).flatten();
            suhina_plugins::trace!("rack stop key {key}: state {}", state.is_some());
            drop(control);
            suhina_plugins::trace!("rack stop key {key}: let go");
            let _gone = sender.send(Returned { key, generation: 0, control: None, done: Done::Stopped(state) });
        });
    }

    /// Lends the control half of plug-in device `key` to a thread of its own for `work`, so
    /// the session's thread never waits for a host process (one busy loading a sibling, or
    /// making an editor's window that waits for the session's own window). It comes back
    /// through [`Rack::take_returned`].
    fn lend(&mut self, key: u64, work: impl FnOnce(&mut Plugin) -> Done + Send + 'static) -> Result<(), CommandError> {
        let instance = self.instances.get_mut(&key).ok_or("the device's plug-in is not running")?;
        let mut control = instance.control.take().ok_or("the plug-in is busy; try again in a moment")?;
        instance.edits = Some(control.edit_watch());
        let (sender, generation) = (self.returned_sender.clone(), instance.generation);
        let spawned = std::thread::Builder::new().name("suhina-plugin-control".into()).spawn(move || {
            let done = work(&mut control);
            let _gone = sender.send(Returned { key, generation, control: Some(control), done });
        });
        spawned.map(|_| ()).map_err(|e| CommandError::new(format!("no thread to talk to the plug-in on: {e}")))
    }

    /// Takes back control halves lent out, and the states of stopped plug-ins.
    fn take_returned(&mut self, notices: &mut Vec<String>) {
        while let Ok(returned) = self.returned.try_recv() {
            let Returned { key, generation, control, done } = returned;
            // An export's gather keeps the reads' answers where they land, whether the
            // instances are still in or were stopped out from under the reads.
            if let Done::Saved(state) = &done
                && let Some(gather) = self.state_gather.as_mut()
                && gather.out.contains(&key)
            {
                gather.back.insert(key);
                if let Some(state) = state {
                    gather.states.insert(key, state.clone());
                }
            }
            if let Done::Stopped(state) = done {
                // A plug-in loaded again with new clips starts with this state.
                self.rebinding.remove(&key);
                if let Some(state) = state {
                    if !self.resting.contains(&key) {
                        self.edits.read(key, &state);
                    }
                    self.kept.insert(key, state);
                }
                continue;
            }
            // A clip's edits on their way: stored, or given to the other track's plug-in.
            match &done {
                Done::AraExported(number, result) => self.exported(*number, result.clone(), notices),
                Done::AraImported(number, result) => self.imported(*number, result.clone(), notices),
                _ => {}
            }
            let Some(control) = control else { continue };
            let driven = self.driven.get(&key).cloned().unwrap_or_default();
            let mut reopen = false;
            let mut fall_back = false;
            match self.instances.get_mut(&key).filter(|i| i.generation == generation && i.control.is_none()) {
                Some(instance) => {
                    let name = instance.plugin.as_ref().map_or_else(String::new, |p| p.0.clone());
                    match done {
                        Done::Opened(Ok(size)) => {
                            instance.editor_open = true;
                            instance.editor_size = Some(size);
                            // The editor may load a preset without parameter reports: list again
                            // before a mapping trusts the cache.
                            instance.mark_listing_stale();
                        }
                        Done::Opened(Err(why)) => {
                            // Some systems cannot show an editor inside this window's process
                            // (macOS): a window of its own still can. One fall back to it, so
                            // the default setting works everywhere.
                            if instance.editor_embedded && !instance.force_floating {
                                instance.force_floating = true;
                                instance.editor_gone();
                                fall_back = true;
                            } else {
                                notices.push(format!("{name}: its editor did not open ({why})"));
                                self.files.remove(&key);
                            }
                        }
                        Done::Closed(result) => {
                            instance.editor_gone();
                            // The editor may have loaded a preset without reporting its parameters:
                            // make the next mapping or panel listing refresh them first.
                            instance.mark_listing_stale();
                            reopen = std::mem::take(&mut instance.reopen_editor);
                            if let Err(why) = result {
                                notices.push(format!("{name}: its editor did not close ({why})"));
                            }
                        }
                        Done::FileHanded(Ok(())) => {}
                        Done::FileHanded(Err(why)) => {
                            notices.push(format!("{name}: the preset was not loaded ({why})"));
                        }
                        Done::AraUpdated(Ok(())) | Done::AraExported(..) | Done::AraImported(..) => {}
                        Done::AraUpdated(Err(why)) => {
                            notices.push(format!(
                                "{name}: its clips could not be updated ({why}); it loads again with them"
                            ));
                            instance.ara_failed = true;
                        }
                        Done::Listed(list) => instance.list_done(list, Instant::now(), &driven),
                        Done::Texts(id, values, texts) => instance.texts_done(id, &values, texts),
                        Done::Saved(Some(state)) => {
                            if instance.last_state.as_ref().is_some_and(|previous| previous != &state) {
                                // A state read noticed an editor change (perhaps a preset loaded
                                // without parameter reports); refresh the listing before mapping.
                                instance.mark_listing_stale();
                            }
                            self.edits.read(key, &state);
                            instance.last_state = Some(state);
                        }
                        Done::Saved(None) | Done::Stopped(_) => {}
                    }
                    instance.control = Some(control);
                }
                // The device went while its plug-in was out: stop it like the others.
                None => self.stop(key, control),
            }
            if (reopen || fall_back)
                && let Err(e) = self.open_editor(key)
            {
                notices.push(format!("the editor did not open again: {}", e.message));
            }
            // An open or close asked meanwhile, now that the control half is back.
            let wanted = self.instances.get_mut(&key).and_then(|i| i.editor_wanted.take());
            let result = match wanted {
                Some(true) if !self.instances.get(&key).is_some_and(|i| i.editor_open) => {
                    self.open_editor(key).map(|_| ())
                }
                Some(false) if self.instances.get(&key).is_some_and(|i| i.editor_open) => self.close_editor(key),
                _ => Ok(()),
            };
            if let Err(e) = result.and_then(|()| self.hand_waiting(key)) {
                notices.push(e.message);
            }
        }
        self.pump_texts();
    }

    /// Sends the text requests waiting in line whose plug-ins may be asked now, also when no lane
    /// or panel asks again (it was closed meanwhile), and drops those of plug-ins that stopped
    /// running; called whenever finished work is taken back, so the line always empties (#1482).
    fn pump_texts(&mut self) {
        let waiting: Vec<u64> =
            self.instances.iter().filter(|(_, i)| !i.texts_waiting.is_empty()).map(|(key, _)| *key).collect();
        for key in waiting {
            if let Some(instance) = self.instances.get_mut(&key)
                && instance.status != PluginStatus::Running
            {
                instance.texts_waiting.clear();
                continue;
            }
            self.send_texts(key);
        }
    }

    /// Tells the hosts where the window wants their embedded editors, where that has not been
    /// told yet (the control half was out when the window said).
    fn send_placements(&mut self) {
        for (key, instance) in &mut self.instances {
            let wanted = self.ara_selection.get(key).cloned().unwrap_or_default();
            if instance.ara_sources.is_empty() || instance.ara_selection_sent.as_ref() == Some(&wanted) {
                continue;
            }
            if let Some(control) = instance.control.as_mut()
                && control.ara_select(wanted.as_deref()).unwrap_or(false)
            {
                instance.ara_selection_sent = Some(wanted);
            }
        }
        for instance in self.instances.values_mut() {
            if let Some(wanted) = instance.title_wanted.take() {
                if instance.title_sent.as_ref() != Some(&wanted) && instance.send_title(&wanted) {
                    instance.title_sent = Some(wanted.clone());
                }
                instance.title_wanted = Some(wanted);
            }
        }
        for instance in self.instances.values_mut() {
            if let Some(fit) = instance.fit_wanted
                && instance.fit_sent != Some(fit)
                && instance.send_fit(fit)
            {
                instance.fit_sent = Some(fit);
            }
        }
        for instance in self.instances.values_mut() {
            let Some(wanted) = instance.placement_wanted else { continue };
            if instance.placement_sent != Some(wanted) && instance.send_placement(wanted) {
                instance.placement_sent = Some(wanted);
            }
        }
    }

    /// Makes the next mapping or panel listing of `key` refresh its parameters first.
    pub(crate) fn listing_stale(&mut self, key: u64) {
        if let Some(instance) = self.instances.get_mut(&key) {
            instance.mark_listing_stale();
        }
    }

    /// Lists the parameters of the plug-in device `key` again, in the background, for its
    /// generated panel, when it runs and its list is older than [`LIST_EVERY`]; the next
    /// [`Rack::report`] after it answers carries it. The window asks for this while it shows the
    /// device's panel; commands never do, so they do not find the plug-in busy.
    pub fn list_params(&mut self, key: u64) {
        let stale = self.instances.get(&key).is_some_and(|i| i.control.is_some() && i.list_due(Instant::now()));
        if stale
            && self.lend(key, |control| Done::Listed(control.params_within(LIST_TIMEOUT).ok())).is_ok()
            && let Some(instance) = self.instances.get_mut(&key)
        {
            instance.listing = true;
            instance.listing_mapping = None;
        }
    }

    /// The parameters the running plug-in device `key` listed last, as its report gives them.
    pub(crate) fn listed(&self, key: u64) -> Option<Arc<[suhina_plugins::ParamInfo]>> {
        let instance = self.instances.get(&key).filter(|i| i.status == PluginStatus::Running)?;
        instance.listed.as_ref().map(|(list, _)| Arc::clone(list))
    }

    /// The plug-in device `key`'s own texts for values it was asked about (#1205).
    pub fn texts(&self, key: u64) -> Option<Arc<ParamTexts>> {
        self.instances.get(&key).map(|i| Arc::clone(&i.texts))
    }

    /// Asks the plug-in device `key` in the background for its texts of `values` of parameter
    /// `id` it has not given yet (#1205); one request at a time, while it runs and its control
    /// half is not lent out. A parameter that cannot be asked yet waits in line, so each one
    /// wanting texts is asked in turn (#1482).
    pub fn ask_texts(&mut self, key: u64, id: u32, values: &[f64]) {
        let Some(instance) = self.instances.get_mut(&key) else { return };
        if instance.status != PluginStatus::Running {
            instance.texts_waiting.clear();
            return;
        }
        let mut wanted: Vec<f64> = Vec::new();
        {
            let known = texts_of(&instance.texts);
            for value in values.iter().copied().filter(|v| v.is_finite()) {
                if !known.contains_key(&(id, value.to_bits())) && !wanted.iter().any(|w| w.to_bits() == value.to_bits())
                {
                    wanted.push(value);
                }
                if wanted.len() >= suhina_plugins::protocol::MAX_PARAM_TEXTS {
                    break;
                }
            }
        }
        instance.wait_texts(id, wanted);
        self.send_texts(key);
    }

    /// Asks the plug-in device `key` for the texts of the parameter first in line, when it may
    /// be asked now ([`Rack::ask_texts`]).
    fn send_texts(&mut self, key: u64) {
        let Some(instance) = self.instances.get_mut(&key) else { return };
        let now = Instant::now();
        if instance.control.is_none() {
            return;
        }
        let Some((id, wanted)) = instance.take_request(now) else { return };
        let back = (id, wanted.clone());
        let lent = self.lend(key, move |control| {
            let texts = control.param_texts_within(id, &wanted, LIST_TIMEOUT).ok();
            Done::Texts(id, wanted, texts)
        });
        let Some(instance) = self.instances.get_mut(&key) else { return };
        if lent.is_ok() {
            instance.sent_texts(now);
        } else {
            // Not lent after all: it keeps its place at the front of the line.
            instance.texts_waiting.insert(0, back);
        }
    }

    /// Whether a request for texts is under way for any plug-in device, or one waits in line to
    /// be sent within a moment ([`Rack::ask_texts`]): the window draws again until it is
    /// answered, so the texts show without input (#1482).
    pub fn texts_pending(&self) -> bool {
        let soon = Instant::now() + TEXTS_EVERY;
        self.instances.values().any(|i| {
            i.texting
                || (i.status == PluginStatus::Running
                    && !i.texts_waiting.is_empty()
                    && i.texts_next.is_none_or(|next| next <= soon))
        })
    }

    /// What is known about the plug-in device `key`.
    pub fn report(&mut self, key: u64) -> Option<PluginReport> {
        let can_edit_clips = self.instances.get(&key).is_some_and(|i| self.can_edit_clips(&i.spec));
        let instance = self.instances.get_mut(&key)?;
        if let Some(control) = instance.control.as_mut() {
            if control.editor_open() {
                instance.editor_open = true;
                instance.editor_size = control.editor_size();
            } else {
                instance.editor_gone();
            }
        }
        Some(PluginReport {
            status: instance.status.clone(),
            plugin: instance.plugin.clone(),
            instrument: instance.info.instrument,
            latency: instance.info.latency,
            editor_open: instance.editor_open,
            editor_embedded: instance.editor_size.filter(|_| instance.editor_embedded && instance.editor_open),
            blocks: instance.counts.as_ref().map_or(0, |c| c.read().0),
            late_blocks: instance.counts.as_ref().map_or(0, |c| c.read().1),
            longest_us: instance.counts.as_ref().map_or(0, |c| c.longest_us()),
            no_time: instance.counts.as_ref().map_or(0, |c| c.no_time()),
            longest_process_us: instance.counts.as_ref().map_or(0, |c| c.longest_process_us()),
            average_process_us: instance.counts.as_ref().map_or(0, |c| c.average_process_us()),
            state_refused: instance.state_refused.clone(),
            ara: !instance.ara_sources.is_empty(),
            can_edit_clips,
            params: instance
                .listed
                .as_ref()
                .filter(|_| instance.status == PluginStatus::Running)
                .map(|(list, _)| Arc::clone(list)),
        })
    }

    /// How far the project's plug-ins have got with starting (all zero while it does not play).
    pub fn progress(&self) -> PluginProgress {
        let mut progress = PluginProgress::default();
        let name = |i: &Instance| i.plugin.as_ref().map_or_else(String::new, |p| p.0.clone());
        for instance in self.instances.values() {
            match &instance.status {
                PluginStatus::Missing => progress.missing += 1,
                PluginStatus::Running => progress.ready += 1,
                PluginStatus::Loading => progress.loading.push(name(instance)),
                PluginStatus::Crashed(_) | PluginStatus::Failed(_) => progress.failed.push(name(instance)),
            }
        }
        progress.total = self.instances.len() - progress.missing;
        progress.loading.sort();
        progress.failed.sort();
        progress
    }

    /// The parameters of each listed plug-in device whose lanes hold each value (a switch, a
    /// list of choices), for the engine's graphs.
    fn step_map(&self) -> suhina_engine::PluginSteps {
        self.instances.iter().filter_map(|(key, i)| Some((*key, std::sync::Arc::clone(i.steps.as_ref()?)))).collect()
    }

    /// The parameter shapes of each listed plug-in device, for the engine's modulation.
    fn param_info_map(&self) -> suhina_engine::PluginParams {
        self.instances
            .iter()
            .filter_map(|(key, i)| Some((*key, std::sync::Arc::clone(i.param_info.as_ref()?))))
            .collect()
    }

    /// How `previous` and `current` differ in the parameter maps the engine's graphs use:
    /// unchanged, a listed value change only on unmapped parameters, or a metadata change or
    /// value change on a modulation target that needs a new graph.
    fn graph_param_maps_changed(
        previous: &suhina_engine::PluginParams,
        current: &suhina_engine::PluginParams,
        project: &Project,
        devices: &[suhina_engine::PluginDevice],
    ) -> ParamMapDiff {
        if previous.len() != current.len() {
            return ParamMapDiff::Graph;
        }
        let mut changed_values: Vec<(u64, u32)> = Vec::new();
        for (key, list) in current {
            let Some(old) = previous.get(key) else { return ParamMapDiff::Graph };
            if old.len() != list.len() {
                return ParamMapDiff::Graph;
            }
            for (old, fresh) in old.iter().zip(list.iter()) {
                if old.id != fresh.id || old.min != fresh.min || old.max != fresh.max || old.default != fresh.default {
                    return ParamMapDiff::Graph;
                }
                if old.value != fresh.value {
                    changed_values.push((*key, fresh.id));
                }
            }
        }
        if changed_values.is_empty() {
            return ParamMapDiff::Same;
        }
        // Only value changes on a modulation target are graph input. Index the plug-in devices
        // once, and only when some listed value actually changed.
        let device_keys: HashMap<suhina_model::DeviceId, u64> = devices
            .iter()
            .filter_map(|found| {
                let channel = project.channels.iter().find(|channel| channel.id == found.channel)?;
                let device = suhina_model::device_at(&channel.devices, &found.path)?;
                Some((device.id, found.key))
            })
            .collect();
        let mapped: HashSet<(u64, u32)> = project
            .modulations
            .iter()
            .filter_map(|mapping| {
                let id = suhina_engine::param_id(&mapping.param)?;
                let key = *device_keys.get(&mapping.target)?;
                Some((key, id))
            })
            .collect();
        if changed_values.iter().any(|pair| mapped.contains(pair)) {
            ParamMapDiff::Graph
        } else {
            ParamMapDiff::ValuesOnly
        }
    }

    /// The stable base/listed value of parameter `id` of plug-in device `key`, once listed,
    /// including a resting plug-in's last listing.
    pub(crate) fn param_base(&self, key: u64, id: u32) -> Option<f64> {
        let info = self
            .instances
            .get(&key)
            .and_then(|instance| instance.param_info.as_deref())
            .or_else(|| self.resting_listings.get(&key).map(|cached| &cached.param_info[..]))?;
        info.iter().find(|p| p.id == id).map(|p| p.value)
    }

    /// The imported lanes of each plug-in device standing in for another that are not played:
    /// those of parameters its last list does not have, all of them before it lists any
    /// ([`unmatched_parameters`]). When a running plug-in's changed since the last notice,
    /// `notices` names those still among the device's lanes, which `lanes_of` gives by its key.
    fn held_map<'a>(
        &mut self,
        lanes_of: impl Fn(u64) -> &'a [suhina_model::AutomationLane],
        notices: &mut Vec<String>,
    ) -> suhina_engine::PluginHeld {
        let mut held = suhina_engine::PluginHeld::new();
        let mut told = HashMap::new();
        for (key, instance) in &mut self.instances {
            if instance.imported.is_empty() {
                continue;
            }
            let unmatched = instance.unmatched.get_or_insert_with(|| {
                let listed = instance.listed.as_ref().map(|(list, _)| &list[..]);
                let parameters = unmatched_parameters(&instance.imported, listed);
                let lanes = held_lanes(&parameters);
                let noticed: Arc<[(u32, String)]> =
                    parameters.iter().map(|(id, name, _)| (*id, name.clone())).collect();
                Unmatched { parameters, lanes, noticed }
            });
            if instance.status == PluginStatus::Running {
                if self.held_told.get(key) != Some(&unmatched.noticed) {
                    let name = instance.plugin.as_ref().map_or("", |p| p.0.as_str());
                    notices.extend(unmatched_notice(name, &unmatched.parameters, lanes_of(*key)));
                }
                told.insert(*key, Arc::clone(&unmatched.noticed));
            }
            if !unmatched.lanes.is_empty() {
                held.insert(*key, Arc::clone(&unmatched.lanes));
            }
        }
        self.held_told = told;
        held
    }

    /// Reads the `ParameterIds` extension of each standing-in device again when an edit changed
    /// its bytes (`range.insertTime` renews the marks of imported lanes it moved, and an undo
    /// restores them), so the held lanes and notices follow the marks in the project.
    fn refresh_imported(&mut self, project: &Project, devices: &[suhina_engine::PluginDevice]) {
        if !self.instances.values().any(|instance| instance.imported_from.is_some()) {
            return;
        }
        for (key, instance) in &mut self.instances {
            let Some(seen) = instance.imported_from.as_deref() else { continue };
            let Some(found) = devices.iter().find(|found| found.key == *key) else { continue };
            let Some(device) = device_of(project, found) else { continue };
            let data = catalog::parameter_ids_bytes(device);
            if data == seen {
                continue;
            }
            instance.imported = catalog::parameter_ids(device);
            instance.imported_from = Some(data.to_vec());
            instance.unmatched = None;
        }
    }

    /// Brings the player's stepped-parameter, parameter-shape and held-lane maps in line with the
    /// project and the plug-ins' last lists, refreshing the imported marks first. Returns whether
    /// the maps the engine's graphs are built with changed.
    pub(crate) fn sync_player_maps(
        &mut self,
        project: &Project,
        devices: &[suhina_engine::PluginDevice],
        player: &mut Player,
        notices: &mut Vec<String>,
    ) -> bool {
        self.resting_listings.retain(|key, _| devices.iter().any(|d| d.key == *key) || self.resting.contains(key));
        self.refresh_imported(project, devices);
        let mut changed = false;
        let steps = self.step_map();
        if steps != *player.plugin_steps() {
            player.set_plugin_steps(steps);
            changed = true;
        }
        let params = self.param_info_map();
        match Self::graph_param_maps_changed(player.plugin_params(), &params, project, devices) {
            ParamMapDiff::Same => {}
            ParamMapDiff::ValuesOnly => player.set_plugin_params(params),
            ParamMapDiff::Graph => {
                player.set_plugin_params(params);
                changed = true;
            }
        }
        let lanes_of = |key| {
            let found = devices.iter().find(|d| d.key == key);
            found.and_then(|found| device_of(project, found)).map_or(&[][..], |d| &d.automation[..])
        };
        let held = self.held_map(lanes_of, notices);
        if held != *player.plugin_held() {
            player.set_plugin_held(held);
            changed = true;
        }
        changed
    }

    /// Queues notices for the next [`Rack::sync`] return (for work outside it).
    pub(crate) fn push_notices(&mut self, notices: Vec<String>) {
        self.notices.extend(notices);
    }

    /// A graph with the current project and plug-in maps has been built, by an edit or an
    /// output opening: waiting audio halves may be handed over again.
    pub(crate) fn graph_updated(&mut self) {
        self.graph_stale = false;
    }

    /// How parameter `id` of the plug-in device `key` plays its lane, as its plug-in listed it,
    /// for its reports to be matched with what the lane sent: holding each value until the next
    /// point (a switch, a list of choices), or along the line in steps of a size (#1482); `None`
    /// for a continuous one or one not listed yet.
    pub(crate) fn echo(&self, key: u64, id: u32) -> Option<crate::devices::Echo> {
        let instance = self.instances.get(&key)?;
        if instance.steps.as_ref().is_some_and(|steps| steps.contains(&id)) {
            return Some(crate::devices::Echo::Holds);
        }
        let step = instance.step_sizes.as_ref()?.iter().find(|(i, _)| *i == id)?.1;
        Some(crate::devices::Echo::Step(step))
    }

    /// The slots the engine's graphs are built with.
    fn slot_info(&self) -> HashMap<u64, PluginSlotInfo> {
        self.instances
            .iter()
            .filter(|(_, i)| {
                // A clip routed to an empty renderer has no input to pass through.
                // Keep its source audible until the host is ready, including after a crash.
                i.status != PluginStatus::Missing && (i.ara_layout.is_none() || i.status == PluginStatus::Running)
            })
            .map(|(key, i)| (*key, i.info))
            .collect()
    }

    /// Brings the running plug-ins in line with `project`: starts the ones new devices need
    /// (in the background), stops the ones whose devices are gone, takes in the ones that have
    /// started and looks after their health. Returns what the user should hear about.
    pub fn sync(&mut self, project: &Project, audio: &AudioPool, player: Option<&mut Player>) -> Vec<String> {
        let mut notices = std::mem::take(&mut self.notices);
        // Probe answers do not depend on a player; a headless session must still take them in.
        self.receive_probes(&mut notices);
        let Some(player) = player else {
            self.stop_all();
            return notices;
        };
        let Some(env) = self.env.clone() else { return notices };
        let sample_rate = player.sample_rate();
        if sample_rate != self.sample_rate {
            self.stop_all();
            self.sample_rate = sample_rate;
        }
        let mut devices = plugin_devices(project);
        self.driven = driven_param_map(project, &devices);
        self.resting_listings.retain(|key, _| devices.iter().any(|d| d.key == *key));
        self.probe_failures.retain(|key, _| devices.iter().any(|d| d.key == *key));
        // A preset file waits only for a device that is still in the project.
        self.files.retain(|key, _| devices.iter().any(|d| d.key == *key));
        let mut changed = self.rest_plugins(&mut devices, player);
        for device in &devices {
            let Some(instance) = self.instances.get_mut(&device.key) else { continue };
            if instance.editor_open && !instance.editor_embedded {
                let title = editor_title_of(project, device);
                instance.editor_title = Some(title.clone());
                instance.title_wanted = Some(title);
            } else {
                instance.title_wanted = None;
                instance.title_sent = None;
            }
        }
        // Devices that are gone.
        let gone: Vec<u64> = self.instances.keys().copied().filter(|k| !devices.iter().any(|d| d.key == *k)).collect();
        for key in gone {
            if let Some(instance) = self.instances.remove(&key) {
                if let Some(control) = instance.control {
                    self.stop(key, control);
                }
                changed = true;
            }
            self.resting_listings.remove(&key);
            self.probe_failures.remove(&key);
        }
        changed |= self.follow_clips(project, audio, &devices);
        self.move_carries(&devices, &mut notices);
        // New ones.
        let mut missing = Vec::new();
        for found in &devices {
            if self.instances.contains_key(&found.key)
                || self.rebinding.contains(&found.key)
                || self.only.is_some_and(|only| only != found.key)
                || found.track.is_some_and(|t| self.frozen.1.contains(&t))
            {
                continue;
            }
            let Some(device) = project
                .channels
                .iter()
                .find(|c| c.id == found.channel)
                .and_then(|c| suhina_model::device_at(&c.devices, &found.path))
            else {
                continue;
            };
            changed = true;
            self.resting_listings.remove(&found.key);
            self.probe_failures.remove(&found.key);
            let (spec, instrument, group, shown, parameter_identity, imported) = match &device.kind {
                // A Faust device has no catalog entry: its source is the spec, and every instance
                // of one source shares a host process.
                DeviceKind::Faust { path } if std::path::Path::new(path).is_relative() => {
                    self.instances.insert(
                        found.key,
                        Instance::new(
                            PluginStatus::Failed(
                                "the source path is relative; remove the device and add the .dsp again".into(),
                            ),
                            None,
                            0,
                        ),
                    );
                    continue;
                }
                DeviceKind::Faust { path } => {
                    let spec = format!("faust:{path}");
                    (
                        spec.clone(),
                        device.instrument,
                        Some(spec),
                        (device.name.clone(), "Faust".to_string(), "own process"),
                        true,
                        Vec::new(),
                    )
                }
                _ => {
                    let Some((matched, instrument)) = find(&env.catalog, device) else {
                        missing.push(missing_name(device));
                        self.instances.insert(found.key, Instance::new(PluginStatus::Missing, None, 0));
                        continue;
                    };
                    (
                        matched.plugin.spec(),
                        instrument,
                        env.launch_group(&matched),
                        (matched.plugin.name.clone(), matched.plugin.vendor.clone(), matched.how.name()),
                        parameter_identity_matches(device, matched.plugin),
                        imported_parameters(device, matched.plugin),
                    )
                }
            };
            if device.clip_host && !env.catalog.ara_enabled(&spec) {
                // Keep the project assignment and stored edits for when the user turns ARA back on.
                self.instances.insert(found.key, Instance::new(PluginStatus::Missing, None, 0));
                continue;
            }
            // Keep the cached state through another failed launch, even when the user declines
            // several retries in a row.
            let state = self.kept.get(&found.key).cloned().or_else(|| saved_state(device));
            // A clip host, or a device bound to its clips before (its state holds their edits),
            // gets its track's audio clips; any other plug-in is an insert, whatever it supports
            // (ADR 0033, amendment: an ARA plug-in in a chain is an insert).
            let edits_clips = env.catalog.ara_enabled(&spec) && crate::ara::binds_clips(device, state.as_ref());
            let layout =
                found.track.filter(|_| edits_clips).map(|t| crate::ara::Layout::of(project, audio, t, found.position));
            let ara = layout.as_ref().and_then(|l| l.document(audio)).map(|(mut document, sources)| {
                document.document.clone_from(&self.ara_document);
                (document, sources)
            });
            let (ara, ara_sources) = ara.map_or((None, Vec::new()), |(document, sources)| (Some(document), sources));
            let launch = Launch {
                host: env.host.clone(),
                plugin: spec.clone(),
                channels: 4,
                max_frames: MAX_BLOCK_FRAMES as u32,
                sample_rate: f64::from(sample_rate),
                timeout: START_TIMEOUT,
                group,
                ara,
            };
            self.next_generation += 1;
            let generation = self.next_generation;
            let mut instance = Instance::new(PluginStatus::Loading, Some(shown), generation);
            instance.spec = spec;
            instance.last_state = self.kept.remove(&found.key);
            instance.parameter_identity_matches = parameter_identity;
            instance.imported_from = (!imported.is_empty()).then(|| catalog::parameter_ids_bytes(device).to_vec());
            instance.imported = imported;
            if !instance.parameter_identity_matches && !device.automation.is_empty() {
                notices.push(format!(
                    "{}: imported automation is not played because the replacement has a different parameter identity.",
                    device.name
                ));
            }
            instance.track = found.track.filter(|_| edits_clips);
            instance.info = PluginSlotInfo {
                instrument,
                note_instances: instrument && matches!(&device.kind, DeviceKind::Faust { .. }),
                latency: 0,
            };
            instance.ara_layout = layout;
            instance.ara_sources = ara_sources;
            self.instances.insert(found.key, instance);
            spawn_start(self.sender.clone(), found.key, generation, launch, state);
        }
        if !missing.is_empty() {
            notices.push(missing_notice(&env, &missing));
        }
        changed |= self.receive(&mut notices);
        self.take_returned(&mut notices);
        changed |= self.follow_latencies();
        self.follow_notes(project, &devices);
        self.send_placements();
        changed |= self.watch(&mut notices);
        // The stepped parameters, parameter shapes and the imported lanes their plug-ins have
        // not listed the parameter of (#1205, #1810), compared with what this player's engine
        // has, not with what was last sent: after a change of output or sample rate it is another
        // engine, which may not have them.
        changed |= self.sync_player_maps(project, &devices, player, &mut notices);
        if changed || self.graph_due {
            player.set_plugin_info(self.slot_info());
            // A busy engine is sent it again with the next sync. Any other failure would come again
            // every frame, so it is said once, and the next edit builds a graph with the change.
            let sent = player.update_with_scenes(project, None);
            self.graph_due =
                matches!(sent, Err(suhina_engine::ControlError::Full(_) | suhina_engine::ControlError::StretchBusy));
            self.graph_stale = sent.is_err();
            if let Err(e) = sent
                && !self.graph_due
            {
                notices.push(format!("plug-ins: {e}"));
            }
        }
        // Only once the graph with the current held lanes has gone out: a restarted processor
        // must not reach the old graph that still plays a lane held for it (#1810).
        if !self.graph_stale {
            self.send_waiting(player);
        }
        notices
    }

    /// Carries a clip's edits from the plug-in `from_key` to the one that edits clips on
    /// `to_track` (ADR 0033 step 6): its modification `from` there becomes `to` here, of
    /// `source`; it arrives as region `region`. Done over the next syncs; a notice when it
    /// cannot be.
    pub(crate) fn carry(
        &mut self,
        from_key: u64,
        to_track: suhina_model::TrackId,
        (from, to): (String, String),
        source: String,
        region: String,
    ) {
        self.next_carry += 1;
        self.carries.push(Carry {
            number: self.next_carry,
            from_key,
            to_track,
            from,
            to,
            source,
            region,
            archive: None,
            busy: false,
            since: Instant::now(),
        });
    }

    /// Whether clips' edits are still on their way to another track's plug-in (ADR 0033 step 6):
    /// a clip moved there with its edits kept, waiting for that plug-in to run with it.
    pub fn carrying(&self) -> bool {
        !self.carries.is_empty()
    }

    /// Takes each carried clip's edits a step on: stored from its first plug-in when that one is
    /// free, given to the other track's plug-in once it runs with the clip there.
    fn move_carries(&mut self, devices: &[suhina_engine::PluginDevice], notices: &mut Vec<String>) {
        let mut gone = Vec::new();
        let mut lend: Vec<(u64, u64, bool)> = Vec::new();
        for carry in &mut self.carries {
            if carry.since.elapsed() >= CARRY_FOR {
                gone.push(carry.number);
                notices
                    .push(format!("a clip's edits did not reach its new track's plug-in in {} s", CARRY_FOR.as_secs()));
                continue;
            }
            if carry.busy {
                continue;
            }
            match &carry.archive {
                None => {
                    let ready = self.instances.get(&carry.from_key).is_some_and(|i| i.control.is_some());
                    if ready {
                        lend.push((carry.number, carry.from_key, true));
                    }
                }
                Some(_) => {
                    // The plug-in that edits clips on the track, running with the clip there.
                    let target = devices.iter().filter(|d| d.track == Some(carry.to_track)).find(|d| {
                        self.instances.get(&d.key).is_some_and(|i| {
                            i.status == PluginStatus::Running
                                && i.control.is_some()
                                && i.ara_layout.as_ref().is_some_and(|l| l.has_region(&carry.region))
                        })
                    });
                    if let Some(target) = target {
                        lend.push((carry.number, target.key, false));
                    }
                }
            }
        }
        self.carries.retain(|c| !gone.contains(&c.number));
        for (number, key, export) in lend {
            let Some(carry) = self.carries.iter_mut().find(|c| c.number == number) else { continue };
            let lent = if export {
                let (modification, source) = (carry.from.clone(), carry.source.clone());
                carry.busy = true;
                self.lend(key, move |control| {
                    Done::AraExported(number, control.ara_export(&modification, &source).map_err(|e| e.to_string()))
                })
            } else {
                let Some((id, bytes)) = carry.archive.clone() else { continue };
                let (from, to, source) = (carry.from.clone(), carry.to.clone(), carry.source.clone());
                carry.busy = true;
                self.lend(key, move |control| {
                    let imported = control.ara_import((&id, &bytes), &from, &to, &source);
                    Done::AraImported(number, imported.map_err(|e| e.to_string()))
                })
            };
            if lent.is_err()
                && let Some(carry) = self.carries.iter_mut().find(|c| c.number == number)
            {
                carry.busy = false;
            }
        }
    }

    fn exported(&mut self, number: u64, result: Result<(String, Vec<u8>), String>, notices: &mut Vec<String>) {
        let Some(at) = self.carries.iter().position(|c| c.number == number) else { return };
        match result {
            Ok(archive) => {
                suhina_plugins::trace!("rack carries edits {number}: stored, {} bytes", archive.1.len());
                self.carries[at].archive = Some(archive);
                self.carries[at].busy = false;
            }
            Err(why) => {
                self.carries.remove(at);
                notices.push(format!("a clip's edits could not be taken along ({why})"));
            }
        }
    }

    fn imported(&mut self, number: u64, result: Result<(), String>, notices: &mut Vec<String>) {
        let Some(at) = self.carries.iter().position(|c| c.number == number) else { return };
        match result {
            Ok(()) => {
                suhina_plugins::trace!("rack carries edits {number}: given to the new track's plug-in");
                self.carries.remove(at);
            }
            // The clip has not reached that document yet: asked again at a later sync.
            Err(why) if why.contains("yet") => self.carries[at].busy = false,
            Err(why) => {
                self.carries.remove(at);
                notices.push(format!("a clip's edits could not be given to its new track's plug-in ({why})"));
            }
        }
    }

    /// Notices plug-ins that edit clips whose track's clips changed (moved, cut, added or
    /// removed): once the clips have stayed put a moment, each is stopped and, when its state
    /// with its edits is back, loaded again with the new clips; the edits of clips that are
    /// still there come back with it (ADR 0033). Returns whether one was stopped.
    fn follow_clips(&mut self, project: &Project, audio: &AudioPool, devices: &[suhina_engine::PluginDevice]) -> bool {
        let mut rebind = Vec::new();
        let mut updates = Vec::new();
        for found in devices {
            let Some(instance) = self.instances.get_mut(&found.key) else { continue };
            // A device switched to a clip host or back to an insert (`device.setAra`) is loaded
            // again, bound to its clips or not (ADR 0033 › Amendment: several ARA plug-ins on a
            // track); its state, with its ARA edits, comes along.
            let device = project
                .channels
                .iter()
                .find(|c| c.id == found.channel)
                .and_then(|c| suhina_model::device_at(&c.devices, &found.path));
            if instance.status == PluginStatus::Running
                && instance.control.is_some()
                && found.track.is_some()
                && let Some(device) = device
                && ((instance.ara_layout.is_some()
                    && self.env.as_ref().is_some_and(|env| !env.catalog.ara_enabled(&instance.spec)))
                    || (crate::ara::legacy_archive_bound(device)
                        && instance.ara_layout.is_none()
                        && self.env.as_ref().is_some_and(|env| env.catalog.ara_enabled(&instance.spec)))
                    || ((device.clip_host || device.is_ara_insert())
                        && device.clip_host != instance.ara_layout.is_some()))
            {
                rebind.push(found.key);
                continue;
            }
            let (Some(layout), Some(track)) = (&instance.ara_layout, found.track) else { continue };
            if instance.status != PluginStatus::Running || instance.control.is_none() {
                continue;
            }
            if instance.ara_failed {
                rebind.push(found.key);
                continue;
            }
            let now = crate::ara::Layout::of(project, audio, track, found.position);
            if now == *layout {
                instance.ara_changed = None;
                continue;
            }
            // Bound to a document: the change goes to it at once, as an edit (ADR 0033
            // decision 3). Moved and trimmed clips change in place; nothing reloads.
            if !instance.ara_sources.is_empty()
                && let Some(mut document) = now.document_with(audio, &mut instance.ara_sources)
            {
                document.document.clone_from(&self.ara_document);
                // A clip that got its own content starts with the edits of the one it copies.
                for (region, origin) in document.regions.iter_mut().zip(now.clone_origins(layout)) {
                    region.clone_of = origin;
                }
                instance.ara_layout = Some(now);
                // The regions may be new: the editor is told the selection again.
                instance.ara_selection_sent = None;
                updates.push((found.key, document));
                continue;
            }
            let since = *instance.ara_changed.get_or_insert_with(Instant::now);
            if since.elapsed() >= REBIND_AFTER {
                rebind.push(found.key);
            }
        }
        for (key, document) in updates {
            let lent = self
                .lend(key, move |control| Done::AraUpdated(control.ara_update(document).map_err(|e| e.to_string())));
            if lent.is_err()
                && let Some(instance) = self.instances.get_mut(&key)
            {
                instance.ara_failed = true;
            }
        }
        for key in &rebind {
            suhina_plugins::trace!("rack rebinds key {key}");
            self.restart_with_state(*key);
        }
        !rebind.is_empty()
    }

    /// Says which tracks' plug-ins rest from the next [`Rack::sync`] on, since the engine plays
    /// the tracks' files instead (`docs/spec/track-freeze.md` › The plug-ins), and which tracks'
    /// plug-ins that do not run are not started yet, since a file may be about to play.
    pub(crate) fn rest(&mut self, resting: Vec<suhina_model::TrackId>, waiting: Vec<suhina_model::TrackId>) {
        self.frozen = (resting, waiting);
    }

    /// Closes the open editors of `tracks`' plug-ins. One that is opening now is closed at a later
    /// call, once it is open.
    pub(crate) fn close_editors(&mut self, project: &Project, tracks: &[suhina_model::TrackId]) {
        if !self.instances.values().any(|i| i.editor_open) {
            return;
        }
        for device in plugin_devices(project) {
            if device.track.is_some_and(|t| tracks.contains(&t))
                && self.instances.get(&device.key).is_some_and(|i| i.editor_open && i.control.is_some())
            {
                // One that does not close goes with its plug-in, once the file plays.
                let _ = self.close_editor(device.key);
            }
        }
    }

    /// The engine's next graph leaves out `tracks`' devices, so the processors of their plug-ins
    /// go with the one before it.
    pub(crate) fn leave(&mut self, project: &Project, tracks: &[suhina_model::TrackId]) {
        for device in plugin_devices(project) {
            if device.track.is_some_and(|t| tracks.contains(&t))
                && let Some(instance) = self.instances.get_mut(&device.key)
            {
                instance.leaving = true;
            }
        }
    }

    /// Whether some plug-in of `track` has yet to start.
    pub(crate) fn starting(&self, project: &Project, track: suhina_model::TrackId) -> bool {
        self.env.is_some()
            && plugin_devices(project).iter().filter(|d| d.track == Some(track)).any(|d| {
                self.instances.get(&d.key).map_or(self.only.is_none_or(|only| only == d.key), |i| {
                    i.leaving || i.status == PluginStatus::Loading
                })
            })
    }

    /// Takes the plug-ins that rest out of `devices` and stops the running ones once the engine
    /// has let go of them, so no sound is cut off; returns whether any stopped. Their states are
    /// kept for when they start again.
    fn rest_plugins(&mut self, devices: &mut Vec<suhina_engine::PluginDevice>, player: &mut Player) -> bool {
        let rests = |d: &suhina_engine::PluginDevice| d.track.is_some_and(|t| self.frozen.0.contains(&t));
        self.resting = devices.iter().filter(|d| rests(d)).map(|d| d.key).collect();
        if !self.instances.values().any(|i| i.leaving) {
            devices.retain(|d| !self.resting.contains(&d.key));
            return false;
        }
        player.collect();
        // The processor shares its counts with the instance: alone with them, it is gone.
        let let_go = |i: &Instance| i.counts.as_ref().is_none_or(|counts| Arc::strong_count(counts) == 1);
        // One lent out is waited for: it comes back here.
        let here = |i: &Instance| i.control.is_some() || i.status != PluginStatus::Running;
        let stopped: Vec<u64> =
            self.instances.iter().filter(|(_, i)| i.leaving && let_go(i) && here(i)).map(|(key, _)| *key).collect();
        for key in &stopped {
            if let Some(instance) = self.instances.remove(key) {
                if self.resting.contains(key) {
                    self.remember_listing(*key, &instance);
                } else {
                    self.resting_listings.remove(key);
                }
                if let Some(control) = instance.control {
                    // It starts again only once its state is back.
                    self.rebinding.insert(*key);
                    self.stop(*key, control);
                }
            }
        }
        // What still leaves is not to be stopped as a device that is gone.
        devices.retain(|d| !self.resting.contains(&d.key) || self.instances.contains_key(&d.key));
        !stopped.is_empty()
    }

    /// Takes in plug-ins that have started: queues each one's audio half to be sent once the graph
    /// with its held lanes is published. Returns whether what the graphs need to know changed (a
    /// latency).
    fn receive(&mut self, notices: &mut Vec<String>) -> bool {
        let mut changed = false;
        let mut reopen = Vec::new();
        let mut running = Vec::new();
        while let Ok(started) = self.receiver.try_recv() {
            let driven = self.driven.get(&started.key).cloned().unwrap_or_default();
            let Some(instance) = self.instances.get_mut(&started.key) else {
                retire_started(started);
                continue;
            };
            if instance.generation != started.generation {
                retire_started(started);
                continue;
            }
            if let Some(state) = started.first_state {
                if started.result.is_ok() {
                    self.edits.read(started.key, &state);
                }
                instance.last_state = Some(state);
            }
            if let Some(list) = started.listed {
                instance.list_done(Some(list), Instant::now(), &driven);
            }
            let name = instance.plugin.as_ref().map_or_else(String::new, |p| p.0.clone());
            match started.result {
                Ok((control, audio, refused)) => {
                    if let Some(why) = &refused {
                        notices.push(format!("{name} did not take its saved settings ({why}); it runs with its own"));
                    }
                    let latency = control.latency();
                    if latency != instance.info.latency {
                        instance.info.latency = latency;
                        changed = true;
                    }
                    instance.state_refused = refused;
                    // A plug-in with an ARA document plays its regions at the song's position.
                    let hosted = Hosted::new(audio)
                        .with_parameter_identity(instance.parameter_identity_matches)
                        .with_instrument_transport(instance.info.instrument, self.sample_rate);
                    instance.counts = Some(hosted.counts());
                    // It runs from here on. The engine takes its audio half below, or at a later
                    // sync when its queue is full: that passes, and is no failure to start.
                    instance.unsent = Some(Box::new(hosted));
                    instance.status = PluginStatus::Running;
                    changed |= instance.ara_layout.is_some();
                    // The host found it supports ARA where the catalog did not say so: the
                    // catalog learns it. The device stays as it was loaded: an insert is not
                    // bound to the clips for supporting ARA.
                    if control.edits_clips()
                        && !instance.spec.is_empty()
                        && self.ara_plugins.insert(instance.spec.clone())
                    {
                        self.ara_learned.push(instance.spec.clone());
                        self.ara_plugins_revision = self.ara_plugins_revision.wrapping_add(1);
                    }
                    self.ara_awaited.remove(&instance.spec);
                    // A restarted plug-in has a new instance number: placements go to it, again.
                    instance.placer = None;
                    instance.placement_sent = None;
                    instance.fit_sent = None;
                    instance.control = Some(control);
                    // Loaded again with its track's new clips: its editor was open, so it opens
                    // again where it was.
                    let wanted = instance.editor_wanted.take() == Some(true);
                    if self.reopen_after_rebind.remove(&started.key) || wanted {
                        reopen.push(started.key);
                    }
                    running.push(started.key);
                }
                Err(why) => {
                    self.files.remove(&started.key);
                    notices.push(format!("{name} could not start: {why}"));
                    instance.status = PluginStatus::Failed(why);
                    self.ara_awaited.remove(&instance.spec);
                }
            }
        }
        for key in reopen {
            if let Err(e) = self.open_editor(key) {
                notices.push(format!("the editor did not open again: {}", e.message));
            }
        }
        for key in running {
            if let Err(e) = self.hand_waiting(key) {
                notices.push(e.message);
            }
        }
        changed
    }

    /// Hands the engine the audio halves that wait for it ([`Instance::unsent`]): the ones that
    /// started since the last sync, and the ones its queue had no room for then. The queue to the
    /// audio thread holds a fixed number, and a big project's plug-ins finish starting faster
    /// than the audio thread takes them, so what does not fit stays here for the next sync
    /// rather than being lost with its plug-in marked as failed (#1831). One whose plug-in no
    /// longer plays (it crashed meanwhile, or its track rests) is let go instead.
    fn send_waiting(&mut self, player: &mut Player) {
        for (key, instance) in &mut self.instances {
            let Some(processor) = instance.unsent.take() else { continue };
            if instance.leaving || instance.status != PluginStatus::Running {
                continue;
            }
            if let Err(suhina_engine::PluginNotTaken(processor)) = player.send_plugin(*key, processor) {
                instance.unsent = Some(processor);
                suhina_plugins::trace!("rack: the engine's plug-in queue is full; key {key} waits for the next sync");
                break;
            }
        }
    }

    /// Takes in the latencies running plug-ins reported since they started (a lookahead the user
    /// changed, say). Returns whether what the graphs need to know changed: a new graph then
    /// lines the tracks up again.
    fn follow_latencies(&mut self) -> bool {
        let mut changed = false;
        for instance in self.instances.values_mut() {
            if instance.status != PluginStatus::Running {
                continue;
            }
            let Some(control) = instance.control.as_mut() else { continue };
            let latency = control.follow_latency();
            if latency != instance.info.latency {
                instance.info.latency = latency;
                changed = true;
            }
        }
        changed
    }

    /// Takes in what the host said the user moved in a running plug-in's editor since the
    /// last call: (device key, parameter id, value) for the session to keep the project's
    /// values in step with.
    pub(crate) fn take_param_edits(&mut self) -> Vec<(u64, u32, f64)> {
        let mut edits = Vec::new();
        for (key, instance) in self.instances.iter_mut() {
            if instance.status != PluginStatus::Running {
                continue;
            }
            let taken = match (instance.control.as_mut(), instance.edits.as_ref()) {
                (Some(control), _) => control.take_param_edits(),
                (None, Some(watch)) => watch.take_param_edits(),
                (None, None) => continue,
            };
            if !taken.is_empty() {
                instance.param_revision = instance.param_revision.wrapping_add(1);
            }
            for (id, value) in taken {
                edits.push((*key, id, value));
            }
        }
        edits
    }

    /// Takes in the notes ARA plug-ins found in their clips, and forgets those of clips no
    /// running, enabled plug-in edits any more (moved off its track, deleted, the device bypassed
    /// or removed).
    fn follow_notes(&mut self, project: &Project, devices: &[suhina_engine::PluginDevice]) {
        let enabled = |key: u64| {
            devices.iter().find(|d| d.key == key).is_some_and(|found| {
                project
                    .channels
                    .iter()
                    .find(|c| c.id == found.channel)
                    .and_then(|c| suhina_model::device_at(&c.devices, &found.path))
                    .is_some_and(|d| d.enabled)
            })
        };
        // Taken in from a bypassed plug-in too, only not shown: the host sends notes when they
        // change, so they are there when it is switched on again.
        let (mut live, mut shown): (Vec<&crate::ara::Layout>, Vec<&crate::ara::Layout>) = (Vec::new(), Vec::new());
        for (key, instance) in &mut self.instances {
            if instance.status != PluginStatus::Running {
                continue;
            }
            let Some(layout) = &instance.ara_layout else { continue };
            // The notes it has are kept while its control half is lent out (an edit of its clips
            // going to it, an editor opening): the host sends notes only when they change, so
            // ones let go of then would not come back. New ones are taken in when it is home.
            live.push(layout);
            if enabled(*key) {
                shown.push(layout);
            }
            let Some(control) = instance.control.as_mut() else { continue };
            if let Some(revision) = control.ara_revision() {
                instance.ara_revision = revision;
            }
            if let Some(progress) = control.take_ara_analysis() {
                instance.ara_progress = progress;
            }
            for (region, notes) in control.take_ara_notes() {
                let Some(clip) = region.strip_prefix("clip-").and_then(|n| n.parse().ok()).map(suhina_model::ClipId)
                else {
                    continue;
                };
                if !layout.has_region(&region) {
                    continue;
                }
                suhina_plugins::trace!("app gets ara notes for {region}: {}", notes.len());
                match crate::ara::ClipNotes::new(notes) {
                    Some(notes) => self.ara_notes.insert(clip, notes),
                    None => self.ara_notes.remove(&clip),
                };
            }
        }
        let has = |layouts: &[&crate::ara::Layout], clip: &suhina_model::ClipId| {
            let region = format!("clip-{}", clip.0);
            layouts.iter().any(|l| l.has_region(&region))
        };
        self.ara_notes.retain(|clip, _| has(&live, clip));
        self.ara_notes_hidden = self.ara_notes.keys().filter(|clip| !has(&shown, clip)).copied().collect();
    }

    /// What an ARA plug-in on `track` is doing with its audio clips: its name, and how far its
    /// analysis has come, or `None` while it loads. `None` when it is doing neither.
    pub fn ara_activity(&self, track: suhina_model::TrackId) -> Option<(String, Option<f32>)> {
        self.instances.values().filter(|i| i.track == Some(track)).find_map(|i| {
            let name = i.plugin.as_ref().map_or_else(|| "The plug-in".to_string(), |p| p.0.clone());
            match &i.status {
                PluginStatus::Loading => Some((name, None)),
                PluginStatus::Running => i.ara_progress.map(|p| (name, Some(p))),
                _ => None,
            }
        })
    }

    /// The notes the ARA plug-in that edits `clip` found in it, for the arrangement to draw
    /// (#720): `None` when it has none, or its plug-in is bypassed or not running.
    pub fn clip_notes(&self, clip: suhina_model::ClipId) -> Option<&crate::ara::ClipNotes> {
        if self.ara_notes_hidden.contains(&clip) {
            return None;
        }
        self.ara_notes.get(&clip)
    }

    /// Notices plug-ins that crashed or hung, and now and then reads each one's state.
    fn watch(&mut self, notices: &mut Vec<String>) -> bool {
        let mut reroute = false;
        if self.checked.elapsed() < HEALTH_EVERY {
            return false;
        }
        self.checked = Instant::now();
        let save = self.saved.elapsed() >= self.save_every;
        if save {
            self.saved = Instant::now();
        }
        let mut to_save = Vec::new();
        for (key, instance) in self.instances.iter_mut() {
            let Some(control) = instance.control.as_mut() else { continue };
            if instance.status != PluginStatus::Running {
                continue;
            }
            let name = instance.plugin.as_ref().map_or("A plug-in", |p| p.0.as_str());
            match control.health() {
                Health::Running => {
                    instance.hung_since = None;
                    // Processing and MIDI can change state even without an editor, and not
                    // every format/plug-in sends dirty notifications. Refresh all states for
                    // backups. Defer an open ARA editor's expensive archive until it closes.
                    let editing_ara = instance.editor_open && instance.ara_layout.is_some();
                    if save && !editing_ara {
                        to_save.push(*key);
                    }
                }
                Health::Crashed => {
                    notices
                        .push(format!("{name} crashed; the project plays on without it (restart it from its device)"));
                    instance.status = PluginStatus::Crashed("its host process exited".into());
                    reroute |= instance.ara_layout.is_some();
                }
                Health::Hung if still_in_grace(&mut instance.hung_since, control.answered(), Instant::now()) => {}
                Health::Hung => {
                    instance.hung_since = None;
                    notices.push(format!(
                        "{name} stopped answering; the project plays on without it (restart it from its device)"
                    ));
                    instance.status = PluginStatus::Crashed("it stopped answering".into());
                    reroute |= instance.ara_layout.is_some();
                }
            }
        }
        // Kept by the control half for a restart; read where waiting does not matter.
        for key in to_save {
            let _busy_then_next_time = self.lend(key, read_state);
        }
        reroute
    }

    /// Forgets the state kept for a plug-in restart, as a Faust source change makes it stale.
    pub fn forget_state(&mut self, key: u64) -> Result<(), CommandError> {
        let instance = self.instances.get_mut(&key).ok_or("the device has no plug-in running")?;
        if let Some(control) = instance.control.as_mut() {
            control.forget_state();
        }
        Ok(())
    }

    /// Stops the running instances whose launch spec is `spec`, without touching the project:
    /// the next sync starts the devices that now name another spec (a collected Faust source)
    /// afresh, with their new path.
    pub fn forget_spec(&mut self, spec: &str) {
        let keys: Vec<u64> =
            self.instances.iter().filter(|(_, instance)| instance.spec == spec).map(|(key, _)| *key).collect();
        for key in keys {
            if let Some(instance) = self.instances.remove(&key)
                && let Some(control) = instance.control
            {
                self.stop(key, control);
            }
        }
    }

    /// Restarts the plug-in device `key` in a fresh host process with its last state, in the
    /// background; it plays again once it has started.
    pub fn restart(&mut self, key: u64) -> Result<(), CommandError> {
        let instance = self.instances.get_mut(&key).ok_or("the device has no plug-in running")?;
        if instance.status == PluginStatus::Missing {
            return Err("the plug-in is not installed; there is nothing to restart".into());
        }
        let Some(control) = instance.control.take() else {
            return match instance.status {
                // A failed restart may still have state newer than the saved project.
                PluginStatus::Failed(_) | PluginStatus::Crashed(_) => {
                    self.restart_with_state(key);
                    Ok(())
                }
                PluginStatus::Loading => Err("the plug-in is still starting".into()),
                _ => Err("the plug-in is busy; try again in a moment".into()),
            };
        };
        self.next_generation += 1;
        instance.restarted(self.next_generation);
        let (sender, generation) = (self.sender.clone(), self.next_generation);
        let spawned = std::thread::Builder::new().name("suhina-plugin-restart".into()).spawn(move || {
            let mut control = control;
            let (mut result, first_state) = match control.restart() {
                Ok(audio) => (Ok((control, audio, None)), None),
                Err(e) => (Err(e.to_string()), control.last_state().cloned()),
            };
            let listed = listed_after_start(&mut result);
            let _gone = sender.send(Started { key, generation, result, first_state, listed });
        });
        spawned.map(|_| ()).map_err(|e| CommandError::new(format!("could not restart the plug-in: {e}")))
    }

    /// How often the state of each running plug-in is read for backups and the unsaved-changes
    /// check (every 30 seconds unless set). For tests, which need not wait that long.
    pub fn set_save_every(&mut self, every: Duration) {
        self.save_every = every;
    }

    /// The window plug-in editors open over, owned by it (a Win32 `HWND`, an X11 window id):
    /// they float above it, have no taskbar entry of their own and go with it.
    pub fn set_owner(&mut self, owner: Option<u64>) {
        self.owner = owner;
    }

    /// Whether plug-in editors open embedded in the owner window's device panel rather than
    /// in windows of their own (the window's setting; nothing without an owner window).
    pub fn set_embedding(&mut self, embed: bool) {
        let embed = embed && self.owner.is_some();
        if self.embed == embed {
            return;
        }
        self.embed = embed;
        let to_move: Vec<u64> = self
            .instances
            .iter()
            // An ARA plug-in's editor goes its own way ([`Rack::set_ara_floating`]).
            .filter(|(_, i)| i.ara_sources.is_empty())
            .filter(|(_, i)| (i.editor_open && i.editor_embedded != embed) || (!embed && i.force_floating))
            .map(|(key, _)| *key)
            .collect();
        for key in to_move {
            if let Some(instance) = self.instances.get_mut(&key) {
                instance.force_floating = false;
            }
            if self.close_editor(key).is_ok()
                && let Some(instance) = self.instances.get_mut(&key)
            {
                instance.reopen_editor = true;
            }
        }
    }

    /// Takes the editor of the plug-in device `key`, one that edits clips, out of the window to
    /// float in one of its own (`float`), or back in. An open editor closes and opens again the
    /// new way; a closed one opens that way next time.
    pub fn set_ara_floating(&mut self, key: u64, float: bool) -> Result<(), CommandError> {
        let instance = self.instances.get_mut(&key).ok_or("the device's plug-in is not running")?;
        instance.ara_float = float;
        if !float {
            instance.force_floating = false;
        }
        if !instance.editor_open {
            self.open_editor(key)?;
        } else if instance.editor_embedded == float {
            self.close_editor(key)?;
            if let Some(instance) = self.instances.get_mut(&key) {
                instance.reopen_editor = true;
            }
        }
        Ok(())
    }

    /// The parameters of the plug-in device `key` as its plug-in lists them now (it waits for
    /// the host's answer), remembered so values set later can be kept in range. A resting
    /// frozen track's plug-in that is not running answers from its last kept listing.
    pub fn params(&mut self, key: u64) -> Result<Vec<suhina_plugins::ParamInfo>, CommandError> {
        // Out for its panel's listing: the list it gave last is as good, and nothing waits.
        if let Some(instance) = self.instances.get(&key)
            && instance.listing
            && let Some((list, _)) = &instance.listed
        {
            return Ok(list.to_vec());
        }
        if !self.instances.contains_key(&key)
            && let Some(cached) = self.resting_listings.get(&key)
        {
            return Ok(stable_listing(cached));
        }
        let list = self.running(key)?.params().map_err(|e| CommandError::new(e.to_string()))?;
        let driven = self.driven.get(&key).cloned().unwrap_or_default();
        if let Some(instance) = self.instances.get_mut(&key) {
            // The list it just gave is as good as the panel's: the lanes it has stop waiting, and
            // a listing already under way keeps its own and replaces this one when it ends.
            instance.keep_list(list.clone(), Instant::now(), &driven);
        }
        Ok(list)
    }

    /// The launch a background probe of the frozen track's plug-in `key` needs, when `key` is a
    /// plug-in on a frozen track of `project` and the rack has a plug-in environment.
    fn resting_probe_launch(&self, project: &Project, key: u64) -> Option<(Launch, Option<SavedState>)> {
        let devices = plugin_devices(project);
        let found = devices.iter().find(|d| d.key == key)?;
        if !found.track.is_some_and(|t| project.track(t).is_some_and(|t| t.frozen)) {
            return None;
        }
        let env = self.env.as_ref()?;
        let channel = project.channels.iter().find(|c| c.id == found.channel)?;
        let device = suhina_model::device_at(&channel.devices, &found.path)?;
        let (spec, group) = match &device.kind {
            DeviceKind::Faust { path } if std::path::Path::new(path).is_relative() => return None,
            DeviceKind::Faust { path } => {
                let spec = format!("faust:{path}");
                (spec.clone(), Some(spec))
            }
            _ => {
                let (matched, _) = find(&env.catalog, device)?;
                (matched.plugin.spec(), env.launch_group(&matched))
            }
        };
        let launch = Launch {
            host: env.host.clone(),
            plugin: spec,
            channels: 4,
            max_frames: MAX_BLOCK_FRAMES as u32,
            sample_rate: f64::from(if self.sample_rate > 0 { self.sample_rate } else { 48_000 }),
            timeout: LIST_START_TIMEOUT,
            group,
            ara: None,
        };
        Some((launch, saved_state(device)))
    }

    /// Takes in completed background listing probes, caching a successful answer for its resting
    /// frozen-track plug-in, remembering failures and reporting them as notices.
    fn receive_probes(&mut self, notices: &mut Vec<String>) {
        while let Ok(probed) = self.probes.try_recv() {
            self.probing.remove(&probed.key);
            match probed.result {
                Ok(cached) => {
                    self.probe_failures.remove(&probed.key);
                    if !self.instances.contains_key(&probed.key) {
                        self.resting_listings.insert(probed.key, cached);
                    }
                }
                Err(why) => {
                    let why = format!("the frozen track's plug-in could not list its parameters: {why}");
                    self.probe_failures.insert(probed.key, why.clone());
                    notices.push(why);
                }
            }
        }
    }

    /// Whether a background listing for `key` is in progress on a live instance or a resting
    /// frozen-track probe, or its probe failed and is remembered.
    pub(crate) fn listing_blocked(&self, key: u64) -> bool {
        self.probing.contains(&key)
            || self.probe_failures.contains_key(&key)
            || self.instances.get(&key).is_some_and(|instance| instance.listing)
    }

    /// Whether a background listing probe for `key` is running.
    pub fn listing_pending(&self, key: u64) -> bool {
        self.probing.contains(&key)
    }

    /// A cached parameter listing for `key` that needs no host call: a running instance's last
    /// listing, or a resting frozen-track plug-in's listing with its stable base values.
    pub(crate) fn cached_params(&self, key: u64) -> Option<Vec<suhina_plugins::ParamInfo>> {
        if let Some(instance) = self.instances.get(&key) {
            return instance.listed.as_ref().map(|(list, _)| list.to_vec());
        }
        self.resting_listings.get(&key).map(stable_listing)
    }

    /// Starts a background panel/read listing for a running plug-in instance with no cached
    /// listing yet, so a caller asking for its parameters never waits on the host.
    fn start_listing(&mut self, key: u64) -> Result<(), CommandError> {
        if self.instances.get(&key).is_some_and(|i| i.listing) {
            return Ok(());
        }
        let _ = self.running(key)?;
        if self.lend(key, |control| Done::Listed(control.params_within(LIST_TIMEOUT).ok())).is_err() {
            return Err("the plug-in is busy; try again in a moment".into());
        }
        if let Some(instance) = self.instances.get_mut(&key) {
            instance.listing = true;
            instance.listing_mapping = None;
            instance.list_tried = Some(Instant::now());
        }
        Ok(())
    }

    /// Starts a background listing for a pending mapping request, tagging the host read with
    /// the request token so a reply for another read cannot answer it.
    fn start_mapping_listing(&mut self, key: u64, token: u64) -> Result<(), CommandError> {
        if self.instances.get(&key).is_some_and(|i| i.listing) {
            return Ok(());
        }
        let _ = self.running(key)?;
        if self.lend(key, |control| Done::Listed(control.params_within(LIST_TIMEOUT).ok())).is_err() {
            return Err("the plug-in is busy; try again in a moment".into());
        }
        if let Some(instance) = self.instances.get_mut(&key) {
            instance.listing = true;
            instance.listing_mapping = Some(token);
            instance.list_tried = Some(Instant::now());
        }
        Ok(())
    }

    /// Takes in completed background probes and adds their failures to the rack's notices.
    fn receive_probed_listings(&mut self) {
        let mut noticed = Vec::new();
        self.receive_probes(&mut noticed);
        self.notices.extend(noticed);
    }

    /// The parameters of `key` for an explicit `device.pluginParams` command: a running plug-in
    /// is asked now and its answer waits; a frozen track's uncached resting plug-in still gets a
    /// background probe, and a cached resting listing answers at once.
    pub(crate) fn params_for_listing_command(
        &mut self,
        project: &Project,
        key: u64,
    ) -> Result<Vec<suhina_plugins::ParamInfo>, CommandError> {
        self.driven.insert(key, driven_param_set(project, key));
        self.receive_probed_listings();
        if self.instances.contains_key(&key) {
            return self.params(key);
        }
        self.resting_params_for_project(project, key)
    }

    /// The parameters of `key` for a read such as `lfo.list` or mapping metadata. A cached
    /// running listing answers at once while a stale one refreshes in the background; a frozen
    /// track's uncached resting plug-in gets a background probe. Never waits for a host on the
    /// calling thread.
    pub(crate) fn params_for_project(
        &mut self,
        project: &Project,
        key: u64,
    ) -> Result<Vec<suhina_plugins::ParamInfo>, CommandError> {
        self.driven.insert(key, driven_param_set(project, key));
        self.receive_probed_listings();
        if self.instances.contains_key(&key) {
            let now = Instant::now();
            let (listing, due) =
                self.instances.get(&key).map_or((false, false), |instance| (instance.listing, instance.list_due(now)));
            if !listing && due {
                self.list_params(key);
            }
            if let Some(list) = self.cached_params(key) {
                return Ok(list);
            }
            if !listing {
                self.start_listing(key)?;
            }
            return Err(LISTING_BACKGROUND.into());
        }
        self.resting_params_for_project(project, key)
    }

    /// The parameters of `key` for writing the base of the mapping `mapping`. When `needs_fresh`
    /// is true, a running plug-in must answer a host read started for that mapping request before
    /// its cached values are trusted, so a preset loaded in its editor without parameter reports
    /// is not recorded as the old value. Never waits for a host on the calling thread.
    pub(crate) fn params_for_mapping(
        &mut self,
        project: &Project,
        key: u64,
        mapping: MappingKey,
        needs_fresh: bool,
    ) -> Result<Vec<suhina_plugins::ParamInfo>, CommandError> {
        if !needs_fresh {
            if let Some(instance) = self.instances.get_mut(&key) {
                // A mapping edit that does not write a fresh base still supersedes an earlier
                // pending mapping listing.
                instance.mapping_listing = None;
            }
            return self.params_for_project(project, key);
        }
        self.driven.insert(key, driven_param_set(project, key));
        self.receive_probed_listings();
        if !self.instances.contains_key(&key) {
            return self.resting_params_for_project(project, key);
        }
        if self.instances.get(&key).is_some_and(|instance| instance.status != PluginStatus::Running) {
            let _ = self.running(key)?;
        }
        let (token, ready) = {
            let Some(instance) = self.instances.get_mut(&key) else {
                return Err("the device's plug-in is not running".into());
            };
            let token = match instance.mapping_listing {
                Some(request) if request.mapping == mapping => request.token,
                _ => {
                    instance.next_mapping_request = instance.next_mapping_request.wrapping_add(1);
                    if instance.next_mapping_request == 0 {
                        instance.next_mapping_request = 1;
                    }
                    let token = instance.next_mapping_request;
                    instance.mapping_listing = Some(MappingListing { token, mapping, ready: false });
                    token
                }
            };
            let ready = instance.mapping_listing.is_some_and(|request| request.token == token && request.ready);
            (token, ready)
        };
        if ready {
            if let Some(list) = self.cached_params(key) {
                if let Some(instance) = self.instances.get_mut(&key) {
                    instance.mapping_listing = None;
                }
                return Ok(list);
            }
            if let Some(instance) = self.instances.get_mut(&key)
                && let Some(request) = instance.mapping_listing.as_mut()
                && request.token == token
            {
                request.ready = false;
            }
        }
        if self.instances.get(&key).is_some_and(|instance| instance.listing) {
            // Wait for the listing under way. If it was started for another request or for the
            // panel, its reply is discarded for mapping and the next retry starts this request's
            // own read; a busy control half is likewise retried by the caller.
            return Err(LISTING_BACKGROUND.into());
        }
        let _ = self.start_mapping_listing(key, token);
        Err(LISTING_BACKGROUND.into())
    }

    /// Answers from a resting frozen track's plug-in listing, starting its background probe when
    /// none is cached or reporting its remembered failure.
    fn resting_params_for_project(
        &mut self,
        project: &Project,
        key: u64,
    ) -> Result<Vec<suhina_plugins::ParamInfo>, CommandError> {
        if self.resting_listings.contains_key(&key) {
            return self.cached_params(key).ok_or_else(|| "the plug-in's parameters are missing".into());
        }
        if let Some(why) = self.probe_failures.get(&key) {
            return Err(why.clone().into());
        }
        if self.only.is_none_or(|only| only == key)
            && let Some((launch, state)) = self.resting_probe_launch(project, key)
        {
            if !self.probing.contains(&key) {
                let sender = self.probe_sender.clone();
                let spawned = std::thread::Builder::new().name("suhina-plugin-list".into()).spawn(move || {
                    let result = probe_listing(launch, state);
                    let _ = sender.send(ProbedListing { key, result });
                });
                if let Err(error) = spawned {
                    return Err(format!("could not start listing the plug-in's parameters: {error}").into());
                }
                self.probing.insert(key);
            }
            return Err(
                "the frozen track's plug-in is listing its parameters in the background; try again when it has answered"
                    .into(),
            );
        }
        self.params(key)
    }

    /// Starts only the plug-in device `key` from now on, none of the project's others (`None`:
    /// every one, the default): for a tool that works on one device of a project
    /// (`suhina-cli plugin edit-device`), which need not wait for the rest to load.
    pub fn only(&mut self, key: Option<u64>) {
        self.only = key;
    }

    /// Whether the plug-in device `key` was stopped to be loaded again with its track's clips
    /// (a plug-in found to edit clips as it loaded, ADR 0033): it starts again by itself, so a
    /// caller waiting for it to run keeps waiting.
    pub fn reloading(&self, key: u64) -> bool {
        self.rebinding.contains(&key)
    }

    pub(crate) fn ara_stamp(&self, key: u64) -> Option<(u64, u64, u64)> {
        let i = self.instances.get(&key)?;
        (i.status == PluginStatus::Running && i.editor_open && i.ara_progress.is_none() && i.ara_layout.is_some())
            .then_some((i.generation, i.ara_revision, i.param_revision))
    }

    pub(crate) fn render_reader(&mut self, key: u64) -> Result<suhina_plugins::RenderReader, CommandError> {
        Ok(self.running(key)?.render_reader())
    }

    /// Reads the state and parameters of the plug-in device `key` on a thread of its own and
    /// sends them on the channel returned (`None` there when it did not answer). The window
    /// thread never waits for it: a host placing an embedded editor waits for the window's
    /// thread, which must not be waiting for the host meanwhile. `Ok(None)` while the control
    /// half is out for other work; ask again on a later frame.
    pub(crate) fn read_capture(
        &mut self,
        key: u64,
    ) -> Result<Option<Receiver<Option<crate::AraCapture>>>, CommandError> {
        let instance = self.instances.get(&key).ok_or("the device's plug-in is not running")?;
        if instance.status == PluginStatus::Running && instance.control.is_none() {
            return Ok(None);
        }
        self.running(key)?;
        let (send, answer) = mpsc::channel();
        self.lend(key, move |control| {
            let state = control.save_state().ok();
            let params = control.params().ok();
            let capture = state.clone().zip(params).map(|(state, params)| crate::AraCapture { state, params });
            let _unheard = send.send(capture);
            Done::Saved(state)
        })?;
        Ok(Some(answer))
    }

    /// The state of the plug-in device `key` as its plug-in gives it now, waiting for its
    /// answer. Unlike the states read for saving a project, never one read earlier: an error
    /// when the plug-in is not running or does not answer.
    pub fn state_now(&mut self, key: u64) -> Result<SavedState, CommandError> {
        self.running(key)?.save_state().map_err(|e| CommandError::new(e.to_string()))
    }

    /// Hands `state` to the running plug-in device `key`, as a preset file gives it
    /// (`device.loadPreset`), waiting for its answer, then lists its parameters again so the
    /// kept bases follow the preset for every parameter no lane or mapping drives. The plug-in
    /// keeps the state it had when it does not take the new one, and the error says so.
    pub(crate) fn load_state(&mut self, project: &Project, key: u64, state: SavedState) -> Result<(), CommandError> {
        self.driven.insert(key, driven_param_set(project, key));
        let driven = self.driven.get(&key).cloned().unwrap_or_default();
        let (result, listed) = {
            let plugin = self.running(key)?;
            let result = plugin.load_state(state).map_err(|e| CommandError::new(e.to_string()));
            let listed = result.as_ref().ok().and_then(|()| plugin.params_within(LIST_TIMEOUT).ok());
            (result, listed)
        };
        result?;
        if let Some(list) = listed
            && let Some(instance) = self.instances.get_mut(&key)
        {
            instance.keep_list(list, Instant::now(), &driven);
        }
        Ok(())
    }

    /// Hands the preset file at `path`, one only the plug-in itself reads, to the plug-in device
    /// `key` as a file dropped on its editor's window
    /// (`docs/spec/plugin-hosting.md` › Presets only the plug-in reads). The editor opens for it;
    /// a plug-in that is still starting or busy gets the file when it can. A plug-in that does
    /// not take it is told of by [`Rack::sync`].
    pub(crate) fn hand_file(&mut self, key: u64, path: PathBuf) -> Result<(), CommandError> {
        self.files.insert(key, path);
        self.hand_waiting(key)
    }

    /// [`Rack::hand_file`] for a plug-in that must be running already.
    pub(crate) fn load_file(&mut self, key: u64, path: PathBuf) -> Result<(), CommandError> {
        if !self.instances.get(&key).is_some_and(|i| i.status == PluginStatus::Running) {
            self.running(key)?;
        }
        self.hand_file(key, path)
    }

    /// Takes the file waiting for plug-in device `key` one step on: opens the editor, or hands the
    /// file to the open one. Nothing while the plug-in starts or its control half is out:
    /// [`Rack::receive`] and [`Rack::take_returned`] ask again.
    fn hand_waiting(&mut self, key: u64) -> Result<(), CommandError> {
        if !self.files.contains_key(&key) {
            return Ok(());
        }
        let Some(control) =
            self.instances.get_mut(&key).filter(|i| i.status == PluginStatus::Running).and_then(|i| i.control.as_mut())
        else {
            return Ok(());
        };
        if !control.editor_open() {
            match self.open_editor(key) {
                Ok(Some(_)) => {}
                Ok(None) => return Ok(()),
                Err(e) => {
                    self.files.remove(&key);
                    return Err(e);
                }
            }
        }
        let Some(path) = self.files.remove(&key) else { return Ok(()) };
        self.lend(key, move |control| Done::FileHanded(control.drop_file(&path).map_err(|e| e.to_string())))
    }

    /// The distance between two values of stepped parameter `id` of the plug-in device `key`:
    /// `None` for a continuous one, or before its parameters are listed.
    pub fn param_grid(&self, key: u64, id: u32) -> Option<f64> {
        self.instances.get(&key)?.grids.as_ref()?.iter().find(|(i, _)| *i == id).map(|&(_, grid)| grid)
    }

    /// The range of parameter `id` of the plug-in device `key`: `None` when its parameters
    /// have not been listed, `Some(None)` when they have and it has no such parameter.
    pub fn param_range(&self, key: u64, id: u32) -> Option<Option<(f64, f64)>> {
        if let Some(instance) = self.instances.get(&key) {
            if let Some(ranges) = instance.ranges.as_ref() {
                return Some(ranges.iter().find(|(i, _, _)| *i == id).map(|&(_, min, max)| (min, max)));
            }
            return None;
        }
        let cached = self.resting_listings.get(&key)?;
        Some(cached.listed.iter().find(|p| p.id == id).map(|p| (p.min.min(p.max), p.max.max(p.min))))
    }

    /// Opens the editor of the plug-in device `key`; returns the size of its inside. Over an
    /// owner window (the desktop app's) it opens on a thread of its own and `None` comes back
    /// at once: the host making a window that the app's window owns waits for the app's window
    /// thread, which must not be waiting for the host meanwhile. Embedded (the setting), it
    /// opens hidden inside that window until [`Rack::place_editors`] puts it somewhere.
    /// What the editor of the plug-in device `key` is called when it opens.
    pub(crate) fn name_editor(&mut self, key: u64, title: String) {
        if let Some(instance) = self.instances.get_mut(&key) {
            instance.editor_title = Some(title);
        }
    }

    pub fn open_editor(&mut self, key: u64) -> Result<Option<(u32, u32)>, CommandError> {
        if self.lent_out(key, true) {
            return Ok(None);
        }
        self.running(key)?;
        match self.owner {
            Some(owner) => {
                // A plug-in that edits clips opens in the clip's place in the window, as a host
                // with a built-in pitch editor does, unless it was taken out to float.
                let embed = self.instances.get(&key).is_some_and(|i| {
                    let wanted = if i.ara_sources.is_empty() { self.embed } else { !i.ara_float };
                    wanted && !i.force_floating
                });
                let title = self.instances.get(&key).and_then(|i| i.editor_title.clone());
                self.lend(key, move |control| {
                    let opened = match &title {
                        _ if embed => control.open_editor_embedded(owner),
                        Some(title) => control.open_editor_titled(Some(owner), title),
                        None => control.open_editor_owned(Some(owner)),
                    };
                    Done::Opened(opened.map_err(|e| e.to_string()))
                })?;
                if let Some(instance) = self.instances.get_mut(&key) {
                    instance.editor_embedded = embed;
                    instance.placement_sent = None;
                }
                Ok(None)
            }
            None => self.running(key)?.open_editor().map(Some).map_err(|e| CommandError::new(e.to_string())),
        }
    }

    /// Whether the plug-in device `key` runs bound to an ARA document of its track's clips.
    pub fn edits_clips(&self, key: u64) -> bool {
        self.instances.get(&key).is_some_and(|i| i.status == PluginStatus::Running && !i.ara_sources.is_empty())
    }

    /// The room in pixels the window has for the embedded editors of these plug-in devices,
    /// which are asked to fit it (a plug-in that lets its editor be resized takes it, within
    /// its limits). Told to the hosts now where it can be, else at the next [`Rack::sync`].
    pub fn fit_editors(&mut self, wanted: &[(u64, (u32, u32))]) {
        for (key, size) in wanted {
            if let Some(instance) = self.instances.get_mut(key)
                && instance.editor_open
                && instance.editor_embedded
            {
                instance.fit_wanted = Some(*size);
            }
        }
        self.send_placements();
    }

    /// Which region (`clip-<id>`) the plug-in device `key`, one that edits clips, should show
    /// as selected in its editor; `None` selects nothing. Told to it now where it can be, else
    /// at the next [`Rack::sync`], and again whenever it is loaded again. Never waits.
    pub fn select_ara(&mut self, key: u64, region: Option<String>) {
        if self.ara_selection.get(&key) == Some(&region) {
            return;
        }
        self.ara_selection.insert(key, region);
        self.send_placements();
    }

    /// Where the window shows the embedded editors this frame, by plug-in device key; every
    /// other embedded editor is hidden (its device is not in the panel). Told to the hosts now
    /// where it can be (and the place changed), otherwise at the next [`Rack::sync`]. Never
    /// waits for a host. Nothing for editors in windows of their own.
    pub fn place_editors(&mut self, shown: &[(u64, Placement)]) {
        for (key, instance) in &mut self.instances {
            if !instance.editor_embedded || !instance.editor_open {
                continue;
            }
            let placement = shown.iter().find(|(k, _)| k == key).map_or(Placement::HIDDEN, |(_, p)| *p);
            instance.placement_wanted = Some(placement);
            if instance.placement_sent == Some(placement) {
                continue;
            }
            if instance.send_placement(placement) {
                instance.placement_sent = Some(placement);
            }
        }
    }

    /// Closes the editor of the plug-in device `key`; with an owner window, on a thread of
    /// its own, like opening it.
    pub fn close_editor(&mut self, key: u64) -> Result<(), CommandError> {
        if self.lent_out(key, false) {
            return Ok(());
        }
        self.running(key)?;
        if self.owner.is_some() {
            return self.lend(key, |control| Done::Closed(control.close_editor().map_err(|e| e.to_string())));
        }
        self.running(key)?.close_editor().map_err(|e| CommandError::new(e.to_string()))
    }

    /// Whether plug-in `key` cannot take the editor's opening or closing now: its control half
    /// is out on a thread of its own, it is still starting, or it is being loaded again with its
    /// track's clips. The editor `open` (or closed) is then remembered and done when it can be
    /// ([`Rack::take_returned`], [`Rack::receive`]), so a click then never says it is busy or
    /// still starting.
    fn lent_out(&mut self, key: u64, open: bool) -> bool {
        // Being loaded again with its track's clips: its editor opens (or stays shut) once it is.
        if self.rebinding.contains(&key) && !self.instances.contains_key(&key) {
            if open {
                self.reopen_after_rebind.insert(key);
            } else {
                self.reopen_after_rebind.remove(&key);
            }
            return true;
        }
        let Some(instance) = self.instances.get_mut(&key) else { return false };
        // Still starting, or busy on another thread: the editor follows when it is free.
        let out = instance.status == PluginStatus::Loading
            || (instance.status == PluginStatus::Running && instance.control.is_none());
        if out {
            instance.editor_wanted = Some(open);
        }
        out
    }

    fn running(&mut self, key: u64) -> Result<&mut Plugin, CommandError> {
        let instance = self.instances.get_mut(&key).ok_or("the device's plug-in is not running")?;
        match &instance.status {
            PluginStatus::Running => {
                instance.control.as_mut().ok_or_else(|| "the plug-in is busy; try again in a moment".into())
            }
            PluginStatus::Loading => Err("the plug-in is still starting".into()),
            PluginStatus::Missing => Err("the plug-in is not installed".into()),
            PluginStatus::Crashed(why) => Err(format!("the plug-in crashed ({why}); restart it first").into()),
            PluginStatus::Failed(why) => Err(format!("the plug-in could not start: {why}").into()),
        }
    }

    /// Waits until no plug-in is starting any more, taking each in as it comes (tests, and
    /// callers that need every plug-in before going on). It blocks on the starts' own reports,
    /// so a slow machine only makes it take longer (AGENTS.md › Tests are the gate).
    pub fn wait_started(&mut self, project: &Project, audio: &AudioPool, player: &mut Player) -> Vec<String> {
        let mut notices = self.sync(project, audio, Some(player));
        while self.instances.values().any(|i| i.status == PluginStatus::Loading) {
            // Each start reports on the rack's channel, also one that fails (`spawn_start`,
            // `Rack::restart`), within its launch's timeout: wait for the next report there, not
            // on a clock, and leave it on the channel for the sync that takes it in.
            let Ok(started) = self.receiver.recv() else { break };
            if self.sender.send(started).is_err() {
                break;
            }
            notices.extend(self.sync(project, audio, Some(player)));
        }
        notices
    }
}

/// What the status bar says about plug-ins that were not found: why, when the catalog is empty
/// (no scan yet, or the host to scan with is missing), else which.
fn missing_notice(env: &PluginEnv, missing: &[String]) -> String {
    if env.catalog.plugins().next().is_none() {
        if !env.host.exists() {
            return format!(
                "{} plug-ins cannot be looked for: the plug-in host {} is missing",
                missing.len(),
                env.host.display()
            );
        }
        return format!(
            "{} plug-ins cannot be found yet: no plug-in scan has run (Settings › Plug-ins › Scan)",
            missing.len()
        );
    }
    format!(
        "{} plug-in{} not installed, kept with {} settings: {}",
        missing.len(),
        if missing.len() == 1 { " is" } else { "s are" },
        if missing.len() == 1 { "its" } else { "their" },
        missing.join(", ")
    )
}

/// Reads a plug-in's state; its control half keeps it for a restart.
fn read_state(control: &mut Plugin) -> Done {
    Done::Saved(control.save_state().ok())
}

/// Starts a plug-in on a thread of its own and sends the result.
fn spawn_start(sender: Sender<Started>, key: u64, generation: u64, launch: Launch, state: Option<SavedState>) {
    let fallback = sender.clone();
    suhina_plugins::trace!(
        "rack starts key {key} generation {generation} ara {} (regions {})",
        launch.ara.is_some(),
        launch.ara.as_ref().map_or(0, |a| a.regions.len())
    );
    let spawned = std::thread::Builder::new().name("suhina-plugin-start".into()).spawn(move || {
        let mut result = start(launch, state, false, Plugin::start_live).map_err(|e| e.to_string());
        suhina_plugins::trace!("rack started key {key} generation {generation}: {:?}", result.as_ref().map(|_| ()));
        let first_state = result.as_mut().ok().and_then(|(plugin, _, _)| plugin.save_state().ok());
        let listed = listed_after_start(&mut result);
        let _gone = sender.send(Started { key, generation, result, first_state, listed });
    });
    if let Err(e) = spawned {
        let result = Err(format!("no thread to start it on: {e}"));
        let _gone = fallback.send(Started { key, generation, result, first_state: None, listed: None });
    }
}

/// The parameters a plug-in that just started lists, read on the thread that started it, while
/// its control half is still that thread's.
fn listed_after_start(
    result: &mut Result<(Plugin, PluginAudio, Option<String>), String>,
) -> Option<Vec<suhina_plugins::ParamInfo>> {
    let (plugin, _, _) = result.as_mut().ok()?;
    plugin.params_within(LIST_TIMEOUT).ok()
}

/// Starts the plug-in `launch` names and gives it `state`. A plug-in that refuses the state
/// still runs, with its own defaults; the reason comes back.
fn start(
    launch: Launch,
    state: Option<SavedState>,
    render: bool,
    load: fn(Launch) -> Result<(Plugin, PluginAudio), PluginError>,
) -> Result<(Plugin, PluginAudio, Option<String>), PluginError> {
    let (mut plugin, audio) = load(launch)?;
    let mut refused = None;
    if let Some(state) = state {
        match if render { plugin.load_render_state(state) } else { plugin.load_state(state) } {
            Ok(()) => {}
            Err(PluginError::Host(why)) => refused = Some(why),
            Err(other) => return Err(other),
        }
    }
    Ok((plugin, audio, refused))
}

/// Starts a plug-in in the background, asks it for its parameter list and stops it again, for
/// mapping a frozen track's plug-in after a project reopen. Runs on the probe's own worker thread.
fn probe_listing(launch: Launch, state: Option<SavedState>) -> Result<CachedListing, String> {
    let (mut plugin, audio, _refused) = start(launch, state, false, Plugin::start_background)
        .map_err(|e| format!("the target plug-in could not start to list its parameters: {e}"))?;
    let list = plugin
        .params_within(LIST_TIMEOUT)
        .map_err(|e| format!("the target plug-in could not list its parameters: {e}"))?;
    drop(audio);
    drop(plugin);
    let listed: Arc<[suhina_plugins::ParamInfo]> = list.into();
    let param_info = param_info(&listed);
    Ok(CachedListing { listed, param_info })
}

/// The title of `device`'s editor window, from the project as it is now.
pub(crate) fn editor_title_of(project: &Project, device: &suhina_engine::PluginDevice) -> String {
    let track = match device.track {
        Some(suhina_model::TrackId::MAIN) => "Main".to_string(),
        Some(track) => project.shown_track_name(track),
        None => String::new(),
    };
    let name = project
        .channel(device.channel)
        .and_then(|c| suhina_model::device_at(&c.devices, &device.path))
        .map_or("", |d| d.name.as_str());
    editor_title(&track, name)
}

/// What an editor's window says: the track as the views show it, and the plug-in's name unless
/// the track's already says it, so "2 Serum 2" for Serum 2 on the track "# Serum 2" and
/// "2 Bass – Serum 2" on "# Bass", which tells two plug-ins of one track apart.
fn editor_title(track: &str, plugin: &str) -> String {
    if track.is_empty() {
        plugin.to_string()
    } else if track.contains(plugin) {
        track.to_string()
    } else {
        format!("{track} – {plugin}")
    }
}

#[cfg(test)]
#[path = "rack_tests.rs"]
mod tests;
