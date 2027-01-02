// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The main window: tabs for the open projects (ADR 0007), the control bar, the Launcher or
//! Arrangement view and the status bar around the active project.
//! Every change goes through `Session::execute` (AGENTS.md rule 6); the window only reads the
//! project and the engine's monitor to draw them.

mod actions;
mod application_bar;
mod ara_cache;
mod audio_settings;
mod background;
mod browser_panel;
pub mod closing_dialog;
mod color_window;
mod control_bar;
mod detail_area;
use detail_area::DetailInsets;
mod drops;
pub use drops::is_theme_package;
pub mod export_dialog;
mod exports;
pub mod folder_drop_dialog;
mod group_removal_dialog;
mod keys;
pub mod loading_dialog;
mod memory_trace;
mod menu_bar;
pub mod menus;
pub mod missing_files;
mod mixer_area;
pub mod name_clash_dialog;
mod overviews;
mod pad_controller;
mod plugin_configure_dialog;
mod plugin_host;
pub mod project_dialog;
mod quick_add;
mod running_copies;
mod source_editor;
pub mod splash;
pub mod start_panel;
mod tabs;
mod themed_toolbar;
mod typing_keys;
mod unfreeze_dialog;
mod window_layout;

use crate::kit::native_css::Region;
pub mod updates;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{Align2, Id, Key, Pos2, Rect, Sense, Ui, Vec2};
use serde_json::{Value, json};
use suhina_engine::model::{ClipId, DeviceId, TrackId};
use suhina_session::{CommandKind, ExportGather, PluginStatus, ProjectId, Projects, Session};

use crate::app::export_dialog::{ExportChoice, ExportDialog, ExportJob};
use crate::app::folder_drop_dialog::FolderDropChoice;
use crate::app::name_clash_dialog::NameClashChoice;
use crate::app::project_dialog::{
    AboutChoice, AgentChoice, AraEditsChoice, Choice, DialogState, Lists, RecoveryChoice, SaveChoice, SaveFormat,
    SavePrompt, UnsavedChoice,
};
use crate::app::start_panel::{AudioSummary, StartChoice, StartState};
use crate::arrangement::arrangement_view::{self, ArrangementViewState};
use crate::arrangement::timeline::{Folds, Timeline};
use crate::browser::browser_view;
use crate::browser::{BrowserState, ResultsMode};
use crate::detail::detail_view::{self, ClipRef};
use crate::detail::follow_view;
use crate::detail::piano_roll::{self, PianoRollState};
use crate::interaction::drop::{self, BrowserItem, DropProbe, DropTarget};
use crate::interaction::grid::{SlotState, TrackGrid};
use crate::interaction::pick::{PickField, PickRequest};
use crate::interaction::status::Status;
use crate::kit::motion;
use crate::kit::theme::{self, PAD};
use crate::kit::widgets::{self, Action, Drag};
use crate::session::session_view::{self, SessionViewState, Step};
use crate::settings::keymap::Keymap;
use crate::settings::settings_view::{self, About, PageState, PluginRequest, PluginsView, Sources};
use crate::settings::themes::{FileAction, ThemeEntry, Themes};
use crate::settings::view_settings::FolderDrop;
use crate::settings::{
    AtStart, DeviceLayout, EditorPlacement, MixerControls, OnOpen, PianoRollTop, PlayFrom, Settings, Side,
};

use self::actions::*;
use self::browser_panel::*;
use self::control_bar::ram_text;
use self::drops::*;
use self::keys::*;

/// Launch quantisation choices, as `launcher.setQuantization` takes them.
pub(crate) const QUANTIZATION: [&str; 14] = [
    "none", "8 bars", "4 bars", "2 bars", "1 bar", "1/2", "1/2T", "1/4", "1/4T", "1/8", "1/8T", "1/16", "1/16T", "1/32",
];
/// The quantisation of a session before anything is set.
const DEFAULT_QUANTIZATION: &str = "1 bar";

/// Height of the tab row, shown while two or more projects are open.
const TABS: f32 = 22.0;
/// How many recent projects File › Open recent lists.
const RECENT_IN_MENU: usize = 10;
/// The projects a closing window is letting go of: their names and threads.
type LettingGo = Vec<(String, std::thread::JoinHandle<()>)>;

/// How long frames keep coming after a transport command, for the audio thread to take it at a large buffer.
const ACTION_SETTLE: std::time::Duration = std::time::Duration::from_millis(300);
/// How long a closing window waits for its projects' plug-ins to be let go of before it closes
/// anyway ([`closing_dialog`]).
const QUIT_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
/// The detail area's height in a row, by default, and the splitter between it and the view.
const DETAIL_HEIGHT: f32 = 200.0;
/// How long the browser takes to slide in or out, with animations on (#708).
const BROWSER_SLIDE: f32 = 0.18;
/// The least the view keeps above the detail area; pulled past it, the piano roll goes to the top.
const MIN_VIEW: f32 = 160.0;
const SPLITTER: f32 = 6.0;

/// How dark the window gets while a project file is dragged over it.
const DROP_DIM: f32 = 0.45;

/// How a project the user asked to open is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenAs {
    NewTab,
    /// In place of the active project, which is closed.
    Replace,
}

/// A new project the user asked for, for the app to make and open in a new tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewProject {
    /// A blank project with `returns` FX tracks (#898).
    Blank { returns: u8 },
    /// An untitled project made from this template file.
    Template(PathBuf),
}

enum AraWork {
    // Let the window present the destination before reading the native editor's archive.
    Opening {
        spec: String,
        announced: bool,
    },
    // The editor's edit is read on a thread of the rack's; `answer` is `None` until the
    // editor was free to be asked. The window thread never waits for its host.
    Reading {
        spec: String,
        selected: Option<usize>,
        answer: Option<std::sync::mpsc::Receiver<Option<suhina_session::AraCapture>>>,
    },
    Rendering(std::sync::mpsc::Receiver<Result<suhina_session::AraRender, String>>),
}

struct RenderingAra {
    progress: std::sync::Arc<std::sync::atomic::AtomicU8>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    source: String,
    destination: Option<String>,
    project: ProjectId,
    track: TrackId,
    clip: ClipId,
    work: AraWork,
}

struct RunningScan {
    receive: std::sync::mpsc::Receiver<ScanDone>,
    progress: std::sync::Arc<suhina_plugins::scan::ScanProgress>,
    started: std::time::Instant,
}

/// A finished plug-in scan: the library with its new catalog, and how many files were read and
/// failed, or why the scan could not run.
struct ScanDone {
    library: suhina_plugins::library::Library,
    report: Result<(usize, usize), String>,
}

/// The handle between the browser and the view.
const BROWSER_HANDLE: f32 = 4.0;
/// How long a carried clip hovers over the other view's name before the window switches to it,
/// in seconds (`docs/spec/ui-session-view.md` › Between the views).
const SWITCH_HOVER: f64 = 0.5;

/// A quick-add waiting on sample decoding: the track it targets (`None` for a new track) and
/// the name the status bar calls what was added.
#[derive(Debug, Clone)]
struct QuickAddDrop {
    name: String,
    track: Option<TrackId>,
}

/// A drop whose samples are being decoded on another thread before its commands run.
struct PendingDrop {
    /// Keep a refused second action visible when the first one finishes.
    retry: Option<&'static str>,
    project: Option<ProjectId>,
    commands: Vec<(&'static str, serde_json::Value)>,
    /// The kit, pad or Sampler the commands target, checked when decoding finishes.
    guards: Vec<DropGuard>,
    /// A palette choice whose samples are being decoded, to finish as the palette does.
    quick_add: Option<QuickAddDrop>,
    /// Each decoded file (a Stems file once per audio track, with its stream number).
    decoded: std::sync::mpsc::Receiver<Vec<DecodedDrop>>,
}

type DecodedDrop = (PathBuf, Option<u16>, std::sync::Arc<suhina_engine::AudioData>, crate::kit::waveform::Peaks);

/// A project's view state, kept while another project's tab is showing.
#[derive(Default)]
struct Stash {
    view: SessionViewState,
    arrangement: Option<ArrangementViewState>,
    selected_device: Option<(TrackId, detail_view::DeviceAt)>,
    device_focus: bool,
    device_picks: Vec<(TrackId, detail_view::DeviceAt)>,
    /// The project's edit count when the picks were stashed: a project changed while inactive
    /// can have moved a device into a picked index.
    device_changes: u64,
    piano_roll: PianoRollState,
    revision: u64,
    timeline: Option<(u64, Folds, Timeline)>,
    waveforms: std::sync::Arc<crate::kit::waveform::Waveforms>,
}

/// The piano roll's settings that belong to the window, not a project or clip: they stay as they
/// are while tabs switch, as the note tools' and quantise's docs say.
struct PianoRollWindow {
    quantize: crate::detail::piano_roll::QuantizeSettings,
    tools: crate::detail::midi_tools::ToolSettings,
    tools_open: bool,
    tools_tab: crate::detail::midi_tools::ToolsTab,
    transform: crate::detail::midi_tools::Transform,
}

impl Default for PianoRollWindow {
    fn default() -> Self {
        Self {
            quantize: crate::detail::piano_roll::QuantizeSettings::default(),
            tools: crate::detail::midi_tools::ToolSettings::default(),
            // `PianoRollState` starts with the tools part open.
            tools_open: true,
            tools_tab: crate::detail::midi_tools::ToolsTab::default(),
            transform: crate::detail::midi_tools::Transform::default(),
        }
    }
}

/// Gives `found` the path of every device in `devices`, or in a group's branches, that `ids` names.
fn find_devices(
    devices: &[suhina_engine::model::Device],
    ids: &[suhina_engine::model::DeviceId],
    path: &mut Vec<usize>,
    found: &mut dyn FnMut(&[usize]),
) {
    for (index, device) in devices.iter().enumerate() {
        path.push(index);
        if ids.contains(&device.id) {
            found(path);
        }
        for (branch, inside) in device.as_group().into_iter().flat_map(|group| group.branches.iter().enumerate()) {
            path.push(branch);
            find_devices(&inside.devices, ids, path, found);
            path.pop();
        }
        path.pop();
    }
}

/// A clip carried from one view to the other with the mouse: where it comes from, and its name
/// for the label beside the pointer.
#[derive(Debug, Clone, PartialEq)]
struct Carry {
    from: CarryFrom,
    name: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum CarryFrom {
    Arrangement {
        track: TrackId,
        clip: ClipId,
    },
    /// Scene from 0.
    Slot {
        track: TrackId,
        scene: usize,
    },
}

/// The main view; Tab switches between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Session,
    Arrangement,
}

/// The Settings dialog at most: the page list, the page and their margins wide, and tall enough
/// for the longest page on a common screen.
const SETTINGS_SIZE: Vec2 = Vec2::new(772.0, 720.0);
/// The plug-in manager's size where the window has room: wider than Settings, for its library
/// sidebar, its table and the selected plug-in's panel side by side (#1461).
const MANAGER_SIZE: Vec2 = Vec2::new(1180.0, 760.0);

/// A project with unsaved changes the user is leaving, and what happens once they answered.
#[derive(Debug, Clone, PartialEq)]
struct Leaving {
    project: ProjectId,
    then: AfterLeaving,
}

#[derive(Debug, Clone, PartialEq)]
enum AfterLeaving {
    /// Close its tab.
    Close,
    /// Open this file in its place.
    Replace(PathBuf),
    /// Quit; the projects already answered for are not asked about again.
    Quit(Vec<ProjectId>),
}

/// A project about to be left (its tab closed, or another project opened in its place) whose
/// plug-ins are being read, a frame at a time, for edits made in their own windows: the window
/// keeps drawing meanwhile, and the leaving goes on once the read is done (`Rack::poll_edits`).
#[derive(Debug, Clone)]
struct LeaveCheck {
    project: ProjectId,
    then: LeaveThen,
}

#[derive(Debug, Clone)]
enum LeaveThen {
    /// Open this file in its place.
    Replace(PathBuf),
    /// Run this `project.close` again, its check done.
    Close(Action),
}

/// A folder's packs ([docs/spec/nam-amp-and-cab.md] › Folders › Packs): its subfolders, each
/// with its `extension` files name-sorted (the pack is skipped when it holds none), then the
/// files beside the packs as `(entered directly)`. At most 2000 files a pack. The folder is
/// re-read only when `folder_writes` changed; a pack, when its own writes changed.
/// The folder's packs, the two shapes the everyday library carries
/// ([docs/spec/nam-amp-and-cab.md] › Folders › Packs): a pack-sized folder directly under the
/// folder in Settings, files right in it (the unpacked shipped pack); or a collection that
/// arrives grouped by source, whose capture folders sit one level deeper and list as their
/// own packs, named with their group (`Live Amp Modeler / Albion Chime (Slammin Captures)`)
/// — no rearranging for the tool. The files beside the packs at the top form the loose pack.
/// Also returns the folder and its top-level folders, each with their write time at the read:
/// the check below reads them again, so a capture added inside a collection lists again
/// ([ADR 0036] › 5, the library's folders are the users').
fn scan_sets(
    folder: &std::path::Path,
    extension: &str,
    previous: &[crate::detail::device_widgets::Set],
    pack_writes: &mut HashMap<String, Option<std::time::SystemTime>>,
) -> (Vec<crate::detail::device_widgets::Set>, Vec<(String, Option<std::time::SystemTime>)>) {
    const CAP: usize = 2000;
    let files_of = |dir: &std::path::Path| -> Vec<(String, String)> {
        let mut entries =
            std::fs::read_dir(dir).map(|entries| entries.flatten().collect::<Vec<_>>()).unwrap_or_default();
        entries.sort_by_key(|entry| entry.file_name().to_string_lossy().to_lowercase());
        entries
            .into_iter()
            .filter_map(|entry| {
                let path = entry.path();
                let right = path.is_file()
                    && path.extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(extension));
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                // The rows carry the canonical form ([ADR 0036] › 5, the review): a panel's
                // per-frame compares read them as they are, and the state's joined form is
                // the only side that folds.
                right.then_some((
                    crate::detail::device_widgets::canonical_paths(path.display().to_string().as_str()),
                    name,
                ))
            })
            .take(CAP)
            .collect()
    };
    let mut pack_of = |dir: &std::path::Path, name: String| -> Option<crate::detail::device_widgets::Set> {
        let writes = std::fs::metadata(dir).ok().and_then(|m| m.modified().ok());
        let key = dir.display().to_string();
        let scan = pack_writes.get(&key) != Some(&writes);
        pack_writes.insert(key, writes);
        let files = if scan {
            files_of(dir)
        } else {
            previous.iter().find(|pack| pack.name == name).map_or_else(Vec::new, |pack| pack.files.clone())
        };
        (!files.is_empty()).then_some(crate::detail::device_widgets::Set { name, files })
    };
    let mut watch =
        vec![(folder.display().to_string(), std::fs::metadata(folder).ok().and_then(|m| m.modified().ok()))];
    let mut packs: Vec<crate::detail::device_widgets::Set> = Vec::new();
    let mut groups: Vec<std::path::PathBuf> = std::fs::read_dir(folder)
        .map(|entries| entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect())
        .unwrap_or_default();
    groups.sort_by_key(|path| path.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default());
    for group in groups {
        let group_name = group.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        watch.push((group.display().to_string(), std::fs::metadata(&group).ok().and_then(|m| m.modified().ok())));
        if let Some(pack) = pack_of(&group, group_name.clone()) {
            packs.push(pack);
        }
        let mut here: Vec<std::path::PathBuf> = std::fs::read_dir(&group)
            .map(|entries| entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect())
            .unwrap_or_default();
        here.sort_by_key(|path| path.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default());
        for capture in here {
            let capture_name = capture.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            // A capture folder's own writes (a file the user dropped in it) are watched too:
            // its mtime is what changes, its parents' do not.
            watch.push((
                capture.display().to_string(),
                std::fs::metadata(&capture).ok().and_then(|m| m.modified().ok()),
            ));
            if let Some(pack) = pack_of(&capture, format!("{group_name} / {capture_name}")) {
                packs.push(pack);
            }
        }
    }
    let loose = files_of(folder);
    if !loose.is_empty() {
        packs.push(crate::detail::device_widgets::Set {
            name: crate::detail::device_widgets::LOOSE_PACK.to_owned(),
            files: loose,
        });
    }
    (packs, watch)
}

/// The shipped pack's name, what the panels always list first ([ADR 0036]).
/// The shipped files of the device `id`, `(key, shown name)` ([ADR 0036]): the key the file
/// command takes (a shipped file's state), the name the file's own shows in the lists.
fn shipped_files(id: &str) -> Vec<(String, String)> {
    let extension = format!(".{}", suhina_device_registry::file_extension(id).unwrap_or_default());
    suhina_device_registry::pack_files(id)
        .into_iter()
        .map(|(name, _)| {
            let key = suhina_device_registry::builtin_file_key(id, name);
            (key, name.strip_suffix(&extension).unwrap_or(name).to_string())
        })
        .collect()
}

/// The shipped pack as one Set, for `nam_lists` ([ADR 0036] › the starter pack). `None` when
/// the device ships no files.
fn shipped_set(id: &str) -> Option<crate::detail::device_widgets::Set> {
    let files = shipped_files(id);
    (!files.is_empty())
        .then_some(crate::detail::device_widgets::Set { name: suhina_device_registry::SHIPPED_PACK.to_string(), files })
}

/// A device's file path (its state as UTF-8), when it is a file-running one
/// ([docs/spec/nam-amp-and-cab.md]).
fn device_file_path(device: &suhina_engine::model::Device) -> Option<String> {
    let suhina_engine::model::DeviceKind::Builtin(id) = &device.kind else { return None };
    if !suhina_device_registry::is_file_device(id) {
        return None;
    }
    device
        .state
        .as_deref()
        .and_then(|state| std::str::from_utf8(state).ok())
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
}

/// How long after the level meters last moved the window keeps looking for new levels.
const METERS_SETTLE_SECONDS: f64 = 0.3;

/// The NAM folders' packs the panels list ([docs/spec/nam-amp-and-cab.md] › Folders › Packs),
/// and, per folder, the directories the last walk visited with their write times at the
/// visit: the check below reads each again, so a change inside any of them (a capture
/// dropped in a group's folder, a pack rename) lists again.
#[derive(Default)]
struct NamCache {
    models: Vec<crate::detail::device_widgets::Set>,
    irs: Vec<crate::detail::device_widgets::Set>,
    /// The listing folders the last read saw, each with its write time then: the folder in
    /// Settings and its top-level folders. The next check reads them again; a change inside
    /// any of them (a capture dropped into a collection, a pack folder made) reads again.
    models_watch: Vec<(String, Option<std::time::SystemTime>)>,
    irs_watch: Vec<(String, Option<std::time::SystemTime>)>,
    /// A pack folder's write time by its path, so a scan re-reads only the packs that
    /// changed.
    pack_writes: HashMap<String, Option<std::time::SystemTime>>,
    /// When the watch was last checked: the check stats every watched folder, and the detail
    /// area draws the lists every frame, so the check runs at most
    /// [`NAM_WATCH_INTERVAL`] apart ([ADR 0036] › 5, the review). `None` until the first
    /// check, and cleared again by the tests, which must see a write the moment they make it.
    checked: Option<std::time::Instant>,
}

/// How long a watch check waits before it reads the watched folders' stamps again: a change
/// inside any of them shows in the panels within a quarter of a second, and a frame does not
/// spend a syscall per watched folder on folders that did not change ([ADR 0036] › 5, the
/// review).
const NAM_WATCH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

/// The window's state.
/// What auto-arm (Settings › MIDI, #834) last acted on.
#[derive(Default)]
struct AutoArm {
    /// The project and its selected track when auto-arm last looked; `None` while it is off, so
    /// turning it on arms the track selected then.
    seen: Option<(ProjectId, Option<TrackId>)>,
    /// The track auto-arm armed in each project, disarmed when another is selected there. A
    /// track armed by hand is never one of them.
    armed: std::collections::BTreeMap<ProjectId, TrackId>,
}

/// What a save did: wrote the file, started a worker for a DAWproject copy, or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveResult {
    Saved,
    Pending,
    Failed,
}

/// A DAWproject copy being packaged off the window thread.
struct SaveWorker {
    path: PathBuf,
    result: std::sync::mpsc::Receiver<Result<Vec<String>, String>>,
    handle: std::thread::JoinHandle<()>,
}

pub struct App {
    color_window: color_window::ColorWindow,
    background: background::Background,
    /// When the level meters last showed something new (`ui.input` time).
    meters_moved_at: f64,
    projects: Projects,
    /// The project whose view state is in the fields below; others are in `stashes`.
    shown_project: Option<ProjectId>,
    stashes: HashMap<ProjectId, Stash>,
    /// The live input was told how to wake the window for a mapped MIDI note.
    launch_notes_wake: bool,
    /// A dropped file waiting for the user to choose a new tab or replace.
    open_prompt: Option<PathBuf>,
    /// A zipped project waiting for the person to say where to unpack it.
    zip_prompt: Option<tabs::ZipPrompt>,
    /// A project with unsaved changes waiting for Save, Don't save or Cancel before it is closed,
    /// replaced or the app quits.
    unsaved_prompt: Option<Leaving>,
    /// Projects being left while their plug-ins are read for edits ([`LeaveCheck`]), one after
    /// another in the order asked: a second close while a read goes on waits its turn.
    leave_checks: std::collections::VecDeque<LeaveCheck>,
    /// The leave checks waited this frame or an earlier one (a dialog, a question, a checked
    /// close held them): the waiting check's read starts again once, when they go on.
    leave_checks_paused: bool,
    /// A `project.close` whose plug-ins were read: run without reading them again once actions
    /// run (kept while a dialog holds them).
    checked_close: Option<(ProjectId, Action)>,
    /// Clips a plug-in edits about to go to another track, waiting for Keep edits or Copy as
    /// new (ADR 0033 step 6): the move, and the plug-in's name.
    ara_prompt: Option<(Action, String)>,
    /// Samples dropped on a browser folder, waiting for Move or Copy (#943), and the dialog's
    /// Remember my choice box.
    folder_drop: Option<(Vec<PathBuf>, PathBuf)>,
    folder_drop_remember: bool,
    /// A failed edit waiting for consent to remove group processing. Bound to its project.
    group_removal: Option<(ProjectId, Action, Vec<String>)>,
    group_removal_remember: bool,
    /// An action a frozen track's lock refused, waiting for Unfreeze or Cancel, with the track and
    /// its name. Bound to its project.
    unfreeze: Option<(ProjectId, Action, TrackId, String)>,
    /// That question is on screen, so a drag under way is one inside it.
    unfreeze_shown: bool,
    /// Samples going into a browser folder that has files of the same names, waiting for Keep
    /// both, Skip or Cancel: the files, the folder, whether they are copied, and the taken names.
    name_clash: Option<(Vec<PathBuf>, PathBuf, bool, Vec<String>)>,
    /// What to do once the project is saved, when Save in that question first asks for a name.
    save_then: Option<Leaving>,
    /// Every project with unsaved changes was answered for: the window may close.
    quit_confirmed: bool,
    /// Close the window on the next frame.
    quit_now: bool,
    /// Projects whose state checks are still on control workers before the save prompt.
    quit_checks: Option<Vec<ProjectId>>,
    /// A close request waited for the source editor's unsaved-text question: once the editor
    /// closes, the close goes on.
    quit_after_source_editor: bool,
    /// Until when frames keep coming after the last transport command ran.
    actions_settle: Option<std::time::Instant>,
    /// The window is closing: the projects being let go of and since when; it closes once they
    /// are, or after [`QUIT_WAIT`].
    quitting: Option<(std::time::Instant, LettingGo)>,
    /// The active project's missing audio files, their bar and panel.
    missing: crate::app::missing_files::MissingFiles,
    remember_choice: bool,
    /// A project that became active and needs an audio output.
    player_request: Option<ProjectId>,
    /// Projects closed since the app last asked, so it can let go of their audio.
    closed: Vec<ProjectId>,
    shown: View,
    view: SessionViewState,
    arrangement: ArrangementViewState,
    status: Status,
    tempo_drag: Option<f64>,
    /// While the tempo field is dragged: when it last sent the tempo, so clips that follow the
    /// tempo change on screen as it moves (#916), a few times a second.
    tempo_sent: Option<f64>,
    /// The tempo field's drag: the step of the place grabbed (1, 0.1, 0.01 or 0.001 BPM) and
    /// the tempo it started from, kept until release (#829).
    tempo_grab: Option<(f64, f64)>,
    /// Notes from the computer keyboard (#944).
    typing: typing_keys::TypingKeys,
    open_request: Option<(PathBuf, OpenAs)>,
    /// Counts changes to the project, so views derived from it are rebuilt only when it changed.
    revision: u64,
    /// How many of those changes only set a device's values (`suhina_session::VALUE_EDITS`): the
    /// timeline is built again only when the count of the others moved, and takes the values
    /// of the tracks in `value_tracks` (all of them for `None`) instead.
    value_bumps: u64,
    /// The window's context in the frame being drawn, for actions that ask a panel drawn later
    /// in the frame (an EQ's Delete of its selected band).
    frame_ctx: Option<egui::Context>,
    // Wait until every view has drawn its popups before placing native child windows.
    editor_places: Option<Vec<detail_view::EditorPlace>>,
    value_tracks: Vec<Option<TrackId>>,
    /// The Arrangement view's data, the revision it was built from and the folds it was built
    /// with: folding a group changes what the lanes are, without changing the project.
    timeline: Option<(u64, Folds, Timeline)>,
    /// The value a dragged plug-in lane last sent its plug-in (track, device, parameter id, the
    /// value's bits), so a drag that holds still sends nothing more (#1205).
    lane_preview: Option<(TrackId, usize, u32, u64)>,
    /// Parameters moved in plug-ins' own editors this frame, for their tracks' lanes to show
    /// once the timeline is built: such an edit changes the project, so the timeline is
    /// rebuilt in the same frame (#1205).
    touched_lanes: Vec<(TrackId, crate::arrangement::automation_lanes::LaneKey)>,
    /// Waveforms of the open project's audio files.
    waveforms: std::sync::Arc<crate::kit::waveform::Waveforms>,
    /// The plug-in library as Settings shows it, and a scan running in the background.
    plugins: PluginsView,
    scan: Option<RunningScan>,
    rendering_ara: Option<RenderingAra>,
    ara_cache: ara_cache::Cache,
    /// Which keys run which action, and whether that changed and should be saved.
    keymap: Keymap,
    keymap_changed: bool,
    /// The detail area's Clip / Devices switch: for a clip with an editor, the editor or its
    /// track's devices (`docs/spec/ui-clip-editor.md` › Where it opens). Window state.
    detail_showing: detail_view::Showing,
    /// The detail area shows a track's devices on their own, as a click on the track asked: a
    /// clip then selected with one click leaves it so (no clip column), and only a double-click,
    /// or the editor shown some other way, brings the clip in. Window state.
    track_devices: bool,
    /// The detail area's view changed after it was drawn this frame (`App::devices_asked`): the
    /// frame asks for another, so the change shows without waiting for input.
    detail_redraw: bool,
    /// The arrangement clip the plug-ins that edit clips (ARA) on its track were last told is
    /// selected, and the one whose ARA editor was last opened on its own when it was selected:
    /// once per clip and device, so closing one editor does not suppress another. The device is
    /// its stable id: moving it in the chain does not make it a different editor.
    ara_told: Option<(TrackId, ClipId, DeviceId)>,
    /// The clip whose ARA editor the user closed while it was shown: not opened again on its
    /// own until another clip is shown or Alt+M asks (#719).
    ara_opened: Option<(TrackId, ClipId, DeviceId)>,
    ara_stage: Option<(ProjectId, TrackId, ClipId, DeviceId)>,
    /// The clip whose ARA editor was open last frame, and when the editor was last asked to
    /// open for which clip (seconds of the window's clock): a refused or lost open is asked
    /// again a second later, as a plug-in that is busy or reloading misses it (#719).
    ara_was_open: Option<(TrackId, ClipId, DeviceId)>,
    ara_open_asked: Option<((TrackId, ClipId, DeviceId), f64)>,
    /// The clip whose ARA editor a double-click asked for: the editor opens on its own only for
    /// it, never for a clip only selected (#916).
    ara_armed: Option<(TrackId, ClipId)>,
    /// A clip was double-clicked: the editor (piano roll or ARA plug-in) is asked for, opening
    /// the detail area if it was hidden.
    clip_opened: bool,
    /// The device selected in the detail area (its panel's click): the track and the device's
    /// index, for the Delete key to take off the track. Window state.
    selected_device: Option<(TrackId, detail_view::DeviceAt)>,
    /// A device panel was the last thing clicked (a click in the view clears it): Delete and the
    /// mute key act on the selected device then, even while a clip is selected too.
    device_focus: bool,
    /// The devices picked together (Ctrl or Shift clicks), on the selected device's track; the
    /// strips' lists and the chain light them, and Delete, copy and paste act on them.
    device_picks: Vec<(TrackId, detail_view::DeviceAt)>,
    /// A cut or a Delete of several devices on its way: the track, the command's `devices` and the
    /// device to pick beside them once it has run ([`App::pick_after_removal`]).
    after_removal: Option<(TrackId, Vec<Value>, Option<detail_view::DeviceAt>)>,
    /// Actions picked outside the window (the macOS menu bar), run at the start of the next frame.
    queued: Vec<String>,
    /// Items picked from the system's menu bar, run with the next frame (`run_menu_item`).
    queued_menu_items: Vec<String>,
    /// A device removal awaiting its undo or redo: the track, the index it left, how long the
    /// chain was, and where the selection pointed before it followed the removal. Window state.
    pending_device_remove: Option<(TrackId, usize, usize, usize)>,
    /// The detail area is showing, and its height (in a row) or width (stacked).
    detail_open: bool,
    detail_height: f32,
    /// The detail area's content size as it was shown last (its width beside the view, its height
    /// under it), under the Arrangement view's pull to the top or a track's one height for its
    /// devices: what the window's grid lays it out at.
    detail_shown: Vec2,
    /// The size along its axis the detail area asked the grid for last, so it asks once.
    detail_asked: f32,
    /// Where the window's grid put the status bar last, which Settings keeps clear of.
    status_bar_rect: Option<Rect>,
    overviews: overviews::Overviews,
    /// Where each frame's time goes, written to the trace log when tracing is on.
    frame_trace: crate::kit::frame_trace::FrameTrace,
    /// What auto-arm (Settings › MIDI) last saw and armed.
    auto_arm: AutoArm,
    /// The embedded plug-in editors the detail area has grown to fit, once each as they open:
    /// after that its height is the user's, and the editor is fitted to it (#689).
    fitted_editors: std::collections::HashSet<(TrackId, Vec<usize>)>,
    /// An editor is embedded in the chain shown: the area may be taller than the panels.
    editor_in_chain: bool,
    /// What the detail area's boxes add around a row of devices and around the piano roll: their
    /// borders and padding, top and bottom, as the last frame's style gave them (#1336).
    detail_insets: DetailInsets,
    /// A clip being renamed (Rename in its menu, Ctrl+R): the command's target, the name typed
    /// so far, and whether the field has had the keyboard yet.
    rename: Option<(serde_json::Value, String, bool)>,
    /// The project switcher Ctrl+Tab opens: the open project picked so far (its place among
    /// them). It switches when Ctrl is let go, as most programs' do.
    tab_switcher: Option<usize>,
    /// The quick-add palette while it is open (`quick_add.rs`).
    quick_add: Option<quick_add::QuickAdd>,
    /// Plug-ins just added whose editors open once they run (Settings › Plug-ins › Open editor
    /// when added).
    pending_editors: Vec<plugin_host::PendingEditor>,
    /// What the palette's buttons narrow it to, kept from one palette to the next.
    quick_add_filter: quick_add::Filter,
    /// What the palette's field said when it was closed without adding, for the next one.
    quick_add_kept: String,
    /// The Arrangement's clip selection last frame: when it changes while stopped, the play
    /// start marker goes to its first clip.
    clips_before: Vec<(TrackId, ClipId)>,
    /// Where the last pick of clips put the play start marker (`None`: it left the marker
    /// alone), and whether something else has moved the marker since: a click on a ruler, a
    /// marker, a lane. Moved, Play starts at the marker and not at the selected clip.
    pick_start: (Option<f64>, bool),
    /// The piano roll is pulled to the top (`docs/spec/ui-clip-editor.md` › Pulled to the top).
    detail_max: bool,
    /// The detail area is pulled to the top this frame ([`Self::detail_max`], where what it shows
    /// can be): the Arrangement view's mixer is away meanwhile.
    detail_pulled: bool,
    /// Where the Arrangement view's mixer is drawn this frame, and whether it is on without room
    /// for it, which the status bar says once.
    mixer_rect: Option<Rect>,
    mixer_missing: bool,
    /// The width a drag of the stacked devices' column splitter has reached so far.
    side_drag: Option<f32>,
    /// What was copied or cut last: Ctrl+V pastes notes into the clip the piano roll shows and
    /// devices into the selected track's chain, although a click in the view took the other edit
    /// keys.
    copied_last: CopiedLast,
    /// A successful copy/cut publishes its system clipboard marker on the next UI frame.
    clipboard_write: Option<String>,
    /// When Escape was last pressed, and whether it was pressed twice in a row this frame (the
    /// focus mode, read before the shortcuts take the key).
    last_escape: Option<f64>,
    escape_twice: bool,
    /// The app's own window (`set_editor_owner`): a press on its controls takes the keyboard
    /// back from an embedded plug-in editor (`kit::keyboard`).
    window: Option<u64>,
    /// The height of the system's title bar drawn over the top of the window (macOS, when the
    /// window is see-through), kept free and given a background; 0 when it is outside the window.
    title_bar: f32,
    /// The radius of the window's rounded corners, which a see-through window does not clip to:
    /// the bars at the top and bottom round theirs to match. 0 when the system clips them.
    window_corner: u8,
    /// The main window was asked to be see-through, which its windows of their own follow.
    see_through_asked: bool,
    /// The detail area was closed as an editor (the splitter dragged down, the toolbar's ×, View ›
    /// Hide editor): selecting a clip opens it again (`docs/spec/ui-clip-editor.md` › Least height
    /// and closing).
    editor_closed: bool,
    /// The piano roll's own grid value, used unless Settings has it follow the control bar's.
    piano_grid: crate::detail::piano_roll_grid::PianoGrid,
    detail_width: f32,
    page: PageState,
    settings: Settings,
    /// The settings changed and should be saved.
    settings_changed: bool,
    /// The Settings page is showing instead of the view.
    settings_open: bool,
    /// The plug-in loading dialog was sent to the background for the project shown now.
    plugin_dialog_hidden: bool,
    audio_preparation_hidden: bool,
    about: About,
    /// When Settings › Audio last listed the MIDI ports, so a controller plugged in shows up.
    midi_listed: Option<std::time::Instant>,
    /// Follows the audio devices while Settings › Audio shows, so headphones connected later show up.
    audio_devices: suhina_session::audio::DeviceWatch,
    /// Follows how many times an output was opened while Settings › Audio shows: each opening
    /// asked an ASIO driver for its buffer sizes anew, so the list is made again.
    audio_output_watch: suhina_session::audio::Watch<u64>,
    /// Settings › Audio showed in the last frame, and the window had the focus: when the page
    /// opens or closes, or the window gets the focus back while it shows (from a driver's control
    /// panel, say), the ASIO driver is asked for its sizes again (`audio.checkDriver`).
    audio_page_shown: bool,
    window_focused: bool,
    /// The themes to pick from; the settings say which is in use.
    themes: Themes,
    /// The project dialog (File › New or open) while it shows, and what it lists.
    project_dialog: Option<DialogState>,
    project_lists: Lists,
    /// The dialog or the start panel opened and their lists should be read again, by the app.
    lists_wanted: bool,
    /// The File menu showed last frame (File › Open recent reads its list as the menu opens).
    file_menu_open: bool,
    /// The start panel, shown while no project is open.
    start: StartState,
    /// The start panel's lists were asked for since it last appeared.
    start_lists: bool,
    /// A project the user took off the recent list, for the app to forget.
    forget_request: Option<PathBuf>,
    /// A system file or folder dialog for the app to show.
    pick_request: Option<PickRequest>,
    /// The name and folder asked for when a project is saved under a new name or as a template.
    save_prompt: Option<SavePrompt>,
    /// The export dialog (File › Export…) while it shows.
    export_dialog: Option<ExportDialog>,
    /// The last dialog settings of an export in this project, with whether they still come back
    /// after its job finishes. Cancel clears them; another project opening Export keeps them
    /// only to show a running job while it runs.
    export_form: Option<exports::RememberedExport>,
    /// A Faust device's source editor while it shows.
    source_editor: Option<source_editor::SourceEditor>,
    /// The track a Faust device is being added to while the file picker is open.
    faust_pick_track: Option<TrackId>,
    /// The export running on its worker (ADR 0011's previews, the scan's thread): the result
    /// lands here, and the dialog stays up showing its progress until it does.
    export: Option<std::sync::mpsc::Receiver<Result<serde_json::Value, String>>>,
    /// How far the running export got, shared with its worker (and created before the gather,
    /// so a dialog opened over a preparing export has a snapshot of its own).
    export_progress: Option<std::sync::Arc<suhina_session::ExportProgress>>,
    /// The project the running export belongs to, its name as it stood at the launch: the
    /// feedback names it whatever tab shows after, and once it is closed, too.
    export_project: Option<(ProjectId, String)>,
    /// An export whose plug-in states are being gathered over frames ([`App::gather_export`]):
    /// the project's id, the job, the deadline the one-second read wait keeps, and the
    /// project's name at the launch, for the feedback that outlives the tab.
    export_gather: Option<(suhina_session::ProjectId, ExportJob, std::time::Instant, String)>,
    /// A DAWproject copy packaging on its worker; its result is taken each frame.
    save_worker: Option<SaveWorker>,
    /// Help › About Suhina is open.
    about_open: bool,
    /// A theme package whose theme is here already, by its file and the theme's name, waiting
    /// for the answer: replace it or bring in a copy.
    theme_import: Option<(PathBuf, String)>,
    /// A folder whose files move with it (the settings, the themes), chosen and waiting for the
    /// answer to "move them there?": the new folder, or `None` for the default.
    folder_move: Option<(PickField, Option<PathBuf>)>,
    /// The themes moved from one folder to another, for the app to move their files.
    theme_move: Option<(PathBuf, PathBuf)>,
    /// The update check, Help › Check for updates… and the start panel's update line.
    updates: crate::app::updates::Updates,
    /// Restart now was pressed: the window starts the updated build as it closes.
    restart: bool,
    new_request: Option<NewProject>,
    /// A project file saved since the app last asked, for its recent list.
    saved_path: Option<PathBuf>,
    /// Where projects are saved and templates kept when the settings leave them empty.
    default_folders: (PathBuf, PathBuf),
    /// The themes folder used while Settings › Themes › Themes folder is empty.
    themes_default_folder: PathBuf,
    /// Suhina's default data folder, shown while Settings folder is empty.
    data_default_folder: PathBuf,
    /// The NAM models' and IR folders while the settings leave them empty.
    nam_default_folders: (PathBuf, PathBuf),
    /// The library's root, where a set-library-relative device file state reads ([ADR 0036] ›
    /// it); the panel rows resolve a relative state against it.
    library_base: Option<PathBuf>,
    /// The NAM folders' files, read again when either folder's writes change
    /// ([docs/spec/nam-amp-and-cab.md] › Folders).
    nam_cache: NamCache,
    /// The audio output as the trace last said it, so the other running apps are listed once
    /// each time it opens (#1163).
    traced_output: Option<String>,
    /// The window's title as last set: the active project, marked when it has unsaved changes.
    window_title: String,
    /// The browser panel (`docs/spec/browser.md`), the same for every project.
    pub browser: BrowserState,
    /// The sample map, in the browser's results, large in the main area or in a window of its own.
    pub sample_map: crate::browser::sample_map_panel::Panel,
    /// The map's own window: where it opened (kept while it is open, so the window is not moved
    /// back while the user moves it), a new place waiting to be saved, and a drag that started in
    /// it, which the main window finishes.
    map_window: MapWindow,
    /// Samples Copy to folder… copies once the system's dialog has picked the folder (#865).
    copy_to: Vec<PathBuf>,
    /// The Instrument (track and device) Fit folder… fits once the system's dialog has picked
    /// the folder.
    fit_folder_target: Option<serde_json::Value>,
    /// Samples a drag carried out of every Suhina window, for the desktop app to hand the
    /// system as a drag of files the file manager copies (#865).
    drag_out: Option<Vec<PathBuf>>,
    /// Whether files dragged in from the system go onto one track each, as the label beside the
    /// pointer said in the last frame they hovered: the drop does what the label said, though the
    /// window, given the focus by the drop, reads the keys afresh (`App::system_drag`).
    system_separate: Option<bool>,
    /// Last position reported during this system drag, including stationary hover frames.
    system_pointer: Option<Pos2>,
    /// Temporary status bar text while no position is available.
    system_hint: Option<String>,
    pending_drop: Option<PendingDrop>,
    /// Where the detail area is this frame and the track it shows, for drops on its devices.
    detail_drop: Option<(Rect, TrackId)>,
    /// The device whose expanded panel is open over the main area this frame, as the detail
    /// area found it (ADR 0021 › Amendment: device panels, 6).
    expanded_panel: Option<(TrackId, detail_view::DeviceBox)>,
    /// The plug-in device whose Configure dialog the detail area found open this frame.
    plugin_configure: Option<(TrackId, detail_view::DeviceBox)>,
    /// The project the Configure dialog was opened in. A project opened or switched to closes it:
    /// its track and device places would otherwise name a device in the new project.
    plugin_configure_project: Option<ProjectId>,
    sample_drops: Vec<crate::detail::device_canvas::SampleTarget>,
    /// A drum kit's pads under the pointer this frame, for a sample dropped on one.
    pad_drops: Vec<crate::detail::device_canvas::PadTarget>,
    /// The piano roll a selected MIDI clip shows in the detail area.
    piano_roll: PianoRollState,
    /// The piano roll settings that stay with the window while tabs switch.
    piano_roll_window: PianoRollWindow,
    /// The audio editor's zoom and scroll, for the audio clip it shows.
    audio_editor: crate::detail::audio_editor::AudioEditorState,
    /// Whether the audio editor drew its reset dialog in the last frame: it holds the keys and the
    /// actions as the window's dialogs do (`App::dialog_holds_actions`). Not the editor's own
    /// `reset_open`, which an editor no longer drawn (the detail area closed, the clip gone) keeps.
    audio_reset_shown: bool,
    /// Commands that look for transients in a clip's file, held until the window's background
    /// analysis has found them, with the project they were made in (`App::with_transients`).
    transients_waiting: Vec<(Option<ProjectId>, Action)>,
    /// Backups a crash left, offered one at a time (`docs/spec/backups.md` › The offer on
    /// start); the one chosen to open, and a backup to show in the file manager, for the app.
    recovery: Vec<suhina_session::backup::Leftover>,
    recovery_open: Option<suhina_session::backup::Leftover>,
    reveal: Option<PathBuf>,
    /// The program's RAM (resident), as last measured, and when to measure again: the control
    /// bar shows it and once a second is often enough for a number that moves that slowly.
    ram: Option<u64>,
    next_ram: Option<f64>,
    /// The memory last written to the trace and when ([`memory_trace::worth_tracing`]).
    traced_ram: Option<(u64, f64)>,
    /// The list of loaded plug-ins last written to the trace, without its memory
    /// ([`memory_trace::loaded_lines`]).
    traced_plugins: Option<String>,
    /// The CPU load the control bar shows instead of the engine's, in per mille: a fixed figure
    /// for renders (`hold_cpu`).
    held_cpu: Option<u32>,
    /// Blur and glass even with animations off (`suhina-theme-render`, whose scenes are still).
    effects_when_still: bool,
    /// The audio's health counters last traced: device underruns, late stretched frames and late
    /// plug-in blocks, and the input's.
    audio_traced: (u64, u64, u64, u64, u64, u64),
    /// The render threads setting last handed to the engine (`audio.setRenderThreads`).
    render_threads_applied: Option<u32>,
    /// A clip carried between the views, and the view whose name it hovers over since when.
    carry: Option<Carry>,
    /// A device carried from a chain or a strip's list onto another track (#688): its track and
    /// index.
    device_carry: Option<(TrackId, usize)>,
    /// The default Arrangement grid last taken from the settings.
    applied_grid: Option<&'static str>,
    /// How the plug-ins' own windows look, as last given to the hosts.
    window_look_sent: Option<suhina_plugins::protocol::WindowLook>,
    /// The key map's shortcuts the plug-ins' own windows pass on, as last given to the hosts.
    editor_keys_sent: Option<Vec<suhina_plugins::protocol::KeyChord>>,
    /// How much of the browser shows, 0 to 1, while it slides in or out (#708).
    browser_part: f32,
    /// The hosts' reader threads wake this window ([`suhina_plugins::set_waker`]).
    waker_set: bool,
    /// The arrow keys on a track's volume or pan: when the last one came and which run of presses it
    /// was in, each run one undo step.
    mixer_key_run: (f64, u32),
    /// The selection a fader or a send is moving, as it was when the drag began.
    selection_drag: Option<actions::SelectionDrag>,
    /// The gesture the window's last drag frame named (#1146): the window ends it once no mouse
    /// button is down, so a drag is one undo step that closes on mouse up.
    open_gesture: Option<String>,
    switch_hover: Option<(View, f64)>,
    /// Agents (ADR 0028): connections waiting for the person's answer, the answers for the app,
    /// the agents let in, and those the person disconnected, for the app.
    agent_asks: Vec<(u64, String)>,
    agent_answers: Vec<(u64, bool)>,
    agents: Vec<(u64, String)>,
    agent_disconnects: Vec<u64>,
    /// A Remember decision answer for agents, kept only until the last project closes, the
    /// person disconnects an agent or turns agents off, or Suhina quits.
    agent_remembered: Option<bool>,
    /// The Remember decision box of the agent question on screen.
    agent_remember: bool,
    /// A remembered decision ended with the last project; allowed connections must ask again.
    agent_reask: bool,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        // The window opens the person's own projects: their audio is read wherever it is on a
        // local disk, as projects name it (docs/spec/missing-files.md › Project file boundaries).
        let mut projects = Projects::new();
        projects.read_local_audio(true);
        Self {
            projects,
            color_window: Default::default(),
            background: background::Background::default(),
            shown_project: None,
            stashes: HashMap::new(),
            launch_notes_wake: false,
            open_prompt: None,
            zip_prompt: None,
            unsaved_prompt: None,
            leave_checks: std::collections::VecDeque::new(),
            leave_checks_paused: false,
            checked_close: None,
            traced_output: None,
            ara_prompt: None,
            folder_drop: None,
            name_clash: None,
            folder_drop_remember: false,
            group_removal: None,
            group_removal_remember: false,
            unfreeze: None,
            unfreeze_shown: false,
            save_then: None,
            quit_confirmed: false,
            quit_now: false,
            quit_checks: None,
            quit_after_source_editor: false,
            actions_settle: None,
            quitting: None,
            missing: crate::app::missing_files::MissingFiles::default(),
            remember_choice: false,
            player_request: None,
            closed: Vec::new(),
            shown: View::Session,
            view: SessionViewState::default(),
            meters_moved_at: 0.0,
            arrangement: ArrangementViewState::default(),
            status: Status::Hint(start_panel::DROP_HINT.into()),
            tempo_drag: None,
            tempo_sent: None,
            tempo_grab: None,
            typing: typing_keys::TypingKeys::default(),
            open_request: None,
            revision: 0,
            value_bumps: 0,
            frame_ctx: None,
            editor_places: None,
            value_tracks: Vec::new(),
            timeline: None,
            lane_preview: None,
            touched_lanes: Vec::new(),
            waveforms: std::sync::Arc::default(),
            plugins: PluginsView::default(),
            scan: None,
            rendering_ara: None,
            ara_cache: ara_cache::Cache::default(),
            keymap: Keymap::default(),
            keymap_changed: false,
            detail_showing: detail_view::Showing::Devices,
            track_devices: true,
            detail_redraw: false,
            ara_told: None,
            ara_opened: None,
            ara_stage: None,
            ara_was_open: None,
            ara_open_asked: None,
            ara_armed: None,
            clip_opened: false,
            selected_device: None,
            device_focus: false,
            device_picks: Vec::new(),
            after_removal: None,
            queued: Vec::new(),
            queued_menu_items: Vec::new(),
            pending_device_remove: None,
            detail_open: true,
            detail_height: DETAIL_HEIGHT,
            detail_shown: Vec2::new(detail_view::STACK_WIDTH, DETAIL_HEIGHT),
            detail_asked: 0.0,
            status_bar_rect: None,
            overviews: overviews::Overviews::default(),
            frame_trace: crate::kit::frame_trace::FrameTrace::default(),
            auto_arm: AutoArm::default(),
            fitted_editors: std::collections::HashSet::new(),
            editor_in_chain: false,
            detail_insets: DetailInsets::default(),
            rename: None,
            tab_switcher: None,
            quick_add: None,
            pending_editors: Vec::new(),
            quick_add_filter: quick_add::Filter::default(),
            quick_add_kept: String::new(),
            clips_before: Vec::new(),
            pick_start: (None, false),
            detail_max: false,
            detail_pulled: false,
            mixer_rect: None,
            mixer_missing: false,
            last_escape: None,
            escape_twice: false,
            side_drag: None,
            copied_last: CopiedLast::Other,
            clipboard_write: None,
            window: None,
            title_bar: 0.0,
            window_corner: 0,
            see_through_asked: true,
            editor_closed: false,
            piano_grid: crate::detail::piano_roll_grid::PianoGrid::default(),
            detail_width: detail_view::STACK_WIDTH,
            page: PageState::default(),
            settings: Settings::default(),
            settings_changed: false,
            settings_open: false,
            plugin_dialog_hidden: false,
            audio_preparation_hidden: false,
            about: About::default(),
            midi_listed: None,
            audio_devices: suhina_session::audio::DeviceWatch::default(),
            audio_output_watch: suhina_session::audio::Watch::default(),
            audio_page_shown: false,
            window_focused: true,
            themes: Themes::default(),
            project_dialog: None,
            project_lists: Lists::default(),
            lists_wanted: false,
            file_menu_open: false,
            start: StartState::default(),
            start_lists: false,
            forget_request: None,
            pick_request: None,
            save_prompt: None,
            export_dialog: None,
            export_form: None,
            source_editor: None,
            faust_pick_track: None,
            export: None,
            export_progress: None,
            export_project: None,
            export_gather: None,
            save_worker: None,
            about_open: false,
            theme_import: None,
            folder_move: None,
            theme_move: None,
            updates: crate::app::updates::Updates::default(),
            restart: false,
            new_request: None,
            saved_path: None,
            default_folders: (PathBuf::from("Projects"), PathBuf::from("Templates")),
            themes_default_folder: PathBuf::from("themes"),
            data_default_folder: PathBuf::new(),
            nam_default_folders: (PathBuf::from("Sounds/NAM/Amp models"), PathBuf::from("Sounds/NAM/Cabinets")),
            library_base: None,
            nam_cache: NamCache::default(),
            window_title: String::new(),
            browser: BrowserState::default(),
            sample_map: crate::browser::sample_map_panel::Panel::default(),
            map_window: MapWindow::default(),
            copy_to: Vec::new(),
            fit_folder_target: None,
            drag_out: None,
            system_separate: None,
            system_pointer: None,
            system_hint: None,
            pending_drop: None,
            detail_drop: None,
            expanded_panel: None,
            plugin_configure: None,
            plugin_configure_project: None,
            sample_drops: Vec::new(),
            pad_drops: Vec::new(),
            piano_roll: PianoRollState::default(),
            piano_roll_window: PianoRollWindow::default(),
            audio_editor: crate::detail::audio_editor::AudioEditorState::default(),
            audio_reset_shown: false,
            transients_waiting: Vec::new(),
            recovery: Vec::new(),
            recovery_open: None,
            reveal: None,
            ram: None,
            held_cpu: None,
            next_ram: None,
            traced_ram: None,
            traced_plugins: None,
            effects_when_still: false,
            audio_traced: (0, 0, 0, 0, 0, 0),
            render_threads_applied: None,
            carry: None,
            device_carry: None,
            applied_grid: None,
            window_look_sent: None,
            editor_keys_sent: None,
            browser_part: 1.0,
            waker_set: false,
            mixer_key_run: (f64::NEG_INFINITY, 0),
            selection_drag: None,
            open_gesture: None,
            switch_hover: None,
            agent_asks: Vec::new(),
            agent_answers: Vec::new(),
            agents: Vec::new(),
            agent_disconnects: Vec::new(),
            agent_remembered: None,
            agent_remember: false,
            agent_reask: false,
        }
    }

    /// Asks the person whether to let `client`, an agent that has connected as `connection`,
    /// work on the open projects (ADR 0028); the answer comes back from
    /// [`App::take_agent_answers`]. A remembered decision answers without showing a question.
    pub fn ask_agent(&mut self, connection: u64, client: String) {
        if !self.settings.agents {
            self.agent_remembered = None;
            self.agent_remember = false;
        } else if self.projects.active().is_none() {
            self.expire_agent_decision();
        }
        if let Some(allow) = self.agent_remembered {
            self.agent_answers.push((connection, allow));
        } else {
            self.agent_asks.push((connection, client));
        }
    }

    /// A connection ended: its question, if still open, goes away. If it was the question on
    /// screen, its Remember decision box is cleared for the next connection's question.
    pub fn agent_gone(&mut self, connection: u64) {
        if self.agent_asks.first().is_some_and(|(c, _)| *c == connection) {
            self.agent_remember = false;
        }
        self.agent_asks.retain(|(c, _)| *c != connection);
    }

    /// The person's answers to [`App::ask_agent`] since the last call: allowed or not.
    pub fn take_agent_answers(&mut self) -> Vec<(u64, bool)> {
        std::mem::take(&mut self.agent_answers)
    }

    /// The agents the person has let in, which the control bar shows.
    pub fn set_agents(&mut self, agents: Vec<(u64, String)>) {
        self.agents = agents;
    }

    /// The agents the person disconnected from the control bar since the last call. A
    /// disconnect forgets a remembered agent decision, so the next agent asks again.
    pub fn take_agent_disconnects(&mut self) -> Vec<u64> {
        let disconnects = std::mem::take(&mut self.agent_disconnects);
        if !disconnects.is_empty() {
            self.agent_remembered = None;
            self.agent_remember = false;
        }
        disconnects
    }

    /// Whether a remembered agent decision ended with the last project, so allowed connections
    /// must ask again before their next work.
    pub fn take_agent_reask(&mut self) -> bool {
        std::mem::take(&mut self.agent_reask)
    }

    /// Ends a remembered agent decision with its project: an allowed remembered decision makes
    /// current connections ask again; a remembered Deny just goes.
    fn expire_agent_decision(&mut self) {
        let allowed = self.agent_remembered == Some(true);
        self.agent_remembered = None;
        self.agent_remember = false;
        if allowed {
            self.agent_reask = true;
        }
    }

    /// The projects changed outside the window's own commands (an agent's, ADR 0028): what the
    /// views keep from them is read again.
    pub fn note_outside_change(&mut self) {
        self.revision += 1;
        self.browser.reconcile(&mut self.projects);
    }

    /// Uses `library` for the browser and the `library.*` commands (ADR 0012); the app gives
    /// it Suhina's settings folder and starts it.
    pub fn set_file_library(&mut self, library: suhina_library::Library) {
        self.projects.set_file_library(library);
        // The map's kept layouts key on the old library's files; a replacement can read the
        // same place and the same revisions, so they are dropped with it ([#1254] review).
        self.sample_map.library_replaced();
        // Its tag ids are the new library's own: a number the old one used can name another
        // tag there, so the browser keeps nothing by id ([#1254] review).
        self.browser.forget_tags();
    }

    /// The library's root (`Documents/Suhina`, docs/decisions/0036-library-and-shipped-content.md › 5):
    /// the user's own presets save into its `Presets/<device id>/` folders, and the browser
    /// lists them beside the stock ones.
    pub fn set_library_base(&mut self, base: PathBuf) {
        self.library_base = Some(base.clone());
        self.browser.set_library(Some(base.clone()));
        self.projects.set_library_base(base);
    }

    /// The open projects, to change (the browser's library, for the app).
    pub fn projects_mut(&mut self) -> &mut Projects {
        &mut self.projects
    }

    /// Puts a project opened or saved first among the browser's recent projects.
    pub fn record_project(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if let Err(e) =
            self.projects.file_library_mut().record(suhina_library::Group::Projects, &path.display().to_string())
        {
            self.status = Status::Error(e);
        }
    }

    /// A window whose `plugin.*` commands use `library` instead of the one in Suhina's
    /// settings folder (tests, portable setups).
    pub fn with_library(library: suhina_plugins::library::Library) -> Self {
        let mut projects = Projects::with_library(library);
        projects.read_local_audio(true);
        Self { projects, ..Self::new() }
    }

    /// Shows `session`, replacing the active project. `warnings` are what the importer skipped.
    pub fn set_session(&mut self, session: Session, warnings: &[String]) {
        self.open_project(session, warnings, OpenAs::Replace);
    }

    /// Opens `session` in a new tab or in place of the active project, and makes it active.
    /// Returns its id, or `None` when no more projects can be open (the status bar says why).
    pub fn open_project(&mut self, session: Session, warnings: &[String], how: OpenAs) -> Option<ProjectId> {
        // A render belongs to the project being replaced; let it stop before its folder goes.
        self.cancel_ara_render();
        let mut replaced = None;
        if how == OpenAs::Replace
            && let Some(active) = self.projects.active()
            && self.projects.close(active).is_ok()
        {
            replaced = Some(active);
            self.stashes.remove(&active);
            self.closed.push(active);
            if self.shown_project == Some(active) {
                self.shown_project = None;
            }
            if self.projects.ids().is_empty() {
                // Replacing the last project closes it: a remembered agent decision does not
                // carry over to the replacement.
                self.expire_agent_decision();
            }
        }
        self.stash_shown();
        let name = session
            .source()
            .and_then(|p| p.file_name())
            .map_or("the project".into(), |n| n.to_string_lossy().to_string());
        self.status = match warnings.len() {
            0 => Status::Done(format!("Opened {name}")),
            1 => Status::Hint(format!("Opened {name}: {}", warnings.first().map_or("", String::as_str))),
            n => Status::Hint(format!(
                "Opened {name} with {n} warnings; the first: {}",
                warnings.first().map_or("", String::as_str)
            )),
        };
        if session.player().is_none() {
            self.status = Status::Hint(format!("Opened {name} without audio output; launching needs one"));
        }
        let id = match self.projects.add(session, None) {
            Ok(id) => id,
            Err(e) => {
                self.status = Status::Error(e.message().to_owned());
                return None;
            }
        };
        // Opening is no command (ADR 0007), so it has a line of its own beside the `action`
        // lines; one opened in place of another says which it closed (#821). The name is quoted
        // and escaped: a file name may hold a line break, which would start a line of its own.
        match replaced {
            Some(old) => suhina_plugins::trace!("project opened {} {name:?} in place of {}", id.0, old.0),
            None => suhina_plugins::trace!("project opened {} {name:?} in a new tab", id.0),
        }
        self.restore(id, Stash::default());
        self.plugin_dialog_hidden = false;
        Some(id)
    }

    /// The window plug-in editors open over: the native handle of the app's main window (a
    /// Win32 `HWND`, an X11 window id), so they float above it (ADR 0006).
    pub fn set_editor_owner(&mut self, owner: Option<u64>) {
        self.window = owner;
        self.projects.set_editor_owner(owner);
    }

    /// The height of the system's title bar over the top of the window (0 when it is not in it)
    /// and the radius of the window's corners, when the window does not clip to them.
    pub fn set_window_frame(&mut self, title_bar: f32, corner: u8) {
        self.title_bar = title_bar.max(0.0);
        self.window_corner = corner;
    }

    /// Whether the main window was asked to be see-through (the GPU renderer): its windows of
    /// their own are asked the same. On unless this says otherwise.
    pub fn set_see_through_asked(&mut self, asked: bool) {
        self.see_through_asked = asked;
    }

    /// What a window of its own takes after the main window: whether it is see-through, its
    /// title bar and corners.
    pub(crate) fn own_window_frame(&self) -> crate::kit::own_window::Frame {
        crate::kit::own_window::Frame {
            see_through: self.see_through_asked,
            title_bar: self.title_bar,
            corner: self.window_corner,
        }
    }

    /// The open projects.
    pub fn projects(&self) -> &Projects {
        &self.projects
    }

    /// A project that became active and needs an audio output, once.
    pub fn take_player_request(&mut self) -> Option<ProjectId> {
        self.player_request.take()
    }

    /// Projects closed since the last call, so the app can let go of their audio.
    pub fn take_closed(&mut self) -> Vec<ProjectId> {
        std::mem::take(&mut self.closed)
    }

    /// Lets project `id` play through `player`.
    pub fn attach_player(&mut self, id: ProjectId, player: suhina_session::Player) {
        if let Some(session) = self.projects.get_mut(id) {
            session.attach_player(player);
        }
    }

    /// Asks to open `path`, as a dropped file does: at once when nothing is open or the
    /// settings say how, otherwise after the user chose in the window.
    pub fn request_open(&mut self, path: PathBuf) {
        // A theme package opened with Suhina (a double-click on it) is brought in, not opened.
        if is_theme_package(&path) {
            self.status = Status::Hint(format!("Bringing in the theme {}", path.display()));
            self.themes.import(path);
            return;
        }
        // A zipped project opens once the person said where to unpack it.
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            match suhina_session::zipped_project(&path) {
                Ok(Some(found)) => self.zip_prompt = Some(tabs::ZipPrompt::new(path, found)),
                Ok(None) => {
                    self.status = Status::Error(format!(
                        "{} holds no project (.flp, .als, .suhina or .dawproject)",
                        path.display()
                    ))
                }
                Err(e) => self.status = Status::Error(e),
            }
            return;
        }
        if self.projects.is_empty() {
            self.open_request = Some((path, OpenAs::NewTab));
            return;
        }
        match self.settings.on_open {
            OnOpen::Ask => self.open_prompt = Some(path),
            OnOpen::NewTab => self.open_request = Some((path, OpenAs::NewTab)),
            OnOpen::Replace => self.open_as(path, OpenAs::Replace),
        }
    }

    /// Opens `path` as asked; in place of a project with unsaved changes only after the user
    /// answered whether to save them.
    fn open_as(&mut self, path: PathBuf, how: OpenAs) {
        match self.projects.active() {
            // Its plug-ins are read for edits first, a frame at a time ([`App::poll_leave_check`]):
            // reading them all at once here held the window for up to a second.
            Some(active) if how == OpenAs::Replace => {
                self.leave_checks.push_back(LeaveCheck { project: active, then: LeaveThen::Replace(path) });
            }
            _ => self.open_request = Some((path, how)),
        }
    }

    /// Advances the read of a project's plug-ins before it is left ([`LeaveCheck`]); once done,
    /// asks about unsaved changes or goes on.
    fn poll_leave_check(&mut self, ctx: &egui::Context) {
        // A checked close not yet run keeps the next one waiting: it holds the one slot. So does a
        // question about unsaved changes, or the save it led to: the next check's question would
        // take its place, and the file it was asked for would be lost unanswered.
        // A dialog that holds the actions holds the checks too: a close checked now would only
        // wait for it, its plug-ins read before edits made while it is open.
        if self.checked_close.is_some() || self.unsaved_prompt_open() || self.dialog_holds_actions() {
            self.leave_checks_paused = true;
            return;
        }
        // The read under way starts again once, as the checks go on: its second may have passed
        // while they waited, and it would then end on the states read before the pause. Not on
        // every paused frame: quitting reads the same plug-ins meanwhile, and a check started
        // again each frame would never end.
        if std::mem::take(&mut self.leave_checks_paused)
            && let Some(waiting) = self.leave_checks.front()
            && let Some(session) = self.projects.get_mut(waiting.project)
        {
            session.rack_mut().restart_edit_check();
        }
        let Some(check) = self.leave_checks.pop_front() else { return };
        let Some(session) = self.projects.get_mut(check.project) else {
            // Closed meanwhile: a file to open goes where the active project is now, after its
            // own check, in this one's place in the queue; a close has nothing left to do.
            if let LeaveThen::Replace(path) = check.then {
                self.retarget(path);
            }
            ctx.request_repaint();
            return;
        };
        if !session.rack_mut().poll_edits() {
            self.leave_checks.push_front(check);
            ctx.request_repaint_after(std::time::Duration::from_millis(10));
            return;
        }
        if !self.leave_checks.is_empty() {
            ctx.request_repaint();
        }
        match check.then {
            // Another project became the active one while this one was read: the file opens in
            // its place only after the same check of that one, its unsaved changes asked about,
            // still ahead of the requests made after it.
            LeaveThen::Replace(path) if self.projects.active() != Some(check.project) => {
                self.retarget(path);
                ctx.request_repaint();
            }
            LeaveThen::Replace(path) if self.unsaved(check.project) => {
                self.unsaved_prompt = Some(Leaving { project: check.project, then: AfterLeaving::Replace(path) });
            }
            LeaveThen::Replace(path) => self.open_request = Some((path, OpenAs::Replace)),
            LeaveThen::Close(action) => {
                self.checked_close = Some((check.project, action));
                ctx.request_repaint();
            }
        }
    }

    /// A file to open in place of the project that was to be left, which is no longer the active
    /// one: checked against the active project now, at the front of the queue, where the request
    /// stood ([`App::open_as`] would put it behind the requests made since).
    fn retarget(&mut self, path: PathBuf) {
        match self.projects.active() {
            Some(active) => {
                self.leave_checks.push_front(LeaveCheck { project: active, then: LeaveThen::Replace(path) })
            }
            None => self.open_request = Some((path, OpenAs::Replace)),
        }
    }

    fn unsaved(&self, id: ProjectId) -> bool {
        self.projects.get(id).is_some_and(Session::has_unsaved_changes)
    }

    /// Reads the project's running plug-ins' states now, so a change made only in a plug-in's
    /// editor counts as unsaved before the window asks whether to save.
    /// The open projects with unsaved changes, in tab order.
    fn unsaved_projects(&self) -> Vec<ProjectId> {
        self.projects.ids().into_iter().filter(|id| self.unsaved(*id)).collect()
    }

    /// Whether the app is asking about unsaved changes, or for a name to save them under first.
    pub fn unsaved_prompt_open(&self) -> bool {
        self.unsaved_prompt.is_some() || self.save_then.is_some()
    }

    /// Before the window closes: when projects have unsaved changes, keeps it open and asks about
    /// each, then closes it once every one was answered.
    fn guard_quit(&mut self, ctx: &egui::Context) {
        if let Some((started, going)) = &self.quitting {
            // The dialog stays until the window is gone: the frames before that would show the
            // window without its projects (the start panel).
            if going.iter().all(|(_, g)| g.is_finished()) || started.elapsed() >= QUIT_WAIT {
                if !self.quit_confirmed {
                    let gone = going.iter().all(|(_, g)| g.is_finished());
                    suhina_plugins::trace!(
                        "quit: projects {} {:?}",
                        if gone { "let go in" } else { "not let go, closing anyway after" },
                        started.elapsed()
                    );
                }
                self.quit_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
            return;
        }
        if self.quit_now {
            self.quit_now = false;
            self.start_quitting(ctx);
            return;
        }
        if self.quit_confirmed {
            return;
        }
        let requested = ctx.input(|i| i.viewport().close_requested());
        if !requested && self.quit_checks.is_none() {
            return;
        }
        // The source editor's unsaved text holds the window open too: the next close asks the
        // editor, which closes (or keeps editing) before the quit goes on.
        if self.source_editor.as_ref().is_some_and(|editor| editor.text != editor.original) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.quit_after_source_editor = true;
            if let Some(editor) = &mut self.source_editor {
                editor.confirm_close = true;
            }
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if !self.unsaved_prompt_open() {
            let mut pending = self.quit_checks.take().unwrap_or_else(|| self.projects.ids());
            pending.retain(|id| self.projects.get_mut(*id).is_some_and(|s| !s.rack_mut().poll_edits()));
            if !pending.is_empty() {
                self.quit_checks = Some(pending);
                ctx.request_repaint_after(std::time::Duration::from_millis(10));
                return;
            }
        }
        let Some(first) = self.unsaved_projects().first().copied() else {
            self.start_quitting(ctx);
            return;
        };
        if !self.unsaved_prompt_open() {
            self.unsaved_prompt = Some(Leaving { project: first, then: AfterLeaving::Quit(Vec::new()) });
        }
    }

    /// Every project was answered for: their backups are written, and they are let go of while
    /// the window says so ([`closing_dialog`]); it closes once they are, or after [`QUIT_WAIT`].
    fn start_quitting(&mut self, ctx: &egui::Context) {
        self.cancel_ara_render();
        // A DAWproject copy already being packaged finishes before the process goes; its
        // temporary file is renamed whole or not at all.
        if let Some(worker) = self.save_worker.take() {
            let _ = worker.handle.join();
        }
        let _finished_in_time = self.finish_backups();
        self.quit_after_source_editor = false;
        // Embedded plug-in editors are windows of their own and would cover the dialog.
        self.place_editors(&[]);
        self.quitting = Some((std::time::Instant::now(), self.projects.let_go_all()));
        ctx.request_repaint();
    }

    /// Whether the window is closing ([`App::start_quitting`]).
    pub fn quitting(&self) -> bool {
        self.quitting.is_some()
    }

    /// Saves the project being left, then leaves it; asks for a name first when it has no file
    /// of its own yet.
    fn save_and_leave(&mut self, leaving: Leaving) {
        if self.projects.active() != Some(leaving.project) {
            self.run(&Action::new("project.switch", json!({ "project": leaving.project.0 })));
        }
        match self.own_file(leaving.project) {
            Some(path) => {
                if matches!(self.save_to(&path, false, None), SaveResult::Saved) {
                    self.leave(leaving);
                }
            }
            None => {
                self.save_active(true);
                self.save_then = Some(leaving);
            }
        }
    }

    /// Does what leaving the project was for, once its changes were saved or let go.
    fn leave(&mut self, leaving: Leaving) {
        match leaving.then {
            AfterLeaving::Close => self.run(&Action::new("project.close", json!({ "project": leaving.project.0 }))),
            AfterLeaving::Replace(path) => self.open_request = Some((path, OpenAs::Replace)),
            AfterLeaving::Quit(mut answered) => {
                answered.push(leaving.project);
                let next = self.unsaved_projects().into_iter().find(|id| !answered.contains(id));
                match next {
                    Some(project) => {
                        self.unsaved_prompt = Some(Leaving { project, then: AfterLeaving::Quit(answered) });
                    }
                    None => self.quit_now = true,
                }
            }
        }
    }

    /// The active project's session.
    pub fn session(&self) -> Option<&Session> {
        self.projects.active().and_then(|id| self.projects.get(id))
    }

    pub fn view(&self) -> View {
        self.shown
    }

    /// The clip selected in the Arrangement view: its track and id.
    pub fn selected_clip(&self) -> Option<(TrackId, ClipId)> {
        self.arrangement.selected_clip()
    }

    /// The slot selected in the Launcher view: its track and scene (from 0).
    pub fn selected_slot(&self) -> Option<(TrackId, usize)> {
        self.view.selected_slot
    }

    /// The device picked in the chain or a strip's list: its track and where it is, for the
    /// window's tests and the keys.
    pub fn picked_device(&self) -> Option<(TrackId, detail_view::DeviceAt)> {
        self.selected_device.clone()
    }

    /// The Arrangement view's state: what is selected, how far it is scrolled and which groups are
    /// folded. The view draws itself from it, and the window's tests read it.
    pub fn arrangement(&self) -> &ArrangementViewState {
        &self.arrangement
    }

    /// The piano roll's grid, to choose as its menu does (the window's tests).
    pub fn set_piano_grid(&mut self, grid: crate::detail::piano_roll_grid::PianoGrid) {
        self.piano_grid = grid;
    }

    /// The Arrangement's grid, to choose as its menu does (the window's tests).
    pub fn set_arrangement_grid(&mut self, grid: crate::arrangement::arrangement_view::PianoGrid) {
        self.arrangement.grid = grid;
        // The setting's default does not take it back on the next frame.
        self.applied_grid = Some(self.settings.view.default_grid);
    }

    /// `transport.stop`, with where the playhead goes from the settings.
    fn stop_action(&self) -> Action {
        Action::new("transport.stop", json!({ "return": self.settings.stop.param() }))
    }

    /// Play as the Play button and the play/stop key start it: from the start of the clip
    /// selected in the Arrangement view when the setting **Play from** says so (or `selected`
    /// asks for it whatever the setting), from the play start marker otherwise.
    fn play_action(&self) -> Action {
        // A clip an ARA plug-in edits plays from where its editor and a click set the position,
        // never from the clip's start (the plug-in's timeline is where the user points).
        // A click in the clip's body set where play starts; only a clip picked whole plays from
        // its start.
        // Picking clips clears the time selection, so one there now was painted after the pick:
        // Play starts at it (#937).
        let painted = self.shown == View::Arrangement && self.arrangement.time_selection().is_some();
        // The marker moved since the pick (a click on the ruler, a marker, a lane): the user chose
        // where play starts after picking the clip, and Play starts there.
        let moved = self.pick_start.1;
        let clip = (self.settings.play_from == PlayFrom::Clip && !painted && !moved)
            .then(|| self.selected_arrangement_clip())
            .flatten()
            .filter(|_| self.arrangement.picked_whole)
            .filter(|(track, _)| !self.ara_track(*track));
        match clip {
            Some((_, clip)) => Action::new("transport.play", json!({ "from": "clip", "clip": clip.0 })),
            None => Action::new("transport.play", json!({})),
        }
    }

    /// Notes a command that moves the play start marker anywhere but where the last pick of
    /// clips put it: from then on Play starts at the marker, not at the selected clip.
    fn note_marker_moved(&mut self, action: &Action) {
        let beats = action.params.get("beats").and_then(serde_json::Value::as_f64);
        let moved = match action.id {
            "transport.jump" | "transport.setStart" | "transport.setPosition" => {
                // The pick's own move to its first clip is not one.
                !matches!((self.pick_start.0, beats), (Some(pick), Some(beats)) if (pick - beats).abs() <= 1e-9)
            }
            "marker.jump" => true,
            _ => false,
        };
        if moved {
            self.pick_start.1 = true;
        }
    }

    /// Whether `track` has a plug-in that edits its clips (ARA, ADR 0033): the play-from-clip
    /// rules give way there, always.
    fn ara_track(&self, track: TrackId) -> bool {
        self.session().is_some_and(|s| s.ara_device(track).is_some())
    }

    /// The clip selected in the Arrangement view, while that view is shown.
    fn selected_arrangement_clip(&self) -> Option<(TrackId, ClipId)> {
        if self.shown == View::Arrangement { self.arrangement.selected_clip() } else { None }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// The tracks selected, shared by both views (#208); the first is the one the detail area
    /// shows.
    pub fn selected_tracks(&self) -> &[TrackId] {
        &self.arrangement.selected_tracks
    }

    /// Writes the memory to the trace when it is due ([`memory_trace::worth_tracing`]): the
    /// total with the window's own share and the hosts', what the window can count of its own,
    /// and the list of loaded plug-ins by host process. The list is also written whenever it
    /// changes (a plug-in started, stopped, or in another process).
    fn trace_memory(&mut self, ctx: &egui::Context, own: Option<u64>, hosts: &[(u32, u64)]) {
        let now = ctx.time();
        let due = self.ram.is_some_and(|total| memory_trace::worth_tracing(self.traced_ram, total, now));
        if let Some(total) = self.ram.filter(|_| due) {
            self.traced_ram = Some((total, now));
            suhina_plugins::trace!(
                "app memory: {} in all, the app {}, {} {}",
                ram_text(total),
                own.map_or_else(|| "unknown".to_string(), ram_text),
                memory_trace::counted(hosts.len(), "host", "hosts"),
                ram_text(hosts.iter().fold(0u64, |sum, (_, bytes)| sum.saturating_add(*bytes))),
            );
            suhina_plugins::trace!("app memory parts: {}", memory_trace::Parts::gather(&self.projects, ctx).text());
        }
        let (lines, shape) = memory_trace::loaded_lines(&memory_trace::loaded_plugins(&self.projects), hosts);
        if due || self.traced_plugins.as_deref() != Some(shape.as_str()) {
            self.traced_plugins = Some(shape);
            for line in lines {
                suhina_plugins::trace!("loaded plug-ins: {line}");
            }
        }
    }

    /// Shows `bytes` as the program's RAM from now on and never measures it, so that renders of
    /// the window come out the same each time (`suhina-theme-render`).
    pub fn hold_ram(&mut self, bytes: Option<u64>) {
        self.ram = bytes;
        self.next_ram = Some(f64::INFINITY);
    }

    /// Shows `milli` per mille as the engine's CPU load from now on, whether or not an engine
    /// plays, so that renders of the window show the CPU read-out the same each time
    /// (`suhina-theme-render`). `None` shows the engine's own again.
    pub fn hold_cpu(&mut self, milli: Option<u32>) {
        self.held_cpu = milli;
    }

    /// Keeps blur and glass on while animations are off, so that still renders of the window show
    /// them (`suhina-theme-render`). Off, the animations setting turns them off with motion.
    pub fn effects_when_still(&mut self, on: bool) {
        self.effects_when_still = on;
    }

    /// Turns animations on or off (a setting; on by default).
    pub fn set_animations(ctx: &egui::Context, on: bool) {
        motion::set_enabled(ctx, on);
    }

    /// Looks for backups a crash left (in the backup folder the projects were given) and offers
    /// them, one at a time.
    pub fn offer_recovery(&mut self) {
        self.recovery = self.projects.leftover_backups();
    }

    /// A backup the user chose to open, for the app to open as an unsaved project tied to its
    /// project file (`Session::recover`).
    pub fn take_recovery_request(&mut self) -> Option<suhina_session::backup::Leftover> {
        self.recovery_open.take()
    }

    /// A file or folder to show in the system's file manager, selected there where it can be: a
    /// backup, a plug-in's file, a missing file's folder, or a browser row.
    pub fn take_reveal_request(&mut self) -> Option<PathBuf> {
        self.reveal.take()
    }

    /// Before the app closes: backs up what quitting needs and waits a little for the backups to
    /// be written. Returns whether they were.
    pub fn finish_backups(&mut self) -> bool {
        self.projects.finish_backups(std::time::Duration::from_secs(5))
    }

    /// Quitting, after [`App::finish_backups`]: lets go of the projects still open (the window
    /// let go of them already when it was closed from itself), and waits up to [`QUIT_WAIT`].
    pub fn let_go_of_projects(&mut self) -> bool {
        self.projects.close_all(QUIT_WAIT)
    }

    /// Takes in finished backups and writes the timed ones that are due; a failed one is shown in
    /// the status bar. The window looks again when the next one will be due.
    fn tick_backups(&mut self, ctx: &egui::Context) {
        let tick = self.projects.tick_backups();
        if let Some(failed) = tick.notices.last() {
            self.status = Status::Error(failed.clone());
        }
        if let Some(next) = tick.next {
            ctx.request_repaint_after(next + std::time::Duration::from_millis(50));
        }
    }

    /// With tracing on, once a second: the audio's health when it went wrong since the last
    /// look (`docs/debugging.md` › Audio dropouts): device buffers not filled in time, stretched
    /// clips' frames not ready (they play as silence), and the engine's load when it is high.
    fn trace_audio(&mut self) {
        if !suhina_plugins::trace::on() {
            return;
        }
        // Once: the render thread then waits for plug-ins on a coarser timeout (#1256).
        if suhina_plugins::a_wait_failed() {
            suhina_plugins::trace::state("plug-in waits", "a wait failed; waiting on the event's own timeout".into());
        }
        let Some(info) = self.session().and_then(Session::player).map(|player| player.output_info()) else { return };
        if let Some(info) = &info {
            let output = format!(
                "host={:?}, device={:?}, sample_rate={}, device_buffer={}, engine_block={}, fallback={}, exclusive={}",
                info.host,
                info.device,
                info.sample_rate,
                info.buffer_frames,
                info.engine_block,
                info.fallback,
                info.exclusive
            );
            // As the device opens: the other Suhina apps running, which can make playback
            // scratch on the same device with no counter showing it (#1163).
            if self.traced_output.as_deref() != Some(output.as_str()) {
                suhina_plugins::trace::state("other Suhina apps running", running_copies::describe());
                self.traced_output = Some(output.clone());
            }
            suhina_plugins::trace::state("audio output", output);
        }
        // How long the plug-in that missed most blocks took itself, as its host measured it
        // (#1262): beside the round trip, it tells a slow plug-in from a host that woke late.
        let worst_key = self.session().and_then(Session::player).map(|p| p.plugin_misses().1);
        let worst_process = worst_key
            .filter(|key| *key != 0)
            .and_then(|key| self.projects.session_mut(None).ok()?.plugin_report_by_key(key))
            .map_or(0, |report| report.longest_process_us);
        let Some(player) = self.session().and_then(Session::player) else { return };
        let device = info.as_ref().map_or(0, |i| i.underruns);
        // Blocks that found too little input from the input device; counted from when the
        // output last opened, so a smaller number than before means it opened again.
        let input = info.as_ref().map_or(0, |i| i.input_underruns);
        let stretched = player.stretch_underruns();
        let moves = player.stretch_moves();
        let (misses, worst, worst_misses) = player.plugin_misses();
        let (blocked, worst_trip) = player.plugin_time();
        let worst_name = self
            .session()
            .and_then(|s| suhina_session::plugin_device_name(s.project(), worst))
            .unwrap_or_else(|| "none".into());
        let (late, late_track, late_most) = player.render_misses();
        let late_name = self
            .session()
            .filter(|_| late_most > 0)
            .map(|s| s.project().shown_track_name(TrackId(u32::try_from(late_track).unwrap_or(u32::MAX))))
            .unwrap_or_else(|| "none".into());
        let cpu = player.cpu_monitor().load_milli();
        let running = player.monitor().running();
        let (was_device, was_stretched, was_misses, was_blocked, was_input, was_late) = self.audio_traced;
        if running
            || device > was_device
            || input > was_input
            || stretched > was_stretched
            || misses > was_misses
            || blocked > was_blocked
            || late > was_late
            || cpu >= 700
        {
            suhina_plugins::trace!(
                "audio: device underruns {device} (+{}), input underruns {input} (+{}), stretched frames late {stretched} (+{}), edits that restarted stretched clips {moves}, plug-in blocks late {misses} (+{}, most {worst_name}: {worst_misses}), not sent {blocked} (+{}), longest trip {worst_trip} µs, longest plug-in time {worst_process} µs, render blocks late {late} (+{}, most {late_name}: {late_most}) on {} threads, engine load {:.1} %, {}, buffer {} frames, block {}, latency {:.1} ms{}, output {:?}, beat {:.6}, last late render (us, queued, period, frames) {:?}, input diagnostics {:?}, render diagnostics (output cycles, ASIO inputs, renders, max per cycle, extra, timeouts) {:?}",
                device.saturating_sub(was_device),
                input.saturating_sub(was_input),
                stretched.saturating_sub(was_stretched),
                misses.saturating_sub(was_misses),
                blocked.saturating_sub(was_blocked),
                late.saturating_sub(was_late),
                info.as_ref().map_or(1, |i| i.render_threads),
                f64::from(cpu) / 10.0,
                if running { "playing" } else { "stopped" },
                info.as_ref().map_or(0, |i| i.buffer_frames),
                info.as_ref().map_or(0, |i| i.engine_block),
                info.as_ref().map_or(0.0, |i| i.latency_ms),
                if info.as_ref().is_some_and(|i| i.failed) { ", the device failed" } else { "" },
                info.as_ref().map(|i| (&i.host, &i.device, i.sample_rate)),
                player.monitor().beat(),
                player.cpu_monitor().late_render(),
                info.as_ref().map(|i| &i.input_diagnostics),
                info.as_ref().map(|i| i.render_diagnostics),
            );
        }
        self.audio_traced = (device, stretched, misses, blocked, input, late);
    }

    /// Uses `settings` from now on, as loaded from the settings file.
    pub fn set_settings(&mut self, ctx: &egui::Context, settings: Settings) {
        // Before any output opens, so its renderer takes a lane of the chosen pool (ADR 0038).
        if self.render_threads_applied != Some(settings.render_threads) {
            suhina_engine::set_process_render_threads(suhina_engine::render_threads_for(
                settings.render_threads as usize,
            ));
            self.render_threads_applied = Some(settings.render_threads);
        }
        self.projects.set_backup_settings(settings.backup, settings.backup_clean_up);
        self.projects.set_freeze_limit(settings.freeze_limit());
        self.projects.set_implicit_tones(settings.implicit_tones);
        self.projects.set_metronome_level(f64::from(settings.view.metronome_level) / 10.0);
        motion::set_enabled(ctx, settings.animations);
        crate::kit::widgets::set_drag_hides_pointer(ctx, settings.drag_hides_pointer);
        crate::kit::widgets::set_volume_default(ctx, f64::from(settings.view.volume_default) / 10.0);
        settings.arrow_steps.install(ctx);
        self.arrangement.headers_left = headers_left(settings.track_headers);
        self.arrangement.returns_hidden = settings.view.returns_hidden;
        self.arrangement.buses_hidden = settings.view.buses_hidden;
        self.arrangement.waveform_zoom = settings.view.waveform_zoom as f32 / 100.0;
        self.arrangement.waveform_appearance = settings.view.waveform;
        self.arrangement.audio_color_strength = settings.view.audio_color_strength;
        self.arrangement.header_color_strength = settings.view.header_color_strength;
        self.arrangement.header_buttons = settings.view.track_buttons;
        self.arrangement.send_panel = settings.view.send_panel;
        if settings.map_window {
            self.sample_map.set_window(true, &mut self.browser);
        }
        self.settings = settings;
        ctx.request_repaint();
    }

    /// Uses the themes read from the theme files in `folder`, and draws with the one the settings
    /// name (the built-in one when there is no such file).
    /// The names of the folders in the themes folder: ids a new theme does not take.
    pub fn reserve_theme_ids(&mut self, names: Vec<String>) {
        self.themes.reserve(names);
    }

    pub fn set_themes(&mut self, ctx: &egui::Context, files: Vec<ThemeEntry>, folder: Option<String>) {
        self.themes.set(files, folder);
        // A variant in use whose file went: its theme's own values take its place. A theme moved
        // to the Trash from Settings: Suhina Studio. A theme missing from one reading of the
        // folder (not there yet, or half written) stays the choice, for when it is back.
        if self.themes.get(&self.settings.theme).is_none() {
            let base = self.settings.theme.split_once('@').map_or(self.settings.theme.as_str(), |(base, _)| base);
            let next = if self.themes.get(base).is_some() {
                Some(base.to_owned())
            } else {
                self.themes.trashed(base).then(|| crate::kit::theme::BUILT_IN.to_owned())
            };
            if let Some(next) = next {
                self.settings.theme = next;
                self.settings_changed = true;
            }
        }
        if let Some(notice) = self.themes.take_notice() {
            self.status = Status::Hint(notice);
        }
        ctx.request_repaint();
    }

    /// Draws with the theme `id` from now on and saves that in the settings, if there is such a
    /// theme.
    /// Asks whether the theme package at `path`, whose theme `name` is here already, replaces it
    /// or comes in as a copy.
    /// The themes folder that changed after the person agreed to move them: from and to.
    pub fn take_theme_move(&mut self) -> Option<(PathBuf, PathBuf)> {
        self.theme_move.take()
    }

    pub fn ask_theme_import(&mut self, path: PathBuf, name: String) {
        self.theme_import = Some((path, name));
    }

    /// Closes Settings, unless the variant editor has unsaved changes: Settings then shows the
    /// editor asking whether to save them, and stays open, and what closed it is not done (run it
    /// again after answering). Returns whether Settings closed.
    pub fn close_settings(&mut self) -> bool {
        if self.settings_open && self.page.theme_editor && self.themes.edited(&self.settings.theme) {
            crate::settings::settings_view::ask_leave(&mut self.page, crate::settings::settings_view::Leave::Close);
            return false;
        }
        self.settings_open = false;
        self.themes.end_draft();
        true
    }

    pub fn use_theme(&mut self, ctx: &egui::Context, id: &str) {
        if self.themes.get(id).is_some() {
            self.themes.keep_draft_of(id);
            self.settings.theme = id.to_string();
            self.settings_changed = true;
            ctx.request_repaint();
        }
    }

    /// Where projects are saved and templates kept when the settings leave them empty.
    pub fn set_default_folders(&mut self, projects: PathBuf, templates: PathBuf) {
        self.default_folders = (projects, templates);
    }

    /// The file a file-backed device starts on ([docs/spec/nam-amp-and-cab.md]): the first
    /// pack's first file from the folder it lists from — the setting's or the default's — when
    /// that folder holds any. A drag or a quick add offers it with the device, so a new NAM Amp
    /// Modeler or Cab Loader lands loaded.
    pub fn device_default_file(&mut self, id: &str) -> Option<String> {
        let extension = suhina_device_registry::file_extension(id)?;
        let lists = self.nam_lists();
        let packs = match extension {
            "nam" => lists.models.as_slice(),
            "wav" => lists.irs.as_slice(),
            _ => return None,
        };
        packs.first()?.files.first().map(|(path, _)| path.clone())
    }

    /// Where the NAM models' and IR folders sit when the settings leave them empty
    /// ([docs/spec/nam-amp-and-cab.md]): `Suhina/Sounds/NAM/Amp models` and
    /// `Suhina/Sounds/NAM/Cabinets` in the user's documents folder. The app makes both at
    /// start when they are not there.
    pub fn set_nam_default_folders(&mut self, models: PathBuf, irs: PathBuf) {
        self.nam_default_folders = (models, irs);
    }

    /// The NAM panels' lists ([docs/spec/nam-amp-and-cab.md] › Folders): the models' and IR
    /// folders' files, read again when a folder's writes change, and the session's shown names
    /// and failure notes for the devices' current files.
    pub fn nam_lists(&mut self) -> crate::detail::device_widgets::Lists {
        let (models_folder, irs_folder) = (self.nam_models_folder(), self.ir_folder());
        let mut cache = std::mem::take(&mut self.nam_cache);
        let mut folders = [
            (&models_folder, "nam", &mut cache.models, &mut cache.models_watch),
            (&irs_folder, "wav", &mut cache.irs, &mut cache.irs_watch),
        ];
        // The stamps' read runs at most [`NAM_WATCH_INTERVAL`] apart — the detail area draws
        // these lists every frame, and a frame does not stat every watched folder
        // ([ADR 0036] › 5, the review). The cheap checks stay every frame: empty lists (a
        // device just added reads at once) and the folder the settings name.
        let due = cache.checked.is_none_or(|at| at.elapsed() >= NAM_WATCH_INTERVAL);
        for (folder, extension, sets, watch) in folders.iter_mut() {
            // The watch holds the folder, its top-level folders and their capture folders with
            // their write times at the last read; a change inside any of them (a new pack, a
            // capture in a collection, a file in a capture) reads the listing anew. A pack's
            // files re-read only when the pack's own folder changed
            // ([docs/spec/nam-amp-and-cab.md] › Folders › Packs). The
            // folder itself changed since the last read (the setting moved, or the default
            // folder went): the listing reads again, not the last read's folder's files.
            let reading = due.then(|| {
                (**watch)
                    .iter()
                    .map(|(path, _)| (path.clone(), std::fs::metadata(path).ok().and_then(|m| m.modified().ok())))
                    .collect::<Vec<_>>()
            });
            let scan = (**sets).is_empty()
                || reading.as_ref().is_some_and(|reading| reading != &**watch)
                || (**watch).first().is_some_and(|w| w.0 != folder.display().to_string());
            let previous = std::mem::take(&mut **sets);
            if scan {
                let (fresh, seen) = scan_sets(folder, extension, &previous, &mut cache.pack_writes);
                **sets = fresh;
                **watch = seen;
            } else {
                **sets = previous;
            }
        }
        if due {
            cache.checked = Some(std::time::Instant::now());
        }
        // The shipped pack lists first, before every folder's own, whatever the settings say
        // ([ADR 0036] › the starter pack). Its key is what the file command takes. A folder that
        // already holds part of it (the unpack did, or the user carried them) gives its own
        // "Suhina" rows: those stand for the files the folder holds, and every factory file it
        // does not hold joins them after, keyed so the embedded copy runs it.
        let shipped_first = |rows: &mut Vec<crate::detail::device_widgets::Set>, id: &str| {
            let Some(shipped) = shipped_set(id) else { return };
            match rows.iter().position(|set| set.name == suhina_device_registry::SHIPPED_PACK) {
                Some(at) => {
                    let mut set = rows.remove(at);
                    // The disk rows keep their names; a factory file the folder does not carry
                    // goes after them under its `builtin:` key.
                    let held: Vec<String> = set
                        .files
                        .iter()
                        .map(|(path, _)| {
                            std::path::Path::new(path)
                                .file_name()
                                .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned())
                        })
                        .collect();
                    set.files.extend(shipped.files.into_iter().filter(|(key, _)| {
                        let name =
                            std::path::Path::new(key).file_name().unwrap_or_default().to_string_lossy().into_owned();
                        !held.contains(&name)
                    }));
                    rows.insert(0, set);
                }
                None => {
                    let mut ahead = vec![shipped];
                    ahead.extend(std::mem::take(rows));
                    *rows = ahead;
                }
            }
        };
        shipped_first(&mut cache.models, "nam-amp-modeler");
        shipped_first(&mut cache.irs, "nam-cab-loader");
        let lists = crate::detail::device_widgets::Lists {
            models: cache.models.clone(),
            irs: cache.irs.clone(),
            names: self.nam_names(),
            notes: self.nam_notes(),
            library: self.library_base.clone(),
        };
        self.nam_cache = cache;
        lists
    }

    /// The shown names of the session's NAM devices' current files, by path (a lookup per
    /// device file, no file reads).
    fn nam_names(&self) -> HashMap<String, String> {
        let mut names = HashMap::new();
        if let Some(session) = self.session() {
            // Every channel's devices, the tracks' and the main's, and those inside a group's
            // branches (a NAM effect on Main or in a group has a shown name and a fault note as
            // one on a track's chain does).
            for device in session.project().all_devices() {
                if let Some(path) = device_file_path(device) {
                    names.insert(path.clone(), session.device_asset_name(&path).unwrap_or_default());
                }
            }
        }
        names
    }

    /// The failure notes of the session's NAM devices' current files, by path.
    fn nam_notes(&self) -> HashMap<String, String> {
        let mut notes = HashMap::new();
        if let Some(session) = self.session() {
            for device in session.project().all_devices() {
                if let Some(path) = device_file_path(device)
                    && let Some(note) = session.device_asset_note(&path)
                {
                    notes.insert(path, note.to_owned());
                }
            }
        }
        notes
    }

    /// The folder new projects are saved in: the setting, or the default.
    pub fn projects_folder(&self) -> PathBuf {
        match self.settings.projects_folder.trim() {
            "" => self.default_folders.0.clone(),
            folder => PathBuf::from(folder),
        }
    }

    /// The folder the NAM models list from: the setting, or the default
    /// ([docs/spec/nam-amp-and-cab.md]).
    pub fn nam_models_folder(&self) -> PathBuf {
        match self.settings.nam_models_folder.trim() {
            "" => self.nam_default_folders.0.clone(),
            folder => PathBuf::from(folder),
        }
    }

    /// The folder the IRs list from: the setting, or the default.
    pub fn ir_folder(&self) -> PathBuf {
        match self.settings.irs_folder.trim() {
            "" => self.nam_default_folders.1.clone(),
            folder => PathBuf::from(folder),
        }
    }

    /// The folder templates are kept in: the setting, or the default.
    /// The themes folder used while Settings › Themes › Themes folder is empty.
    pub fn set_default_themes_folder(&mut self, folder: PathBuf) {
        self.themes_default_folder = folder;
    }

    /// The themes could not leave `folder`, so it is where they are kept again, and the settings
    /// are saved with it.
    pub fn revert_themes_folder(&mut self, folder: &Path) {
        let default = folder == self.themes_default_folder;
        self.settings.themes_folder = if default { String::new() } else { folder.display().to_string() };
        self.settings_changed = true;
    }

    /// The themes in `from` moved with the settings folder to the new default: a Themes folder
    /// setting that names `from` goes back to the default, which is where they are.
    pub fn themes_folder_moved(&mut self, from: &Path) {
        if Path::new(self.settings.themes_folder.trim()) == from {
            self.settings.themes_folder.clear();
            self.settings_changed = true;
        }
    }

    /// Suhina's default data folder, shown while Settings › Projects and backups › Settings folder is empty.
    pub fn set_default_data_folder(&mut self, folder: PathBuf) {
        self.data_default_folder = folder;
    }

    /// Settings › Projects and backups › Settings folder back to `folder` after a move to another one failed
    /// or was refused, so the field shows where the data is and no later change of settings
    /// tries the move again.
    pub fn revert_data_folder(&mut self, folder: String) {
        self.settings.data_folder = folder;
    }

    /// Where themes are kept: Settings › Themes › Themes folder, or the default.
    pub fn themes_folder(&self) -> PathBuf {
        match self.settings.themes_folder.trim() {
            "" => self.themes_default_folder.clone(),
            folder => PathBuf::from(folder),
        }
    }

    pub fn templates_folder(&self) -> PathBuf {
        match self.settings.templates_folder.trim() {
            "" => self.default_folders.1.clone(),
            folder => PathBuf::from(folder),
        }
    }

    /// Shows the project dialog; `open` puts the keys in its path field (File › Open).
    pub fn open_project_dialog(&mut self, open: bool) {
        if !self.close_settings() {
            return;
        }
        self.save_prompt = None;
        self.project_dialog = Some(DialogState { path: String::new(), focus_path: open });
        self.lists_wanted = true;
        // The blank row follows the setting at once, before the app hands the lists back.
        self.project_lists.new_returns = self.settings.view.new_returns;
    }

    /// Opens what Settings › Projects and backups › Startup project says, for Suhina started without a project:
    /// the start panel, or asks for a new project, one from the start template, or the project
    /// opened last (`last`), which the app takes up as it does the user's own requests
    /// ([`App::take_new_request`], [`App::take_open_request`]). A template or last project that
    /// is not there leaves the start panel, with a hint saying why.
    pub fn open_at_start(&mut self, last: Option<PathBuf>) {
        let missing = match self.settings.at_start {
            AtStart::Panel => None,
            AtStart::Blank => {
                self.new_request = Some(NewProject::Blank { returns: self.settings.view.new_returns });
                return;
            }
            AtStart::Template => match self.start_template() {
                Some(path) if path.is_file() => {
                    self.new_request = Some(NewProject::Template(path));
                    return;
                }
                Some(path) => Some(format!("The template to start from is not there: {}", path.display())),
                None => Some(
                    "No template is chosen to start from (Settings › Projects and backups › Startup template)".into(),
                ),
            },
            AtStart::Last => match last {
                Some(path) => {
                    self.request_open(path);
                    return;
                }
                None => Some("No project was opened before; choose one to start".into()),
            },
        };
        self.lists_wanted = true;
        if let Some(hint) = missing {
            self.set_status(Status::Hint(hint));
        }
    }

    /// Checks for updates as Settings › Agents and updates › Updates says; the desktop app calls it once
    /// the window is up, tests never do (`docs/spec/updates.md`).
    pub fn check_updates_at_start(&mut self, ctx: &egui::Context) {
        self.updates.at_start(ctx, &self.settings.updates);
    }

    /// Restart now was pressed and the window is closing: the updated build is to be started.
    pub fn restart_wanted(&self) -> bool {
        self.restart
    }

    fn updates_wanted(&mut self, ctx: &egui::Context, wanted: crate::app::updates::Wanted) {
        match wanted {
            crate::app::updates::Wanted::Restart => {
                self.restart = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            crate::app::updates::Wanted::Open(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
        }
    }

    /// The start panel, in the view's place while no project is open; its lists are read again
    /// each time it appears.
    fn start_panel(&mut self, ui: &mut Ui) {
        if !std::mem::replace(&mut self.start_lists, true) {
            self.lists_wanted = true;
        }
        let (rate, buffer) = (self.settings.audio_sample_rate, self.settings.audio_buffer);
        let audio = AudioSummary {
            device: if self.settings.audio_device.is_empty() {
                "Default".to_string()
            } else {
                self.settings.audio_device.clone()
            },
            sample_rate: if rate > 0 { format!("{rate} Hz") } else { "Default".to_string() },
            buffer: if buffer > 0 { format!("{buffer} samples") } else { "Default".to_string() },
        };
        let area = ui.max_rect();
        let now = std::time::SystemTime::now();
        let version = env!("CARGO_PKG_VERSION");
        let notice = self.updates.notice();
        match start_panel::show(ui, area, &mut self.start, &self.project_lists, &audio, version, notice.as_ref(), now) {
            Some(StartChoice::Update) => {
                if let Some(wanted) = self.updates.notice_pressed(ui.ctx()) {
                    self.updates_wanted(ui.ctx(), wanted);
                }
            }
            Some(StartChoice::UpdatePage(url)) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
            Some(StartChoice::NewBlank) => {
                self.new_request = Some(NewProject::Blank { returns: self.settings.view.new_returns });
            }
            Some(StartChoice::NewFromTemplate(path)) => self.new_request = Some(NewProject::Template(path)),
            Some(StartChoice::Open(path)) => self.request_open(path),
            Some(StartChoice::Browse) => self.ask_pick(PickField::OpenProject),
            Some(StartChoice::AudioSettings) => {
                self.page.page = settings_view::Page::Audio;
                self.settings_open = true;
            }
            Some(StartChoice::Forget(path)) => {
                let lists = &mut self.project_lists;
                if let Some(index) = lists.recent.iter().position(|p| *p == path) {
                    lists.recent.remove(index);
                    if index < lists.saved.len() {
                        lists.saved.remove(index);
                    }
                }
                self.forget_request = Some(path);
            }
            None => {}
        }
    }

    /// The template a new project is made from when Suhina starts with one: its path, a name in the templates folder.
    fn start_template(&self) -> Option<PathBuf> {
        match self.settings.start_template.trim() {
            "" => None,
            name => {
                let path = PathBuf::from(name);
                Some(if path.is_absolute() { path } else { self.templates_folder().join(path) })
            }
        }
    }

    pub fn project_dialog_open(&self) -> bool {
        self.project_dialog.is_some()
    }

    /// The templates folder to list, once each time the project dialog opens, for the app to
    /// read it and the recent projects and hand them back with [`App::set_project_lists`].
    pub fn take_lists_wanted(&mut self) -> Option<PathBuf> {
        std::mem::take(&mut self.lists_wanted).then(|| self.templates_folder())
    }

    /// The recent projects and the templates the project dialog and the start panel list.
    pub fn set_project_lists(&mut self, recent: Vec<PathBuf>, templates: Vec<PathBuf>) {
        let saved = recent.iter().map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()).collect();
        self.project_lists = Lists {
            recent,
            saved,
            templates,
            templates_folder: self.templates_folder().display().to_string(),
            new_returns: self.settings.view.new_returns,
        };
    }

    /// Whether the start panel shows: no project is open.
    pub fn start_panel_open(&self) -> bool {
        self.projects.active().is_none()
    }

    /// Asks the app to show the system's dialog for `field`, opening in the folder it names.
    fn ask_pick(&mut self, field: PickField) {
        let folder_of = |value: &str| {
            let path = PathBuf::from(value.trim());
            (!value.trim().is_empty()).then_some(path)
        };
        let start = match field {
            PickField::ProjectsFolder | PickField::OpenProject => Some(self.projects_folder()),
            PickField::NamModelsFolder => Some(self.nam_models_folder()),
            PickField::ThemesFolder => Some(self.themes_folder()),
            PickField::DataFolder => Some(match self.settings.data_folder.trim() {
                "" => self.data_default_folder.clone(),
                folder => PathBuf::from(folder),
            }),
            PickField::IrFolder => Some(self.ir_folder()),
            PickField::FaustFile => Some(self.projects_folder()),
            PickField::TemplatesFolder | PickField::StartTemplate => Some(self.templates_folder()),
            PickField::SaveFolder => self.save_prompt.as_ref().and_then(|p| folder_of(&p.folder)),
            // The export dialog's file, opening in the folder its text names.
            PickField::ExportFile => self
                .export_dialog
                .as_ref()
                .map(|d| d.path.trim().to_string())
                .filter(|text| !text.is_empty())
                .and_then(|text| Path::new(&text).parent().map(Path::to_path_buf)),
            PickField::MissingFile => self.missing.pick_start(),
            PickField::MissingFolder => folder_of(&self.missing.folder),
            PickField::BrowserFolder
            | PickField::McpWriteFolder
            | PickField::CopyToFolder
            | PickField::InstrumentFitFolder
            | PickField::PluginFolder
            | PickField::BackgroundImage
            | PickField::ThemePackage => None,
        };
        self.pick_request = Some(PickRequest { field, start });
    }

    /// A dialog for the app to show with the system's file or folder picker; what is chosen comes
    /// back through [`App::set_picked`].
    pub fn take_pick_request(&mut self) -> Option<PickRequest> {
        self.pick_request.take()
    }

    /// Puts a path chosen in the system's dialog where it was asked for: a setting, the save
    /// prompt's folder, a project to open, a folder for the browser, or a plug-in folder.
    /// Asks for the `.dsp` of a Faust device for `track`, or the selected track.
    pub(super) fn ask_faust_device(&mut self, track: Option<TrackId>) {
        let Some(track) = track.or_else(|| self.selected_track()) else {
            self.status = Status::Hint("Select a track before adding a Faust device".into());
            return;
        };
        self.faust_pick_track = Some(track);
        self.ask_pick(PickField::FaustFile);
    }

    pub fn set_picked(&mut self, field: PickField, path: PathBuf) {
        let text = path.display().to_string();
        match field {
            PickField::ProjectsFolder => self.settings.projects_folder = text,
            PickField::BackgroundImage => {
                self.settings.background_image = text;
                self.background.retry_failed();
            }
            PickField::McpWriteFolder => {
                if !self.settings.mcp_write_folders.contains(&text) {
                    self.settings.mcp_write_folders.push(text);
                }
            }
            PickField::PluginFolder => {
                // The folder goes in with the format the add row has chosen (Both, VST3 or CLAP).
                let format = self.plugins.new_format;
                self.plugin_request(PluginRequest::AddFolder(text, format));
                return;
            }
            PickField::NamModelsFolder => self.settings.nam_models_folder = text,
            PickField::ThemePackage => {
                self.themes.import(path);
                return;
            }
            PickField::MissingFile => {
                self.missing.picked_file(path);
                return;
            }
            PickField::MissingFolder => {
                self.missing.folder = text;
                self.missing.search_folder(path);
                return;
            }
            // A folder whose files move with it asks first.
            PickField::ThemesFolder | PickField::DataFolder => self.folder_move = Some((field, Some(path))),
            PickField::IrFolder => self.settings.irs_folder = text,
            PickField::TemplatesFolder => self.settings.templates_folder = text,
            PickField::StartTemplate => self.settings.start_template = text,
            PickField::SaveFolder => {
                if let Some(prompt) = self.save_prompt.as_mut() {
                    prompt.folder = text;
                }
                return;
            }
            PickField::ExportFile => {
                if let Some(dialog) = self.export_dialog.as_mut() {
                    dialog.accept_pick(&path);
                }
                return;
            }
            PickField::FaustFile => {
                let Some(track) = self.faust_pick_track.take().or_else(|| self.selected_track()) else {
                    self.status = Status::Hint("Select a track before adding a Faust device".into());
                    return;
                };
                match self.projects.execute("device.addFaust", &json!({ "track": track.0, "path": text })) {
                    Ok(result) => {
                        self.show_devices_of(track);
                        let name = result["name"]
                            .as_str()
                            .map(str::to_owned)
                            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                            .unwrap_or_else(|| text.clone());
                        self.status = Status::Done(format!("Added the Faust device {name}"));
                    }
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
                return;
            }
            PickField::OpenProject => {
                self.project_dialog = None;
                self.request_open(path);
                return;
            }
            PickField::CopyToFolder => {
                let items: Vec<String> =
                    std::mem::take(&mut self.copy_to).iter().map(|p| p.display().to_string()).collect();
                if !items.is_empty() {
                    self.status = copied_status(
                        self.projects.execute("library.copyTo", &json!({ "items": items, "folder": text })),
                    );
                }
                return;
            }
            PickField::InstrumentFitFolder => {
                if let Some(mut params) = self.fit_folder_target.take() {
                    params["path"] = json!(text);
                    self.run(&Action::new("instrument.fitFolder", params));
                }
                return;
            }
            PickField::BrowserFolder => {
                let content = self.browser.new_folder_content.name();
                match self.projects.execute("library.addFolder", &json!({ "folder": text, "content": content })) {
                    Ok(_) => {
                        self.browser.relist();
                        self.status = Status::Done(format!("Added {text} to the browser"));
                    }
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
                return;
            }
        }
        self.settings_changed = true;
    }

    /// Samples dragged out of every Suhina window, taken once: the desktop app starts a system
    /// drag of those files, offering a copy only, so the originals stay (#865).
    pub fn take_drag_out(&mut self) -> Option<Vec<PathBuf>> {
        self.drag_out.take()
    }

    /// What a system drag of samples out of the window came to, for the status line.
    pub fn drag_out_ended(&mut self, result: Result<bool, String>) {
        self.status = match result {
            Ok(true) => Status::Done("Copied the samples where they were dropped".into()),
            Ok(false) => return,
            Err(e) => Status::Error(format!("Could not drag the samples out: {e}")),
        };
    }

    /// A project the user took off the recent list on the start panel, for the app to forget.
    pub fn take_forget_request(&mut self) -> Option<PathBuf> {
        self.forget_request.take()
    }

    /// A new project the user asked for, for the app to make and open in a new tab.
    pub fn take_new_request(&mut self) -> Option<NewProject> {
        self.new_request.take()
    }

    /// A project file saved since the app last asked, for the recent projects.
    pub fn take_saved_path(&mut self) -> Option<PathBuf> {
        self.saved_path.take()
    }

    /// Saves the active project: to its own `.suhina` file, or, the first time and when `ask`,
    /// to a name and folder the user gives.
    fn save_active(&mut self, ask: bool) {
        self.save_active_collecting(ask, false);
    }

    /// File › Collect and save: the audio the project plays from outside its folder is copied
    /// into it, then the project is saved (asking for a name when it has no file yet).
    fn collect_and_save(&mut self) {
        self.save_active_collecting(false, true);
    }

    /// Copies the project's audio from outside `path`'s folder into it (`project.collect`).
    /// Returns whether that went well.
    fn collect_into(&mut self, path: &Path) -> bool {
        let folder = path.parent().map_or_else(PathBuf::new, Path::to_path_buf);
        match self.projects.execute("project.collect", &json!({ "folder": folder.display().to_string() })) {
            Ok(_) => true,
            Err(e) => {
                self.status = Status::Error(e.message().to_owned());
                false
            }
        }
    }

    fn save_active_collecting(&mut self, ask: bool, collect: bool) {
        let Some(id) = self.projects.active() else { return };
        match self.own_file(id) {
            Some(path) if !ask => {
                if !collect || self.collect_into(&path) {
                    let _ = self.save_to(&path, false, None);
                }
            }
            own => {
                let folder =
                    own.as_deref().and_then(Path::parent).map_or_else(|| self.projects_folder(), Path::to_path_buf);
                let name = self.projects.name(id).unwrap_or("Untitled").to_string();
                self.save_prompt = Some(SavePrompt {
                    template: false,
                    name,
                    folder: folder.display().to_string(),
                    focus: true,
                    collect,
                    format: SaveFormat::Suhina,
                    replace: None,
                });
            }
        }
    }

    /// The project's own `.suhina` file, once it has been saved or was opened from one.
    fn own_file(&self, id: ProjectId) -> Option<PathBuf> {
        self.projects.get(id)?.source().filter(|s| suhina_session::is_project_file(s)).map(Path::to_path_buf)
    }

    /// Asks for a name to save the active project as a template under.
    fn save_template(&mut self) {
        let Some(id) = self.projects.active() else { return };
        let name = self.projects.name(id).unwrap_or("Template").to_string();
        let folder = self.templates_folder().display().to_string();
        self.save_prompt = Some(SavePrompt {
            template: true,
            name,
            folder,
            focus: true,
            collect: false,
            format: SaveFormat::Suhina,
            replace: None,
        });
    }

    /// Runs `project.save` on the active project; a template is a copy. A DAWproject copy's
    /// packaging runs on a worker, so the window keeps painting while its audio is deflated.
    fn save_to(&mut self, path: &Path, template: bool, format: Option<&str>) -> SaveResult {
        let dawproject = format == Some("dawproject")
            || (format.is_none()
                && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dawproject")));
        if dawproject {
            if template {
                self.status = Status::Error("a template is a Suhina project, not a DAWproject copy".into());
                return SaveResult::Failed;
            }
            if self.save_worker.is_some() {
                self.status = Status::Hint("A save is already running".into());
                return SaveResult::Failed;
            }
            let Some(id) = self.projects.active() else {
                self.status = Status::Error("no project is open".into());
                return SaveResult::Failed;
            };
            let Some(session) = self.projects.get_mut(id) else {
                self.status = Status::Error("no project is open".into());
                return SaveResult::Failed;
            };
            let prepared = match session.prepare_dawproject(path.to_path_buf()) {
                Ok(prepared) => prepared,
                Err(e) => {
                    self.status = Status::Error(e.message().to_owned());
                    return SaveResult::Failed;
                }
            };
            let (sender, result) = std::sync::mpsc::channel();
            let handle = std::thread::spawn(move || {
                let _ = sender.send(prepared.write());
            });
            self.save_worker = Some(SaveWorker { path: path.to_path_buf(), result, handle });
            self.status = Status::Hint(format!("Saving {}…", path.display()));
            return SaveResult::Pending;
        }
        let params = json!({ "path": path.display().to_string(), "copy": template });
        match self.projects.execute("project.save", &params) {
            Ok(saved) => {
                let written = saved["path"].as_str().map_or_else(|| path.to_path_buf(), PathBuf::from);
                let what = if template { "Saved the template" } else { "Saved" };
                self.status = Status::Done(format!("{what} {}", written.display()));
                if !template {
                    self.saved_path = Some(written);
                }
                SaveResult::Saved
            }
            Err(e) => {
                self.status = Status::Error(e.message().to_owned());
                SaveResult::Failed
            }
        }
    }

    /// Takes the result of a DAWproject copy's worker, if it has finished.
    fn poll_save_worker(&mut self) {
        let Some(worker) = self.save_worker.take() else { return };
        match worker.result.try_recv() {
            Ok(Ok(warnings)) => {
                let _ = worker.handle.join();
                let what = format!("Saved a copy {}", worker.path.display());
                self.status = if warnings.is_empty() {
                    Status::Done(what)
                } else {
                    Status::Hint(format!("{what}. Warnings: {}", warnings.join("; ")))
                };
            }
            Ok(Err(e)) => {
                let _ = worker.handle.join();
                self.status = Status::Error(e);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => self.save_worker = Some(worker),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let _ = worker.handle.join();
                self.status = Status::Error("the save worker stopped before it wrote the file".into());
            }
        }
    }

    /// The project dialog and the save prompt, over the window, and what was chosen in them.
    fn project_dialogs(&mut self, ui: &Ui, window: Rect) {
        self.poll_save_worker();
        // Keep painting while a copy packages, so its result is taken as soon as it is there.
        if self.save_worker.is_some() {
            ui.ctx().request_repaint();
        }
        let name = self.projects.active().and_then(|id| self.projects.name(id)).unwrap_or("the project").to_string();
        match self.missing.panel(ui, window, &name) {
            Some(crate::app::missing_files::Outcome::Apply(files)) => self.relink(files),
            Some(crate::app::missing_files::Outcome::PickFile) => self.ask_pick(PickField::MissingFile),
            Some(crate::app::missing_files::Outcome::PickFolder) => self.ask_pick(PickField::MissingFolder),
            Some(crate::app::missing_files::Outcome::Reveal(path)) => self.reveal = Some(path),
            None => {}
        }
        if let Some(mut state) = self.project_dialog.take() {
            match project_dialog::show(ui, window, &mut state, &self.project_lists) {
                Some(Choice::Open(path)) => self.request_open(path),
                Some(Choice::NewBlank { returns }) => self.new_request = Some(NewProject::Blank { returns }),
                Some(Choice::NewFromTemplate(path)) => self.new_request = Some(NewProject::Template(path)),
                Some(Choice::Browse) => {
                    self.project_dialog = Some(state);
                    self.ask_pick(PickField::OpenProject);
                }
                Some(Choice::Close) => {}
                None => self.project_dialog = Some(state),
            }
        }
        if let Some(mut prompt) = self.save_prompt.take() {
            match project_dialog::show_save(ui, window, &mut prompt) {
                Some(SaveChoice::Save(path)) => {
                    // A DAWproject write is a copy and cannot satisfy Save-before-quit; ask for
                    // the Suhina file before spending a packaging pass on it.
                    if prompt.format == SaveFormat::Dawproject && self.save_then.is_some() {
                        prompt.format = SaveFormat::Suhina;
                        project_dialog::retarget_name(&mut prompt.name, SaveFormat::Suhina);
                        prompt.replace = None;
                        self.save_prompt = Some(prompt);
                        self.status = Status::Hint("Save the project as a Suhina project to quit.".into());
                    } else {
                        let collected = !prompt.collect || self.collect_into(&path);
                        let result = if collected {
                            self.save_to(&path, prompt.template, Some(prompt.format.extension()))
                        } else {
                            SaveResult::Failed
                        };
                        match result {
                            SaveResult::Saved => {
                                if let Some(leaving) = self.save_then.take() {
                                    self.leave(leaving);
                                }
                            }
                            SaveResult::Pending | SaveResult::Failed => self.save_then = None,
                        }
                    }
                }
                // Cancelling the name also cancels closing or quitting.
                Some(SaveChoice::Cancel) => self.save_then = None,
                Some(SaveChoice::BrowseFolder) => {
                    self.save_prompt = Some(prompt);
                    self.ask_pick(PickField::SaveFolder);
                }
                None => self.save_prompt = Some(prompt),
            }
        }
        if let Some(mut editor) = self.source_editor.take() {
            if let Some((track, device)) = editor.reload.clone() {
                let report = source_editor::device_path(&device).and_then(|path| {
                    self.projects.session_mut(Some(editor.project)).ok().and_then(|s| s.plugin_report_at(track, &path))
                });
                match report.map(|report| report.status) {
                    Some(PluginStatus::Running) => {
                        editor.reload = None;
                        editor.notice = Some("Saved; the device reloaded.".to_owned());
                        editor.error = None;
                    }
                    Some(PluginStatus::Crashed(why)) | Some(PluginStatus::Failed(why)) => {
                        editor.reload = None;
                        editor.error = Some(format!("The device did not start: {why}"));
                    }
                    Some(PluginStatus::Missing) => {
                        editor.reload = None;
                        editor.error = Some("The device's plug-in is missing.".to_owned());
                    }
                    _ => {}
                }
            }
            match source_editor::show(ui, window, &mut editor) {
                Some(source_editor::SourceChoice::Save) => {
                    self.quit_after_source_editor = false;
                    let params = json!({
                        "track": editor.track.0,
                        "device": editor.device,
                        "id": editor.id,
                        "source": editor.text,
                    });
                    match self.projects.execute_in(Some(editor.project), "device.setFaustSource", &params) {
                        Ok(result) => {
                            let unchanged = result["unchanged"].as_bool() == Some(true);
                            let restarted = result["restarted"].as_bool() == Some(true);
                            editor.notice = Some(if unchanged {
                                "No change to save.".to_owned()
                            } else if restarted {
                                "Saved; the device is reloading…".to_owned()
                            } else {
                                "Saved; the device reloads when the project opens.".to_owned()
                            });
                            editor.metadata = result["metadata"].clone();
                            editor.reload = restarted.then(|| (editor.track, editor.device.clone()));
                            editor.original.clone_from(&editor.text);
                            editor.error = None;
                            editor.confirm_close = false;
                        }
                        Err(e) => editor.error = Some(e.message().to_owned()),
                    }
                    self.source_editor = Some(editor);
                }
                Some(source_editor::SourceChoice::Close) => {
                    if self.quit_after_source_editor {
                        self.quit_after_source_editor = false;
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                Some(source_editor::SourceChoice::KeepEditing) => {
                    self.quit_after_source_editor = false;
                    self.source_editor = Some(editor);
                }
                None => self.source_editor = Some(editor),
            }
        }
        if let Some(mut state) = self.export_dialog.take() {
            self.fill_export_dialog(&mut state);
            match export_dialog::show_export(ui, window, &mut state) {
                // The dialog stays up while the export runs on its worker (showing its progress),
                // and a failure keeps it with its settings. Its settings are remembered for the
                // project so reopening Export shows them again.
                Some(ExportChoice::Export(job)) => {
                    self.remember_new_export_dialog(state.clone());
                    self.export_dialog = Some(state);
                    self.start_export(job);
                }
                Some(ExportChoice::Browse) => {
                    self.export_dialog = Some(state);
                    self.ask_pick(PickField::ExportFile);
                }
                // The dialog closed with Cancel: over a gathering export the gather is cancelled,
                // over a rendering one its worker is asked to stop at its next block. Over an
                // idle form there is nothing to cancel; Cancel reverts the next dialog to the
                // project's defaults.
                Some(ExportChoice::Cancel) => self.cancel_export(),
                // Continue in background (or the close button over a rendering export): the
                // dialog hides and the worker goes on, its result still taken. Its settings are
                // remembered per project.
                Some(ExportChoice::Background) => self.remember_export_dialog(state),
                None => self.export_dialog = Some(state),
            }
        }
        // A recovery offer, and the agent prompt after it, wait for the dialogs that ask about
        // a project, the question about a clip's plug-in edits among them.
        let other_dialog = self.unsaved_prompt.is_some()
            || self.save_prompt.is_some()
            || self.project_dialog.is_some()
            || self.source_editor.is_some()
            || self.ara_prompt.is_some()
            || self.folder_drop.is_some()
            || self.group_removal.is_some()
            || self.unfreeze.is_some()
            || self.name_clash.is_some();
        if !other_dialog && let Some(offer) = self.recovery.first().cloned() {
            let written = suhina_session::backup::date_time(offer.written);
            let written = written.get(..16).unwrap_or(&written);
            match project_dialog::show_recovery(ui, window, &offer.name(), written, offer.file.is_some()) {
                Some(RecoveryChoice::Open) => {
                    self.projects.forget_backup(&offer.backup);
                    self.recovery.remove(0);
                    self.recovery_open = Some(offer);
                }
                Some(RecoveryChoice::ShowFolder) => self.reveal = Some(offer.backup),
                Some(RecoveryChoice::Ignore) => {
                    self.projects.forget_backup(&offer.backup);
                    self.recovery.remove(0);
                }
                None => {}
            }
        }
        self.tab_switcher_ui(ui.ctx());
        self.quick_add_ui(ui.ctx());
        if let Some((target, mut draft, focused)) = self.rename.take() {
            let (mut keep, mut apply) = (true, None);
            // The field sits on the clip's name, where the views drew it last frame: Enter or a
            // click elsewhere renames, Escape leaves the name as it was.
            // A device by its track and place, a track by its id, an arrangement clip by its id,
            // a slot's clip by its track and scene.
            let renamed_device = target.get("rename_device").and_then(serde_json::Value::as_u64);
            let device = target.get("device").cloned().unwrap_or(serde_json::Value::Null);
            let renamed_track = target.get("rename_track").and_then(serde_json::Value::as_u64);
            let key = rename_key(&target);
            let what = if renamed_device.is_some() {
                "Device name"
            } else if renamed_track.is_some() {
                "Track name"
            } else {
                "Clip name"
            };
            let now = ui.ctx().cumulative_pass_nr();
            let place =
                ui.ctx().data(|d| d.get_temp::<NameSpot>(key)).filter(|spot| now.saturating_sub(spot.pass) <= 2);
            match place {
                None => keep = false,
                Some(spot) => {
                    // The field takes the name's own place and colors, with no frame of its
                    // own (#916): the name as it reads, the cursor after it.
                    let rect = spot.rect;
                    crate::kit::floating::area(
                        ui.ctx(),
                        egui::Id::unique("inline-rename"),
                        crate::kit::floating::Kind::Own,
                    )
                    .order(egui::Order::Foreground)
                    .fixed_pos(rect.min)
                    .show(ui.ctx(), |ui| {
                        // An opaque back in the name's own color, so the name the view drew
                        // under the field does not show through it.
                        let back = ui.painter().add(egui::Shape::Noop);
                        // The selected name is a shade of its own ink on its own color, not
                        // the theme's selection color, which on a colored header reads as a
                        // box of its own.
                        let selection = &mut ui.visuals_mut().selection;
                        selection.bg_fill = motion::mix(spot.fill.to_opaque(), spot.text, 0.28);
                        selection.stroke.color = spot.text;
                        let field_id = egui::Id::unique("inline-rename-field");
                        let field = ui.put(
                            rect,
                            egui::TextEdit::singleline(&mut draft)
                                .id(field_id)
                                .frame(egui::Frame::NONE)
                                .margin(egui::Margin::ZERO)
                                .font(theme::ui_font(spot.size))
                                .text_color(spot.text)
                                .align(egui::Align2::LEFT_CENTER)
                                .min_size(rect.size())
                                .desired_width(rect.width()),
                        );
                        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, what));
                        let covered = field.rect.union(rect);
                        // A name is typed on where it reads, with nothing behind it: its view
                        // leaves its own name out meanwhile ([`renaming`]). A field that opens
                        // elsewhere (a folded strip's, a clip slot's) keeps a back in the name's
                        // color.
                        let on_name = ui.ctx().data(|d| d.get_temp::<bool>(key.with(ON_NAME))).unwrap_or(false);
                        if !on_name {
                            ui.painter().set(back, egui::Shape::rect_filled(covered, 2.0, spot.fill.to_opaque()));
                        }
                        if !focused {
                            field.request_focus();
                            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), field_id) {
                                // The name stays as it reads, the cursor after it, nothing selected.
                                let end = egui::text::CCursor::new(draft.chars().count());
                                let all = egui::text::CCursorRange::two(end, end);
                                state.cursor.set_char_range(Some(all));
                                state.store(ui.ctx(), field_id);
                            }
                        }
                        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                        if escape {
                            keep = false;
                        } else if field.lost_focus() && focused {
                            let name = draft.trim();
                            apply = match (renamed_track, target.get("clips")) {
                                // A device keeps a name too: an empty one leaves it as it was.
                                _ if renamed_device.is_some() => {
                                    renamed_device.filter(|_| !name.is_empty()).map(|track| {
                                        Action::new(
                                            "device.rename",
                                            json!({ "track": track, "device": device.clone(), "name": name }),
                                        )
                                    })
                                }
                                // A track keeps a name: an empty one leaves it as it was.
                                (Some(_), _) if name.is_empty() => None,
                                (Some(track), _) => {
                                    Some(Action::new("track.rename", json!({ "track": track, "name": name })))
                                }
                                (None, Some(clips)) => Some(Action::new(
                                    "clip.renameMany",
                                    json!({ "clips": clips.clone(), "name": name }),
                                )),
                                (None, None) => {
                                    let mut params = target.clone();
                                    params["name"] = json!(name);
                                    Some(Action::new("clip.rename", params))
                                }
                            };
                            keep = false;
                        }
                    });
                }
            }
            if keep {
                self.rename = Some((target, draft, true));
            }
            if let Some(action) = apply {
                self.run(&action);
            }
        }
        if self.updates.open
            && let Some(wanted) = self.updates.show(ui, window, &self.settings.updates)
        {
            self.updates_wanted(ui.ctx(), wanted);
        }
        if let Some((field, to)) = self.folder_move.clone() {
            let what =
                if field == PickField::DataFolder { "settings, themes, browser library and backups" } else { "themes" };
            let target = to.clone().unwrap_or_else(|| {
                if field == PickField::DataFolder {
                    self.data_default_folder.clone()
                } else {
                    self.themes_default_folder.clone()
                }
            });
            match project_dialog::show_folder_move(ui, window, what, &target.display().to_string()) {
                Some(true) => {
                    let text = to.map_or_else(String::new, |p| p.display().to_string());
                    if field == PickField::ThemesFolder {
                        let from = self.themes_folder();
                        self.settings.themes_folder = text;
                        self.theme_move = Some((from, self.themes_folder()));
                    } else {
                        self.settings.data_folder = text;
                    }
                    self.settings_changed = true;
                    self.folder_move = None;
                }
                Some(false) => self.folder_move = None,
                None => {}
            }
        }
        if let Some((path, name)) = self.theme_import.clone() {
            match project_dialog::show_theme_import(ui, window, &name) {
                Some(project_dialog::ImportChoice::Replace) => {
                    self.themes.import_again(path, true);
                    self.theme_import = None;
                }
                Some(project_dialog::ImportChoice::Copy) => {
                    self.themes.import_again(path, false);
                    self.theme_import = None;
                }
                Some(project_dialog::ImportChoice::Cancel) => self.theme_import = None,
                None => {}
            }
        }
        if self.about_open {
            match project_dialog::show_about(ui, window) {
                Some(AboutChoice::Copy) => {
                    let line = project_dialog::version_line();
                    ui.ctx().copy_text(line.clone());
                    self.status = Status::Done(format!("Copied {line}"));
                }
                Some(AboutChoice::Close) => self.about_open = false,
                None => {}
            }
        }
        // The agent prompt waits for every other dialog, About and Settings among them.
        let other_dialog = other_dialog
            || self.unsaved_prompt.is_some()
            || !self.recovery.is_empty()
            || self.about_open
            || self.theme_import.is_some()
            || self.folder_move.is_some()
            || self.settings_open;
        if !other_dialog && let Some((connection, client)) = self.agent_asks.first().cloned() {
            let mut remember = self.agent_remember;
            let choice = project_dialog::show_agent(ui, window, &client, &mut remember);
            self.agent_remember = remember;
            if let Some(choice) = choice {
                let allow = choice == AgentChoice::Allow;
                let remembered = self.agent_remember;
                if remembered {
                    self.agent_remembered = Some(allow);
                }
                self.agent_asks.remove(0);
                self.agent_answers.push((connection, allow));
                if remembered {
                    for (pending, _) in self.agent_asks.drain(..) {
                        self.agent_answers.push((pending, allow));
                    }
                }
                self.agent_remember = false;
                self.status = Status::Done(match (allow, remembered) {
                    (true, false) => format!("{client} may work on the open projects"),
                    (true, true) => format!("{client} may work on the open projects (remembered)"),
                    (false, false) => format!("{client} was not let in"),
                    (false, true) => format!("{client} was not let in (remembered)"),
                });
            }
        }
        if let Some((action, plugin)) = self.ara_prompt.take() {
            match project_dialog::show_ara_edits(ui, window, &plugin) {
                Some(AraEditsChoice::Keep) => self.run(&self.with_ara_edits(&action, "keep")),
                Some(AraEditsChoice::New) => self.run(&self.with_ara_edits(&action, "new")),
                Some(AraEditsChoice::Cancel) => {}
                None => self.ara_prompt = Some((action, plugin)),
            }
        }
        if let Some((files, folder, copy, taken)) = self.name_clash.take() {
            let name = folder.file_name().map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into());
            match name_clash_dialog::show(ui, window, &taken, files.len(), &name) {
                Some(NameClashChoice::KeepBoth) => self.files_into_folder_now(files, &folder, copy),
                Some(NameClashChoice::Skip) => {
                    let free: Vec<PathBuf> = files.into_iter().filter(|f| !drops::name_taken(f, &folder)).collect();
                    if free.is_empty() {
                        self.status =
                            Status::Hint(format!("Nothing to {} into {name}", if copy { "copy" } else { "move" }));
                    } else {
                        self.files_into_folder_now(free, &folder, copy);
                    }
                }
                Some(NameClashChoice::Cancel) => {}
                None => self.name_clash = Some((files, folder, copy, taken)),
            }
        }
        if let Some((files, folder)) = self.folder_drop.take() {
            let name = folder.file_name().map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into());
            let mut remember = self.folder_drop_remember;
            let choice = folder_drop_dialog::show(ui, window, files.len(), &name, &mut remember);
            self.folder_drop_remember = remember;
            let copy = match choice {
                Some(FolderDropChoice::Move) => Some(false),
                Some(FolderDropChoice::Copy) => Some(true),
                Some(FolderDropChoice::Cancel) | None => None,
            };
            if choice.is_none() {
                self.folder_drop = Some((files, folder));
            } else if let Some(copy) = copy {
                if self.folder_drop_remember {
                    self.settings.view.folder_drop = if copy { FolderDrop::Copy } else { FolderDrop::Move };
                    self.settings_changed = true;
                }
                self.files_into_folder(files, &folder, copy);
            }
            if choice.is_some() {
                self.folder_drop_remember = false;
            }
        }
        if let Some((project, action, names)) = self.group_removal.take() {
            if self.projects.active() == Some(project) {
                match group_removal_dialog::show(ui, window, &names, &mut self.group_removal_remember) {
                    Some(group_removal_dialog::Choice::Remove) => {
                        if self.group_removal_remember {
                            self.settings.view.remove_group_processing = true;
                            self.settings_changed = true;
                        }
                        self.group_removal_remember = false;
                        self.run(&action);
                    }
                    Some(group_removal_dialog::Choice::Cancel) => self.group_removal_remember = false,
                    None => self.group_removal = Some((project, action, names)),
                }
            } else {
                self.group_removal_remember = false;
            }
        }
        // A drag that was refused is let go first: the dialog would not take the pointer from it.
        if (self.unfreeze_shown || ui.ctx().dragged_id().is_none())
            && let Some((project, action, track, name)) = self.unfreeze.take()
        {
            self.unfreeze_shown = false;
            if self.projects.active() == Some(project) {
                match unfreeze_dialog::show(ui, window, &name) {
                    Some(unfreeze_dialog::Choice::Unfreeze) => {
                        self.run(&Action::new("track.unfreeze", json!({ "track": track.0 })));
                        // A drag is not made again: the value refused was one of many.
                        if action.params.get("gesture").is_none() {
                            self.run(&action);
                        }
                    }
                    Some(unfreeze_dialog::Choice::Cancel) => {}
                    None => {
                        self.unfreeze = Some((project, action, track, name));
                        self.unfreeze_shown = true;
                    }
                }
            }
        }
        if let Some(leaving) = self.unsaved_prompt.take() {
            let name = self.projects.name(leaving.project).unwrap_or("Untitled").to_string();
            let doing = match leaving.then {
                AfterLeaving::Close => "closing it",
                AfterLeaving::Replace(_) => "opening another project in its place",
                AfterLeaving::Quit(_) => "quitting",
            };
            match project_dialog::show_unsaved(ui, window, &name, doing) {
                Some(UnsavedChoice::Save) => self.save_and_leave(leaving),
                Some(UnsavedChoice::DontSave) => self.leave(leaving),
                // Restart now waits for the next Restart now once the quit is called off.
                Some(UnsavedChoice::Cancel) => self.restart = false,
                None => self.unsaved_prompt = Some(leaving),
            }
        }
    }

    /// The names of the plug-ins editing clips which `action` moves or copies to another track
    /// (ADR 0033 step 6), so Keep edits or Copy as new is asked first; `None` otherwise, and for
    /// a move that already says (`ara_edits`).
    fn ara_clips_leaving(&self, action: &Action) -> Option<String> {
        if !matches!(action.id, "clip.move" | "clip.moveMany") || !action.params["araEdits"].is_null() {
            return None;
        }
        let p = &action.params;
        let to = p["toTrack"].as_u64().and_then(|t| u32::try_from(t).ok()).map(TrackId);
        let other_track = to.is_some() || p["tracksBy"].as_i64().is_some_and(|by| by != 0) || p["toNewTrack"] == true;
        if !other_track {
            return None;
        }
        let session = self.session()?;
        let project = session.project();
        let ids: Vec<u32> = match action.id {
            "clip.move" => p["clip"].as_u64().and_then(|c| u32::try_from(c).ok()).into_iter().collect(),
            _ => p["clips"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| c["clip"].as_u64().and_then(|c| u32::try_from(c).ok()))
                .collect(),
        };
        let mut names = Vec::new();
        for name in ids.into_iter().filter_map(|id| {
            let lane = project.arrangement.lanes.iter().find(|l| l.clips.iter().any(|c| c.id.0 == id))?;
            let track = lane.track?;
            if to == Some(track) {
                return None;
            }
            let device = session.clip_ara_device(track, ClipId(id))?;
            let channel = project.channel_of_track(track)?;
            channel.devices.get(device).map(|d| d.name.as_str())
        }) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        (!names.is_empty()).then(|| names.join(", "))
    }

    /// `action` (a clip's move or a selection's) as `clip.moveMany` with `ara_edits` set.
    fn with_ara_edits(&self, action: &Action, edits: &str) -> Action {
        let mut params = action.params.clone();
        if action.id == "clip.move" {
            let id = params["clip"].as_u64().unwrap_or_default();
            let start = self
                .session()
                .and_then(|s| {
                    s.project()
                        .arrangement
                        .lanes
                        .iter()
                        .flat_map(|l| &l.clips)
                        .find(|c| u64::from(c.id.0) == id)
                        .map(|c| c.start)
                })
                .unwrap_or_default();
            let beats = params["start"].as_f64().unwrap_or(start) - start;
            if let Some(map) = params.as_object_mut() {
                map.remove("clip");
                map.remove("start");
            }
            params["clips"] = json!([{ "clip": id }]);
            params["beats"] = json!(beats);
        }
        params["araEdits"] = json!(edits);
        Action::new("clip.moveMany", params)
    }

    /// The window's title: the active project, with a dot while it has unsaved changes.
    fn update_title(&mut self, ctx: &egui::Context) {
        let title = match self.projects.active() {
            Some(id) => {
                let name = self.projects.name(id).unwrap_or("Untitled");
                let unsaved = self.projects.get(id).is_some_and(Session::has_unsaved_changes);
                format!("{name}{} - Suhina", if unsaved { " •" } else { "" })
            }
            None => "Suhina".to_string(),
        };
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    /// For tests and renders: waits until the background image being loaded is ready, so the
    /// next frame shows it. Returns at once when none is loading.
    pub fn wait_for_background(&mut self) {
        self.background.wait();
    }

    /// For tests and renders: waits for the work the window has on other threads, the background
    /// image being loaded ([`App::wait_for_background`]), the sample map's layout and a
    /// DAWproject copy being packaged, so the next frame takes in their results. Returns at once
    /// when nothing is on the way.
    pub fn wait_for_workers(&mut self) {
        self.background.wait();
        self.sample_map.wait_for_workers();
        // The copy's answer is put back where the next frame's `try_recv` takes it in
        // (`poll_save_worker`), so that frame sets the status as it does in the app; a worker
        // gone without answering leaves its receiver disconnected, as it was.
        if let Some(worker) = self.save_worker.as_mut() {
            let (sender, receiver) = std::sync::mpsc::channel();
            if let Ok(result) = worker.result.recv() {
                let _ = sender.send(result);
            }
            worker.result = receiver;
        }
    }

    /// A theme file read again after it changed on disk; the window redraws in it if it is the
    /// theme in use.
    pub fn put_theme(&mut self, ctx: &egui::Context, entry: ThemeEntry) {
        if self.themes.put(entry) {
            ctx.request_repaint();
        }
    }

    /// What to do with the theme files, in order, once: themes changed in Settings to write, a
    /// file to rename, the files to read again, a backup or the template to write, a dropped
    /// file to bring in.
    pub fn take_theme_actions(&mut self) -> Vec<FileAction> {
        self.themes.take_actions()
    }

    /// The waveforms of the open project's audio files, once they are decoded.
    pub fn set_waveforms(&mut self, waveforms: crate::kit::waveform::Waveforms) {
        self.waveforms = std::sync::Arc::new(waveforms);
        self.timeline = None;
    }

    /// Uses `keymap` for the keys from now on, as loaded from the keymap file.
    pub fn set_keymap(&mut self, keymap: Keymap) {
        self.keymap = keymap;
    }

    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    /// The keymap, once after each change, for the app to save.
    pub fn take_changed_keymap(&mut self) -> Option<Keymap> {
        std::mem::take(&mut self.keymap_changed).then(|| self.keymap.clone())
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The settings, once after each change, for the app to save.
    pub fn take_changed_settings(&mut self) -> Option<Settings> {
        std::mem::take(&mut self.settings_changed).then(|| self.settings.clone())
    }

    /// Facts the Settings page shows, such as the audio output in use.
    pub fn set_about(&mut self, about: About) {
        self.about = about;
    }

    pub fn settings_open(&self) -> bool {
        self.settings_open
    }

    pub fn set_status(&mut self, status: Status) {
        self.status = status;
    }

    /// Takes `error` off the status bar if it is still what it shows.
    pub fn clear_error(&mut self, error: &str) {
        if matches!(&self.status, Status::Error(shown) if shown == error) {
            self.status = Status::Hint(String::new());
        }
    }

    /// The devices picked now: the picks on the selected device's track, or that device alone.
    fn device_picks(&self) -> Vec<(TrackId, detail_view::DeviceAt)> {
        let Some(primary) = self.selected_device.clone() else { return Vec::new() };
        if self.device_picks.contains(&primary) && self.device_picks.iter().all(|(t, _)| *t == primary.0) {
            self.device_picks.clone()
        } else {
            vec![primary]
        }
    }

    /// After `action` ran: a removal of several devices that a cut or Delete readied a pick for
    /// moves the pick beside them now, in the frame the panels go, as a copy's pick waits for the
    /// copy. Moved when the keys were pressed, the pick lit the device beside them for a frame while
    /// the removed panels and the chain's scroll were still there. A removal that failed keeps the
    /// picks where they were.
    fn pick_after_removal(&mut self, action: &Action) {
        if action.id != "device.removeMany" {
            return;
        }
        let Some((track, devices, pick)) = self.after_removal.take() else { return };
        let same = action.params["track"].as_u64() == Some(u64::from(track.0))
            && action.params["devices"].as_array().is_some_and(|listed| *listed == devices);
        if same && !matches!(self.status, Status::Error(_)) {
            self.selected_device = pick.clone().map(|at| (track, at));
            self.device_picks = pick.map(|at| vec![(track, at)]).unwrap_or_default();
        }
    }

    /// The picked devices by their ids, which they keep wherever they go.
    fn picked_ids(&self) -> Vec<suhina_engine::model::DeviceId> {
        let Some(project) = self.session().map(suhina_session::Session::project) else { return Vec::new() };
        let id = |(track, at): (TrackId, detail_view::DeviceAt)| {
            let channel = project.channel_of_track(track)?;
            suhina_engine::model::device_at(&channel.devices, &at.0).map(|device| device.id)
        };
        self.device_picks().into_iter().filter_map(id).collect()
    }

    /// After an undo or a redo: the devices picked before it (`ids`) stay picked where they are now,
    /// the track they are on selected when it is another, and those it took away are let go, so
    /// the edit keys never act on the devices that stand in their places.
    fn follow_picked(&mut self, ids: &[suhina_engine::model::DeviceId]) {
        // A removed device's undo has its own rule ([`Self::pending_device_remove`]).
        if ids.is_empty() || self.pending_device_remove.is_some() {
            return;
        }
        let Some(project) = self.session().map(suhina_session::Session::project) else { return };
        let mut found = Vec::new();
        for track in project.tracks.iter().map(|t| t.id).chain([TrackId::MAIN]) {
            if let Some(channel) = project.channel_of_track(track) {
                find_devices(&channel.devices, ids, &mut Vec::new(), &mut |path| {
                    found.push((track, detail_view::DeviceAt(path.to_vec())));
                });
            }
        }
        let before = self.selected_device.as_ref().map(|(track, _)| *track);
        // Picks are on one track.
        let on = found.iter().map(|(track, _)| *track).find(|t| Some(*t) == before).or(found.first().map(|(t, _)| *t));
        found.retain(|(track, _)| Some(*track) == on);
        self.selected_device = found.last().cloned();
        self.device_picks = found;
        if let Some(track) = on.filter(|track| Some(*track) != before) {
            self.select_tracks(vec![track]);
        }
    }

    /// The picked devices as a device command's `devices` list: indices, or paths through groups.
    fn picked_devices(&self) -> Vec<Value> {
        self.device_picks().iter().map(|(_, at)| at.value()).collect()
    }

    /// A press anywhere in a device panel, its knobs and buttons included: the panel's device
    /// takes the edit keys (Ctrl+D, Delete, Ctrl+C), as a click on its background does, so a
    /// device the user is working on is the one they act on (#1355). A device not picked yet is
    /// picked alone; one already among the picks (a group holding one included) keeps them. With
    /// Ctrl or Shift held, the click that follows picks, adding or ranging as it does, and a
    /// press on a control alone changes nothing.
    fn press_device(
        &mut self,
        track: TrackId,
        at: detail_view::DeviceAt,
        picks: &[(TrackId, detail_view::DeviceAt)],
        modifiers: bool,
    ) {
        let picked = picks.iter().any(|(t, p)| *t == track && p.0.starts_with(&at.0));
        if picked {
            self.device_focus = true;
            self.arrangement.automation.let_go();
            // A press on an EQ picked again lets Delete take it after its last band went.
            if let Some(ctx) = self.frame_ctx.as_ref() {
                crate::detail::eq_curve::picked_again(ctx, track, &at);
            }
        } else if !modifiers {
            self.pick_device(track, at, false, false);
            self.pending_device_remove = None;
        }
    }

    /// A device clicked in a strip's list or the chain, on the track or inside a group: picked
    /// alone, added or taken out with Ctrl (Cmd), or with Shift the run from the device picked
    /// last, in the same chain or branch of the same track.
    fn pick_device(&mut self, track: TrackId, at: detail_view::DeviceAt, add: bool, run: bool) {
        let mut picks = self.device_picks();
        let same_track = picks.first().is_some_and(|(t, _)| *t == track);
        let key = (track, at.clone());
        if add && same_track {
            if let Some(i) = picks.iter().position(|p| *p == key) {
                if picks.len() > 1 {
                    picks.remove(i);
                }
            } else {
                picks.push(key.clone());
            }
        } else if run
            && same_track
            && let Some((_, from)) = self.selected_device.as_ref()
            && from.split().0 == at.split().0
        {
            let (parent, last) = at.split();
            let first = from.split().1;
            picks = (first.min(last)..=first.max(last))
                .map(|i| {
                    let mut path = parent.to_vec();
                    path.push(i);
                    (track, detail_view::DeviceAt(path))
                })
                .collect();
        } else {
            picks = vec![key.clone()];
        }
        self.selected_device = Some(key.clone());
        if !picks.contains(&key) {
            self.selected_device = picks.last().cloned();
        }
        self.device_picks = picks;
        self.device_focus = true;
        // The devices, not a range of automation, are what the edit keys act on now.
        self.arrangement.automation.let_go();
        // An EQ picked again lets Delete take it after its last band went.
        if let Some(ctx) = self.frame_ctx.as_ref() {
            crate::detail::eq_curve::picked_again(ctx, track, &at);
        }
        // A fresh pick says where the user is now: a removal's undo or redo no longer moves the
        // selection for them.
        self.pending_device_remove = None;
    }

    /// A project file the user asked to open, and how, for the app to open.
    pub fn take_open_request(&mut self) -> Option<(PathBuf, OpenAs)> {
        self.open_request.take()
    }

    /// Runs one command and shows its outcome in the status bar.
    pub fn run(&mut self, action: &Action) {
        if self.run_color_window_action(action) {
            return;
        }
        if let Some(gesture) = action.params.get("gesture").and_then(serde_json::Value::as_str) {
            self.open_gesture = Some(gesture.to_owned());
        }
        // A control moved by hand shows its parameter in the track's open lanes (#1205).
        self.focus_touched_lane(action);
        self.note_marker_moved(action);
        // A fader or a send dragged on one of several selected tracks moves them together.
        if let Some(wider) = self.drag_to_selection(action) {
            return self.run(&wider);
        }
        // One device's on/off or one track's mute among several selected acts on all of them.
        if let Some(wider) = self.to_selection(action) {
            return self.run(&wider);
        }
        // An undo or redo can change or take away the clip a carry holds: the carry was made
        // of what was there before, so it lets go.
        if matches!(action.id, "edit.undo" | "edit.redo") {
            self.carry = None;
            self.color_history_changed();
        }
        // Fit folder… asks for the folder first; the pick runs instrument.fitFolder.
        if action.id == "ui.instrumentFitFolder" {
            self.fit_folder_target = Some(action.params.clone());
            self.ask_pick(PickField::InstrumentFitFolder);
            return;
        }
        if action.id == "ui.addFaust" {
            let track =
                action.params.get("track").and_then(serde_json::Value::as_u64).map(|track| TrackId(track as u32));
            self.ask_faust_device(track);
            return;
        }
        if action.id == "ui.editFaustSource" {
            match self.projects.execute("device.faustSource", &action.params) {
                Ok(read) => {
                    let Some(track) = action.params.get("track").and_then(serde_json::Value::as_u64) else {
                        self.status = Status::Error("the source editor has no track".into());
                        return;
                    };
                    let Some(project) = self.projects.active() else {
                        self.status = Status::Error("the source editor needs an open project".into());
                        return;
                    };
                    let device = action.params.get("device").cloned().unwrap_or(serde_json::Value::Null);
                    let name = read["name"].as_str().unwrap_or("Faust").to_owned();
                    let path = read["path"].as_str().unwrap_or_default().to_owned();
                    let source = read["source"].as_str().unwrap_or_default().to_owned();
                    let id = read["id"].as_u64().and_then(|id| u32::try_from(id).ok()).unwrap_or(0);
                    self.source_editor = Some(source_editor::SourceEditor {
                        project,
                        track: TrackId(track as u32),
                        device,
                        id,
                        name,
                        path,
                        metadata: read["metadata"].clone(),
                        text: source.clone(),
                        original: source,
                        notice: None,
                        error: None,
                        reload: None,
                        confirm_close: false,
                    });
                }
                Err(e) => self.status = Status::Error(e.message().to_owned()),
            }
            return;
        }
        if action.id == "ui.renameClip" {
            let mut target = action.params.clone();
            let name = target.get("name").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
            if let Some(object) = target.as_object_mut() {
                object.remove("name");
            }
            self.rename = Some((target, name, false));
            return;
        }
        // The open projects' own commands (project.list, project.switch ...) run on all of them.
        if suhina_session::project_commands().iter().any(|c| c.id == action.id) {
            // Traced like every other command, so a trace shows tabs switched and closed (#821).
            suhina_plugins::trace!("action {} {}", action.id, action.params);
            if let Err(e) = self.projects.execute(action.id, &action.params) {
                self.status = Status::Error(e.message().to_owned());
            }
            // A switch or close leaves the render's project in the background; stop it rather
            // than let it finish into the new project's status or write after a close.
            if self.rendering_ara.as_ref().is_some_and(|job| {
                self.projects.active() != Some(job.project) || self.projects.get(job.project).is_none()
            }) {
                self.cancel_ara_render();
            }
            return;
        }
        // Playing stops a sample previewing in the browser: the two would play over each other.
        if action.id == "transport.play" {
            browser_view::stop_preview(&mut self.browser, &mut self.projects);
        }
        // A copied track's name reads as Settings › Arrangement › Copy names says (#946).
        let suffixed;
        let params = if matches!(action.id, "track.duplicate" | "track.paste") && action.params.get("suffix").is_none()
        {
            let mut params = action.params.clone();
            params["suffix"] = json!(self.settings.view.copy_suffix());
            suffixed = params;
            &suffixed
        } else {
            &action.params
        };
        // The devices picked before an undo or a redo, which may take them to another place or track.
        let picked = match action.id {
            "edit.undo" | "edit.redo" => self.picked_ids(),
            _ => Vec::new(),
        };
        // A critical operation is backed up first, when the settings say so.
        self.projects.back_up_before(action.id);
        let active_project = self.projects.active();
        let Ok(session) = self.projects.session_mut(None) else { return };
        // An audio track armed while it hears no input gets the default track input, or the
        // device's first input: the session gives it and says which (`track.setArm`, #682, #1191).
        suhina_plugins::trace!("action {} {}", action.id, action.params);
        // The track to select once tracks are deleted or cut: the next one, or the one before
        // when they were the last (#918). Known before the command, while they are there.
        let next_tracks = match action.id {
            "track.delete" | "track.cut" => {
                let removed: Vec<TrackId> = action
                    .params
                    .get("tracks")
                    .and_then(serde_json::Value::as_array)
                    .map(|t| t.iter().collect::<Vec<_>>())
                    .unwrap_or_else(|| action.params.get("track").into_iter().collect())
                    .into_iter()
                    .filter_map(|t| t.as_u64().and_then(|t| u32::try_from(t).ok()).map(TrackId))
                    .collect();
                actions::tracks_after_removing(session.project(), &removed)
            }
            _ => Vec::new(),
        };
        let depth = session.undo_steps();
        let ran = session.execute(action.id, params);
        // A range a duplicate moved onto its copy goes back with its undo (#1322).
        if ran.is_ok() {
            // Which copy came last decides what Ctrl+V pastes (› `CopiedLast`).
            match action.id {
                "note.copy" | "note.cut" => self.copied_last = CopiedLast::Notes,
                "device.copy" => self.copied_last = CopiedLast::Devices,
                "clip.copy" | "clip.cut" | "range.copy" | "range.cut" | "track.copy" | "track.cut"
                | "automation.copy" => self.copied_last = CopiedLast::Other,
                _ => {}
            }
            let after = session.undo_steps();
            self.arrangement.automation.follow_history(action.id, depth, after);
            if let Some(line) = clipboard_line(action.id) {
                self.clipboard_write = Some(line);
            }
        }
        // The fields themselves, not `note_added_plugin`: `session` still borrows the projects.
        let always = self.settings.plugin_editor_on_add;
        let now = std::time::Instant::now();
        if let Ok(result) = &ran
            && let Some(added) = plugin_host::pending_editor(active_project, action.id, params, result, always, now)
        {
            self.pending_editors.push(added);
        }
        match ran {
            Ok(result) if result["no_input"].as_bool() == Some(true) => {
                self.revision += 1;
                self.status = Status::Hint(
                    "Armed, but the audio device has no input: choose an input device in Settings › Audio, then pick it under Audio From"
                        .into(),
                );
            }
            Ok(result) if result["input_given"].is_string() => {
                self.revision += 1;
                let input = result["input_given"].as_str().unwrap_or_default();
                self.status = Status::Hint(format!("Armed, hearing In {input}: change it under Audio From"));
            }
            Ok(result) => {
                let colored = (action.id == "track.setColor" && result["changed"].as_bool() == Some(true))
                    || action.id == "clip.setColorMany";
                if colored
                    && action.params["gesture"].as_str() == Some(crate::interaction::color_picker::panel::GESTURE)
                {
                    self.color_window.gesture_pending = true;
                }
                if action.id == "edit.undo" {
                    self.piano_roll.undo_ran();
                }
                // Notes a note command replaced are gone: the selection stays on the same notes.
                if action.id.starts_with("note.")
                    && let Some(replaced) = result["replaced"].as_array().filter(|r| !r.is_empty())
                {
                    let replaced: Vec<usize> =
                        replaced.iter().filter_map(|i| i.as_u64().and_then(|i| usize::try_from(i).ok())).collect();
                    self.piano_roll.notes_replaced(&replaced);
                }
                // What is copied pastes into every open tab (#919).
                if Projects::copies(action.id) {
                    self.projects.share_clipboards(None);
                }
                // Duplicated or pasted tracks are selected in both views, so the next Ctrl+D
                // copies the copies (#919).
                if matches!(action.id, "track.duplicate" | "track.paste")
                    && let Some(added) = result["tracks"].as_array()
                {
                    let tracks: Vec<TrackId> = added
                        .iter()
                        .filter_map(|t| t.as_u64().and_then(|t| u32::try_from(t).ok()))
                        .map(TrackId)
                        .collect();
                    // A duplicate is as tall as the track it copies.
                    let sources = action.params["tracks"].as_array().map(|t| {
                        t.iter()
                            .filter_map(|t| t.as_u64().and_then(|t| u32::try_from(t).ok()))
                            .map(TrackId)
                            .collect::<Vec<_>>()
                    });
                    if action.id == "track.duplicate"
                        && let Some(sources) = sources.filter(|s| s.len() == tracks.len())
                    {
                        for (source, copy) in sources.iter().zip(&tracks) {
                            let height = self.arrangement.lane_height(*source);
                            self.arrangement.set_lane_height(*copy, height);
                        }
                    }
                    self.select_tracks(tracks);
                }
                // A saved preset is said in the status bar, where the library writes land
                // (`device.savePreset`, docs/decisions/0036-library-and-shipped-content.md › 5).
                if action.id == "device.savePreset" {
                    self.browser.refresh();
                    let name = result["name"].as_str().unwrap_or_default();
                    self.status = Status::Hint(format!("Preset {name} saved into the library's Presets folder"));
                }
                // A new track or bus is selected and scrolled into view (#918).
                if matches!(action.id, "track.add" | "bus.add") {
                    let id = |t: &serde_json::Value| t.as_u64().and_then(|t| u32::try_from(t).ok()).map(TrackId);
                    let tracks: Vec<TrackId> = match result["tracks"].as_array() {
                        Some(added) => added.iter().filter_map(id).collect(),
                        None => id(&result["track"]).into_iter().collect(),
                    };
                    self.select_tracks(tracks);
                }
                // After a delete or a cut the next track is selected, so the keys go on (#918).
                if matches!(action.id, "track.delete" | "track.cut") {
                    let next = self.session().and_then(|s| {
                        next_tracks.iter().copied().find(|&id| s.project().track(id).is_some()).or_else(|| {
                            s.project().tracks.iter().find(|t| s.project().track_number(t.id).is_some()).map(|t| t.id)
                        })
                    });
                    self.select_tracks(next.into_iter().collect());
                }
                // A clip made by a double-click is selected and opened, ready to edit: in the
                // Arrangement the clip, in the Launcher its slot, so the detail area shows its editor.
                if action.id == "clip.create"
                    && let Some(track) = result["track"].as_u64().and_then(|t| u32::try_from(t).ok()).map(TrackId)
                {
                    let at = |key: &str| result[key].as_u64().and_then(|i| usize::try_from(i).ok());
                    let clip = result["clip"].as_u64().and_then(|c| u32::try_from(c).ok()).map(ClipId);
                    match (clip.filter(|_| at("scene").is_none()), at("scene")) {
                        (Some(clip), _) => {
                            self.arrangement.select_clip(track, clip);
                            // Opened, as a double-click on a clip opens it.
                            self.arrangement.clip_opened = true;
                        }
                        (None, Some(scene)) => {
                            self.view.select_slot(track, scene);
                            self.view.clip_opened = true;
                        }
                        (None, None) => self.view.selected = Some(track),
                    }
                }
                // A consolidated clip is selected in place of the clips it was made of, so the
                // detail area (the piano roll) goes on showing what was being edited.
                if action.id == "clip.consolidate"
                    && let Some(track) = result["track"].as_u64().and_then(|t| u32::try_from(t).ok()).map(TrackId)
                    && let Some(clip) = result["clip"].as_u64().and_then(|c| u32::try_from(c).ok()).map(ClipId)
                {
                    self.arrangement.select_clip(track, clip);
                }
                self.follow_picked(&picked);
                // Duplicated devices: the copies are picked, so the next Ctrl+D copies them on. So
                // are devices moved or copied by a drag, on whichever track they landed.
                let landed = match action.id {
                    "device.duplicateMany" | "device.moveMany" => result["devices"].as_array().cloned(),
                    "device.move" | "device.moveToTrack" => Some(vec![result["device"].clone()]),
                    _ => None,
                };
                // On the track itself the command names no track.
                let track = result["track"].as_u64().or_else(|| action.params["track"].as_u64());
                if let Some(landed) = landed
                    && let Some(track) = track.and_then(|t| u32::try_from(t).ok()).map(TrackId)
                {
                    let picks: Vec<(TrackId, detail_view::DeviceAt)> =
                        landed.iter().filter_map(|d| Some((track, detail_view::DeviceAt::parse(d)?))).collect();
                    if let Some(last) = picks.last().cloned() {
                        self.selected_device = Some(last);
                        self.device_picks = picks;
                        self.device_focus = true;
                    }
                }
                // Duplicated clips: the copies are selected, so the next Ctrl+D copies them on.
                // So are the copies a Ctrl-drag made, on whichever track they landed (#692).
                if (action.id == "clip.duplicate"
                    || (action.id == "clip.moveMany" && action.params["copy"].as_bool() == Some(true)))
                    && let Some(made) = result["clips"].as_array()
                {
                    let copies: Vec<(TrackId, ClipId)> = made
                        .iter()
                        .filter_map(|c| {
                            let track = u32::try_from(c["track"].as_u64()?).ok()?;
                            Some((TrackId(track), ClipId(u32::try_from(c["clip"].as_u64()?).ok()?)))
                        })
                        .collect();
                    if !copies.is_empty() {
                        self.arrangement.select_clips(copies);
                    }
                }
                // Moved clips stay picked, on whichever track they landed: a clip is picked by its
                // track and its id.
                if action.id == "clip.move"
                    || (action.id == "clip.moveMany" && action.params["copy"].as_bool() != Some(true))
                {
                    let key = |c: &serde_json::Value| {
                        let track = u32::try_from(c["track"].as_u64()?).ok()?;
                        Some((TrackId(track), ClipId(u32::try_from(c["clip"].as_u64()?).ok()?)))
                    };
                    let moved: Vec<(TrackId, ClipId)> = match result["clips"].as_array() {
                        Some(made) => made.iter().filter_map(key).collect(),
                        None => key(&result).into_iter().collect(),
                    };
                    self.arrangement.clips_moved(&moved);
                }
                // Moved take pieces stay picked where they landed: a piece is picked by its take's
                // number and its place in it, which the move changes.
                if action.id == "take.movePieces"
                    && let (Some(track), Some(moved)) = (result["track"].as_u64(), result["moved"].as_array())
                    && let Ok(track) = u32::try_from(track)
                {
                    let piece = |m: &serde_json::Value| {
                        Some((
                            TrackId(track),
                            usize::try_from(m["take"].as_u64()?).ok()?,
                            usize::try_from(m["piece"].as_u64()?).ok()?,
                        ))
                    };
                    self.arrangement.take_area = None;
                    self.arrangement.take_selected = moved.iter().filter_map(piece).collect();
                }
                let changes_project = suhina_session::commands()
                    .iter()
                    .find(|c| c.id == action.id)
                    .is_some_and(|c| matches!(c.kind, CommandKind::EDIT | CommandKind::HISTORY))
                    || matches!(
                        action.id,
                        "pad.beginSampleReplace"
                            | "pad.previewSample"
                            | "pad.acceptSampleReplace"
                            | "pad.cancelSampleReplace"
                    );
                // Arming changes no project, but the track headers show it.
                if changes_project || action.id == "track.setArm" {
                    self.revision += 1;
                    if suhina_session::VALUE_EDITS.contains(&action.id) {
                        self.value_bumps += 1;
                        let track = action.params["track"].as_u64().and_then(|t| u32::try_from(t).ok()).map(TrackId);
                        if self.value_tracks.len() < 64 {
                            self.value_tracks.push(track);
                        } else {
                            self.value_tracks = vec![None];
                        }
                    }
                }
                self.fold_new_groups(&result);
                // The status line names a track by its name, read from the project as it is now.
                let done = {
                    let project = self.session().map(Session::project);
                    let track_name = |id: &Value| {
                        let track = id.as_u64().and_then(|n| u32::try_from(n).ok()).map(TrackId);
                        match (project, track) {
                            (Some(project), Some(track)) if project.track(track).is_some() => {
                                project.shown_track_name(track)
                            }
                            _ => format!("track {id}"),
                        }
                    };
                    describe(action, &track_name)
                };
                if let Some(done) = done {
                    self.status = Status::Done(done);
                }
            }
            Err(e) if !e.group_processing().is_empty() => {
                let names = e
                    .group_processing()
                    .iter()
                    .filter_map(|&id| session.project().track(id).map(|t| t.name.clone()))
                    .collect();
                let mut confirmed = action.clone();
                let mut ids = confirmed.params["removeGroupProcessing"].as_array().cloned().unwrap_or_default();
                for id in e.group_processing() {
                    if !ids.contains(&json!(id.0)) {
                        ids.push(json!(id.0));
                    }
                }
                confirmed.params["removeGroupProcessing"] = json!(ids);
                if self.settings.view.remove_group_processing && action.params.get("removeGroupProcessing").is_none() {
                    self.run(&confirmed);
                } else if let Some(project) = active_project {
                    self.group_removal = Some((project, confirmed, names));
                    self.group_removal_remember = false;
                }
            }
            Err(e) if let (Some(track), Some(project)) = (e.frozen_track(), active_project) => {
                // A drag is refused in every frame: that is one question.
                if self.unfreeze.is_none() {
                    let name = session.project().shown_track_name(track);
                    self.unfreeze = Some((project, action.clone(), track, name));
                }
            }
            // Recording and consolidating audio write files next to the project: an unsaved one
            // is saved first, so the next try works (#682, #704).
            Err(e) if e.message().to_owned().starts_with("save the project first") => {
                self.status = Status::Hint(format!(
                    "Save the project first: {}",
                    e.message().to_owned().trim_start_matches("save the project first: ")
                ));
                self.save_active(false);
            }
            Err(e) => self.status = Status::Error(e.message().to_owned()),
        }
    }

    /// A Stems file arrives as one group of its stems and its master (`clip.addFiles` reports
    /// the groups it made): the group opens folded, so the drop reads as a single lane until its
    /// triangle is clicked ([`crate::arrangement::arrangement_view`]).
    fn fold_new_groups(&mut self, result: &serde_json::Value) {
        for group in result["groups"].as_array().map(Vec::as_slice).unwrap_or_default() {
            if let Some(id) = group.as_u64().and_then(|n| u32::try_from(n).ok()) {
                self.arrangement.fold_group(TrackId(id));
            }
        }
    }

    /// Draws the window into `ui` and runs what the user asked for.
    pub fn ui(&mut self, ui: &mut Ui) {
        // Following the theme, the headers move when the theme does.
        if self.settings.track_headers.is_none() {
            self.arrangement.headers_left = headers_left(None);
        }
        self.ui_content(ui);
        if let Some(mut places) = self.editor_places.take() {
            detail_view::make_room_for_menus(ui.ctx(), &mut places);
            self.place_editors(&places);
        }
        // The surface programs read this from `project.info`: the Arrangement keeps the
        // transport's Play/Stop even while the pads show the sequencer.
        // The row as it is drawn: Main and returns have heights of their own, which
        // `lane_height` does not describe.
        let vertical_zoom = self.selected_track().map(|track| self.arrangement.row_height(track)).unwrap_or(0.0);
        if let Ok(session) = self.projects.session_mut(None) {
            session.set_arrangement_shown(self.shown == View::Arrangement);
            session.set_arrangement_zoom(self.arrangement.beat_width, vertical_zoom);
        }
        crate::kit::widgets::hide_pointer_during_value_drag(ui.ctx());
        crate::kit::widgets::note_text_edit_focus(ui.ctx());
    }

    fn ui_content(&mut self, ui: &mut Ui) {
        if !self.settings.agents {
            self.agent_remembered = None;
            self.agent_remember = false;
        }
        self.frame_ctx = Some(ui.ctx().clone());
        crate::detail::eq_curve::note_press(ui.ctx());
        crate::detail::detail_view::note_frame_start(ui.ctx());
        note_renamed(ui.ctx(), self.rename.as_ref().map(|(target, _, _)| target));
        application_bar::resize_edges(ui);
        if let Some(theme) = self.themes.get(&self.settings.theme) {
            crate::kit::skin::configure(&theme.skin);
            crate::kit::native_css::set_colors(&theme.colors);
        } else {
            crate::kit::skin::configure(&crate::kit::skin::Skin::default());
            crate::kit::native_css::set_colors(&theme::Colors::new());
        }
        // The selection color is the window's, as the theme's colors are: a chosen one goes over
        // the theme's `selection.background` before the styles are worked out.
        crate::kit::selection::set(self.settings.view.selection);
        self.arrangement.automation.colors = self.settings.view.automation;
        // The backdrop's opacity before the styles: the frame an image first shows in is faded.
        let backdrop = self.background.prepare(ui, &self.settings);
        let _css_frame = crate::kit::native_css::frame_with_motion(
            ui,
            self.settings.animations && self.settings.theme != "high-contrast",
        );
        // egui's widgets follow the sheet: the root's `Visuals` the frame's setup rebuilt.
        theme::follow_root_visuals(ui);
        // Restore the active project's view before the selection follows it or the frame's
        // snapshot is taken, so a device a command set on the newly active project is neither
        // overwritten by the previous project's pick nor mistaken for this frame's click.
        self.follow_active(ui.ctx());
        self.publish_sample_replacement(ui.ctx());
        self.sync_pad_controller(ui.ctx(), false);
        self.follow_midi_pads(ui.ctx());
        self.frame_trace.mark("follow project");
        // A selection a command from the CLI, MCP or a surface program made moves the window:
        // the track highlight and the device picked in the chain follow
        // (docs/spec/selection.md › The window follows).
        self.follow_session_selection();
        // What the window points at after following the session: only a change from this, made
        // in this frame, is a click or a key the frame's end publishes.
        let selection_before = self.window_selection();
        // The layout settings, as the window's grid reads them (#1370), so a theme's rules for
        // them paint as they lay out.
        let (detail_place, browser_side) = self.window_place(self.session().is_some());
        let mut window_builder = crate::kit::element::WINDOW.attribute("detail", detail_place.attribute());
        if let Some(side) = browser_side {
            window_builder = window_builder.attribute("browser", side.attribute());
        }
        if self.settings.view.menu_bar {
            window_builder = window_builder.attribute("menu-bar", "");
        }
        let window_style = window_builder.enter();
        let mut styled_ui = window_style.ui(ui);
        let ui = &mut *styled_ui;
        if let Err(error) = backdrop {
            self.status = Status::Error(error);
        }
        self.background.update(ui);
        // The root: the window's background, painted once under everything (over a private
        // image, at its strength). Each view, panel and bar paints only its own over it (#1233).
        let full_screen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
        let corner = if full_screen { 0 } else { self.window_corner };
        let root = window_style.background();
        ui.painter().rect_filled(ui.max_rect(), corner, root);
        window_style.paint_background(ui.painter(), ui.max_rect(), f32::from(corner));
        let liquid =
            self.themes.get(&self.settings.theme).and_then(|theme| theme.liquid).unwrap_or(self.settings.view.liquid);
        crate::kit::liquid::configure(ui.ctx(), liquid);
        crate::kit::liquid::begin_frame(
            ui.ctx(),
            self.themes.get(&self.settings.theme).map(|theme| theme.gradients.clone()).unwrap_or_default(),
        );
        crate::kit::liquid::set_effects_allowed(
            ui.ctx(),
            (self.settings.animations || self.effects_when_still) && self.settings.theme != "high-contrast",
        );
        self.frame_trace.start();
        self.frame_trace.causes(ui.ctx());
        crate::kit::widgets::release_value_drag(ui.ctx());
        // Closing: the dialog alone, so nothing of the window without its projects shows behind.
        if let Some((_, going)) = &self.quitting {
            let waiting: Vec<String> =
                going.iter().filter(|(_, g)| !g.is_finished()).map(|(name, _)| name.clone()).collect();
            closing_dialog::show(ui, ui.max_rect(), &waiting);
            self.guard_quit(ui.ctx());
            self.frame_trace.finish();
            return;
        }
        if self.projects.active().is_some() {
            // The start panel reads its lists again when it next appears.
            self.start_lists = false;
        }
        let window = ui.max_rect();
        let mut actions = Vec::new();
        // A close whose plug-ins were read, held by a dialog that opened since: it goes back to
        // the front of the leave checks, so its plug-ins are read again once the dialog is gone (an
        // edit made in a plug-in's editor meanwhile still asks whether to save), and it is not
        // handed to the held actions every frame, which would keep asking for frames.
        if self.dialog_holds_actions()
            && let Some((project, action)) = self.checked_close.take()
        {
            self.leave_checks.push_front(LeaveCheck { project, then: LeaveThen::Close(action) });
        }
        self.poll_leave_check(ui.ctx());
        // A close whose plug-ins were read goes on now.
        let checked_close = self.checked_close.take();
        if let Some((_, action)) = &checked_close {
            actions.push(action.clone());
        }
        let checked = checked_close.as_ref().map(|(project, _)| *project);
        // Whether the checked close ran: a dialog that holds the actions keeps it for later.
        let mut checked_ran = false;
        crate::detail::device_canvas::finish_sample_audition(ui.ctx(), self.projects.active(), &mut actions);
        let revision = self.revision;
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::unique(crate::interaction::menus::NAME_FIELD), self.settings.view.menu_name_field)
        });
        self.piano_roll.notes_replace = self.settings.view.notes_replace;
        self.piano_roll.covered_whole = self.settings.view.covered_whole;
        self.piano_roll.key_style = self.settings.piano_key_style;
        self.piano_roll.key_names = self.settings.piano_key_names;
        crate::detail::piano_roll::set_note_spelling(self.settings.note_spelling);
        crate::detail::piano_roll::set_default_scale(
            self.settings.default_scale_root,
            self.settings.default_scale_mode,
        );
        self.piano_roll.highlight_scale = self.settings.highlight_scale;
        self.arrangement.time_select_ctrl = self.settings.view.time_select_ctrl;
        self.arrangement.name_bar_moves = !self.settings.view.clip_halves;
        self.arrangement.grid_in_clips = self.settings.view.grid_in_clips;
        self.arrangement.header_buttons = self.settings.view.track_buttons;
        self.arrangement.send_panel = self.settings.view.send_panel;
        let take_crossfade = f64::from(self.settings.view.take_crossfade_ms());
        crate::detail::instrument_analysis::publish(
            ui.ctx(),
            self.projects.active(),
            self.projects.session_mut(None).ok(),
        );
        if let Ok(session) = self.projects.session_mut(None) {
            session.set_take_crossfade_ms(take_crossfade);
        }
        self.arrangement.set_size_settings(self.settings.view.track_sizes);
        self.arrangement.stretch_alt = self.settings.view.stretch_alt;
        self.arrangement.zoom_one = self.settings.view.alt_wheel_one;
        // The Arrangement's toolbar (#991): off, its Select tool; the view has the focus while the
        // piano roll does not.
        self.arrangement.toolbar = self.settings.view.arrangement_toolbar;
        if !self.arrangement.toolbar {
            self.arrangement.tool = arrangement_view::ArrangementTool::Select;
        }
        self.arrangement.has_focus = !self.piano_roll.focused && !self.audio_editor.focused();
        self.arrangement.take_solo = self.session().and_then(Session::take_solo);
        // The default grid from the settings: at start, and again when the setting changes.
        if self.applied_grid != Some(self.settings.view.default_grid) {
            self.applied_grid = Some(self.settings.view.default_grid);
            self.arrangement.grid =
                crate::detail::piano_roll_grid::PianoGrid::from_setting(self.settings.view.default_grid);
        }
        if self.arrangement.grid_keys[0].is_empty() {
            self.arrangement.grid_keys =
                crate::interaction::grid_menu::grid_key_labels(&self.keymap, &arrangement_view::GRID_KEYS);
        }
        if self.arrangement.toolbar && self.arrangement.tool_keys.is_empty() {
            self.arrangement.tool_keys =
                arrangement_view::TOOL_ACTIONS.iter().map(|id| self.keymap.label(id)).collect();
        }
        // A press on a view ends a device panel's hold on Delete and the mute key, as a press in
        // another view takes the piano roll's; a click on a panel (the chain's, or the expanded
        // one's) takes it again. A press on a menu or popup (one a panel opened, say) keeps it.
        if let Some(at) = ui.input(|i| i.pointer.primary_pressed().then(|| i.pointer.press_origin()).flatten())
            && ui
                .ctx()
                .layer_id_at(at)
                .is_none_or(|layer| matches!(layer.order, egui::Order::Background | egui::Order::Middle))
        {
            self.device_focus = false;
        }
        self.frame_trace.mark("input");
        // Collect before the sample map, browser or a system drop can start a new decode.
        suhina_plugins::trace::timed("drop poll", || self.poll_drop(ui.ctx()));
        self.poll_scan(ui.ctx());
        self.poll_ara_render(ui.ctx());
        self.poll_ara_cache(ui.ctx());
        self.frame_trace.mark("plug-in scan");
        self.poll_export(ui.ctx());
        self.frame_trace.mark("export");
        self.poll_plugins(ui.ctx());
        self.frame_trace.mark("plug-ins");
        // A surface program's View buttons reach the window as commands; run their window
        // actions now (the commands only queue them). A dialog holds the window's actions, as
        // it holds the menu's and the keys': the queued view actions wait for the next frame
        // after it closes rather than being lost, so a program's request is not dropped. The
        // Configure dialog holds them too.
        if !self.dialog_holds_actions() && self.plugin_configure.is_none() {
            let view_actions = self.projects.take_view_actions();
            let mut actions = Vec::new();
            for (id, params) in view_actions {
                match id.as_str() {
                    // A command says whether to show it, and works from either view.
                    "view.mixer" => self.show_arrangement_mixer(params["show"].as_bool()),
                    _ => self.do_action(&id, &mut actions),
                }
            }
            for action in actions {
                self.run(&action);
            }
        }
        self.tick_backups(ui.ctx());
        self.frame_trace.mark("backups");
        // The sample map's analysis goes on in the background; take in what it finished.
        suhina_plugins::trace::timed("sample map analysis poll", || self.projects.poll_sound_map());
        self.frame_trace.mark("sample map analysis");
        let dropped = self.dropped_files(ui);
        let manual = self.map_window.drag.is_none() && drops::manual_handoff(ui, self.browser.drag.as_deref());
        let device_keyboard = crate::detail::device_canvas::owns_keyboard(ui.ctx());
        if !self.color_window_owns_keyboard(ui.ctx()) && !device_keyboard {
            keys_for_shortcuts(ui.ctx());
        }
        if !device_keyboard {
            self.launch_keys(ui, &mut actions);
        }
        self.launch_notes(ui.ctx());
        // A menu bar item chosen while a dialog asks something is passed over, as its key is.
        let queued = std::mem::take(&mut self.queued);
        let menu_items = std::mem::take(&mut self.queued_menu_items);
        if !self.dialog_holds_actions() && self.plugin_configure.is_none() {
            for id in queued {
                self.do_action(&id, &mut actions);
            }
            for id in menu_items {
                self.run_menu_item(&id, ui.ctx(), &mut actions);
            }
        }
        // The floating color tool owns Escape while a text draft or drag is active.
        self.show_color_window(ui.ctx(), &mut actions);
        self.preview_color_targets(ui.ctx());
        self.follow_plugin_windows(suhina_plugins::take_shortcuts_toggled());
        // A shortcut pressed in a plug-in's editor window runs as if pressed here.
        editor_shortcuts(ui.ctx(), suhina_plugins::take_shortcut_keys());
        self.shortcuts(ui, &mut actions);
        self.apply_zoom(ui.ctx());
        self.frame_trace.mark("keys");
        self.sample_map_window(ui.ctx(), &mut actions);
        self.frame_trace.mark("sample map window");
        let scale = if self.settings.waveform_db {
            crate::kit::waveform::Scale::Db
        } else {
            crate::kit::waveform::Scale::Linear
        };
        crate::kit::waveform::set_scale(ui.ctx(), scale);
        crate::arrangement::envelope::set_settings(ui.ctx(), self.settings.view.envelope());
        self.frame_trace.mark("input");

        self.keep_metronome_level(ui.ctx());
        let grid = self.session().map(|s| {
            let mut grid = TrackGrid::build(s.project(), s.player().map(|p| p.monitor()));
            grid.dock(self.settings.view.fx_docked);
            grid.midi_ports = self.projects.midi_ports().to_vec();
            grid.midi_output_ports = self.projects.midi_output_ports().to_vec();
            grid.metronome = s.metronome();
            grid.click_route = s.click_route();
            grid.input_channels =
                s.player().and_then(suhina_session::Player::output_info).map_or(0, |i| i.input_channels);
            grid.output_device =
                s.player().and_then(suhina_session::Player::output_info).map_or_else(String::new, |i| i.device.clone());
            grid.control_surfaces = s.control_surface_windows().to_vec();
            for column in &mut grid.columns {
                column.armed = s.is_armed(column.track);
                column.frozen = s.freeze_state(column.track);
                column.recording = s.recording_slot(column.track);
            }
            grid
        });
        let progress = grid.as_ref().map(|g| self.progress(g)).unwrap_or_default();
        // The CPU load the control bar shows, from the engine's monitor, in per mille.
        let cpu =
            self.held_cpu.or_else(|| self.session().and_then(|s| s.player()).map(|p| p.cpu_monitor().load_milli()));
        // The program's own RAM, the control bar shows it beside the CPU: measured once a
        // second, not every frame. The plug-in host processes report their own once a second,
        // and their share is added: the number is what Suhina and its hosts use together.
        if self.next_ram.is_none_or(|at| ui.ctx().time() >= at) {
            let own = memory_stats::memory_stats().map(|s| s.physical_mem as u64);
            let hosts = suhina_plugins::host_processes();
            let theirs =
                (!hosts.is_empty()).then(|| hosts.iter().fold(0u64, |sum, (_, bytes)| sum.saturating_add(*bytes)));
            self.ram = own.map_or(theirs, |own| Some(own.saturating_add(theirs.unwrap_or(0))));
            self.next_ram = Some(ui.ctx().time() + 1.0);
            if suhina_plugins::trace::on() {
                self.trace_memory(ui.ctx(), own, &hosts);
            }
            self.trace_audio();
        }
        let ram = self.ram;
        self.frame_trace.mark("grid");
        // A press on the window's own controls: keys typed next are the window's, not those of an
        // embedded plug-in editor clicked before.
        if ui.input(|i| i.pointer.any_pressed())
            && let Some(window) = self.window
        {
            suhina_plugins::take_keyboard_back(window);
        }
        // Space pressed in a plug-in's editor window: play or stop, as Space here does.
        for _ in 0..suhina_plugins::take_transport_keys() {
            self.do_action("transport.toggle", &mut actions);
        }
        // What an ARA plug-in asked of the transport: its play and stop buttons, a click in its
        // timeline, in seconds of song time through the tempo map (#717).
        for request in suhina_plugins::take_ara_playback() {
            use suhina_plugins::protocol::AraPlayback;
            match request {
                AraPlayback::Start => actions.push(Action::new("transport.play", json!({}))),
                AraPlayback::Stop => actions.push(Action::new("transport.stop", json!({}))),
                AraPlayback::Position(seconds) => {
                    if let Some(session) = self.session() {
                        let beats = session.project().transport.tempo_map(1.0).beat_at(seconds);
                        suhina_plugins::trace!("app: ara position {seconds:.3}s -> beat {beats:.3}");
                        actions.push(Action::new("transport.setPosition", json!({ "beats": beats })));
                    }
                }
                // A loop made in the plug-in's editor is the arrangement's loop.
                AraPlayback::Cycle(start, length) => {
                    if let Some(session) = self.session() {
                        let map = session.project().transport.tempo_map(1.0);
                        let (from, to) = (map.beat_at(start), map.beat_at(start + length));
                        suhina_plugins::trace!("app: ara loop {start:.3}s +{length:.3}s -> beats {from:.3}..{to:.3}");
                        if to > from {
                            actions.push(Action::new("transport.setLoop", json!({ "start": from, "end": to })));
                        }
                    }
                }
                AraPlayback::CycleOn(on) => {
                    actions.push(Action::new("transport.setLoopEnabled", json!({ "enabled": on })));
                }
            }
        }
        self.frame_trace.mark("plug-in requests");

        // Under the system's title bar: the toolbar's background, as behind the bars below it.
        // Full screen hides the title bar, and the room with it.
        if self.title_bar > 0.0 && !full_screen {
            // No egui line under it: the strip reads as the toolbar's own top (#1487).
            egui::Panel::top("title-bar")
                .exact_size(self.title_bar)
                .show_separator_line(false)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    // The strip reads as the top of the toolbar under it, in the toolbar's color.
                    let _style_class = crate::kit::element::TOOLBAR.enter();
                    let top = egui::CornerRadius { nw: corner, ne: corner, sw: 0, se: 0 };
                    ui.painter().rect_filled(
                        ui.max_rect(),
                        top,
                        crate::kit::style_class::surface_or(crate::kit::element::app_fill("panel")),
                    );
                });
        }
        let project_info = self
            .projects
            .active()
            .map(|id| {
                let name = self.projects.name(id).unwrap_or("Untitled");
                let dirty = self.projects.get(id).is_some_and(Session::has_unsaved_changes);
                format!("{name}{}", if dirty { " •" } else { "" })
            })
            .unwrap_or_default();
        let timing = self
            .session()
            .map(|session| {
                let transport = &session.project().transport;
                format!(
                    "{:.1} BPM · {}/{}",
                    transport.tempo_bpm, transport.time_signature.numerator, transport.time_signature.denominator
                )
            })
            .unwrap_or_default();
        // The application bar is the window's title bar where Suhina draws its own (Windows); where
        // the system draws one, it would be a second.
        if crate::kit::platform::current().draws_own_title_bar() {
            let bar = crate::kit::element::APPLICATION_BAR.enter();
            egui::Panel::top("application-bar")
                .exact_size(bar_height(ui, &bar, 28.0))
                .show_separator_line(false)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    // Its items are laid out in its whole box, inside its border and padding (#1372).
                    bar_box(ui, &bar, egui::CornerRadius::ZERO);
                    ui.scope_builder(egui::UiBuilder::new().max_rect(ui.max_rect()), |ui| {
                        application_bar::show(ui, &bar, self.settings.view, &project_info, &timing)
                    })
                });
        }
        // The window is one grid (#1370): the bars, the lines over and under the views, the notice
        // strip and the panels, where the sheets put them (the user-agent sheet's grid unless a
        // theme moves them). Each region draws in its rectangle and takes input only there; a
        // region the grid gives none is not drawn.
        self.missing.sync(&mut self.projects, self.revision);
        let prompting = self.open_prompt.is_some() || self.zip_prompt.is_some();
        let missing_bar = !prompting && self.missing.bar_shows();
        // A newer build is offered in a bar over an open project; the start panel has its own
        // line (`docs/spec/updates.md` › With a project open).
        let update_bar = !prompting && !missing_bar && !self.start_panel_open() && self.updates.bar_shows();
        // The browser stays hidden on the start panel (nothing to drop into); its setting keeps
        // its value for when a project opens. It slides in and out from its side, with animations
        // on (#708).
        let browser_wanted = self.settings.browser_open && !self.start_panel_open();
        self.browser_part = motion::toward(ui.ctx(), Id::unique("browser-shown"), browser_wanted, BROWSER_SLIDE);
        let room = ui.available_rect_before_wrap();
        // The grid takes the whole room, as the panels it replaced did: what the window holds
        // reaches its edges, for what is painted behind it.
        ui.advance_cursor_after_rect(room);
        let input = self.window_input(room.size(), grid.is_some(), prompting || missing_bar || update_bar);
        let layout = crate::kit::native_css::window(&input)
            .map(|layout| layout.translated(room.min.to_vec2()))
            .unwrap_or_default();
        let region = |region: Region| layout.rect(region).filter(|rect| rect.is_positive());
        if let Some(rect) = region(Region::MenuBar) {
            let bar = crate::kit::element::MENU_BAR.enter();
            in_region(ui, rect, |ui| {
                // The menus keep 4 points from the bar's sides.
                let inside = bar_box(ui, &bar, egui::CornerRadius::ZERO).shrink2(Vec2::new(4.0, 0.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(inside), |ui| self.menu_bar(ui, &bar, &mut actions))
            });
        }
        self.frame_trace.mark("menu bar");
        if let Some(rect) = region(Region::Tabs) {
            let bar = crate::kit::element::PROJECT_TABS.enter();
            in_region(ui, rect, |ui| self.tab_row(ui, &bar, &mut actions));
        }
        if let Some(rect) = region(Region::Toolbar) {
            let bar = crate::kit::element::TOOLBAR.enter();
            in_region(ui, rect, |ui| {
                let inside = bar_box(ui, &bar, egui::CornerRadius::ZERO);
                self.control_bar(ui, &bar, inside, grid.as_ref(), cpu, ram, &mut actions)
            });
        }
        self.frame_trace.mark("control bar");
        // Samples and MIDI files from the system: dropped this frame, or still over the window.
        let system = match (self.browser.drag.is_some(), dropped.is_empty()) {
            (true, _) => None,
            (false, false) => Some((dropped, true)),
            (false, true) => Some((self.hovered_files(ui), false)).filter(|(items, _)| !items.is_empty()),
        };
        // A single snapshot for the view probe and the more specific device targets.
        let system_pointer = system.as_ref().and_then(|_| self.drag_pointer(ui.ctx()));
        let hovering = matches!(system, Some((_, false)));
        self.system_pointer = system_pointer.filter(|_| hovering);
        self.system_hint = if hovering && system_pointer.is_none() {
            system.as_ref().and_then(|(items, _)| self.fallback_hint(items))
        } else {
            None
        };
        self.status_bar_rect = region(Region::StatusBar);
        if let Some(rect) = region(Region::StatusBar) {
            let bar = crate::kit::element::STATUS_BAR.enter();
            in_region(ui, rect, |ui| {
                // The window's bottom corners are the bar's where it lies along the bottom.
                let bottom = if rect.bottom() >= room.bottom() - 0.5 {
                    egui::CornerRadius { nw: 0, ne: 0, sw: corner, se: corner }
                } else {
                    egui::CornerRadius::ZERO
                };
                // Its items are laid out in its whole box, inside its border and padding (#1372).
                bar_box(ui, &bar, bottom);
                self.status_bar(ui, &bar, grid.as_ref())
            });
        }
        self.frame_trace.mark("bars");
        let over_editor;
        // No files from the system over the window: the next drag starts with the keys as they are.
        if system.is_none() {
            self.system_separate = None;
        }
        // The lines over and under the views, in their `border-color` (the palette's line color).
        // A private image is already painted underneath the window: its transparent regions stay
        // visible instead of being covered with separator ink.
        let image = crate::kit::liquid::background_image(ui.ctx()).is_some();
        for (line, id) in [(Region::TopLine, "views-top"), (Region::BottomLine, "views-bottom")] {
            if let Some(rect) = region(line) {
                let style = crate::kit::element::SEPARATOR.id(id).attribute("kind", id).enter();
                if !image {
                    ui.painter().rect_filled(rect, 0.0, style.border());
                }
                style.paint_background(ui.painter(), rect, 0.0);
            }
        }
        {
            if let Some(rect) = region(Region::Notice) {
                let style = crate::kit::element::NOTICE_BAR.enter();
                let inside = style.paint(ui.painter(), rect).content;
                if self.open_prompt.is_some() {
                    in_region(ui, inside, |ui| self.open_prompt_bar(ui));
                } else if self.zip_prompt.is_some() {
                    in_region(ui, inside, |ui| self.zip_prompt_bar(ui));
                } else if missing_bar {
                    in_region(ui, inside, |ui| self.missing.bar(ui, inside));
                } else if update_bar && let Some(wanted) = in_region(ui, inside, |ui| self.updates.bar(ui, inside)) {
                    self.updates_wanted(ui.ctx(), wanted);
                }
            }
            let main = layout.rect(Region::Main).unwrap_or(Rect::from_min_size(room.min, Vec2::ZERO));
            self.note_mixer(region(Region::Mixer), layout.mixer_left_out);
            if let Some(panel) = region(Region::Browser) {
                over_view(ui, "panel-browser", panel, main, |ui| {
                    self.browser_panel(ui, room, panel, main, layout.browser_follows);
                });
            }
            self.frame_trace.mark("browser");
            // Include a drag begun this frame. Suppress lane probes as well as dispatch.
            over_editor = (self.browser.drag.is_some() || system.is_some())
                && self.window.is_some()
                && if self.browser.drag.is_some() {
                    drops::browser_over_editor(
                        ui,
                        self.map_window.drag,
                        suhina_plugins::over_plugin_editor,
                        suhina_plugins::plugin_editor_at,
                    )
                } else {
                    drops::system_over_editor(
                        ui,
                        system.as_ref().is_some_and(|(_, dropped)| *dropped),
                        suhina_plugins::over_plugin_editor,
                        suhina_plugins::plugin_editor_at,
                    )
                };
            let sample_drop_pointer = self.sample_drop_pointer(ui, over_editor, system.as_ref());
            detail_view::set_sample_drop_pointer(ui.ctx(), sample_drop_pointer);
            self.detail_drop = None;
            self.sample_drops.clear();
            self.pad_drops.clear();
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    crate::detail::device_canvas::sample_targets_id(),
                    Vec::<crate::detail::device_canvas::SampleTarget>::new(),
                );
                d.insert_temp(
                    crate::detail::device_canvas::pad_targets_id(),
                    Vec::<crate::detail::device_canvas::PadTarget>::new(),
                );
            });
            // A double-click on a clip opens its editor, the detail area with it when it was
            // hidden; a click only selects, so a hidden piano roll or ARA editor stays hidden
            // (#916). With the detail area showing, another clip clicked shows its editor.
            let shown_clip = self.shown_clip();
            let clicked = std::mem::take(&mut self.arrangement.clip_clicked);
            // A clip clicked takes the keys from the piano roll: Ctrl+D, Ctrl+C and Delete go to
            // the clips picked, not to notes picked in the editor before.
            if clicked {
                self.piano_roll.selected.clear();
            }
            let opened = std::mem::take(&mut self.arrangement.clip_opened) | std::mem::take(&mut self.view.clip_opened);
            if opened && shown_clip.is_some() {
                if !self.detail_open {
                    self.show_editor();
                }
                self.detail_showing = detail_view::Showing::Clip;
                // The clip view at once, in the detail area drawn this frame: the end of the frame
                // (`devices_asked`) would only see to it after the area was drawn.
                self.track_devices = false;
                self.clip_opened = true;
            }
            // One click on a clip only selects it: the detail area keeps what it shows, a track's
            // devices staying in view while clips are picked, and the clip editor showing the clip
            // clicked when it was the editor that showed. A double-click opens the editor.
            self.expanded_panel = None;
            // The Configure dialog lives with the detail area and its project: a hidden detail
            // area or another project closes it, and the detail area sets this again below when
            // the dialog is open.
            let active_project = self.projects.active();
            if self.plugin_configure_project.is_some_and(|project| Some(project) != active_project) {
                detail_view::close_configure(ui.ctx());
                self.plugin_configure_project = None;
            }
            self.plugin_configure = None;
            if !self.detail_open {
                detail_view::close_configure(ui.ctx());
                self.plugin_configure_project = None;
            }
            // The EQ panel's analyser reads the meter monitor's spectrum rings; the monitor's
            // arc goes to the panels through the frame's temp data, published here, before
            // any panel renders (docs/spec/eq.md › The panel › The analyser). A session
            // without a player drops the last one's: a monitor belongs to one engine, and a
            // panel of the next session must not read the previous session's spectrum as its
            // own.
            let monitor = self.session().and_then(|s| s.player()).map(|p| p.meter_monitor_arc());
            if let Some(monitor) = &monitor {
                // A row last watched in frame f is released at f + 2, after two frames without it.
                monitor.scope().expire(ui.ctx().cumulative_frame_nr().saturating_sub(1));
            }
            ui.ctx().data_mut(|d| match monitor {
                Some(monitor) => {
                    d.insert_temp(egui::Id::unique("lfo-scope-monitor"), std::sync::Arc::clone(&monitor));
                    d.insert_temp(egui::Id::unique("eq-spectrum"), monitor);
                }
                None => {
                    d.remove::<std::sync::Arc<suhina_engine::MeterMonitor>>(egui::Id::unique("lfo-scope-monitor"));
                    d.remove::<std::sync::Arc<suhina_engine::MeterMonitor>>(egui::Id::unique("eq-spectrum"));
                }
            });
            // The EQs an EQ's analyser can draw as its external spectrum, the active project's,
            // built again when it changed (docs/spec/eq.md › The analyser › Settings).
            let externals_key = (self.revision, self.projects.active().map(|project| project.0));
            crate::detail::eq_curve::publish_externals(ui.ctx(), self.session().map(|s| s.project()), externals_key);
            let detail_rect = layout.rect(Region::Detail);
            // The audio editor's reset dialog holds the actions only while it is drawn; the
            // detail area says so again as it draws it. Escape from the previous frame's dialog
            // is handled before shortcuts; reset the flag before the detail area draws.
            self.audio_reset_shown = false;
            let inner = match detail_rect.filter(|_| grid.is_some()) {
                Some(detail) if self.detail_open => {
                    let geometry = (main, detail, layout.detail_follows);
                    over_view(ui, "panel-detail", detail, main, |ui| self.detail_area(ui, &mut actions, geometry))
                }
                closed => {
                    self.detail_pulled = false;
                    self.end_other_ara_preview(None);
                    self.place_editors(&[]);
                    // A hidden piano roll does not keep the keyboard, nor the view to one track, and
                    // a note its audition sounds goes off.
                    self.piano_roll.focused = false;
                    self.audio_editor.set_focused(false);
                    actions.extend(self.piano_roll.stop_audition());
                    actions.extend(self.piano_roll.settle_on_hide());
                    self.arrangement.focus = None;
                    // Closed, the area keeps its splitter in the gap beside the view, to drag it open.
                    if let Some(detail) = closed.filter(|_| layout.detail_follows) {
                        self.collapsed_splitter(ui, main, detail);
                    }
                    main
                }
            };
            self.draw_chain_picture(ui);
            self.frame_trace.mark("detail");
            // What a drop over the views lands on: the view and the detail area under it.
            // The room beside the browser only, as a detail area across the full width also lies
            // under it.
            let view_area = detail_rect
                .filter(|rect| self.detail_open && rect.is_positive())
                .into_iter()
                .chain(self.mixer_rect)
                .fold(main, |all, panel| Rect::from_x_y_ranges(main.x_range(), all.union(panel).y_range()));
            // A clip whose drag or held press the view switch carried becomes the carry first,
            // so the probe below reads it on the switch's first frame.
            self.begin_clip_carry(ui.ctx());
            // A drag from the browser, or files from the system: the views say what is under the
            // pointer.
            let dragged = if over_editor {
                None
            } else {
                self.browser.drag.clone().or_else(|| system.as_ref().map(|(items, _)| items.clone()))
            };
            let dropped = dragged.as_deref().map(|items| self.carried_files(items)).unwrap_or_default();
            // The tracks a drop turns to its first file's kind, for the files to be drawn there.
            let mut empty_tracks = Vec::new();
            let mut refused_tracks = Vec::new();
            if !dropped.is_empty()
                && let Some(s) = self.session()
            {
                let samples = dropped.iter().any(|f| f.audio);
                let midi = dropped.iter().any(|f| !f.audio);
                for t in &s.project().tracks {
                    if suhina_session::takes_any_kind(s.project(), t.id) {
                        empty_tracks.push(t.id);
                    } else if drop::incompatible_files(t.content, samples, midi) {
                        refused_tracks.push(t.id);
                    }
                }
            }
            let probe = dragged.as_ref().and_then(|items| {
                let pointer = if system.is_some() { system_pointer } else { self.drag_pointer(ui.ctx()) };
                pointer.map(|pointer| DropProbe {
                    separate: items.iter().filter(|i| i.kind.is_file_clip()).count() > 1
                        && ui.input(|i| i.modifiers.command) != self.settings.drop_separate,
                    dropped,
                    empty_tracks,
                    refused_tracks,
                    ..DropProbe::new(pointer, items)
                })
            });
            // A carried clip probes the same way, for a slot or a lane only; a carried device for a
            // track, as a dropped one does.
            if let Some(start) = ui.ctx().data_mut(|d| {
                let id = Id::unique(drop::DEVICE_CARRY);
                let start = d.get_temp::<(TrackId, usize)>(id);
                d.remove::<(TrackId, usize)>(id);
                start
            }) {
                self.device_carry = Some(start);
            }
            let probe = match (&self.carry, self.device_carry, ui.ctx().pointer_latest_pos()) {
                (Some(_), _, Some(pointer)) => Some(DropProbe::for_clip(pointer)),
                (None, Some(_), Some(pointer)) => Some(DropProbe::for_device(pointer)),
                _ => probe,
            };
            self.view.can_paste = self.session().is_some_and(|s| s.copied_clip_is_audio().is_some());
            let tracks_copied = self.session().is_some_and(|s| s.copied_tracks() > 0);
            self.view.tracks_copied = tracks_copied;
            self.arrangement.tracks_copied = tracks_copied;
            self.view.drop = probe.clone();
            self.arrangement.drop = probe;
            // The slot a carried clip came from, so the Launcher view draws it, and the block it
            // belongs to, where they would land.
            self.view.carried = match self.carry.as_ref().map(|c| &c.from) {
                Some(CarryFrom::Slot { track, scene }) => Some((*track, *scene)),
                _ => None,
            };
            let meters =
                crate::kit::meter::Meters::read(self.session().and_then(|s| s.player()).map(|p| p.meter_monitor()));
            // Meters fall for a moment after the sound stops: drawn again at once while they
            // move, and looked at again soon after they last moved, as the engine renders in
            // blocks that can be longer than a frame. An engine that stopped rendering leaves
            // the window at rest.
            let now = ui.input(|i| i.time);
            if !meters.shows_same(&self.view.meters) {
                self.meters_moved_at = now;
                ui.ctx().request_repaint();
            } else if meters.moving() && now - self.meters_moved_at < METERS_SETTLE_SECONDS {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
            }
            self.view.meters = meters.clone();
            self.arrangement.meters = meters;
            // The Arrangement view's mixer, before the view: what is clicked in it is the view's
            // selection in this same frame.
            if let Some(rect) = self.mixer_rect
                && let Some(grid) = &grid
            {
                let geometry = (main, rect, layout.mixer_follows);
                over_view(ui, "panel-mixer", rect, main, |ui| self.mixer_area(ui, geometry, grid, &mut actions));
                self.frame_trace.mark("mixer panel");
            }
            let main_style = crate::kit::element::WORKSPACE_PANEL.id("panel-main").attribute("kind", "main").enter();
            // The panel's own box, as every element's: its background and border (none unless the
            // sheet gives them), then it clips what the view paints (`overflow`); the view goes in
            // its content box (#1336). Opened after the mixer is drawn: the clip takes in all that is
            // painted on the layer while the box is open, a panel beside the view too.
            let inner = main_style.paint(ui.painter(), inner).content;
            // The large sample map takes the main area, except while something is dragged, so
            // the drop can land on a track.
            let styled_ui = main_style.ui(ui);
            let mut styled_ui = styled_ui.clipped_to(inner);
            let ui = &mut *styled_ui;
            if self.sample_map.view.large && dragged.is_none() && inner.is_positive() {
                let (panel, browser, projects, settings) =
                    (&mut self.sample_map, &mut self.browser, &mut self.projects, &mut self.settings);
                if panel.show(ui, inner, browser, projects, settings, self.revision) {
                    self.settings_changed = true;
                }
                // A close button at its top right, and Escape, put the views back (#710).
                let close =
                    Rect::from_min_size(Pos2::new(inner.right() - 28.0, inner.top() + 4.0), Vec2::new(24.0, 20.0));
                let over =
                    ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("sample-map-close")));
                let response = widgets::button_area(ui, close, Id::unique("sample-map-close"), "Close sample map")
                    .on_hover_text("Close the sample map (Esc)");
                let button = crate::kit::element::BUTTON.response(&response).enter();
                let ink = widgets::hover_face(ui, &over, close, &button, &response, false, 0.0);
                drop(button);
                for (from, to) in
                    [(Vec2::new(-4.0, -4.0), Vec2::new(4.0, 4.0)), (Vec2::new(-4.0, 4.0), Vec2::new(4.0, -4.0))]
                {
                    over.line_segment([close.center() + from, close.center() + to], egui::Stroke::new(1.3, ink));
                }
                let escape = !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(Key::Escape));
                if response.clicked() || escape {
                    self.close_large_map();
                }
            } else {
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| match (&grid, self.shown) {
                    // The piano roll pulled to the top over the whole window: no view.
                    _ if inner.height() < 1.0 => {}
                    (Some(grid), View::Session) => {
                        self.view.keep_selection_on_launch = !self.settings.select_on_launch;
                        self.view.double_click_does_nothing = !self.settings.view.double_click_clip;
                        self.mixer_setup();
                        if let Some(&first) = self.view.selected_tracks.first()
                            && !self.view.selected.is_some_and(|t| self.view.selected_tracks.contains(&t))
                        {
                            self.view.selected = Some(first);
                        }
                        self.frame_trace.mark("view setup");
                        session_view::show(ui, grid, &progress, &mut self.view, &mut actions);
                        self.arrangement.selected_tracks.clone_from(&self.view.selected_tracks);
                        self.frame_trace.mark("launcher view");
                        self.frame_trace.note(|| format!("launcher view, {} tracks", grid.columns.len()));
                        self.strip_device_event(&mut actions);
                        self.arrangement.folds.set_groups(&self.view.folded);
                        self.session_view_done();
                    }
                    (Some(_), View::Arrangement) => {
                        // The installed plug-ins that edit clips: an audio clip's menu offers
                        // to open it in each (ADR 0033 › Amendment: several ARA plug-ins on a
                        // track). Kept until the catalog or project changes.
                        let ara_menu_key = self.session().map(|s| (s.ara_plugins_revision(), s.change_count()));
                        if self.arrangement.ara_menu_key != ara_menu_key {
                            self.arrangement.ara_plugins = self.session().map_or_else(Vec::new, Session::ara_plugins);
                            self.arrangement.ara_in_use.clear();
                            if let Some(session) = self.projects.active().and_then(|id| self.projects.get(id)) {
                                for track in &session.project().tracks {
                                    for device in session.project().clip_hosts(track.id) {
                                        if let Some(spec) = session.device_spec(track.id, device) {
                                            self.arrangement.ara_in_use.push((track.id, spec));
                                        }
                                    }
                                }
                            }
                            self.arrangement.ara_menu_key = ara_menu_key;
                        }
                        // What the plug-ins on tracks with open lanes listed, for the lanes'
                        // parameter chooser (#1205); read before the session is borrowed.
                        let plugin_lists = self.plugin_lists_for_lanes();
                        if let Some(session) = self.projects.active().and_then(|id| self.projects.get(id)) {
                            self.arrangement.stack_audio = self.settings.sample_stacking;
                            self.arrangement.stack_midi = self.settings.midi_stacking;
                            self.arrangement.double_click_does_nothing = !self.settings.view.double_click_clip;
                            self.arrangement.automation.click_anywhere = self.settings.view.automation_click_anywhere;
                            self.arrangement.automation.group_plugins = self.settings.view.automation_group_plugins;
                            self.arrangement.automation.top_lane = self.settings.view.automation_top_lane;
                            self.arrangement.knobs = self.settings.mixer_controls == MixerControls::Knob;
                            let monitor = session.player().map(|p| p.monitor());
                            // A folded group's row shows the track being worked on, so the folds
                            // are brought in line before the lanes are built from them.
                            self.arrangement.reconcile(session.project());
                            // Clips and their notes are rebuilt only after the project changed; the
                            // playhead is read every frame.
                            self.frame_trace.mark("view setup");
                            let mut rebuilt = false;
                            // A drag of a device's values changes no lane, clip or note: the
                            // timeline stays and takes the values alone.
                            let layout = self.revision.wrapping_sub(self.value_bumps);
                            let values = std::mem::take(&mut self.value_tracks);
                            let timeline = match self.timeline.take() {
                                Some((revision, folds, mut timeline))
                                    if revision == layout && folds == self.arrangement.folds =>
                                {
                                    timeline.follow(monitor);
                                    for track in values {
                                        timeline.automation.follow_values(session.project(), track);
                                    }
                                    timeline
                                }
                                before => {
                                    rebuilt = true;
                                    // Stacked clips keep the sub-rows the last build gave them.
                                    let rows = before.map(|(_, _, t)| t.stack_rows).unwrap_or_default();
                                    let mut timeline = Timeline::build_after(session.project(), monitor, &rows);
                                    for lane in &mut timeline.lanes {
                                        lane.armed = session.is_armed(lane.track);
                                    }
                                    // A file a command put in the pool (a consolidated range)
                                    // was never decoded by the opening or a drop: its waveform is
                                    // made here, once, or the clip showed none and looked muted.
                                    let made: Vec<(String, std::sync::Arc<crate::kit::waveform::Peaks>)> = timeline
                                        .lanes
                                        .iter()
                                        .flat_map(|l| &l.clips)
                                        .filter_map(|c| c.audio_view.as_ref())
                                        .filter(|v| !self.waveforms.contains_key(&v.file))
                                        .filter_map(|v| {
                                            let data = session.audio().files.get(&v.file)?;
                                            Some((
                                                v.file.clone(),
                                                std::sync::Arc::new(crate::kit::waveform::peaks(data)),
                                            ))
                                        })
                                        .collect();
                                    if !made.is_empty() {
                                        let mut waveforms = (*self.waveforms).clone();
                                        waveforms.extend(made);
                                        self.waveforms = std::sync::Arc::new(waveforms);
                                    }
                                    timeline.waveforms = self.waveforms.clone();
                                    timeline
                                }
                            };
                            let mut timeline = timeline;
                            timeline.dock(self.settings.view.fx_docked);
                            self.frame_trace.mark("timeline build");
                            timeline.automation.take_plugins(session.project(), plugin_lists);
                            self.frame_trace.mark("lane plug-ins");
                            // A parameter moved in a plug-in's own editor shows in its track's
                            // lanes, against the parameters just built (#1205).
                            for (track, key) in std::mem::take(&mut self.touched_lanes) {
                                self.arrangement.automation.focus(track, key, &timeline.automation);
                            }
                            timeline.follow_automation(session.project());
                            timeline.follow_drag(self.arrangement.automation.dragged.as_ref());
                            self.frame_trace.mark("lane values");
                            for lane in &mut timeline.lanes {
                                lane.frozen = session.freeze_state(lane.track);
                            }
                            let plugin_revision = session.ara_plugins_revision();
                            if rebuilt || timeline.ara_specs_revision != Some(plugin_revision) {
                                let clips: std::collections::HashMap<_, _> = session
                                    .project()
                                    .arrangement
                                    .lanes
                                    .iter()
                                    .flat_map(|lane| &lane.clips)
                                    .map(|clip| (clip.id, clip))
                                    .collect();
                                for lane in &mut timeline.lanes {
                                    let track = lane.track;
                                    for clip in &mut lane.clips {
                                        clip.ara_spec = clips.get(&clip.id).and_then(|c| {
                                            let at = crate::arrangement::timeline::ara_host_index(
                                                session.project(),
                                                track,
                                                c,
                                            )?;
                                            session.device_spec(track, at)
                                        });
                                    }
                                }
                                timeline.ara_specs_revision = Some(plugin_revision);
                            }
                            timeline.recording_spans = session.arrangement_recording_spans();
                            timeline.midi_ports = self.projects.midi_ports().to_vec();
                            timeline.midi_output_ports = self.projects.midi_output_ports().to_vec();
                            // What ARA plug-ins found in the audio clips, as it is now (#720).
                            timeline.ara_notes = timeline
                                .lanes
                                .iter()
                                .flat_map(|l| &l.clips)
                                .filter(|c| c.audio)
                                .filter_map(|c| Some((c.id, session.rack().clip_notes(c.id)?.clone())))
                                .collect();
                            timeline.ara_activity = timeline
                                .lanes
                                .iter()
                                .filter(|l| l.clips.iter().any(|c| c.audio))
                                .filter_map(|l| Some((l.track, session.rack().ara_activity(l.track)?)))
                                .collect();
                            self.frame_trace.mark("ara notes");
                            if !timeline.ara_activity.is_empty() {
                                // Its progress moves without input.
                                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                            }
                            // Takes recording into the arrangement grow on their lanes (#909).
                            timeline.live_takes = session.live_takes();
                            timeline.input_channels = session
                                .player()
                                .and_then(suhina_session::Player::output_info)
                                .map_or(0, |i| i.input_channels);
                            self.frame_trace.mark("timeline");
                            // The piano roll's time selection, lit on the clip it edits.
                            self.arrangement.editor_span = match self.shown_clip() {
                                Some(ClipRef::Arrangement(_, clip)) if self.detail_open => {
                                    self.piano_roll.time_span().map(|(from, to)| (clip, from, to))
                                }
                                _ => None,
                            };
                            arrangement_view::show(ui, &timeline, &mut self.arrangement, &mut actions);
                            self.frame_trace.mark("arrangement view");
                            self.frame_trace.note(|| {
                                let clips: usize = timeline.lanes.iter().map(|l| l.clips.len()).sum();
                                format!(
                                    "arrangement, {} lanes, {clips} clips, {} running, timeline {}",
                                    timeline.lanes.len(),
                                    if timeline.running { "playing" } else { "stopped" },
                                    if rebuilt { "rebuilt" } else { "kept" },
                                )
                            });
                            // Clips picked, however (a click, a rectangle, Ctrl+A, a
                            // paste): play starts from the first of them, as the setting says (#721).
                            // A click on a name bar counts even when the clip was picked already.
                            let clicked = std::mem::take(&mut self.arrangement.whole_clip_clicked);
                            let picked = self.arrangement.selected_clips();
                            // Not by itself for a clip an ARA plug-in edits, whose editor sets the
                            // position; a click on its name bar asks for its start all the same.
                            let keeps = |track: TrackId| clicked || session.ara_device(track).is_none();
                            // Nor for a clip picked by a click in its body: play starts where
                            // that click put it.
                            let body = !self.arrangement.picked_whole;
                            let changed = clicked || picked != self.clips_before.as_slice();
                            // A new pick: Play starts at it again until the marker moves elsewhere.
                            if changed {
                                self.pick_start = (None, false);
                            }
                            if changed && (!self.settings.view.play_from_clip || body) {
                                self.clips_before = picked.to_vec();
                            } else if changed {
                                let first = picked
                                    .iter()
                                    .filter(|(track, _)| keeps(*track))
                                    .filter_map(|(track, id)| {
                                        timeline
                                            .lanes
                                            .iter()
                                            .find(|l| l.track == *track)?
                                            .clips
                                            .iter()
                                            .find(|c| c.id == *id)
                                            .map(|c| c.start)
                                    })
                                    .fold(f64::INFINITY, f64::min);
                                self.pick_start.0 = first.is_finite().then_some(first);
                                if first.is_finite() && (first - timeline.start_beat).abs() > 1e-9 {
                                    // While playing, playback goes on and the next start begins there.
                                    let id =
                                        if timeline.running { "transport.setStart" } else { "transport.setPosition" };
                                    actions.push(Action::new(id, json!({ "beats": first })));
                                }
                                self.clips_before = picked.to_vec();
                            }
                            self.devices_asked();
                            self.timeline = Some((layout, self.arrangement.folds.clone(), timeline));
                            // The headers can be moved from the view itself; that is the setting too.
                            // Moved there by hand: the user's side from now on, not the theme's.
                            if self.arrangement.headers_left != headers_left(self.settings.track_headers) {
                                let side = if self.arrangement.headers_left { Side::Left } else { Side::Right };
                                self.settings.track_headers = Some(side);
                                self.settings_changed = true;
                            }
                            if self.arrangement.returns_hidden != self.settings.view.returns_hidden {
                                self.settings.view.returns_hidden = self.arrangement.returns_hidden;
                                self.settings_changed = true;
                            }
                            if self.arrangement.buses_hidden != self.settings.view.buses_hidden {
                                self.settings.view.buses_hidden = self.arrangement.buses_hidden;
                                self.settings_changed = true;
                            }
                            let zoom = (self.arrangement.waveform_zoom * 100.0).round() as u32;
                            if zoom != self.settings.view.waveform_zoom {
                                self.settings.view.waveform_zoom = zoom;
                                self.settings_changed = true;
                            }
                        }
                    }
                    (None, _) => self.start_panel(ui),
                });
            }
            // A device's expanded panel, over the views (and the large sample map); not while a
            // dialog is open, which it would cover.
            let escape_blocked = self.escape_modal_open(ui.ctx());
            if let Some((track, device)) = self.expanded_panel.take()
                && !self.settings_open
                && !self.dialog_holds_actions()
            {
                // It floats over the whole workspace: the browser and the detail area too.
                let workspace = [Region::Browser, Region::Detail]
                    .into_iter()
                    .filter_map(|r| layout.rect(r))
                    .fold(main, |all, r| all.union(r));
                // A press on it picks its device as a press on its panel in the chain does: the
                // edit keys and the mute key then act on the device, not on the clip shown.
                if detail_view::show_expanded(ui, inner, workspace, track, &device, &mut actions, escape_blocked) {
                    let picks = self.device_picks();
                    let modifiers = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                    self.press_device(track, device.at.clone(), &picks, modifiers);
                }
            }
            // A plug-in device's Configure dialog, over the views as its expanded panel would be.
            if let Some((track, device)) = self.plugin_configure.as_ref()
                && !self.settings_open
                && !self.dialog_holds_actions()
            {
                plugin_configure_dialog::show(ui, inner, *track, device, &mut actions);
            }
            // Collect after the expanded canvas too: its waveform is a first-class drop target.
            self.sample_drops = ui
                .ctx()
                .data(|d| {
                    d.get_temp::<Vec<crate::detail::device_canvas::SampleTarget>>(
                        crate::detail::device_canvas::sample_targets_id(),
                    )
                })
                .unwrap_or_default();
            self.pad_drops = ui
                .ctx()
                .data(|d| {
                    d.get_temp::<Vec<crate::detail::device_canvas::PadTarget>>(
                        crate::detail::device_canvas::pad_targets_id(),
                    )
                })
                .unwrap_or_default();
            drop_overlay(ui, view_area);
        }
        self.browser_drag(ui, over_editor, manual);
        self.tag_drag(ui);
        self.device_drag(ui);
        if let Some((items, dropped)) = system {
            self.system_drag(ui, items, dropped, over_editor, system_pointer);
        }
        self.frame_trace.mark("views");
        self.sync_pad_controller(ui.ctx(), true);
        self.carry_clip(ui);
        if self.pending_drop.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
        }
        self.frame_trace.mark("drags");

        crate::kit::liquid::finish_surfaces(ui.ctx());
        // Actions collected above wait for a dialog that asks something, as the keys and the menu
        // bar's queue do: they are dropped while one is open, and once an action opens one.
        let actions_held = self.dialog_holds_actions();
        self.plugin_dialog(ui, window);
        self.project_dialogs(ui, window);
        self.follow_audio_page(ui.ctx());
        if self.settings_open {
            // Embedded plug-in editors are windows of their own and would cover the dialog.
            if !self.page.window {
                self.place_editors(&[]);
                crate::kit::liquid::prepare(ui.ctx());
            }
            self.settings_dialog(ui, window);
        } else {
            self.page.audio_pending = None;
        }
        self.update_title(ui.ctx());
        self.frame_trace.mark("dialogs");
        // An EQ band heard alone whose panel was not drawn this frame is let go.
        crate::detail::eq_curve::finish_listening(ui.ctx(), &mut actions);
        let actions: Vec<Action> = actions.into_iter().map(|action| self.remove_every_pick(action)).collect();
        // Those that look for transients take the ones found in the background, or wait for them.
        // While a dialog holds the actions, those that waited stay waiting rather than being
        // dropped with the actions made behind the dialog: they go once it closes.
        let actions =
            if actions_held || self.dialog_holds_actions() { actions } else { self.with_transients(ui.ctx(), actions) };
        let ran = actions.len();
        for action in &actions {
            if actions_held || self.dialog_holds_actions() {
                break;
            }
            // Closing a project with unsaved changes asks first (Save, Don't save, Cancel).
            let closing = (action.id == "project.close")
                .then(|| action.params["project"].as_u64().and_then(|n| u32::try_from(n).ok()).map(ProjectId))
                .flatten();
            // Its plug-ins are read for edits first, a frame at a time; the close runs again
            // once they are ([`App::poll_leave_check`]).
            if let Some(project) = closing
                && checked != Some(project)
            {
                let asked = |c: &LeaveCheck| c.project == project && matches!(c.then, LeaveThen::Close(_));
                if !self.leave_checks.iter().any(asked) {
                    self.leave_checks.push_back(LeaveCheck { project, then: LeaveThen::Close(action.clone()) });
                }
                continue;
            }
            if closing.is_some() && closing == checked {
                // A second close of it in the same frame (a click on its tab released as its read
                // ended) has nothing left to close: it would only report the project as gone.
                if checked_ran {
                    continue;
                }
                checked_ran = true;
            }
            if self.window_action(action) {
                continue;
            }
            if let Some(project) = closing
                && self.unsaved(project)
            {
                self.unsaved_prompt = Some(Leaving { project, then: AfterLeaving::Close });
                continue;
            }
            // Clips a plug-in edits, going to another track: Keep edits or Copy as new first.
            if let Some(plugin) = self.ara_clips_leaving(action) {
                self.ara_prompt = Some((action.clone(), plugin));
                continue;
            }
            // What the chain was, before a removal about to run: its undo or redo later says
            // whether the chain is back and where the selection pointed.
            let before_removal = (action.id == "device.remove")
                .then(|| action.params["track"].as_u64().and_then(|t| u32::try_from(t).ok()).map(TrackId))
                .flatten()
                .and_then(|track| self.device_count(track).map(|count| (track, count)));
            self.run(action);
            self.pick_after_removal(action);
            // A removed device takes its selection with it, whichever way it was removed — and
            // the devices after it move up an index, so a selection below the removal follows.
            if action.id == "device.remove"
                && let Some((track, count)) = before_removal
                && let Some(index) = action.params["device"].as_u64().and_then(|i| usize::try_from(i).ok())
                && !matches!(self.status, Status::Error(_))
                && let Some(selected) =
                    self.selected_device.as_ref().filter(|(t, _)| *t == track).and_then(|(_, at)| at.index())
            {
                let followed = Some((track, selected));
                if selected == index {
                    // The pick goes beside: to the device after it, or the one before it when it
                    // was the last.
                    let hosts: Vec<bool> = (0..count)
                        .map(|i| {
                            self.session()
                                .and_then(|s| s.project().channel_of_track(track))
                                .and_then(|c| c.devices.get(if i < index { i } else { i.saturating_sub(1) }))
                                .is_some_and(|d| d.clip_host && i != index)
                        })
                        .collect();
                    let beside = plugin_host::beside_removed(&hosts, &[index]).map(detail_view::DeviceAt::at);
                    self.device_picks = beside.iter().map(|at| (track, at.clone())).collect();
                    self.selected_device = beside.map(|at| (track, at));
                } else if selected > index {
                    self.selected_device = Some((track, detail_view::DeviceAt::at(selected - 1)));
                }
                // Its undo or redo then puts the chain back or takes it again: the selection
                // follows once, from where it pointed before the removal.
                if let Some((_, selected)) = followed {
                    self.pending_device_remove = Some((track, index, count, selected));
                }
            }
            // An undo or redo of that removal: undone, the chain is back and the selection is
            // where it was; redone, it moves as the removal did. The record stands either
            // way, until the next pick or removal says where the user is now.
            if matches!(action.id, "edit.undo" | "edit.redo")
                && let Some((track, index, count, selected)) = self.pending_device_remove
                && let Some(now) = self.device_count(track)
            {
                if now == count {
                    // Undo brings the chain back, not the selection: a removed device stays
                    // unselected. A device after it keeps the id the session still holds.
                    if selected == index {
                        self.selected_device = None;
                        self.device_picks.clear();
                    } else {
                        self.selected_device = Some((track, detail_view::DeviceAt::at(selected)));
                    }
                } else if now.checked_add(1) == Some(count) {
                    self.selected_device = (selected != index).then(|| {
                        (track, detail_view::DeviceAt::at(if selected > index { selected - 1 } else { selected }))
                    });
                }
            }
        }
        // Publish only a successful copy/cut, including a retry from the confirmation dialog.
        // This marker lets the platform deliver Ctrl+V as text to the app's keymap.
        if let Some(line) = self.clipboard_write.take() {
            ui.ctx().copy_text(line);
        }
        if !checked_ran && let Some(close) = checked_close {
            self.checked_close = Some(close);
        }
        // A selection this frame's commands or clicks made arms its track.
        self.follow_selection_with_arm();
        // A click that selected a track or picked a device sets the same selection the CLI, MCP
        // and surface programs read (docs/spec/selection.md › The window follows).
        self.publish_session_selection(selection_before);
        // The detail area's state reaches controllers from every frame, also when the large
        // sample map or a too-short view skips the views that ask about devices.
        self.publish_view_state();
        self.end_gesture_on_release(ui.ctx());
        self.frame_trace.mark("commands");
        self.frame_trace.note(|| format!("{ran} commands"));
        self.guard_quit(ui.ctx());
        // Reading the plug-ins' states before asking whether to save, when the window is closed.
        self.frame_trace.mark("quit check");
        // The views drew before the actions and drops of this frame ran: when the project changed,
        // or a command ran that may have changed what shows without changing the project's revision
        // (a button on a device's panel), ask for a frame at once, so what the user just did is on
        // screen without waiting for another click or pointer move.
        if self.revision != revision || !actions.is_empty() {
            ui.ctx().request_repaint();
        }
        // A transport command changes no revision, and the audio thread takes it at its next block:
        // frames keep coming until then, so the play start marker it moved shows without waiting
        // for the pointer to move.
        let plays = self.session().and_then(Session::player).and_then(suhina_session::Player::output_info).is_some();
        if plays && actions.iter().any(|action| action.id.starts_with("transport.")) {
            self.actions_settle = Some(std::time::Instant::now() + ACTION_SETTLE);
        }
        if self.actions_settle.is_some_and(|until| std::time::Instant::now() < until) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        } else {
            self.actions_settle = None;
        }
        if grid.is_some_and(|g| {
            g.running || g.columns.iter().any(|c| c.stop_queued || c.slots.iter().any(|s| s.state == SlotState::Queued))
        }) {
            ui.ctx().request_repaint();
        }
        if std::mem::take(&mut self.detail_redraw) {
            ui.ctx().request_repaint();
        }
        self.frame_trace.finish();
    }

    /// What the Launcher view asked for this frame that the window keeps: the mixer's height,
    /// saved in Settings, and the detail area opened from a strip's device list.
    /// Runs `action` when it is the window's own, not a session command (no undo step), and says
    /// whether it was: the views put these among their actions, and the session does not know
    /// them ("unknown command").
    fn window_action(&mut self, action: &Action) -> bool {
        let number = |key: &str| action.params[key].as_u64().and_then(|n| u32::try_from(n).ok());
        match action.id {
            // A picked clip's row in the clip column: it gets the piano roll's focus (#1054).
            "view.focusClip" => {
                if let (Some(track), Some(clip)) = (number("track"), number("clip")) {
                    self.arrangement.focus_clip((TrackId(track), ClipId(clip)));
                    self.piano_roll.selected.clear();
                }
            }
            // The ARA editor's Float and Dock.
            "view.araFloat" => {
                let device = action.params["device"].as_u64().and_then(|d| usize::try_from(d).ok());
                let float = action.params["float"].as_bool().unwrap_or(false);
                if let (Some(track), Some(device), Ok(session)) =
                    (number("track").map(TrackId), device, self.projects.session_mut(None))
                    && let Err(e) = session.set_ara_floating(track, device, float)
                {
                    self.status = Status::Error(e.message().to_owned());
                }
            }
            // The ARA editor's ×: hides the editor as the piano roll's × does (View › Hide
            // editor); the plug-in keeps the clip and its edits.
            "view.editor" => self.hide_editor(),
            // The + after a chain's last device opens quick add for that track, listing only
            // what adds a device (instruments, effects and presets).
            "view.quickAdd" => {
                let track = number("track").map(TrackId);
                let devices_only = action.params["devices"].as_bool().unwrap_or(false);
                self.open_quick_add_for(track, devices_only);
            }
            // A clip's menu opens it in its plug-in that edits clips, or in the one picked from
            // its ARA submenu (`plugin`).
            "view.araSize" => {
                self.detail_height = if action.params["large"] == true { 820.0 } else { 400.0 };
                self.detail_max = false;
            }
            "view.araStage" | "view.araRender" | "view.araListen" => {
                if let (Some(track), Some(clip), Some(device)) =
                    (number("track").map(TrackId), number("clip").map(ClipId), number("device").map(|v| v as usize))
                {
                    if action.id == "view.araListen" {
                        let target = (track, clip, device);
                        if let Ok(session) = self.projects.session_mut(None) {
                            let listen = session.ara_preview() != Some(target);
                            match session.listen_ara(listen.then_some(target)) {
                                Ok(()) => self.status = Status::Hint(if listen {
                                    "Listening to this stage live. Later stages are bypassed until you end preview or render."
                                } else { "Playing the full chain" }.into()),
                                Err(e) => self.status = Status::Error(e.message().to_owned()),
                            }
                        }
                    } else if action.id == "view.araRender" {
                        self.start_ara_render(track, clip, Some(device), "");
                    } else {
                        self.focus_ara_stage(track, clip, device);
                    }
                }
            }
            "view.araEditor" => {
                self.ara_stage = None;
                if let (Some(track), Some(clip)) = (number("track"), number("clip")) {
                    self.arrangement.select_clip(TrackId(track), ClipId(clip));
                }
                match action.params.get("plugin").and_then(Value::as_str) {
                    Some(spec) if action.params.get("render") == Some(&Value::Bool(true)) => {
                        if let (Some(track), Some(clip)) = (number("track"), number("clip")) {
                            let (t, c) = (TrackId(track), ClipId(clip));
                            if self
                                .session()
                                .and_then(|s| s.project().clip(c))
                                .is_some_and(|clip| clip.ara.is_none() && !clip.audio.ara_stages.is_empty())
                            {
                                self.add_ara_plugin(Some(spec));
                            } else {
                                self.start_ara_render(t, c, None, spec);
                            }
                        }
                    }
                    Some(spec) => self.open_ara_in(spec),
                    None => self.open_ara_editor(),
                }
            }
            _ => return false,
        }
        true
    }

    /// Keeps the metronome's level in the settings once it has been set, by its button or a command,
    /// so it is the same in every project and the next time Suhina starts. Not while a button is
    /// held: a drag sets it every frame.
    fn keep_metronome_level(&mut self, ctx: &egui::Context) {
        let Some(db) = self.session().map(|s| s.metronome().db) else { return };
        let level = crate::settings::view_settings::tenths(db);
        if level == self.settings.view.metronome_level || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        self.settings.view.metronome_level = level;
        self.settings_changed = true;
        self.projects.set_metronome_level(f64::from(level) / 10.0);
    }

    /// Keeps in the settings what the mixers' strips, the Launcher's or the Arrangement's, were
    /// set to this frame, and does what they asked of the detail area.
    fn session_view_done(&mut self) {
        let height = self.view.mixer_height.round() as u32;
        if height != self.settings.view.mixer_height {
            self.settings.view.mixer_height = height;
            self.settings_changed = true;
        }
        let fader = self.view.strip_fader.round() as u32;
        if fader != self.settings.view.strip_fader {
            self.settings.view.strip_fader = fader;
            self.settings_changed = true;
        }
        let restore = self.view.io_restore.map_or(0, |height| height.round() as u32);
        if self.view.show_io != self.settings.view.mixer_io || restore != self.settings.view.mixer_io_restore {
            self.settings.view.mixer_io = self.view.show_io;
            self.settings.view.mixer_io_restore = restore;
            self.settings_changed = true;
        }
        let height = self.view.panel.height.round() as u32;
        let restore = self.view.panel.io_restore.map_or(0, |height| height.round() as u32);
        let kept = &mut self.settings.view;
        if (height, restore) != (kept.arrangement_mixer_height, kept.arrangement_mixer_io_restore) {
            (kept.arrangement_mixer_height, kept.arrangement_mixer_io_restore) = (height, restore);
            self.settings_changed = true;
        }
        if std::mem::take(&mut self.view.open_detail) {
            self.show_editor();
        }
        self.devices_asked();
    }

    /// Where the plug-in device `device` of `track` stands, in the active project.
    fn session_mut_report(&mut self, track: TrackId, device: usize) -> Option<suhina_session::PluginReport> {
        self.projects.session_mut(None).ok()?.plugin_report(track, device)
    }

    /// The parameters each hosted plug-in on a track with open lanes (Main's too) listed last,
    /// and its texts for the lanes' values, for the lanes' parameter chooser (#1205). A list a
    /// couple of seconds old is asked for again in the background, as the device's panel asks.
    fn plugin_lists_for_lanes(&mut self) -> crate::arrangement::automation_lanes::PluginLists {
        let mut lists = crate::arrangement::automation_lanes::PluginLists::default();
        let lanes = &self.arrangement.automation;
        // The texts the lanes wanted last frame and did not know are asked for now.
        let asked = self.timeline.as_ref().map(|(_, _, t)| t.automation.asked_texts()).unwrap_or_default();
        // A plug-in lane whose point is dragged: the plug-in and its editor follow the line where
        // the transport stands, before the point is let go of (#1205). A range being painted
        // sends nothing.
        let dragged = lanes.dragged.clone().filter(|d| d.at.is_none());
        // A parameter that takes steps holds each value until the next point, as the engine plays it.
        let stepped_of = |track: TrackId, key: &crate::arrangement::automation_lanes::LaneKey| {
            self.timeline
                .as_ref()
                .and_then(|(_, _, t)| t.automation.param(track, key))
                .is_some_and(|p| p.scale.stepped())
        };
        let stepped = dragged.as_ref().is_some_and(|d| stepped_of(d.track, &d.key));
        let stepped_now = self.lane_preview.is_some_and(|(track, device, id, _)| {
            stepped_of(
                track,
                &crate::arrangement::automation_lanes::LaneKey { device: Some(device), param: id.to_string() },
            )
        });
        let Ok(session) = self.projects.session_mut(None) else { return lists };
        let preview = dragged.and_then(|d| {
            let device = d.key.device?;
            let id = suhina_engine::param_id(&d.key.param)?;
            let beat = session.player().map_or(0.0, |p| p.monitor().beat());
            let value = suhina_engine::model::automation::value_at(
                &d.points,
                beat,
                stepped,
                &suhina_engine::model::automation::Plain,
            )?;
            Some((d.track, device, id, value))
        });
        match preview {
            Some((track, device, id, value)) if self.lane_preview != Some((track, device, id, value.to_bits())) => {
                let _sent = session.preview_plugin_param(track, device, id, value);
                self.lane_preview = Some((track, device, id, value.to_bits()));
            }
            Some(_) => {}
            None => {
                // The drag is over, let go of or given up: the plug-in goes back to what the
                // project plays there now, the lane's value where the transport stands (its new
                // line, when the drag changed it) or the value set, so a drag that changed
                // nothing does not leave the plug-in at the value it previewed.
                if let Some((track, device, id, _)) = self.lane_preview.take() {
                    let beat = session.player().map_or(0.0, |p| p.monitor().beat());
                    if let Some(value) = session.plugin_param_now(track, device, id, beat, stepped_now) {
                        let _sent = session.preview_plugin_param(track, device, id, value);
                    }
                }
            }
        }
        for (track, index, id, values) in asked {
            session.ask_plugin_texts_at(track, &[index], id, &values);
        }
        // A parameter moved in a plug-in's own editor shows in its track's open lanes (#1205),
        // and their faint lines follow the value it has now at once.
        let touched = session.take_touched_params();
        for &(track, index, id) in &touched {
            let value = session
                .project()
                .channel_of_track(track)
                .and_then(|c| c.devices.get(index))
                .and_then(|d| d.params.iter().find(|p| suhina_engine::param_id(&p.id) == Some(id)))
                .map(|p| p.value);
            if let Some(value) = value {
                lists.moved.push((track, index, id, value));
            }
        }
        let open: Vec<TrackId> = session
            .project()
            .tracks
            .iter()
            .map(|t| t.id)
            .chain([TrackId::MAIN])
            .filter(|t| lanes.is_open(*t))
            .collect();
        for (track, index, list, texts) in session.lane_plugin_lists(&open) {
            if let Some(list) = list {
                lists.lists.insert((track, index), list);
            }
            if let Some(texts) = texts {
                lists.texts.insert((track, index), texts);
            }
        }
        // Focused once the timeline is built: the edit changed the project, so the timeline
        // this frame is a new one, not the one cached (that is gone).
        for (track, index, id) in touched {
            let key = crate::arrangement::automation_lanes::LaneKey { device: Some(index), param: id.to_string() };
            if !self.touched_lanes.contains(&(track, key.clone())) {
                self.touched_lanes.push((track, key));
            }
        }
        lists
    }
}

/// The label beside the pointer while something is dragged: outlined in the accent color when
/// it can land where the pointer is.
fn drag_label(ctx: &egui::Context, pointer: Pos2, text: &str, lands: bool) {
    drops::pill(ctx, pointer, text, lands);
}

/// Where an arrangement clip's name is drawn, by (track, index): the inline rename's place.
pub(crate) const NAME_RECT_CLIP: &str = "clip-name-rect";
/// Where a clip slot's name is drawn, by (track, scene from 1).
pub(crate) const NAME_RECT_SLOT: &str = "slot-name-rect";
/// Where a track's name is drawn in its header, by track id, in the view shown (#696).
pub(crate) const NAME_RECT_TRACK: &str = "track-name-rect";
/// Where a device's name is drawn in its panel's header, by its track's id and its place
/// ([`device_name_key`]).
const NAME_RECT_DEVICE: &str = "device-name-rect";

/// The key a device's name spot is kept under: its track's id and its place as `device.rename`
/// takes it ([`crate::detail::detail_view::DeviceAt::value`]), as text.
pub(crate) fn device_name_key(track: u64, device: &serde_json::Value) -> egui::Id {
    egui::Id::unique((NAME_RECT_DEVICE, track, device.to_string()))
}

/// Where the window keeps the name spot key of the name being typed on, if any.
const RENAMED: &str = "renamed-name";

/// The key the name spot of a rename in place's `target` is kept under: a device by its track
/// and place, a track by its id, an arrangement clip by its id, a slot's clip by its track and
/// scene.
fn rename_key(target: &serde_json::Value) -> egui::Id {
    let number = |name: &str| target.get(name).and_then(serde_json::Value::as_u64);
    match (number("rename_device"), number("rename_track"), number("clip")) {
        (Some(track), _, _) => device_name_key(track, target.get("device").unwrap_or(&serde_json::Value::Null)),
        (None, Some(track), _) => egui::Id::unique((NAME_RECT_TRACK, track)),
        (None, None, Some(clip)) => egui::Id::unique((NAME_RECT_CLIP, clip)),
        (None, None, None) => {
            egui::Id::unique((NAME_RECT_SLOT, number("track").unwrap_or(0), number("scene").unwrap_or(0)))
        }
    }
}

/// Notes, before anything is drawn this frame, which name is being typed on (`target`, the
/// rename in place's), so its view leaves that name out ([`renaming`]).
fn note_renamed(ctx: &egui::Context, target: Option<&serde_json::Value>) {
    let key = target.map(rename_key);
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(RENAMED), key));
}

/// Whether the name kept under `key` (its name spot's key) is being typed on in place: its view
/// then leaves it out, so the field, with nothing behind it, reads as the name itself.
pub(crate) fn renaming(ctx: &egui::Context, key: egui::Id) -> bool {
    ctx.data(|d| d.get_temp::<Option<egui::Id>>(egui::Id::unique(RENAMED))).flatten() == Some(key)
}

/// Whether the name of the device at `at` on `track` is being typed on in place ([`renaming`]).
pub(crate) fn renaming_device(ctx: &egui::Context, track: TrackId, at: &detail_view::DeviceAt) -> bool {
    renaming(ctx, device_name_key(u64::from(track.0), &at.value()))
}

/// Notes where a view drew a name this pass (`spot`, under `key`), for a rename in place:
/// `on_name` when the field lies on the name as drawn, so it is typed on there with nothing
/// behind it and the view leaves the name out while it is ([`renaming`]).
pub(crate) fn note_name_spot(ctx: &egui::Context, key: egui::Id, spot: NameSpot, on_name: bool) {
    ctx.data_mut(|d| {
        d.insert_temp(key, spot);
        d.insert_temp(key.with(ON_NAME), on_name);
    });
}

/// Room a device's name field keeps after the name, to type on (points).
const DEVICE_NAME_ROOM: f32 = 24.0;
/// The narrowest a device's name field is, for a short name (points).
const DEVICE_NAME_LEAST: f32 = 80.0;
/// How far a device's name field stays inside its header above and below (points): the picked
/// panel's outline runs along the header's top, and the field never covers it.
const DEVICE_NAME_INSET: f32 = 2.0;

/// Notes where a device's name was drawn this pass, in its panel's header (the chain's panel,
/// its folded strip, a group's panel or the expanded panel), for a rename in place (Ctrl+R). The
/// field covers the name and a little room after it, never the rest of the header (the maker's
/// name, its controls) nor the picked panel's outline above it: `room` is where the name may go,
/// and the field is `name` wide in it, at least [`DEVICE_NAME_LEAST`].
pub(crate) fn note_device_name(
    painter: &egui::Painter,
    track: TrackId,
    at: &detail_view::DeviceAt,
    name: &str,
    spot: (Rect, egui::Color32, egui::Color32, f32),
    on_name: bool,
) {
    let (room, fill, text, size) = spot;
    let width = painter.layout_no_wrap(name.to_string(), theme::ui_font(size), text).size().x;
    let width = (width + DEVICE_NAME_ROOM).max(DEVICE_NAME_LEAST).min(room.width());
    let rect =
        Rect::from_min_size(room.min, egui::vec2(width, room.height())).shrink2(egui::vec2(0.0, DEVICE_NAME_INSET));
    let ctx = painter.ctx();
    let pass = ctx.cumulative_pass_nr();
    let key = device_name_key(u64::from(track.0), &at.value());
    note_name_spot(ctx, key, NameSpot { rect, pass, fill, text, size }, on_name);
}

/// Where a name spot says whether its field lies on the name its view draws ([`note_name_spot`]):
/// typed on there with nothing behind it, the view leaving its own name out; a field that opens
/// elsewhere (a folded strip's, across over what is beside it; a clip slot's, over the slot) keeps
/// a back in the name's color.
const ON_NAME: &str = "on-name";

/// Where a view drew a name last frame, for a rename in place: its place, the pass it was drawn
/// in, the colors behind and of the text and the text's size, so the field reads as the name
/// itself (#916).
#[derive(Debug, Clone, Copy)]
pub struct NameSpot {
    pub rect: Rect,
    pub pass: u64,
    pub fill: egui::Color32,
    pub text: egui::Color32,
    pub size: f32,
}

/// The line a copy in Suhina puts on the system clipboard: the window gets Ctrl+V only as a paste
/// of the clipboard's text, so after a copy of notes, clips, automation, devices or tracks there
/// is text for it to send. `None` for any other command.
pub(crate) fn clipboard_line(command: &str) -> Option<String> {
    let what = match command {
        "note.copy" | "note.cut" => "notes",
        "clip.copy" | "clip.cut" => "a clip",
        "automation.copy" => "automation",
        "device.copy" => "devices",
        "track.copy" | "track.cut" => "tracks",
        "range.copy" | "range.cut" => "a range",
        _ => return None,
    };
    Some(format!("Suhina: {what} copied"))
}

/// A bar along the top or the bottom of the window (`application-bar`, `menu-bar`,
/// `project-tabs`, `toolbar`, `status-bar`) in the panel `ui` gives it: its background (with the
/// window's `corners` where it meets them), gradients and inset shadows, then its border, in
/// CSS's order. Returns the content box what the bar holds goes in (#1336). The line between a bar
/// and the view is the bar's border: the user-agent sheet gives each a 1 px one in `--border`, and
/// without a sheet that line is drawn the same.
fn bar_box(ui: &Ui, bar: &crate::kit::element::Entered, corners: egui::CornerRadius) -> Rect {
    let rect = ui.max_rect();
    let painter = ui.painter();
    painter.rect_filled(rect, corners, crate::kit::style_class::surface_or(crate::kit::element::app_fill("panel")));
    bar.paint_background(painter, rect, 0.0);
    if bar.style().is_some() {
        return bar.paint_border(painter, rect);
    }
    native_line(painter, bar, rect)
}

/// Without a sheet, a bar's native line along `rect` (`native_bar_line`), and what is inside it.
fn native_line(painter: &egui::Painter, bar: &crate::kit::element::Entered, rect: Rect) -> Rect {
    let [top, _, bottom, _] = native_bar_line(bar);
    let line = |y: f32| Rect::from_x_y_ranges(rect.x_range(), egui::Rangef::new(y, y + 1.0));
    if top > 0.0 {
        painter.rect_filled(line(rect.top()), 0.0, crate::kit::element::row_line());
    }
    if bottom > 0.0 {
        painter.rect_filled(line(rect.bottom() - 1.0), 0.0, crate::kit::element::row_line());
    }
    Rect::from_min_max(rect.min + Vec2::new(0.0, top), rect.max - Vec2::new(0.0, bottom))
}

/// How tall a bar is whose native height, its line included, is `height`: what it holds, and its
/// border and padding around that. The bar is as wide as `ui`'s room for it, which a padding in
/// percent is taken of, as the toolbar's layout and its content box take it (#1336).
fn bar_height(ui: &Ui, bar: &crate::kit::element::Entered, height: f32) -> f32 {
    let [line_top, _, line_bottom, _] = native_bar_line(bar);
    let width = ui.available_rect_before_wrap().width();
    let [top, _, bottom, _] =
        if bar.style().is_some() { bar.insets_in(width) } else { [line_top, 0.0, line_bottom, 0.0] };
    height - line_top - line_bottom + top + bottom
}

/// The line a bar has without a sheet, as the user-agent sheet gives it: under a bar over the
/// views, over the status bar. Top, right, bottom, left.
fn native_bar_line(bar: &crate::kit::element::Entered) -> [f32; 4] {
    if bar.name() == crate::kit::element::STATUS_BAR { [1.0, 0.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0, 0.0] }
}

/// Draws a workspace panel with `draw`; when the theme's grid lays `panel` over the `main` view
/// (both in the same cells), on a layer above the view, so it shows and takes the pointer there.
/// Draws `draw` in a region of the window's grid at `rect`: what it lays out past the region's
/// edge is neither painted nor takes the pointer (#1370). `UiBuilder::max_rect` alone keeps the
/// window's clip, under which a widget past the edge would still take clicks.
fn in_region<R>(ui: &mut Ui, rect: Rect, draw: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(rect));
        draw(ui)
    })
    .inner
}

fn over_view<R>(ui: &mut Ui, name: &str, panel: Rect, main: Rect, draw: impl FnOnce(&mut Ui) -> R) -> R {
    if panel.intersect(main).is_positive() {
        let layer = egui::LayerId::new(egui::Order::Middle, Id::unique(("workspace-overlay", name)));
        // Painted on without an area: said, so that the captures behind a menu hold it.
        crate::kit::floating::window_layer(ui.ctx(), layer);
        ui.scope_builder(egui::UiBuilder::new().layer_id(layer), draw).inner
    } else {
        draw(ui)
    }
}

/// Whether the track headers are on the left: on the user's side, or else on the theme's, or else
/// on the left (#1046).
fn headers_left(side: Option<Side>) -> bool {
    match side {
        Some(side) => side == Side::Left,
        None => crate::kit::style_class::theme_track_headers_left().unwrap_or(true),
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

/// What a copy or cut put on the clipboards last, for Ctrl+V.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CopiedLast {
    /// Notes: pasted into the clip the piano roll shows.
    Notes,
    /// Devices: pasted into the selected track's chain.
    Devices,
    /// Anything else: Ctrl+V goes where the last click put the keys.
    Other,
}

#[cfg(test)]
mod instrument_analysis_tests;
#[cfg(test)]
#[path = "app/instrument_editor_tests.rs"]
mod instrument_editor_tests;

#[cfg(test)]
#[path = "app/selection_tests.rs"]
mod selection_tests;
