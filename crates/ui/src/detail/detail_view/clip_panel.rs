// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! An audio clip's panel in the clip column (`docs/spec/clip-panel.md`): the Clip, Audio, Gain and
//! Pitch groups, each control the kind that fits its value. Every change is the clip's command,
//! one undo step; every number can be typed.

use super::*;
use crate::arrangement::Dragged;
use crate::interaction::color_picker;
use crate::kit::widgets::Drag;
use suhina_engine::model::{
    CLIP_TEMPO_RANGE, ENVELOPE_RANGE, GRAIN_RANGE, ROOT_NAMES, SCATTER_RANGE, ScaleMode, SliceAt, SliceTail,
    StretchMode, TempoSource,
};

/// The gain fader's cap, and the pitch knob.
const FADER_WIDTH: f32 = 18.0;
const KNOB: f32 = 34.0;
/// The gain fader's range in dB: below its bottom is silence.
const GAIN_RANGE: (f64, f64) = (-70.0, 24.0);
const SEMITONES: (f64, f64) = (-48.0, 48.0);
const CENTS: (f64, f64) = (-50.0, 50.0);

/// How often a drag sends its value while it moves, in seconds: the project follows a few times a
/// second, in one undo step, as the tempo field's drag does (#916).
const SEND_EVERY: f64 = 0.1;

/// A value a control sets, and whether it is part of a drag (`more`): the calls of one drag carry
/// one `gesture`, so they make one undo step that ends when the button comes up (#1146).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Change {
    pub value: f64,
    pub more: bool,
}

/// What a drag sends: while it moves, at most every [`SEND_EVERY`]; when it ends, always. `id` is
/// the control's, under which the time of its last send is kept.
fn send(ui: &Ui, id: Id, value: f64, done: bool) -> Option<Change> {
    let key = id.with("sent");
    let sent = ui.data(|d| d.get_temp::<f64>(key));
    if done {
        ui.data_mut(|d| d.remove::<f64>(key));
        return Some(Change { value, more: sent.is_some() });
    }
    let now = ui.input(|i| i.time);
    if sent.is_none_or(|at| now - at >= SEND_EVERY) {
        ui.data_mut(|d| d.insert_temp(key, now));
        return Some(Change { value, more: true });
    }
    None
}

/// A bar of the project in beats, never 0.
pub(super) fn bar_of(panel: &AudioPanel) -> f64 {
    if panel.bar_beats.is_finite() && panel.bar_beats > 0.0 { panel.bar_beats } else { 4.0 }
}

/// A content beat as `bar.beat.sixteenth`, counted from 1 (a position), or from 0 (a length).
pub(super) fn bars_text(beats: f64, bar: f64, from_one: bool) -> String {
    let quarters = (beats.max(0.0) * 4.0 + 1e-6).floor();
    let per_bar = (bar * 4.0).max(1.0);
    let bars = (quarters / per_bar).floor();
    let rest = quarters - bars * per_bar;
    let one = if from_one { 1 } else { 0 };
    format!("{}.{}.{}", bars as i64 + one, (rest / 4.0).floor() as i64 + one, (rest % 4.0) as i64 + one)
}

/// `bar.beat.sixteenth` typed, as beats: missing parts are the first (a position) or none (a
/// length); "3" is bar 3. `None` for what is not that.
pub(super) fn bars_parse(text: &str, bar: f64, from_one: bool) -> Option<f64> {
    let one = if from_one { 1.0 } else { 0.0 };
    let parts: Vec<f64> = text.trim().split('.').map(|p| p.trim().parse::<f64>()).collect::<Result<_, _>>().ok()?;
    if parts.is_empty() || parts.len() > 3 || parts.iter().any(|p| !p.is_finite()) {
        return None;
    }
    let at = |i: usize| parts.get(i).copied().unwrap_or(one) - one;
    Some((at(0) * bar + at(1) + at(2) * 0.25).max(0.0))
}

/// The places of a `bar.beat.sixteenth` text a drag steps: each number and its step in beats.
fn bars_places(text: &str, bar: f64) -> Vec<(usize, usize, f64)> {
    let mut out = Vec::new();
    let mut from = 0;
    for (index, part) in text.split('.').enumerate() {
        let len = part.chars().count();
        let step = [bar, 1.0, 0.25].get(index).copied().unwrap_or(0.25);
        out.push((from, from + len, step));
        from += len + 1;
    }
    out
}

/// The places of a tempo's text, as the project's tempo field has them (#829): the integer part
/// 1 BPM, each decimal a tenth of the one before.
fn tempo_places(text: &str) -> Vec<(usize, usize, f64)> {
    let dot = text.find('.').unwrap_or(text.len());
    let mut out = vec![(0, dot, 1.0)];
    for decimal in 1..=3 {
        if dot + decimal < text.len() + 1 && dot + decimal <= text.chars().count() {
            out.push((dot + decimal, dot + decimal + 1, 10f64.powi(-(decimal as i32))));
        }
    }
    out
}

/// The places of a value's text with a unit after it ("12 %", "-0.45 st"), as the tempo's are: the
/// whole part (with its sign) 1, each decimal a tenth of the one before; the unit is no place.
pub(super) fn value_places(text: &str) -> Vec<(usize, usize, f64)> {
    let chars: Vec<char> = text.chars().collect();
    let signed = usize::from(chars.first().is_some_and(|c| matches!(c, '-' | '+')));
    let whole = signed + chars.iter().skip(signed).take_while(|c| c.is_ascii_digit()).count();
    if whole == signed {
        return Vec::new();
    }
    let mut out = vec![(0, whole, 1.0)];
    if chars.get(whole) == Some(&'.') {
        let mut step = 1.0;
        for (i, _) in chars.iter().enumerate().skip(whole + 1).take_while(|(_, c)| c.is_ascii_digit()) {
            step /= 10.0;
            out.push((i, i + 1, step));
        }
    }
    out
}

/// A number typed, with a unit after it ("96 BPM", "-6 dB") left off.
pub(super) fn plain_number(text: &str) -> Option<f64> {
    let number: String =
        text.trim().chars().take_while(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | ',')).collect();
    number.replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite())
}

/// Semitones as the knob says them.
fn semitones_text(st: f64) -> String {
    let st = st.round();
    if st > 0.0 { format!("+{st} st") } else { format!("{st} st") }
}

fn gain_text(db: f64) -> String {
    format!("{} dB", widgets::format_db(db))
}

/// What a tempo's source reads as under the field.
fn source_text(source: Option<TempoSource>, warped: bool) -> &'static str {
    match (source, warped) {
        (_, false) => "not warped",
        (Some(TempoSource::Metadata), _) => "from metadata",
        (Some(TempoSource::Name), _) => "from the file name",
        (Some(TempoSource::Detected), _) => "detected",
        (Some(TempoSource::Manual), _) => "set by hand",
        (None, true) => "",
    }
}

/// A transpose split into whole semitones and cents, the cents over −50 and up to +50: half way
/// between two semitones reads as the lower one and +50. So what the two fields compose splits
/// back into the same fields: `x` and +50 is `x` + 0.5, read again as `x` and +50, not as `x`+1
/// and −50, which a cents drag held at +50 then raised by a semitone on every frame.
pub(super) fn split_transpose(transpose: f64) -> (f64, f64) {
    let total = (transpose * 100.0).round();
    // `+ 0.0` turns the −0 of a ceiling just under zero into 0, so it never reads as "-0".
    let semitones = ((total - 50.0) / 100.0).ceil() + 0.0;
    let cents = (total - semitones * 100.0).clamp(CENTS.0, CENTS.1);
    (semitones, cents)
}

/// Where a gain sits on the fader, 0 … 1: 0 dB half-way, 0 … +24 dB over the upper half, −24 …
/// 0 dB over the next three tenths, −70 … −24 dB over the lowest fifth.
pub(super) fn fader_position(db: f64) -> f64 {
    let db = if db.is_finite() { db.clamp(GAIN_RANGE.0, GAIN_RANGE.1) } else { GAIN_RANGE.0 };
    if db >= 0.0 {
        0.5 + 0.5 * db / GAIN_RANGE.1
    } else if db >= -24.0 {
        0.2 + 0.3 * (db + 24.0) / 24.0
    } else {
        0.2 * (db - GAIN_RANGE.0) / (-24.0 - GAIN_RANGE.0)
    }
}

/// The gain at fader position `t`, the inverse of [`fader_position`].
pub(super) fn fader_db(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t >= 0.5 {
        (t - 0.5) / 0.5 * GAIN_RANGE.1
    } else if t >= 0.2 {
        -24.0 + (t - 0.2) / 0.3 * 24.0
    } else {
        GAIN_RANGE.0 + t / 0.2 * (-24.0 - GAIN_RANGE.0)
    }
}

/// How a number field takes its value.
#[derive(Clone, Copy)]
pub(super) struct Field {
    pub range: (f64, f64),
    pub per_point: f64,
    pub per_tick: f64,
    /// Rounds a dragged value to its step.
    pub snap: fn(f64) -> f64,
    /// Where its text sits: at the right for a position or a tempo, centered under a fader or knob.
    pub align: Align2,
    /// Drawn faint: a value that does not apply now (the loop's, while the loop is off).
    pub dim: bool,
    /// In whole semitones: Shift with an arrow key steps an octave, not a tenth
    /// ([`widgets::drag_semitones`]).
    pub semitones: bool,
    /// Typed into as the control bar's tempo is, with no text field: clicked, it takes the keys,
    /// a number typed shows over it and Enter sets it, the arrows step it; a double-click puts it
    /// at `reset`.
    pub typed_over: bool,
    /// What a double-click sets, for a field typed over (`None`: a double-click does nothing).
    pub reset: Option<f64>,
}

fn tenth(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
pub(super) fn whole(v: f64) -> f64 {
    v.round()
}
fn thousandth(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// A field's surface. Fields keep the panel's gaps between them, so none touch (the gray box of
/// #1190). It is a `value[kind="field"]` to the theme (`:hover`, `:active`): its background,
/// border and radius. Returns its `color` for its text.
fn field_surface(ui: &Ui, painter: &egui::Painter, rect: Rect, response: &egui::Response) -> egui::Color32 {
    let el = crate::kit::element::VALUE.attribute("kind", "field").response(response).enter();
    let fill = el.hover_fade(widgets::hover(ui, response), crate::kit::element::Look::background);
    el.paint_with(painter, rect, crate::kit::element::Native { radius: 3.0, fill });
    el.color()
}

/// The face of a panel's list (`dropdown[kind="panel"]`) in `rect`: its CSS box, its fill and ink
/// fading to the ones it has under the pointer. Returns its ink.
pub(super) fn list_face(ui: &Ui, painter: &egui::Painter, rect: Rect, response: &egui::Response) -> egui::Color32 {
    use crate::kit::element::{Look, Native};
    let el = crate::kit::element::DROPDOWN.attribute("kind", "panel").response(response).enter();
    let hovered = widgets::hover(ui, response);
    let fill = el.hover_fade(hovered, Look::background);
    el.paint_with(painter, rect, Native { radius: 3.0, fill });
    el.hover_fade(hovered, Look::color)
}

/// The face of a panel's switch or tick box in `rect`, `on` or not: a toggle as every view's is
/// (`button[kind="toggle"]`, lit with `[checked]`, [`widgets::lit_toggle`]), so every switch of
/// the panels shows it is on in the same highlight. Returns its ink.
pub(super) fn switch_face(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    response: &egui::Response,
    on: bool,
) -> egui::Color32 {
    let checked = [crate::kit::element::Checked];
    let lit = widgets::lit_toggle(ui, response, crate::kit::element::BUTTON.builder(), &checked, on);
    let (fill, ink) = lit.colors();
    widgets::toggle_surface(painter, rect, &lit.el, response, fill, lit.toggle.image(lit.lit), 3.0);
    ink
}

/// A panel's button: a push button as every view's is (`button[kind="push"]`, [`widgets::push_face`]),
/// `:disabled` while it cannot be pressed, its words `size` points high. Returns its response; a
/// disabled one is never clicked.
pub(super) fn push_button(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: Id,
    (text, label): (&str, &str),
    enabled: bool,
    size: f32,
) -> egui::Response {
    // Pressed or not, it is the same button on the same layer; disabled, its response says so.
    let response = if enabled {
        widgets::button_area(ui, rect, id, label)
    } else {
        let builder = egui::UiBuilder::new().layer_id(ui.layer_id()).max_rect(rect).disabled();
        let mut child = Ui::new(ui.ctx().clone(), id.with("disabled"), builder);
        child.set_clip_rect(ui.clip_rect());
        widgets::button_area(&child, rect, id, label)
    };
    widgets::push_face_sized(ui, painter, rect, &response, (text, widgets::Push::Plain), None, size);
    response
}

/// The places of a text a drag steps: each a range of characters and its step.
pub(super) type Places<'a> = dyn Fn(&str) -> Vec<(usize, usize, f64)> + 'a;

/// How a field reads typed text and which places of its text a drag steps.
pub(super) struct Text<'a> {
    pub shown: &'a dyn Fn(f64) -> String,
    pub parse: &'a dyn Fn(&str) -> Option<f64>,
    /// The places of the text, each a range of characters and its step: a drag steps the place
    /// under the pointer where it was pressed, as the project's tempo field does (#829). `None`
    /// steps the whole value by `per_point`.
    pub places: Option<&'a Places<'a>>,
}

/// A number field in `rect`: dragged up and down (the value follows while it moves, in one undo
/// step), and on a click a text field with the number selected (Enter sets it, Escape or a click
/// elsewhere leaves it; the arrows step it while it is open). Named "`name`: `shown`".
#[allow(clippy::too_many_arguments)]
pub(super) fn number_field(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: Id,
    name: &str,
    value: f64,
    text: Text<'_>,
    field: Field,
) -> Option<Change> {
    let edit_id = id.with("typing");
    // The text the field itself last put in the box: while the box still holds it, it is the
    // value's, not the user's, and follows the value as it is applied.
    let written_id = id.with("written");
    let short =
        |v: f64| (text.shown)(v).split_whitespace().next().unwrap_or_default().trim_start_matches('+').to_string();
    if let Some(mut typed) = ui.data(|d| d.get_temp::<String>(edit_id)) {
        let unedited = ui.data(|d| d.get_temp::<String>(written_id)).is_some_and(|w| w == typed);
        if unedited && typed != short(value) {
            typed = short(value);
            ui.data_mut(|d| {
                d.insert_temp(edit_id, typed.clone());
                d.insert_temp(written_id, typed.clone());
            });
        }
        // The arrows step the value while the text field is open, as they step every value
        // control (#707): taken before the field moves its cursor with them.
        let steps = ui.input_mut(|i| {
            let up = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)
                || i.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowUp);
            let down = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)
                || i.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowDown);
            i32::from(up) - i32::from(down)
        });
        // A step keeps the box drawn this frame, so it keeps the keyboard: a widget with the focus
        // that is not drawn for a frame loses it, and the box would close after one step.
        let mut stepped = None;
        if steps != 0 {
            // Shift steps finer, except in whole semitones, where it steps an octave as the
            // field does when it is not open (`widgets::drag_semitones`).
            let step = match (ui.input(|i| i.modifiers.shift), field.semitones) {
                (true, true) => widgets::OCTAVE,
                (true, false) => field.per_tick * 0.1,
                (false, _) => field.per_tick,
            };
            // From the value as applied while the box holds the field's own text, so a step adds
            // exactly its interval; from the number typed when the user typed one.
            let from = if unedited { value } else { (text.parse)(&typed).unwrap_or(value) };
            let next = (field.snap)(from + f64::from(steps) * step).clamp(field.range.0, field.range.1);
            typed = short(next);
            ui.data_mut(|d| d.insert_temp(written_id, typed.clone()));
            stepped = Some(Change { value: next, more: false });
        }
        let edit = egui::TextEdit::singleline(&mut typed)
            .id(id.with("text"))
            .font(theme::mono_font(theme::TEXT_SMALL))
            .align(egui::Align2::RIGHT_CENTER);
        let response = widgets::text_input_at(ui, rect, edit);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("{name} value")));
        if ui.data(|d| d.get_temp::<bool>(id.with("started"))).is_none() {
            response.request_focus();
            // The number is selected, so typing replaces it.
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
                let all = egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(typed.chars().count()),
                );
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), response.id);
            }
            ui.data_mut(|d| d.insert_temp(id.with("started"), true));
        }
        let entered = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if response.lost_focus() || entered || escaped {
            ui.data_mut(|d| {
                d.remove::<String>(edit_id);
                d.remove::<String>(written_id);
                d.remove::<bool>(id.with("started"));
            });
            if entered && !escaped {
                return (text.parse)(&typed)
                    .map(|n| Change { value: n.clamp(field.range.0, field.range.1), more: false });
            }
            return None;
        }
        ui.data_mut(|d| d.insert_temp(edit_id, typed));
        return stepped;
    }
    let preview_id = id.with("preview");
    let grab_id = id.with("grab");
    let mut preview = ui.data(|d| d.get_temp::<f64>(preview_id));
    let grab = ui.data(|d| d.get_temp::<(f64, f64)>(grab_id));
    // A value dragged by a place snaps to that place's steps from where the drag began.
    let snapped = |v: f64| match grab {
        Some((step, from)) if step > 0.0 => thousandth(from + ((v - from) / step).round() * step),
        _ => (field.snap)(v),
    };
    let shown = (text.shown)(preview.map_or(value, snapped));
    let response = ui.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
    let label = format!("{name}: {shown}");
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Slider, true, &label);
        info.current_text_value = Some(shown.clone());
        info
    });
    let field_ink = field_surface(ui, painter, rect, &response);
    let text_area = rect.shrink2(Vec2::new(PAD / 2.0, 0.0));
    let mono = theme::mono_font(theme::TEXT_SMALL);
    let ink = if field.dim { super::hint_ink() } else { field_ink };
    widgets::text_in(painter, text_area, field.align, &shown, mono.clone(), ink);
    // One click opens the text field (a drag moves the value instead): a double-click was
    // needed before, and a click that only took the keys was easy to miss.
    if response.clicked() && !field.typed_over {
        let start = short(value);
        ui.data_mut(|d| {
            d.insert_temp(written_id, start.clone());
            d.insert_temp(edit_id, start);
            d.remove::<f64>(preview_id);
            d.remove::<(f64, f64)>(grab_id);
        });
        return None;
    }
    if !value.is_finite() {
        return None;
    }
    // The place under the pointer, or the one the drag holds, underlined.
    let places = text.places.map(|places| places(&shown)).unwrap_or_default();
    let char_width = widgets::text_width(ui, "0", mono);
    let len = shown.chars().count();
    let place_at = |x: f32| {
        let from_right = if char_width > 0.0 { ((text_area.right() - x) / char_width).floor().max(0.0) } else { 0.0 };
        let index = len.saturating_sub(from_right as usize + 1);
        places.iter().find(|(from, to, _)| index >= *from && index < *to).or(places.first()).copied()
    };
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        && let Some((_, _, step)) = place_at(origin.x)
    {
        ui.data_mut(|d| d.insert_temp(grab_id, (step, value)));
    }
    let held = ui.data(|d| d.get_temp::<(f64, f64)>(grab_id)).map(|(step, _)| step);
    let underlined = match held {
        Some(step) => places.iter().find(|(_, _, s)| (*s - step).abs() < 1e-12).copied(),
        None => response.hover_pos().and_then(|p| place_at(p.x)),
    };
    if let Some((from, to, _)) = underlined {
        let right = text_area.right();
        let span = egui::Rangef::new(right - (len - from) as f32 * char_width, right - (len - to) as f32 * char_width);
        // The `value`'s `accent-color` while held, else its own `color`.
        let ink = crate::kit::element::SEPARATOR
            .attribute("kind", "step")
            .attr(crate::kit::element::Selected, held.is_some())
            .look()
            .color();
        painter.hline(span, rect.bottom() - 2.0, egui::Stroke::new(1.0, ink));
    }
    // Four points of drag a step of the place grabbed; the arrow keys the hovered place's step.
    let (per_point, per_tick) = match held.or(underlined.map(|(_, _, s)| s)) {
        Some(step) if !places.is_empty() => (step / 4.0, step),
        _ => (field.per_point, field.per_tick),
    };
    // Typed over: clicked, it takes the keys as every value control does, with no text field; a
    // number typed shows over it and Enter sets it (read by the field's own `parse`), the arrows
    // step it (the place under the pointer's step), Shift a tenth, or an octave in semitones.
    if field.typed_over {
        let (steps, shift, typed) = widgets::value_keys(ui, &response);
        if let Some(number) = typed.as_deref().and_then(|t| (text.parse)(t)) {
            return Some(Change { value: (field.snap)(number).clamp(field.range.0, field.range.1), more: false });
        }
        if steps != 0 {
            let fine = (field.snap)(value + per_tick * 0.1) != (field.snap)(value);
            let step = match (shift, field.semitones) {
                (true, true) => widgets::OCTAVE,
                (true, false) if fine => per_tick * 0.1,
                _ => per_tick,
            };
            let next = (field.snap)(value + f64::from(steps) * step).clamp(field.range.0, field.range.1);
            return Some(Change { value: next, more: false });
        }
    }
    let drag = if field.semitones && places.is_empty() {
        widgets::drag_semitones(
            ui,
            &response,
            &mut preview,
            value,
            per_point,
            field.range,
            field.reset.unwrap_or(value),
            None,
        )
    } else {
        widgets::drag_value(
            ui,
            &response,
            &mut preview,
            value,
            per_point,
            per_tick,
            field.range,
            field.reset.unwrap_or(value),
        )
    };
    match drag {
        Drag::Moving(v) => {
            ui.data_mut(|d| d.insert_temp(preview_id, v));
            // The pointer hides while it drags and comes back on the field, as on every value
            // control.
            widgets::value_drag_returns_to(ui.ctx(), response.rect.center());
            send(ui, id, snapped(v).clamp(field.range.0, field.range.1), false)
        }
        Drag::Done(v) | Drag::Set(v) => {
            let v = snapped(v).clamp(field.range.0, field.range.1);
            ui.data_mut(|d| {
                d.remove::<f64>(preview_id);
                d.remove::<(f64, f64)>(grab_id);
            });
            let change = send(ui, id, v, true);
            change.filter(|c| c.more || (c.value - value).abs() > 1e-9)
        }
        Drag::None => None,
    }
}

/// The gesture the clip panel's drags send, one drag at a time.
const GESTURE: &str = "clip-panel";

/// `params` with the drag's `gesture` when `change` is part of a drag.
fn with_more(mut params: serde_json::Value, change: Change) -> serde_json::Value {
    if change.more
        && let Some(map) = params.as_object_mut()
    {
        map.insert("gesture".into(), crate::interaction::commands::gesture(GESTURE));
    }
    params
}

/// The clip's name in the title row; a double-click opens a text field to rename it
/// (`clip.rename`): Enter keeps the name, Escape or a click elsewhere leaves it.
pub(super) fn clip_name(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    name: &str,
    at: ClipRef,
    actions: &mut Vec<Action>,
) {
    let id = Id::unique("clip-panel-name");
    let editing = id.with("typing");
    if let Some(mut text) = ui.data(|d| d.get_temp::<String>(editing)) {
        let edit = egui::TextEdit::singleline(&mut text).id(id.with("text")).font(theme::ui_font(theme::TEXT));
        let response = widgets::text_input_at(ui, rect, edit);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Clip name"));
        if ui.data(|d| d.get_temp::<bool>(id.with("started"))).is_none() {
            response.request_focus();
            ui.data_mut(|d| d.insert_temp(id.with("started"), true));
        }
        let entered = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if response.lost_focus() || entered || escaped {
            ui.data_mut(|d| {
                d.remove::<String>(editing);
                d.remove::<bool>(id.with("started"));
            });
            if entered && !escaped && text != name {
                actions.push(Action::new("clip.rename", on_clip(at, json!({ "name": text }))));
            }
        } else {
            ui.data_mut(|d| d.insert_temp(editing, text));
        }
        return;
    }
    let response = ui.interact(rect, id, Sense::click()).on_hover_text("Double-click to rename");
    let label = format!("Clip name: {name}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    widgets::text_in(painter, rect, Align2::LEFT_CENTER, name, theme::ui_font(theme::TEXT), super::title_ink());
    if response.double_clicked() {
        ui.data_mut(|d| d.insert_temp(editing, name.to_string()));
    }
}

/// A small push button ([`push_button`]); returns whether it was clicked.
pub(super) fn small_button(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    label: &str,
    enabled: bool,
) -> bool {
    let size = if rect.height() < 15.0 { theme::TEXT_TINY } else { theme::TEXT_SMALL };
    let id = Id::unique(("clip-panel-button", label));
    push_button(ui, painter, rect, id, (text, label), enabled, size).clicked()
}

/// A switch the width of its part, showing `text`, lit while on; named "`name`: On" or "Off".
pub(super) fn toggle(ui: &Ui, painter: &egui::Painter, rect: Rect, name: &str, text: &str, on: bool) -> bool {
    let state = if on { "On" } else { "Off" };
    let response = widgets::button_area(ui, rect, Id::unique(("clip-panel-switch", name)), format!("{name}: {state}"));
    let ink = switch_face(ui, painter, rect, &response, on);
    widgets::text_in(painter, rect, Align2::CENTER_CENTER, text, theme::ui_font(theme::TEXT_SMALL), ink);
    response.clicked()
}

/// The Scale switch: a little keyboard, lit while the clip has a scale. Returns whether it was
/// clicked.
fn scale_switch(ui: &Ui, painter: &egui::Painter, rect: Rect, on: bool) -> bool {
    let state = if on { "On" } else { "Off" };
    let response =
        widgets::button_area(ui, rect, Id::unique("clip-panel-scale-switch"), format!("Scale switch: {state}"));
    let ink = switch_face(ui, painter, rect, &response, on);
    let keys = Rect::from_center_size(rect.center(), Vec2::new(12.0, 10.0));
    let line = egui::Stroke::new(1.0, ink);
    painter.rect_stroke(keys, 1.0, line, egui::StrokeKind::Inside);
    for third in [1.0, 2.0] {
        let x = (keys.left() + keys.width() * third / 3.0).round() + 0.5;
        painter.vline(x, keys.y_range(), line);
        painter.rect_filled(Rect::from_min_size(Pos2::new(x - 1.5, keys.top()), Vec2::new(3.0, 5.5)), 0.0, ink);
    }
    let clicked = response.clicked();
    response.on_hover_text("The clip's scale: its rows are marked, and Fold and Fit to scale use it; the piano roll toolbar's Scale is the same switch");
    clicked
}

/// A name over a control: the name at the left of `rect`, small.
pub(super) fn name_over(painter: &egui::Painter, rect: Rect, text: &str, align: Align2) {
    widgets::text_in(painter, rect, align, text, theme::ui_font(theme::TEXT_TINY), super::caption_ink());
}

/// A drop-down field: its value and a chevron; a click opens its list right under it, as wide as
/// the field, the value in it lit. The list's entries are buttons named as they read; `None` is a
/// line between entries. Once clicked the field has the arrow keys (`widgets::chooser_keys`): with
/// its list closed (another click, or Escape) Up and Down pick the entry before or after the one
/// chosen, without the list; with it open they move a highlight through it and Enter picks that.
/// Returns the index of the entry picked.
#[allow(clippy::too_many_arguments)]
pub(super) fn drop_down(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: Id,
    name: &str,
    shown: &str,
    entries: &[Option<(&str, bool)>],
    list_width: f32,
) -> Option<usize> {
    let response = widgets::button_area(ui, rect, id, format!("{name}: {shown}"));
    let ink = list_face(ui, painter, rect, &response);
    let text = Rect::from_min_max(rect.min + Vec2::new(6.0, 0.0), rect.max - Vec2::new(14.0, 0.0));
    widgets::text_in(painter, text, Align2::LEFT_CENTER, shown, theme::ui_font(theme::TEXT_SMALL), ink);
    // The chevron is the list's own color, unless a theme colors the list's text.
    let themed =
        crate::kit::element::DROPDOWN.attribute("kind", "panel").look().themed(crate::kit::element::Paint::Color);
    let chevron =
        themed.unwrap_or_else(|| crate::kit::element::DROPDOWN_ARROW.attribute("kind", "panel").look().color());
    widgets::chevron(painter, Pos2::new(rect.right() - 8.0, rect.center().y), false, chevron);
    let mut picked = None;
    // The arrow keys, once the field was clicked: the entries they step through (no lines), the
    // one chosen, and the one lit in the open list.
    let open = egui::Popup::menu(&response).is_open();
    let (steps, enter) = widgets::chooser_keys(ui, &response, open);
    let choices: Vec<usize> = entries.iter().enumerate().filter_map(|(i, e)| e.map(|_| i)).collect();
    let current = entries.iter().position(|e| e.is_some_and(|(_, selected)| selected));
    let stepped = |from: Option<usize>| {
        let at = from.and_then(|f| choices.iter().position(|i| *i == f));
        let last = choices.len().saturating_sub(1) as i32;
        let next = at.map_or(0, |at| (at as i32 + steps).clamp(0, last) as usize);
        choices.get(next).copied()
    };
    let lit_id = id.with("lit");
    if !open {
        ui.ctx().data_mut(|d| d.remove::<usize>(lit_id));
        if steps != 0 {
            picked = stepped(current).filter(|index| Some(*index) != current);
        }
    }
    let mut lit_entry = open.then(|| ui.ctx().data(|d| d.get_temp::<usize>(lit_id)).or(current)).flatten();
    if open && steps != 0 {
        lit_entry = stepped(lit_entry);
        if let Some(lit) = lit_entry {
            ui.ctx().data_mut(|d| d.insert_temp(lit_id, lit));
        }
    }
    egui::Popup::menu(&response).width(list_width).gap(2.0).align(egui::RectAlign::BOTTOM_START).show(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
        if enter && let Some(lit) = lit_entry {
            picked = Some(lit);
            ui.close();
        }
        for (index, entry) in entries.iter().enumerate() {
            let Some((label, selected)) = entry else {
                let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0), Sense::hover());
                let ink = crate::kit::element::SEPARATOR.attribute("kind", "menu").look().color();
                ui.painter().hline(line.x_range(), line.center().y, theme::hairline(ink));
                continue;
            };
            let (row, item) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::click());
            item.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *selected, *label));
            // A row is a `list-row[kind="menu"]`, `[selected]` while chosen, as a menu's rows are;
            // the one the keys are on is lit as the one under the pointer is.
            let hot = item.hovered() || lit_entry == Some(index);
            let ink = crate::kit::menu::row_face(ui.painter(), row, *selected, hot, true);
            let inset = row.shrink2(Vec2::new(6.0, 0.0));
            widgets::text_in(ui.painter(), inset, Align2::LEFT_CENTER, label, theme::ui_font(theme::TEXT_SMALL), ink);
            if item.clicked() {
                picked = Some(index);
                ui.close();
            }
        }
    });
    picked
}

/// The widths and gaps of the panel's parts in a row, as the design has them: Clip, Audio, then
/// Gain and Pitch.
pub(super) const CLIP_PART: f32 = 156.0;
const AUDIO_PART: f32 = 112.0;
/// The warp mode's settings (the audio editor's tools are in its own header).
const WARP_PART: f32 = 110.0;
const GAIN_PART: f32 = 128.0;
pub(super) const PART_GAP: f32 = 12.0;
/// The space between two parts one over the other.
const PART_GAP_DOWN: f32 = 14.0;
/// The panel's width in a row: its four parts, their gaps and its padding. It is the widest the
/// panel is made; a narrower one folds its parts into fewer columns (› Layout).
pub(super) const ROW_WIDTH: f32 = CLIP_PART + AUDIO_PART + WARP_PART + GAIN_PART + PART_GAP * 3.0 + 16.0;
/// The narrowest the panel is made: two columns, the Clip part's and one as wide as the widest
/// other part (Gain and Pitch).
pub(super) const LEAST_WIDTH: f32 = CLIP_PART + GAIN_PART + PART_GAP + 16.0;
/// A name over a field, a field, a toggle, and the space between controls.
pub(super) const NAME: f32 = 14.0;
pub(super) const FIELD: f32 = 18.0;
pub(super) const TOGGLE: f32 = 20.0;
pub(super) const GAP: f32 = 6.0;
/// The height of the Gain and Pitch part when the panel is stacked.
const STACKED_GAIN: f32 = 150.0;

/// How tall the Clip and Audio parts are.
const CLIP_HEIGHT: f32 = (NAME + FIELD) * 3.0 + TOGGLE + GAP * 3.0;
const AUDIO_HEIGHT: f32 = TOGGLE + FIELD + (NAME + FIELD + 4.0 + FIELD + 3.0 + 12.0) + TOGGLE + GAP * 3.0;

/// How tall the panel is with its parts one under another (the detail area stacked).
pub(super) fn stacked_height(_info: &ClipInfo) -> f32 {
    CLIP_HEIGHT + 14.0 + AUDIO_HEIGHT + 14.0 + WARP_HEIGHT + 14.0 + STACKED_GAIN + 16.0
}

/// The parts of an audio clip's panel, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Clip,
    Audio,
    Warp,
    Gain,
}

impl Part {
    /// How wide and tall the part is.
    fn size(self) -> (f32, f32) {
        match self {
            Part::Clip => (CLIP_PART, CLIP_HEIGHT),
            Part::Audio => (AUDIO_PART, AUDIO_HEIGHT),
            Part::Warp => (WARP_PART, WARP_HEIGHT),
            Part::Gain => (GAIN_PART, STACKED_GAIN),
        }
    }
}

/// How tall a run of parts of `sizes` is, one over another.
fn run_height(run: &[(f32, f32)]) -> f32 {
    run.iter().map(|s| s.1).sum::<f32>() + PART_GAP_DOWN * run.len().saturating_sub(1) as f32
}

/// The parts of `sizes` (each a width and a height, in order) folded into columns within
/// `width`: each column a run of parts one over another, the columns side by side. Of the ways
/// that fit, the least tall (then the narrowest); one column when none fits. Returns where each
/// column's run ends.
pub(super) fn fold(sizes: &[(f32, f32)], width: f32) -> Vec<usize> {
    let n = sizes.len();
    if n == 0 {
        return Vec::new();
    }
    let mut best: Option<(f32, f32, Vec<usize>)> = None;
    // Each bit says whether a new column starts after that part.
    for cuts in 0u32..(1 << (n - 1)) {
        let ends: Vec<usize> = (0..n).filter(|i| *i == n - 1 || cuts & (1 << i) != 0).map(|i| i + 1).collect();
        let (mut wide, mut tall, mut from) = (0.0_f32, 0.0_f32, 0);
        for (column, end) in ends.iter().enumerate() {
            let run = sizes.get(from..*end).unwrap_or_default();
            wide += run.iter().map(|s| s.0).fold(0.0, f32::max) + if column > 0 { PART_GAP } else { 0.0 };
            tall = tall.max(run_height(run));
            from = *end;
        }
        let better = best.as_ref().is_none_or(|(t, w, _)| tall < *t - 0.5 || ((tall - *t).abs() <= 0.5 && wide < *w));
        if wide <= width + 0.5 && better {
            best = Some((tall, wide, ends));
        }
    }
    best.map_or_else(|| vec![n], |(_, _, ends)| ends)
}

/// The title row of a clip's panel: its color (a click opens the palette), its name (a
/// double-click renames it), its length in beats and, for a clip with an editor, the Clip /
/// Devices switch. Returns the switch's pick.
pub(super) fn title_row(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    info: &ClipInfo,
    at: ClipRef,
    panel: &AudioPanel,
    actions: &mut Vec<Action>,
) -> Option<Showing> {
    let swatch = Rect::from_center_size(Pos2::new(rect.left() + 8.0 + 6.0, rect.center().y), Vec2::splat(12.0));
    // `icon[kind="swatch"]`: its `color` where the clip has none, its `border-color` round it.
    let look = crate::kit::element::ICON.attribute("kind", "swatch").look();
    let color = panel.color.map_or_else(|| look.color(), color_picker::color32);
    painter.rect_filled(swatch, 2.0, color);
    painter.rect_stroke(swatch, 2.0, theme::hairline(look.border()), egui::StrokeKind::Inside);
    // An arrangement clip's or a slot's: `clip.setColor` and `clip.setColorMany` take either.
    {
        let response = widgets::button_area(ui, swatch, Id::unique(("clip-panel-color", panel.clip.0)), "Clip color");
        egui::Popup::menu(&response).show(|ui| {
            color_picker::clip_row(ui, panel.color, &[panel.clip], actions);
            if crate::kit::menu::entry(ui, "Track color", None, true).clicked() {
                actions.push(Action::new("clip.setColor", json!({ "clip": panel.clip.0, "color": "none" })));
                ui.close();
            }
        });
    }
    title_rest(ui, painter, rect, swatch, info, at, panel, actions)
}

/// The title row after the swatch: the clip's name, its length and the Clip / Devices switch.
#[allow(clippy::too_many_arguments)]
fn title_rest(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    swatch: Rect,
    info: &ClipInfo,
    at: ClipRef,
    panel: &AudioPanel,
    actions: &mut Vec<Action>,
) -> Option<Showing> {
    let mut right_edge = rect.right() - 8.0;
    let mut picked = None;
    if let Some(showing) = info.switch {
        let width = SWITCH_PART * 2.0 + 1.0;
        let at = Rect::from_center_size(
            Pos2::new(right_edge - width / 2.0, rect.center().y),
            Vec2::new(width, SWITCH_HEIGHT),
        );
        picked = switch(ui, painter, at, showing, info.switch_both);
        right_edge = at.left() - 8.0;
    }
    let length = format!("{} beats", (panel.length_beats * 100.0).round() / 100.0);
    let mono = theme::mono_font(theme::TEXT_TINY);
    let length_width = widgets::text_width(ui, &length, mono.clone());
    let right =
        Rect::from_min_max(Pos2::new(right_edge - length_width, rect.top()), Pos2::new(right_edge, rect.bottom()));
    widgets::text_in(painter, right, Align2::RIGHT_CENTER, &length, mono, super::hint_ink());
    let name =
        Rect::from_min_max(Pos2::new(swatch.right() + 8.0, rect.top()), Pos2::new(right.left() - 8.0, rect.bottom()));
    if info.picked.len() > 1 {
        // Several clips picked: the name is a list of them, the one the piano roll or the audio
        // editor edits lit; picking another gives it the focus (#1054).
        let field = Rect::from_center_size(name.center(), Vec2::new(name.width(), FIELD));
        let shown = info.picked.iter().find(|(.., focused)| *focused).map_or("", |(_, _, name, _)| name.as_str());
        let entries: Vec<Option<(&str, bool)>> =
            info.picked.iter().map(|(_, _, name, focused)| Some((name.as_str(), *focused))).collect();
        let id = Id::unique("clip-panel-editing");
        if let Some(index) = drop_down(ui, painter, field, id, "Editing", shown, &entries, field.width().max(160.0))
            && let Some((track, clip, _, false)) = info.picked.get(index)
        {
            actions.push(Action::new("view.focusClip", json!({ "track": track.0, "clip": clip.0 })));
        }
    } else if info.others.is_empty() {
        clip_name(ui, painter, name, &info.name, at, actions);
    } else {
        let text = format!("{} selected", info.others.len() + 1);
        widgets::text_in(painter, name, Align2::LEFT_CENTER, &text, theme::ui_font(theme::TEXT), super::title_ink());
    }
    picked
}

/// The audio clip's parts in `area` under the title row: side by side in a row, one under another
/// when `stacked` (`docs/spec/clip-panel.md` › Layout).
#[allow(clippy::too_many_arguments)]
pub(super) fn audio_panel(
    ui: &mut Ui,
    painter: &egui::Painter,
    area: Rect,
    info: &ClipInfo,
    at: ClipRef,
    panel: &AudioPanel,
    stacked: bool,
    actions: &mut Vec<Action>,
) {
    let from = actions.len();
    audio_parts(ui, painter, area, info, at, panel, stacked, actions);
    // Several audio clips picked: what the panel sets on this one (Warp, its mode and settings,
    // tempo, gain, pitch) it sets on every one, one undo step (› Several clips).
    let now = ui.input(|i| i.time);
    let more = fan_out(actions.get_mut(from..).unwrap_or_default(), at, &info.audio_others, now);
    actions.extend(more);
}

/// The commands that set what several picked audio clips share.
const SHARED: [&str; 3] = ["clip.setAudio", "clip.setGain", "clip.setTempo"];

/// The same commands as those of `pushed` that set what the clips share on `at`, for each clip of
/// `others`, all in one gesture (the drag's own, else one for the click at `now`), which the
/// pushed one takes too, so the change is one undo step.
fn fan_out(pushed: &mut [Action], at: ClipRef, others: &[u32], now: f64) -> Vec<Action> {
    let ClipRef::Arrangement(_, id) = at else { return Vec::new() };
    if others.is_empty() {
        return Vec::new();
    }
    let mut more = Vec::new();
    for action in pushed.iter_mut() {
        if !SHARED.contains(&action.id) || action.params.get("clip").and_then(|c| c.as_u64()) != Some(u64::from(id.0)) {
            continue;
        }
        let gesture = action
            .params
            .get("gesture")
            .cloned()
            .unwrap_or_else(|| crate::interaction::commands::gesture(format_args!("clips {now:.3}")));
        action.params["gesture"] = gesture.clone();
        for other in others {
            let mut params = action.params.clone();
            params["clip"] = json!(other);
            params["gesture"] = gesture.clone();
            more.push(Action::new(action.id, params));
        }
    }
    more
}

#[allow(clippy::too_many_arguments)]
fn audio_parts(
    ui: &mut Ui,
    painter: &egui::Painter,
    area: Rect,
    info: &ClipInfo,
    at: ClipRef,
    panel: &AudioPanel,
    stacked: bool,
    actions: &mut Vec<Action>,
) {
    let area = area.shrink(8.0);
    if stacked {
        let mut top = area.top();
        let part =
            |top: f32, height: f32| Rect::from_min_size(Pos2::new(area.left(), top), Vec2::new(area.width(), height));
        top = clip_part(ui, painter, part(top, area.height()), info, at, panel, actions) + 14.0;
        top = audio_part(ui, painter, part(top, area.bottom() - top), info, at, panel, actions) + 14.0;
        if has_mode_settings(info.stretch) {
            top = warp_part(ui, painter, part(top, area.bottom() - top), info, at, panel, actions) + 14.0;
        }
        let gain = part(top, STACKED_GAIN.min(area.bottom() - top));
        gain_and_pitch(ui, painter, gain, info, at, panel, true, actions);
        return;
    }
    // In a row, the parts fold into as many columns as the panel's width holds (› Layout); what
    // is taller than the area scrolls with the wheel.
    let parts: Vec<Part> = [Part::Clip, Part::Audio, Part::Warp, Part::Gain]
        .into_iter()
        // A mode with no settings of its own (Smooth, Repitch and the others) has no settings part:
        // a column saying so took a column's room from the rest.
        .filter(|p| *p != Part::Warp || has_mode_settings(info.stretch))
        .collect();
    let sizes: Vec<(f32, f32)> = parts.iter().map(|p| p.size()).collect();
    let ends = fold(&sizes, area.width());
    let mut from = 0;
    let tall = ends
        .iter()
        .map(|end| {
            let height = run_height(sizes.get(from..*end).unwrap_or_default());
            from = *end;
            height
        })
        .fold(0.0, f32::max);
    let scroll_id = Id::unique(("clip-panel-scroll", panel.clip.0));
    let most = (tall - area.height()).max(0.0);
    let mut scroll = ui.data(|d| d.get_temp::<f32>(scroll_id)).unwrap_or(0.0);
    if most > 0.0 && ui.rect_contains_pointer(area) {
        scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    let scroll = scroll.clamp(0.0, most);
    ui.data_mut(|d| d.insert_temp(scroll_id, scroll));
    // The parts are cut at the area's edges, and so is where they can be pressed.
    let clip_rect = area.expand(4.0).intersect(ui.clip_rect());
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area));
    inner.set_clip_rect(clip_rect);
    let painter = &painter.with_clip_rect(clip_rect);
    let (mut left, mut from) = (area.left(), 0);
    for end in ends {
        let run = parts.get(from..end).unwrap_or_default();
        from = end;
        let wide = run.iter().map(|p| p.size().0).fold(0.0, f32::max);
        let mut top = area.top() - scroll;
        for part in run {
            let (width, height) = part.size();
            let rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height));
            let ui = &mut inner;
            match part {
                Part::Clip => _ = clip_part(ui, painter, rect, info, at, panel, actions),
                Part::Audio => _ = audio_part(ui, painter, rect, info, at, panel, actions),
                Part::Warp => _ = warp_part(ui, painter, rect, info, at, panel, actions),
                Part::Gain => gain_and_pitch(ui, painter, rect, info, at, panel, false, actions),
            }
            top += height + PART_GAP_DOWN;
        }
        left += wide + PART_GAP;
    }
}

/// Two fields side by side with their names over them, each with a Set button at the right of its
/// name when the playhead is known; returns the rects of the two fields.
pub(super) fn pair(part: Rect, top: f32) -> [(Rect, Rect); 2] {
    let half = (part.width() - GAP) / 2.0;
    [0.0, 1.0].map(|i| {
        let left = part.left() + i * (half + GAP);
        let name = Rect::from_min_size(Pos2::new(left, top), Vec2::new(half, NAME));
        let field = Rect::from_min_size(Pos2::new(left, top + NAME), Vec2::new(half, FIELD));
        (name, field)
    })
}

/// The Set button at the right of a name row.
pub(super) fn set_button(name: Rect) -> Rect {
    Rect::from_min_max(Pos2::new(name.right() - 24.0, name.top()), Pos2::new(name.right(), name.bottom() - 1.0))
}

/// The Clip part: the start and end markers, the loop with its position and length, and the
/// scale. Returns where it ends.
pub(super) fn clip_part(
    ui: &mut Ui,
    painter: &egui::Painter,
    part: Rect,
    info: &ClipInfo,
    at: ClipRef,
    panel: &AudioPanel,
    actions: &mut Vec<Action>,
) -> f32 {
    let clip = panel.clip;
    let bar = bar_of(panel);
    let quarter = |v: f64| (v * 4.0).round() / 4.0;
    let markers = Field {
        range: (0.0, 120_000.0),
        per_point: 0.0625,
        per_tick: 0.25,
        snap: |v| (v * 4.0).round() / 4.0,
        align: Align2::RIGHT_CENTER,
        dim: false,
        semitones: false,
        typed_over: false,
        reset: None,
    };
    let position = |v: f64| bars_text(v, bar, true);
    let parse_position = |t: &str| bars_parse(t, bar, true);
    let length_shown = |v: f64| bars_text(v, bar, false);
    let parse_length = |t: &str| bars_parse(t, bar, false);
    let places = |t: &str| bars_places(t, bar);
    let as_position = || Text { shown: &position, parse: &parse_position, places: Some(&places) };
    // An arrangement clip's Set buttons stay where they are, grayed while the playhead is outside
    // the clip, so they do not come and go as a loop passes the clip's end.
    let set_to = |ui: &Ui, painter: &egui::Painter, name: Rect, what: &str| {
        if !panel.set_buttons {
            return None;
        }
        let label = format!("Set {what} to the playhead");
        let clicked = small_button(ui, painter, set_button(name), "Set", &label, panel.playhead.is_some());
        panel.playhead.filter(|_| clicked)
    };
    let mut y = part.top();
    // Rows that do not fit under the part's bottom are left out whole, not cut.
    let fits = |y: f32, height: f32| y + height <= part.bottom() + 0.5;
    if !fits(y, NAME + FIELD) {
        return y;
    }
    // Start and End: where in its content the clip plays from and to.
    let [(start_name, start_field), (end_name, end_field)] = pair(part, y);
    name_over(painter, start_name, "Start", Align2::LEFT_BOTTOM);
    name_over(painter, end_name, "End", Align2::LEFT_BOTTOM);
    let start_range = (0.0, (info.markers.1 - 0.25).max(0.0));
    let end_range = (info.markers.0 + 0.25, 120_000.0);
    let id = Id::unique(("clip-panel-field", "Start marker", clip.0));
    let start = number_field(
        ui,
        painter,
        start_field,
        id,
        "Start marker",
        info.markers.0,
        as_position(),
        Field { range: start_range, ..markers },
    )
    .or_else(|| {
        set_to(ui, painter, start_name, "Start marker")
            .map(|p| Change { value: quarter(p).clamp(start_range.0, start_range.1), more: false })
    });
    if let Some(change) = start {
        actions.push(Action::new("clip.setStart", with_more(on_clip(at, json!({ "offset": change.value })), change)));
    }
    let id = Id::unique(("clip-panel-field", "End marker", clip.0));
    let end = number_field(
        ui,
        painter,
        end_field,
        id,
        "End marker",
        info.markers.1,
        as_position(),
        Field { range: end_range, ..markers },
    )
    .or_else(|| {
        set_to(ui, painter, end_name, "End marker")
            .map(|p| Change { value: quarter(p).clamp(end_range.0, end_range.1), more: false })
    });
    if let Some(change) = end {
        let params = on_clip(at, json!({ "length": change.value - info.markers.0 }));
        actions.push(Action::new("clip.setLength", with_more(params, change)));
    }
    y += NAME + FIELD + GAP;
    if !fits(y, TOGGLE) {
        return y;
    }
    // The loop switch, the width of the part.
    let switch = Rect::from_min_size(Pos2::new(part.left(), y), Vec2::new(part.width(), TOGGLE));
    if toggle(ui, painter, switch, "Loop", "Loop", info.looping) {
        // Several clips selected: one undo step for all of them, the click's own gesture.
        let gesture = crate::interaction::commands::gesture(format_args!("loop {:.3}", ui.input(|i| i.time)));
        let joined = |mut params: serde_json::Value| {
            if !info.others.is_empty() {
                params["gesture"] = gesture.clone();
            }
            params
        };
        for other in &info.others {
            actions.push(Action::new("clip.setLoop", joined(json!({ "clip": other, "loop": !info.looping }))));
        }
        actions.push(Action::new("clip.setLoop", joined(on_clip(at, json!({ "loop": !info.looping })))));
    }
    y += TOGGLE + GAP;
    if !fits(y, NAME + FIELD) {
        return y;
    }
    // Position and Length: dimmed while the loop is off; a change turns it on.
    let (start, end) = info.loop_range.unwrap_or(info.markers);
    let length = (end - start).max(0.25);
    let [(position_name, position_field), (length_name, length_field)] = pair(part, y);
    name_over(painter, position_name, "Position", Align2::LEFT_BOTTOM);
    name_over(painter, length_name, "Length", Align2::LEFT_BOTTOM);
    let dim = info.loop_range.is_none();
    let position_range = (0.0, 120_000.0 - length);
    let id = Id::unique(("clip-panel-field", "Loop position", clip.0));
    let moved = number_field(
        ui,
        painter,
        position_field,
        id,
        "Loop position",
        start,
        as_position(),
        Field { range: position_range, dim, ..markers },
    )
    .or_else(|| {
        set_to(ui, painter, position_name, "Loop position")
            .map(|p| Change { value: quarter(p).clamp(position_range.0, position_range.1), more: false })
    });
    if let Some(change) = moved {
        // The position moves the loop whole.
        let params = on_clip(at, json!({ "start": change.value, "end": change.value + length }));
        actions.push(Action::new("clip.setLoop", with_more(params, change)));
    }
    let length_range = (0.25, 120_000.0 - start);
    let id = Id::unique(("clip-panel-field", "Loop length", clip.0));
    let text = Text { shown: &length_shown, parse: &parse_length, places: Some(&places) };
    let resized = number_field(
        ui,
        painter,
        length_field,
        id,
        "Loop length",
        length,
        text,
        Field { range: length_range, dim, ..markers },
    )
    .or_else(|| {
        set_to(ui, painter, length_name, "Loop length")
            .map(|p| Change { value: quarter(p - start).clamp(length_range.0, length_range.1), more: false })
    });
    if let Some(change) = resized {
        let params = on_clip(at, json!({ "start": start, "end": start + change.value }));
        actions.push(Action::new("clip.setLoop", with_more(params, change)));
    }
    y += NAME + FIELD + GAP;
    if !fits(y, NAME + FIELD) {
        return y;
    }
    // The scale: a switch, its root and its mode, each a list under its field. Off, the root and the
    // mode show the scale the switch turns on: the clip's own from before, or Settings' Default
    // scale; picking either turns the scale on with it.
    let name = Rect::from_min_size(Pos2::new(part.left(), y), Vec2::new(part.width(), NAME));
    name_over(painter, name, "Scale", Align2::LEFT_BOTTOM);
    let switch = Rect::from_min_size(Pos2::new(part.left(), y + NAME), Vec2::new(FIELD + 6.0, FIELD));
    let root_rect = Rect::from_min_size(Pos2::new(switch.right() + 4.0, switch.top()), Vec2::new(46.0, FIELD));
    let mode_rect = Rect::from_min_max(
        Pos2::new(root_rect.right() + 4.0, root_rect.top()),
        Pos2::new(part.right(), root_rect.bottom()),
    );
    // The same switch as the piano roll toolbar's Scale: it keeps a clip's scale under the clip.
    let address = crate::detail::piano_roll::clip_address(at);
    let (root, mode) = panel
        .scale
        .map(|s| (s.root(), s.mode))
        .unwrap_or_else(|| crate::detail::piano_roll::switch_scale(ui.ctx(), &address));
    let root_name = ROOT_NAMES.get(usize::from(root)).copied().unwrap_or("C");
    if scale_switch(ui, painter, switch, panel.scale.is_some()) {
        let params = crate::detail::piano_roll::scale_switch_params(ui.ctx(), &address, panel.scale);
        actions.push(Action::new("clip.setScale", on_clip(at, params)));
    }
    let name_of = |class: usize| crate::detail::piano_roll::pitch_class_name(u8::try_from(class).unwrap_or(0));
    let roots: Vec<Option<(&str, bool)>> = (0..12).map(|i| Some((name_of(i), usize::from(root) == i))).collect();
    let id = Id::unique(("clip-panel-scale-root", panel.clip.0));
    let root_shown = name_of(usize::from(root));
    if let Some(picked) =
        drop_down(ui, painter, root_rect, id, "Scale root", root_shown, &roots, root_rect.width() + 20.0)
    {
        let name = ROOT_NAMES.get(picked).copied().unwrap_or("C");
        actions.push(Action::new("clip.setScale", on_clip(at, json!({ "root": name, "mode": mode.name() }))));
    }
    let modes: Vec<Option<(&str, bool)>> = ScaleMode::ALL.iter().map(|m| Some((m.label(), mode == *m))).collect();
    let id = Id::unique(("clip-panel-scale-mode", panel.clip.0));
    if let Some(picked) = drop_down(
        ui,
        painter,
        mode_rect,
        id,
        "Scale mode",
        mode.label(),
        &modes,
        mode_rect.width() + root_rect.width() + 4.0,
    ) && let Some(picked) = ScaleMode::ALL.get(picked)
    {
        actions.push(Action::new("clip.setScale", on_clip(at, json!({ "root": root_name, "mode": picked.name() }))));
    }
    y + NAME + FIELD
}

/// The Audio part: warp, the warp mode, the clip's tempo and the gain envelope's switch. Returns
/// where it ends.
fn audio_part(
    ui: &mut Ui,
    painter: &egui::Painter,
    part: Rect,
    info: &ClipInfo,
    at: ClipRef,
    panel: &AudioPanel,
    actions: &mut Vec<Action>,
) -> f32 {
    let clip = panel.clip;
    let row = |y: f32, height: f32| Rect::from_min_size(Pos2::new(part.left(), y), Vec2::new(part.width(), height));
    let mut y = part.top();
    if toggle(ui, painter, row(y, TOGGLE), "Warp", "Warp", info.warped) {
        actions.push(Action::new("clip.setAudio", on_clip(at, json!({ "warp": !info.warped }))));
    }
    y += TOGGLE + GAP;
    // The warp mode: a list of the six under the field.
    let shown = WARP_MODES.iter().find(|(m, _, _)| *m == info.stretch).map_or("Smooth", |(_, _, s)| s);
    let entries: Vec<Option<(&str, bool)>> =
        WARP_MODES.iter().map(|(m, _, text)| Some((*text, *m == info.stretch))).collect();
    let field = row(y, FIELD);
    let id = Id::unique(("clip-panel-mode", panel.clip.0));
    if let Some(picked) = drop_down(ui, painter, field, id, "Mode", shown, &entries, field.width())
        && let Some((mode, name, _)) = WARP_MODES.get(picked)
        && *mode != info.stretch
    {
        actions.push(Action::new("clip.setAudio", on_clip(at, json!({ "mode": name }))));
    }
    y += FIELD + GAP;
    // The tempo: its name with Find, the field, ÷2 and ×2, and where it came from.
    let name = row(y, NAME);
    name_over(painter, name, "Tempo", Align2::LEFT_BOTTOM);
    let find = set_button(name);
    // A push button, as the panel's other buttons.
    let id = Id::unique(("clip-panel-find", panel.clip.0));
    let response = push_button(ui, painter, find, id, ("Find", "Find tempo"), true, theme::TEXT_TINY);
    let mut set: Option<(f64, TempoSource, bool)> = None;
    let open = egui::Popup::menu(&response).show(|ui| {
        // Wide enough for "File name: 120.00" on one line: the menu took the button's narrow
        // width and broke every entry over two lines.
        ui.set_min_width(140.0);
        let names = [
            (TempoSource::Metadata, "Metadata"),
            (TempoSource::Name, "File name"),
            (TempoSource::Detected, "Detected"),
        ];
        match &panel.candidates {
            None => {
                crate::kit::menu::hint(ui, "Looking…");
            }
            Some(found) => {
                for ((source, text), bpm) in names.into_iter().zip(found.iter()) {
                    let shown = bpm.map_or_else(|| format!("{text}: none"), |b| format!("{text}: {b:.2}"));
                    if crate::kit::menu::Entry::new(&shown).enabled(bpm.is_some()).show(ui).clicked() {
                        set = bpm.map(|b| (b, source, false));
                        ui.close();
                    }
                }
            }
        }
    });
    // The detail area works the sources out while the menu is open (they read the file).
    let wanted = open.is_some().then_some(panel.clip);
    ui.data_mut(|d| match wanted {
        Some(clip) => {
            d.insert_temp(find_tempo_key(), clip);
        }
        None => {
            if d.get_temp::<ClipId>(find_tempo_key()) == Some(panel.clip) {
                d.remove::<ClipId>(find_tempo_key());
            }
            // Asked again on the next opening: the file or the project may have changed since.
            d.remove::<[Option<f64>; 3]>(tempo_candidates_key(panel.clip));
        }
    });
    y += NAME;
    let tempo_field = Field {
        range: (*CLIP_TEMPO_RANGE.start(), *CLIP_TEMPO_RANGE.end()),
        per_point: 0.25,
        per_tick: 1.0,
        snap: thousandth,
        align: Align2::RIGHT_CENTER,
        dim: false,
        semitones: false,
        // Typed over as the control bar's tempo is; no tempo to put it back to on a double-click.
        typed_over: true,
        reset: None,
    };
    let id = Id::unique(("clip-panel-field", "Tempo", clip.0));
    let value = panel.tempo.unwrap_or(f64::NAN);
    let shown_tempo = |v: f64| if v.is_finite() { format!("{v:.3}") } else { "—".to_string() };
    let text = Text { shown: &shown_tempo, parse: &plain_number, places: Some(&tempo_places) };
    let typed_tempo = number_field(ui, painter, row(y, FIELD), id, "Tempo", value, text, tempo_field);
    if let Some(change) = typed_tempo {
        set = Some((change.value, TempoSource::Manual, change.more));
    }
    // The tempo as dragged so far, for the Arrangement to draw the clip at on every frame; kept
    // after the drag until the project has it, so the clip does not flash back for a frame.
    let dragged = ui.data(|d| d.get_temp::<f64>(id.with("preview"))).map(thousandth);
    publish_preview(ui, panel.clip, dragged, typed_tempo.map(|c| c.value), value, Dragged::Tempo);
    y += FIELD + 4.0;
    let half = (part.width() - 4.0) / 2.0;
    let halve = Rect::from_min_size(Pos2::new(part.left(), y), Vec2::new(half, FIELD));
    let double = Rect::from_min_size(Pos2::new(part.left() + half + 4.0, y), Vec2::new(half, FIELD));
    let known = panel.tempo.is_some();
    if small_button(ui, painter, halve, "÷2", "Halve the tempo", known) {
        set = panel.tempo.map(|t| (t / 2.0, TempoSource::Manual, false));
    }
    if small_button(ui, painter, double, "×2", "Double the tempo", known) {
        set = panel.tempo.map(|t| (t * 2.0, TempoSource::Manual, false));
    }
    y += FIELD + 3.0;
    let source = source_text(panel.tempo_source, info.warped);
    widgets::text_in(
        painter,
        row(y, 12.0),
        Align2::RIGHT_CENTER,
        source,
        theme::ui_font(theme::TEXT_TINY),
        super::hint_ink(),
    );
    y += 12.0 + GAP;
    if let Some((bpm, source, more)) = set {
        let bpm = bpm.clamp(*CLIP_TEMPO_RANGE.start(), *CLIP_TEMPO_RANGE.end());
        let mut params = json!({ "bpm": bpm, "source": source.name() });
        if more {
            params["gesture"] = crate::interaction::commands::gesture(GESTURE);
        }
        actions.push(Action::new("clip.setTempo", on_clip(at, params)));
    }
    // Edit gain envelope: opens the envelope on the clip's waveform in the Arrangement for
    // editing, as Alt+E and the button by the clip's name do.
    // With several clips picked it is off: an envelope is one clip's.
    if matches!(at, ClipRef::Arrangement(..)) {
        if info.others.is_empty() {
            let on = crate::arrangement::envelope::is_editing(ui.ctx(), panel.clip);
            if toggle(ui, painter, row(y, TOGGLE), "Envelope", "Edit gain envelope", on) {
                crate::arrangement::envelope::toggle_editing(ui.ctx(), panel.clip);
            }
        } else {
            _ = small_button(ui, painter, row(y, TOGGLE), "Edit gain envelope", "Edit gain envelope", false);
        }
    }
    y + TOGGLE
}

/// The most the Warp part is tall: a caption and the settings of the mode with the most
/// (Rhythmic's three).
const WARP_HEIGHT: f32 = NAME + (NAME + FIELD + GAP) * 3.0;
/// What Rhythmic's Slice at list offers, and how each is shown.
const SLICES: [(SliceAt, &str); 5] = [
    (SliceAt::Transients, "Transients"),
    (SliceAt::Quarter, "1/4"),
    (SliceAt::Eighth, "1/8"),
    (SliceAt::Sixteenth, "1/16"),
    (SliceAt::ThirtySecond, "1/32"),
];

/// What Rhythmic's Tail list offers.
const TAILS: [(SliceTail, &str); 3] =
    [(SliceTail::Off, "Off"), (SliceTail::Loop, "Loop"), (SliceTail::BackAndForth, "Back and forth")];

/// A list under its name, both in `top`; the index of the entry picked, if one was.
fn named_list(
    ui: &mut Ui,
    painter: &egui::Painter,
    top: Rect,
    id: Id,
    name: &str,
    entries: &[(&str, bool)],
) -> Option<usize> {
    name_over(painter, Rect::from_min_size(top.min, Vec2::new(top.width(), NAME)), name, Align2::LEFT_BOTTOM);
    let shown = entries.iter().find(|(_, on)| *on).map_or("", |(text, _)| text);
    let listed: Vec<Option<(&str, bool)>> = entries.iter().map(|e| Some(*e)).collect();
    let field = Rect::from_min_size(Pos2::new(top.left(), top.top() + NAME), Vec2::new(top.width(), FIELD));
    drop_down(ui, painter, field, id, name, shown, &listed, top.width().max(110.0))
}

/// Whether the warp mode `mode` has settings of its own, which the Warp part shows.
fn has_mode_settings(mode: StretchMode) -> bool {
    matches!(mode, StretchMode::Rhythmic | StretchMode::Tonal | StretchMode::Texture)
}

/// The Warp part (`docs/spec/clip-panel.md` › Warp mode settings): the settings of the clip's
/// warp mode, each a `clip.setAudio` parameter (Rhythmic's Slice at, Tail and Envelope, Tonal's
/// Grain, Texture's Grain and Scatter). Returns where it ends.
fn warp_part(
    ui: &mut Ui,
    painter: &egui::Painter,
    part: Rect,
    info: &ClipInfo,
    at: ClipRef,
    panel: &AudioPanel,
    actions: &mut Vec<Action>,
) -> f32 {
    let row = |y: f32, height: f32| Rect::from_min_size(Pos2::new(part.left(), y), Vec2::new(part.width(), height));
    let mut y = part.top();
    let mode = WARP_MODES.iter().find(|(m, _, _)| *m == info.stretch).map_or("Smooth", |(_, _, shown)| shown);
    name_over(painter, row(y, NAME), &format!("{mode} settings"), Align2::LEFT_BOTTOM);
    y += NAME;
    let warp = info.warp;
    let clip = panel.clip.0;
    // A list under its name; the index of the entry picked, if one was.
    let list = |ui: &mut Ui, y: &mut f32, name: &str, entries: &[(&str, bool)]| {
        let id = Id::unique(("clip-panel-warp-list", name, clip));
        let pick = named_list(ui, painter, row(*y, NAME + FIELD), id, name, entries);
        *y += NAME + FIELD + GAP;
        pick
    };
    // A number under its name, in `unit`, within `range`; the change, if one was made.
    let number = |ui: &mut Ui, y: &mut f32, name: &str, value: f64, range: (f64, f64), unit: &'static str| {
        name_over(painter, row(*y, NAME), name, Align2::LEFT_BOTTOM);
        *y += NAME;
        let field = Field {
            range,
            per_point: 0.5,
            per_tick: 1.0,
            snap: whole,
            align: Align2::RIGHT_CENTER,
            dim: false,
            semitones: false,
            typed_over: false,
            reset: None,
        };
        let shown = move |v: f64| format!("{v:.0} {unit}");
        let text = Text { shown: &shown, parse: &plain_number, places: None };
        let id = Id::unique(("clip-panel-field", name, clip));
        let change = number_field(ui, painter, row(*y, FIELD), id, name, value, text, field);
        *y += FIELD + GAP;
        change
    };
    let set = |actions: &mut Vec<Action>, params: serde_json::Value| {
        actions.push(Action::new("clip.setAudio", on_clip(at, params)));
    };
    match info.stretch {
        StretchMode::Rhythmic => {
            let slices: Vec<(&str, bool)> = SLICES.iter().map(|(s, text)| (*text, *s == warp.slice)).collect();
            let pick = list(ui, &mut y, "Slice at", &slices);
            if let Some((slice, _)) = pick.and_then(|i| SLICES.get(i)).filter(|(s, _)| *s != warp.slice) {
                set(actions, json!({ "slice": slice.name() }));
            }
            let tails: Vec<(&str, bool)> = TAILS.iter().map(|(t, text)| (*text, *t == warp.tail)).collect();
            let pick = list(ui, &mut y, "Tail", &tails);
            if let Some((tail, _)) = pick.and_then(|i| TAILS.get(i)).filter(|(t, _)| *t != warp.tail) {
                set(actions, json!({ "tail": tail.name() }));
            }
            let range = (*ENVELOPE_RANGE.start(), *ENVELOPE_RANGE.end());
            if let Some(change) = number(ui, &mut y, "Envelope", warp.envelope, range, "%") {
                set(actions, with_more(json!({ "envelope": change.value }), change));
            }
        }
        StretchMode::Tonal | StretchMode::Texture => {
            let range = (*GRAIN_RANGE.start(), *GRAIN_RANGE.end());
            if let Some(change) = number(ui, &mut y, "Grain", warp.grain, range, "ms") {
                set(actions, with_more(json!({ "grain": change.value }), change));
            }
            if info.stretch == StretchMode::Texture {
                let range = (*SCATTER_RANGE.start(), *SCATTER_RANGE.end());
                if let Some(change) = number(ui, &mut y, "Scatter", warp.scatter, range, "%") {
                    set(actions, with_more(json!({ "scatter": change.value }), change));
                }
            }
        }
        _ => {
            let text = if info.stretch == StretchMode::Repitch {
                "Plays faster or slower: no settings"
            } else {
                "No settings for this mode"
            };
            widgets::text_in(
                painter,
                row(y, FIELD),
                Align2::LEFT_CENTER,
                text,
                theme::ui_font(theme::TEXT_TINY),
                super::hint_ink(),
            );
            y += FIELD + GAP;
        }
    }
    y
}

/// The key the tempo sources of `clip` are kept under while its Find menu is open.
pub fn tempo_candidates_key(clip: ClipId) -> Id {
    Id::unique(("clip-tempo-candidates", clip.0))
}

/// The key under which the clip panel asks for the tempo sources of a clip (its Find menu open).
pub fn find_tempo_key() -> Id {
    Id::unique("clip-panel-find-tempo")
}

/// The Gain and Pitch part: the fader and the knob side by side; centered in the part when
/// `stacked`.
#[allow(clippy::too_many_arguments)]
fn gain_and_pitch(
    ui: &mut Ui,
    painter: &egui::Painter,
    part: Rect,
    info: &ClipInfo,
    at: ClipRef,
    panel: &AudioPanel,
    stacked: bool,
    actions: &mut Vec<Action>,
) {
    // As tall as the other parts, however tall the detail area is: the fader does not stretch to
    // the area's bottom.
    let part = Rect::from_min_size(part.min, Vec2::new(part.width(), part.height().min(STACKED_GAIN)));
    let width = 52.0 + 12.0 + 64.0;
    let left = if stacked { part.center().x - width / 2.0 } else { part.left() };
    let gain = Rect::from_min_max(Pos2::new(left, part.top()), Pos2::new(left + 52.0, part.bottom()));
    let pitch = Rect::from_min_max(
        Pos2::new(gain.right() + 12.0, part.top()),
        Pos2::new(gain.right() + 12.0 + 64.0, part.bottom()),
    );
    gain_part(ui, painter, gain, info, at, panel, actions);
    pitch_part(ui, painter, pitch, info, at, panel.clip, actions);
}

fn gain_part(
    ui: &mut Ui,
    painter: &egui::Painter,
    part: Rect,
    info: &ClipInfo,
    at: ClipRef,
    panel: &AudioPanel,
    actions: &mut Vec<Action>,
) {
    let clip = panel.clip;
    name_over(painter, Rect::from_min_size(part.min, Vec2::new(part.width(), NAME)), "Gain", Align2::CENTER_BOTTOM);
    let db = info.gain_db.filter(|d| d.is_finite()).unwrap_or(GAIN_RANGE.0).max(GAIN_RANGE.0);
    // The fader between the name and the readout, its scale at its left: 24, 0 half-way, -inf.
    let field = Rect::from_min_max(Pos2::new(part.left(), part.bottom() - FIELD), part.max);
    let area =
        Rect::from_min_max(Pos2::new(part.left(), part.top() + NAME + 8.0), Pos2::new(part.right(), field.top() - 9.0));
    let track =
        Rect::from_min_max(Pos2::new(area.left() + 25.0, area.top()), Pos2::new(area.left() + 43.0, area.bottom()));
    let id = Id::unique(("clip-panel-fader", panel.clip.0));
    let response = ui
        .interact(track.expand2(Vec2::new(0.0, 4.0)), id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
    let preview_id = id.with("preview");
    let preview = ui.data(|d| d.get_temp::<f64>(preview_id));
    let shown_db = preview.map_or(db, tenth);
    let label = format!("Gain fader: {}", gain_text(shown_db));
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Slider, true, &label);
        info.value = Some(shown_db);
        info
    });
    // Clicked, it takes the keys: a number typed and Enter set it, the arrows step it by 1 dB
    // (Shift: 0.1), as every value control does (#707). Dragged, the gain follows as it moves, in
    // one undo step; a double-click puts it at 0 dB. What is typed shows on the readout under it.
    let (steps, fine_keys, typed) = widgets::value_keys_at(ui, &response, field);
    let mut set: Option<Change> = None;
    if let Some(number) = typed.as_deref().and_then(plain_number) {
        set = Some(Change { value: number.clamp(GAIN_RANGE.0, GAIN_RANGE.1), more: false });
    } else if steps != 0 {
        let step = f64::from(steps) * if fine_keys { 0.1 } else { 1.0 };
        set = Some(Change { value: tenth(db + step).clamp(GAIN_RANGE.0, GAIN_RANGE.1), more: false });
    } else if response.double_clicked() {
        ui.data_mut(|d| d.remove::<f64>(preview_id));
        set = Some(Change { value: 0.0, more: false });
    } else if response.dragged_by(egui::PointerButton::Primary) {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
        let delta = -f64::from(widgets::value_drag_delta(ui, &response).y) / f64::from(track.height()) * fine;
        let from = fader_position(preview.unwrap_or(db));
        let next = fader_db(from + delta);
        ui.data_mut(|d| d.insert_temp(preview_id, next));
        // Hidden while it drags, the pointer comes back on the cap where the drag left it.
        let cap_y = track.bottom() - fader_position(next) as f32 * track.height();
        widgets::value_drag_returns_to(ui.ctx(), Pos2::new(track.center().x, cap_y));
        set = send(ui, id, tenth(next), false);
    } else if response.drag_stopped_by(egui::PointerButton::Primary) {
        set = preview.and_then(|v| send(ui, id, tenth(v), true));
        ui.data_mut(|d| d.remove::<f64>(preview_id));
    }
    let y_of = |db: f64| track.bottom() - fader_position(db) as f32 * track.height();
    let scale = theme::ui_font(theme::TEXT_TINY);
    // The marks and the 0 dB line are `fader-scale`'s `color`, the slot `fader-rail`'s background.
    let marks = crate::kit::element::FADER_SCALE.attribute("kind", "clip").look().color();
    for (text, at) in [("24", track.top()), ("0", y_of(0.0)), ("-inf", track.bottom())] {
        let mark = Rect::from_min_max(Pos2::new(area.left(), at - 6.0), Pos2::new(track.left() - 2.0, at + 6.0));
        widgets::text_in(painter, mark, Align2::LEFT_CENTER, text, scale.clone(), marks);
    }
    let slot = Rect::from_center_size(track.center(), Vec2::new(4.0, track.height()));
    let rail = crate::kit::element::FADER_RAIL.attribute("kind", "clip").look().background();
    painter.rect_filled(slot, 2.0, rail);
    painter.hline(egui::Rangef::new(track.left() - 1.0, track.right() + 1.0), y_of(0.0), theme::hairline(marks));
    let cap = Rect::from_center_size(Pos2::new(track.center().x, y_of(shown_db)), Vec2::new(FADER_WIDTH, 8.0));
    let hover = widgets::hover(ui, &response);
    crate::kit::mixer_controls::fader_cap(painter, cap, hover, &response);
    // Under it the readout, typed.
    let gain_field = Field {
        range: GAIN_RANGE,
        per_point: 0.1,
        per_tick: 1.0,
        snap: tenth,
        align: Align2::CENTER_CENTER,
        dim: false,
        semitones: false,
        // Typed over as the control bar's tempo is; a double-click puts it at 0 dB.
        typed_over: true,
        reset: Some(0.0),
    };
    let text = Text { shown: &gain_text, parse: &plain_number, places: None };
    if let Some(change) =
        number_field(ui, painter, field, Id::unique(("clip-panel-field", "Gain", clip.0)), "Gain", db, text, gain_field)
    {
        set = Some(change);
    }
    if let Some(change) = set {
        let db = commands::exact_db_param(change.value, GAIN_RANGE.0);
        actions.push(Action::new("clip.setGain", with_more(on_clip(at, json!({ "db": db })), change)));
    }
}

/// Leaves the value being dragged (`dragged`), or just sent at the drag's end (`sent`), for the
/// Arrangement to draw `clip` at on every frame ([`crate::arrangement::TempoPreview`]); held until
/// the project has it (`now`), or for a second.
fn publish_preview(ui: &Ui, clip: ClipId, dragged: Option<f64>, sent: Option<f64>, now: f64, kind: fn(f64) -> Dragged) {
    use crate::arrangement::TempoPreview;
    let key = crate::arrangement::tempo_preview_key();
    let value = |p: &TempoPreview| match p.value {
        Dragged::Tempo(v) | Dragged::Transpose(v) => v,
    };
    let held = ui
        .data(|d| d.get_temp::<TempoPreview>(key))
        .filter(|p| p.clip == clip && std::mem::discriminant(&p.value) == std::mem::discriminant(&kind(0.0)));
    let preview = match (dragged, sent) {
        (Some(v), _) => Some(TempoPreview { clip, value: kind(v), frames: 60 }),
        (None, Some(v)) if held.is_some() => Some(TempoPreview { clip, value: kind(v), frames: 60 }),
        (None, _) => held
            .filter(|p| p.frames > 0 && (value(p) - now).abs() > 1e-6)
            .map(|p| TempoPreview { frames: p.frames - 1, ..p }),
    };
    ui.data_mut(|d| match preview {
        Some(p) => {
            d.insert_temp(key, p);
        }
        None if held.is_some() => d.remove::<TempoPreview>(key),
        None => {}
    });
}

fn pitch_part(
    ui: &mut Ui,
    painter: &egui::Painter,
    part: Rect,
    info: &ClipInfo,
    at: ClipRef,
    clip: ClipId,
    actions: &mut Vec<Action>,
) {
    name_over(painter, Rect::from_min_size(part.min, Vec2::new(part.width(), NAME)), "Pitch", Align2::CENTER_BOTTOM);
    let (semitones, cents) = split_transpose(info.transpose);
    // The knob: whole semitones, dragged up and down, following as it moves; clicked, it takes a
    // number typed and the arrows; a double-click puts it at 0.
    let center = Pos2::new(part.center().x, part.top() + NAME + 4.0 + KNOB / 2.0);
    let rect = Rect::from_center_size(center, Vec2::splat(KNOB));
    let id = Id::unique(("clip-panel-knob", "pitch", clip.0));
    let response = ui.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
    let preview_id = id.with("preview");
    let mut preview = ui.data(|d| d.get_temp::<f64>(preview_id));
    let shown = preview.map_or(semitones, whole);
    let label = format!("Pitch: {}", semitones_text(shown));
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Slider, true, &label);
        info.value = Some(shown);
        info
    });
    let mut set_semitones: Option<Change> = None;
    let mut set_cents: Option<Change> = None;
    let mut sent: Option<f64> = None;
    // Under it the semitones and the cents side by side, typed, their units under them.
    let top = rect.bottom() + 6.0;
    let half = (part.width() - 4.0) / 2.0;
    let st = Rect::from_min_size(Pos2::new(part.left(), top), Vec2::new(half, FIELD));
    let ct = Rect::from_min_size(Pos2::new(st.right() + 4.0, top), Vec2::new(half, FIELD));
    // Shift with an arrow key steps an octave. A number typed into the knob shows on the
    // semitones field, so the knob stays in sight.
    match widgets::drag_semitones(ui, &response, &mut preview, semitones, 0.25, SEMITONES, 0.0, Some(st)) {
        Drag::Moving(v) => {
            ui.data_mut(|d| d.insert_temp(preview_id, v));
            widgets::value_drag_returns_to(ui.ctx(), center);
            set_semitones = send(ui, id, whole(v), false);
        }
        Drag::Done(v) | Drag::Set(v) => {
            ui.data_mut(|d| d.remove::<f64>(preview_id));
            set_semitones = send(ui, id, whole(v), true);
        }
        Drag::None => {}
    }
    let position = ((shown - SEMITONES.0) / (SEMITONES.1 - SEMITONES.0)) as f32;
    widgets::dial(painter, center, KNOB, position, Some(&response));
    for (rect, unit) in [(st, "st"), (ct, "ct")] {
        let under = Rect::from_min_size(Pos2::new(rect.left(), rect.bottom() + 1.0), Vec2::new(rect.width(), 11.0));
        widgets::text_in(painter, under, Align2::CENTER_TOP, unit, theme::ui_font(theme::TEXT_TINY), super::hint_ink());
    }
    // Typed over as the control bar's tempo is; a double-click puts the field's own part at 0.
    let centered = |range, per_point, semitones, reset| Field {
        range,
        per_point,
        per_tick: 1.0,
        snap: whole,
        align: Align2::CENTER_CENTER,
        dim: false,
        semitones,
        typed_over: true,
        reset: Some(reset),
    };
    let text = Text { shown: &signed, parse: &plain_number, places: None };
    let id = Id::unique(("clip-panel-field", "Semitones", clip.0));
    if let Some(change) =
        number_field(ui, painter, st, id, "Semitones", semitones, text, centered(SEMITONES, 0.25, true, 0.0))
    {
        set_semitones = Some(change);
    }
    // The Cents field moves the whole transpose a cent at a time: dragged or stepped past +50 it
    // goes on into the next semitone, and below −50 into the one under, the Semitones field
    // following, so a drag runs smoothly both ways. It shows the cents part; a number typed is
    // the cents of the semitone shown.
    let total = (info.transpose * 100.0).round();
    let cents_text = |total: f64| signed(split_transpose(total / 100.0).1);
    let typed_cents = |text: &str| plain_number(text).map(|c| semitones * 100.0 + c.clamp(CENTS.0, CENTS.1));
    let text = Text { shown: &cents_text, parse: &typed_cents, places: None };
    let id = Id::unique(("clip-panel-field", "Cents", clip.0));
    let all_cents = (SEMITONES.0 * 100.0, SEMITONES.1 * 100.0);
    if let Some(change) =
        number_field(ui, painter, ct, id, "Cents", total, text, centered(all_cents, 0.5, false, semitones * 100.0))
    {
        set_cents = Some(change);
    }
    if let Some(change) = set_semitones.or(set_cents) {
        let transpose = match (set_semitones, set_cents) {
            (Some(st), _) => st.value + cents / 100.0,
            (None, Some(total)) => total.value / 100.0,
            (None, None) => info.transpose,
        };
        let transpose = ((transpose * 100.0).round() / 100.0).clamp(SEMITONES.0, SEMITONES.1);
        sent = Some(transpose);
        if change.more || (transpose - info.transpose).abs() > 1e-9 {
            let params = on_clip(at, json!({ "transpose": transpose }));
            actions.push(Action::new("clip.setAudio", with_more(params, change)));
        }
    }
    // An unwarped clip's pitch changes its length: the Arrangement draws it at the pitch as
    // dragged on every frame, as for the tempo.
    if !info.warped {
        let dragged = ui.data(|d| d.get_temp::<f64>(preview_id)).map(|v| whole(v) + cents / 100.0);
        publish_preview(ui, clip, dragged, sent, info.transpose, Dragged::Transpose);
    }
}

/// A whole number with its sign: `+3`, `0`, `-12`.
fn signed(value: f64) -> String {
    let value = value.round();
    if value > 0.0 { format!("+{value}") } else { format!("{value}") }
}

#[cfg(test)]
mod fold_tests {
    use super::*;

    fn sizes() -> Vec<(f32, f32)> {
        [Part::Clip, Part::Audio, Part::Warp, Part::Gain].iter().map(|p| p.size()).collect()
    }

    #[test]
    fn a_shared_setting_goes_to_every_picked_audio_clip_in_one_gesture() {
        let at = ClipRef::Arrangement(TrackId(1), ClipId(7));
        let mut pushed = vec![
            Action::new("clip.setAudio", json!({ "clip": 7, "warp": true })),
            // Not shared: the start marker is each clip's own.
            Action::new("clip.setStart", json!({ "clip": 7, "offset": 1.0 })),
        ];
        let more = fan_out(&mut pushed, at, &[8, 9], 1.0);
        let clips: Vec<(&str, serde_json::Value)> = more.iter().map(|a| (a.id, a.params["clip"].clone())).collect();
        assert_eq!(clips, [("clip.setAudio", json!(8)), ("clip.setAudio", json!(9))]);
        let gesture = &pushed[0].params["gesture"];
        assert!(gesture.is_string() && more.iter().all(|a| &a.params["gesture"] == gesture), "one undo step");
        assert!(pushed[1].params.get("gesture").is_none());
        // One clip picked: nothing more.
        assert!(fan_out(&mut pushed, at, &[], 1.0).is_empty());
    }

    #[test]
    fn at_its_widest_the_panel_is_one_row_and_narrower_it_folds() {
        let inner = |width: f32| width - 16.0;
        assert_eq!(fold(&sizes(), inner(ROW_WIDTH)), [1, 2, 3, 4], "every part side by side");
        // A part's width narrower: two of them go one over the other, never wider than given.
        let folded = fold(&sizes(), inner(ROW_WIDTH) - 40.0);
        assert_eq!(folded.len(), 3, "{folded:?}");
        // At the narrowest, two columns.
        let narrowest = fold(&sizes(), inner(LEAST_WIDTH));
        assert_eq!(narrowest.len(), 2, "{narrowest:?}");
        assert_eq!(narrowest.last(), Some(&4));
        // Narrower than any part: one column.
        assert_eq!(fold(&sizes(), 50.0), [4]);
        assert!(fold(&[], 100.0).is_empty());
    }
}
