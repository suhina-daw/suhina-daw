// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The piano roll's MPE handles driven as a user would (#930, `docs/spec/ui-clip-editor.md`
//! › MPE): a press on a handle is the handle's, over another note or the lane, and a drag that
//! leaves the grid still ends in one edit.

#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use egui::{Modifiers, Pos2, Rect, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use suhina_engine::model::{ContentLane, ExpressionKind, ExpressionPoint, LaneData, Note, NoteExpression, Shared};
use suhina_session::Session;
use suhina_ui::demo::demo_project;
use suhina_ui::interaction::key_name::key_name;
use suhina_ui::{App, kit::theme};

const SIZE: (f32, f32) = (1280.0, 800.0);
/// The demo clip the tests edit: on Drums, at bar 17 (beat 64).
const CLIP: &str = "Clip Beat B on Drums at bar 17";
const CLIP_START: f64 = 64.0;

/// Note A, C (key 60) from beat 0 for 2 beats, whose curves have a point at beat 1: its pitch 7 semitones
/// up (on the row of note B), its pressure at 0.5. Note B, G (key 67) from beat 0.5 for a beat, under A's pitch
/// point.
fn notes_a_and_b() -> Vec<Note> {
    let mut a = Note::new(0.0, 2.0, 60, 0.8);
    a.expression = Some(Shared::new(NoteExpression {
        pitch: vec![ExpressionPoint::new(0.0, 0.0), ExpressionPoint::new(1.0, 7.0)],
        pressure: vec![ExpressionPoint::new(0.0, 0.2), ExpressionPoint::new(1.0, 0.5)],
        ..NoteExpression::default()
    }));
    vec![a, Note::new(0.5, 1.0, 67, 0.8)]
}

/// The demo project with Beat B holding notes A and B, the clip open in the piano roll, note A
/// selected and MPE on.
fn mpe_app() -> Harness<'static, App> {
    mpe_app_with(notes_a_and_b())
}

/// [`mpe_app`] with `notes` in Beat B, the first selected.
fn mpe_app_with(notes: Vec<Note>) -> Harness<'static, App> {
    let mut project = demo_project();
    let content = project.arrangement.lanes[0].clips.iter().find(|c| c.start == CLIP_START).unwrap().content;
    let content = project.contents.iter_mut().find(|c| c.id == content).unwrap();
    content.lanes = Shared::new(vec![ContentLane { target: None, data: LaneData::Notes(notes.into()) }]);
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    app.set_piano_grid(suhina_ui::detail::piano_roll_grid::PianoGrid::from_value("1/8"));
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(SIZE)
        .with_step_dt(0.05)
        .with_max_steps(20)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    harness.get_by_label("Arrangement view").click();
    harness.run();
    // MPE on before the clip opens, so the notes are fitted to the room its lanes leave.
    // The pressure lane alone below the notes, so it has the room to be worked in.
    harness.state_mut().piano_roll_mut().expression = Some(ExpressionKind::Pitch);
    harness.state_mut().piano_roll_mut().show_mpe_lanes([false, true, false, false]);
    crate::window::open_clip(&mut harness, CLIP);
    let roll = harness.state_mut().piano_roll_mut();
    roll.selected = [0].into();
    harness.run();
    harness
}

fn notes(h: &Harness<'static, App>) -> Vec<Note> {
    let session = h.state().session().unwrap();
    let project = session.project();
    let clip = project.arrangement.lanes[0].clips.iter().find(|c| c.start == CLIP_START).unwrap();
    match &project.content(clip.content).unwrap().lanes[0].data {
        LaneData::Notes(notes) => notes.to_vec(),
        LaneData::Audio(_) => Vec::new(),
    }
}

fn curve(h: &Harness<'static, App>, kind: ExpressionKind) -> Vec<ExpressionPoint> {
    notes(h)[0].expression().map(|e| e.curve(kind).to_vec()).unwrap_or_default()
}

fn rect(h: &Harness<'static, App>, label: &str) -> Rect {
    h.get_by_label(label).rect()
}

/// Where note A's points at beat 1 are: x one beat after A's start (B's start is half a beat
/// after it), its pitch on note B's row, measured from the notes on screen.
fn beat_one(h: &Harness<'static, App>) -> (f32, f32) {
    let (a, b) =
        (rect(h, &format!("Note {} at beat 0", key_name(60))), rect(h, &format!("Note {} at beat 0.5", key_name(67))));
    let x = a.left() + 2.0 * (b.left() - a.left());
    (x, b.center().y)
}

fn selected(h: &Harness<'static, App>) -> Vec<usize> {
    h.state().piano_roll().selected.iter().copied().collect()
}

fn button(h: &mut Harness<'static, App>, pos: Pos2, pressed: bool) {
    h.input_mut().events.push(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
    h.step();
}

/// Presses at `from`, moves to `to` in four steps and lets go.
fn drag(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.step();
    button(h, from, true);
    for step in 1..=4 {
        h.hover_at(from + (to - from) * (step as f32 / 4.0));
        h.step();
    }
    button(h, to, false);
    h.run();
}

#[test]
fn a_pitch_handle_over_another_note_is_dragged_and_selects_nothing() {
    let mut h = mpe_app();
    let before = notes(&h);
    let (x, y) = beat_one(&h);
    let row = rect(&h, &format!("Note {} at beat 0.5", key_name(67))).height();
    drag(&mut h, pos2(x, y), pos2(x, y - 2.0 * row));
    assert_eq!(selected(&h), vec![0], "the press was the handle's, not note B's");
    let after = notes(&h);
    assert_eq!(after[1], before[1], "note B did not move");
    let pitch = curve(&h, ExpressionKind::Pitch);
    assert_eq!(pitch.len(), 2);
    assert!(pitch[1].value > 7.0, "the point went up: {pitch:?}");
}

#[test]
fn a_pressure_handle_in_the_lane_is_dragged() {
    let mut h = mpe_app();
    let (x, _) = beat_one(&h);
    let lane = rect(&h, "Pressure lane");
    let y = |value: f32| lane.bottom() - 2.0 - (lane.height() - 4.0) * value;
    drag(&mut h, pos2(x, y(0.5)), pos2(x, y(0.8)));
    let pressure = curve(&h, ExpressionKind::Pressure);
    assert_eq!(pressure.len(), 2, "moved, not a point added: {pressure:?}");
    assert!((pressure[1].value - 0.8).abs() < 0.02, "{pressure:?}");
    assert_eq!(pressure[1].offset, 1.0);
}

#[test]
fn a_handle_dragged_out_of_the_grid_still_ends_in_one_edit() {
    let mut h = mpe_app();
    let (x, y) = beat_one(&h);
    let grid_top = rect(&h, &format!("Note {} at beat 0", key_name(60))).top().min(y) - 2000.0;
    drag(&mut h, pos2(x, y), pos2(x, grid_top.max(1.0)));
    let pitch = curve(&h, ExpressionKind::Pitch);
    assert!(pitch[1].value > 7.0, "the release outside the grid sent the edit: {pitch:?}");
    // The drag is over: a click on note B selects it as usual.
    let b = rect(&h, &format!("Note {} at beat 0.5", key_name(67))).center() + vec2(0.0, 0.0);
    h.hover_at(b);
    h.step();
    button(&mut h, b, true);
    button(&mut h, b, false);
    h.run();
    assert_eq!(selected(&h), vec![1]);
}

/// Note A bent two semitones up by beat 1, onto the row of note B (D, key 62, from beat 0.5 for a
/// beat): rows close enough that both are well inside the grid, so a drag over them is not one
/// held at its edge, which scrolls the view.
fn bent_app() -> Harness<'static, App> {
    let mut a = Note::new(0.0, 2.0, 60, 0.8);
    a.expression = Some(Shared::new(NoteExpression {
        pitch: vec![ExpressionPoint::new(0.0, 0.0), ExpressionPoint::new(1.0, 2.0)],
        ..NoteExpression::default()
    }));
    mpe_app_with(vec![a, Note::new(0.5, 1.0, 62, 0.8)])
}

/// Note B's row in [`bent_app`].
fn row_b(h: &Harness<'static, App>) -> Rect {
    rect(h, &format!("Note {} at beat 0.5", key_name(62)))
}

/// The x of `beat` in note A's time in [`bent_app`].
fn beat_x(h: &Harness<'static, App>, beat: f32) -> f32 {
    let (a, b) = (rect(h, &format!("Note {} at beat 0", key_name(60))), row_b(h));
    a.left() + beat * 2.0 * (b.left() - a.left())
}

#[test]
fn a_bent_notes_band_is_dragged_as_the_note() {
    // Bent notes are the default: note A is drawn along its curve, on note B's row after beat 1.
    let mut h = bent_app();
    let before = curve(&h, ExpressionKind::Pitch);
    let y = row_b(&h).center().y;
    let (from, to) = (beat_x(&h, 1.75), beat_x(&h, 2.75));
    drag(&mut h, pos2(from, y), pos2(to, y));
    let a = &notes(&h)[0];
    assert_eq!(a.key, 60, "the note kept its key");
    assert!((a.time - 1.0).abs() < 1e-6, "the band moved the note a beat: {}", a.time);
    assert_eq!(curve(&h, ExpressionKind::Pitch), before, "its bend went with it");
}

#[test]
fn a_bend_handle_curves_the_bend() {
    let mut h = bent_app();
    let (low, high) = (rect(&h, &format!("Note {} at beat 0", key_name(60))).center().y, row_b(&h).center().y);
    let middle = pos2(beat_x(&h, 0.5), (low + high) / 2.0);
    drag(&mut h, middle, middle - vec2(0.0, 25.0));
    let pitch = curve(&h, ExpressionKind::Pitch);
    assert_eq!(pitch.len(), 2, "no point added: {pitch:?}");
    assert!(pitch[0].curve > 0.2, "the bend bulged up: {pitch:?}");
    assert_eq!(notes(&h)[0].time, 0.0, "the note did not move");
}

#[test]
fn with_bends_drawn_as_lines_the_bend_is_not_the_note() {
    let mut h = bent_app();
    let settings = suhina_ui::settings::Settings { bent_notes: false, ..h.state().settings().clone() };
    let ctx = h.ctx.clone();
    h.state_mut().set_settings(&ctx, settings);
    h.run();
    let y = row_b(&h).center().y;
    let (from, to) = (beat_x(&h, 1.75), beat_x(&h, 2.75));
    drag(&mut h, pos2(from, y), pos2(to, y));
    assert_eq!(notes(&h)[0].time, 0.0, "note B's row after B is empty grid in line mode");
}

#[test]
fn a_kept_lfos_end_is_dragged_and_its_bar_picks_it() {
    // Note A bent as in `bent_app`, keeping a sine over its whole two beats.
    let mut a = Note::new(0.0, 2.0, 60, 0.8);
    let lfo = suhina_engine::model::Lfo {
        wave: suhina_engine::model::LfoWave::Sine,
        shape: 0.0,
        period: 0.25,
        shift: 0.0,
        amount: 0.5,
        base: 0.0,
        attack: 0.0,
        decay: 0.0,
        seed: 1,
    };
    a.expression = Some(Shared::new(NoteExpression {
        pitch: vec![ExpressionPoint::new(0.0, 0.0), ExpressionPoint::new(1.0, 2.0)],
        lfos: vec![suhina_engine::model::NoteLfo::new(ExpressionKind::Pitch, (0.0, 2.0), lfo)],
        ..NoteExpression::default()
    }));
    let mut h = mpe_app_with(vec![a, Note::new(0.5, 1.0, 62, 0.8)]);
    let end = rect(&h, "LFO end").center();
    let half_beat = beat_x(&h, 0.5) - beat_x(&h, 0.0);
    drag(&mut h, end, end - vec2(half_beat, 0.0));
    let kept = notes(&h)[0].expression().unwrap().lfos.clone();
    assert_eq!(kept.len(), 1);
    assert!((kept[0].to - 1.5).abs() < 1e-6, "the end moved half a beat earlier: {:?}", kept[0]);
    assert_eq!(kept[0].from, 0.0);
    assert_eq!(h.state().piano_roll().mpe_kept(), Some(0), "the drag picked it");
}

/// [`mpe_app_with`] note A (key 60, 2 beats from the clip's start, at the grid's left edge) flat
/// with pitch points at `offsets`, and note B as in [`bent_app`].
fn flat_app(offsets: &[f64]) -> Harness<'static, App> {
    let mut a = Note::new(0.0, 2.0, 60, 0.8);
    a.expression = Some(Shared::new(NoteExpression {
        pitch: offsets.iter().map(|o| ExpressionPoint::new(*o, 0.0)).collect(),
        ..NoteExpression::default()
    }));
    mpe_app_with(vec![a, Note::new(0.5, 1.0, 62, 0.8)])
}

/// Drags note A's pitch point at `beat` (on A's row) two rows up.
fn bend_up(h: &mut Harness<'static, App>, beat: f32) {
    let row = row_b(h).height();
    let y = rect(h, &format!("Note {} at beat 0", key_name(60))).center().y;
    let x = beat_x(h, beat);
    drag(h, pos2(x, y), pos2(x, y - 2.0 * row));
}

fn value_at(h: &Harness<'static, App>, offset: f64) -> Option<f64> {
    curve(h, ExpressionKind::Pitch).iter().find(|p| (p.offset - offset).abs() < 1e-6).map(|p| p.value)
}

#[test]
fn a_point_taken_off_a_flat_curve_bends_from_a_grid_step_before_it() {
    let mut h = flat_app(&[0.0, 1.5]);
    bend_up(&mut h, 1.5);
    assert_eq!(value_at(&h, 1.5), Some(2.0), "{:?}", curve(&h, ExpressionKind::Pitch));
    assert_eq!(value_at(&h, 1.0), Some(0.0), "a hold point a grid step before it");
    // And the hold point bends in turn.
    bend_up(&mut h, 1.0);
    assert_eq!(value_at(&h, 1.0), Some(2.0), "{:?}", curve(&h, ExpressionKind::Pitch));
}

#[test]
fn a_point_on_the_grids_left_edge_is_dragged() {
    // Note A starts at the clip's start, which is the grid's left edge: its first point's
    // handle is half over the keys.
    let mut h = flat_app(&[0.0, 1.0]);
    bend_up(&mut h, 0.0);
    assert_eq!(value_at(&h, 0.0), Some(2.0), "{:?}", curve(&h, ExpressionKind::Pitch));
}

#[test]
fn of_two_points_close_together_the_one_pressed_is_dragged() {
    // The points at beats 1 and 1.02 are a few points apart: their handles would overlap.
    let mut h = flat_app(&[0.0, 1.0, 1.02]);
    bend_up(&mut h, 1.0);
    assert_eq!(value_at(&h, 1.0), Some(2.0), "{:?}", curve(&h, ExpressionKind::Pitch));
    assert_eq!(value_at(&h, 1.02), Some(0.0), "the later point stayed");
}

/// [`mpe_app_with`] note A bent as in [`bent_app`] and keeping a sine over its whole two beats.
fn kept_app() -> Harness<'static, App> {
    let mut a = Note::new(0.0, 2.0, 60, 0.8);
    let lfo = suhina_engine::model::Lfo {
        wave: suhina_engine::model::LfoWave::Sine,
        shape: 0.0,
        period: 0.25,
        shift: 0.0,
        amount: 0.5,
        base: 0.0,
        attack: 0.0,
        decay: 0.0,
        seed: 1,
    };
    a.expression = Some(Shared::new(NoteExpression {
        pitch: vec![ExpressionPoint::new(0.0, 0.0), ExpressionPoint::new(1.0, 2.0)],
        lfos: vec![suhina_engine::model::NoteLfo::new(ExpressionKind::Pitch, (0.0, 2.0), lfo)],
        ..NoteExpression::default()
    }));
    mpe_app_with(vec![a, Note::new(0.5, 1.0, 62, 0.8)])
}

fn kept(h: &Harness<'static, App>) -> suhina_engine::model::NoteLfo {
    notes(h)[0].expression().unwrap().lfos[0]
}

#[test]
fn a_picked_lfos_panel_beside_its_note_edits_it_at_once() {
    let mut h = kept_app();
    assert!(h.query_by_label("LFO wave: Sine").is_none(), "no panel before the LFO is picked");
    h.get_by_label("LFO").click();
    h.run();
    // The panel stands beside the note, clear of its bar, with the LFO's own settings.
    let bar = rect(&h, "LFO");
    let wave = rect(&h, "LFO wave: Sine");
    assert!(wave.left() >= bar.right() || wave.right() <= bar.left(), "the panel is beside the note: {wave:?} {bar:?}");
    h.get_by_label("LFO wave: Sine").click();
    h.run();
    h.get_by_label("Square").click();
    h.run();
    assert_eq!(kept(&h).lfo.wave, suhina_engine::model::LfoWave::Square, "picked, sent at once");
    // A drag of the amount's whole place sends while it moves, and is one undo step.
    let amount = rect(&h, "LFO amount: 0.5 st").center();
    let to = amount - vec2(0.0, 40.0);
    h.hover_at(amount);
    h.step();
    button(&mut h, amount, true);
    let mut seen = Vec::new();
    for step in 1..=4 {
        h.hover_at(amount + (to - amount) * (step as f32 / 4.0));
        h.step();
        seen.push(kept(&h).lfo.amount);
    }
    button(&mut h, to, false);
    h.run();
    let after = kept(&h).lfo.amount;
    assert!(after > 2.0, "the amount went up by whole semitones: {after} ({seen:?})");
    assert!(seen.iter().take(3).any(|a| *a > 0.5), "it changed while dragged, before the button was let go: {seen:?}");
    assert_eq!(after.fract(), 0.5, "the whole place moved, the half stayed: {after}");
    h.key_press_modifiers(Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(kept(&h).lfo.amount, 0.5, "the drag was one undo step");
    assert_eq!(kept(&h).lfo.wave, suhina_engine::model::LfoWave::Square);
}

#[test]
fn the_side_panel_stays_the_settings_a_new_lfo_starts_from() {
    let mut h = kept_app();
    let before = h.state().piano_roll().tools.lfo_amount;
    h.get_by_label("LFO").click();
    h.run();
    assert_eq!(h.state().piano_roll().tools.lfo_amount, before, "picking an LFO leaves the side panel");
}

#[test]
fn the_pitch_point_stays_at_its_dragged_position_on_the_release_frame() {
    let mut h = bent_app();
    let from = pos2(beat_x(&h, 1.0), row_b(&h).center().y);
    let to = from - vec2(0.0, 2.0 * row_b(&h).height());
    let painted_y = |h: &Harness<'_, App>| {
        h.output()
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Circle(c) if c.radius == 4.5 && (c.center.x - from.x).abs() < 1.0 => Some(c.center.y),
                _ => None,
            })
            .expect("pitch point")
    };
    h.hover_at(from);
    h.step();
    button(&mut h, from, true);
    h.hover_at(to);
    h.step();
    let dragged = painted_y(&h);
    assert!(dragged < from.y - 5.0);
    button(&mut h, to, false);
    let released = painted_y(&h);
    h.run();
    assert_eq!(painted_y(&h), dragged);
    assert_eq!(released, dragged, "the release must paint the preview until the command runs");
}

#[test]
fn a_bend_takes_a_fast_drag_without_a_hover_frame() {
    let mut h = bent_app();
    let low = rect(&h, &format!("Note {} at beat 0", key_name(60))).center().y;
    let middle = pos2(beat_x(&h, 0.5), (low + row_b(&h).center().y) / 2.0);
    let to = middle - vec2(0.0, 32.0);
    h.hover_at(middle);
    button(&mut h, middle, true);
    h.hover_at(to);
    h.step();
    button(&mut h, to, false);
    h.run();
    let pitch = curve(&h, ExpressionKind::Pitch);
    assert_eq!(pitch.len(), 2);
    assert!(pitch[0].curve > 0.3, "the first movement left the handle: {pitch:?}");
    assert_eq!(notes(&h)[0].key, 60);
}

#[test]
fn a_shaped_pitch_line_can_be_dragged_again_on_its_visible_arc() {
    let mut a = Note::new(0.0, 2.0, 60, 0.8);
    a.expression = Some(Shared::new(NoteExpression {
        pitch: vec![ExpressionPoint::curved(0.0, 0.0, 0.8), ExpressionPoint::new(1.0, 7.0)],
        ..NoteExpression::default()
    }));
    let mut h = mpe_app_with(vec![a, Note::new(0.5, 1.0, 67, 0.8)]);
    let settings = suhina_ui::settings::Settings { bent_notes: false, ..h.state().settings().clone() };
    let ctx = h.ctx.clone();
    h.state_mut().set_settings(&ctx, settings);
    h.run();
    let (end, high) = beat_one(&h);
    let row = rect(&h, &format!("Note {} at beat 0", key_name(60)));
    let t = suhina_engine::model::expression::shaped(0.5, 0.8, 7.0) as f32;
    let middle = pos2((row.left() + end) / 2.0, row.center().y + (high - row.center().y) * t);
    drag(&mut h, middle, middle + vec2(0.0, 30.0));
    let pitch = curve(&h, ExpressionKind::Pitch);
    assert!(pitch[0].curve < 0.6, "dragging the arc should reduce curvature: {pitch:?}");
}

/// Lets the app draw pitch bends as lines.
fn draw_lines(h: &mut Harness<'static, App>) {
    let settings = suhina_ui::settings::Settings { bent_notes: false, ..h.state().settings().clone() };
    let ctx = h.ctx.clone();
    h.state_mut().set_settings(&ctx, settings);
    h.run();
}

/// Note A with `curve` as its `kind` curve, keeping a sine of `amount` and `period` beats on it over
/// its two beats, and note B as in [`bent_app`].
fn waving_app(kind: ExpressionKind, curve: &[(f64, f64)], amount: f64, period: f64) -> Harness<'static, App> {
    let points: Vec<_> = curve.iter().map(|(offset, value)| ExpressionPoint::new(*offset, *value)).collect();
    let lfo = suhina_engine::model::Lfo {
        wave: suhina_engine::model::LfoWave::Sine,
        shape: 0.0,
        period,
        shift: 0.0,
        amount,
        base: 0.0,
        attack: 0.0,
        decay: 0.0,
        seed: 1,
    };
    let mut expression = NoteExpression {
        lfos: vec![suhina_engine::model::NoteLfo::new(kind, (0.0, 2.0), lfo)],
        ..NoteExpression::default()
    };
    match kind {
        ExpressionKind::Pitch => expression.pitch = points,
        ExpressionKind::Pressure => expression.pressure = points,
        ExpressionKind::Timbre => expression.timbre = points,
    }
    let mut a = Note::new(0.0, 2.0, 60, 0.8);
    a.expression = Some(Shared::new(expression));
    mpe_app_with(vec![a, Note::new(0.5, 1.0, 62, 0.8)])
}

/// The height `semitones` above note A's key in the grid.
fn pitch_height(h: &Harness<'static, App>, semitones: f64) -> f32 {
    rect(h, &format!("Note {} at beat 0", key_name(60))).center().y - row_b(h).height() * semitones as f32
}

#[test]
fn a_point_dragged_back_past_its_neighbors_replaces_them() {
    let pitch =
        |points: &[(f64, f64)]| -> Vec<_> { points.iter().map(|(o, v)| ExpressionPoint::new(*o, *v)).collect() };
    let app = |points: &[(f64, f64)]| {
        let mut a = Note::new(0.0, 2.0, 60, 0.8);
        a.expression = Some(Shared::new(NoteExpression { pitch: pitch(points), ..NoteExpression::default() }));
        mpe_app_with(vec![a, Note::new(0.5, 1.0, 62, 0.8)])
    };
    // Past the point before it, and past the first one to the note's start.
    let three = [(0.0, 0.0), (1.0, 1.0), (1.5, 2.0)];
    for (to, left) in [(0.5, &[(0.0, 0.0), (0.5, 2.0)][..]), (0.0, &[(0.0, 2.0)][..])] {
        let mut h = app(&three);
        let y = pitch_height(&h, 2.0);
        let (from, to) = (pos2(beat_x(&h, 1.5), y), pos2(beat_x(&h, to), y));
        drag(&mut h, from, to);
        assert_eq!(curve(&h, ExpressionKind::Pitch), pitch(left));
    }
    // Brought back before the button is let go, it leaves them as they were.
    let mut h = app(&three);
    let y = pitch_height(&h, 2.0);
    let (from, past) = (pos2(beat_x(&h, 1.5), y), pos2(beat_x(&h, 0.5), y));
    h.hover_at(from);
    h.step();
    button(&mut h, from, true);
    for to in [past, past, from] {
        h.hover_at(to);
        h.step();
    }
    button(&mut h, from, false);
    h.run();
    assert_eq!(curve(&h, ExpressionKind::Pitch), pitch(&three));
}

#[test]
fn a_kept_lfos_wave_is_dragged_where_it_is_drawn() {
    // Half a cycle over the note: at beat 0.5 the wave is 2.1 semitones over the curve's one.
    let mut h = waving_app(ExpressionKind::Pitch, &[(0.0, 0.0), (1.0, 2.0)], 3.0, 4.0);
    draw_lines(&mut h);
    let swing = 3.0 * (std::f64::consts::TAU / 8.0).sin();
    let on_wave = pos2(beat_x(&h, 0.5), pitch_height(&h, 1.0 + swing));
    drag(&mut h, on_wave, on_wave - vec2(0.0, 30.0));
    let pitch = curve(&h, ExpressionKind::Pitch);
    assert_eq!(pitch.len(), 2);
    assert!(pitch[0].curve > 0.2, "the drag on the wave curved the bend: {pitch:?}");
    // The dashed middle it swings around is the curve itself, and is dragged as before.
    let mut h = waving_app(ExpressionKind::Pitch, &[(0.0, 0.0), (1.0, 2.0)], 3.0, 4.0);
    draw_lines(&mut h);
    let on_middle = pos2(beat_x(&h, 0.5), pitch_height(&h, 1.0));
    drag(&mut h, on_middle, on_middle - vec2(0.0, 30.0));
    assert!(curve(&h, ExpressionKind::Pitch)[0].curve > 0.2);
}

#[test]
fn in_a_lane_a_kept_lfos_wave_is_dragged_and_the_curve_it_hides_is_not() {
    let app = || waving_app(ExpressionKind::Pressure, &[(0.0, 0.2), (1.0, 0.4)], 0.5, 4.0);
    let swing = 0.5 * (std::f64::consts::TAU / 8.0).sin() as f32;
    for (value, moves) in [(0.3 + swing, true), (0.3, false)] {
        let mut h = app();
        let lane = rect(&h, "Pressure lane");
        let at = pos2(beat_x(&h, 0.5), lane.bottom() - 2.0 - (lane.height() - 4.0) * value);
        drag(&mut h, at, at - vec2(0.0, 20.0));
        let pressure = curve(&h, ExpressionKind::Pressure);
        assert_eq!(pressure.len(), 2);
        assert_eq!(pressure[0].curve > 0.1, moves, "pressed at {value}: {pressure:?}");
    }
}

#[test]
fn a_kept_lfos_knob_is_dragged_where_a_point_is_over_its_middle() {
    // The wave swings down where the curve's middle point is, so the point is over the wave, in
    // the bar's place; in the lane the point is at the top, where the bar is.
    for (kind, top, amount) in [(ExpressionKind::Pitch, 4.2, 2.0), (ExpressionKind::Pressure, 0.95, 0.2)] {
        let mut h = waving_app(kind, &[(0.0, 0.0), (1.0, top), (2.0, 0.0)], amount, 4.0 / 3.0);
        let before = curve(&h, kind);
        let lane = rect(&h, "Pressure lane");
        let y = match kind {
            ExpressionKind::Pitch => pitch_height(&h, top),
            _ => lane.bottom() - 2.0 - (lane.height() - 4.0) * top as f32,
        };
        let (knob, point) = (rect(&h, "LFO depth"), pos2(beat_x(&h, 1.0), y));
        assert!(!knob.contains(point), "{kind:?}: the knob {knob:?} is under the point at {point:?}");
        drag(&mut h, knob.center(), knob.center() - vec2(0.0, 24.0));
        assert!(kept(&h).lfo.amount > amount, "{kind:?}: the drag set the depth: {:?}", kept(&h).lfo);
        assert_eq!(curve(&h, kind), before, "{kind:?}: and moved no point");
    }
}
