// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the window does for the person's own presets (docs/spec/presets.md): which preset each
//! shown device holds, worked out when something changed rather than every frame; saving one from
//! a device's header; the preset view in a window of its own; trying a preset on the selected
//! track; undoing changes to the presets in their turn among the project's; export and import.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_engine::model::{Project, TrackId};
use suhina_session::{Category, HeldPreset, PresetSource, ProjectId, Session};

use super::browser_panel::{MapWindow, ToolWindow};
use super::{App, Projects, drops};
use crate::browser::preset_view::{self, ExportSource, PresetAsk, PresetTools};
use crate::browser::{BrowserState, browser_view};
use crate::detail::detail_view::{AskName, DeviceAt};
use crate::interaction::drop::{BrowserItem, ItemKind};
use crate::interaction::pick::{PickField, PickRequest};
use crate::interaction::status::Status;
use crate::kit::widgets::Action;

/// The window's size when nothing says where it was, in points.
const WINDOW_SIZE: [f32; 2] = [420.0, 560.0];
/// The changes whose order Undo follows.
const MAX_TURNS: usize = 1000;

/// Whose history a change is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Presets,
    Project,
}

/// The order changes were made in, across the presets' history and the active project's.
#[derive(Default)]
struct Turns {
    /// The project looked at, and how many steps it and the presets had made then.
    seen: Option<(Option<ProjectId>, u64, u64)>,
    done: Vec<Turn>,
    undone: Vec<Turn>,
}

impl Turns {
    fn follow(&mut self, projects: &Projects) {
        let active = projects.active();
        let made = active.and_then(|id| projects.get(id)).map_or(0, |session| session.undo_steps().1);
        let presets = projects.preset_changes_made();
        let last = self.seen.replace((active, made, presets));
        let Some((project, steps, changes)) = last else { return };
        if project != active {
            // Another project's edits are not this one's to take back.
            self.done.retain(|turn| *turn == Turn::Presets);
            self.undone.clear();
        }
        let edited = project == active && made != steps;
        if presets != changes {
            self.done.extend((0..presets.wrapping_sub(changes).min(MAX_TURNS as u64)).map(|_| Turn::Presets));
        }
        if edited {
            // One gesture can make two steps: a tried preset kept, and the value changed.
            self.done.extend((0..made.wrapping_sub(steps).min(MAX_TURNS as u64)).map(|_| Turn::Project));
        }
        if edited || presets != changes {
            self.undone.clear();
        }
        // Steps the presets' history let go, the oldest or a deleted preset's, have no turn.
        let (undo, redo) = projects.preset_step_counts();
        for (turns, steps) in [(&mut self.done, undo), (&mut self.undone, redo)] {
            let mut gone = turns.iter().filter(|turn| **turn == Turn::Presets).count().saturating_sub(steps);
            turns.retain(|turn| {
                let goes = gone > 0 && *turn == Turn::Presets;
                gone -= usize::from(goes);
                !goes
            });
        }
        let over = self.done.len().saturating_sub(MAX_TURNS);
        self.done.drain(..over);
    }
}

#[derive(Default)]
pub(super) struct PresetViews {
    /// What the readings below were made of: the session's changes and the presets' own.
    of: Option<(ProjectId, (u64, u64), u64)>,
    held: HashMap<(TrackId, DeviceAt), Option<HeldPreset>>,
    /// The project with the preset being tried, as the devices are shown.
    pub(super) tried: Option<Project>,
    /// A name in use the header is to ask about.
    pub(super) ask: Option<AskName>,
    /// The preset view is in a window of its own, with its own list and selection.
    pub(super) window: bool,
    pub(super) browser: BrowserState,
    place: MapWindow,
    /// The item being tried, so another one selected takes its place.
    trying: Option<TrialSelection>,
    /// The presets' revision an export's faults were last looked for at.
    checked: u64,
    /// What the save dialog that is open writes.
    exporting: Option<ExportSource>,
    turns: Turns,
}

struct TrialSelection {
    /// Selection when the sound was last changed. The effect picker leaves it alone.
    key: Option<String>,
    hint: String,
}

impl PresetViews {
    /// Forgets what was read of another state of the project or the presets.
    pub(super) fn follow(&mut self, session: Option<(ProjectId, &Session)>, presets: u64) {
        let of = session.map(|(id, session)| (id, session.shown_changes(), presets));
        if self.of != of {
            self.of = of;
            self.held.clear();
            self.tried = session.and_then(|(_, session)| session.shown_with_trial());
        }
    }

    pub(super) fn held(&mut self, session: &Session, track: TrackId, at: &DeviceAt) -> Option<HeldPreset> {
        let project = self.tried.as_ref().unwrap_or(session.project());
        self.held
            .entry((track, at.clone()))
            .or_insert_with(|| {
                let device = suhina_engine::model::device_at(&project.channel_of_track(track)?.devices, &at.0)?;
                session.held_preset_of(device)
            })
            .clone()
    }
}

/// Whether a file from the system is a preset or an exported collection to add to the library.
pub(super) fn brings_presets(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy().to_lowercase();
        name.ends_with(".preset.suhina") || name.ends_with(".collection.zip")
    })
}

/// The file an export writes when `picked` was chosen for `source`: with the ending such a file
/// must have, which a save dialog may have cut or changed.
fn export_target(source: &Path, picked: &Path) -> PathBuf {
    let name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let own = name(source);
    let ending = match own.strip_suffix(".preset.suhina").and_then(|stem| stem.rsplit_once('.')) {
        Some((_, device)) => format!(".{device}.preset.suhina"),
        None => ".collection.zip".to_owned(),
    };
    let chosen = name(picked);
    if chosen.to_lowercase().ends_with(&ending) {
        return picked.to_path_buf();
    }
    let stem = [".preset.suhina", ".collection", ".suhina", ".zip"]
        .iter()
        .fold(chosen.as_str(), |name, cut| name.strip_suffix(cut).unwrap_or(name));
    picked.with_file_name(format!("{stem}{ending}"))
}

/// The name a save dialog starts with for `source`.
fn export_name(source: &Path) -> String {
    let name = source.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    match name.strip_suffix(".collection.suhina") {
        Some(stem) => format!("{stem}.collection.zip"),
        None => name,
    }
}

impl App {
    /// Asks in the device's header when the name to save a preset under is in use. Whether it did.
    pub(super) fn ask_to_replace_preset(&mut self, action: &Action) -> bool {
        if action.params["replace"] == true {
            return false;
        }
        let asked = || {
            let track = TrackId(u32::try_from(action.params["track"].as_u64()?).ok()?);
            let at = DeviceAt::parse(&action.params["device"])?;
            let name = action.params["name"].as_str()?;
            let session = self.session()?;
            let project = self.preset_views.tried.as_ref().unwrap_or(session.project());
            let device = suhina_engine::model::device_at(&project.channel_of_track(track)?.devices, &at.0)?;
            let taken = session.own_preset_called(device, name)?;
            Some(AskName { track, at, device: device.id, params: action.params.clone(), taken: Some(taken) })
        };
        let Some(ask) = asked() else { return false };
        let taken = ask.taken.as_deref().unwrap_or_default();
        self.status =
            Status::Hint(format!("You already have a preset called {taken}: replace it or type another name"));
        self.preset_views.ask = Some(ask);
        true
    }

    /// Whether `params` name a device that is shown because it is tried, and that the project does
    /// not have yet.
    pub(super) fn only_tried(&self, params: &Value) -> bool {
        let absent = || {
            let session = self.session()?;
            let tried = session.tried_preset()?;
            let at = DeviceAt::parse(&params["device"])?;
            if params["track"].as_u64() != Some(u64::from(tried.track.0)) {
                return None;
            }
            let devices = &session.project().channel_of_track(tried.track)?.devices;
            Some(
                suhina_engine::model::device_at(devices, &at.0).is_none()
                    && suhina_engine::model::device_at(&session.devices_with_trial(tried.track)?, &at.0).is_some(),
            )
        };
        absent().unwrap_or(false)
    }

    /// A saved preset is said in the status bar, where the library writes land, and selected in
    /// the preset view.
    pub(super) fn preset_saved(&mut self, command: &str, result: &Value) {
        self.browser.refresh();
        self.preset_views.browser.refresh();
        let name = result["name"].as_str().unwrap_or_default();
        self.status = Status::Hint(match command {
            "device.updatePreset" => format!("Preset {name} updated with the device's sound"),
            _ if result["replaced"] == true => format!("Preset {name} replaced"),
            _ => format!("Preset {name} saved into the library's Presets folder"),
        });
        if let Some(path) = result["preset"].as_str().map(Path::new)
            && let Some(base) = self.projects.library_base()
            && let Ok(preset) = suhina_session::user_preset(base, path)
        {
            self.preset_list().reveal_preset(path, preset.device);
        }
    }

    /// The list the preset view shows: the window's, or the browser's.
    fn preset_list(&mut self) -> &mut BrowserState {
        if self.preset_views.window { &mut self.preset_views.browser } else { &mut self.browser }
    }

    /// Opens the preset view in a window of its own, or puts it back into the browser, with what
    /// was selected, open and searched for.
    pub(super) fn toggle_preset_window(&mut self) {
        if self.preset_views.window {
            self.close_preset_window();
            return;
        }
        if !self.close_settings() {
            return;
        }
        let from_view = preset_view::shown(&self.browser);
        hand_over(&mut self.browser, &mut self.preset_views.browser, from_view);
        // The browser goes on with another list: there is one preset view.
        if from_view {
            browser_view::choose_category(&mut self.browser, Category::All);
        }
        self.preset_views.window = true;
        self.settings.preset_window = true;
        self.settings_changed = true;
    }

    fn close_preset_window(&mut self) {
        hand_over(&mut self.preset_views.browser, &mut self.browser, true);
        self.browser.place = None;
        self.browser.category = Category::Presets;
        self.preset_views.window = false;
        self.preset_views.place = MapWindow::default();
        self.settings.preset_window = false;
        self.settings.browser_open = true;
        self.settings_changed = true;
    }

    /// Draws the preset view in its own window while it has one, as the sample map's.
    pub(super) fn preset_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.preset_views.window {
            return;
        }
        // Choosing Presets in the browser takes the view back, as its Sample map button does the map.
        if preset_view::shown(&self.browser) {
            self.close_preset_window();
            return;
        }
        let tools = self.preset_tools(true);
        let views = &mut self.preset_views;
        views.browser.set_library_if_new(self.projects.library_base());
        views.browser.category = Category::Presets;
        views.browser.place = None;
        let spec = ToolWindow {
            id: "preset-window",
            title: "Presets - Suhina",
            size: WINDOW_SIZE,
            least: [300.0, 260.0],
            saved: self.settings.preset_window_rect,
            own_frame: crate::kit::own_window::Frame {
                see_through: self.see_through_asked,
                title_bar: self.title_bar,
                corner: self.window_corner,
            },
        };
        let search_key = self.keymap.label("browser.search").unwrap_or_default();
        let (browser, projects, settings) = (&mut views.browser, &mut self.projects, &self.settings);
        let mut drawn = None;
        let frame = views.place.show(ctx, &spec, &self.keymap, |ui, rect, embedded| {
            let cx = browser_view::Context {
                projects,
                settings,
                selected_track: None,
                search_key: search_key.clone(),
                other_results: None,
                presets: tools.clone(),
            };
            drawn = Some(browser_view::show(ui, rect, browser, cx));
            if !embedded {
                browser_view::list_keys(ui, browser);
            }
            (false, !embedded && drops::manual_handoff(ui, browser.drag.as_deref()))
        });
        if let Some(out) = drawn {
            if let Some(status) = out.status {
                self.status = status;
            }
            if let Some(path) = out.reveal {
                self.reveal = Some(path);
            }
            if !out.add.is_empty() {
                self.add_to_selected(out.add);
            }
            self.preset_asks(out.presets, true);
        }
        if frame.close {
            self.close_preset_window();
            return;
        }
        if !self.dialog_holds_actions() {
            for action in &frame.keys {
                self.do_action(action, actions);
            }
        }
        // A drag that starts here goes on in the main window, which reads the pointer from this
        // one until the button is let go, as for the sample map's.
        if let Some(items) = self.preset_views.browser.drag.take() {
            self.browser.drag = Some(items);
            self.preset_views.place.drag = Some(frame.drag);
        }
        if self.browser.drag.is_none() {
            self.preset_views.place.drag = None;
        } else if self.preset_views.place.drag.is_some() && !frame.embedded {
            self.preset_views.place.drag = Some(frame.drag);
            self.map_window.drag = Some(frame.drag);
        }
        self.preset_views.browser.presets.carried =
            self.browser.drag.as_ref().is_some_and(|items| holds_presets(items));
        if let Some(place) = self.preset_views.place.settled(ctx, &frame, self.settings.preset_window_rect) {
            self.settings.preset_window_rect = Some(place);
            self.settings_changed = true;
        }
    }

    /// What the view's bar offers now.
    pub(super) fn preset_tools(&self, window: bool) -> PresetTools {
        let mut tools = PresetTools { window, ..PresetTools::default() };
        let state = if window { &self.preset_views.browser } else { &self.browser };
        let Some(session) = self.session().filter(|_| preset_view::shown(state) || window) else { return tools };
        let named = |track: TrackId| Some(session.project().shown_track_name(track).to_string());
        if let Some(tried) = session.tried_preset() {
            tools.trying = tried.count;
            tools.track = named(tried.track);
            return tools;
        }
        let Some(track) = self.selected_track() else { return tools };
        let Some((source, device)) =
            preset_view::one_preset(state).and_then(|item| item.item()).and_then(|item| session.preset_item(&item))
        else {
            return tools;
        };
        if source.path(self.projects.library_base()).is_none_or(|path| path.is_file())
            && session.can_try(track, None, &device, &source)
        {
            tools.track = named(track);
        }
        tools
    }

    /// Does what the preset view asked for.
    pub(super) fn preset_asks(&mut self, asks: Vec<PresetAsk>, window: bool) {
        for ask in asks {
            match ask {
                PresetAsk::Window => self.toggle_preset_window(),
                PresetAsk::Keep => {
                    self.run(&Action::new("preset.keep", json!({})));
                }
                PresetAsk::Discard => self.end_trial(),
                PresetAsk::AddEffect => self.open_trial_effects(),
                PresetAsk::Append(item) => self.append_trial_effect(&item),
                PresetAsk::Try => {
                    let state = if window { &self.preset_views.browser } else { &self.browser };
                    if let Some(item) = preset_view::one_preset(state).cloned() {
                        self.try_preset(&item);
                    }
                }
                PresetAsk::Export(source) => self.ask_to_export(source, window),
                PresetAsk::UndoDetails(key) => {
                    self.preset_views.turns.follow(&self.projects);
                    let Some(after) = self.projects.details_step_of(Path::new(&key)) else { continue };
                    // Its turn among the presets' own, wherever that is among the project's.
                    let done = &self.preset_views.turns.done;
                    let presets = done.iter().enumerate().rev().filter(|(_, turn)| **turn == Turn::Presets);
                    let at = presets.map(|(at, _)| at).nth(after);
                    if self.step_presets(true, &json!({ "preset": key })) {
                        let turns = &mut self.preset_views.turns;
                        if let Some(at) = at {
                            turns.done.remove(at);
                        }
                        turns.undone.push(Turn::Presets);
                    }
                }
            }
        }
    }

    /// Tries `item` on the selected track, or on the track the trial is on.
    fn try_preset(&mut self, item: &BrowserItem) {
        let Some(session) = self.session() else { return };
        let Some(track) = session.tried_preset().map(|trial| trial.track).or_else(|| self.selected_track()) else {
            return;
        };
        let Some((source, _)) = item.item().and_then(|item| session.preset_item(&item)) else { return };
        let params = match source {
            PresetSource::Stock(key) => json!({ "track": track.0, "stock": key }),
            _ => json!({ "track": track.0, "preset": item.key }),
        };
        self.try_sound(params, Some(item.key.clone()));
    }

    /// The picker adds to the live chain. Its choice must not become a permanent
    /// device or cause the browser's unchanged selection to replace it next frame.
    pub(super) fn append_trial_effect(&mut self, item: &suhina_library::Item) {
        let Some(trial) = self.session().and_then(Session::tried_preset) else { return };
        let mut params = json!({ "track": trial.track.0, "append": true });
        match item {
            suhina_library::Item::Device(id) => params["effect"] = json!(id),
            suhina_library::Item::Stock(key) => params["stock"] = json!(key),
            suhina_library::Item::File(path) => params["preset"] = json!(path),
            _ => return,
        }
        let key = preset_view::one_preset(self.preset_list()).map(|item| item.key.clone());
        self.try_sound(params, key);
    }

    fn try_sound(&mut self, params: Value, key: Option<String>) {
        match self.projects.execute("preset.try", &params) {
            Ok(tried) => {
                let name = tried["name"].as_str().unwrap_or_default();
                let count = tried["count"].as_u64().unwrap_or(1);
                let hint = match tried["file_missing"].as_str() {
                    Some(why) => format!("Trying {name} without its file: {why}"),
                    None if count > 1 => format!("Trying {name} · Keep or discard all {count} devices together"),
                    None => format!("Trying {name} · + Effect extends the trial"),
                };
                self.preset_views.trying = Some(TrialSelection { key, hint: hint.clone() });
                self.status = Status::Hint(hint);
            }
            Err(e) => {
                // Preserve the last playable chain and do not retry a refused row every frame.
                if let Some(trying) = &mut self.preset_views.trying {
                    trying.key = key;
                }
                self.status = Status::Error(e.message().to_owned());
            }
        }
    }

    fn end_trial(&mut self) {
        self.preset_views.trying = None;
        if self.session().is_some_and(|session| session.tried_preset().is_some()) {
            self.status = match self.projects.execute("preset.endTry", &json!({})) {
                Ok(_) => Status::Hint("Stopped trying: the track sounds as before".into()),
                Err(e) => Status::Error(e.message().to_owned()),
            };
        }
    }

    /// Lets the trial follow the selection, and ends it when its track or the view is left. Keeps
    /// the order of changes for Undo.
    pub(super) fn follow_presets(&mut self) {
        self.preset_views.turns.follow(&self.projects);
        self.follow_faults();
        let Some(trying) = self.preset_views.trying.as_ref() else { return };
        // Changing the device kept the preset, or its track went.
        let Some(tried) = self.session().and_then(Session::tried_preset) else {
            if matches!(&self.status, Status::Hint(text) if text == &trying.hint) {
                self.status = Status::Done("Preset trial ended".into());
            }
            self.preset_views.trying = None;
            return;
        };
        let window = self.preset_views.window;
        let open = window || (self.settings.browser_open && preset_view::shown(&self.browser));
        if !open || self.selected_track() != Some(tried.track) {
            self.end_trial();
            return;
        }
        let state = if window { &self.preset_views.browser } else { &self.browser };
        if let Some(item) =
            preset_view::one_preset(state).filter(|item| Some(&item.key) != trying.key.as_ref()).cloned()
        {
            self.try_preset(&item);
        }
    }

    /// Looks again for what keeps the last export from being made once a preset changed, so a fault
    /// that is put right goes.
    fn follow_faults(&mut self) {
        let revision = self.projects.preset_revision();
        if std::mem::replace(&mut self.preset_views.checked, revision) == revision {
            return;
        }
        let Some((source, _)) = self.preset_list().presets.faults.take() else { return };
        let faults = source.faults(&self.projects).unwrap_or_default();
        self.preset_list().presets.faults = (!faults.is_empty()).then_some((source, faults));
    }

    /// Undo and Redo take changes back in the order they were made: whether this turn was a change
    /// to the presets, and is done.
    pub(super) fn undo_presets(&mut self, back: bool) -> bool {
        self.preset_views.turns.follow(&self.projects);
        let (can_undo, can_redo) = self.session().map_or((false, false), |s| (s.can_undo(), s.can_redo()));
        let (undo, redo) = self.projects.preset_steps();
        let (project, presets) = if back { (can_undo, undo.is_some()) } else { (can_redo, redo.is_some()) };
        let turns = &mut self.preset_views.turns;
        let noted = if back { &mut turns.done } else { &mut turns.undone }.pop();
        // With no turn noted (a project just opened), whichever history has something.
        let turn = noted.unwrap_or(if project { Turn::Project } else { Turn::Presets });
        let turn = match turn {
            Turn::Presets if !presets => Turn::Project,
            Turn::Project if !project && presets => Turn::Presets,
            turn => turn,
        };
        // A change that could not be taken back is still the last one made.
        let done = turn == Turn::Project || self.step_presets(back, &json!({}));
        let turns = &mut self.preset_views.turns;
        if done == back { &mut turns.undone } else { &mut turns.done }.push(turn);
        turn == Turn::Presets
    }

    /// Takes the presets' last change back, or makes it again, and says so. Whether it was done.
    fn step_presets(&mut self, back: bool, params: &Value) -> bool {
        let (command, key, said) =
            if back { ("preset.undo", "undone", "Undone") } else { ("preset.redo", "redone", "Redone") };
        self.status = match self.projects.execute(command, params) {
            Ok(done) => Status::Done(format!("{said}: {}", done[key].as_str().unwrap_or_default())),
            Err(e) => {
                self.status = Status::Error(e.message().to_owned());
                return false;
            }
        };
        true
    }

    /// Checks a preset or a collection and asks where to write it; what is wrong is shown at its
    /// fields instead.
    fn ask_to_export(&mut self, source: ExportSource, window: bool) {
        let faults = match source.faults(&self.projects) {
            Ok(faults) => faults,
            Err(e) => {
                self.status = Status::Error(e.message().to_owned());
                return;
            }
        };
        let state = if window { &mut self.preset_views.browser } else { &mut self.browser };
        if faults.is_empty() {
            state.presets.faults = None;
            self.pick_request =
                Some(PickRequest { field: PickField::PresetFile, start: None, name: Some(export_name(&source.path)) });
            self.preset_views.exporting = Some(source);
        } else {
            let count = if faults.len() == 1 { "1 thing".to_owned() } else { format!("{} things", faults.len()) };
            self.status = Status::Error(format!("Not exported yet: {count} to put right first, under the list"));
            state.presets.faults = Some((source, faults));
        }
    }

    /// Writes what the save dialog was opened for.
    pub(super) fn export_presets_to(&mut self, picked: PathBuf) {
        let Some(ExportSource { path: source, from_collection }) = self.preset_views.exporting.take() else { return };
        let to = export_target(&source, &picked);
        if to != picked && to.exists() {
            self.status = Status::Error(format!("{} is there already; choose another name", to.display()));
            return;
        }
        let collection = source.to_string_lossy().ends_with(".collection.suhina");
        let (command, key) = if collection { ("collection.export", "collection") } else { ("preset.export", "preset") };
        let mut params = json!({ key: source.display().to_string(), "path": to.display().to_string() });
        if let Some(from) = from_collection {
            params["collection"] = json!(from.display().to_string());
        }
        self.status = match self.projects.execute(command, &params) {
            Ok(_) => Status::Done(format!("Exported to {}", to.display())),
            Err(e) => Status::Error(e.message().to_owned()),
        };
    }

    /// Adds the presets of a file from elsewhere to the library.
    pub(super) fn import_presets(&mut self, path: &Path) {
        match self.projects.execute("preset.import", &json!({ "path": path.display().to_string() })) {
            Ok(added) => {
                let name = added["name"].as_str().unwrap_or_default().to_owned();
                let count = added["presets"].as_array().map_or(0, Vec::len);
                self.status = Status::Done(match added["collection"].as_str() {
                    Some(_) => format!("Added the collection {name} with {count} presets"),
                    None => format!("Added the preset {name}, under Imported"),
                });
                if !self.preset_views.window {
                    self.settings.browser_open = true;
                    self.browser.place = None;
                    self.browser.search.clear();
                    self.browser.category = Category::Presets;
                }
                let collection = added["collection"].as_str().map(PathBuf::from);
                let preset = added["presets"][0].as_str().map(PathBuf::from);
                let list = self.preset_list();
                match (collection, preset) {
                    (Some(collection), _) => list.reveal_collection(&collection),
                    (None, Some(preset)) => list.reveal_imported(&preset),
                    _ => {}
                }
            }
            Err(e) => self.status = Status::Error(e.message().to_owned()),
        }
    }

    /// The collection the presets being dragged are over, in either list.
    /// Taken: each list says it anew as it is drawn, and one that is hidden says nothing.
    pub(super) fn preset_drop_target(&mut self) -> Option<PathBuf> {
        let own = self.browser.presets.drop.take();
        let window = self.preset_views.browser.presets.drop.take();
        own.or(window)
    }

    pub(super) fn drop_on_collection(&mut self, collection: &Path, items: &[BrowserItem]) {
        let presets: Vec<&str> =
            items.iter().filter(|item| item.kind == ItemKind::Preset).map(|item| &*item.key).collect();
        let params = json!({ "collection": collection.display().to_string(), "presets": presets });
        self.status = match self.projects.execute("collection.add", &params) {
            Ok(added) if added["added"] == 0 => Status::Hint("Already in the collection".into()),
            Ok(_) => Status::Done(self.projects.preset_steps().0.unwrap_or_default().to_owned()),
            Err(e) => Status::Error(e.message().to_owned()),
        };
    }
}

fn holds_presets(items: &[BrowserItem]) -> bool {
    items.iter().any(|item| item.kind == ItemKind::Preset)
}

/// Gives the view's selection, open rows and search to the list it moves to.
fn hand_over(from: &mut BrowserState, to: &mut BrowserState, selection: bool) {
    // Closing a window also dismisses the confirmation it owns.
    from.preset_delete_confirm = None;
    to.open.extend(from.open.iter().cloned());
    if selection {
        to.search = std::mem::take(&mut from.search);
        to.scroll = from.scroll;
        to.presets.faults = from.presets.faults.take();
        to.selected.clone_from(&from.selected);
        to.anchor.clone_from(&from.anchor);
        to.list_focused = from.list_focused;
    }
    to.refresh();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_keeps_the_ending_its_file_must_have() {
        let preset = Path::new("/p/Low Lift.eq.preset.suhina");
        let at = |source: &Path, picked: &str| {
            export_target(source, Path::new(picked)).display().to_string().replace('\\', "/")
        };
        assert_eq!(at(preset, "/x/Low Lift.eq.preset.suhina"), "/x/Low Lift.eq.preset.suhina");
        assert_eq!(at(preset, "/x/Mine"), "/x/Mine.eq.preset.suhina");
        assert_eq!(at(preset, "/x/Mine.suhina"), "/x/Mine.eq.preset.suhina");
        let collection = Path::new("/p/Night Drive.collection.suhina");
        assert_eq!(export_name(collection), "Night Drive.collection.zip");
        assert_eq!(at(collection, "/x/Night Drive.zip"), "/x/Night Drive.collection.zip");
        assert_eq!(at(collection, "/x/Night Drive.collection.zip"), "/x/Night Drive.collection.zip");
    }
}
