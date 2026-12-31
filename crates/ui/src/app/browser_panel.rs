// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The browser beside the views, and the sample map in the window or in one of its own.

use super::*;

impl App {
    /// Shows or hides the browser panel, as Ctrl+B does.
    pub fn set_browser_open(&mut self, open: bool) {
        if self.settings.browser_open != open {
            self.toggle_browser();
        }
    }

    pub(super) fn toggle_browser(&mut self) {
        self.settings.browser_open = !self.settings.browser_open;
        self.settings_changed = true;
        if !self.settings.browser_open {
            browser_view::stop_preview(&mut self.browser, &mut self.projects);
            self.browser.drag = None;
        }
    }

    /// The browser's width in a window `room` wide: the saved width, within its bounds and the
    /// share of the window it may take.
    pub(super) fn browser_width_in(&self, room: f32) -> f32 {
        let (low, high) = crate::settings::BROWSER_WIDTHS;
        let widest = (high as f32).min(room * crate::settings::BROWSER_SHARE).max(low as f32);
        (self.settings.browser_width as f32).clamp(low as f32, widest)
    }

    /// Draws the browser in `panel`, the rectangle the window's grid gives it beside the `main`
    /// view, with its handle in the gap between them while its width follows the handle
    /// (`Window::browser_follows`). `room` is the window's, which bounds the width a drag sets.
    pub(super) fn browser_panel(&mut self, ui: &mut Ui, room: Rect, panel: Rect, main: Rect, follows: bool) {
        let panel_style = crate::kit::element::WORKSPACE_PANEL.id("panel-browser").attribute("kind", "browser").enter();
        let (low, high) = crate::settings::BROWSER_WIDTHS;
        let widest = (high as f32).min(room.width() * crate::settings::BROWSER_SHARE).max(low as f32);
        let width = self.browser_width_in(room.width());
        // While it slides (#708) only `part` of it shows: it moves in from its side whole, not
        // squeezed, and its handle takes hold only once it is all there.
        let part = self.browser_part.clamp(0.0, 1.0);
        // The panel is where the sheet puts it, which need not be the setting's side: its handle
        // drags towards where it is.
        let left = panel.center().x <= main.center().x;
        let handle =
            if follows { crate::kit::native_css::splitter_between(panel, main, BROWSER_HANDLE) } else { Rect::NOTHING };
        // Sliding, the browser is drawn whole at its width, its inner edge at the panel's.
        let area = panel;
        // Its width is its content's: its own padding and border come round it.
        let [_, right, _, left_inset] = panel_style.insets();
        let whole = width + right + left_inset;
        let panel = if follows && part < 1.0 {
            if left {
                Rect::from_min_max(Pos2::new(panel.right() - whole, panel.top()), panel.max)
            } else {
                Rect::from_min_max(panel.min, Pos2::new(panel.left() + whole, panel.bottom()))
            }
        } else {
            panel
        };
        let default_width = crate::settings::Settings::default().browser_width;
        let (resized, done) = if part >= 1.0 && handle.is_positive() {
            browser_view::resize_handle(ui, handle, width, left, default_width as f32, (low as f32, widest))
        } else {
            (None, false)
        };
        if let Some(new) = resized {
            let new = new.round().clamp(low as f32, widest) as u32;
            self.settings.browser_width = new;
        }
        // The panel's own box, its background and border, once its handle beside it is drawn; it
        // clips what the browser paints (`overflow`), and the browser goes in its content box.
        let inside = panel_style.paint(&ui.painter().with_clip_rect(area.intersect(ui.clip_rect())), panel).content;
        // Saved once the handle is let go: writing the settings file on every frame of a drag
        // made the drag lag.
        if done {
            self.settings_changed = true;
        }
        // Where a window of its own can only be drawn inside this one (as in tests), the preset
        // view's stands in for the browser: the same list twice in one window has the same ids.
        if self.preset_views.window && ui.ctx().embed_viewports() {
            return;
        }
        let search_key = self.keymap.label("browser.search").unwrap_or_default();
        let selected_track = self.selected_track();
        let revision = self.revision;
        // A drag that started in the map's own window carries through to the main window's
        // views with the drag's own position: the main window's pointer is unset or stale
        // while the map window has it ([#1254] review). Otherwise the hits test the pointer
        // as ever.
        self.browser.drag_pointer = if self.map_window.drag.is_some() { self.drag_pointer(ui.ctx()) } else { None };
        let presets = self.preset_tools(false);
        let mut map_settings = self.settings.clone();
        let map_panel = &mut self.sample_map;
        let mut draw_map = |ui: &mut Ui, rect: Rect, state: &mut BrowserState, projects: &mut Projects| {
            suhina_plugins::trace::timed("sample map", || {
                map_panel.show(ui, rect, state, projects, &mut map_settings, revision)
            });
        };
        let out = ui
            .scope_builder(egui::UiBuilder::new().max_rect(inside), |ui| {
                // The panel bounds the browser's input as its drawing, on the panel's edge so
                // padding a child paints over stays (spec › Overflow: the same rectangles for
                // drawing and input); the area's edge is the viewport's while the browser slides
                // in. A panel that hides its overflow clips the painting further (`paint`).
                ui.set_clip_rect(panel.intersect(area).intersect(ui.clip_rect()));
                let cx = browser_view::Context {
                    projects: &mut self.projects,
                    settings: &self.settings,
                    selected_track,
                    search_key,
                    other_results: Some(&mut draw_map),
                    presets,
                };
                browser_view::show(ui, inside, &mut self.browser, cx)
            })
            .inner;
        // A press anywhere outside the browser gives the arrow keys back to the window.
        if ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !panel.contains(p))) {
            self.browser.list_focused = false;
        }
        if map_settings != self.settings {
            self.settings = map_settings;
            self.settings_changed = true;
        }
        if let Some(why) = self.sample_map.status.take() {
            self.status = Status::Hint(why);
        }
        let added = std::mem::take(&mut self.sample_map.add);
        if !added.is_empty() {
            self.add_to_selected(added);
        }
        if let Some(status) = out.status {
            self.status = status;
        }
        self.preset_asks(out.presets, false);
        if out.pick_folder {
            self.ask_pick(PickField::BrowserFolder);
        }
        let copy_to = std::mem::take(&mut self.sample_map.copy_to);
        for files in [out.copy_to, copy_to] {
            if !files.is_empty() {
                self.copy_to = files;
                self.ask_pick(PickField::CopyToFolder);
            }
        }
        if let Some(path) = out.reveal {
            self.reveal = Some(path);
        }
        if out.toggle_autoplay {
            self.settings.preview_autoplay = !self.settings.preview_autoplay;
            self.settings_changed = true;
        }
        if let Some(path) = out.open_project {
            self.request_open(path);
        }
        if !out.add.is_empty() {
            self.add_to_selected(out.add);
        }
    }

    /// Shows the sample map large in the main area, or closes it back into the browser.
    pub(super) fn toggle_large_map(&mut self) {
        if self.sample_map.view.window {
            self.close_map_window();
        }
        let large = !self.sample_map.view.large;
        self.sample_map.view.large = large;
        self.browser.mode = if large { ResultsMode::List } else { ResultsMode::Other };
    }

    /// Opens the sample map in a window of its own, or puts it back into the browser.
    pub(super) fn toggle_map_window(&mut self) {
        if self.sample_map.view.window {
            self.close_map_window();
        } else if self.close_settings() {
            self.sample_map.set_window(true, &mut self.browser);
            self.settings.map_window = true;
            self.settings_changed = true;
        }
    }

    pub(super) fn close_map_window(&mut self) {
        self.sample_map.set_window(false, &mut self.browser);
        self.map_window.drag = None;
        if self.settings.map_window {
            self.settings.map_window = false;
            self.settings_changed = true;
        }
    }

    /// The samples and MIDI files among `items`, each with the length its clip will have, from
    /// what the browser has read of it (asked for here when it has not, so it comes in a few
    /// frames into the drag) and the project's tempo and bar.
    pub(super) fn carried_files(&mut self, items: &[BrowserItem]) -> Vec<drop::DroppedFile> {
        let project = self.session().map_or((120.0, 4.0), |s| {
            let transport = &s.project().transport;
            (transport.tempo_bpm, transport.meter().position(0.0).bar_beats)
        });
        let mut files = Vec::new();
        // A Stems group has no single clip to preview on the target lane.
        for item in items.iter().filter(|item| item.kind.is_file_clip() && !drop::is_stems(item)) {
            let audio = item.kind == drop::ItemKind::Sample;
            let path = item.path();
            let info = path.as_ref().and_then(|path| self.browser.info(path, false).cloned());
            // A sample with no tempo in its header gets the one the drop detects.
            if audio && let Some(path) = &path {
                self.browser.detect_tempo(path);
            }
            let file = |name: String, beats: f64| {
                drop::DroppedFile::new(
                    audio,
                    name,
                    info.as_ref().and_then(|f| f.seconds),
                    info.as_ref().and_then(|f| f.tempo.map(|t| t.bpm)),
                    beats,
                    project,
                )
            };
            match info.as_ref().filter(|f| !audio && !f.midi_tracks.is_empty()) {
                // One clip per track of a MIDI file, named as the drop names them.
                Some(f) => files.extend(f.midi_tracks.iter().map(|(track, end)| {
                    let name = track.as_ref().map_or_else(|| item.name.clone(), |n| format!("{} – {n}", item.name));
                    file(name, *end)
                })),
                None => files.push(file(item.name.clone(), info.as_ref().map_or(0.0, |f| f.beats))),
            }
        }
        files
    }

    /// Where a drag from the browser or the map is, in the main window: the pointer, or for a
    /// drag that started in the map's own window, that window's pointer moved onto this one.
    pub(super) fn drag_pointer(&self, ctx: &egui::Context) -> Option<Pos2> {
        self.drag_pointer_with(ctx, self.window.as_ref().and_then(|_| suhina_plugins::pointer_on_screen()))
    }

    /// [`App::drag_pointer`] with the desktop pointer read by the caller, so a test can say
    /// whether the windowing layer gives one.
    pub(super) fn drag_pointer_with(&self, ctx: &egui::Context, screen: Option<(i32, i32)>) -> Option<Pos2> {
        match self.map_window.drag {
            Some(remote) => {
                let main = ctx.input(|i| i.viewport().inner_rect).map_or(Pos2::ZERO, |r| r.min);
                // The map's window knows where the pointer is while it holds the drag; when it
                // cannot say (a windowing layer that stopped reporting it), the desktop pointer
                // does, as for files dragged in from outside.
                remote
                    .screen
                    .or_else(|| {
                        let (x, y) = screen?;
                        let scale = ctx.pixels_per_point();
                        Some(Pos2::new(x as f32 / scale, y as f32 / scale))
                    })
                    .map(|p| p - main.to_vec2())
            }
            // Files dragged in from the system: Windows sends the window no pointer moves
            // while they hover, and egui-winit clears `hovered_files` on the drop frame and sets
            // `dropped_files` instead. So the pointer is read from the screen both while they
            // hover and when they are dropped, or the drop went where the pointer last was
            // before the drag came in (#1312).
            None if ctx.input(|i| !i.raw.hovered_files.is_empty() || !i.raw.dropped_files.is_empty()) => {
                // Prefer an actual release over a cursor that may already have moved.
                if let Some(at) = ctx.input(drops::release_point) {
                    return Some(at);
                }
                if let (Some((x, y)), Some(main)) = (screen, ctx.input(|i| i.viewport().inner_rect)) {
                    let scale = ctx.pixels_per_point();
                    return Some(Pos2::new(x as f32 / scale, y as f32 / scale) - main.min.to_vec2());
                }
                // X11 may send a window-enter move with the drop. When no position
                // was available throughout hover, honor the Enter destination we showed.
                if self.system_hint.is_some() && ctx.input(|i| !i.raw.dropped_files.is_empty()) {
                    return None;
                }
                // latest_pos may predate the drag. Only reuse a position from this drag.
                ctx.input(|i| {
                    i.raw
                        .events
                        .iter()
                        .rev()
                        .find_map(|event| match event {
                            egui::Event::PointerMoved(at) => Some(Some(*at)),
                            egui::Event::PointerGone => Some(None),
                            _ => None,
                        })
                        .unwrap_or(self.system_pointer)
                })
            }
            None if self.browser.drag.is_some() => ctx.input(drops::release_point).or_else(|| ctx.pointer_latest_pos()),
            None => ctx.pointer_latest_pos(),
        }
    }

    /// Draws the sample map in its own window while it has one (`docs/spec/sample-map.md` ›
    /// Where the map is shown), keeps where the window is, and follows a drag that starts in it.
    pub(super) fn sample_map_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.sample_map.view.window {
            self.map_window.opened_at = None;
            self.map_window.drag = None;
            return;
        }
        // The browser's own Map switch takes the map back.
        if self.browser.mode == ResultsMode::Other {
            self.close_map_window();
            return;
        }
        let own_frame = self.own_window_frame();
        let revision = self.revision;
        let had_drag = self.browser.drag.is_some();
        let owns_drag = self.map_window.drag.is_some() || !had_drag;
        let mut settings = self.settings.clone();
        let spec = ToolWindow {
            id: "sample-map-window",
            title: "Sample map - Suhina",
            size: MAP_WINDOW_SIZE,
            least: [320.0, 240.0],
            saved: self.settings.map_window_rect,
            own_frame,
        };
        let (panel, browser, projects) = (&mut self.sample_map, &mut self.browser, &mut self.projects);
        let frame = self.map_window.show(ctx, &spec, &self.keymap, |ui, rect, embedded| {
            let changed = panel.show(ui, rect, browser, projects, &mut settings, revision);
            let manual = !embedded && owns_drag && drops::manual_handoff(ui, browser.drag.as_deref());
            (changed, manual)
        });
        if frame.changed || settings != self.settings {
            self.settings = settings;
            self.settings_changed = true;
        }
        if let Some(why) = self.sample_map.status.take() {
            self.status = Status::Hint(why);
        }
        let added = std::mem::take(&mut self.sample_map.add);
        if !added.is_empty() {
            self.add_to_selected(added);
        }
        if frame.close {
            self.close_map_window();
            return;
        }
        // The map window's keys wait behind the same dialogs as the main window's.
        if !self.dialog_holds_actions() {
            for action in &frame.keys {
                self.do_action(action, actions);
            }
        }
        if !self.sample_map.view.window {
            return;
        }
        // A drag that starts in the map's own window stays with that window until the button is
        // let go; the main window reads it from there. Embedded, the window shares the input.
        if !frame.embedded && self.browser.drag.is_some() && owns_drag {
            self.map_window.drag = Some(frame.drag);
        }
        if let Some(place) = self.map_window.settled(ctx, &frame, self.settings.map_window_rect) {
            self.settings.map_window_rect = Some(place);
            self.settings_changed = true;
        }
    }

    pub(super) fn close_large_map(&mut self) {
        if self.sample_map.view.large {
            self.toggle_large_map();
        }
    }

    /// Adds browser items to the selected track, as Enter and a double-click do: devices to its
    /// chain, files in the Arrangement at the play start marker, in the Launcher from its first
    /// empty slot; without a selected track, on new tracks.
    pub(super) fn add_to_selected(&mut self, items: Vec<BrowserItem>) {
        let Some(target) = self.enter_target(&items, self.selected_track()) else {
            self.status = Status::Hint("Open a project to add to".into());
            return;
        };
        suhina_plugins::trace::timed("adding to a track", || self.drop_items(&items, target, false));
    }

    /// The same placement for Enter, a track header and a system drop without a position.
    pub(super) fn enter_target(&self, items: &[BrowserItem], track: Option<TrackId>) -> Option<DropTarget> {
        let session = self.session()?;
        let project = session.project();
        let track = track.filter(|t| project.tracks.iter().any(|x| x.id == *t));
        let files = items.iter().any(|i| i.kind.is_file_clip());
        Some(match (track, self.shown) {
            (Some(track), _) if !files => DropTarget::Track(track),
            (Some(track), View::Arrangement) => {
                let beat = session.player().map_or(0.0, |p| p.monitor().start_beat());
                DropTarget::Lane { track, beat }
            }
            (Some(track), View::Session) => {
                let column = project.launcher.columns.iter().find(|c| c.track == track);
                let scene = column
                    .and_then(|c| c.slots.iter().position(|s| s.clip.is_none()))
                    .unwrap_or(project.launcher.scenes.len());
                DropTarget::Slot { track, scene }
            }
            (None, View::Arrangement) => DropTarget::NewTracks { beat: Some(0.0), scene: None },
            (None, View::Session) => DropTarget::NewTracks { beat: None, scene: Some(0) },
        })
    }

    pub(super) fn fallback_hint(&self, items: &[BrowserItem]) -> Option<String> {
        let target = self.enter_target(items, self.selected_track())?;
        let project = self.session()?.project();
        let mut audio = false;
        let mut midi = false;
        let mut stems = false;
        for item in items {
            match item.kind {
                drop::ItemKind::Sample if drop::is_stems(item) => stems = true,
                drop::ItemKind::Sample => audio = true,
                drop::ItemKind::Midi => midi = true,
                _ => {}
            }
        }
        let (track, when) = match target {
            DropTarget::Lane { track, .. } => (Some(track), "at the play start marker".into()),
            DropTarget::Slot { track, scene } => (Some(track), format!("in scene {}", scene + 1)),
            DropTarget::NewTracks { scene: Some(_), .. } => (None, "in scene 1".into()),
            DropTarget::NewTracks { .. } => (None, "at the start".into()),
            DropTarget::Track(track) => {
                return Some(format!("Drop as with Enter: {}", project.shown_track_name(track)));
            }
            _ => return None,
        };
        let mut destinations = Vec::new();
        if let Some(track) = track {
            let name = project.shown_track_name(track);
            let t = project.track(track)?;
            let group =
                project.channel_of_track(track).is_some_and(|c| c.role == suhina_engine::model::ChannelRole::Submix);
            if !group && !t.content.audio && !t.content.notes {
                return Some(format!("{name} cannot hold clips. Select an audio or MIDI track."));
            }
            // clip.addFiles keeps an occupied track's kind, puts other files after
            // it and places ordinary files dropped on groups outside the group.
            if audio || midi {
                destinations.push(if group {
                    "new tracks after the regular tracks".into()
                } else if audio && midi {
                    format!("{name} and a new track after it")
                } else if (audio && !t.content.audio || midi && !t.content.notes)
                    && !suhina_session::takes_any_kind(project, track)
                {
                    let kind = if audio { "audio" } else { "MIDI" };
                    format!("a new {kind} track after {name}")
                } else {
                    name.clone()
                });
            }
            if stems {
                destinations.push(if group {
                    format!("a new group in {name}")
                } else {
                    format!("a new group after {name}")
                });
            }
        } else {
            if audio || midi {
                destinations.push("new tracks".into());
            }
            if stems {
                destinations.push("a new group".into());
            }
        }
        let place = format!("{} {when}", destinations.join(" and "));
        Some(format!("Drop as with Enter: {place}"))
    }
}

/// The sample map's own window when nothing says where it was, in points.
pub(super) const MAP_WINDOW_SIZE: [f32; 2] = [900.0, 640.0];

/// How long the map's window must stay put before its place is saved, in seconds.
pub(super) const MAP_WINDOW_SETTLE: f64 = 0.5;

/// The sample map's own window, as the main window keeps track of it.
#[derive(Debug, Default)]
pub(super) struct MapWindow {
    /// Where it opened (`left, top, width, height`), set when it opens; `Some(None)` for the
    /// default place.
    pub(super) opened_at: Option<Option<[i32; 4]>>,
    /// A place it moved to and when, saved when it stays there.
    pub(super) moved: Option<([i32; 4], f64)>,
    /// A drag from the browser that started in this window.
    pub(super) drag: Option<RemoteDrag>,
    /// Whether this window had the keyboard focus in its last frame.
    pub(super) focused: bool,
    /// Whether it was minimised because the main window was, to be restored with it.
    pub(super) minimised_with_main: bool,
    /// Where it is on the desktop (`left, top, width, height`), as its last frame said.
    pub(super) place: Option<[i32; 4]>,
}

/// What a window of Suhina's own beside the main one is made of: the sample map's, the presets'.
pub(super) struct ToolWindow {
    pub(super) id: &'static str,
    pub(super) title: &'static str,
    /// Its size when nothing says where it was, in points, and the least it takes.
    pub(super) size: [f32; 2],
    pub(super) least: [f32; 2],
    /// Where the settings say it was.
    pub(super) saved: Option<[i32; 4]>,
    pub(super) own_frame: crate::kit::own_window::Frame,
}

impl MapWindow {
    /// Draws the window with what `draw` puts in it: above the main window while Suhina is in use,
    /// minimised and restored with it, its keys the main window's. `draw` gets the room, and whether
    /// the window is embedded in the main one (a toolkit without windows of its own, as in tests),
    /// and says whether a setting changed and whether the pointer leaves with a drag.
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        window: &ToolWindow,
        keymap: &crate::settings::keymap::Keymap,
        mut draw: impl FnMut(&mut Ui, Rect, bool) -> (bool, bool),
    ) -> MapWindowFrame {
        let opened_at = *self.opened_at.get_or_insert(window.saved);
        let mut builder = egui::ViewportBuilder::default().with_title(window.title).with_min_inner_size(window.least);
        builder = match opened_at {
            Some([x, y, w, h]) => builder.with_position([x as f32, y as f32]).with_inner_size([w as f32, h as f32]),
            None => builder.with_inner_size(window.size),
        };
        let (main_focused, main_minimised) = ctx.input_for(egui::ViewportId::ROOT, |i| {
            (i.viewport().focused.unwrap_or(false), i.viewport().minimized.unwrap_or(false))
        });
        builder = builder.with_window_level(map_window_level(main_focused, self.focused));
        builder = crate::kit::own_window::builder(builder, window.own_frame);
        let id = egui::ViewportId::from_hash_of(window.id);
        let frame = ctx.show_viewport_immediate(id, builder, |ui, class| {
            let embedded = class == egui::ViewportClass::EmbeddedWindow;
            // Embedded it gets a fixed size. In a window of its own, it is under the system's title
            // bar, on the window's base: `window`'s background, as under the main window.
            let rect = if embedded {
                let rect = Rect::from_min_size(ui.available_rect_before_wrap().min, window.size.into());
                ui.painter().rect_filled(
                    rect,
                    0.0,
                    crate::kit::style_class::surface_or(crate::kit::element::app_fill("window")),
                );
                rect
            } else {
                crate::kit::own_window::base(ui, window.own_frame).under_title_bar()
            };
            ui.allocate_rect(rect, egui::Sense::hover());
            let (changed, manual) = draw(ui, rect, embedded);
            // The window has its own keyboard: its keys run the same actions as the main window's,
            // unless a field in it is being typed in. Embedded, the main window reads them.
            let keys = if embedded || ui.ctx().egui_wants_keyboard_input() {
                Vec::new()
            } else {
                ui.input_mut(|i| keymap.pressed(i, |id| !crate::settings::keymap::piano_roll_only(id)))
            };
            ui.input(|i| MapWindowFrame {
                changed,
                keys,
                embedded,
                close: i.viewport().close_requested(),
                place: match (i.viewport().outer_rect, i.viewport().inner_rect) {
                    (Some(outer), Some(inner)) => Some([
                        outer.min.x.round() as i32,
                        outer.min.y.round() as i32,
                        inner.width().round() as i32,
                        inner.height().round() as i32,
                    ]),
                    _ => None,
                },
                drag: RemoteDrag::read(i, manual),
                time: i.time,
                focused: i.viewport().focused.unwrap_or(false),
            })
        });
        self.focused = frame.focused;
        if frame.place.is_some() {
            self.place = frame.place;
        }
        if !frame.embedded
            && let Some(minimise) = follow_main_minimised(main_minimised, self.minimised_with_main)
        {
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Minimized(minimise));
            self.minimised_with_main = minimise;
        }
        frame
    }

    /// Where the window is, once it has stayed put for a moment somewhere other than `saved`.
    pub(super) fn settled(
        &mut self,
        ctx: &egui::Context,
        frame: &MapWindowFrame,
        saved: Option<[i32; 4]>,
    ) -> Option<[i32; 4]> {
        let place = frame.place.filter(|place| saved != Some(*place))?;
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(MAP_WINDOW_SETTLE));
        match self.moved {
            Some((moved, since)) if moved == place && frame.time - since >= MAP_WINDOW_SETTLE => {
                self.moved = None;
                return Some(place);
            }
            Some((moved, _)) if moved == place => {}
            _ => self.moved = Some((place, frame.time)),
        }
        None
    }
}

/// The sample files among dragged items: what a drag out of the window hands the system.
pub(super) fn drag_out_files(items: &[BrowserItem]) -> Vec<PathBuf> {
    items
        .iter()
        .filter(|i| i.kind == drop::ItemKind::Sample)
        .filter_map(BrowserItem::path)
        .filter(|p| p.is_absolute())
        .collect()
}

/// What the status line says after `library.copyTo`.
pub(super) fn copied_status(result: Result<Value, suhina_session::CommandError>) -> Status {
    let done = match result {
        Ok(done) => done,
        Err(e) => return Status::Error(e.message().to_owned()),
    };
    let count = |key: &str| done[key].as_array().map_or(0, Vec::len);
    let (copied, missing, failed) = (count("copied"), count("missing"), count("failed"));
    let folder = done["folder"].as_str().unwrap_or_default();
    let mut text = format!("Copied {copied} {} to {folder}", if copied == 1 { "sample" } else { "samples" });
    if missing > 0 {
        text.push_str(&format!("; {missing} not found"));
    }
    if failed > 0 {
        text.push_str(&format!("; {failed} could not be copied"));
        return Status::Error(text);
    }
    if missing > 0 { Status::Hint(text) } else { Status::Done(text) }
}

/// What the status line says after `library.moveTo` (#943).
pub(super) fn moved_status(result: Result<Value, suhina_session::CommandError>) -> Status {
    let done = match result {
        Ok(done) => done,
        Err(e) => return Status::Error(e.message().to_owned()),
    };
    let count = |key: &str| done[key].as_array().map_or(0, Vec::len);
    let (moved, missing, kept, failed) = (count("moved"), count("missing"), count("kept"), count("failed"));
    let folder = done["folder"].as_str().unwrap_or_default();
    let mut text = format!("Moved {moved} {} to {folder}", if moved == 1 { "sample" } else { "samples" });
    if kept > 0 {
        text.push_str(&format!("; {kept} left where they are (in that folder already, or played by an open project)"));
    }
    if missing > 0 {
        text.push_str(&format!("; {missing} not found"));
    }
    if failed > 0 {
        text.push_str(&format!("; {failed} could not be moved"));
        return Status::Error(text);
    }
    if missing > 0 || kept > 0 { Status::Hint(text) } else { Status::Done(text) }
}

/// The map window's level: above Suhina's main window while Suhina is the program in use, so a
/// click in the main window does not hide it, and an ordinary window once another program is
/// (#863). egui gives no owner to a viewport, so this stands in for an owned tool window.
pub(super) fn map_window_level(main_focused: bool, map_focused: bool) -> egui::WindowLevel {
    if main_focused || map_focused { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }
}

/// What the map window does when the main window is minimised or restored: `Some(true)` to
/// minimise it along, `Some(false)` to restore it when it went down with the main window.
pub(super) fn follow_main_minimised(main_minimised: bool, minimised_with_main: bool) -> Option<bool> {
    match (main_minimised, minimised_with_main) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// A drag that started in the map's own window, read from that window's input.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct RemoteDrag {
    pub(super) release: Option<(i32, i32)>,
    pub(super) manual: bool,
    /// The pointer on the desktop, in points.
    pub(super) screen: Option<Pos2>,
    pub(super) released: bool,
    pub(super) escape: bool,
    pub(super) ctrl: bool,
}

impl RemoteDrag {
    pub(super) fn read(i: &egui::InputState, manual: bool) -> Self {
        let pointer = drops::release_point(i).or_else(|| i.pointer.latest_pos());
        Self {
            screen: i.viewport().inner_rect.zip(pointer).map(|(r, p)| p + r.min.to_vec2()),
            release: drops::release_position(i),
            released: !i.pointer.primary_down(),
            escape: i.key_pressed(Key::Escape),
            ctrl: i.modifiers.command,
            manual,
        }
    }
}

/// What a frame of the map's own window reports back.
pub(super) struct MapWindowFrame {
    pub(super) changed: bool,
    /// Keymap actions whose keys were pressed in that window.
    pub(super) keys: Vec<String>,
    pub(super) embedded: bool,
    pub(super) close: bool,
    pub(super) place: Option<[i32; 4]>,
    pub(super) drag: RemoteDrag,
    pub(super) time: f64,
    pub(super) focused: bool,
}
