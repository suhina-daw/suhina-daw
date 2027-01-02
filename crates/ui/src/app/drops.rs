// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Drags and drops: files from the system, items from the browser, devices, and clips carried between the views.

use std::cell::RefCell;
use std::collections::HashMap;

use super::*;
use suhina_engine::model::DeviceId;

pub(super) fn browser_over_editor(
    ui: &Ui,
    remote: Option<RemoteDrag>,
    live: impl FnOnce() -> bool,
    at: impl FnOnce((i32, i32)) -> bool,
) -> bool {
    let release = remote.map_or_else(|| ui.input(release_position), |d| d.release);
    release.map_or_else(live, at)
}

/// Reserve only a fresh, unmodified press for a local sample drag, before the key map runs.
pub(super) fn manual_handoff(ui: &Ui, items: Option<&[BrowserItem]>) -> bool {
    if !cfg!(windows)
        || !ui.input(|i| i.key_pressed(Key::F4))
        || !items.is_some_and(|items| !items.is_empty() && drag_out_files(items).len() == items.len())
    {
        return false;
    }
    ui.input_mut(|i| {
        let mut fresh = false;
        i.events.retain(|event| {
            if let egui::Event::Key { key: Key::F4, pressed: true, repeat, modifiers, .. } = event
                && modifiers.is_none()
            {
                fresh |= !repeat;
                return false;
            }
            true
        });
        fresh
    })
}

/// Native drops may arrive without a pointer event. Trust the receiving window in that
/// case, since the live cursor may already be over a different window.
pub(super) fn system_over_editor(
    ui: &Ui,
    dropped: bool,
    live: impl FnOnce() -> bool,
    at: impl FnOnce((i32, i32)) -> bool,
) -> bool {
    if dropped { ui.input(release_position).is_some_and(at) } else { live() }
}

/// The recorded release remains authoritative if the cursor moves before the next frame.
pub(super) fn release_position(i: &egui::InputState) -> Option<(i32, i32)> {
    let p = (i.viewport().inner_rect?.min + release_point(i)?.to_vec2()) * i.pixels_per_point();
    Some((p.x.round() as i32, p.y.round() as i32))
}

pub(super) fn release_point(i: &egui::InputState) -> Option<Pos2> {
    if i.pointer.primary_down() {
        return None;
    }
    i.events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } => Some(*pos),
        _ => None,
    })
}

/// Whether every item in a drag is a sample (none for an empty drag).
fn sample_items(items: &[BrowserItem]) -> bool {
    !items.is_empty() && items.iter().all(|item| item.kind == crate::interaction::drop::ItemKind::Sample)
}

/// Whether `device` is a MIDI effect, from the model alone (no session or plug-in catalog needed).
fn model_midi_effect(device: &suhina_engine::model::Device) -> bool {
    match &device.kind {
        suhina_engine::model::DeviceKind::Builtin(id) => {
            suhina_device_registry::info(id).is_some_and(|info| info.role == suhina_device_api::Role::MidiEffect)
        }
        suhina_engine::model::DeviceKind::Sd => device
            .state
            .as_deref()
            .and_then(|state| std::str::from_utf8(state).ok())
            .and_then(|text| suhina_device_sdk::DeviceGraph::from_sd(text).ok())
            .is_some_and(|graph| graph.role == suhina_device_sdk::DeviceRole::MidiEffect),
        _ => false,
    }
}

/// The index of a pad chain's first non-MIDI device: its instrument slot, or its length when the
/// chain is empty or holds MIDI effects only.
fn pad_instrument_slot(branch: &suhina_engine::model::Branch) -> usize {
    branch.devices.iter().take_while(|device| model_midi_effect(device)).count()
}

/// The kit and Sampler a pending drop targets. A decoded drop is applied only when these are
/// still where the plan found them; replacing the kit while its samples decode must not load
/// them into the replacement.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DropGuard {
    track: TrackId,
    path: Vec<usize>,
    device: DeviceId,
    /// The pad for a pad drop, with the Sampler it held (or `None` for an empty pad).
    pad: Option<(usize, Option<DeviceId>)>,
}

impl DropGuard {
    fn pad(project: &suhina_engine::model::Project, track: TrackId, device: usize, pad: usize) -> Option<Self> {
        let channel = project.track(track)?.channel.and_then(|id| project.channels.iter().find(|c| c.id == id))?;
        let kit = suhina_engine::model::device_at(&channel.devices, &[device])?;
        let group = kit.as_group()?;
        let branch = group.branches.get(pad)?;
        let slot = pad_instrument_slot(branch);
        let sampler = branch.devices.get(slot).and_then(|first| {
            matches!(&first.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "sampler").then_some(first.id)
        });
        if !branch.devices.is_empty() && sampler.is_none() {
            return None;
        }
        Some(Self { track, path: vec![device], device: kit.id, pad: Some((pad, sampler)) })
    }

    fn sampler(project: &suhina_engine::model::Project, track: TrackId, path: &[usize]) -> Option<Self> {
        let channel = project.track(track)?.channel.and_then(|id| project.channels.iter().find(|c| c.id == id))?;
        let device = suhina_engine::model::device_at(&channel.devices, path)?;
        Some(Self { track, path: path.to_vec(), device: device.id, pad: None })
    }

    /// Whether the target is still the same kit (at the same place) and pad or Sampler.
    fn holds(&self, project: &suhina_engine::model::Project) -> bool {
        let Some(channel) = project
            .track(self.track)
            .and_then(|track| track.channel)
            .and_then(|id| project.channels.iter().find(|c| c.id == id))
        else {
            return false;
        };
        let Some(device) = suhina_engine::model::device_at(&channel.devices, &self.path) else {
            return false;
        };
        if device.id != self.device {
            return false;
        }
        let Some((pad, sampler)) = self.pad else { return true };
        let Some(branch) = device.as_group().and_then(|group| group.branches.get(pad)) else {
            return false;
        };
        match sampler {
            Some(sampler) => {
                let slot = pad_instrument_slot(branch);
                branch.devices.get(slot).is_some_and(|first| first.id == sampler)
            }
            None => branch.devices.is_empty(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PadItemRole {
    Instrument,
    MidiEffect,
    Effect,
}

thread_local! {
    /// Roles read from file contents (`.sd` graphs, Faust sources, presets whose names do not
    /// carry their device), so hover planning reads each file at most once.
    static FILE_PAD_ROLES: RefCell<HashMap<PathBuf, Option<PadItemRole>>> =
        RefCell::new(HashMap::new());
}

fn device_role(id: &str) -> Option<PadItemRole> {
    suhina_device_registry::info(id).map(|info| match info.role {
        suhina_device_api::Role::Instrument => PadItemRole::Instrument,
        suhina_device_api::Role::Effect => PadItemRole::Effect,
        suhina_device_api::Role::MidiEffect => PadItemRole::MidiEffect,
    })
}

fn cached_file_role(path: &Path, read: impl FnOnce(&Path) -> Option<PadItemRole>) -> Option<PadItemRole> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(role) = FILE_PAD_ROLES.with(|cache| cache.borrow().get(&path).copied()) {
        return role;
    }
    let role = read(&path);
    FILE_PAD_ROLES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 1024 {
            cache.clear();
        }
        cache.insert(path, role);
    });
    role
}

fn sd_role(path: &Path) -> Option<PadItemRole> {
    suhina_device_sdk::DeviceGraph::read_file(path).ok().map(|graph| match graph.role {
        suhina_device_sdk::DeviceRole::Instrument => PadItemRole::Instrument,
        suhina_device_sdk::DeviceRole::Effect => PadItemRole::Effect,
        suhina_device_sdk::DeviceRole::MidiEffect => PadItemRole::MidiEffect,
    })
}

fn faust_role(path: &Path) -> Option<PadItemRole> {
    suhina_session::faust_instrument(path)
        .ok()
        .map(|instrument| if instrument { PadItemRole::Instrument } else { PadItemRole::Effect })
}

fn preset_role(path: &Path) -> Option<PadItemRole> {
    // Plug-in presets require the session catalog. Do not cache a failed built-in lookup.
    if suhina_media::info::kind_of(path) == Some(suhina_media::info::FileKind::PluginPreset) {
        return None;
    }
    let name = path.file_name()?.to_string_lossy();
    if name.ends_with(".drum-kit.preset.suhina") || name.ends_with(".syx") {
        return Some(PadItemRole::Instrument);
    }
    // Suhina's saved user presets end with the device id before `.preset.suhina`.
    if let Some(stem) = name.strip_suffix(".preset.suhina")
        && let Some((_, id)) = stem.rsplit_once('.')
        && let Some(role) = device_role(id)
    {
        return Some(role);
    }
    cached_file_role(path, |path| {
        let metadata = std::fs::metadata(path).ok()?;
        if metadata.len() > suhina_device_registry::MAX_PRESET_BYTES as u64 {
            return None;
        }
        let data = std::fs::read(path).ok()?;
        let preset = suhina_device_registry::preset(&data, 1).ok()?;
        device_role(preset.device)
    })
}

fn pad_item_role(item: &BrowserItem) -> Option<PadItemRole> {
    match item.item()? {
        suhina_library::Item::Device(id) if id == "drum-kit" => Some(PadItemRole::Instrument),
        suhina_library::Item::Device(id) => device_role(&id),
        suhina_library::Item::Stock(key) => {
            suhina_device_registry::stock_preset(&key).and_then(|stock| device_role(stock.preset.device))
        }
        suhina_library::Item::Plugin(_) => match item.kind {
            drop::ItemKind::Instrument => Some(PadItemRole::Instrument),
            drop::ItemKind::Effect | drop::ItemKind::AudioEffect => Some(PadItemRole::Effect),
            _ => None,
        },
        // Multi-voice preset banks are DX7 banks for the FM synth instrument.
        suhina_library::Item::Voice(..) => Some(PadItemRole::Instrument),
        suhina_library::Item::File(path) => {
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sd")) {
                cached_file_role(&path, sd_role)
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dsp")) {
                cached_file_role(&path, faust_role)
            } else if item.kind == drop::ItemKind::Preset {
                preset_role(&path)
            } else {
                match item.kind {
                    drop::ItemKind::Instrument => Some(PadItemRole::Instrument),
                    drop::ItemKind::Effect | drop::ItemKind::AudioEffect => Some(PadItemRole::Effect),
                    _ => None,
                }
            }
        }
    }
}

fn pad_device_command(item: &BrowserItem) -> Option<(&'static str, serde_json::Value)> {
    match item.item()? {
        suhina_library::Item::Device(id) if id == "drum-kit" => Some(("device.addDrumKit", json!({}))),
        suhina_library::Item::Device(id) => Some(("device.add", json!({ "id": id }))),
        suhina_library::Item::Plugin(spec) => Some(("device.addPlugin", json!({ "plugin": spec }))),
        suhina_library::Item::Stock(key) => Some(("device.add", json!({ "stock": key }))),
        suhina_library::Item::Voice(path, voice) => {
            Some(("device.add", json!({ "preset": path.display().to_string(), "voice": voice })))
        }
        suhina_library::Item::File(path) => {
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sd")) {
                Some(("device.addSd", json!({ "path": path.display().to_string() })))
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dsp")) {
                Some(("device.addFaust", json!({ "path": path.display().to_string() })))
            } else {
                Some(("device.add", json!({ "preset": path.display().to_string() })))
            }
        }
    }
}

impl App {
    /// Moves or copies sample files into a folder of the browser (#943); when a file there has
    /// the name of one of them, asks first whether to keep both or skip those.
    pub(super) fn files_into_folder(&mut self, files: Vec<PathBuf>, folder: &Path, copy: bool) {
        let taken: Vec<String> = files
            .iter()
            .filter(|f| name_taken(f, folder))
            .filter_map(|f| f.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        suhina_plugins::trace!("browser: {} of {} names already in {}", taken.len(), files.len(), folder.display());
        if taken.is_empty() {
            self.files_into_folder_now(files, folder, copy);
        } else {
            self.name_clash = Some((files, folder.to_path_buf(), copy, taken));
        }
    }

    /// Moves or copies sample files into a folder of the browser (#943), saying how it went.
    pub(super) fn files_into_folder_now(&mut self, files: Vec<PathBuf>, folder: &Path, copy: bool) {
        let items: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
        let params = json!({ "items": items, "folder": folder.display().to_string() });
        suhina_plugins::trace!(
            "browser: {} {} files into {}",
            if copy { "copy" } else { "move" },
            items.len(),
            folder.display()
        );
        self.status = if copy {
            copied_status(self.projects.execute("library.copyTo", &params))
        } else {
            moved_status(self.projects.execute("library.moveTo", &params))
        };
        self.browser.relist();
    }

    /// Handles files dropped from the system: folders, themes and projects here; the samples and
    /// MIDI files are returned, to land where the views say they are dropped.
    pub(super) fn dropped_files(&mut self, ui: &Ui) -> Vec<BrowserItem> {
        // The missing files panel takes a dropped folder as the folder to search.
        if self.missing.open {
            return Vec::new();
        }
        let dropped: Vec<PathBuf> = ui.input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect()
        });
        let is = |path: &PathBuf, ext: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext));
        let mut opened = false;
        let mut clips = Vec::new();
        for path in dropped {
            if let Some(item) = drop::system_file(&path).filter(|_| !path.is_dir()) {
                clips.push(item);
            } else if path.is_dir() {
                match self.projects.execute("library.addFolder", &json!({ "folder": path.display().to_string() })) {
                    Ok(_) => {
                        self.settings.browser_open = true;
                        self.browser.relist();
                        self.status = Status::Done(format!("Added {} to the browser", path.display()));
                    }
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
            } else if is(&path, "zip") && !opened && suhina_session::zipped_project(&path).is_ok_and(|p| p.is_some()) {
                // A zipped project, not a zip of themes: it asks where to unpack it, then opens.
                opened = true;
                self.request_open(path);
            } else if is_theme_package(&path) || is(&path, "json") || is(&path, "zip") || is(&path, "css") {
                // Before projects: a package's name ends in `.suhina` too.
                self.status = Status::Hint(format!("Bringing in the theme {}", path.display()));
                self.themes.import(path);
            } else if (is(&path, "als")
                || is(&path, "flp")
                || is(&path, "dawproject")
                || suhina_session::is_project_file(&path))
                && !opened
            {
                opened = true;
                self.request_open(path);
            } else {
                let what = "is not a sample, a MIDI file, a plug-in's preset, a project (.suhina, .als, .flp or .dawproject, or a zip holding one), a theme package (.theme.suhina), a theme (.css or .json), a zip of themes or a folder for the browser";
                self.status = Status::Error(format!("{} {what}", path.display()));
            }
        }
        clips
    }

    /// Samples, MIDI files and plug-ins' presets dragged over the window from the system, while it reports them.
    pub(super) fn hovered_files(&self, ui: &Ui) -> Vec<BrowserItem> {
        if self.missing.open {
            return Vec::new();
        }
        ui.input(|i| {
            i.raw
                .hovered_files
                .iter()
                .filter_map(|f| f.path.as_deref())
                .filter(|p| !p.is_dir())
                .filter_map(drop::system_file)
                .collect()
        })
    }

    /// The pointer of a sample drag (from the browser, the map's own window or the system) while
    /// it hovers the main window, for a drum kit pad to outline; `None` as it releases, cancels
    /// or leaves, or over a plug-in's editor.
    pub(super) fn sample_drop_pointer(
        &self,
        ui: &Ui,
        over_editor: bool,
        system: Option<&(Vec<BrowserItem>, bool)>,
    ) -> Option<Pos2> {
        if over_editor || ui.input(|i| i.key_pressed(Key::Escape)) {
            return None;
        }
        let active = if let Some(remote) = self.map_window.drag {
            !remote.released && !remote.escape && self.browser.drag.as_deref().is_some_and(sample_items)
        } else if let Some(items) = self.browser.drag.as_deref() {
            ui.input(|i| i.pointer.primary_down()) && sample_items(items)
        } else if let Some((items, dropped)) = system {
            !*dropped && sample_items(items)
        } else {
            false
        };
        active.then(|| self.drag_pointer(ui.ctx())).flatten()
    }

    pub(super) fn clear_browser_drag(&mut self, ui: &Ui) {
        ui.ctx().stop_dragging();
        self.browser.drag = None;
        self.map_window.drag = None;
        self.browser.drop_folder = None;
        self.browser.drop_tag = None;
        self.view.drop = None;
        self.arrangement.drop = None;
        self.system_separate = None;
    }

    /// While items are dragged from the browser: the label beside the pointer, Escape to stop,
    /// and the drop when the button is let go.
    pub(super) fn browser_drag(&mut self, ui: &Ui, over_editor: bool, manual: bool) {
        let Some(items) = self.browser.drag.clone() else { return };
        let (mut released, mut escape, mut ctrl, mut pointer) = ui.input(|i| {
            (
                !i.pointer.primary_down(),
                i.key_pressed(Key::Escape),
                i.modifiers.command,
                release_point(i).or_else(|| i.pointer.latest_pos()),
            )
        });
        let shift = ui.input(|i| i.modifiers.shift);
        // A drag from the map's own window: that window has the pointer until the button is let go.
        if let Some(remote) = self.map_window.drag {
            (released, escape, ctrl) = (remote.released, remote.escape, remote.ctrl);
            pointer = self.drag_pointer(ui.ctx());
        }
        if escape {
            self.clear_browser_drag(ui);
            return;
        }
        // Transfer ownership before entering the nested Windows drag loop. A rejected
        // or canceled drag must never resume on a folder, tag, pad or lane underneath.
        let manual = self.map_window.drag.map_or(manual, |d| d.manual);
        if over_editor || manual {
            let files = drag_out_files(&items);
            let unsupported = files.is_empty() || files.len() != items.len();
            if unsupported && !released {
                return;
            }
            self.clear_browser_drag(ui);
            if unsupported {
                self.status = Status::Hint("Only local samples can be dragged into a plug-in".into());
            } else if released {
                self.status = Status::Hint("Hold the mouse button until the file drag starts".into());
            } else {
                self.drag_out = Some(files);
            }
            return;
        }
        if released {
            let kinds: Vec<String> = items.iter().map(|i| format!("{:?}", i.kind)).collect();
            suhina_plugins::trace!(
                "browser: drag of {} released at {:?}, over folder {:?}",
                kinds.join(","),
                pointer,
                self.browser.drop_folder
            );
        }
        // Samples over a folder of the browser go into it, moved or copied (#943).
        if let Some(folder) = self.browser.drop_folder.take() {
            let name = folder.file_name().map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into());
            if !released {
                self.status = Status::Hint(format!("Drop to move or copy into {name}; Ctrl copies, Shift moves"));
                return;
            }
            self.browser.drag = None;
            self.map_window.drag = None;
            let files = drag_out_files(&items);
            suhina_plugins::trace!(
                "browser: {} items dropped on folder {} ({} files), setting {:?}",
                items.len(),
                folder.display(),
                files.len(),
                self.settings.view.folder_drop
            );
            if files.is_empty() {
                return;
            }
            let copy = match (ctrl, shift, self.settings.view.folder_drop) {
                (true, _, _) => Some(true),
                (_, true, _) => Some(false),
                (_, _, FolderDrop::Copy) => Some(true),
                (_, _, FolderDrop::Move) => Some(false),
                (_, _, FolderDrop::Ask) => None,
            };
            match copy {
                Some(copy) => self.files_into_folder(files, &folder, copy),
                None => self.folder_drop = Some((files, folder)),
            }
            return;
        }
        // Items over a tag of the sidebar's Tags section carry it when dropped (#1196); a folder
        // carries it as a whole ([#1254] review).
        if let Some(tag) = self.browser.drop_tag.take() {
            let items: Vec<String> =
                items.iter().filter(|i| i.kind != drop::ItemKind::Heading).map(|i| i.key.clone()).collect();
            if !released {
                self.status = if items.is_empty() {
                    Status::Hint(format!("{tag} tags items of the results"))
                } else {
                    Status::Hint(format!(
                        "Drop to tag {} item{} with {tag}",
                        items.len(),
                        if items.len() == 1 { "" } else { "s" }
                    ))
                };
                // The pill beside the pointer says what a drop here does (#1196).
                if let Some(pointer) = pointer {
                    let what = if items.is_empty() {
                        format!("{tag} tags items, not headings")
                    } else {
                        format!("Tag {} item{} with {tag}", items.len(), if items.len() == 1 { "" } else { "s" })
                    };
                    drag_pill(ui, pointer, &what, !items.is_empty());
                }
                return;
            }
            self.browser.drag = None;
            self.map_window.drag = None;
            if items.is_empty() {
                // The drag carried headings only, which no tag goes on: the pill said so
                // while it flew, and the release says it again — a done "tagged 0 items"
                // would be neither done nor a tagging ([#1250] review).
                self.status = Status::Hint(format!("{tag} tags items, not headings"));
                return;
            }
            let mut error: Option<Status> = None;
            for item in &items {
                if let Err(e) = self.projects.execute("library.tag", &json!({ "item": item, "tag": tag, "on": true }))
                    && error.is_none()
                {
                    error = Some(Status::Error(e.message().to_owned()));
                }
            }
            self.status = error.unwrap_or_else(|| {
                Status::Done(format!(
                    "Tagged {} item{} with {tag}",
                    items.len(),
                    if items.len() == 1 { "" } else { "s" }
                ))
            });
            self.browser.relist();
            return;
        }
        // A folder lands on a tag only: the project takes the files of a drag, and a drag of
        // folders alone lands nowhere else ([#1254] review).
        let items: Vec<BrowserItem> = items.into_iter().filter(|i| i.kind != drop::ItemKind::Folder).collect();
        if items.is_empty() {
            if released {
                self.browser.drag = None;
                self.map_window.drag = None;
            } else if let Some(pointer) = pointer {
                drag_pill(ui, pointer, "Drop on a tag in the sidebar to tag the folder", false);
            }
            return;
        }
        // Carried out of every Suhina window, samples become a drag of files that the system's
        // file manager copies where they are dropped; the originals stay (#865).
        if !released && self.outside_suhina(ui.ctx(), pointer) {
            let files = drag_out_files(&items);
            if !files.is_empty() {
                self.drag_out = Some(files);
                self.browser.drag = None;
                self.map_window.drag = None;
                self.view.drop = None;
                self.arrangement.drop = None;
                return;
            }
        }
        let target = self.pointer_drop_target(ui, &items, pointer, released);
        let separate = ctrl != self.settings.drop_separate;
        let refused = self.show_drop_target(ui, pointer, &items, target.as_ref(), separate);
        if released {
            self.browser.drag = None;
            self.map_window.drag = None;
            self.view.drop = None;
            self.arrangement.drop = None;
            if let Some(why) = refused {
                self.status = Status::Hint(why);
            } else if let Some(target) = target {
                // Dropped into the project: the preview has done its job.
                browser_view::stop_preview(&mut self.browser, &mut self.projects);
                self.drop_items(&items, target, separate);
            }
        }
    }

    /// While a tag is carried from the sidebar's Tags section: the item row under the pointer
    /// lights, and a drop tags that item — or every selected item when the row is one of
    /// them, as the tag editor's checkbox does (#1196).
    pub(super) fn tag_drag(&mut self, ui: &Ui) {
        let Some(tag) = self.browser.drag_tag.clone() else { return };
        // The drop names the tag by its id: a rename while it is carried (an agent's) leaves
        // the id the tag's, where the name could reach another tag or none ([#1254] review).
        let selector = self.browser.drag_tag_id.map_or_else(|| tag.clone(), |id| format!("#{id}"));
        let (released, escape) = ui.input(|i| (!i.pointer.primary_down(), i.key_pressed(Key::Escape)));
        if escape {
            // Both of the carry's own: the id with the name, or a release over the sidebar
            // would still move what was cancelled ([#1254] review).
            self.browser.drag_tag = None;
            self.browser.drag_tag_id = None;
            return;
        }
        if let Some(item) = self.browser.drop_item.as_ref().filter(|_| !released) {
            self.status = Status::Hint(format!("Drop to tag {} with {tag}", item.name));
        } else if let Some(move_to) = self.browser.drop_pill.as_ref().filter(|_| !released) {
            // Over the sidebar, the carried tag's drop is a move: the rows word where it
            // lands ([#1254] review: hints into folders and subfolders).
            self.status = Status::Hint(move_to.clone());
        }
        // The pill beside the pointer says what the drop tags, or what is carried (#1196).
        if !released && let Some(pointer) = ui.input(|i| i.pointer.latest_pos()) {
            let (over_item, move_to) = (self.browser.drop_item.clone(), self.browser.drop_pill.clone());
            let (what, accent) = if let Some(item) = over_item {
                (format!("Tag {} with {tag}", item.name), true)
            } else if let Some(move_to) = move_to {
                (move_to, true)
            } else {
                (tag.clone(), false)
            };
            drag_pill(ui, pointer, &what, accent);
        }
        if released {
            self.browser.drag_tag = None;
            self.browser.drag_tag_id = None;
            let Some(row) = self.browser.drop_item.take() else { return };
            // The selection the row is one of, folders among them, as the row's Tag menu
            // takes it ([#1254] review: a selected folder was left out of the drop).
            let group = self.browser.selected.iter().any(|s| s.key == row.key && s.kind == row.kind)
                && row.kind != drop::ItemKind::Heading;
            let items: Vec<String> = if group {
                self.browser
                    .selected
                    .iter()
                    .filter(|s| s.kind != drop::ItemKind::Heading)
                    .map(|s| s.key.clone())
                    .collect()
            } else {
                vec![row.key.clone()]
            };
            let mut error: Option<Status> = None;
            for item in &items {
                if let Err(e) =
                    self.projects.execute("library.tag", &json!({ "item": item, "tag": selector, "on": true }))
                    && error.is_none()
                {
                    error = Some(Status::Error(e.message().to_owned()));
                }
            }
            self.status = error.unwrap_or_else(|| {
                Status::Done(format!(
                    "Tagged {} item{} with {tag}",
                    items.len(),
                    if items.len() == 1 { "" } else { "s" }
                ))
            });
            self.browser.relist();
        }
    }

    /// Why dropping `items` on `target` is refused (#945): samples on a MIDI track, or MIDI files
    /// on an audio track, that holds clips. An empty track takes their kind instead.
    pub(super) fn refused_drop(&self, items: &[BrowserItem], target: &DropTarget) -> Option<String> {
        let track = match *target {
            DropTarget::Track(t)
            | DropTarget::Chain(t)
            | DropTarget::Lane { track: t, .. }
            | DropTarget::Slot { track: t, .. } => t,
            _ => return None,
        };
        let session = self.session()?;
        let t = session.project().track(track)?;
        let samples = items.iter().any(|i| i.kind == drop::ItemKind::Sample && !drop::is_stems(i));
        let midi = items.iter().any(|i| i.kind == crate::interaction::drop::ItemKind::Midi);
        let other = drop::incompatible_files(t.content, samples, midi);
        (other && !session.track_is_empty(track)).then(|| {
            let what = if samples && !t.content.audio { "audio" } else { "MIDI" };
            format!(
                "{} holds clips of another kind: drop the {what} on an empty track, or below the tracks",
                session.project().shown_track_name(track)
            )
        })
    }

    /// Whether `pointer` (in the main window's points) is over neither the main window nor the
    /// sample map's own window. No pointer is not taken for outside: the window keeps the pointer
    /// while a button is held, so it always knows where a drag is.
    pub(super) fn outside_suhina(&self, ctx: &egui::Context, pointer: Option<Pos2>) -> bool {
        let Some(pointer) = pointer else { return false };
        if ctx.content_rect().contains(pointer) {
            return false;
        }
        let main = ctx.input(|i| i.viewport().inner_rect).map_or(Pos2::ZERO, |r| r.min);
        let desktop = pointer + main.to_vec2();
        let over_map = self.sample_map.view.window
            && self.map_window.place.is_some_and(|[x, y, w, h]| {
                Rect::from_min_size(Pos2::new(x as f32, y as f32), Vec2::new(w as f32, h as f32 + 40.0))
                    .contains(desktop)
            });
        !over_map
    }

    /// While a device is carried from a chain or a strip's list: the label beside the pointer,
    /// Escape to stop, and on another track's column, header or lane when the button is let go
    /// the device moves there, or with Ctrl held is copied (#688). Over its own list it goes to the
    /// place under the pointer, moved or copied the same way. Every device of the track, when its
    /// list's heading was taken hold of.
    pub(super) fn device_drag(&mut self, ui: &Ui) {
        let Some((from, index)) = self.device_carry else { return };
        // The press that took hold of a picked device let the edit keys go: they stay its own, so
        // that after a drag refused or stopped Delete takes the device, never its track.
        let held = (from, detail_view::DeviceAt::at(index));
        if index == drop::WHOLE_CHAIN || self.device_picks().contains(&held) {
            self.device_focus = self.selected_device.as_ref().is_some_and(|(track, _)| *track == from);
        }
        let (released, escape, copy, pointer) = ui.input(|i| {
            (!i.pointer.primary_down(), i.key_pressed(Key::Escape), i.modifiers.command, i.pointer.latest_pos())
        });
        if escape {
            self.device_carry = None;
            ui.ctx().data_mut(|d| d.remove::<(TrackId, usize)>(Id::unique(drop::DEVICE_CARRYING)));
            return;
        }
        let target = match self.shown {
            View::Session => self.view.drop.as_ref().and_then(|p| p.target.clone()),
            View::Arrangement => self.arrangement.drop.as_ref().and_then(|p| p.target.clone()),
        };
        let to = match target {
            Some(
                DropTarget::Track(t)
                | DropTarget::Chain(t)
                | DropTarget::Lane { track: t, .. }
                | DropTarget::Slot { track: t, .. },
            ) => Some(t).filter(|t| *t != from),
            _ => None,
        };
        let session = self.session();
        let name = |track: TrackId| {
            if track == TrackId::MAIN {
                return "Main".to_string();
            }
            session.map_or_else(String::new, |s| s.project().shown_track_name(track))
        };
        // Several picked, and one of them taken hold of: they all go. By the list's heading, all it
        // lists, or its effects alone where no notes play.
        let whole = index == drop::WHOLE_CHAIN;
        // Over its own chain: the place under the pointer along it.
        let along = pointer
            .filter(|_| to.is_none())
            .and_then(|p| drop::device_slots_under(ui.ctx(), from, p).and_then(|list| list.place(p, index, copy)));
        let picks: Vec<detail_view::DeviceAt> = if whole {
            let goes = session.map(|s| match along {
                // A track holds one instrument, so a copy along the chain is of its effects.
                Some(_) => s.chain_effects(from),
                None => s.chain_that_goes(from, to.unwrap_or(from)),
            });
            goes.unwrap_or_default().into_iter().map(detail_view::DeviceAt::at).collect()
        } else {
            self.device_picks().into_iter().map(|(_, at)| at).collect()
        };
        // An instrument or MIDI effects stay behind: the label says so.
        let effects = whole
            && (to.is_some() || along.is_some())
            && session.is_some_and(|s| s.chain_that_goes(from, from).len() > picks.len());
        let many = whole
            || picks.len() > 1
                && self.selected_device.as_ref().is_some_and(|(track, _)| *track == from)
                && picks.contains(&detail_view::DeviceAt::at(index));
        let listed: Vec<serde_json::Value> = picks.iter().map(detail_view::DeviceAt::value).collect();
        let device = if many {
            let what = if effects { "effect" } else { "device" };
            format!("{} {what}{}", picks.len(), if picks.len() == 1 { "" } else { "s" })
        } else {
            session
                .and_then(|s| {
                    let p = s.project();
                    p.channel_of_track(from)?.devices.get(index).map(|d| d.name.clone())
                })
                .unwrap_or_default()
        };
        let nothing = (whole && picks.is_empty()).then_some(()).and_then(|()| match to {
            Some(to) => {
                Some(format!("{} has no effects for {}; an instrument goes on a MIDI track", name(from), name(to)))
            }
            None => along.map(|_| format!("{} has no effects to copy; a track holds one instrument", name(from))),
        });
        if !released {
            ui.ctx().data_mut(|d| d.insert_temp(Id::unique(drop::DEVICE_CARRYING), (from, index)));
            if let Some(pointer) = pointer {
                let text = match to {
                    Some(to) if nothing.is_some() => format!("No effects for {}", name(to)),
                    Some(to) if copy => format!("Copy {device} to {}", name(to)),
                    Some(to) => format!("Move {device} to {}", name(to)),
                    None if along.is_some() && nothing.is_some() => "No effects to copy".to_owned(),
                    None if along.is_some() && copy => format!("Copy {device} here"),
                    None => device.clone(),
                };
                let lands = to.is_some() || (along.is_some() && copy);
                drag_label(ui.ctx(), pointer, &text, lands && nothing.is_none());
            }
            return;
        }
        self.device_carry = None;
        ui.ctx().data_mut(|d| d.remove::<(TrackId, usize)>(Id::unique(drop::DEVICE_CARRYING)));
        self.view.drop = None;
        self.arrangement.drop = None;
        if let Some(to) = along {
            if let Some(nothing) = nothing {
                self.status = Status::Hint(nothing);
                return;
            }
            let together = many && picks.iter().all(detail_view::DeviceAt::top);
            if copy || together {
                let picks = if together { picks } else { vec![detail_view::DeviceAt::at(index)] };
                let listed: Vec<serde_json::Value> = picks.iter().map(detail_view::DeviceAt::value).collect();
                // They are picked where they went (`App::run`); refused (a second instrument), the
                // picks stay and the status bar says why.
                let params = json!({ "track": from.0, "devices": listed, "to": to, "copy": copy });
                self.run(&Action::new("device.moveMany", params));
                return;
            }
            self.run(&Action::new("device.move", json!({ "track": from.0, "device": index, "to": to })));
            return;
        }
        if let Some(to) = to {
            if let Some(nothing) = nothing {
                self.status = Status::Hint(nothing);
                return;
            }
            self.run(&if many {
                let params = json!({ "track": from.0, "devices": listed, "toTrack": to.0, "copy": copy });
                Action::new("device.moveMany", params)
            } else {
                let params = json!({ "track": from.0, "device": index, "toTrack": to.0, "copy": copy });
                Action::new("device.moveToTrack", params)
            });
            // They are picked where they went (`App::run`), and that track is selected and its chain
            // shown, so the edit keys and the editor opened next are theirs. Refused, the picks stay on
            // the track they are still on.
            if self.selected_device.as_ref().is_some_and(|(track, _)| *track == to) {
                self.select_tracks(vec![to]);
                self.detail_showing = detail_view::Showing::Devices;
            }
        }
    }

    /// Samples and MIDI files from the system over the window: the label beside the pointer while
    /// they hover, and the drop where the views say. Without a pointer position (an OS drag on a
    /// platform that does not report one) they go where Enter puts them.
    pub(super) fn system_drag(
        &mut self,
        ui: &Ui,
        items: Vec<BrowserItem>,
        dropped: bool,
        over_editor: bool,
        pointer: Option<Pos2>,
    ) {
        // A system drag can come back through the main window's drop target. Never
        // dispatch that event to the lane behind a native editor.
        if over_editor {
            self.system_separate = None;
            self.view.drop = None;
            self.arrangement.drop = None;
            return;
        }
        let target = pointer.and_then(|at| self.pointer_drop_target(ui, &items, Some(at), dropped));
        let separate = ui.input(|i| i.modifiers.command) != self.settings.drop_separate;
        let refused = self.show_drop_target(ui, pointer, &items, target.as_ref(), separate);
        if !dropped {
            self.system_separate = Some(separate);
            return;
        }
        // The drop does what the label said while the files hovered: on Windows the drag runs in
        // the system's own loop, and the window, given the focus by the drop, reads Ctrl afresh,
        // so eight files the label put on eight new tracks went onto one.
        let separate = self.system_separate.take().unwrap_or(separate);
        self.view.drop = None;
        self.arrangement.drop = None;
        if let Some(why) = refused {
            self.status = Status::Hint(why);
            return;
        }
        match (target, pointer) {
            _ if self.session().is_none() => self.status = Status::Hint("Open a project to add the files to".into()),
            (Some(target), _) => self.drop_items(&items, target, separate),
            (None, None) => self.add_to_selected(items),
            (None, Some(_)) => {
                self.status = Status::Hint("Drop samples and MIDI files on a slot, a lane or the empty area".into());
            }
        }
    }

    /// Whether the device at `device` on `track`'s chain is an Instrument (which can fit samples).
    fn is_instrument(&self, track: TrackId, device: usize) -> bool {
        self.session()
            .and_then(|s| s.project().channel_of_track(track).and_then(|ch| ch.devices.get(device)))
            .is_some_and(|d| matches!(&d.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "instrument"))
    }

    fn chain_role(&self, item: &BrowserItem) -> Option<PadItemRole> {
        if item.kind == drop::ItemKind::Preset
            && let Some(path) = item.path()
            && suhina_media::info::kind_of(&path) == Some(suhina_media::info::FileKind::PluginPreset)
        {
            return cached_file_role(&path, |path| {
                Some(if self.session()?.plugin_preset_is_instrument(path).ok()? {
                    PadItemRole::Instrument
                } else {
                    PadItemRole::Effect
                })
            });
        }
        pad_item_role(item)
    }

    // Show the nearest legal gap. The instrument command chooses its own fixed slot.
    fn chain_position(&self, track: TrackId, items: &[BrowserItem], slot: usize) -> Option<(usize, PadItemRole)> {
        let role = self.chain_role(items.first()?)?;
        if items[1..].iter().any(|item| self.chain_role(item) != Some(role)) {
            return None;
        }
        let session = self.session()?;
        let devices = &session.project().channel_of_track(track)?.devices;
        let midi = devices.iter().take_while(|device| model_midi_effect(device)).count();
        let position = match role {
            PadItemRole::Instrument => {
                if items.len() != 1 || !session.project().track(track)?.content.notes {
                    return None;
                }
                midi
            }
            PadItemRole::MidiEffect => slot.min(midi),
            PadItemRole::Effect => {
                slot.max(midi + usize::from(session.device_is_instrument(track, &[midi]).unwrap_or(false)))
            }
        };
        Some((position, role))
    }

    /// Only a drop on the actual device list chooses a position. Elsewhere (including a
    /// track header or an empty chain), keep the usual add-to-track behaviour.
    fn pointer_drop_target(
        &self,
        ui: &Ui,
        items: &[BrowserItem],
        pointer: Option<Pos2>,
        dropped: bool,
    ) -> Option<DropTarget> {
        // A file may have changed role since hover. Choose the final slot from its current contents.
        if dropped {
            FILE_PAD_ROLES.with(|cache| cache.borrow_mut().clear());
        }
        let target = self.drop_target(items, pointer)?;
        if let DropTarget::Chain(track) | DropTarget::Track(track) = target
            && items.iter().all(|item| item.kind.is_device())
            && let Some(pointer) = pointer
            && let Some(list) = drop::device_slots_under(ui.ctx(), track, pointer)
            && list.pass == ui.ctx().cumulative_pass_nr()
            && let Some(slot) = list.at(pointer)
            && let Some((position, role)) = self.chain_position(track, items, slot.max(list.host_floor.unwrap_or(0)))
        {
            let painter = ui.painter().with_clip_rect(list.area);
            let color = crate::kit::element::DROP_TARGET.attribute("kind", "insert").look().color();
            let stroke = egui::Stroke::new(2.0, color);
            let before = list.slots.iter().find(|(i, _)| *i == position);
            if let Some((_, rect)) = before.or_else(|| list.slots.last()) {
                if list.vertical {
                    let y = if before.is_some() { rect.top() } else { rect.bottom() };
                    painter.hline(list.area.x_range(), y, stroke);
                } else {
                    let x = if before.is_some() { rect.left() } else { rect.right() };
                    painter.vline(x, list.area.y_range(), stroke);
                }
            }
            if role != PadItemRole::Instrument {
                return Some(DropTarget::Insert { track, position });
            }
        }
        Some(target)
    }

    /// The target the views found under the pointer, or the detail area's track for devices.
    pub(super) fn drop_target(&self, items: &[BrowserItem], pointer: Option<Pos2>) -> Option<DropTarget> {
        if let Some(pointer) = pointer
            && !items.is_empty()
            && (items.iter().all(|i| i.kind == crate::interaction::drop::ItemKind::Sample)
                || (items.len() == 1 && items[0].kind.is_device()))
            && let Some(pad) = self.pad_drops.iter().find(|pad| pad.rect.contains(pointer))
        {
            return Some(DropTarget::Pad { track: pad.track, device: pad.device, pad: pad.pad });
        }
        if let Some(pointer) = pointer
            && items.len() == 1
            && items[0].kind == crate::interaction::drop::ItemKind::Sample
            && let Some((_, track, device)) = self.sample_drops.iter().find(|(area, _, _)| area.contains(pointer))
        {
            return Some(DropTarget::Sampler { track: *track, device: device.clone() });
        }
        // Several samples on an Instrument's waveform fit into one model instead.
        if let Some(pointer) = pointer
            && items.len() >= 2
            && items.iter().all(|i| i.kind == crate::interaction::drop::ItemKind::Sample)
            && let Some((_, track, device)) = self.sample_drops.iter().find(|(area, _, _)| area.contains(pointer))
            // The fit commands name an Instrument on the track itself, not one inside a group.
            && let [device] = device.as_slice()
            && self.is_instrument(*track, *device)
        {
            return Some(DropTarget::InstrumentFit { track: *track, device: *device });
        }
        let target = match self.shown {
            View::Session => self.view.drop.as_ref().and_then(|p| p.target.clone()),
            View::Arrangement => self.arrangement.drop.as_ref().and_then(|p| p.target.clone()),
        };
        match (target.clone(), pointer, self.detail_drop) {
            (Some(DropTarget::Track(track)), _, _) if items.iter().any(|item| item.kind.is_file_clip()) => {
                self.enter_target(items, Some(track))
            }
            (None, Some(pointer), Some((detail, track)))
                if detail.contains(pointer)
                    && items.iter().any(|i| i.kind.is_device() || i.kind == drop::ItemKind::Sample) =>
            {
                Some(DropTarget::Chain(track))
            }
            _ => target,
        }
    }

    /// Browser and system drags use the same refusal for the cursor, the label
    /// and the release. A positionless system drop follows Enter instead.
    fn show_drop_target(
        &self,
        ui: &Ui,
        pointer: Option<Pos2>,
        items: &[BrowserItem],
        target: Option<&DropTarget>,
        separate: bool,
    ) -> Option<String> {
        let pointer = pointer?;
        if let Some(why) = target.and_then(|t| self.refused_drop(items, t)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
            drag_pill(ui, pointer, &why, false);
            return Some(why);
        }
        let plan = target.and_then(|t| self.plan_drop(items, t.clone(), separate));
        let label = plan.map(|p| p.label);
        let refused = if label.is_none() { target.and_then(|t| self.drop_refusal_label(items, t)) } else { None };
        let text = label.clone().or(refused).unwrap_or_else(|| match items {
            [one] => one.name.clone(),
            many => format!("{} items", many.len()),
        });
        drag_pill(ui, pointer, &text, label.is_some());
        None
    }

    /// Why a drop on `target` would change nothing, when the target itself refuses it.
    pub(super) fn drop_refusal_label(&self, items: &[BrowserItem], target: &DropTarget) -> Option<String> {
        let DropTarget::Pad { track, device, pad } = *target else { return None };
        if items.len() != 1 {
            let what =
                if items.iter().all(|item| item.kind == drop::ItemKind::Sample) { "one sample" } else { "one item" };
            return Some(format!("Drop {what} on Pad {}", pad + 1));
        }
        let item = &items[0];
        let role = pad_item_role(item);
        let session = self.session()?;
        let project = session.project();
        let channel =
            project.track(track).and_then(|t| t.channel).and_then(|id| project.channels.iter().find(|c| c.id == id))?;
        let branch = suhina_engine::model::device_at(&channel.devices, &[device])
            .and_then(suhina_engine::model::Device::as_group)
            .filter(|group| group.drum_kit)
            .and_then(|group| group.branches.get(pad))?;
        match role? {
            PadItemRole::Instrument => (!branch.devices.is_empty() && !branch.is_unused_pad(pad))
                .then(|| format!("Pad {} has a configured chain; clear it first", pad + 1)),
            PadItemRole::MidiEffect => {
                let slot = pad_instrument_slot(branch);
                if branch.devices.is_empty()
                    || !session.device_is_instrument(track, &[device, pad, slot]).unwrap_or(false)
                {
                    Some(format!("Add an instrument to Pad {} before a MIDI effect", pad + 1))
                } else {
                    None
                }
            }
            PadItemRole::Effect => {
                let slot = pad_instrument_slot(branch);
                if branch.devices.is_empty() {
                    Some(format!("Add an instrument to Pad {} before an effect", pad + 1))
                } else if !session.device_is_instrument(track, &[device, pad, slot]).unwrap_or(false) {
                    Some(format!("Pad {} has no instrument for an effect", pad + 1))
                } else {
                    None
                }
            }
        }
    }

    /// Whether a clip is dragged or carried, so that hovering over the other view's name
    /// switches the view: a carry, a clip dragged (or a press held on it) in the Arrangement
    /// view, or a press held on a slot's clip, whose carry may start at the switch. A press that
    /// is no longer down carries nothing, so a stale record does not switch the view. The
    /// control bar and a themed toolbar both ask here. A press or drag whose clip was deleted
    /// while it was held carries nothing either, so it switches nothing.
    pub(super) fn carrying_clip(&self, ctx: &egui::Context) -> bool {
        let pressing_slot = ctx.input(|i| i.pointer.primary_down())
            && self.view.pressed_slot.is_some_and(|(track, scene)| self.slot_clip_name(track, scene).is_some());
        let dragging = self.arrangement.dragged_clip().is_some_and(|(_, id)| self.arrangement_clip_exists(id));
        self.carry.is_some() || dragging || pressing_slot
    }

    /// The name of the clip in slot `scene` of `track`'s column, when the slot holds one.
    fn slot_clip_name(&self, track: TrackId, scene: usize) -> Option<String> {
        let p = self.session()?.project();
        let column = p.launcher.columns.iter().find(|c| c.track == track)?;
        let clip = column.slots.get(scene)?.clip.as_ref()?;
        p.content(clip.content).map(|c| c.name.clone())
    }

    /// Whether the clip `id` is still in the project: an arrangement clip can be deleted while
    /// a press or a drag is held on it.
    fn arrangement_clip_exists(&self, id: ClipId) -> bool {
        self.session().is_some_and(|s| s.project().clip(id).is_some())
    }

    /// Switches to `hovered`, the view whose name a dragged or carried clip is over, once it has
    /// stayed there for [`SWITCH_HOVER`].
    pub(super) fn hover_switch(&mut self, ctx: &egui::Context, hovered: Option<View>) {
        let Some(view) = hovered else {
            self.switch_hover = None;
            return;
        };
        let now = ctx.input(|i| i.time);
        let since = match self.switch_hover {
            Some((v, since)) if v == view => since,
            _ => {
                self.switch_hover = Some((view, now));
                now
            }
        };
        if now - since < SWITCH_HOVER {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(SWITCH_HOVER / 4.0));
            return;
        }
        self.switch_hover = None;
        self.shown = view;
        self.close_large_map();
    }

    /// Turns a live clip drag — or a press held on a clip before the drag was decided — into a
    /// carry, when the view shown has switched away from the drag's own: Tab, the mapping mode,
    /// the View menu, or the hover over the other view's name
    /// (`docs/spec/ui-session-view.md` › Between the views). The dragged clip's widget is no
    /// longer drawn in the view shown now, so the drag goes on as a carry. Runs before the
    /// drop probe reads the carry, so the switch's first frame probes with it.
    pub(super) fn begin_clip_carry(&mut self, ctx: &egui::Context) {
        // A press that is no longer held, and was not let go this frame, carries nothing: its
        // record dies here, even when the clip or slot it was held on went away (scrolled out)
        // before the release, so its widget could not clear its own. A live drag ends by its
        // own paths and is untouched. Through the frame of the release the record lives on, so
        // a let-go on the view switch's own frame — Tab and the release in one — still finds
        // its target under the pointer. A new press clears as well: when a press follows an
        // old one with no frame of no button down between, the old record would sit through
        // both and be carried by the new press.
        let (new_press, press_held) = ctx.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Primary),
                i.pointer.primary_down() || i.pointer.button_released(egui::PointerButton::Primary),
            )
        });
        if new_press || !press_held {
            self.arrangement.clear_pressed_clip();
            self.view.pressed_slot = None;
        }
        let mut from_slot = self.view.slot_drag.take();
        if from_slot.is_none() && self.shown == View::Arrangement {
            // A press held on a slot's clip when the view switched away from the Launcher
            // view — Tab, before the drag was even decided — carries it the same way.
            from_slot = self.view.pressed_slot.take();
        }
        if let Some((track, scene)) = from_slot
            && let Some(name) = self.slot_clip_name(track, scene)
        {
            // A clip sought in the slot carries under its name, as a drag does. One that is
            // there no more — deleted while the press was held — makes no carry: the release
            // would report the empty slot, so there is nothing to let go of.
            ctx.stop_dragging();
            self.carry = Some(Carry { from: CarryFrom::Slot { track, scene }, name });
        }
        if self.carry.is_none()
            && self.shown == View::Session
            && let Some((track, id)) = self.arrangement.dragged_clip()
        {
            // A clip deleted while its press or drag was held makes no carry: its release
            // would copy a clip that is not there. The drag lets go with it.
            if !self.arrangement_clip_exists(id) {
                self.arrangement.cancel_clip_drag();
                ctx.stop_dragging();
                return;
            }
            let name = self
                .timeline
                .as_ref()
                .and_then(|(_, _, t)| t.lanes.iter().find(|l| l.track == track))
                .and_then(|l| l.clips.iter().find(|c| c.id == id))
                .map(|c| c.name.clone())
                .unwrap_or_default();
            self.arrangement.cancel_clip_drag();
            ctx.stop_dragging();
            self.switch_hover = None;
            self.carry = Some(Carry { from: CarryFrom::Arrangement { track, clip: id }, name });
        }
    }

    /// While a clip is carried between the views: the label beside the pointer, Escape to stop,
    /// and on release a copy of it in the slot or on the lane under the pointer
    /// (`docs/spec/ui-session-view.md` › Between the views). A clip slot's drag or a press held
    /// on a clip starts one, in `begin_clip_carry`.
    pub(super) fn carry_clip(&mut self, ui: &Ui) {
        let carry = self.carry.clone();
        // Ctrl (Cmd on macOS) held at the drop: a copy, as the keymap's rule has it.
        let copy = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        let Some(carry) = carry else { return };
        let (released, escape, pointer) =
            ui.input(|i| (!i.pointer.primary_down(), i.key_pressed(Key::Escape), i.pointer.latest_pos()));
        let target = match self.shown {
            View::Session => self.view.drop.as_ref().and_then(|p| p.target.clone()),
            View::Arrangement => self.arrangement.drop.as_ref().and_then(|p| p.target.clone()),
        };
        if escape || released {
            self.carry = None;
            self.switch_hover = None;
            self.view.drop = None;
            self.arrangement.drop = None;
            if released && !escape {
                match target {
                    Some(target) => self.drop_carried(&carry, target, copy),
                    None => self.status = Status::Hint("Drop a clip on a clip slot or a track's lane".into()),
                }
            }
            return;
        }
        let label = target.and_then(|t| self.carry_label(&carry, t, copy));
        if let Some(pointer) = pointer {
            let name = if carry.name.is_empty() { "clip" } else { carry.name.as_str() };
            drag_label(ui.ctx(), pointer, label.as_deref().unwrap_or(name), label.is_some());
        }
    }

    /// What the label beside a carried clip says over `target`, or `None` where it cannot land.
    /// `copy`: Ctrl is held — a slot-to-slot drag says Copy instead of its move or swap.
    pub(super) fn carry_label(&self, carry: &Carry, target: DropTarget, copy: bool) -> Option<String> {
        let project = self.session()?.project();
        let name = |t: TrackId| project.track(t).map_or_else(String::new, |x| x.name.clone());
        let clip = if carry.name.is_empty() { "clip" } else { carry.name.as_str() };
        match target {
            DropTarget::Slot { track, scene } => {
                if carry.from == (CarryFrom::Slot { track, scene }) {
                    return None;
                }
                // A slot-to-slot drag moves the clip, swapping with a target's clip — Ctrl
                // copies instead, as the cross-view drags do. The occupancy decides Move or
                // Swap: an occupied slot's clip may have no name, and the swap is still a swap.
                let (target_occupied, target_clip) = project
                    .launcher
                    .columns
                    .iter()
                    .find(|c| c.track == track)
                    .and_then(|c| c.slots.get(scene))
                    .map(|s| {
                        (
                            s.clip.is_some(),
                            s.clip
                                .as_ref()
                                .and_then(|placed| project.content(placed.content))
                                .map(|c| c.name.clone())
                                .unwrap_or_default(),
                        )
                    })
                    .unwrap_or((false, String::new()));
                match (copy, target_occupied) {
                    (false, false) => Some(format!("Move {clip} to {}, scene {}", name(track), scene + 1)),
                    (false, true) => {
                        let theirs = if target_clip.is_empty() { "clip" } else { target_clip.as_str() };
                        Some(format!("Swap {clip} and {theirs} in {}, scene {}", name(track), scene + 1))
                    }
                    (true, _) => Some(format!("Copy {clip} to {}, scene {}", name(track), scene + 1)),
                }
            }
            DropTarget::Lane { track, beat } => {
                let bar = self.session().map_or(0, |s| s.project().transport.meter().position(beat.max(0.0)).bar);
                let bar = u64::from(bar) + 1;
                Some(format!("Copy {clip} to {}, bar {bar}", name(track)))
            }
            _ => None,
        }
    }

    /// The carried clip's display name: "clip" when it has none.
    pub(super) fn carry_name(&self, carry: &Carry) -> String {
        if carry.name.is_empty() { "clip".into() } else { carry.name.clone() }
    }

    /// A track's name, or its id when the project has none by that id.
    pub(super) fn track_name(&self, track: TrackId) -> String {
        if track == TrackId::MAIN {
            return "Main".to_string();
        }
        self.session()
            .and_then(|s| s.project().track(track).map(|_| s.project().shown_track_name(track)))
            .unwrap_or_else(|| track.0.to_string())
    }

    /// Beats in a bar of the shown project, 4 when it has no usable time signature.
    pub(super) fn bar_beats(&self) -> f64 {
        self.session().map_or(4.0, |s| {
            let ts = s.project().transport.time_signature;
            if ts.denominator == 0 { 4.0 } else { f64::from(ts.numerator.max(1)) * 4.0 / f64::from(ts.denominator) }
        })
    }

    /// Puts a copy of the carried clip on `target`: `clip.copy` from where it came, then
    /// `clip.paste` there, the same commands as Ctrl+C and Ctrl+V; the paste is one undo step.
    pub(super) fn drop_carried(&mut self, carry: &Carry, target: DropTarget, copy: bool) {
        // A slot-to-slot drop moves the clip: one undo step, an occupied target's clip swaps
        // into the source's slot (nothing lost). Ctrl: a copy, as the cross-view drags are.
        if let (CarryFrom::Slot { track, scene }, DropTarget::Slot { track: to_track, scene: to_scene }) =
            (&carry.from, &target)
        {
            if track == to_track && scene == to_scene {
                return;
            }
            // One of several slots selected: the whole block goes, the clip carried landing where
            // it was dropped, moved or with Ctrl copied, in one undo step (#1317).
            let block = self.view.picked_slots();
            if block.len() > 1 && block.contains(&(*track, *scene)) {
                let slots: Vec<serde_json::Value> =
                    block.iter().map(|(t, s)| json!({ "track": t.0, "scene": s })).collect();
                let mut params = json!({
                    "track": track.0, "scene": scene, "slots": slots,
                    "toTrack": to_track.0, "toScene": to_scene, "copy": copy,
                });
                self.view.add_slot_columns(&mut params);
                let Ok(session) = self.projects.session_mut(None) else { return };
                match session.execute("clip.moveSlot", &params) {
                    Ok(result) => {
                        self.revision += 1;
                        // The clips it moved, not the slots: empty ones in the block move nothing.
                        let verb = if copy { "Copied" } else { "Moved" };
                        let count = result[if copy { "copied" } else { "moved" }].as_u64().unwrap_or(0);
                        self.status = Status::Done(format!("{verb} {count} clips"));
                        // The block is selected where it landed, counted as the command counted it.
                        let order = self.view.slot_columns().to_vec();
                        let place = |t: TrackId| order.iter().position(|x| *x == t).and_then(|i| i64::try_from(i).ok());
                        let shift = |a: i64, b: usize, c: usize| -> Option<i64> {
                            Some(a + i64::try_from(b).ok()? - i64::try_from(c).ok()?)
                        };
                        let moved: Vec<(TrackId, usize)> = block
                            .iter()
                            .filter_map(|(t, s)| {
                                let across = place(*to_track)? - place(*track)?;
                                let at = usize::try_from(place(*t)? + across).ok()?;
                                let row = usize::try_from(shift(i64::try_from(*s).ok()?, *to_scene, *scene)?).ok()?;
                                Some((*order.get(at)?, row))
                            })
                            .collect();
                        self.view.select_slot(*to_track, *to_scene);
                        if moved.len() > 1 {
                            self.view.selected_slots = moved;
                        }
                    }
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
                return;
            }
            if !copy {
                let Ok(session) = self.projects.session_mut(None) else { return };
                match session.execute(
                    "clip.moveSlot",
                    &json!({
                        "track": track.0,
                        "scene": scene,
                        "toTrack": to_track.0,
                        "toScene": to_scene,
                    }),
                ) {
                    Ok(out) => {
                        // The command ran under this call, not under `run`: the revision bump
                        // is explicit, so the views rebuild with the moved clip.
                        self.revision += 1;
                        let verb = if out["swapped"].as_bool().unwrap_or(false) { "Swapped" } else { "Moved" };
                        let label = format!(
                            "{verb} {} to {}, scene {}",
                            self.carry_name(carry),
                            self.track_name(*to_track),
                            to_scene + 1
                        );
                        self.status = Status::Done(label);
                    }
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
                return;
            }
        }
        let copy = match carry.from {
            CarryFrom::Arrangement { clip, .. } => json!({ "clips": [{ "clip": clip.0 }] }),
            CarryFrom::Slot { track, scene } => json!({ "track": track.0, "scene": scene }),
        };
        let mut paste = match target {
            DropTarget::Slot { track, scene } => {
                if carry.from == (CarryFrom::Slot { track, scene }) {
                    return;
                }
                json!({ "track": track.0, "scene": scene })
            }
            DropTarget::Lane { track, beat } => json!({ "track": track.0, "start": beat }),
            _ => return,
        };
        let Ok(session) = self.projects.session_mut(None) else { return };
        if let Err(e) = session.execute("clip.copy", &copy) {
            self.status = Status::Error(e.message().to_owned());
            return;
        }
        // On a lane the copy follows the stacking setting for its kind, as a moved clip does.
        let audio = session.copied_clip_is_audio();
        if paste.get("start").is_some() && audio.is_some_and(|audio| self.stacks(audio)) {
            paste["stack"] = json!(true);
        }
        self.status = Status::Hint(String::new());
        self.run(&Action::new("clip.paste", paste));
        if !matches!(self.status, Status::Error(_)) {
            let label = self.carry_label(carry, target, true).unwrap_or_default();
            self.status = Status::Done(label.replacen("Copy", "Copied", 1));
        }
    }

    pub(super) fn plan_drop(
        &self,
        items: &[BrowserItem],
        target: DropTarget,
        separate: bool,
    ) -> Option<drop::DropPlan> {
        let project = self.session()?.project();
        if let DropTarget::Pad { track, device, pad } = target {
            if items.is_empty() {
                return None;
            }
            if items.iter().all(|i| i.kind == drop::ItemKind::Sample) {
                // While a temporary replacement is open on this pad, a dropped sample previews
                // as the replacement candidate instead of committing an edit (#1900).
                if let Some(replacement) = self.session().and_then(Session::sample_replacement)
                    && replacement.track == track
                    && replacement.pad == pad
                    && let Some(channel) = project
                        .track(track)
                        .and_then(|t| t.channel)
                        .and_then(|id| project.channels.iter().find(|c| c.id == id))
                    && suhina_engine::model::device_at(&channel.devices, &[device])
                        .is_some_and(|kit| kit.id == replacement.kit)
                    && let Some(path) = items[0].path()
                {
                    return Some(drop::DropPlan {
                        commands: vec![(
                            "pad.previewSample",
                            json!({
                                "track": track.0,
                                "device": device,
                                "pad": pad,
                                "path": path.display().to_string(),
                                "token": replacement.token,
                            }),
                        )],
                        samples: vec![path],
                        label: format!("Preview {} on Pad {}", items[0].name, pad + 1),
                    });
                }
                let channel = project
                    .track(track)
                    .and_then(|t| t.channel)
                    .and_then(|id| project.channels.iter().find(|c| c.id == id))?;
                let group = suhina_engine::model::device_at(&channel.devices, &[device])?.as_group()?;
                // A map drag can carry a selection: the samples fill the pads from this one on.
                let mut commands = Vec::new();
                let mut samples = Vec::new();
                let mut last_pad = pad;
                for (offset, sample) in items.iter().enumerate() {
                    let at = pad + offset;
                    let Some(branch) = group.branches.get(at) else { break };
                    let Some(sample_path) = sample.path() else { break };
                    // A pad holding another instrument keeps it; a Sampler or an empty pad takes
                    // the sample in one command, so an empty-pad drop is one undo step.
                    let slot = pad_instrument_slot(branch);
                    if branch.devices.get(slot).is_some_and(
                        |first| !matches!(&first.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "sampler"),
                    ) {
                        break;
                    }
                    commands.push((
                        "pad.loadSample",
                        json!({
                            "track": track.0,
                            "device": device,
                            "pad": at,
                            "path": sample_path.display().to_string(),
                        }),
                    ));
                    samples.push(sample_path);
                    last_pad = at;
                }
                if samples.is_empty() {
                    return None;
                }
                let label = if samples.len() == 1 {
                    format!("Load a sample on Pad {}", pad + 1)
                } else {
                    format!("Load {} samples on pads {}–{}", samples.len(), pad + 1, last_pad + 1)
                };
                return Some(drop::DropPlan { commands, samples, label });
            }
            if items.len() != 1 || !items[0].kind.is_device() {
                return None;
            }
            let item = &items[0];
            let role = pad_item_role(item)?;
            let channel = project
                .track(track)
                .and_then(|t| t.channel)
                .and_then(|id| project.channels.iter().find(|c| c.id == id))?;
            let group = suhina_engine::model::device_at(&channel.devices, &[device])?.as_group()?;
            if !group.drum_kit {
                return None;
            }
            let branch = group.branches.get(pad)?;
            let (id, mut params) = pad_device_command(item)?;
            match role {
                PadItemRole::Instrument => {
                    if !branch.devices.is_empty() && !branch.is_unused_pad(pad) {
                        return None;
                    }
                    params["track"] = json!(track.0);
                    params["position"] = json!(format!("{device}/{pad}/0"));
                    let label = if branch.devices.is_empty() {
                        format!("Insert {} on Pad {}", item.name, pad + 1)
                    } else {
                        format!("Replace Sampler on Pad {} with {}", pad + 1, item.name)
                    };
                    return Some(drop::DropPlan { commands: vec![(id, params)], samples: Vec::new(), label });
                }
                PadItemRole::MidiEffect => {
                    let slot = pad_instrument_slot(branch);
                    if branch.devices.is_empty()
                        || !self.session()?.device_is_instrument(track, &[device, pad, slot]).unwrap_or(false)
                    {
                        return None;
                    }
                    params["track"] = json!(track.0);
                    params["position"] = json!(format!("{device}/{pad}/{slot}"));
                    let label = format!("Add {} to Pad {}", item.name, pad + 1);
                    return Some(drop::DropPlan { commands: vec![(id, params)], samples: Vec::new(), label });
                }
                PadItemRole::Effect => {
                    let slot = pad_instrument_slot(branch);
                    if branch.devices.is_empty()
                        || !self.session()?.device_is_instrument(track, &[device, pad, slot]).unwrap_or(false)
                    {
                        return None;
                    }
                    params["track"] = json!(track.0);
                    params["position"] = json!(format!("{device}/{pad}/{}", branch.devices.len()));
                    let label = format!("Add {} to Pad {}", item.name, pad + 1);
                    return Some(drop::DropPlan { commands: vec![(id, params)], samples: Vec::new(), label });
                }
            }
        }
        let name = |track| self.track_name(track);
        if let [sample] = items
            && sample.kind == drop::ItemKind::Sample
            && sample.path().is_some_and(|path| !suhina_media::stems::is_stems_path(&path))
            // Only on the track's devices (the detail area): on its lane, header or slot the sample
            // is a clip, and an empty MIDI track becomes an audio track for it (#945).
            && let DropTarget::Chain(track_id) = target
            && let Some(track) = project.track(track_id)
            && track.content.notes
            && !track.content.audio
            && let Some(channel) = project.channels.iter().find(|c| Some(c.id) == track.channel)
            && channel.devices.is_empty()
        {
            let mut plan = drop::plan(
                items,
                DropTarget::Sampler { track: track_id, device: vec![0] },
                separate,
                self.settings.warp_mode.param(),
                false,
                &name,
            )?;
            plan.commands.insert(0, ("device.add", json!({"track":track_id.0,"id":"sampler"})));
            plan.label = format!("Add Sampler to {}", name(track_id));
            return Some(plan);
        }
        let stack = self.settings.sample_stacking || self.settings.midi_stacking;
        let stems_label = if !items.is_empty() && items.iter().all(drop::is_stems) {
            let groups = if items.len() == 1 { "a group".to_string() } else { format!("{} groups", items.len()) };
            match &target {
                DropTarget::Lane { track, .. } | DropTarget::Slot { track, .. } => {
                    let group = project
                        .channel_of_track(*track)
                        .is_some_and(|c| c.role == suhina_engine::model::ChannelRole::Submix);
                    let place = if group { "in" } else { "after" };
                    Some(format!("Add {groups} {place} {}", name(*track)))
                }
                DropTarget::NewTracks { .. } => Some(format!("Add {groups}")),
                _ => None,
            }
        } else {
            None
        };
        let mut plan = drop::plan(items, target, separate, self.settings.warp_mode.param(), stack, &name)?;
        if let Some(label) = stems_label {
            plan.label = label;
        }
        plan.samples.sort();
        plan.samples.dedup();
        Some(plan)
    }

    /// The plan for a drop that is actually happening, with a kit preset's pad samples handed
    /// to the decoder. [`App::show_drop_target`] uses [`App::plan_drop`] alone. Hovering must not read
    /// and parse a preset, nor check its files on the window thread.
    pub(super) fn plan_drop_with_resources(
        &self,
        items: &[BrowserItem],
        target: DropTarget,
        separate: bool,
    ) -> Option<drop::DropPlan> {
        let mut plan = self.plan_drop(items, target, separate)?;
        for (id, params) in &plan.commands {
            if !matches!(*id, "device.add" | "track.add") {
                continue;
            }
            let Some(preset) = params.get("preset").and_then(serde_json::Value::as_str) else { continue };
            if let Ok(samples) = suhina_session::group_preset_sample_files(Path::new(preset)) {
                plan.samples.extend(samples);
            }
        }
        plan.samples.sort();
        plan.samples.dedup();
        Some(plan)
    }

    /// The targets a pending drop must still find when its samples finish decoding. A pad drag
    /// can fill several consecutive pads, each from one command; an empty pad or a pad's
    /// Sampler is pinned by its device id, and the kit by its own.
    pub(super) fn drop_guards(&self, target: &DropTarget, plan: &drop::DropPlan) -> Vec<DropGuard> {
        let Some(project) = self.session().map(Session::project) else { return Vec::new() };
        match target {
            DropTarget::Pad { track, device, pad } => {
                let mut pads = Vec::new();
                for (id, params) in &plan.commands {
                    if *id == "pad.loadSample" {
                        if let Some(pad) =
                            params.get("pad").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok())
                        {
                            pads.push(pad);
                        }
                        continue;
                    }
                    if !matches!(*id, "device.add" | "device.setParams" | "device.loadSample") {
                        continue;
                    }
                    let path = params.get("device").or_else(|| params.get("position")).and_then(Value::as_str);
                    let Some(parts) = path
                        .and_then(|path| path.split('/').map(str::parse::<usize>).collect::<Result<Vec<_>, _>>().ok())
                    else {
                        continue;
                    };
                    if parts.len() == 3 && parts[0] == *device {
                        pads.push(parts[1]);
                    }
                }
                if pads.is_empty() {
                    pads.push(*pad);
                }
                pads.sort_unstable();
                pads.dedup();
                pads.into_iter().filter_map(|pad| DropGuard::pad(project, *track, *device, pad)).collect()
            }
            DropTarget::Sampler { track, device } => DropGuard::sampler(project, *track, device).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// A file-backed device dropped from the browser starts on the file its folder lists first
    /// ([docs/spec/nam-amp-and-cab.md]): the plan's plain device adds and their `track.add`
    /// twin on empty space gain that file, in the same command one undo step takes back. A
    /// stock preset that names one brings its own; a stock preset (or a user's preset file)
    /// that names none keeps the device — without a file when its values carry none — and an
    /// .sd or plug-in row stands.
    fn default_the_files(&mut self, plan: &mut drop::DropPlan) {
        for (command, params) in plan.commands.iter_mut() {
            // A stock preset decides its own start ([ADR 0036] › a preset may name a file):
            // one that names one brings it; one that names none — the trims — starts on the
            // same first file a plain device does, its values beside ([ADR 0014] › the
            // loader: a preset is values, the file the device runs is its state).
            if let Some(stock_key) = params.get("stock").and_then(Value::as_str) {
                let names_a_file =
                    suhina_device_registry::stock_preset(stock_key).is_none_or(|stock| stock.preset.file.is_some());
                if names_a_file {
                    continue;
                }
                if params["file"].as_str().is_none()
                    && let Some(file) = self.device_default_file(stock_key.split_once('/').map_or("", |(id, _)| id))
                {
                    params["file"] = json!(file);
                }
                continue;
            }
            if params.get("preset").is_some()
                || params.get("file").is_some()
                || params.get("path").is_some()
                || params.get("sd").is_some()
            {
                continue;
            }
            let key = match *command {
                "device.add" => "id",
                "track.add" => "device",
                _ => continue,
            };
            let Some(id) = params.get(key).and_then(Value::as_str) else { continue };
            if let Some(file) = self.device_default_file(id) {
                params["file"] = json!(file);
            }
        }
    }

    /// Runs a drop: decodes its samples on another thread first, so the window never waits,
    /// then runs its commands (ADR 0011).
    pub(super) fn drop_items(&mut self, items: &[BrowserItem], target: DropTarget, separate: bool) {
        let guard_target = target.clone();
        let Some(mut plan) = self.plan_drop_with_resources(items, target.clone(), separate) else {
            self.status =
                Status::Hint(self.drop_refusal_label(items, &target).unwrap_or_else(|| "Nothing to add there".into()));
            return;
        };
        let guards = self.drop_guards(&guard_target, &plan);
        self.default_the_files(&mut plan);
        self.decode_then_run_guarded(plan.samples, plan.commands, guards, None);
    }

    /// Relinks missing files (`project.relinkFiles`), their audio decoded on another thread first.
    pub(super) fn relink(&mut self, files: Vec<(String, PathBuf)>) {
        let names: Vec<String> = files.iter().map(|(f, _)| f.clone()).collect();
        let to: Vec<String> = files.iter().map(|(_, p)| p.display().to_string()).collect();
        let samples = files.into_iter().map(|(_, p)| p).collect();
        self.decode_then_run(samples, vec![("project.relinkFiles", json!({ "files": names, "to": to }))]);
    }

    /// Decodes `samples` on another thread, so the window never waits, then runs `commands`
    /// with them at hand (ADR 0011).
    pub(super) fn decode_then_run(&mut self, samples: Vec<PathBuf>, commands: Vec<(&'static str, serde_json::Value)>) {
        self.decode_then_run_guarded(samples, commands, Vec::new(), None);
    }

    pub(super) fn decode_then_run_guarded(
        &mut self,
        samples: Vec<PathBuf>,
        commands: Vec<(&'static str, serde_json::Value)>,
        guards: Vec<DropGuard>,
        quick_add: Option<QuickAddDrop>,
    ) {
        if samples.is_empty() {
            let _ = self.run_drop(commands);
            return;
        }
        // Never replace a receiver: even a result already sent still owns its commands.
        if let Some(pending) = &mut self.pending_drop {
            let retry = if quick_add.is_some() {
                "Quick add skipped. Try adding it again."
            } else if commands.iter().any(|(id, _)| *id == "project.relinkFiles") {
                "Relink skipped. Try relinking the files again."
            } else if commands.iter().any(|(id, _)| *id == "clip.addFiles") {
                "Files not added. Try adding them again."
            } else {
                "Drop skipped. Drop these files again."
            };
            pending.retry = Some(retry);
            self.status = Status::Hint(format!("Still reading the previous samples. {retry}"));
            return;
        }
        let (send, decoded) = std::sync::mpsc::channel();
        let count = samples.len();
        let started = std::thread::Builder::new().name("suhina-drop".into()).spawn(move || {
            // A Stems file gives every audio track, each under its stream number.
            let done: Vec<_> = samples
                .into_iter()
                .flat_map(|path| {
                    let decoded: Vec<(Option<u16>, suhina_media::AudioData)> =
                        if suhina_media::stems::is_stems_path(&path) {
                            suhina_media::stems::decode_streams(&path)
                                .map(|all| all.into_iter().zip(0u16..).map(|(d, n)| (Some(n), d)).collect())
                                .unwrap_or_default()
                        } else {
                            suhina_media::decode_file(&path).map(|d| vec![(None, d)]).unwrap_or_default()
                        };
                    decoded.into_iter().map(move |(stream, data)| {
                        let data = std::sync::Arc::new(data);
                        let peaks = crate::kit::waveform::peaks(&data);
                        (path.clone(), stream, data, peaks)
                    })
                })
                .collect();
            let _ = send.send(done);
        });
        match started {
            Ok(_) => {
                self.status = Status::Hint(format!("Reading {count} sample{}", if count == 1 { "" } else { "s" }));
                self.pending_drop = Some(PendingDrop {
                    project: self.projects.active(),
                    commands,
                    guards,
                    quick_add,
                    decoded,
                    retry: None,
                });
            }
            Err(_) => self.status = Status::Error("could not start the sample decoder".into()),
        }
    }

    /// Picks up the samples of a drop once they are decoded and runs its commands.
    pub(super) fn poll_drop(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_drop else { return };
        if pending.project != self.projects.active() {
            self.pending_drop = None;
            self.status = Status::Hint("Sample drop cancelled after switching projects".into());
            return;
        }
        if !pending.guards.iter().all(|guard| self.session().is_some_and(|s| guard.holds(s.project()))) {
            self.pending_drop = None;
            self.status = Status::Hint("The drop target changed; nothing was added".into());
            return;
        }
        match pending.decoded.try_recv() {
            Ok(decoded) => {
                let Some(pending) = self.pending_drop.take() else { return };
                if pending.commands.iter().any(|(id, params)| {
                    matches!(*id, "device.loadSample" | "pad.loadSample" | "pad.previewSample")
                        && !decoded.iter().any(|(path, _, data, _)| {
                            params["path"].as_str().is_some_and(|p| Path::new(p) == path)
                                && data.frames() >= 2
                                && (1..=32).contains(&data.channels)
                                && (1000..=384000).contains(&data.sample_rate)
                        })
                }) {
                    self.status = Status::Error("sample could not be decoded; the track was left unchanged".into());
                    return;
                }
                let mut waveforms = (*self.waveforms).clone();
                if let Ok(session) = self.projects.session_mut(None) {
                    for (path, stream, data, peaks) in decoded {
                        let key = std::path::absolute(&path).unwrap_or(path.clone()).display().to_string();
                        let key = match stream {
                            Some(n) => {
                                session.provide_stream(&path, n, data);
                                suhina_engine::model::stream_key(&key, n)
                            }
                            None => {
                                session.provide_audio(&path, data);
                                key
                            }
                        };
                        waveforms.insert(key, std::sync::Arc::new(peaks));
                    }
                }
                self.waveforms = std::sync::Arc::new(waveforms);
                let quick_add = pending.quick_add;
                if let Some(result) = self.run_drop(pending.commands)
                    && let Some(quick) = quick_add
                {
                    self.finish_quick_add(&quick.name, quick.track, &result);
                }
                if let Some(retry) = pending.retry {
                    let (Status::Hint(text) | Status::Done(text) | Status::Error(text)) = &mut self.status;
                    text.push_str(" · ");
                    text.push_str(retry);
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(30))
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pending_drop = None;
                self.status = Status::Error("reading the samples stopped".into());
            }
        }
    }

    /// Runs a drop's commands through the open projects, so what was added becomes recent.
    /// Returns the last command's result when every command succeeded.
    pub(super) fn run_drop(&mut self, commands: Vec<(&'static str, serde_json::Value)>) -> Option<Value> {
        let mut last = None;
        for (id, params) in commands {
            match self.projects.execute(id, &params) {
                Ok(result) => {
                    self.note_added_plugin(id, &params, &result);
                    self.revision += 1;
                    self.timeline = None;
                    // A Stems file arrives as one group: it opens folded, so the drop reads as a
                    // single lane until the group's triangle is clicked (`clip.addFiles`).
                    self.fold_new_groups(&result);
                    // A device dropped on a track shows that track's devices, the new one among
                    // them (#950).
                    if id.starts_with("device.add")
                        && let Some(track) = params["track"].as_u64().and_then(|t| u32::try_from(t).ok())
                    {
                        self.show_devices_of(TrackId(track));
                    }
                    let skipped = result["skipped"].as_array().map_or(0, Vec::len);
                    let placed = result["clips"].as_array().map_or(0, Vec::len);
                    // A preset whose file does not load still adds its device; the add says
                    // so ([docs/spec/nam-amp-and-cab.md] › the file a device starts on) — the
                    // nested track.add result carries it under its device.
                    let missing = result["file_missing"].as_str().or_else(|| result["device"]["file_missing"].as_str());
                    // A kit's unreadable pad samples are `missing`, directly or under a nested
                    // `track.add` result. Name them, as the add says, instead of a bare "Added".
                    let missing_samples: Vec<&str> = result["missing"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .chain(result["device"]["missing"].as_array().into_iter().flatten())
                        .filter_map(Value::as_str)
                        .collect();
                    self.status = match (id, skipped) {
                        ("clip.addFiles", 0) => {
                            Status::Done(format!("Added {placed} clip{}", if placed == 1 { "" } else { "s" }))
                        }
                        ("clip.addFiles", n) => Status::Hint(format!(
                            "Added {placed} clips; {n} skipped: {}",
                            result["skipped"][0]["reason"].as_str().unwrap_or_default()
                        )),
                        _ => match (missing, missing_samples.as_slice()) {
                            (Some(missing), _) => Status::Hint(format!("Added; the file did not load: {missing}")),
                            (None, [first, ..]) if missing_samples.len() == 1 => {
                                Status::Hint(format!("Added; a sample did not load: {first}"))
                            }
                            (None, [first, ..]) => Status::Hint(format!(
                                "Added; {} samples did not load, first {first}",
                                missing_samples.len()
                            )),
                            (None, []) => Status::Done("Added".into()),
                        },
                    };
                    last = Some(result);
                }
                Err(e) => {
                    self.status = Status::Error(e.message().to_owned());
                    last = None;
                    break;
                }
            }
        }
        last
    }

    /// How far each column's playing clip is through its loop — or through itself, without one —
    /// from the engine's monitor: the beats since the clip's launch, folded through its offset
    /// and loop, as the piano roll's playhead maps them.
    pub(super) fn progress(&self, grid: &TrackGrid) -> Vec<Option<f32>> {
        let Some(monitor) = self.session().and_then(|s| s.player()).map(|p| p.monitor()) else {
            return Vec::new();
        };
        let project = self.session().map(|s| s.project());
        grid.columns.iter().map(|column| Self::clip_progress(project, monitor, column)).collect()
    }

    /// How far the clip in `column`'s playing slot is through its loop — or through itself,
    /// without one — from the engine's beats since its launch, folded through its offset and loop.
    pub(super) fn clip_progress(
        project: Option<&suhina_engine::model::Project>,
        monitor: &suhina_engine::LauncherMonitor,
        column: &crate::interaction::grid::Column,
    ) -> Option<f32> {
        // The track's playing slot in the monitor, and that slot's clip in the project.
        let _ = column.launcher?;
        let status = monitor.track_status(column.track)?;
        let scene = status.status.playing?;
        let project = project?;
        let project_column = project.launcher.columns.iter().find(|entry| entry.track == column.track)?;
        let clip = project_column.slots.get(scene)?.clip.as_ref()?;
        // A slot's clip plays from its launch: the elapsed beats through its offset and loop.
        let placement = piano_roll::Placement {
            start: 0.0,
            length: f64::INFINITY,
            offset: clip.offset,
            loop_range: clip.loop_range.map(|r| (r.start, r.end)),
        };
        let beat = placement.content_beat(status.elapsed_beats?)?;
        // How far through the loop — or, without one, the clip — that is.
        let (from, span) = match clip.loop_range {
            Some(range) if range.end > range.start => (range.start, range.end - range.start),
            _ => (clip.offset, clip.length),
        };
        (span > 0.0).then(|| ((beat - from) / span).clamp(0.0, 1.0) as f32)
    }
}

/// Darkens the view while a project file is dragged over the window, so it is clear the window
/// takes the drop.
pub(super) fn drop_overlay(ui: &Ui, area: Rect) {
    let is = |f: &egui::HoveredFile, ext: &str| {
        f.path.as_ref().is_none_or(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)))
    };
    let (project, themes) = ui.input(|i| {
        let files = &i.raw.hovered_files;
        (
            files.iter().any(|f| {
                is(f, "als")
                    || is(f, "flp")
                    || is(f, "dawproject")
                    || f.path.as_deref().is_some_and(|p| suhina_session::is_project_file(p) && !is_theme_package(p))
            }),
            files.iter().any(|f| {
                is(f, "json") || is(f, "zip") || is(f, "css") || f.path.as_deref().is_some_and(is_theme_package)
            }),
        )
    });
    let shown = motion::toward(ui.ctx(), Id::unique("drop-overlay"), project || themes, motion::HOVER);
    if shown <= 0.0 {
        return;
    }
    // Above every window, Settings included, which takes the drop like the rest of the window.
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("drop-overlay")))
        .with_clip_rect(area);
    painter.rect_filled(
        area,
        0.0,
        crate::kit::style_class::opaque_surface_or(crate::kit::element::app_fill("window"))
            .gamma_multiply(DROP_DIM * shown),
    );
    let text = crate::kit::element::name_ink().gamma_multiply(shown);
    // A file whose name is not known yet counts as both; a project is the likelier.
    let what = if themes && !project { "Drop to bring in the theme" } else { "Drop to open" };
    painter.text(area.center(), Align2::CENTER_CENTER, what, theme::ui_font(theme::TEXT + 2.0), text);
}

/// Whether `path` names a theme package (`<name>.theme.suhina`), which is no project.
pub fn is_theme_package(path: &std::path::Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().ends_with(".theme.suhina"))
}

/// Whether `folder` has a file of `file`'s name that is not `file` itself (one already there
/// is left where it is, not copied over itself).
pub(super) fn name_taken(file: &Path, folder: &Path) -> bool {
    let Some(name) = file.file_name() else { return false };
    let there = folder.join(name);
    there.exists() && std::fs::canonicalize(&there).ok() != std::fs::canonicalize(file).ok()
}

/// A pill beside the pointer that says what a drag does, accent-edged when what is under the
/// pointer takes the drop. The browser's item drags, a tag carry and the tags section's
/// drops share it.
fn drag_pill(ui: &Ui, pointer: Pos2, text: &str, accent: bool) {
    pill(ui.ctx(), pointer, text, accent);
}

/// [`drag_pill`] where there is a context only.
pub(super) fn pill(ctx: &egui::Context, pointer: Pos2, text: &str, accent: bool) {
    let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("browser-drag"));
    let painter = ctx.layer_painter(layer);
    let font = theme::ui_font(theme::TEXT_SMALL);
    // A `tooltip`: its `background-color`, its `border-color` (its `accent-color` when what is under
    // the pointer takes the drop) and its `color`.
    let pill = crate::kit::element::TOOLTIP.look();
    let ink = pill.color();
    let galley = widgets::fitted(&painter, text, font, ink, 280.0);
    let rect = Rect::from_min_size(pointer + Vec2::new(14.0, 10.0), galley.size() + Vec2::new(PAD * 2.0, 6.0));
    painter.rect_filled(rect, 0.0, pill.background());
    let edge = if accent { pill.accent() } else { pill.border() };
    painter.rect_stroke(rect, 0.0, theme::hairline(edge), egui::StrokeKind::Inside);
    widgets::paint_text(&painter, rect.min + Vec2::new(PAD, 3.0), galley, ink);
    ctx.request_repaint();
}

// Keep the native hit explicit so these tests never depend on the desktop cursor.
#[cfg(test)]
#[path = "drops_tests.rs"]
mod editor_drag_tests;
