// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Arrangement view's mixer in the window (`docs/spec/arrangement-mixer.md`): whether it
//! shows, its height and splitter, what it shares with the settings and with the Arrangement
//! view's selection. The panel itself is [`crate::session::mixer_panel`].

use super::*;
use crate::session::mixer_panel;
use crate::settings::view_settings::MIXER_HEIGHTS;

/// Said once in the status bar while the mixer is on and there is no room to draw it.
const TOO_LOW: &str = "The window is too low for the mixer";

impl App {
    /// Whether the mixer belongs in the window now: on, in the Arrangement view, with nothing
    /// pulled to the top over that view.
    pub(super) fn mixer_wanted(&self, has_project: bool) -> bool {
        has_project
            && self.shown == View::Arrangement
            && self.settings.view.arrangement_mixer
            && !(self.detail_open && self.detail_pulled)
    }

    /// The content height the mixer asks the window's grid for, its headers and its strips; and
    /// the least it is drawn at with the height it leaves the timeline.
    pub(super) fn mixer_size(&self) -> (f32, (f32, f32)) {
        let strips = if self.view.panel.dragged.is_some() {
            self.view.panel.strips()
        } else {
            self.settings.view.arrangement_mixer_height as f32
        };
        let room = mixer_panel::header_room();
        (strips + room, (MIXER_HEIGHTS.0 as f32 + room, MIN_VIEW))
    }

    /// Whether the mixer of the view on show is on.
    pub(super) fn mixer_on(&self) -> bool {
        match self.shown {
            View::Arrangement => self.settings.view.arrangement_mixer,
            View::Session => self.settings.view.launcher_mixer,
        }
    }

    /// Shows the mixer of the view on show, or hides it: each view has its own.
    pub(super) fn toggle_mixer(&mut self) {
        match self.shown {
            View::Arrangement => self.show_arrangement_mixer(None),
            View::Session => {
                self.settings.view.launcher_mixer = !self.settings.view.launcher_mixer;
                self.settings_changed = true;
            }
        }
    }

    /// Shows or hides the strips' I/O sections, as the I/O button over Main's strip does.
    pub(super) fn toggle_mixer_io(&mut self) {
        self.mixer_setup();
        match self.shown {
            View::Arrangement => {
                let height = self.view.panel.height;
                session_view::toggle_panel_io(&mut self.view, height);
            }
            View::Session => {
                let height = self.view.mixer_height;
                session_view::toggle_io(&mut self.view, height);
            }
        }
        self.session_view_done();
    }

    /// Shows or hides the Arrangement view's mixer; `None` turns it over.
    pub(super) fn show_arrangement_mixer(&mut self, show: Option<bool>) {
        let show = show.unwrap_or(!self.settings.view.arrangement_mixer);
        if show != self.settings.view.arrangement_mixer {
            self.settings.view.arrangement_mixer = show;
            self.settings_changed = true;
        }
    }

    /// Notes where the mixer is drawn this frame, and says once when it is `left_out` for want of
    /// room.
    pub(super) fn note_mixer(&mut self, rect: Option<Rect>, left_out: bool) {
        self.mixer_rect = rect;
        if left_out && !self.mixer_missing {
            self.status = Status::Hint(TOO_LOW.into());
        }
        self.mixer_missing = left_out;
    }

    /// The panel over or beside the detail area's splitter: the mixer where it lies between the
    /// `main` view and the area's place `detail`, else the view.
    pub(super) fn beside_detail(&self, main: Rect, detail: Rect) -> Rect {
        let between = |mixer: &Rect| {
            (main.bottom() <= mixer.top() + 0.5 && mixer.bottom() <= detail.top() + 0.5)
                || (detail.bottom() <= mixer.top() + 0.5 && mixer.bottom() <= main.top() + 0.5)
        };
        self.mixer_rect.filter(between).unwrap_or(main)
    }

    /// What both mixers' strips take from the settings and the window before they are drawn.
    pub(super) fn mixer_setup(&mut self) {
        self.view.knobs = self.settings.mixer_controls == MixerControls::Knob;
        // Both views fold the same groups: the Arrangement view keeps them.
        self.view.folded = self.arrangement.folds.groups();
        let settings = &self.settings.view;
        let restore = |height: u32| Some(height as f32).filter(|height| *height > 0.0);
        self.view.mixer_height = settings.mixer_height as f32;
        self.view.strip_fader = settings.strip_fader as f32;
        self.view.show_io = settings.mixer_io;
        self.view.return_width = f32::from(settings.return_width);
        self.view.hide_inserts = !settings.mixer_inserts;
        self.view.number_inserts = settings.mixer_insert_numbers;
        self.view.hide_sends = !settings.mixer_sends;
        self.view.mixer_hidden = !settings.launcher_mixer;
        self.view.io_restore = restore(settings.mixer_io_restore);
        self.view.panel.height = settings.arrangement_mixer_height as f32;
        self.view.panel.io_restore = restore(settings.arrangement_mixer_io_restore);
        self.view.device_picks = self.device_picks();
        // Both views select the same tracks (#208): the Arrangement view keeps them.
        self.view.selected_tracks.clone_from(&self.arrangement.selected_tracks);
    }

    /// Does what a click in a strip's device list asked for.
    pub(super) fn strip_device_event(&mut self, actions: &mut Vec<Action>) {
        match self.view.device_event.take() {
            Some(session_view::DeviceEvent::Pick { track, index, add, run }) => {
                self.pick_device(track, detail_view::DeviceAt::at(index), add, run);
            }
            Some(session_view::DeviceEvent::Open { track, index, plugin }) => {
                self.pick_device(track, detail_view::DeviceAt::at(index), false, false);
                if plugin {
                    actions.push(Action::new("device.openEditor", json!({ "track": track.0, "device": index })));
                }
            }
            None => {}
        }
    }

    /// Draws the mixer in `rect`, with its splitter in the gap between it and the `main` view
    /// when its height `follows` it, and takes what was clicked in it to the Arrangement view.
    pub(super) fn mixer_area(
        &mut self,
        ui: &mut Ui,
        (main, rect, follows): (Rect, Rect, bool),
        grid: &TrackGrid,
        actions: &mut Vec<Action>,
    ) {
        self.mixer_setup();
        let panel = crate::kit::element::WORKSPACE_PANEL.id("panel-mixer").attribute("kind", "mixer").enter();
        let inside = panel.paint(ui.painter(), rect).content;
        // Nothing selected in the Arrangement view lights no strip; the Launcher keeps its own.
        let launcher = self.view.selected;
        if !launcher.is_some_and(|track| self.view.selected_tracks.contains(&track)) {
            self.view.selected = self.view.selected_tracks.first().copied();
        }
        let before = (self.view.selected, self.view.selected_tracks.clone());
        {
            let styled = panel.ui(ui);
            let mut styled = styled.clipped_to(inside);
            in_region(&mut styled, inside, |ui| mixer_panel::show(ui, grid, &mut self.view, actions));
        }
        let picked = std::mem::take(&mut self.view.devices_clicked);
        if picked || before != (self.view.selected, self.view.selected_tracks.clone()) {
            let (shift, command) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
            let shown = self.view.selected;
            self.arrangement.take_strip_selection(&self.view.selected_tracks, shown, (shift, command), picked);
            // The strip clicked is in view already.
            self.view.panel.followed.clone_from(&self.view.selected_tracks);
            self.arrangement.devices_clicked |= picked;
        } else {
            self.view.selected = launcher;
        }
        // What is dragged over a strip has its target: the timeline does not look for another.
        if self.view.drop.as_ref().is_some_and(|probe| probe.target.is_some()) {
            self.arrangement.drop.clone_from(&self.view.drop);
        }
        self.strip_device_event(actions);
        if self.view.folded != self.arrangement.folds.groups() {
            self.arrangement.folds.set_groups(&self.view.folded);
        }
        // The splitter lies in the gap outside the panel, whose box would cut it away.
        drop(panel);
        if follows {
            self.mixer_splitter(ui, main, rect, inside);
        }
        self.session_view_done();
    }

    /// The splitter over the mixer: a drag sizes the strips, no taller than leaves the timeline
    /// its least height, and a double-click gives the default height back.
    fn mixer_splitter(&mut self, ui: &Ui, main: Rect, rect: Rect, inside: Rect) {
        let strip = crate::kit::native_css::splitter_between(rect, main, SPLITTER);
        if !strip.is_positive() {
            return;
        }
        let strips = inside.height() - mixer_panel::header_room();
        let least = MIXER_HEIGHTS.0 as f32;
        let most = (strips + main.height() - MIN_VIEW).clamp(least, MIXER_HEIGHTS.2 as f32);
        let divider = crate::kit::divider::show(
            ui,
            crate::kit::divider::Divider {
                name: "mixer-panel-splitter",
                key: Id::unique("mixer-panel-splitter"),
                strip,
                across: false,
                label: "Mixer height",
                size: strips,
                grows_forward: rect.center().y < main.center().y,
                bounds: (least, most),
                closed: false,
            },
        );
        let panel = &mut self.view.panel;
        if divider.response.double_clicked() {
            panel.dragged = None;
            panel.height = MIXER_HEIGHTS.1 as f32;
            panel.io_restore = None;
        } else if let Some(size) = divider.size {
            panel.dragged = Some(size);
            ui.ctx().request_repaint();
        } else if let Some(size) = panel.dragged.take() {
            panel.height = size.round();
            // A height set by hand stays when the I/O sections are hidden.
            panel.io_restore = None;
        }
        detail_area::paint_splitter(ui, strip, &divider.style, false);
    }
}
