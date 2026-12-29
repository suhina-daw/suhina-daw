// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! File › Export audio. Both sizes and the persistent queue use the same job, with a
//! private selection of tracks, named mixes and ranges that never edits the arrangement.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::Instant,
};

use egui::{Align2, Id, Key, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use suhina_engine::model::{Project, TrackId};
use suhina_session::{ExportProgressSnapshot, ExportStage};

use crate::app::project_dialog::{CloseChoice, panel};
use crate::kit::{
    controls, dialog, menu,
    panel::{self as panels, Inks, Parts},
    table, theme, widgets,
};

mod output;
mod presets;
mod preview;
mod queue;
mod ranges;
mod sources;

use output::Output;
use preview::Preview;
use queue::Queue;
use ranges::{Clock, Range, Unit};
use sources::{Source, Sources};

#[derive(Debug, Clone)]
pub struct ExportDialog {
    output: Output,
    title: String,
    date: String,
    unsaved: bool,
    matrix: bool,
    inspector: bool,
    unit: Unit,
    clock: Clock,
    sources: Sources,
    ranges: Vec<Range>,
    single: Source,
    active: usize,
    preview: Preview,
    more_files: bool,
    queue: Queue,
    presets: presets::Presets,
    pub(super) failure: Option<String>,
    pub(super) started: Option<Instant>,
    pub(super) stage_clock: Option<(Instant, u32)>,
    pub(super) current_file: Option<String>,
    pub busy: bool,
    pub gathering: bool,
    pub progress: ExportProgressSnapshot,
    pub focus: bool,
}

impl ExportDialog {
    pub fn new(path: PathBuf) -> Self {
        let clock = Clock::new(&Project::default(), 48000, None);
        let title = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        Self {
            output: Output::new(&path, clock.rate),
            title,
            date: today(),
            unsaved: false,
            matrix: false,
            inspector: false,
            unit: Unit::Bars,
            ranges: vec![Range::first(&clock)],
            clock,
            sources: Sources::default(),
            single: Source::Main,
            active: 0,
            preview: Preview::default(),
            more_files: false,
            queue: Queue::default(),
            presets: presets::Presets::default(),
            failure: None,
            started: None,
            stage_clock: None,
            current_file: None,
            busy: false,
            gathering: false,
            progress: ExportProgressSnapshot::default(),
            focus: true,
        }
    }
    pub(super) fn opened(
        &mut self,
        project: &Project,
        rate: u32,
        selection: Option<[f64; 2]>,
        tracks: &[TrackId],
        unsaved: bool,
        fresh: bool,
    ) {
        self.clock = Clock::new(project, rate, selection);
        self.unsaved = unsaved;
        self.sources.capture(project, tracks);
        self.date = today();
        self.queue.load();
        self.queue.open = false;
        self.queue.edit = None;
        self.failure = None;
        self.preview = Preview::default();
        self.started = None;
        if fresh {
            let folder = PathBuf::from(&self.output.folder);
            self.output = Output::new(&folder.join(&self.output.file), self.clock.rate);
        }
        if fresh || !self.matrix {
            self.ranges = vec![Range::first(&self.clock)];
            self.active = 0;
        } else {
            for range in &mut self.ranges {
                range.refresh_whole(&self.clock);
            }
        }
        if fresh {
            // Reserve nothing. A late conflict is checked again by the worker.
            let folder = Path::new(&self.output.folder);
            let reserved = self.queue.reserved(None);
            let free = |name: &str| {
                let p = folder.join(name);
                !reserved.contains(&p.to_string_lossy().to_lowercase()) && matches!(p.try_exists(), Ok(false))
            };
            if !free(&self.output.file)
                && let Some(name) = (2..=1024).map(|i| format!("{} ({i}).wav", self.title)).find(|n| free(n))
            {
                self.output.file = name;
            }
            self.open_default_preset(project);
        }
    }
    #[cfg(test)]
    pub(super) fn format(&self) -> String {
        self.output
            .settings(false)
            .ok()
            .and_then(|v| v["formats"][0]["format"].as_str().map(str::to_owned))
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn file_path(&self) -> String {
        Path::new(&self.output.folder).join(&self.output.file).display().to_string().replace('\\', "/")
    }
    pub fn accept_pick(&mut self, path: &Path) {
        self.output.pick(path, self.matrix);
    }
    pub(super) fn folder(&self) -> &str {
        self.queue.edit.as_ref().map_or(&self.output, |e| &e.output).folder.as_str()
    }
    pub(super) fn pick_folder(&mut self, path: &Path) {
        self.queue.edit.as_mut().map_or(&mut self.output, |e| &mut e.output).folder = path.display().to_string();
    }
    pub(super) fn queue_result(&mut self, result: Value) {
        self.queue.receive(result);
        self.queue.open = true;
        self.preview = Preview::default();
        self.failure = None;
    }
    pub(super) fn invalidate(&mut self) {
        self.preview = Preview::default();
    }

    fn switch(&mut self) {
        if self.matrix {
            if let Some(column) = self.ranges.get(self.active)
                && let Some(source) = column.cells.first()
            {
                self.single = *source;
            }
            self.output.compact();
        } else {
            if self.ranges.len() == 1
                && let Some(column) = self.ranges.first_mut()
                && column.cells.len() <= 1
            {
                column.cells = BTreeSet::from([self.single]);
            }
            self.output.enter_matrix();
        }
        self.matrix = !self.matrix;
        self.inspector = false;
        self.invalidate();
    }
}

fn today() -> String {
    suhina_session::backup::file_stamp_now().chars().take(10).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportJob {
    pub command: &'static str,
    pub params: Value,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportChoice {
    Export(ExportJob),
    Browse,
    BrowseFolder,
    Relink(u64, Vec<String>),
    Cancel,
    Background,
}
impl CloseChoice for ExportChoice {
    fn close() -> Self {
        Self::Cancel
    }
}

fn field(ui: &mut Ui, label: &str, value: &mut String, width: f32) -> egui::Response {
    let id = ui.scope_id().with(("export-field", label));
    let r = widgets::text_input(
        ui,
        egui::TextEdit::singleline(value).id(id).desired_width(width).font(theme::ui_font(theme::TEXT_SMALL)),
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), label));
    r
}

fn item(ui: &mut Ui, text: &str, on: bool) -> bool {
    let clicked = menu::item(ui, text, on).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

fn combo<T>(
    ui: &mut Ui,
    label: &str,
    shown: &str,
    width: f32,
    contents: impl FnOnce(&mut Ui) -> Option<T>,
) -> Option<T> {
    let text = egui::RichText::new(shown).font(theme::ui_font(theme::TEXT_SMALL));
    let response = widgets::combo_box(
        ui,
        egui::ComboBox::from_id_salt(label).selected_text(text).width(width).truncate(),
        contents,
    );
    response
        .response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, ui.is_enabled(), format!("{label} {shown}")));
    response.inner.flatten()
}

fn duration(seconds: f64) -> String {
    if seconds > 0.0 && seconds < 0.001 {
        return "<1 ms".into();
    }
    let millis = (seconds * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", millis / 60000, millis / 1000 % 60, millis % 1000)
}

pub fn show_export(ui: &Ui, area: Rect, state: &mut ExportDialog, project: &Project) -> Option<ExportChoice> {
    let style = dialog::enter("export");
    crate::kit::floating::area(ui.ctx(), Id::unique("export-dialog"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            let mut styled = style.ui(ui);
            styled.set_min_size(area.size());
            state.draw(&mut styled, &style, area, project)
        })
        .inner
}

impl ExportDialog {
    fn draw(
        &mut self,
        ui: &mut Ui,
        style: &crate::kit::element::Entered,
        area: Rect,
        p: &Project,
    ) -> Option<ExportChoice> {
        let mut closed: Option<ExportChoice> = None;
        let size = if self.presets.open {
            vec2(464.0, 378.0)
        } else if self.matrix || self.queue.open {
            vec2(1070.0, 688.0)
        } else {
            vec2(708.0, 450.0)
        };
        let inside = panel(ui, style, area, size, "Export audio", &mut closed);
        if !inside.is_positive() {
            return None;
        }
        let escaped = ui.input(|i| i.key_pressed(Key::Escape)) && !egui::Popup::is_any_open(ui.ctx());
        if escaped || closed.is_some() {
            if self.busy && !self.gathering {
                return Some(ExportChoice::Background);
            }
            if escaped && self.presets.open {
                self.presets.open = false;
                return None;
            }
            if escaped && !self.busy && self.queue.open {
                if self.queue.edit.take().is_none() {
                    self.queue.open = false;
                }
                return None;
            }
            return Some(ExportChoice::Cancel);
        }
        if self.queue.poll(ui.ctx(), self.busy) {
            self.invalidate();
        }
        let editing = self.queue.edit.is_some();
        let queue = self.queue.open && !editing;
        let inks = Inks::read("export");
        let mut parts = Parts::new(inside, 32.0, if self.busy { 72.0 } else { 58.0 }, 356.0);
        if !queue && !self.presets.open {
            parts = parts.inspector(if self.matrix || editing { 310.0 } else { 292.0 });
        }
        let painter = ui.painter_at(inside);
        parts.lines(&painter, inks.line);
        let mut choice = None;
        let mut body = widgets::cell(ui, inside, !self.busy);
        body.set_clip_rect(inside.intersect(ui.clip_rect()));
        let before = (self.queue.open, self.queue.edit.is_some(), self.matrix, self.presets.open);
        self.toolbar(&mut body, &parts, &inks);
        if before != (self.queue.open, self.queue.edit.is_some(), self.matrix, self.presets.open) {
            ui.ctx().request_repaint();
            return None;
        }
        if self.presets.open {
            self.preset_panel(&mut body, &parts, &inks, p);
            return None;
        }
        if queue {
            panels::pane(&mut body, parts.middle.shrink(6.0), "queue", 285.0, |ui| {
                choice = self.queue.rows(ui, &inks);
            });
        } else {
            let settings_only = parts.detail.is_none() && self.inspector;
            if !settings_only {
                panels::pane(&mut body, parts.middle.shrink(6.0), "export-ranges", 342.0, |ui| {
                    if let Some(edit) = self.queue.edit.as_ref() {
                        controls::heading(ui, &format!("Job {} · Captured audio", edit.id));
                        controls::note(ui, "Changing output settings keeps the captured project and sources.");
                        self.preview.show(ui, &mut self.more_files, &inks);
                        return;
                    }
                    if !self.matrix {
                        self.sources.compact(ui, &mut self.single);
                        controls::separator(ui);
                    }
                    if let Some(range) = self.ranges.get_mut(self.active) {
                        range.editor(ui, p, &self.clock, &mut self.unit, &inks);
                        if self.matrix {
                            range.markers(ui, p);
                        }
                    }
                    if self.matrix {
                        self.sources.matrix(ui, &self.clock, &mut self.ranges, &mut self.active, &inks);
                    } else {
                        self.output.processing(ui, self.single != Source::Main);
                    }
                });
            }
            if let Some(pane) = parts.detail.or_else(|| settings_only.then_some(parts.middle)) {
                panels::pane(&mut body, pane.shrink(6.0), "export-inspector", 249.0, |ui| {
                    let output = self.queue.edit.as_mut().map_or(&mut self.output, |e| &mut e.output);
                    choice = output.inspector(ui, self.matrix || editing, &mut self.focus);
                    if self.matrix || editing {
                        output.processing(ui, true);
                    }
                    if !editing || settings_only {
                        self.preview.show(ui, &mut self.more_files, &inks);
                    }
                });
            }
            if !self.busy {
                self.refresh(p, ui.ctx());
            }
        }
        if editing != self.queue.edit.is_some() {
            self.invalidate();
            ui.ctx().request_repaint();
            return None;
        }
        self.footer(ui, parts.status, &inks).or(choice)
    }

    fn toolbar(&mut self, ui: &mut Ui, parts: &Parts, inks: &Inks) {
        let mut top = ui.new_child(widgets::centered_row(parts.top));
        let ui = &mut top;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if self.presets.open {
                if controls::button(ui, "Back to export").clicked() {
                    self.presets.open = false;
                }
            } else if self.queue.open {
                if self.queue.edit.is_some() {
                    if controls::button(ui, "Back to queue").clicked() {
                        self.queue.edit = None;
                        self.invalidate();
                    }
                } else if controls::button(ui, "Back to export").clicked() {
                    self.queue.open = false;
                    self.invalidate();
                }
            } else {
                let text = if self.matrix { "Single file" } else { "Render matrix…" };
                if controls::button(ui, text).clicked() {
                    self.switch();
                }
                if controls::button_named(ui, &format!("Queue · {}", self.queue.jobs.len()), "Render queue").clicked()
                {
                    self.queue.open = true;
                    self.queue.load();
                }
                if controls::button(ui, "Presets…").clicked() {
                    self.presets.open = true;
                    self.presets.error.clear();
                    self.presets.removing = false;
                }
            }
            if !self.presets.open
                && parts.detail.is_none()
                && (!self.queue.open || self.queue.edit.is_some())
                && controls::button(ui, if self.inspector { "Sources" } else { "Settings" }).clicked()
            {
                self.inspector = !self.inspector;
            }
            let mut label = if self.presets.open {
                "Export presets".into()
            } else if self.queue.open {
                "Render queue".into()
            } else if self.unsaved {
                format!("{} · Unsaved", self.title)
            } else {
                self.title.clone()
            };
            if !self.presets.open
                && !self.queue.open
                && let Some(name) = &self.presets.applied
            {
                label.push_str(" · ");
                label.push_str(name);
            }
            let rect = ui.available_rect_before_wrap();
            widgets::text_in(
                ui.painter(),
                rect,
                Align2::LEFT_CENTER,
                &label,
                theme::ui_font(theme::TEXT),
                inks.primary,
            );
        });
    }

    fn footer(&mut self, ui: &mut Ui, area: Rect, inks: &Inks) -> Option<ExportChoice> {
        use dialog::Action;
        let area = area.shrink2(vec2(2.0, 4.0));
        let note = Rect::from_min_size(area.min, vec2(area.width(), 21.0));
        let painter = ui.painter_at(area);
        let queue = self.queue.open && self.queue.edit.is_none();
        let compact = area.width() < 315.0;
        let mut buttons = vec![Action::new("Cancel", "Cancel exporting").wide(if compact { 54.0 } else { 64.0 })];
        let count = self.preview.files().map_or(0, |f| f.paths.len());
        let title = if self.queue.edit.is_some() {
            "Save changes".into()
        } else if self.matrix {
            format!("Export {count} file{}", if count == 1 { "" } else { "s" })
        } else {
            "Export".into()
        };
        let mut enabled = true;
        if self.busy {
            buttons.push(Action::new("Continue in background", "Continue in background").wide(150.0));
            self.progress_row(ui, note, inks);
        } else {
            let mut status = note;
            let mut text = if queue {
                format!("{} job{}", self.queue.jobs.len(), if self.queue.jobs.len() == 1 { "" } else { "s" })
            } else {
                self.preview.message()
            };
            let mut color = inks.primary;
            if queue {
                buttons.push(Action::new("Refresh", "Refresh queue").wide(74.0));
                buttons.push(Action::new("Render queue", "Render queued jobs"));
            } else {
                enabled = self.preview.ready();
                if !enabled {
                    color = inks.warning;
                }
                if let Some(files) = self.preview.files()
                    && (files.exists > 0 || files.reserved > 0)
                {
                    let suffix = files.free_suffix;
                    let conflict = files.reserved > 0;
                    let mut right = note.right();
                    if !conflict {
                        let rect = Rect::from_min_size(pos2(right - 84.0, note.top()), vec2(84.0, 21.0));
                        let word = if self.preview.replace { "Undo replace" } else { "Replace" };
                        if widgets::button_with_id(ui, &painter, rect, Id::unique("replace"), word, word, false)
                            .clicked()
                        {
                            self.preview.replace = !self.preview.replace;
                        }
                        right -= 90.0;
                    }
                    if let Some(n) = suffix {
                        let rect = Rect::from_min_size(pos2(right - 84.0, note.top()), vec2(84.0, 21.0));
                        if widgets::button_with_id(
                            ui,
                            &painter,
                            rect,
                            Id::unique("keep"),
                            "Keep both",
                            "Keep both",
                            false,
                        )
                        .clicked()
                        {
                            self.keep_both(n);
                        }
                        right -= 90.0;
                    }
                    status.max.x = right;
                }
                if self.queue.edit.is_none() {
                    buttons.push(
                        Action::new(if compact { "Queue" } else { "Add to queue" }, "Add to queue").wide(if compact {
                            55.0
                        } else {
                            94.0
                        }),
                    );
                }
                buttons.push(
                    Action::new(
                        &title,
                        if !self.matrix && self.queue.edit.is_none() { "Export the mix to the file" } else { &title },
                    )
                    .wide(110.0),
                );
            }
            if let Some(error) = self.failure.as_ref() {
                text.clone_from(error);
                color = inks.error;
            }
            widgets::text_in(&painter, status, Align2::LEFT_CENTER, &text, theme::ui_font(theme::TEXT_SMALL), color);
            let note = ui.interact(status, Id::unique("export-summary"), Sense::hover());
            note.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
            note.on_hover_text(text);
        }
        let clicked = dialog::action_controls(area, &buttons, |i, rect, action| {
            let child = widgets::cell(ui, rect, i == 0 || enabled);
            widgets::button_with_id(
                &child,
                child.painter(),
                rect,
                Id::unique(("export-action", action.label)),
                action.text,
                action.label,
                enabled && i + 1 == buttons.len(),
            )
            .clicked()
        });
        if clicked == Some(0) {
            return Some(ExportChoice::Cancel);
        }
        if self.busy {
            return clicked.map(|_| ExportChoice::Background);
        }
        if queue {
            if clicked == Some(1) {
                self.queue.load();
                self.failure = None;
                return None;
            }
            return clicked.map(|_| ExportChoice::Export(ExportJob { command: "queue.run", params: json!({}) }));
        }
        let shortcut = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Enter));
        if (clicked.is_none() && !shortcut) || !self.preview.ready() {
            return None;
        }
        let job = if self.queue.edit.is_some() {
            "queue.edit"
        } else if clicked == Some(1) {
            "queue.add"
        } else {
            "project.export"
        };
        let mut params = self.preview.request.clone();
        params["overwrite"] = json!(self.preview.replace);
        self.preview.replace = false;
        Some(ExportChoice::Export(ExportJob { command: job, params }))
    }

    fn progress_row(&self, ui: &Ui, note: Rect, inks: &Inks) {
        let painter = ui.painter_at(ui.clip_rect());
        let (text, fraction) = busy_text(self);
        let label = ui.interact(note, Id::unique("export-note"), Sense::hover());
        label.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
        let elapsed = self.started.map_or(0.0, |s| s.elapsed().as_secs_f64());
        let phase = self.stage_clock.map(|(start, rate)| (start.elapsed().as_secs_f64(), rate));
        let timing = if let Some((seconds, rate)) = phase
            && seconds > 0.0
            && fraction > 0.0
            && fraction < 1.0
        {
            let eta = seconds * (1.0 / f64::from(fraction) - 1.0);
            let speed = self.progress.done as f64 / f64::from(rate) / seconds;
            format!("  ·  {} elapsed  ·  {} left in stage  ·  {speed:.2}×", duration(elapsed), duration(eta))
        } else {
            format!("  ·  {} elapsed", duration(elapsed))
        };
        widgets::text_in(
            &painter,
            note,
            Align2::LEFT_CENTER,
            &format!("{text}{timing}"),
            theme::ui_font(theme::TEXT_SMALL),
            inks.primary,
        );
        let bar = Rect::from_min_size(note.left_bottom(), vec2(note.width(), 4.0));
        ui.interact(bar, Id::unique("export-progress"), Sense::hover()).widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, "Export progress");
            info.value = Some(f64::from(self.progress.percent()));
            info
        });
        let track = crate::kit::element::PROGRESS.enter();
        painter.rect_filled(bar, track.radius_or(0.0), track.background());
        painter.rect_filled(
            Rect::from_min_size(bar.min, vec2(bar.width() * fraction, bar.height())),
            track.radius_or(0.0),
            crate::kit::element::PROGRESS_FILL.enter().background(),
        );
        if let Some(file) = &self.current_file {
            table::path_cell(
                ui,
                &painter,
                note.translate(vec2(0.0, 26.0)),
                Id::unique("current-output"),
                file,
                theme::ui_font(theme::TEXT_SMALL),
                inks.secondary,
            );
        }
    }
}

/// The line the dialog shows while an export runs, with the bar's fraction: Preparing… before
/// the render knows its length, the rendered percentage while it renders, and the encoded
/// percentage while the file is written.
fn busy_text(state: &ExportDialog) -> (String, f32) {
    if state.gathering {
        return ("Preparing plug-ins…".to_string(), 0.0);
    }
    let snapshot = state.progress;
    let fraction = snapshot.fraction().clamp(0.0, 1.0);
    let text = match snapshot.stage {
        ExportStage::Preparing => "Preparing export…".to_string(),
        ExportStage::Rendering => format!("Exporting… rendering {}%", snapshot.percent()),
        ExportStage::Encoding => format!("Exporting… encoding {}%", snapshot.percent()),
        ExportStage::Finished => "Exporting… 100%".to_string(),
    };
    (text, fraction)
}

/// `path` with its extension swapped for `ext`, keeping the folder and the rest of the name —
/// the text the user sees stays theirs, its separators included (a rebuild through `Path` would
/// swap them for this platform's own, showing a Windows path differently than it went in); a
/// path with no file name ("", "/", a folder's own, ".") stays as it is.
fn with_extension(path: &str, ext: &str) -> String {
    let path = path.trim();
    // The file's part starts after the last separator of either kind.
    let file_at = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let file = &path[file_at..];
    if file.is_empty() {
        return path.to_string();
    }
    match file.rfind('.') {
        Some(dot) if !file[..dot].chars().all(|c| c == '.') => format!("{}.{}", &path[..file_at + dot], ext),
        Some(_) => path.to_string(), // ".", "..": no stem to keep an extension off.
        None => format!("{path}.{ext}"),
    }
}

#[cfg(test)]
#[path = "export_dialog_tests.rs"]
mod tests;
