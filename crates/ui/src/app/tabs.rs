// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Project tabs: the tab row, Ctrl+Tab's switcher, and what each tab keeps of the views.

use super::*;
use crate::kit::floating_list;

impl App {
    /// Puts the shown project's view state aside, under its id.
    pub(super) fn stash_shown(&mut self) {
        let Some(id) = self.shown_project.take() else { return };
        self.remember_piano_roll_window();
        if self.projects.get(id).is_none() {
            return;
        }
        let device_changes = self.projects.get(id).map_or(0, |session| session.change_count());
        let stash = Stash {
            view: std::mem::take(&mut self.view),
            arrangement: Some(std::mem::take(&mut self.arrangement)),
            selected_device: self.selected_device.take(),
            device_focus: std::mem::take(&mut self.device_focus),
            device_picks: std::mem::take(&mut self.device_picks),
            device_changes,
            piano_roll: std::mem::take(&mut self.piano_roll),
            // The removal is another project's: its undo and redo say nothing here.
            revision: self.revision,
            timeline: self.timeline.take(),
            waveforms: std::mem::take(&mut self.waveforms),
        };
        self.pending_device_remove = None;
        self.stashes.insert(id, stash);
    }

    /// Shows project `id` with `stash` as its view state; the window's own preferences (the
    /// header column's side and width) carry over.
    pub(super) fn restore(&mut self, id: ProjectId, stash: Stash) {
        let (headers_left, header_width) = (self.arrangement.headers_left, self.arrangement.header_width);
        let returns_hidden = self.arrangement.returns_hidden;
        let buses_hidden = self.arrangement.buses_hidden;
        let waveform_zoom = self.arrangement.waveform_zoom;
        self.view = stash.view;
        let first_shown = stash.arrangement.is_none();
        self.arrangement = stash.arrangement.unwrap_or_default();
        // A project shown for the first time (new, opened, imported) starts on the default grid
        // of Settings, not the built-in one.
        if first_shown {
            self.arrangement.grid =
                crate::detail::piano_roll_grid::PianoGrid::from_setting(self.settings.view.default_grid);
        }
        self.arrangement.headers_left = headers_left;
        self.arrangement.returns_hidden = returns_hidden;
        self.arrangement.buses_hidden = buses_hidden;
        self.arrangement.waveform_zoom = waveform_zoom;
        self.arrangement.waveform_appearance = self.settings.view.waveform;
        self.arrangement.audio_color_strength = self.settings.view.audio_color_strength;
        self.arrangement.header_color_strength = self.settings.view.header_color_strength;
        self.arrangement.header_width = header_width;
        self.selected_device = stash.selected_device;
        self.device_focus = stash.device_focus;
        self.device_picks = stash.device_picks;
        self.piano_roll = stash.piano_roll;
        self.apply_piano_roll_window();
        self.reconcile_device_picks(stash.device_changes);
        self.reconcile_piano_roll();
        self.revision = stash.revision.wrapping_add(1);
        self.timeline = stash.timeline;
        self.waveforms = stash.waveforms;
        self.shown_project = Some(id);
    }

    fn remember_piano_roll_window(&mut self) {
        self.piano_roll_window = PianoRollWindow {
            quantize: self.piano_roll.quantize,
            tools: self.piano_roll.tools.clone(),
            tools_open: self.piano_roll.tools_open,
            tools_tab: self.piano_roll.tools_tab,
            transform: self.piano_roll.transform,
        };
    }

    fn apply_piano_roll_window(&mut self) {
        self.piano_roll.quantize = self.piano_roll_window.quantize;
        self.piano_roll.tools = self.piano_roll_window.tools.clone();
        self.piano_roll.tools_open = self.piano_roll_window.tools_open;
        self.piano_roll.tools_tab = self.piano_roll_window.tools_tab;
        self.piano_roll.transform = self.piano_roll_window.transform;
    }

    /// A project can change while its tab is inactive (an agent's command names it). Every pick
    /// is checked against the project now, not only the primary one. A project whose edits moved
    /// devices between indices gives up its picks rather than targeting the devices now there.
    pub(super) fn reconcile_device_picks(&mut self, stashed_changes: u64) {
        let Some(session) = self.session() else {
            self.device_picks.clear();
            self.selected_device = None;
            self.device_focus = false;
            return;
        };
        if session.change_count() != stashed_changes {
            self.device_picks.clear();
            self.selected_device = None;
            self.device_focus = false;
            return;
        }
        let project = session.project();
        let valid: Vec<(TrackId, detail_view::DeviceAt)> = self
            .device_picks
            .iter()
            .filter(|(track, at)| {
                project
                    .channel_of_track(*track)
                    .is_some_and(|channel| suhina_engine::model::device_at(&channel.devices, &at.0).is_some())
            })
            .cloned()
            .collect();
        self.device_picks = valid;
        if !self.device_picks.iter().any(|pick| Some(pick) == self.selected_device.as_ref()) {
            self.selected_device = self.device_picks.first().cloned();
        }
        if self.selected_device.is_none() {
            self.device_focus = false;
        }
    }

    /// A project can change while its tab is inactive; the stashed note indices must follow
    /// their notes before the first key of the restored tab reads them.
    pub(super) fn reconcile_piano_roll(&mut self) {
        let Some(address) = self.piano_roll.shown_address().cloned() else { return };
        let Some(track) = address.get("track").and_then(serde_json::Value::as_u64).and_then(|n| u32::try_from(n).ok())
        else {
            self.piano_roll.hide();
            return;
        };
        let track = TrackId(track);
        let at = if let Some(clip) = address.get("clip").and_then(serde_json::Value::as_u64) {
            u32::try_from(clip).ok().map(ClipId).map(|clip| detail_view::ClipRef::Arrangement(track, clip))
        } else {
            address
                .get("scene")
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .map(|scene| detail_view::ClipRef::Slot(track, scene))
        };
        let Some(at) = at else {
            self.piano_roll.hide();
            return;
        };
        let Some(clip) = self.piano_clip(Some(at)) else {
            self.piano_roll.hide();
            return;
        };
        self.piano_roll.reconcile_selection(&clip.notes);
    }

    /// Follows a change of the active project (a tab switched or closed): swaps the view state
    /// and asks the app for an audio output when the newly active project has none.
    pub(super) fn follow_active(&mut self, ctx: &egui::Context) {
        // A source editor belongs to the project it was opened from: it goes with that project.
        if self.source_editor.as_ref().is_some_and(|editor| self.projects.get(editor.project).is_none()) {
            self.source_editor = None;
            self.quit_after_source_editor = false;
        }
        let active = self.projects.active();
        if active == self.shown_project {
            return;
        }
        self.audio_preparation_hidden = false;
        // The carry and its hover name a slot or clip in the project being left: with another
        // project active, their release would copy in the new project's coordinates. They let
        // go as the switch does, and so does a device drag that started on the last frame and
        // is not taken up yet, and an arrangement clip's drag, which would come back with the
        // project's view state and be carried by a later switch to the Launcher view.
        self.carry = None;
        self.switch_hover = None;
        self.device_carry = None;
        // The Configure dialog is for a device of the project being left, not one at the same
        // address in the project becoming active.
        crate::detail::detail_view::close_configure(ctx);
        self.plugin_configure = None;
        self.plugin_configure_project = None;
        ctx.data_mut(|d| d.remove::<(TrackId, usize)>(egui::Id::unique(crate::interaction::drop::DEVICE_CARRY)));
        self.arrangement.cancel_gesture();
        // The audio editor's marker drag and its zoom belong to a clip of the project being left;
        // a clip of the same address in the next one must not take the drag's release.
        self.audio_editor.forget_clip();
        self.stash_shown();
        for gone in self.stashes.keys().copied().filter(|id| self.projects.get(*id).is_none()).collect::<Vec<_>>() {
            self.stashes.remove(&gone);
        }
        match active {
            Some(id) => {
                let stash = self.stashes.remove(&id).unwrap_or_default();
                self.restore(id, stash);
                if self.projects.get(id).is_some_and(|s| s.player().is_none()) {
                    self.player_request = Some(id);
                }
            }
            None => {
                self.shown_project = None;
                self.view = SessionViewState::default();
                self.timeline = None;
                // A remembered agent decision lasts only while a project is open.
                self.expire_agent_decision();
            }
        }
    }

    /// The project switcher, while Ctrl+Tab holds it open: the open projects, the one picked
    /// lit. Letting go of Ctrl (Cmd) switches to it, a click on one switches there, Escape
    /// leaves the project as it is.
    pub(super) fn tab_switcher_ui(&mut self, ctx: &egui::Context) {
        let Some(picked) = self.tab_switcher else { return };
        let ids = self.projects.ids();
        if ids.len() < 2 || picked >= ids.len() {
            self.tab_switcher = None;
            return;
        }
        let (held, escape) = ctx.input(|i| (i.modifiers.command, i.key_pressed(egui::Key::Escape)));
        if escape {
            self.tab_switcher = None;
            return;
        }
        // Down and Up move through the list too, as Tab and Shift+Tab do; the keys go no further
        // while it is open (#681).
        let (down, up) = floating_list::take_arrow_moves(ctx);
        let picked = floating_list::step(picked, ids.len(), down, up);
        self.tab_switcher = Some(picked);
        let rows: Vec<floating_list::Row> = ids
            .iter()
            .map(|id| {
                let name = self.projects.name(*id).unwrap_or("Untitled").to_string();
                let source = self
                    .projects
                    .get(*id)
                    .and_then(Session::source)
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "Not saved yet".into());
                floating_list::Row {
                    text: format!("{name}\n{source}"),
                    tag: None,
                    label: format!("Switch to {name}"),
                    menu: false,
                }
            })
            .collect();
        let look =
            floating_list::Look { width: 360.0, row_height: 34.0, visible_rows: rows.len(), fixed_height: false };
        let hint = crate::kit::element::hint_ink();
        let heading = |ui: &mut Ui| {
            ui.label(egui::RichText::new("Open projects").color(hint).size(theme::TEXT_SMALL));
        };
        let chosen = floating_list::show(
            ctx,
            egui::Id::unique("project-switcher"),
            look,
            heading,
            |_: &mut Ui| {},
            &rows,
            Some(picked),
            down + up > 0,
            |_, _| {},
        )
        .clicked;
        // Ctrl let go (or a click): to the picked project.
        let to = chosen.or((!held).then_some(picked));
        if let Some(place) = to {
            self.tab_switcher = None;
            if let Some(id) = ids.get(place)
                && self.projects.active() != Some(*id)
            {
                self.run(&Action::new("project.switch", json!({ "project": id.0 })));
            }
        }
    }

    /// The tab row: one tab per open project, the active one lit; a tab's × closes it.
    pub(super) fn tab_row(
        &mut self,
        ui: &mut Ui,
        style_class: &crate::kit::element::Entered,
        actions: &mut Vec<Action>,
    ) {
        use crate::kit::native_css::row::{self, Bar, Item};
        let mut styled_ui = style_class.ui(ui);
        let ui = &mut *styled_ui;
        // The row's own background, over the window's (#1233); without a sheet, the native line
        // under the row. The tabs are laid out in its whole box, inside its border and padding.
        let whole = ui.max_rect();
        if style_class.style().is_some() {
            style_class.paint(ui.painter(), whole);
        } else {
            super::native_line(ui.painter(), style_class, whole);
        }
        ui.allocate_rect(whole, Sense::hover());
        let painter = ui.painter_at(whole);
        let active = self.projects.active();
        let (ink, hint, caption) =
            (style_class.color(), crate::kit::element::hint_ink(), crate::kit::element::caption_ink());
        // Each tab as wide as its name, its close button inside it, in one row (#1372).
        let tabs: Vec<_> = self
            .projects
            .ids()
            .into_iter()
            .map(|id| {
                let name = self.projects.name(id).unwrap_or("Untitled").to_string();
                let unsaved = self.projects.get(id).is_some_and(Session::has_unsaved_changes);
                let shown = if unsaved { format!("{name} •") } else { name.clone() };
                let galley = widgets::fitted(&painter, &shown, theme::ui_font(theme::TEXT), ink, 180.0);
                (id, name, galley)
            })
            .collect();
        let items: Vec<_> = tabs
            .iter()
            .map(|(id, _, galley)| {
                Item::new("project-tab").flag("selected", Some(*id) == active).width(galley.size().x + PAD * 2.0 + 16.0)
            })
            .collect();
        let Some(laid) = row::row(&Bar::of(style_class, whole.size()), &items) else { return };
        for (index, (id, name, galley)) in tabs.into_iter().enumerate() {
            let Some(tab) = laid.at(index, whole.min) else { continue };
            let element =
                crate::kit::element::PROJECT_TAB.attr(crate::kit::element::Selected, Some(id) == active).enter();
            // The name and the close button lie in the tab's content box, inside its border and
            // padding.
            let content = element.content_in(tab);
            let close =
                Rect::from_center_size(Pos2::new(content.right() - PAD - 4.0, tab.center().y), Vec2::splat(12.0));
            let response = widgets::button_area(ui, tab, Id::unique(("tab", id.0)), format!("Tab {name}"));
            let close_response =
                widgets::button_area(ui, close, Id::unique(("close-tab", id.0)), format!("Close {name}"));
            if close_response.clicked() || response.middle_clicked() {
                actions.push(Action::new("project.close", json!({ "project": id.0 })));
            } else if response.clicked() && Some(id) != active {
                actions.push(Action::new("project.switch", json!({ "project": id.0 })));
            }
            let lit = motion::toward(ui.ctx(), response.id.with("active"), Some(id) == active, motion::VALUE);
            let fill_of = crate::kit::element::app_fill;
            let idle = motion::mix(
                crate::kit::style_class::surface_or(fill_of("window")),
                fill_of("panel-hover"),
                widgets::hover(ui, &response),
            );
            let fill = motion::mix(idle, crate::kit::style_class::surface_or(fill_of("panel")), lit);
            element.paint_with(&painter, tab, crate::kit::element::Native { radius: 0.0, fill });
            // The shown tab stands out unless a rule colors the tab itself; the row's `color` does not.
            let text = element.own_color_or(motion::mix(caption, ink, lit));
            widgets::paint_text(
                &painter,
                Pos2::new(content.left() + PAD, tab.center().y - galley.size().y / 2.0),
                galley,
                text,
            );
            let cross = motion::mix(hint, ink, widgets::hover(ui, &close_response));
            let c = close.center();
            for (a, b) in [(Vec2::new(-3.0, -3.0), Vec2::new(3.0, 3.0)), (Vec2::new(-3.0, 3.0), Vec2::new(3.0, -3.0))] {
                painter.line_segment([c + a, c + b], theme::hairline(cross));
            }
            painter.vline(tab.right() + 0.5, tab.y_range(), theme::hairline(element.border()));
        }
    }

    /// The question asked when a project is dropped while another is open.
    pub(super) fn open_prompt_bar(&mut self, ui: &mut Ui) {
        let Some(path) = self.open_prompt.clone() else { return };
        let bar = ui.max_rect();
        ui.painter().rect_filled(bar, 0.0, crate::kit::style_class::surface_or(crate::kit::element::app_fill("panel")));
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().to_string());
        let current = self.projects.active().and_then(|id| self.projects.name(id)).unwrap_or("the project").to_string();
        let mut choice = None;
        let mut cancel = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(Vec2::new(PAD, 6.0))), |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(egui::RichText::new(format!("Open {name}:")).color(crate::kit::element::name_ink()));
                if crate::kit::controls::button(ui, "In a new tab").clicked() {
                    choice = Some(OpenAs::NewTab);
                }
                if crate::kit::controls::button(ui, &format!("In place of {current}")).clicked() {
                    choice = Some(OpenAs::Replace);
                }
                if crate::kit::controls::button(ui, "Cancel").clicked() {
                    cancel = true;
                }
                if crate::kit::controls::check_box(ui, "Remember", self.remember_choice).clicked() {
                    self.remember_choice = !self.remember_choice;
                }
            });
        });
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            cancel = true;
        }
        if let Some(how) = choice {
            if self.remember_choice {
                self.settings.on_open = match how {
                    OpenAs::NewTab => OnOpen::NewTab,
                    OpenAs::Replace => OnOpen::Replace,
                };
                self.settings_changed = true;
            }
            self.open_as(path, how);
            self.open_prompt = None;
            self.remember_choice = false;
        } else if cancel {
            self.open_prompt = None;
            self.remember_choice = false;
        }
    }

    /// The question asked when a zipped project is opened: where to unpack it. The folder field
    /// starts beside the zip; Unpack and open writes it there and opens the project from it.
    pub(super) fn zip_prompt_bar(&mut self, ui: &mut Ui) {
        let Some(prompt) = self.zip_prompt.as_mut() else { return };
        let bar = ui.max_rect();
        ui.painter().rect_filled(bar, 0.0, crate::kit::style_class::surface_or(crate::kit::element::app_fill("panel")));
        let mut unpack = false;
        let mut cancel = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(Vec2::new(PAD, 6.0))), |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(egui::RichText::new(prompt.summary()).color(crate::kit::element::name_ink()));
                let field = crate::kit::widgets::text_input(
                    ui,
                    egui::TextEdit::singleline(&mut prompt.into).desired_width(320.0),
                );
                field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Unpack into folder"));
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    unpack = true;
                }
                if crate::kit::controls::button(ui, "Unpack and open").clicked() {
                    unpack = true;
                }
                if crate::kit::controls::button(ui, "Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            cancel = true;
        }
        if cancel {
            self.zip_prompt = None;
        } else if unpack && let Some(prompt) = self.zip_prompt.take() {
            let into = std::path::PathBuf::from(prompt.into.trim());
            match suhina_session::extract_zipped_project(&prompt.zip, &into) {
                Ok(project) => self.request_open(project),
                Err(e) => {
                    self.status = Status::Error(e);
                    self.zip_prompt = Some(prompt);
                }
            }
        }
    }
}

/// A zipped project waiting to be unpacked: the zip, what it holds and the folder typed so far.
pub(crate) struct ZipPrompt {
    pub zip: std::path::PathBuf,
    found: suhina_session::ZippedProject,
    pub into: String,
}

impl ZipPrompt {
    pub fn new(zip: std::path::PathBuf, found: suhina_session::ZippedProject) -> Self {
        let into = suhina_session::default_extract_folder(&zip).display().to_string();
        Self { zip, found, into }
    }

    /// "Unpack Song.zip (Song.flp and 24 more files, 50 MB) into:"
    pub fn summary(&self) -> String {
        let name =
            self.zip.file_name().map_or_else(|| self.zip.display().to_string(), |n| n.to_string_lossy().into_owned());
        let project = self.found.project.rsplit('/').next().unwrap_or(&self.found.project);
        let more = self.found.files.saturating_sub(1);
        let size = self.found.bytes as f64 / 1_000_000.0;
        format!("Unpack {name} ({project} and {more} more files, {size:.0} MB) into:")
    }
}
