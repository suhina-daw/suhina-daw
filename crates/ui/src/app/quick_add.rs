// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The quick-add palette (`docs/spec/browser.md` › Quick add): a shortcut opens a search field
//! in the middle of the window, and Enter adds what was found to the selected track, or as a
//! clip on a new track at the palette's place. Each choice is one of the commands the browser's
//! drops run, so agents and the CLI do the same.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;

use suhina_library::Item;
use suhina_plugins::scan::PluginFormat;
use suhina_session::{Category, Found, PreparedSearch};

use super::*;
use crate::kit::floating_list;

/// At most this many results are asked for, per kind, and listed.
const LIMIT: usize = 200;

/// The palette's width, in points.
const WIDTH: f32 = 460.0;

/// The rows that show at once, whatever the search finds; the rest scroll.
const VISIBLE_ROWS: usize = 12;

/// The kinds of item the buttons under the list narrow the search to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Instruments,
    Effects,
    /// Samples and MIDI files: what becomes a clip.
    Samples,
    Presets,
}

impl Kind {
    pub(super) const ALL: [Kind; 4] = [Self::Instruments, Self::Effects, Self::Samples, Self::Presets];

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Instruments => "Instruments",
            Self::Effects => "Effects",
            Self::Samples => "Samples",
            Self::Presets => "Presets",
        }
    }

    /// The browser's categories it searches.
    fn categories(self) -> &'static [Category] {
        match self {
            Self::Instruments => &[Category::Instruments],
            Self::Effects => &[Category::Effects],
            Self::Samples => &[Category::Samples, Category::Midi],
            Self::Presets => &[Category::Presets],
        }
    }

    /// Whether it lists plug-ins, so the format buttons mean something.
    fn has_plugins(self) -> bool {
        matches!(self, Self::Instruments | Self::Effects)
    }
}

/// What the palette's buttons narrow the list to. Kept while the window is open, so the next
/// palette starts where the last one was left. Nothing chosen means everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Filter {
    pub(super) kinds: Vec<Kind>,
    pub(super) formats: Vec<PluginFormat>,
}

impl Filter {
    /// The kinds explicitly chosen that this palette can list: the device kinds in a
    /// device-only palette, every kind otherwise.
    fn kinds_on(&self, devices_only: bool) -> impl Iterator<Item = Kind> + '_ {
        Kind::ALL
            .into_iter()
            .filter(move |k| !devices_only || *k != Kind::Samples)
            .filter(move |k| self.kinds.contains(k))
    }

    /// The kinds to list: those chosen, or every kind this palette can list when none is chosen
    /// (or a device-only palette would otherwise have only samples chosen).
    fn kinds(&self, devices_only: bool) -> Vec<Kind> {
        let chosen: Vec<Kind> = self.kinds_on(devices_only).collect();
        if chosen.is_empty() {
            Kind::ALL.into_iter().filter(|k| !devices_only || *k != Kind::Samples).collect()
        } else {
            chosen
        }
    }

    /// The categories to search, in the order their results are listed.
    fn categories(&self, devices_only: bool) -> Vec<Category> {
        if !devices_only && self.kinds.is_empty() {
            return vec![Category::All];
        }
        self.kinds(devices_only).into_iter().flat_map(|k| k.categories().iter().copied()).collect()
    }

    /// Whether the format buttons show: with instruments or effects chosen.
    pub(super) fn shows_formats(&self, devices_only: bool) -> bool {
        self.kinds_on(devices_only).any(|k| k.has_plugins())
    }

    /// Whether `found` passes the format buttons: a plug-in of a chosen format, or anything that
    /// is not a plug-in. While the format buttons are hidden, every format passes.
    pub(super) fn keeps(&self, found: &Found, devices_only: bool) -> bool {
        match found.format {
            Some(format) if self.shows_formats(devices_only) && !self.formats.is_empty() => {
                self.formats.contains(&format)
            }
            _ => true,
        }
    }
}

/// Flips `item` in `list`: in when it was out, out when it was in.
fn toggle<T: PartialEq>(list: &mut Vec<T>, item: T) {
    match list.iter().position(|x| *x == item) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(item),
    }
}

/// The palette while it is open.
pub(super) struct QuickAdd {
    /// What the field says.
    text: String,
    /// The lit row.
    picked: usize,
    /// The project the target track and its commands belong to; switching project closes the
    /// palette instead of resolving the same track id in the project switched to.
    project: ProjectId,
    /// The track a device goes on, and after which a new track goes; `None` for new tracks at
    /// the end.
    track: Option<TrackId>,
    /// Where a sample or MIDI file starts, in beats.
    beat: f64,
    /// Only what adds a device (instruments, effects and presets) is listed: the palette the
    /// chain's + opens.
    devices_only: bool,
    /// Extend a preset audition without adding anything to the project.
    trial: bool,
    /// What the search found, only what can be added here; it stays while the next search
    /// looks, so the list does not jump.
    found: Vec<Found>,
    /// The text, kinds and library revision the running or shown search is for.
    searched: Option<(String, Vec<Kind>, u64)>,
    /// A search of a large library still looking, on a thread of its own.
    job: Option<(Arc<AtomicBool>, Receiver<Vec<Found>>)>,
    /// The field still has to take the keyboard.
    focus: bool,
    /// The file named by the confirmation dialog.
    pub(super) delete_confirm: Option<project_dialog::DeletePreset>,
}

/// Whether an item of `kind` (as `library.search` names it) is offered; `notes` is whether the
/// target track plays notes (`None` with no track selected: a new track).
pub(super) fn offered(kind: &str, notes: Option<bool>) -> bool {
    match kind {
        // An instrument goes on a track that plays notes, or makes a new one.
        "instrument" => notes != Some(false),
        // Effects go on the selected track only: a MIDI effect on one that plays notes.
        "midi_effect" => notes == Some(true),
        "effect" => notes.is_some(),
        // A preset is for a built-in device; adding it says so when the track cannot take it.
        "sample" | "midi" | "preset" => true,
        // Projects, device graphs and Stems files are added from the browser.
        _ => false,
    }
}

/// Whether an item of `kind` adds a device (not a clip).
fn adds_device(kind: &str) -> bool {
    matches!(kind, "instrument" | "effect" | "midi_effect" | "preset")
}

/// What the search field's placeholder and screen-reader hint say: a device-only palette lists
/// no samples.
fn search_hint(devices_only: bool) -> &'static str {
    if devices_only { "Search devices, plug-ins and presets" } else { "Search devices, plug-ins, samples and presets" }
}

/// What a row says an item is.
pub(super) fn kind_label(found: &Found) -> &'static str {
    match (found.kind, found.plugin) {
        ("instrument", true) => "Plug-in instrument",
        (_, true) => "Plug-in effect",
        ("instrument", false) => "Instrument",
        ("effect", false) => "Effect",
        ("midi_effect", false) => "MIDI effect",
        ("sample", _) => "Sample",
        ("midi", _) => "MIDI file",
        ("preset", _) => "Preset",
        _ => "Item",
    }
}

/// A row of the list: the name over its kind, a plug-in's format at the right edge.
pub(super) fn row(found: &Found) -> floating_list::Row {
    let tag = found.format.map(|f| f.label().to_string());
    let label = match found.format {
        Some(format) => format!("Add {} ({})", found.name, format.label()),
        None => format!("Add {}", found.name),
    };
    floating_list::Row { text: format!("{}\n{}", found.name, kind_label(found)), tag, label, menu: false }
}

/// The place a beat is at, as the header names it: `Bar 17`, or `Bar 17.3` between bars.
pub(super) fn place_label(beat: f64, bar_beats: f64) -> String {
    let bar_beats = if bar_beats > 0.0 { bar_beats } else { 4.0 };
    let bar = (beat / bar_beats).floor();
    let within = (beat - bar * bar_beats).floor();
    if within < 1.0 { format!("Bar {}", bar + 1.0) } else { format!("Bar {}.{}", bar + 1.0, within + 1.0) }
}

/// Whether the palette can add to `track`: a track of the project, or Main when the project has
/// one (an effect goes on its chain; a sample or MIDI file goes on a new track).
fn takes_quick_add(project: &suhina_engine::model::Project, track: TrackId) -> bool {
    if track == TrackId::MAIN { project.main_channel().is_some() } else { project.track(track).is_some() }
}

/// Why `found` cannot go on a track that plays no notes, or `None` when it can.
fn refused(found: &Found, notes: Option<bool>) -> Option<String> {
    if offered(found.kind, notes) {
        return None;
    }
    Some(match found.kind {
        "effect" | "midi_effect" if notes.is_none() => {
            format!("Select a track for {}: an effect goes on the selected track", found.name)
        }
        "instrument" => format!("{} is an instrument: it goes on a MIDI track, not on this one", found.name),
        "midi_effect" => format!("{} is a MIDI effect: it goes on a MIDI track, not on this one", found.name),
        _ => format!("{} cannot be added from here", found.name),
    })
}

/// Takes this frame's presses of `key` out of the input, so nothing else sees them.
fn take_key(ctx: &egui::Context, key: Key) -> bool {
    ctx.input_mut(|i| {
        let mut pressed = false;
        i.events.retain(|event| match event {
            egui::Event::Key { key: k, pressed: true, .. } if *k == key => {
                pressed = true;
                false
            }
            egui::Event::Key { key: k, pressed: false, .. } if *k == key => false,
            _ => true,
        });
        pressed
    })
}

/// Runs `searches` one after another and lists what they found in that order.
fn run_all(searches: Vec<PreparedSearch>, cancel: &AtomicBool) -> Vec<Found> {
    let mut found = Vec::new();
    for search in searches {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        found.extend(search.run(cancel));
    }
    found
}

/// A toggle button of the palette, named for tests and assistive tools as `Quick add: <title>`.
fn toggle_button(ui: &mut Ui, on: bool, title: &str) -> bool {
    crate::kit::controls::choice_word(ui, title, &format!("Quick add: {title}"), on).clicked()
}

impl App {
    /// What the palette's field says, or said when it was closed without adding: it is kept
    /// until something is added.
    pub fn quick_add_text(&self) -> &str {
        self.quick_add.as_ref().map_or(self.quick_add_kept.as_str(), |p| p.text.as_str())
    }

    /// Whether the quick-add palette is open.
    pub fn quick_add_open(&self) -> bool {
        self.quick_add.is_some()
    }

    /// The palette's target track and place in beats, while it is open.
    pub fn quick_add_target(&self) -> Option<(Option<TrackId>, f64)> {
        self.quick_add.as_ref().map(|p| (p.track, p.beat))
    }

    /// Whether the open palette lists only what adds a device.
    #[cfg(test)]
    pub(super) fn quick_add_devices_only(&self) -> bool {
        self.quick_add.as_ref().is_some_and(|p| p.devices_only)
    }

    /// Opens the palette for the track worked on and the place: the beat under the pointer over
    /// the Arrangement, the play start marker elsewhere. The track worked on is the one copied
    /// devices are pasted on (`App::paste_track`): the clip's or slot's clicked last, so a clip
    /// shown in the piano roll takes what is added, else the selected header's (#1356).
    pub(super) fn open_quick_add(&mut self) {
        self.open_quick_add_for(None, false);
    }

    pub(super) fn open_trial_effects(&mut self) {
        let Some(tried) = self.session().and_then(Session::tried_preset) else { return };
        self.open_quick_add_for(Some(tried.track), true);
    }

    /// Opens the palette for `track` (or the track worked on when `None`) and the place. With
    /// `devices_only` it lists only what adds a device (the chain's + opens it that way), not
    /// samples or MIDI files.
    pub(super) fn open_quick_add_for(&mut self, track: Option<TrackId>, devices_only: bool) {
        let track = track.or_else(|| self.paste_track());
        let Some(project_id) = self.projects.active() else { return };
        let Some(session) = self.session() else { return };
        let project = session.project();
        // Main takes effects as any track does (#1356's feedback): it plays no notes.
        let track = track.filter(|t| takes_quick_add(project, *t));
        // The + after a trial chain and the preset bar's + Effect both extend it.
        let trial = devices_only && session.tried_preset().is_some_and(|t| Some(t.track) == track);
        let pointer = if self.shown == View::Arrangement { self.arrangement.pointer_beat } else { None };
        let beat = pointer.unwrap_or_else(|| session.player().map_or(0.0, |p| p.monitor().start_beat())).max(0.0);
        self.quick_add = Some(QuickAdd {
            // What was typed before it was closed without adding (to select a track, say).
            text: if trial { String::new() } else { self.quick_add_kept.clone() },
            picked: 0,
            project: project_id,
            track,
            beat,
            devices_only,
            trial,
            found: Vec::new(),
            searched: None,
            job: None,
            focus: true,
            delete_confirm: None,
        });
    }

    /// Whether the palette's track plays notes; `None` without a track. Main plays none.
    pub(super) fn quick_add_notes(&self, track: Option<TrackId>) -> Option<bool> {
        let track = track?;
        let project = self.session()?.project();
        if track == TrackId::MAIN {
            return project.main_channel().map(|_| false);
        }
        Some(project.track(track)?.content.notes)
    }

    /// Searches again when the field or the kinds changed, and picks up the answer of a search
    /// still looking. What the last search found stays listed meanwhile.
    fn quick_add_search(&mut self, ctx: &egui::Context) {
        if self.quick_add.is_none() {
            return;
        }
        let revision = {
            let library = self.projects.file_library_mut();
            library.poll();
            library.revision()
        };
        let Some(palette) = self.quick_add.as_mut() else { return };
        let devices_only = palette.devices_only;
        let wanted = (palette.text.clone(), self.quick_add_filter.kinds.clone(), revision);
        if palette.searched.as_ref() != Some(&wanted) {
            palette.searched = Some(wanted);
            if let Some((cancel, _)) = palette.job.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            let text = palette.text.clone();
            let mut searches = Vec::new();
            let categories = if palette.trial {
                vec![Category::Effects, Category::Presets]
            } else {
                self.quick_add_filter.categories(devices_only)
            };
            for category in categories {
                match suhina_session::prepare_search(&mut self.projects, &text, category, None, &[], LIMIT) {
                    Ok(search) => searches.push(search),
                    Err(e) => self.status = Status::Error(e.message().to_owned()),
                }
            }
            let files: usize = searches.iter().map(PreparedSearch::files).sum();
            if files > crate::browser::SEARCH_ON_THE_WINDOW_THREAD {
                let cancel = Arc::new(AtomicBool::new(false));
                let (send, answer) = std::sync::mpsc::channel();
                let looking = Arc::clone(&cancel);
                let started = std::thread::Builder::new().name("quick-add search".into()).spawn(move || {
                    let found = run_all(searches, &looking);
                    if !looking.load(Ordering::Relaxed) {
                        let _ = send.send(found);
                    }
                });
                if let Some(palette) = self.quick_add.as_mut() {
                    match started {
                        Ok(_) => palette.job = Some((cancel, answer)),
                        // The next frame tries again.
                        Err(_) => palette.searched = None,
                    }
                }
            } else {
                let found = run_all(searches, &AtomicBool::new(false));
                self.quick_add_results(found);
            }
        }
        let answer = self.quick_add.as_ref().and_then(|p| p.job.as_ref()).and_then(|(_, a)| a.try_recv().ok());
        match answer {
            Some(found) => {
                if let Some(palette) = self.quick_add.as_mut() {
                    palette.job = None;
                }
                self.quick_add_results(found);
            }
            None if self.quick_add.as_ref().is_some_and(|p| p.job.is_some()) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
            None => {}
        }
    }

    /// Lists what can be added to the palette's track, the lit row back at the top.
    fn quick_add_results(&mut self, mut found: Vec<Found>) {
        let notes = self.quick_add.as_ref().and_then(|p| self.quick_add_notes(p.track));
        let devices_only = self.quick_add.as_ref().is_some_and(|p| p.devices_only);
        if self.quick_add.as_ref().is_some_and(|p| p.trial) {
            let Some(session) = self.session() else { return };
            found.retain(|f| session.trial_effect(&f.item));
        }
        if let Some(palette) = self.quick_add.as_mut() {
            palette.found = found
                .into_iter()
                .filter(|f| offered(f.kind, notes) && (!devices_only || adds_device(f.kind)))
                .collect();
            palette.picked = 0;
        }
    }

    /// The palette, while it is open: the header naming where things go, the field, the format
    /// buttons for plug-ins, what it found, and the kind buttons. Up and Down move, Enter or a
    /// click adds and closes, Escape or a click outside closes.
    pub(super) fn quick_add_ui(&mut self, ctx: &egui::Context) {
        if self.quick_add.is_none() {
            return;
        }
        if self.session().is_none() {
            self.quick_add = None;
            return;
        }
        let on_project = self.quick_add.as_ref().is_some_and(|p| self.projects.active() == Some(p.project));
        let trial = self.quick_add.as_ref().is_some_and(|p| p.trial);
        let same_trial = self
            .session()
            .and_then(Session::tried_preset)
            .is_some_and(|t| self.quick_add.as_ref().is_some_and(|p| p.track == Some(t.track)));
        if !on_project || (trial && !same_trial) {
            self.close_quick_add();
            return;
        }
        let confirming = self.quick_add.as_ref().is_some_and(|p| p.delete_confirm.is_some());
        if !confirming && take_key(ctx, Key::Escape) {
            self.close_quick_add();
            return;
        }
        let enter = !confirming && take_key(ctx, Key::Enter);
        let (down, up) = if confirming { (0, 0) } else { floating_list::take_arrow_moves(ctx) };
        self.quick_add_search(ctx);
        let library_base = self.projects.library_base().map(|base| base.to_path_buf());
        let header = {
            let Some(palette) = self.quick_add.as_ref() else { return };
            let target = match palette.track {
                Some(track) => format!("Track: {}", self.track_name(track)),
                None => "New track".to_string(),
            };
            if palette.trial {
                format!("{target} · Add to trial chain")
            } else if palette.devices_only {
                format!("{target} · Add a device")
            } else {
                let place = place_label(palette.beat, self.bar_beats());
                if palette.track.is_none() {
                    format!("{target} · {place} · select a track for effects")
                } else {
                    format!("{target} · {place}")
                }
            }
        };
        let mut filter = self.quick_add_filter.clone();
        let Some(palette) = self.quick_add.as_mut() else { return };
        let devices_only = palette.devices_only;
        // Only what the format buttons keep; the lit row counts among those.
        let listed: Vec<usize> =
            (0..palette.found.len()).filter(|&i| trial || filter.keeps(&palette.found[i], devices_only)).collect();
        palette.picked = floating_list::step(palette.picked, listed.len(), down, up);
        let rows: Vec<floating_list::Row> = listed
            .iter()
            .map(|&i| {
                let found = &palette.found[i];
                let mut shown = row(found);
                if trial {
                    shown.label = format!("Try {} in the chain", found.name);
                    return shown;
                }
                shown.menu = matches!(
                    &found.item,
                    Item::File(path)
                        if library_base
                            .as_deref()
                            .is_some_and(|base| suhina_session::user_preset(base, path).is_ok())
                );
                shown
            })
            .collect();
        let searching = palette.job.is_some();
        let field_id = egui::Id::unique("quick-add-field");
        // A quick click can press and release in the same frame. The press that
        // opened the picker outside its bounds must not immediately dismiss it.
        let opening = palette.focus;
        if opening {
            ctx.memory_mut(|m| m.request_focus(field_id));
            palette.focus = false;
        }
        let shows_formats = !trial && filter.shows_formats(devices_only);
        let search_hint = if trial { "Search built-in effects and effect presets" } else { search_hint(devices_only) };
        let text = &mut palette.text;
        let formats = &mut filter.formats;
        let hint = crate::kit::element::hint_ink();
        let heading = |ui: &mut Ui| {
            // "Searching…" sits at the header's right end, so nothing below it moves.
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&header).color(hint).size(theme::TEXT_SMALL));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let note = if searching { "Searching…" } else { "" };
                    ui.label(egui::RichText::new(note).color(hint).size(theme::TEXT_SMALL));
                });
            });
            let field =
                egui::TextEdit::singleline(text).id(field_id).hint_text(search_hint).desired_width(f32::INFINITY);
            ui.add(field).widget_info(|| egui::WidgetInfo::text_edit(true, "", "Quick add", search_hint));
            if shows_formats {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Formats").color(hint).size(theme::TEXT_SMALL));
                    for format in PluginFormat::ALL.into_iter().filter(|format| format.supported()) {
                        if toggle_button(ui, formats.contains(&format), format.label()) {
                            toggle(formats, format);
                        }
                    }
                });
            }
        };
        let kinds = &mut filter.kinds;
        let footer = |ui: &mut Ui| {
            if trial {
                ui.label(
                    egui::RichText::new("Enter to try after the last device · Esc to cancel")
                        .color(hint)
                        .size(theme::TEXT_SMALL),
                );
                return;
            }
            ui.separator();
            ui.horizontal(|ui| {
                for kind in Kind::ALL {
                    if devices_only && kind == Kind::Samples {
                        continue;
                    }
                    if toggle_button(ui, kinds.contains(&kind), kind.title()) {
                        toggle(kinds, kind);
                    }
                }
            });
        };
        let look =
            floating_list::Look { width: WIDTH, row_height: 34.0, visible_rows: VISIBLE_ROWS, fixed_height: true };
        let picked = (!rows.is_empty()).then_some(palette.picked);
        let shown = floating_list::show(
            ctx,
            egui::Id::unique("quick-add"),
            look,
            heading,
            footer,
            &rows,
            picked,
            down + up > 0,
            |ui, place| {
                let Some(&index) = listed.get(place) else { return };
                let Some(found) = palette.found.get(index) else { return };
                if crate::kit::menu::entry(ui, "Delete…", None, true).clicked() {
                    palette.delete_confirm =
                        Some(project_dialog::DeletePreset { key: found.item.key(), name: found.name.clone() });
                    ui.close();
                }
            },
        );
        if let Some(key) = project_dialog::confirm_preset_delete(ctx, &mut palette.delete_confirm) {
            match self.projects.execute("device.deletePreset", &json!({ "preset": &key })) {
                Ok(reply) => {
                    let name = reply["name"].as_str().map(str::to_owned).unwrap_or_else(|| key.clone());
                    self.status = Status::Done(format!("Moved preset {name} to the Trash"));
                    self.browser.preset_deleted(&key);
                    self.browser.relist();
                    // A search prepared before the deletion still holds the preset: end it and
                    // search again so its older answer cannot bring the row back.
                    if let Some((cancel, _)) = palette.job.take() {
                        cancel.store(true, Ordering::Relaxed);
                    }
                    palette.searched = None;
                    palette.found.retain(|found| found.item.key() != key);
                    palette.picked = palette.picked.min(palette.found.len().saturating_sub(1));
                }
                Err(e) => {
                    suhina_plugins::trace!("device.deletePreset refused {key:?} — {}", e.message());
                    self.status = Status::Error(e.message().to_owned());
                }
            }
        }
        if confirming || palette.delete_confirm.is_some() {
            return;
        }
        // A button changed what is listed: the lit row goes back to the top.
        if filter != self.quick_add_filter {
            palette.picked = 0;
            self.quick_add_filter = filter;
        }
        // Keep the keyboard in the field while it is open.
        ctx.memory_mut(|m| m.request_focus(field_id));
        let clicked_outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !shown.rect.contains(p) && !shown.menu_rect.is_some_and(|menu| menu.contains(p)))
        });
        let chosen = shown.clicked.or_else(|| enter.then_some(palette.picked).filter(|_| !rows.is_empty()));
        if let Some(place) = chosen.and_then(|place| listed.get(place).copied()) {
            let Some(palette) = self.quick_add.take() else { return };
            if palette.trial {
                if let Some(found) = palette.found.get(place) {
                    self.append_trial_effect(&found.item);
                }
                return;
            }
            // Adding is what clears the field for next time; a choice that cannot be added here
            // keeps it, so the search is there once a track is selected.
            self.quick_add_kept.clear();
            if let Some(found) = palette.found.get(place).cloned() {
                if refused(&found, self.quick_add_notes(palette.track)).is_some() {
                    self.quick_add_kept = palette.text;
                }
                self.quick_add_choose(&found, palette.track, palette.beat);
            }
        } else if clicked_outside && !opening {
            self.close_quick_add();
        }
    }

    /// Closes the palette without adding, keeping what its field says for the next one.
    fn close_quick_add(&mut self) {
        if let Some(palette) = self.quick_add.take()
            && !palette.trial
        {
            self.quick_add_kept = palette.text;
        }
    }

    /// Adds `found`: a device or a preset to `track` (or on a new track that becomes the
    /// selected one), a sample or MIDI file as a clip on `track` starting at `beat` (on a new
    /// track after it when it cannot hold the file, or with no track).
    fn quick_add_choose(&mut self, found: &Found, track: Option<TrackId>, beat: f64) {
        let track = track.filter(|t| self.session().is_some_and(|s| takes_quick_add(s.project(), *t)));
        let notes = self.quick_add_notes(track);
        if let Some(why) = refused(found, notes) {
            self.status = Status::Hint(why);
            return;
        }
        // A preset file's sample files are decoded on the drop worker before the add runs, as a
        // drop of the same preset does; a device preset has none.
        let preset_samples = match (&found.item, found.kind) {
            (Item::File(path), "preset") => suhina_session::group_preset_sample_files(path).unwrap_or_default(),
            _ => Vec::new(),
        };
        // A device: what `device.*` takes on a track and `track.add` on a new one.
        let device = match (&found.item, found.kind) {
            (Item::Plugin(spec), _) => Some(("device.addPlugin", json!({ "plugin": spec }), json!({ "device": spec }))),
            (Item::Device(id), _) if id == "drum-kit" => {
                Some(("device.addDrumKit", json!({}), json!({ "device": "drum-kit" })))
            }
            (Item::Device(id), _) => {
                // The device starts on the file its folder lists first
                // ([docs/spec/nam-amp-and-cab.md]), on a track or on a new one as one command.
                let mut params = json!({ "id": id });
                let mut on_new_track = json!({ "device": id });
                if let Some(file) = self.device_default_file(id) {
                    params["file"] = json!(file.clone());
                    on_new_track["file"] = json!(file);
                }
                Some(("device.add", params, on_new_track))
            }
            (Item::Voice(path, voice), _) => {
                let preset = json!({ "preset": path.display().to_string(), "voice": voice });
                Some(("device.add", preset.clone(), preset))
            }
            (Item::Stock(key), _) => {
                // A stock preset that names a file brings it ([ADR 0036] › a preset may name
                // a file); one that names none — the trims — starts the placed device on the
                // same first file a plain device does, its values beside it
                // ([docs/spec/nam-amp-and-cab.md] › The file a device starts on).
                let (id, _) = key.split_once('/').map_or(("", ""), |(id, rest)| (id, rest));
                let named = suhina_device_registry::stock_preset(key).is_none_or(|s| s.preset.file.is_some());
                let mut params = json!({ "stock": key });
                if !named && let Some(file) = self.device_default_file(id) {
                    params["file"] = json!(file);
                }
                let on_new_track = params.clone();
                Some(("device.add", params, on_new_track))
            }
            (Item::File(path), "preset") => {
                let preset = json!({ "preset": path.display().to_string() });
                Some(("device.add", preset.clone(), preset))
            }
            (Item::File(_), _) => None,
        };
        if let Some((id, mut params, new_track)) = device {
            if !preset_samples.is_empty() {
                let commands = match track {
                    Some(track) => {
                        params["track"] = json!(track.0);
                        vec![(id, params)]
                    }
                    None => vec![("track.add", new_track)],
                };
                self.decode_then_run_guarded(
                    preset_samples,
                    commands,
                    Vec::new(),
                    Some(QuickAddDrop { name: found.name.clone(), track }),
                );
                return;
            }
            match track {
                Some(track) => {
                    params["track"] = json!(track.0);
                    if let Some(added) = self.quick_add_run(id, &params) {
                        self.finish_quick_add(&found.name, Some(track), &added);
                    }
                }
                None => {
                    // A new track with the device, of the kind it needs, as one undo step.
                    let added = self.quick_add_run("track.add", &new_track);
                    if let Some(added) = added.as_ref() {
                        self.finish_quick_add(&found.name, None, added);
                    }
                }
            }
            return;
        }
        let Item::File(path) = &found.item else { return };
        let mut params = json!({
            "paths": [path.display().to_string()],
            "start": beat,
            "warp": self.settings.warp_mode.param(),
            "stack": self.settings.sample_stacking || self.settings.midi_stacking,
        });
        let holds_clips = track
            .and_then(|t| self.session().and_then(|s| s.project().track(t).map(|x| x.content)))
            .is_some_and(|c| c.audio || c.notes);
        // Onto the selected track, as a drop on its lane: a file it cannot hold goes on a new track
        // right after it (`clip.addFiles` decides, and an empty track takes the file's kind).
        if let Some(track) = track.filter(|_| holds_clips) {
            params["track"] = json!(track.0);
        }
        let samples = if found.kind == "sample" { vec![path.clone()] } else { Vec::new() };
        self.decode_then_run(samples, vec![("clip.addFiles", params)]);
    }

    /// Finishes a palette choice whose command succeeded, after its samples decoded: selects
    /// and shows the new track, and says what did not load, as a drop does.
    pub(super) fn finish_quick_add(&mut self, name: &str, track: Option<TrackId>, result: &Value) {
        let shown = track.or_else(|| result["track"].as_u64().and_then(|t| u32::try_from(t).ok()).map(TrackId));
        if let Some(shown) = shown {
            self.show_devices_of(shown);
        }
        let missing = result["file_missing"].as_str().or_else(|| result["device"]["file_missing"].as_str());
        if let Some(missing) = missing {
            self.status = Status::Hint(match track {
                Some(track) => {
                    format!("Added {name} to {}; the file did not load: {missing}", self.track_name(track))
                }
                None => format!("Added {name} on a new track; the file did not load: {missing}"),
            });
            return;
        }
        let missing_samples: Vec<&str> = result["missing"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(result["device"]["missing"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .collect();
        if let Some(first) = missing_samples.first() {
            let what = if missing_samples.len() == 1 {
                format!("a sample did not load: {first}")
            } else {
                format!("{} samples did not load, first {first}", missing_samples.len())
            };
            self.status = Status::Hint(match track {
                Some(track) => format!("Added {name} to {}; {what}", self.track_name(track)),
                None => format!("Added {name} on a new track; {what}"),
            });
            return;
        }
        self.status = match track {
            Some(track) => Status::Done(format!("Added {name} to {}", self.track_name(track))),
            None => Status::Done(format!("Added {name} on a new track")),
        };
    }

    /// Runs one of the palette's commands through the open projects, so what was added becomes
    /// recent, as a drop from the browser does.
    fn quick_add_run(&mut self, id: &str, params: &Value) -> Option<Value> {
        suhina_plugins::trace!("action {id} {params}");
        match self.projects.execute(id, params) {
            Ok(result) => {
                self.note_added_plugin(id, params, &result);
                self.revision += 1;
                self.timeline = None;
                Some(result)
            }
            Err(e) => {
                self.status = Status::Error(e.message().to_owned());
                None
            }
        }
    }

    /// Waits for the samples of a drop (or a palette's sample) being read and runs its commands:
    /// tests wait on this signal rather than on time.
    pub fn finish_drop(&mut self) {
        let Some(pending) = self.pending_drop.as_mut() else { return };
        if let Ok(done) = pending.decoded.recv() {
            let (send, decoded) = std::sync::mpsc::channel();
            let _ = send.send(done);
            pending.decoded = decoded;
        }
        self.poll_drop(&egui::Context::default());
    }
}

#[cfg(test)]
#[path = "quick_add_tests.rs"]
mod tests;
