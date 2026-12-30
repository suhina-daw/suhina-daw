// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The window's side of plug-in hosting: scans, the plug-in manager's requests, and where editors open.

use super::*;
use std::time::{Duration, Instant};

/// How the plug-ins' own editor windows look, from the theme's colors: the title bar Suhina
/// draws over each, as its own application bar looks (the window's background and main text
/// color, the bars' line), and whether the app's shortcuts pressed there go to the app
/// (`shortcuts`, the setting). Before the theme has been read, the built-in look.
pub(super) fn window_look(shortcuts: bool) -> suhina_plugins::protocol::WindowLook {
    let fallback = suhina_plugins::protocol::WindowLook::default();
    let color = |name: &str, or: [u8; 3]| {
        crate::kit::native_css::root_color(name).map_or(or, |c| {
            let [r, g, b, _] = c.to_srgba_unmultiplied();
            [r, g, b]
        })
    };
    suhina_plugins::protocol::WindowLook {
        panel: color("--window-background", fallback.panel),
        text: color("--text-primary", fallback.text),
        border: color("--border", fallback.border),
        accent: color("--accent", fallback.accent),
        shortcuts,
    }
}

/// The app's shortcuts a plug-in's editor window passes on to it, as the hosts name them: the keys
/// of the actions that act on the project or the window as a whole
/// ([`crate::settings::keymap::from_plugin_window`]). Every other key stays with the plug-in.
pub(super) fn editor_keys(keymap: &crate::settings::keymap::Keymap) -> Vec<suhina_plugins::protocol::KeyChord> {
    keymap
        .plugin_window_keys()
        .into_iter()
        .map(|shortcut| suhina_plugins::protocol::KeyChord {
            key: shortcut.key.name().to_string(),
            ctrl: shortcut.modifiers.command || shortcut.modifiers.ctrl || shortcut.modifiers.mac_cmd,
            shift: shortcut.modifiers.shift,
            alt: shortcut.modifiers.alt,
        })
        .collect()
}

impl App {
    /// The plug-ins' own windows: the button on one of their panels set whether their shortcuts
    /// come here (`toggled`), which the setting keeps; and they follow the theme, the setting and
    /// the key map (which of its keys they pass on), given to the hosts when one changed.
    pub(super) fn follow_plugin_windows(&mut self, toggled: Option<bool>) {
        if let Some(on) = toggled {
            self.settings.plugin_window_shortcuts = on;
            self.settings_changed = true;
        }
        let look = window_look(self.settings.plugin_window_shortcuts);
        if self.window_look_sent != Some(look) {
            suhina_plugins::set_window_look(look);
            self.window_look_sent = Some(look);
        }
        let keys = editor_keys(&self.keymap);
        if self.editor_keys_sent.as_ref() != Some(&keys) {
            suhina_plugins::set_editor_keys(keys.clone());
            self.editor_keys_sent = Some(keys);
        }
    }
}

/// Where the device to pick is after the devices at `removed` (indices before the removal) leave
/// a chain whose devices are `hosts` long (`true` for the clip host, which its chain does not
/// show): the first shown device after the last one removed, else the last shown one before it,
/// each moved up by the removed devices before it. `None` when no shown device is left.
pub(super) fn beside_removed(hosts: &[bool], removed: &[usize]) -> Option<usize> {
    let last = *removed.iter().max()?;
    let shown = |i: &usize| hosts.get(*i).is_some_and(|host| !host) && !removed.contains(i);
    let pick = (last + 1..hosts.len()).find(shown).or_else(|| (0..last).rev().find(shown))?;
    Some(pick - removed.iter().filter(|r| **r < pick).count())
}

/// How long an added plug-in may take to start before its editor is no longer opened for it.
pub(super) const EDITOR_WAIT: Duration = Duration::from_secs(10);

/// A plug-in just added whose editor opens once it runs (added by a preset file, or with Settings
/// › Plug-ins › Open editor when added on): its project, its track and place in the chain, and when
/// it is let go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PendingEditor {
    pub(super) project: Option<ProjectId>,
    pub(super) track: TrackId,
    /// Its place, by path: a plug-in added inside a device group too.
    pub(super) device: Vec<usize>,
    /// The add's moment and [`EDITOR_WAIT`]: a deadline in time, not in window frames, which come
    /// many times a second while the transport runs and a few times when it does not.
    pub(super) until: Instant,
}

/// The device `view.plugin` toggles: the first plug-in in the chain that runs, with whether its
/// editor is open. A Faust device is not a plug-in: its source editor has its own button, so the
/// key passes over it to a plug-in further in the chain.
pub(super) fn first_plugin_editor(
    faust: &[bool],
    mut report: impl FnMut(usize) -> Option<(PluginStatus, bool)>,
) -> Option<(usize, bool)> {
    (0..faust.len()).filter(|&index| !faust[index]).find_map(|index| {
        let (status, editor_open) = report(index)?;
        (status == PluginStatus::Running).then_some((index, editor_open))
    })
}

impl App {
    /// The shown track's plug-in: the panel's pick when it is one of the track's plug-ins, else
    /// the first running plug-in in the chain. Its editor opens or closes, whichever state it
    /// has (the command and the placement machinery do the rest).
    pub(super) fn toggle_plugin_editor(&mut self) {
        let shown = match self.shown {
            View::Session => self.view.selected,
            View::Arrangement => self.arrangement.selected_tracks.first().copied(),
        };
        let Some(track) = shown else {
            self.status = Status::Hint("Click a track first".into());
            return;
        };
        // The first running plug-in in the chain is the one the key toggles, with a Faust device
        // passed over since its source has its own button. (Now that the device panel selects a
        // device, the panel's pick can stand in its place; that comes with the device selection
        // (#554).)
        let target = {
            let Ok(session) = self.projects.session_mut(None) else { return };
            let faust: Vec<bool> = session
                .project()
                .channel_of_track(track)
                .map(|channel| {
                    channel
                        .devices
                        .iter()
                        .map(|device| matches!(device.kind, suhina_engine::model::DeviceKind::Faust { .. }))
                        .collect()
                })
                .unwrap_or_default();
            first_plugin_editor(&faust, |index| {
                session.plugin_report(track, index).map(|report| (report.status, report.editor_open))
            })
        };
        let Some((index, open)) = target else {
            self.status = Status::Hint("The selected track has no running plug-in".into());
            return;
        };
        let command = if open { "device.closeEditor" } else { "device.openEditor" };
        self.run(&Action::new(command, json!({ "track": track.0, "device": index })));
    }

    /// Remembers a plug-in a command just added whose editor opens by itself ([`pending_editor`]).
    /// The editor opens once the plug-in runs ([`App::open_pending_editors`]), since the plug-in
    /// loads in its host after the command.
    pub(super) fn note_added_plugin(&mut self, id: &str, params: &serde_json::Value, result: &serde_json::Value) {
        let always = self.settings.plugin_editor_on_add;
        if let Some(added) = pending_editor(self.projects.active(), id, params, result, always, Instant::now()) {
            self.pending_editors.push(added);
        }
    }

    /// Opens the editor of each plug-in [`App::note_added_plugin`] remembered, once it runs in
    /// the project shown, the one it was added to; one that fails or is removed, or does not
    /// start by its deadline, is let go.
    pub(super) fn open_pending_editors(&mut self) {
        self.open_pending_editors_at(Instant::now());
    }

    /// [`App::open_pending_editors`] at `now`, which a test gives.
    pub(super) fn open_pending_editors_at(&mut self, now: Instant) {
        if self.pending_editors.is_empty() {
            return;
        }
        let active = self.projects.active();
        let pending = std::mem::take(&mut self.pending_editors);
        let mut open = Vec::new();
        for entry in pending {
            // Read in the project it was added to, never in another that holds a device there.
            let report = self
                .projects
                .session_mut(entry.project)
                .ok()
                .and_then(|s| s.plugin_report_at(entry.track, &entry.device));
            let state = report.map(|r| (r.status, r.editor_open));
            match pending_step(state, entry.project == active, now < entry.until) {
                PendingStep::Open => open.push(entry),
                PendingStep::Wait => self.pending_editors.push(entry),
                PendingStep::LetGo => {}
            }
        }
        for entry in open {
            let device = match entry.device.as_slice() {
                [index] => json!(index),
                path => json!(path.iter().map(ToString::to_string).collect::<Vec<_>>().join("/")),
            };
            self.run(&Action::new("device.openEditor", json!({ "track": entry.track.0, "device": device })));
        }
    }

    /// Readies the pick for once `removed` (devices on `track`'s chain, by where they are before
    /// the removal, the command's `devices`) are taken away: the device beside them, where it will
    /// be after it, picked when the removal has run ([`App::pick_after_removal`]), so the panels
    /// lose their pick as they go, not a frame before.
    pub(super) fn pick_beside_after_removal(
        &mut self,
        track: TrackId,
        removed: &[detail_view::DeviceAt],
        devices: &[serde_json::Value],
    ) {
        let pick = self.beside_removal(track, removed);
        self.after_removal = Some((track, devices.to_vec(), pick));
    }

    /// The device to pick once `removed` (devices on `track`'s chain, by where they are before the
    /// removal) are taken away, where it will be after it: the first device after them or, when
    /// they were the last, the one before; nothing when none is left, or when one removed is inside
    /// a group. The channel's clip host, which its chain does not show, is never picked.
    fn beside_removal(&self, track: TrackId, removed: &[detail_view::DeviceAt]) -> Option<detail_view::DeviceAt> {
        let tops: Vec<usize> = removed.iter().filter_map(detail_view::DeviceAt::index).collect();
        if tops.is_empty() || tops.len() != removed.len() {
            return None;
        }
        let hosts: Vec<bool> = self
            .session()
            .and_then(|s| s.project().channel_of_track(track))
            .map(|c| c.devices.iter().map(|d| d.clip_host).collect())
            .unwrap_or_default();
        beside_removed(&hosts, &tops).map(detail_view::DeviceAt::at)
    }

    /// How many devices `track`'s chain holds (Main's for [`TrackId::MAIN`]), if the track is in
    /// the project.
    pub(super) fn device_count(&self, track: TrackId) -> Option<usize> {
        self.session().and_then(|s| s.project().channel_of_track(track).map(|ch| ch.devices.len()))
    }

    /// Keeps the active project's plug-ins in line with it (ADR 0006) and shows what the user
    /// should hear about in the status bar. While the project has plug-ins, the window looks
    /// again a few times a second, so one that starts or crashes is noticed without input.
    pub(super) fn poll_plugins(&mut self, ctx: &egui::Context) {
        // A host's unasked news (Space in a plug-in's window, an ARA plug-in's transport request)
        // wakes the window at once (#714).
        if !self.waker_set {
            let ctx = ctx.clone();
            suhina_plugins::set_waker(move || ctx.request_repaint());
            self.waker_set = true;
        }
        self.projects.set_editor_embedding(self.settings.plugin_editors == EditorPlacement::DeviceView);
        // Tracks keep the color they show when others come and go (#690, #709).
        for id in self.projects.ids() {
            let Ok(session) = self.projects.session_mut(Some(id)) else { continue };
            session.set_one_new_track_color(self.settings.view.fixed_track_color);
            session.set_new_clips_take_track_color(self.settings.view.new_clip_track_color);
        }
        let changes = self.session().map(suhina_session::Session::change_count);
        let was_preparing = self.session().is_some_and(Session::audio_preparing);
        let notices = self.projects.poll_plugins();
        self.open_pending_editors();
        if was_preparing && self.session().is_some_and(|s| s.player().is_some()) && notices.is_empty() {
            self.status = Status::Hint("Audio ready. Press Play to start playback.".into());
        }
        // A take kept while polling changed the project: the views are built again now, so its
        // clip and take lanes show at once, not at the next command (#909).
        if self.session().map(suhina_session::Session::change_count) != changes {
            self.revision += 1;
            self.timeline = None;
        }
        // The progress a frozen track's header shows moves without input.
        if self.session().is_some_and(|s| s.player().is_some() && s.freezing()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(last) = notices.last() {
            self.status = Status::Hint(last.clone());
        }
        // A take that records, or waits a moment for its last notes and its file after Stop,
        // keeps the window drawing, so it grows on screen and becomes a clip once it is done,
        // not at the next click (#909).
        if self.session().is_some_and(suhina_session::Session::is_recording) {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        if self
            .session()
            .is_some_and(|s| s.player().is_some() && !suhina_engine::plugin_devices(s.project()).is_empty())
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        // A plug-in's texts for the values lanes and panels show are on their way: drawn as soon
        // as they come, not at the next move of the pointer (#1482).
        if self.session().is_some_and(suhina_session::Session::plugin_texts_pending) {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// While the active project's plug-ins start, a dialog over the window says how far they
    /// have got, until it is sent to the background or nothing is loading any more.
    pub(super) fn plugin_dialog(&mut self, ui: &Ui, window: Rect) {
        if self.settings_open {
            return;
        }
        let Some(id) = self.projects.active() else { return };
        if self.session().is_some_and(Session::audio_preparing) {
            let name = self.projects.name(id).unwrap_or("the project").to_string();
            if !self.audio_preparation_hidden && loading_dialog::show_preparing(ui, window, &name) {
                self.audio_preparation_hidden = true;
            }
            return;
        }
        if self.plugin_dialog_hidden {
            return;
        }
        let Some(progress) = self.projects.get(id).map(|s| s.rack().progress()) else { return };
        if progress.loading.is_empty() {
            return;
        }
        let name = self.projects.name(id).unwrap_or("the project").to_string();
        if loading_dialog::show(ui, window, &name, &progress) {
            self.plugin_dialog_hidden = true;
        }
    }

    /// Whether something drawn over the whole window is open (Settings or a dialog): an embedded
    /// plug-in editor is a native window egui cannot draw over, so it is hidden meanwhile (#723).
    pub(super) fn over_the_window(&self) -> bool {
        (self.settings_open && !self.page.window)
            || (!self.audio_preparation_hidden && self.session().is_some_and(Session::audio_preparing))
            || self.about_open
            || self.theme_import.is_some()
            || self.updates.open
            || self.project_dialog.is_some()
            || self.save_prompt.is_some()
            || self.export_dialog.is_some()
            || self.unsaved_prompt.is_some()
            || self.ara_prompt.is_some()
            || self.group_removal.is_some()
            || self.unfreeze.is_some()
            || self.missing.open
            || self.recovery_open.is_some()
            || !self.recovery.is_empty()
            || !self.agent_asks.is_empty()
    }

    /// The embedded editors that show this frame out of those the panel `places`: none while
    /// something is over the window, all of them again once it has closed (#723).
    pub(super) fn editors_shown<'a>(&self, places: &'a [detail_view::EditorPlace]) -> &'a [detail_view::EditorPlace] {
        if self.over_the_window() { &[] } else { places }
    }

    /// Tells the active project where the panel shows its embedded plug-in editors this frame
    /// (none: they are hidden).
    pub(super) fn place_editors(&mut self, places: &[detail_view::EditorPlace]) {
        // One placement a frame: with something over the window the editors are told to hide,
        // never shown first and hidden after (which left them over Settings).
        let places = self.editors_shown(places);
        let Ok(session) = self.projects.session_mut(None) else { return };
        let shown: Vec<_> = places.iter().map(|p| (p.track, p.device, p.placement)).collect();
        session.place_editors(&shown);
        let fits: Vec<_> = places.iter().filter_map(|p| Some((p.track, p.device, p.fit?))).collect();
        if !fits.is_empty() {
            session.fit_editors(&fits);
        }
    }

    pub(super) fn read_plugin_section(
        projects: &mut Projects,
        status: &mut Status,
        plugins: &mut PluginsView,
        section: settings_view::PluginSection,
    ) {
        match section {
            settings_view::PluginSection::Summary => {
                plugins.summary.get_or_insert_with(|| projects.library_mut().scan_summary());
                return;
            }
            settings_view::PluginSection::Folders if plugins.folders_read => return,
            settings_view::PluginSection::Folders => plugins.folders_read = true,
        }
        let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
        let empty = Vec::new();
        match projects.execute("plugin.folders", &json!({})) {
            Ok(folders) => {
                plugins.folders = folders["folders"]
                    .as_array()
                    .unwrap_or(&empty)
                    .iter()
                    .map(|f| settings_view::FolderRow {
                        path: text(&f["folder"]),
                        format: text(&f["format"]),
                        enabled: f["enabled"].as_bool().unwrap_or(true),
                        standard: f["standard"].as_bool().unwrap_or(false),
                    })
                    .collect();
            }
            Err(e) => *status = Status::Error(e.message().to_owned()),
        }
    }

    /// The manager can open directly, without first drawing the Plug-ins page.
    pub(super) fn read_plugin_manager(&mut self) {
        Self::read_plugin_section(
            &mut self.projects,
            &mut self.status,
            &mut self.plugins,
            settings_view::PluginSection::Folders,
        );
        if self.plugins.manager_read {
            return;
        }
        self.plugins.manager_read = true;
        let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
        let empty = Vec::new();
        match self.projects.execute("plugin.list", &json!({})) {
            Ok(found) => {
                self.plugins.found = found["plugins"].as_array().unwrap_or(&empty).iter().map(plugin_row).collect();
                let reasons = |list: &serde_json::Value| -> Vec<(String, String)> {
                    list.as_array().unwrap_or(&empty).iter().map(|f| (text(&f["file"]), text(&f["reason"]))).collect()
                };
                let incompatible = |list: &serde_json::Value| -> Vec<(String, String, Option<String>)> {
                    list.as_array()
                        .unwrap_or(&empty)
                        .iter()
                        .map(|f| {
                            (
                                text(&f["file"]),
                                text(&f["reason"]),
                                f.get("bundle").and_then(serde_json::Value::as_str).map(str::to_owned),
                            )
                        })
                        .collect()
                };
                self.plugins.failed = reasons(&found["failed"]);
                self.plugins.incompatible = incompatible(&found["incompatible"]);
            }
            Err(e) => self.status = Status::Error(e.message().to_owned()),
        }
    }

    /// Does what the Settings page asked of the plug-in library. Folders change through their
    /// commands; a scan runs `Library::scan` (what `plugin.scan` runs) on a copy of the library
    /// on another thread, so the window keeps drawing, and the result replaces the library.
    pub(super) fn plugin_request(&mut self, request: PluginRequest) {
        // A scan's result replaces the library, so a folder or switch changed meanwhile would be lost.
        if self.plugins.scanning
            && matches!(
                request,
                PluginRequest::AddFolder(..)
                    | PluginRequest::PickFolder
                    | PluginRequest::RemoveFolder(..)
                    | PluginRequest::SetFolderEnabled(..)
                    | PluginRequest::SetEnabled(..)
                    | PluginRequest::SetAraEnabled(..)
                    | PluginRequest::SetEnabledMany(..)
                    | PluginRequest::SetOwnedMany(..)
                    | PluginRequest::SetHostingMany(..)
                    | PluginRequest::SetPresetPlugin(..)
            )
        {
            self.status =
                Status::Error("Wait for the scan to finish before changing plug-in folders or switches".into());
            return;
        }
        match request {
            PluginRequest::AddFolder(folder, format) => {
                let params = json!({ "folder": folder, "format": format.name() });
                match self.projects.execute("plugin.addFolder", &params) {
                    Ok(result) => {
                        self.plugins.new_folder.clear();
                        // A folder already there with this format is not added again.
                        self.status = Status::Hint(if result["added"] == json!(false) {
                            format!("{folder} is already in the list")
                        } else {
                            format!("Added {folder}; Scan looks in it for plug-ins")
                        });
                    }
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
                self.plugins.folders_read = false;
            }
            PluginRequest::PickFolder => self.ask_pick(PickField::PluginFolder),
            PluginRequest::SetFolderEnabled(folder, enabled) => {
                let params = json!({ "folder": folder, "enabled": enabled });
                if let Err(e) = self.projects.execute("plugin.setFolderEnabled", &params) {
                    self.status = Status::Error(e.message().to_owned());
                } else {
                    self.status = Status::Hint(format!(
                        "{folder} is {}; the next scan {}",
                        if enabled { "on" } else { "off" },
                        if enabled { "looks in it" } else { "drops its plug-ins" }
                    ));
                }
                self.plugins.folders_read = false;
            }
            PluginRequest::SetAraEnabled(spec, enabled) => {
                match self.projects.execute("plugin.setAraEnabled", &json!({ "plugin": spec, "enabled": enabled })) {
                    Ok(result) => {
                        let name = result["plugin"].as_str().unwrap_or_default();
                        let state = if enabled { "on" } else { "off" };
                        self.status = Status::Done(format!("ARA is {state} for {name}"));
                    }
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
                self.plugins.manager_read = false;
            }
            PluginRequest::SetEnabled(spec, enabled) => {
                match self.projects.execute("plugin.setEnabled", &json!({ "plugin": spec, "enabled": enabled })) {
                    Ok(result) => {
                        let name = result["plugin"].as_str().unwrap_or_default().to_string();
                        self.status = Status::Done(if enabled {
                            format!("{name} is on")
                        } else {
                            format!("{name} is off: not offered, and not loaded")
                        });
                        // The browser lists what sessions see, so it is listed again.
                        self.browser.relist();
                    }
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
                self.plugins.summary = None;
                self.plugins.manager_read = false;
            }
            PluginRequest::SetEnabledMany(specs, enabled) => {
                // One command and one save for them all, however many.
                match self.projects.execute("plugin.setEnabled", &json!({ "plugins": specs, "enabled": enabled })) {
                    Ok(_) => {
                        let what = if specs.len() == 1 {
                            "1 plug-in is".to_string()
                        } else {
                            format!("{} plug-ins are", specs.len())
                        };
                        self.status = Status::Done(format!("{what} {}", if enabled { "on" } else { "off" }));
                    }
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
                self.browser.relist();
                self.plugins.summary = None;
                self.plugins.manager_read = false;
            }
            PluginRequest::SetHostingMany(specs, hosting) => {
                // One command a plug-in; the first that refuses (an ARA plug-in asked for a
                // process of its own) says why, and the others still take it.
                let mut refused = None;
                let mut set = 0usize;
                for spec in &specs {
                    match self.projects.execute("plugin.setHosting", &json!({ "plugin": spec, "hosting": hosting })) {
                        Ok(_) => set += 1,
                        Err(e) => {
                            refused.get_or_insert_with(|| e.message().to_owned());
                        }
                    }
                }
                self.status = match refused {
                    Some(why) => Status::Error(why),
                    None => {
                        let what = if set == 1 { "1 plug-in".to_string() } else { format!("{set} plug-ins") };
                        Status::Done(format!(
                            "{what}: {} from their next start (open the project again)",
                            crate::settings::plugin_manager::hosting_label(&hosting).to_lowercase()
                        ))
                    }
                };
                self.plugins.manager_read = false;
            }
            PluginRequest::SetPresetPlugin(kind, spec) => {
                let params = json!({ "type": kind, "plugin": spec });
                self.status = match self.projects.execute("plugin.setPresetPlugin", &params) {
                    Ok(_) => Status::Done("Presets dropped on a track open in the plug-in chosen".into()),
                    Err(e) => Status::Error(e.message().to_owned()),
                };
                self.plugins.manager_read = false;
            }
            PluginRequest::SetOwnedMany(specs, owned) => {
                match self.projects.execute("plugin.setOwned", &json!({ "plugins": specs, "owned": owned })) {
                    Ok(_) => {
                        let what = if specs.len() == 1 {
                            "1 plug-in".to_string()
                        } else {
                            format!("{} plug-ins", specs.len())
                        };
                        self.status = Status::Done(if owned {
                            format!("{what} marked as owned")
                        } else {
                            format!("{what} no longer marked as owned")
                        });
                    }
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
                self.plugins.manager_read = false;
            }
            // The desktop app shows it in the system's file manager, as it does a backup.
            PluginRequest::ShowFile(file) => self.reveal = Some(std::path::PathBuf::from(file)),
            PluginRequest::ScanFiles(files) => {
                let mut library = self.projects.library_mut().clone();
                let (done, receive) = std::sync::mpsc::channel();
                let progress = std::sync::Arc::new(suhina_plugins::scan::ScanProgress::default());
                let worker = std::sync::Arc::clone(&progress);
                let count = files.len();
                progress.begin(count);
                let started = std::thread::Builder::new().name("suhina-plugin-scan".into()).spawn(move || {
                    // Each file read again in turn; the first that cannot be stops the rest, and
                    // so does **Stop scan**.
                    let mut totals = Ok((0, 0));
                    for file in &files {
                        if worker.stopped() {
                            break;
                        }
                        match library.scan_file_again_with_progress(std::path::Path::new(file), &worker) {
                            Ok(r) => {
                                if let Ok((read, failed)) = &mut totals {
                                    *read += r.read.len();
                                    *failed += r.failed.len();
                                }
                            }
                            Err(e) => {
                                totals = Err(e);
                                break;
                            }
                        }
                    }
                    let _unheard = done.send(ScanDone { library, report: totals });
                });
                match started {
                    Ok(_) => {
                        self.plugins.scan_progress = progress.snapshot();
                        self.plugins.scan_elapsed = 0;
                        self.scan = Some(RunningScan { receive, progress, started: Instant::now() });
                        self.plugins.scanning = true;
                        self.status = Status::Hint(if count == 1 {
                            "Scanning the file again".into()
                        } else {
                            format!("Scanning {count} files again")
                        });
                    }
                    Err(e) => self.status = Status::Error(format!("could not start the scan: {e}")),
                }
            }
            PluginRequest::StopScan => {
                if let Some(scan) = &self.scan {
                    scan.progress.stop();
                    self.status = Status::Hint("Stopping the plug-in scan".into());
                }
            }
            PluginRequest::RemoveFolder(folder) => {
                if let Err(e) = self.projects.execute("plugin.removeFolder", &json!({ "folder": folder })) {
                    self.status = Status::Error(e.message().to_owned());
                }
                self.plugins.folders_read = false;
            }
            PluginRequest::Scan { all } => {
                let mut library = self.projects.library_mut().clone();
                let (done, receive) = std::sync::mpsc::channel();
                let progress = std::sync::Arc::new(suhina_plugins::scan::ScanProgress::default());
                let worker = std::sync::Arc::clone(&progress);
                let started = std::thread::Builder::new().name("suhina-plugin-scan".into()).spawn(move || {
                    let report = library.scan_with_progress(all, &worker).map(|r| (r.read.len(), r.failed.len()));
                    let _unheard = done.send(ScanDone { library, report });
                });
                match started {
                    Ok(_) => {
                        self.plugins.scan_progress = progress.snapshot();
                        self.plugins.scan_elapsed = 0;
                        self.scan = Some(RunningScan { receive, progress, started: Instant::now() });
                        self.plugins.scanning = true;
                        self.status = Status::Hint("Scanning for plug-ins".into());
                    }
                    Err(e) => self.status = Status::Error(format!("could not start the scan: {e}")),
                }
            }
        }
    }

    /// Picks up a finished background scan.
    pub(super) fn poll_scan(&mut self, ctx: &egui::Context) {
        let Some(scan) = &self.scan else { return };
        self.plugins.scan_progress = scan.progress.snapshot();
        self.plugins.scan_elapsed = scan.started.elapsed().as_secs();
        match scan.receive.try_recv() {
            Ok(ScanDone { library, report }) => {
                *self.projects.library_mut() = library;
                let progress = scan.progress.snapshot();
                self.status = match report {
                    Ok((read, failed)) if progress.stopping => {
                        let left = progress.total.saturating_sub(progress.completed);
                        Status::Done(format!("Scan stopped: {read} files read, {failed} failed, {left} not read"))
                    }
                    Ok((read, failed)) => Status::Done(format!("Scan done: {read} files read, {failed} failed")),
                    Err(e) => Status::Error(e),
                };
                self.scan = None;
                self.plugins.scanning = false;
                // Standard folders may have appeared or disappeared since the last scan.
                self.plugins.folders_read = false;
                self.plugins.summary = None;
                self.plugins.manager_read = false;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100))
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.status = Status::Error("the plug-in scan stopped without a result".into());
                self.scan = None;
                self.plugins.scanning = false;
            }
        }
    }

    /// Whether a plug-in scan is running.
    pub fn scanning(&self) -> bool {
        self.scan.is_some()
    }

    /// Hides the selected clip's editor (the detail area), or shows it again.
    pub(super) fn toggle_editor(&mut self) {
        if self.detail_open {
            self.hide_editor();
        } else {
            self.show_editor();
        }
    }
}

/// The plug-in a command just added in `project`, as a pending editor let go [`EDITOR_WAIT`]
/// after `now`, or `None` when its editor is not to open by itself. One added by a preset file opens
/// it unless the instrument loads its own preset directly. That case and a plug-in added by itself
/// (`device.addPlugin`, or `track.add` with a plug-in as its device) opens it with `always`,
/// Settings › Plug-ins › Open editor when added. A free function so a caller that holds the session
/// can still record it ([`App::note_added_plugin`]).
pub(super) fn pending_editor(
    project: Option<ProjectId>,
    id: &str,
    params: &serde_json::Value,
    result: &serde_json::Value,
    always: bool,
    now: Instant,
) -> Option<PendingEditor> {
    let place = super::source_editor::device_path;
    let track = |v: &serde_json::Value| v.as_u64().and_then(|t| u32::try_from(t).ok()).map(TrackId);
    // A plug-in's answer names its format; a built-in device's preset gives none. A preset only the
    // plug-in reads opens the editor itself, to be handed over in it.
    let by_preset = |added: &serde_json::Value| {
        params["preset"].is_string()
            && added["format"].is_string()
            && added["preset_loads"].is_null()
            && (always || added["read_as"] != "serumpreset")
    };
    let added = match id {
        "device.add" if by_preset(result) => track(&params["track"]).zip(place(&result["device"])),
        "track.add" if by_preset(&result["device"]) => track(&result["track"]).zip(place(&result["device"]["device"])),
        "device.addPlugin" if always => track(&params["track"]).zip(place(&result["device"])),
        "track.add" if always && params["device"].is_string() => {
            // A plug-in's spec, not a built-in device's id: the new track's device runs in a host.
            let builtin = params["device"].as_str().is_some_and(|d| suhina_device_registry::info(d).is_some());
            (!builtin).then(|| track(&result["track"]).zip(place(&result["device"]["device"]))).flatten()
        }
        _ => None,
    };
    added.map(|(track, device)| PendingEditor { project, track, device, until: now + EDITOR_WAIT })
}

/// What a pending editor does at a poll ([`App::open_pending_editors`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingStep {
    Open,
    Wait,
    LetGo,
}

/// The step for a pending editor whose plug-in reports `state` (its status and whether its editor
/// is open; `None` when nothing is reported yet), in the project shown or not, before its
/// deadline or not. Nothing opens once the deadline has passed, a plug-in that starts at that
/// very poll included: the setting promises about ten seconds, not an editor later on.
pub(super) fn pending_step(state: Option<(PluginStatus, bool)>, shown: bool, waiting: bool) -> PendingStep {
    if !waiting {
        return PendingStep::LetGo;
    }
    match state {
        Some((PluginStatus::Running, false)) if shown => PendingStep::Open,
        // Still starting, not reported yet, or its project not shown: wait while there is time.
        Some((PluginStatus::Running, false) | (PluginStatus::Loading, _)) | None => PendingStep::Wait,
        // Failed, removed, or its editor opened already.
        _ => PendingStep::LetGo,
    }
}

/// Use the catalog's display name for a pair and the original spec for all switches.
fn plugin_row(p: &serde_json::Value) -> settings_view::PluginRow {
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let file = text(&p["file"]);
    let format = text(&p["format"]);
    let spec = p["spec"].as_str().map(str::to_owned).unwrap_or_else(|| format!("{format}:{file}#{}", text(&p["id"])));
    settings_view::PluginRow {
        name: p["shown_name"].as_str().map(str::to_owned).unwrap_or_else(|| text(&p["name"])),
        vendor: text(&p["vendor"]),
        kind: text(&p["type"]),
        format,
        version: text(&p["version"]),
        file,
        spec,
        enabled: p["enabled"].as_bool().unwrap_or(true),
        owned: p["owned"].as_bool().unwrap_or(false),
        hosting: p["hosting"].as_str().unwrap_or("binary").to_string(),
        ara: p["ara"].as_bool().unwrap_or(false),
        ara_disabled: p["ara_disabled"].as_bool().unwrap_or(false),
        presets: p["presets"]
            .as_array()
            .unwrap_or(&Vec::new())
            .iter()
            .map(|row| settings_view::PresetRow {
                key: text(&row["type"]),
                files: text(&row["files"]),
                plugin: text(&row["plugin"]),
                choices: row["choices"].as_array().unwrap_or(&Vec::new()).iter().map(text).collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
#[path = "plugin_host_tests.rs"]
mod plugin_host_tests;
