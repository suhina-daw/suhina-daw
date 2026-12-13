// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The picked kept LFO's own panel, over its bar in the piano roll (`docs/spec/ui-clip-editor.md`
//! › MPE LFO › A kept LFO): its wave, rate, shape, shift, amount, attack and decay, each change sent
//! at once as a `note.setLfo` (a drag's calls one undo step), so the wave is heard and drawn as it
//! is edited. The Transform tab's MPE LFO stays the settings a new LFO starts from.

use egui::{Align2, Id, Pos2, Rect, Sense, Vec2};
use serde_json::{Value, json};
use suhina_engine::model::{ExpressionKind, LfoWave, NoteId, NoteLfo};

use super::clip_panel::{
    FIELD, Field, GAP, NAME, Text, drop_down, name_over, number_field, plain_number, push_button, value_places,
};
use crate::detail::midi_tools::{LFO_RATES, LFO_WAVES};
use crate::kit::theme;
use crate::kit::widgets::{self, Action};

/// The panel's width: its fields stand two to a row, a box beside the note.
const WIDTH: f32 = 210.0;
/// How far from the note the panel stands: clear of the handle that stretches the note.
const BESIDE: f32 = 24.0;
/// Its title row's height.
const TITLE: f32 = 16.0;

/// The kept LFO the panel edits, and where its note is.
pub(crate) struct KeptPanel<'a> {
    /// The clip's address, as its commands take it.
    pub address: &'a Value,
    pub note: NoteId,
    /// Which of the note's LFOs, from 0.
    pub index: usize,
    pub lfo: NoteLfo,
    /// Its note on screen: the panel stands beside it, right of it where there is room, else
    /// left of it.
    pub note_rect: Rect,
    /// The room the panel stays in: the piano roll's grid.
    pub room: Rect,
    /// A drag in the piano roll is going on: the panel is shown but takes no pointer, so the drag
    /// goes on over it.
    pub passive: bool,
    /// Beats in the clip's bar, for the rate.
    pub bar_beats: f64,
}

/// What the panel did this frame.
pub(crate) struct PanelResult {
    /// Where it is on screen.
    pub rect: Rect,
    /// Its close or delete button was pressed.
    pub closed: bool,
}

/// The rate nearest `period` beats with bars of `bar_beats`, by its index in [`LFO_RATES`].
fn rate_of(period: f64, bar_beats: f64) -> usize {
    let bar = if bar_beats.is_finite() && bar_beats > 0.0 { bar_beats } else { 4.0 };
    LFO_RATES
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1.1 * bar - period).abs().total_cmp(&(b.1.1 * bar - period).abs()))
        .map_or(0, |(i, _)| i)
}

/// A value shown with at most `places` decimals, its unit after it, no trailing zeros.
fn shown(value: f64, places: usize, unit: &str) -> String {
    let text = format!("{value:.places$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text };
    let text = if text == "-0" { "0".to_string() } else { text };
    if unit.is_empty() { text } else { format!("{text} {unit}") }
}

/// The panel beside `panel.note_rect`, its edits pushed to `actions`.
pub(crate) fn kept_lfo_panel(ctx: &egui::Context, panel: &KeptPanel<'_>, actions: &mut Vec<Action>) -> PanelResult {
    let id = Id::unique("piano-mpe-lfo-panel");
    let height = TITLE + 4.0 * (NAME + FIELD + GAP) + 4.0;
    let (pivot, at) = beside(panel.note_rect, panel.room, Vec2::new(WIDTH, height) + Vec2::splat(FRAME));
    let mut closed = false;
    let area = crate::kit::floating::area(ctx, id, crate::kit::floating::Kind::Popup)
        .order(egui::Order::Foreground)
        .pivot(pivot)
        .fixed_pos(at)
        .interactable(!panel.passive)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(WIDTH, height), Sense::hover());
                let painter = ui.painter().clone();
                closed = fields(ui, &painter, rect, panel, actions);
            });
        });
    PanelResult { rect: area.response.rect, closed }
}

/// What a popup frame adds around the panel's contents, both sides together, near enough to keep
/// it inside its room.
const FRAME: f32 = 16.0;

/// Where a panel of `size` stands beside `note` in `room`: its pivot and that pivot's place.
/// Right of the note where it fits, else left of it, else at the room's right edge; level with the
/// note's middle, kept inside the room.
fn beside(note: Rect, room: Rect, size: Vec2) -> (Align2, Pos2) {
    let half = size.y / 2.0;
    let y = if room.height() > size.y {
        note.center().y.clamp(room.top() + half, room.bottom() - half)
    } else {
        room.center().y
    };
    if note.right() + BESIDE + size.x <= room.right() {
        (Align2::LEFT_CENTER, Pos2::new(note.right() + BESIDE, y))
    } else if note.left() - BESIDE - size.x >= room.left() {
        (Align2::RIGHT_CENTER, Pos2::new(note.left() - BESIDE, y))
    } else {
        (Align2::RIGHT_CENTER, Pos2::new(room.right() - 4.0, y))
    }
}

/// The panel's title and its fields, two to a row, in `rect`; true when its close or delete
/// button was pressed.
fn fields(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    panel: &KeptPanel<'_>,
    actions: &mut Vec<Action>,
) -> bool {
    let lfo = panel.lfo.lfo;
    let pitch = panel.lfo.kind == ExpressionKind::Pitch;
    let send = |actions: &mut Vec<Action>, key: &str, value: Value, more: bool| {
        let mut params = panel.address.clone();
        params["note"] = json!({ "id": panel.note.0 });
        params["lfo"] = json!(panel.index);
        params[key] = value;
        if more {
            params["gesture"] =
                crate::interaction::commands::gesture(format_args!("lfo-panel:{}:{}:{key}", panel.note.0, panel.index));
        }
        actions.push(Action::new("note.setLfo", params));
    };
    // Title and close.
    let title = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TITLE));
    let kind = match panel.lfo.kind {
        ExpressionKind::Pitch => "Pitch",
        ExpressionKind::Timbre => "Slide",
        ExpressionKind::Pressure => "Pressure",
    };
    widgets::text_in(
        painter,
        title,
        Align2::LEFT_CENTER,
        &format!("LFO {} · {kind}", panel.index + 1),
        theme::ui_font(theme::TEXT_SMALL),
        super::title_ink(),
    );
    let close = Rect::from_min_size(Pos2::new(title.right() - TITLE, title.top()), Vec2::splat(TITLE));
    let response = widgets::button_area(ui, close, Id::unique("piano-mpe-lfo-panel-close"), "Close the LFO panel");
    let ink = if response.hovered() { super::title_ink() } else { super::caption_ink() };
    widgets::text_in(painter, close, Align2::CENTER_CENTER, "×", theme::ui_font(theme::TEXT_SMALL), ink);
    let mut closed = response.clicked();
    // Delete, beside the close button: the LFO goes and the panel with it.
    let delete_width = 44.0;
    let delete =
        Rect::from_min_size(Pos2::new(close.left() - delete_width - 4.0, title.top()), Vec2::new(delete_width, TITLE));
    let response = widgets::button_area(ui, delete, Id::unique("piano-mpe-lfo-panel-delete"), "Delete the LFO");
    let ink = if response.hovered() { super::title_ink() } else { super::caption_ink() };
    widgets::text_in(painter, delete, Align2::CENTER_CENTER, "Delete", theme::ui_font(theme::TEXT_SMALL), ink);
    if response.clicked() {
        let mut params = panel.address.clone();
        params["note"] = json!({ "id": panel.note.0 });
        params["lfo"] = json!(panel.index);
        actions.push(Action::new("note.removeLfo", params));
        closed = true;
    }
    let half = (rect.width() - GAP) / 2.0;
    // Field `i` (Wave, Rate, Shape, Shift, Amount, Attack, Decay, Reseed) by its row and column:
    // Reseed stands beside Amount, Attack and Decay on the last row.
    let cell = |i: usize| {
        let (row, column) =
            [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (3, 0), (3, 1), (2, 1)].get(i).copied().unwrap_or((0, 0));
        let top = title.bottom() + 4.0 + row as f32 * (NAME + FIELD + GAP);
        let left = rect.left() + column as f32 * (half + GAP);
        (
            Rect::from_min_size(Pos2::new(left, top), Vec2::new(half, NAME)),
            Rect::from_min_size(Pos2::new(left, top + NAME), Vec2::new(half, FIELD)),
        )
    };
    // Wave and rate.
    let (name, field) = cell(0);
    name_over(painter, name, "Wave", Align2::LEFT_BOTTOM);
    let waves: Vec<Option<(&str, bool)>> =
        LFO_WAVES.iter().map(|(key, label)| Some((*label, *key == lfo.wave.name()))).collect();
    let wave = LFO_WAVES.iter().find(|(key, _)| *key == lfo.wave.name()).map_or("Sine", |(_, label)| *label);
    if let Some(i) = drop_down(ui, painter, field, Id::unique("piano-mpe-lfo-wave"), "LFO wave", wave, &waves, half)
        && let Some((key, _)) = LFO_WAVES.get(i)
    {
        send(actions, "wave", json!(key), false);
    }
    let (name, field) = cell(1);
    name_over(painter, name, "Rate", Align2::LEFT_BOTTOM);
    let rate = rate_of(lfo.period, panel.bar_beats);
    let rates: Vec<Option<(&str, bool)>> =
        LFO_RATES.iter().enumerate().map(|(i, (label, _))| Some((*label, i == rate))).collect();
    let rate_name = LFO_RATES.get(rate).map_or("1/4", |(label, _)| *label);
    if let Some(i) =
        drop_down(ui, painter, field, Id::unique("piano-mpe-lfo-rate"), "LFO rate", rate_name, &rates, half)
        && let Some((_, part)) = LFO_RATES.get(i)
    {
        let bar = if panel.bar_beats.is_finite() && panel.bar_beats > 0.0 { panel.bar_beats } else { 4.0 };
        let period =
            (part * bar).clamp(suhina_engine::model::lfo::MIN_LFO_PERIOD, suhina_engine::model::lfo::MAX_LFO_PERIOD);
        send(actions, "period", json!(period), false);
    }
    // A number field of the panel: `value` in the units shown, sent as `to_param` of it; a
    // double-click puts it back to `reset`, what the MPE LFO tool starts a new LFO with.
    let number = |ui: &mut egui::Ui,
                  actions: &mut Vec<Action>,
                  column: usize,
                  (label, key, value, range, reset): (&str, &str, f64, (f64, f64), f64),
                  unit: &str,
                  places: usize,
                  to_param: &dyn Fn(f64) -> f64| {
        let (name, field) = cell(column);
        name_over(painter, name, label, Align2::LEFT_BOTTOM);
        let shown_value = |v: f64| shown(v, places, unit);
        let text = Text { shown: &shown_value, parse: &plain_number, places: Some(&value_places) };
        let step = 10f64.powi(-(places as i32));
        let snap: fn(f64) -> f64 = match places {
            0 => |v| v.round(),
            1 => |v| (v * 10.0).round() / 10.0,
            _ => |v| (v * 100.0).round() / 100.0,
        };
        let spec = Field {
            range,
            per_point: step.max(0.25),
            per_tick: 1.0,
            snap,
            align: Align2::RIGHT_CENTER,
            dim: false,
            semitones: false,
            reset: Some(reset),
        };
        let id = Id::unique(("piano-mpe-lfo-field", key));
        number_field(ui, painter, field, id, &format!("LFO {key}"), value, text, spec).map(|change| {
            send(actions, key, json!(to_param(change.value.clamp(range.0, range.1))), change.more);
            change.value
        })
    };
    let percent = |v: f64| v / 100.0;
    let start = crate::detail::midi_tools::ToolSettings::default();
    // Shape and shift.
    number(ui, actions, 2, ("Shape", "shape", lfo.shape * 100.0, (-100.0, 100.0), start.lfo_shape), "%", 0, &percent);
    number(ui, actions, 3, ("Shift", "shift", lfo.shift * 100.0, (-100.0, 100.0), start.lfo_shift), "%", 0, &percent);
    // Amount, and Reseed for the random wave.
    if pitch {
        number(ui, actions, 4, ("Amount", "amount", lfo.amount, (-96.0, 96.0), start.lfo_amount), "st", 2, &|v| v);
    } else {
        number(
            ui,
            actions,
            4,
            ("Amount", "amount", lfo.amount * 127.0, (-127.0, 127.0), start.lfo_amount),
            "",
            0,
            &|v| v / 127.0,
        );
    }
    if lfo.wave == LfoWave::Random {
        let (_, field) = cell(7);
        let id = Id::unique("piano-mpe-lfo-reseed");
        if push_button(ui, painter, field, id, ("Reseed", "Reseed the LFO"), true, theme::TEXT_SMALL).clicked() {
            send(actions, "seed", json!(lfo.seed.wrapping_add(1) % (1 << 52)), false);
        }
    }
    // Attack and decay: together at most the whole stretch, so one set takes room from the other.
    let attack = number(
        ui,
        actions,
        5,
        ("Attack", "attack", lfo.attack * 100.0, (0.0, 100.0), start.lfo_attack),
        "%",
        0,
        &percent,
    );
    if let Some(v) = attack
        && lfo.decay * 100.0 > 100.0 - v
        && let Some(last) = actions.last_mut()
    {
        last.params["decay"] = json!((100.0 - v) / 100.0);
    }
    let decay =
        number(ui, actions, 6, ("Decay", "decay", lfo.decay * 100.0, (0.0, 100.0), start.lfo_decay), "%", 0, &percent);
    if let Some(v) = decay
        && lfo.attack * 100.0 > 100.0 - v
        && let Some(last) = actions.last_mut()
    {
        last.params["attack"] = json!((100.0 - v) / 100.0);
    }
    closed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_shown_without_trailing_zeros() {
        assert_eq!(shown(0.45, 2, "st"), "0.45 st");
        assert_eq!(shown(0.5, 2, "st"), "0.5 st");
        assert_eq!(shown(2.0, 2, "st"), "2 st");
        assert_eq!(shown(-0.001, 2, "%"), "0 %");
        assert_eq!(shown(64.0, 0, ""), "64");
    }

    #[test]
    fn a_period_is_shown_as_the_rate_nearest_it() {
        let sixteenth = LFO_RATES.iter().position(|(n, _)| *n == "1/16").unwrap_or(usize::MAX);
        assert_eq!(rate_of(0.25, 4.0), sixteenth);
        let bar = LFO_RATES.iter().position(|(n, _)| *n == "1").unwrap_or(usize::MAX);
        assert_eq!(rate_of(3.0, 3.0), bar);
    }

    #[test]
    fn the_panel_stands_right_of_its_note_else_left_of_it() {
        let room = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 600.0));
        let size = Vec2::new(220.0, 200.0);
        let short = Rect::from_min_size(Pos2::new(100.0, 300.0), Vec2::new(100.0, 10.0));
        assert_eq!(beside(short, room, size), (Align2::LEFT_CENTER, Pos2::new(224.0, 305.0)));
        let late = Rect::from_min_size(Pos2::new(700.0, 300.0), Vec2::new(250.0, 10.0));
        assert_eq!(beside(late, room, size), (Align2::RIGHT_CENTER, Pos2::new(676.0, 305.0)));
        let wide = Rect::from_min_size(Pos2::new(50.0, 590.0), Vec2::new(900.0, 10.0));
        assert_eq!(beside(wide, room, size), (Align2::RIGHT_CENTER, Pos2::new(996.0, 500.0)), "kept in the room");
    }

    #[test]
    fn delete_removes_the_lfo_and_closes_the_panel() {
        use egui_kittest::kittest::Queryable;
        let address = json!({ "track": 0, "clip": 0 });
        let lfo = suhina_engine::model::Lfo {
            wave: LfoWave::Sine,
            shape: 0.0,
            period: 1.0,
            shift: 0.0,
            amount: 1.0,
            base: 0.0,
            attack: 0.0,
            decay: 0.0,
            seed: 0,
        };
        let panel = KeptPanel {
            address: &address,
            note: NoteId(7),
            index: 1,
            lfo: NoteLfo::new(ExpressionKind::Pitch, (0.0, 2.0), lfo),
            note_rect: Rect::from_min_size(Pos2::new(20.0, 200.0), Vec2::new(100.0, 10.0)),
            room: Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)),
            passive: false,
            bar_beats: 4.0,
        };
        let sent = std::cell::RefCell::new((Vec::<Action>::new(), false));
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            let ctx = ui.ctx().clone();
            let mut sent = sent.borrow_mut();
            let shown = kept_lfo_panel(&ctx, &panel, &mut sent.0);
            sent.1 |= shown.closed;
        });
        harness.run();
        harness.get_by_label("Delete the LFO").click();
        harness.run();
        drop(harness);
        let (actions, closed) = sent.into_inner();
        let removed: Vec<&Action> = actions.iter().filter(|a| a.id == "note.removeLfo").collect();
        assert_eq!(removed.len(), 1, "one removal: {actions:?}");
        assert_eq!(removed[0].params["note"]["id"], 7);
        assert_eq!(removed[0].params["lfo"], 1);
        assert!(closed, "the panel closes with it");
    }
}
