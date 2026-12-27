// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The piano roll's right-click menu (`docs/spec/ui-clip-editor.md` › Right-click menu): what the
//! toolbar, the clip panel and the keys can do, in one menu at the pointer. Every item runs a
//! command or a UI action that already has a key or a control; Invert selection is the one that
//! is new. A right click opens it wherever the right button does nothing else.

use egui::containers::menu::menu_style;
use egui::{Layout as EguiLayout, PopupKind, SetOpenCommand};

use super::*;
use crate::detail::piano_roll_ruler::Part as RulerPart;
use crate::kit::menu::{Entry, icons};

/// Where the menu was opened: the point on the screen, the beat under it, and the note it was
/// opened on, if any. `opened` once the popup has been told to open. `serial` tells this opening
/// from the one before: each is a popup of its own, so a right click while the menu is open opens
/// it again at the new point instead of the click closing the new one with the old.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MenuAt {
    pub(super) pos: Pos2,
    pub(super) beat: f64,
    pub(super) note: Option<usize>,
    pub(super) opened: bool,
    pub(super) serial: u64,
}

/// A fresh [`MenuAt::serial`].
fn next_serial() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// What a right click in the grid opens, read once a frame after the right button's own gestures.
pub(super) struct RightClick<'a> {
    pub(super) layout: &'a Layout,
    pub(super) clip: &'a PianoClip,
    pub(super) inputs: Inputs,
    pub(super) workflow: Workflow,
    /// The right button deletes a note here (the Draw and Paint tools with Draw-first, or the
    /// Mouse-first switch): on a note it goes on deleting, and only the empty grid opens the menu.
    pub(super) right_deletes: bool,
}

impl RightClick<'_> {
    /// A right click let go without a drag, and without the wheel turned while it was held,
    /// opens the menu at once; on a ghost note it waits for the double-click time, as two quick
    /// right clicks there go into that clip and show no menu. Alt (the right button plays) and
    /// Shift (it splits) keep their gestures. A click on a note that is not selected selects it
    /// alone first, so the menu acts on what was clicked.
    pub(super) fn handle(&self, ui: &Ui, response: &egui::Response, pointer: Option<Pos2>, state: &mut PianoRollState) {
        let now = ui.input(|i| i.time);
        if response.double_clicked_by(PointerButton::Secondary) {
            state.menu_waiting = None;
            return;
        }
        if let Some((at, menu)) = state.menu_waiting {
            if now >= at {
                state.menu_waiting = None;
                state.menu = Some(menu);
            } else {
                ui.ctx().request_repaint_after_secs((at - now) as f32);
            }
        }
        if !response.clicked_by(PointerButton::Secondary)
            || state.right_stepped
            || state.right_playing
            || (self.workflow.alt_right_plays && self.inputs.alt)
            || (self.workflow.shift_right_splits && self.inputs.shift)
        {
            return;
        }
        let Some(pos) = pointer else { return };
        let over = note_at(self.layout, &self.clip.notes, pos).map(|(index, _)| index);
        if over.is_some() && self.right_deletes {
            return;
        }
        if let Some(index) = over
            && !state.selected.contains(&index)
        {
            state.selected = BTreeSet::from([index]);
            state.clear_span();
        }
        let menu =
            MenuAt { pos, beat: self.layout.beat_at(pos.x).max(0.0), note: over, opened: false, serial: next_serial() };
        let ghost = over.is_none()
            && ghost_view::ghost_at(&self.clip.ghosts, pos, |g| self.layout.note_rect(&g.note())).is_some();
        if ghost {
            state.menu_waiting = Some((now + DOUBLE_CLICK_TIME, menu));
            ui.ctx().request_repaint_after_secs(DOUBLE_CLICK_TIME as f32);
        } else {
            state.menu_waiting = None;
            state.menu = Some(menu);
        }
    }
}

/// An item of the menu picked this frame, made an action once the menu is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Pick {
    /// One of the keys' actions (`selection.cut`, `pianoRoll.zoomClip` and the others), run as the
    /// key runs it.
    Key(&'static str),
    Delete,
    InvertSelection,
    QuantizeSettings,
    Mute(bool),
    Split,
    Reverse,
    LoopSelection,
    Marker(RulerPart),
    Grid(PianoGrid),
    /// Split clip at the clicked point, with no time selection.
    SplitClipHere,
    /// Split clip at the time selection's edges.
    SplitClipSpan,
    /// Set the clip's first beat here (`clip.setOrigin`).
    Origin,
    /// MPE on or off: the notes' own curves shown and edited (› MPE), as the toolbar's toggle,
    /// which a narrow toolbar hides.
    Expression,
    /// The key each bend ends on named beside it, or not.
    BendTargets,
    /// Every curve of the notes acted on removed (`note.clearExpression`).
    ClearExpression,
    /// A note whose pitch bends drawn bent, or as a line over its row (the setting).
    BentNotes,
}

/// What the menu needs for one frame besides the state.
pub(super) struct MenuCx<'a> {
    pub(super) clip: &'a PianoClip,
    pub(super) keymap: &'a crate::settings::keymap::Keymap,
    pub(super) copied: Option<usize>,
    pub(super) grid: TimelineGrid,
    /// Where playback is, in the clip's placement's input, as the keys get it: Paste with nothing
    /// selected lands there when it is inside the clip.
    pub(super) playhead: f64,
    /// Pitch bends are drawn as bent notes (Settings › Clip editor › MPE).
    pub(super) bent: bool,
}

/// The popup of the menu opened as `serial`.
fn menu_id(serial: u64) -> Id {
    Id::unique(("piano-roll-context-menu", serial))
}

/// The height of one of the menu's rows, lower than the window's other rows.
const MENU_ROW: f32 = 16.0;

/// The menu's accessible name, for a reader and a test.
pub(super) const MENU_NAME: &str = "Piano roll menu";

impl MenuCx<'_> {
    /// The menu, while it is open; the item picked is run here: one command (one undo step) or
    /// one change to the view.
    pub(super) fn show(&self, ui: &Ui, state: &mut PianoRollState, actions: &mut Vec<Action>) {
        let Some(at) = state.menu else { return };
        let id = menu_id(at.serial);
        let open = (!at.opened).then_some(SetOpenCommand::Bool(true));
        let mut picked = None;
        let shown = egui::Popup::new(id, ui.ctx().clone(), at.pos, ui.layer_id())
            .kind(PopupKind::Menu)
            .layout(EguiLayout::top_down_justified(egui::Align::Min))
            .style(menu_style)
            .accessible_name(MENU_NAME)
            .open_memory(open)
            .show(|ui| {
                // Compact rows, as a context menu's are: the menu stays short beside the grid.
                let spacing = ui.spacing_mut();
                spacing.item_spacing.y = 0.0;
                spacing.button_padding.y = 1.0;
                spacing.interact_size.y = MENU_ROW;
                picked = crate::kit::menu::scrolled(ui, |ui| self.entries(ui, state, at));
            });
        if shown.is_none() && at.opened {
            state.menu = None;
            return;
        }
        if let Some(menu) = &mut state.menu {
            menu.opened = true;
        }
        if let Some(pick) = picked {
            egui::Popup::close_id(ui.ctx(), id);
            state.menu = None;
            actions.extend(self.run(pick, at, state));
        }
    }

    /// The items, each with its key, grayed out where there is nothing to act on.
    fn entries(&self, ui: &mut Ui, state: &PianoRollState, at: MenuAt) -> Option<Pick> {
        let clip = self.clip;
        let acting = !state.acting().is_empty();
        let notes = !clip.notes.is_empty();
        let mut picked = None;
        // Keep a single icon column even when a command is disabled.
        let mut item = |ui: &mut Ui, icon: &'static str, name: &str, key: Option<&str>, enabled: bool, pick: Pick| {
            let shown = key.and_then(|k| self.keymap.label(k));
            if Entry::new(name).icon(icon).key(shown.as_deref()).enabled(enabled).compact().show(ui).clicked() {
                picked = Some(pick);
                ui.close();
            }
        };
        item(ui, icons::CUT, "Cut", Some("selection.cut"), acting, Pick::Key("selection.cut"));
        item(ui, icons::COPY, "Copy", Some("selection.copy"), acting, Pick::Key("selection.copy"));
        let pastes = self.copied.is_some_and(|n| n > 0);
        item(ui, icons::PASTE, "Paste", Some("selection.paste"), pastes, Pick::Key("selection.paste"));
        item(ui, icons::DUPLICATE, "Duplicate", Some("selection.duplicate"), acting, Pick::Key("selection.duplicate"));
        item(ui, icons::DELETE, "Delete", Some("selection.delete"), acting, Pick::Delete);
        crate::kit::menu::separator(ui);
        // No Select all: Ctrl+A is quicker.
        item(ui, icons::INVERT, "Invert selection", None, notes, Pick::InvertSelection);
        crate::kit::menu::separator(ui);
        let quantizes = notes && !(state.acting().is_empty() && state.span.is_some());
        item(ui, icons::QUANTIZE, "Quantize", Some("pianoRoll.quantize"), quantizes, Pick::Key("pianoRoll.quantize"));
        item(ui, icons::SETTINGS, "Quantize settings…", None, true, Pick::QuantizeSettings);
        let muted = self.acting_notes(state).all(|n| n.muted);
        let (word, mute) = if acting && muted { ("Unmute", false) } else { ("Mute", true) };
        item(
            ui,
            if mute { icons::MUTE } else { icons::UNMUTE },
            word,
            Some("selection.mute"),
            acting,
            Pick::Mute(mute),
        );
        item(ui, icons::SPLIT, "Split here", None, !self.split_notes(state, at).is_empty(), Pick::Split);
        item(ui, icons::CHOP, "Chop on grid", None, acting, Pick::Key("pianoRoll.chopNotes"));
        // Reverse turns the notes round in time (the Notes tab's Reverse); Invert selection above
        // changes what is selected, not the notes.
        item(ui, icons::REVERSE, "Reverse", None, acting, Pick::Reverse);
        crate::kit::menu::separator(ui);
        item(ui, icons::LOOP, "Loop selection", None, self.selection_span(state).is_some(), Pick::LoopSelection);
        // The start marker and the loop's start only: their ends are dragged on the ruler, and
        // Loop selection sets both of the loop's ends.
        item(ui, icons::START, "Set start here", None, true, Pick::Marker(RulerPart::StartMarker));
        item(ui, icons::LOOP_START, "Set loop start here", None, true, Pick::Marker(RulerPart::LoopStart));
        crate::kit::menu::separator(ui);
        let span = state.span.is_some();
        item(
            ui,
            icons::JOIN,
            "Join notes",
            Some("pianoRoll.join"),
            PianoRollState::joins(&clip.notes, state.acting()),
            Pick::Key("pianoRoll.join"),
        );
        let fits = span && acting;
        item(
            ui,
            icons::FIT,
            "Fit to time selection",
            Some("pianoRoll.fitToTime"),
            fits,
            Pick::Key("pianoRoll.fitToTime"),
        );
        item(ui, icons::CROP, "Crop clip to time selection", Some("pianoRoll.crop"), span, Pick::Key("pianoRoll.crop"));
        let arranged = clip.address.get("scene").is_none();
        let (name, pick) = if span {
            ("Split clip at the time selection", Pick::SplitClipSpan)
        } else {
            ("Split clip here", Pick::SplitClipHere)
        };
        let splits = arranged && (span || self.split_here(at).is_some());
        item(ui, icons::SPLIT, name, None, splits, pick);
        item(ui, icons::ORIGIN, "Set the clip's first beat here", None, self.origin_ok(at), Pick::Origin);
        crate::kit::menu::separator(ui);
        let mpe = if state.expression.is_some() { "Hide MPE" } else { "Show MPE" };
        item(ui, icons::EXPRESSION, mpe, None, true, Pick::Expression);
        if state.expression.is_some() {
            let targets = if state.mpe.bend_targets { "Hide bend targets" } else { "Show bend targets" };
            item(ui, icons::TARGETS, targets, None, true, Pick::BendTargets);
            let bends = if self.bent { "Draw bends as lines" } else { "Draw bends as bent notes" };
            item(ui, icons::BENDS, bends, None, true, Pick::BentNotes);
            let curved = state.acting().iter().any(|i| clip.notes.get(*i).is_some_and(|n| n.expression().is_some()));
            item(ui, icons::ERASE, "Clear expression", None, curved, Pick::ClearExpression);
        }
        // No zoom items: Z and Shift+Z are quicker than the menu, which the grid already makes long.
        crate::kit::menu::separator(ui);
        // The grid's entries right in the menu, as the toolbar's grid menu holds them: no submenu
        // to open first.
        let keys = grid_key_labels(self.keymap, &PIANO_GRID_KEYS);
        if let Some(grid) = grid_entries(ui, clip.grid_menu, &keys, &|_| true) {
            picked = Some(Pick::Grid(grid));
            ui.close();
        }
        // No fold or scale items: the toolbar's Fold, Scale and Highlight are one click away.
        picked
    }

    /// The song beat Split clip here cuts at: the clicked point, inside the clip.
    fn split_here(&self, at: MenuAt) -> Option<f64> {
        let placement = self.clip.placement;
        let song = placement.arrangement_beat(self.beat(at))?;
        (song > placement.start + 1e-6 && song < placement.start + placement.length - 1e-6).then_some(song)
    }

    /// Whether the clicked point can become the clip's first beat: past 0, and nothing of the clip
    /// (a note of any of its lanes, the start marker, the loop's start) lies before it, and on an
    /// eighth when the clip swings (`clip.setOrigin` refuses otherwise).
    pub(super) fn origin_ok(&self, at: MenuAt) -> bool {
        let beat = self.beat(at);
        let shape = self.clip.shape;
        beat > EPSILON
            && shape.offset >= beat - EPSILON
            && shape.loop_range.is_none_or(|(start, _)| start >= beat - EPSILON)
            && self.clip.notes.iter().all(|n| n.time >= beat - EPSILON)
            // A pattern's notes for other tracks move with the first beat too, and the command
            // refuses one before it.
            && self.clip.others_first.is_none_or(|first| first >= beat - EPSILON)
            // Swing works within each eighth: a first beat off one would change the groove.
            && (!self.clip.swings || suhina_engine::model::on_eighth(beat))
    }

    fn acting_notes<'s>(&'s self, state: &'s PianoRollState) -> impl Iterator<Item = &'s Note> + 's {
        state.acting().iter().filter_map(|i| self.clip.notes.get(*i))
    }

    /// The beat a menu item acts at: the clicked point, on the grid (Alt free is for drags).
    fn beat(&self, at: MenuAt) -> f64 {
        self.grid.place(at.beat, false, false).clamp(0.0, f64::from(BEAT_LIMIT))
    }

    /// The notes Split here cuts: those the edit keys act on (the clicked one, which the click
    /// selected) that the clicked point falls inside.
    fn split_notes(&self, state: &PianoRollState, at: MenuAt) -> Vec<usize> {
        let beat = self.beat(at);
        state
            .acting()
            .iter()
            .copied()
            .filter(|i| {
                self.clip.notes.get(*i).is_some_and(|n| n.time + EPSILON < beat && beat < n.time + n.duration - EPSILON)
            })
            .collect()
    }

    /// What Loop selection loops over: the time selection, else the selected notes' span.
    fn selection_span(&self, state: &PianoRollState) -> Option<(f64, f64)> {
        if let Some(span) = &state.span {
            return Some((round_beat(span.start), round_beat(span.end))).filter(|(s, e)| e > s);
        }
        let chosen = || state.selected.iter().filter_map(|i| self.clip.notes.get(*i));
        let start = chosen().map(|n| n.time).fold(f64::INFINITY, f64::min);
        let end = chosen().map(|n| n.time + n.duration).fold(f64::NEG_INFINITY, f64::max);
        (start.is_finite() && end > start).then(|| (round_beat(start), round_beat(end)))
    }

    /// The action an item runs, or the change it makes to the view (none then).
    pub(super) fn run(&self, pick: Pick, at: MenuAt, state: &mut PianoRollState) -> Option<Action> {
        // The click on the item landed on the menu, over the piano roll, which took the keyboard
        // from it: the menu is the piano roll's, so it keeps the keyboard and its keys' actions run.
        state.focused = true;
        let clip = self.clip;
        let mut params = clip.address.clone();
        match pick {
            Pick::Key("pianoRoll.quantize") => state.quantize_selected(),
            Pick::Key(action) => state.key_action(action, clip, self.playhead, self.copied),
            Pick::Delete => {
                params["notes"] = json!(state.acting().iter().collect::<Vec<_>>());
                state.selected.clear();
                state.span_notes.clear();
                state.settling = None;
                Some(Action::new("note.delete", params))
            }
            Pick::InvertSelection => {
                state.invert_selection(clip);
                None
            }
            Pick::BendTargets => {
                state.mpe.bend_targets = !state.mpe.bend_targets;
                None
            }
            Pick::BentNotes => {
                state.view_picked = Some(super::ViewPick::BentNotes(!self.bent));
                None
            }
            Pick::ClearExpression => {
                let mut params = clip.address.clone();
                params["notes"] = json!(state.acting().iter().collect::<Vec<_>>());
                Some(Action::new("note.clearExpression", params))
            }
            Pick::Expression => {
                state.expression = match state.expression {
                    Some(_) => None,
                    None => Some(suhina_engine::model::ExpressionKind::Pitch),
                };
                state.expression_drag = None;
                None
            }
            Pick::QuantizeSettings => {
                state.set_quantize_open(true);
                None
            }
            Pick::Mute(muted) => {
                params["notes"] = json!(state.acting().iter().collect::<Vec<_>>());
                params["muted"] = json!(muted);
                Some(Action::new("note.setMuted", params))
            }
            Pick::Split => {
                let notes = self.split_notes(state, at);
                params["notes"] = json!(notes);
                params["at"] = json!(round_beat(self.beat(at)));
                Some(Action::new("note.split", params))
            }
            Pick::Reverse => {
                params["notes"] = json!(state.acting().iter().collect::<Vec<_>>());
                state.replacing(&mut params);
                Some(Action::new("note.reverse", params))
            }
            Pick::LoopSelection => {
                let (start, end) = self.selection_span(state)?;
                params["start"] = json!(start);
                params["end"] = json!(end);
                Some(Action::new("clip.setLoop", params))
            }
            Pick::Marker(part) => {
                let shape = clip.shape;
                let from = match part {
                    RulerPart::StartMarker => shape.offset,
                    RulerPart::EndMarker => shape.offset + shape.length,
                    RulerPart::LoopStart => shape.bar().0,
                    RulerPart::LoopEnd | RulerPart::Loop => shape.bar().1,
                };
                let after = ruler_view::dragged(&shape, part, from, at.beat, self.grid, false);
                ruler_view::command(&clip.address, &shape, &after, part)
            }
            Pick::Grid(grid) => {
                state.grid_picked = Some(grid);
                None
            }
            Pick::SplitClipSpan => state.split_clip_span(clip),
            Pick::SplitClipHere => {
                let beat = self.beat(at);
                state.split_clip_at(clip, &[(beat, false)])
            }
            Pick::Origin => {
                params["beat"] = json!(round_beat(self.beat(at)));
                Some(Action::new("clip.setOrigin", params))
            }
        }
    }
}

impl PianoRollState {
    /// Invert selection: the notes that are not selected become the selection, and no others.
    pub(super) fn invert_selection(&mut self, clip: &PianoClip) {
        let was = std::mem::take(&mut self.selected);
        self.selected = (0..clip.notes.len()).filter(|i| !was.contains(i)).collect();
        self.clear_span();
    }

    /// Whether the right-click menu is open (or waiting for the double-click time on a ghost note).
    pub fn menu_open(&self) -> bool {
        self.menu.is_some() || self.menu_waiting.is_some()
    }

    /// Closes the right-click menu (Escape), and one waiting to open on a ghost note.
    pub fn close_menu(&mut self, ctx: &egui::Context) {
        if let Some(menu) = self.menu.take() {
            egui::Popup::close_id(ctx, menu_id(menu.serial));
        }
        self.menu_waiting = None;
    }
}
