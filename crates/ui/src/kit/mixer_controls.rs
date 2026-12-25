// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared Launcher and Arrangement channel control faces; interaction belongs to each view.
use super::element::{Entered, Look, Native};
use super::{motion, theme, widgets};
use egui::{Align2, Color32, Pos2, Rect, Vec2};

/// The mixer's A–B crossfader in `rect`: a bar filled from its center to the value, with A at
/// its left and B at its right. `el` is the control its caller entered (`#mixer-crossfader`).
pub fn crossfader_field(painter: &egui::Painter, rect: Rect, el: &Entered, value: f64, hover: f32) {
    let value = value.clamp(0.0, 1.0) as f32;
    level_bar(
        painter,
        rect,
        el,
        "crossfader",
        (0.5f32.min(value), 0.5f32.max(value)),
        hover,
        "",
        Align2::CENTER_CENTER,
    );
    let font = theme::ui_font(theme::TEXT_SMALL);
    let ink = el.color();
    widgets::text_in(painter, rect.shrink2(Vec2::new(3.0, 0.0)), Align2::LEFT_CENTER, "A", font.clone(), ink);
    widgets::text_in(painter, rect.shrink2(Vec2::new(3.0, 0.0)), Align2::RIGHT_CENTER, "B", font.clone(), ink);
}

/// A pan as a field in `rect`, drawn as `el`, the pan control its caller entered (`pan`,
/// `#mixer-pan`): filled from its middle to where it is turned, in the color `track` of its track
/// unless the theme colors the pan's `value-fill`.
pub fn pan_field(painter: &egui::Painter, rect: Rect, el: &Entered, pan: f64, hover: f32, track: Color32) {
    let to = (0.5 + 0.5 * pan.clamp(-1.0, 1.0)) as f32;
    let span = (0.5f32.min(to), 0.5f32.max(to));
    if crate::kit::skin::has_own("pan.track") || authored_shape(el) {
        level_bar(painter, rect, el, "pan", span, hover, &widgets::format_pan(pan), Align2::CENTER_CENTER);
        return;
    }
    // The native look: a flat field with center ticks, filled from them to the value.
    // `pan` and `#mixer-pan` color it as well: the theme's background, border and text.
    let fill = el.hover_fade(hover, Look::background);
    el.paint_with(painter, rect, Native { radius: 0.0, fill });
    let center = rect.center().x.round() - 0.5;
    let to = rect.center().x + rect.width() / 2.0 * pan.clamp(-1.0, 1.0) as f32;
    if (to - rect.center().x).abs() >= 0.5 {
        // Soft enough for the value to read on it, with a line in the full color where it ends.
        let own = super::element::VALUE_FILL.look().themed(super::element::Paint::Background);
        let (body, end) = own.map_or((motion::mix(fill, track, 0.45), track), |own| (own, own));
        let span = egui::Rangef::new(center.min(to), center.max(to));
        painter.rect_filled(Rect::from_x_y_ranges(span, rect.y_range()), 0.0, body);
        let end_at = to.clamp(rect.left() + 1.0, rect.right() - 1.0);
        painter.vline(end_at, rect.y_range(), egui::Stroke::new(2.0, end));
    }
    // The center's ticks are `pan-center`, the fill the pan's `value-fill`.
    let tick = theme::hairline(super::element::PAN_CENTER.look().color());
    painter.vline(center, egui::Rangef::new(rect.top(), rect.top() + 2.0), tick);
    painter.vline(center, egui::Rangef::new(rect.bottom() - 2.0, rect.bottom()), tick);
    widgets::text_in(
        painter,
        rect,
        Align2::CENTER_CENTER,
        &widgets::format_pan(pan),
        theme::mono_font(theme::TEXT_SMALL),
        el.color(),
    );
}

/// Whether the sheet gives `el` a shape of its own. The level fields are drawn inside their
/// control's own element (`#arrangement-volume`, `#mixer-pan`), which their callers enter.
fn authored_shape(el: &Entered) -> bool {
    el.style().is_some_and(|style| {
        style.authored.background || style.authored.radius || style.authored.border_width || style.height.is_some()
    })
}

/// A level as a bar in `rect`: a track, and over it a fill from `span.0` to `span.1` (fractions of
/// the width), with `text` on top. `kind` names its artwork (`volume.track`, `volume.fill`). The
/// shape comes from the sheet: `el`, the control its caller entered, is the track and
/// `value-fill` the fill
/// (background, border, radius, `height` for the thickness); the native look is a capsule as tall
/// as the field. Artwork of the theme's own replaces either.
#[allow(clippy::too_many_arguments)]
pub fn level_bar(
    painter: &egui::Painter,
    rect: Rect,
    el: &Entered,
    kind: &str,
    span: (f32, f32),
    hover: f32,
    text: &str,
    align: Align2,
) {
    use crate::kit::skin::{self, State};
    // A field squeezed below a point (a track being resized, a panel opening) draws nothing:
    // clamping to a range whose top is under its bottom would panic.
    if !rect.is_finite() || rect.height() < 1.0 || rect.width() < 1.0 {
        return;
    }
    let text = &widgets::formatted_value(el, text);
    let state = if hover > 0.5 { State::Hover } else { State::Normal };
    let height = el.thickness_or(rect.height()).clamp(1.0, rect.height());
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), height));
    // The track as a bar: `pan[kind="bar"]`, `value[kind="bar"]`.
    let back = bar_fade(el, hover);
    // The track's artwork takes the control's `background-color` where the sheet gives one.
    let radius = if skin::has_own(&format!("{kind}.track"))
        && skin::paint(painter, track, &format!("{kind}.track"), state, el.background_or(back), 0.0)
    {
        0.0
    } else {
        el.paint_with(painter, track, Native { radius: height * 0.5, fill: back }).radius
    };
    let x = |at: f32| track.left() + track.width() * at.clamp(0.0, 1.0);
    let filled = Rect::from_min_max(Pos2::new(x(span.0), track.top()), Pos2::new(x(span.1), track.bottom()));
    let fill = {
        let fill_el = super::element::VALUE_FILL.enter();
        let fill = fill_el.background();
        if filled.width() > 0.0 {
            let fill_height = fill_el.thickness_or(height).clamp(1.0, rect.height());
            let bar = Rect::from_center_size(track.center(), Vec2::new(track.width(), fill_height));
            // Clipped rather than shrunk, so the fill keeps the track's rounded ends.
            let clipped = painter
                .with_clip_rect(painter.clip_rect().intersect(Rect::from_x_y_ranges(filled.x_range(), rect.y_range())));
            if !(skin::has_own(&format!("{kind}.fill"))
                && skin::paint(&clipped, bar, &format!("{kind}.fill"), state, fill, 0.0))
            {
                fill_el.paint_with(&clipped, bar, Native { radius, fill });
            }
        }
        fill
    };
    // A handle where the fill ends, when the sheet gives `value-handle` a width (or artwork
    // `{kind}.handle`): its background, border and radius, as tall as the field.
    {
        let handle_el = super::element::VALUE_HANDLE.enter();
        let width = handle_el.style().and_then(|style| style.width);
        let role = format!("{kind}.handle");
        if let Some(width) = width.filter(|w| *w >= 1.0).or_else(|| skin::has_own(&role).then_some(8.0)) {
            // The end that moves: a volume's right end, a pan's end away from the center.
            let at = if span.0 > 0.0 && span.0 < 0.5 { x(span.0) } else { x(span.1) };
            let handle = Rect::from_center_size(
                Pos2::new(at.clamp(track.left() + width / 2.0, track.right() - width / 2.0), rect.center().y),
                Vec2::new(width.min(rect.width()), handle_el.thickness_or(rect.height()).min(rect.height())),
            );
            if !(skin::has_own(&role) && skin::paint(painter, handle, &role, state, fill, 0.0)) {
                handle_el.paint_with(painter, handle, Native { radius: 2.0, fill: handle_el.background() });
            }
        }
    }
    // The value's size from the sheet (`font-size`).
    let font = theme::mono_font(el.font_size_or(theme::TEXT_SMALL));
    // A narrow field (a header at its least width) gives up its inset before its value is cut.
    // `value-position: none` keeps the bar without its value.
    if widgets::ValuePosition::of(el, widgets::ValuePosition::Right) == widgets::ValuePosition::None {
        return;
    }
    let inset = ((rect.width() - 32.0) / 2.0).clamp(2.0, 8.0);
    let inner = rect.shrink2(Vec2::new(inset, 0.0));
    // A bar thinner than its value (`height: 4px`) keeps the value off it: above the bar when
    // there is room, otherwise not drawn, never across the bar.
    if track.height() < font.size {
        let above = Rect::from_min_max(inner.min, Pos2::new(inner.right(), track.top()));
        if above.height() >= font.size {
            widgets::text_in(painter, above, align, text, font, el.color());
        }
        return;
    }
    // The sheet may move the value (`text-align`) and give the lit part's text its own color
    // (`value-fill { color }`).
    let align = match el.style().and_then(|style| style.text_align) {
        Some(-1) => Align2::LEFT_CENTER,
        Some(0) => Align2::CENTER_CENTER,
        Some(_) => Align2::RIGHT_CENTER,
        None => align,
    };
    let lit_ink = {
        let fill = super::element::VALUE_FILL.enter();
        fill.style().filter(|style| style.authored.color).map(|style| style.color)
    };
    // The value can cross the fill's edge; each part keeps the ink that reads on what is under it.
    let unfilled = Rect::from_min_max(Pos2::new(filled.right(), rect.top()), rect.max);
    let before = Rect::from_min_max(rect.min, Pos2::new(filled.left(), rect.bottom()));
    for part in [before, unfilled] {
        widgets::text_in(
            &painter.with_clip_rect(painter.clip_rect().intersect(part)),
            inner,
            align,
            text,
            font.clone(),
            el.color(),
        );
    }
    let on_fill = lit_ink.unwrap_or_else(|| {
        if fill.a() > 0 && height >= rect.height() * 0.6 { theme::text_on(fill) } else { el.color() }
    });
    widgets::text_in(
        &painter.with_clip_rect(painter.clip_rect().intersect(filled.with_min_y(rect.top()).with_max_y(rect.bottom()))),
        inner,
        align,
        text,
        font,
        on_fill,
    );
}

/// A send as a tile in `rect`, drawn as `el`, the `send` its caller entered: its letter, its level
/// in dB and a rail lit up to `position` in `pointer`, the send's color. The rail is the send's
/// `background-color` tinted with `pointer`.
#[allow(clippy::too_many_arguments)]
pub fn send_field(
    painter: &egui::Painter,
    rect: Rect,
    el: &Entered,
    letter: &str,
    db: f64,
    pre_fader: bool,
    pointer: Color32,
    position: f32,
) {
    // A labelled send tile with a small level rail, rather than a miniature rotary dial.
    let rail = Rect::from_min_max(
        Pos2::new(rect.left() + 4.0, rect.bottom() - 3.0),
        Pos2::new(rect.right() - 4.0, rect.bottom() - 1.5),
    );
    let quiet = motion::mix(el.background(), pointer, 0.25);
    painter.rect_filled(rail, 1.0, quiet);
    let level = Rect::from_min_size(rail.min, Vec2::new(rail.width() * position.clamp(0.0, 1.0), rail.height()));
    if level.width() >= 1.0
        && !super::skin::paint(painter, level, "send.fill", super::skin::State::Normal, pointer, 0.0)
    {
        painter.rect_filled(level, 1.0, motion::mix(quiet, pointer, 0.4));
    }
    // The destination stays legible; a dot denotes pre-fader mode.
    if rect.width() < 40.0 {
        // Session's two-column send grid preserves the narrow channel width.
        let title = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.top() + 12.0));
        let value =
            Rect::from_min_max(Pos2::new(rect.left(), title.bottom()), Pos2::new(rect.right(), rect.bottom() - 4.0));
        widgets::text_in(painter, title, Align2::CENTER_CENTER, letter, theme::mono_font(9.0), pointer);
        widgets::text_in(
            painter,
            value,
            Align2::CENTER_CENTER,
            &widgets::format_db(db),
            theme::mono_font(7.0),
            pointer,
        );
    } else {
        let text = rect.translate(Vec2::new(0.0, -1.0));
        widgets::text_in(
            painter,
            text,
            Align2::LEFT_CENTER,
            letter,
            theme::mono_font(theme::TEXT_SMALL),
            super::element::hint_ink(),
        );
        widgets::text_in(
            painter,
            text,
            Align2::RIGHT_CENTER,
            &widgets::format_db(db),
            theme::mono_font(theme::TEXT_SMALL),
            pointer,
        );
    }
    if pre_fader {
        painter.circle_filled(Pos2::new(rect.center().x, rect.bottom() + 1.5), 1.5, pointer);
    }
}

/// The color of a fader cap's artwork (its `currentColor`): the computed color of `el`, the
/// `fader-cap` entered in its pointer state, which the base sheet gives (the control color lit a
/// little by the values' text) unless a theme does.
pub fn cap_ink(el: &super::element::Entered) -> Color32 {
    el.color()
}

/// The control color darkened into a recess: a fader rail's color where a theme gives none.
pub fn recess() -> Color32 {
    super::element::FADER_RAIL.look().color()
}

/// The color of a fader rail's artwork (its `currentColor`): the computed color of `el`, the
/// `fader-rail`, which the base sheet gives unless a theme does.
pub fn rail_ink(el: &super::element::Entered) -> Color32 {
    el.color()
}

/// The `background-color` of `el`'s level bar, a track: `el`'s kind with `kind="bar"`, `hover`
/// (0 to 1) of the way from its resting color to the one under the pointer.
fn bar_fade(el: &Entered, hover: f32) -> Color32 {
    let (rest, hot) = el.name().attribute("kind", "bar").hover_ends(hover);
    motion::mix(rest.background(), hot.background(), hover)
}

/// A tactile vertical fader cap, drawn as `response`'s widget. Its center marker, rather than its
/// edges, indicates the gain.
pub fn fader_cap(painter: &egui::Painter, cap: Rect, hover: f32, response: &egui::Response) {
    let state = super::skin::State::response(response, false);
    let el = super::element::FADER_CAP.response(response).enter();
    el.paint_background(painter, cap, 2.0);
    if super::skin::paint(painter, cap, "fader.cap", state, cap_ink(&el), 0.0) {
        return;
    }
    // Without artwork: the cap's own `color` where a rule gives it one (not the palette tier's),
    // shaded lighter and darker; else the control color lit a little by the values' text.
    let own = el.style().filter(|style| style.declared(suhina_style::property::Property::Color)).map(|s| s.color);
    let base = own.unwrap_or_else(|| el.hover_fade(hover, Look::background));
    let face = own.unwrap_or_else(|| el.hover_fade(hover, Look::color));
    let light = motion::mix(face, theme::text_on(face), 0.32);
    let dark = motion::mix(base, Color32::BLACK, 0.55);
    painter.rect_filled(cap.translate(Vec2::new(1.0, 2.0)), 3.0, Color32::from_black_alpha(100));
    painter.rect_filled(cap, 2.0, face);
    let inner = cap.shrink(1.0);
    let shoulder = 5.0;
    painter.add(egui::Shape::convex_polygon(
        vec![
            inner.left_top(),
            inner.right_top(),
            Pos2::new(inner.right() - 2.0, inner.top() + shoulder),
            Pos2::new(inner.left() + 2.0, inner.top() + shoulder),
        ],
        light,
        egui::Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(inner.left() + 2.0, inner.bottom() - shoulder),
            Pos2::new(inner.right() - 2.0, inner.bottom() - shoulder),
            inner.right_bottom(),
            inner.left_bottom(),
        ],
        dark,
        egui::Stroke::NONE,
    ));
    painter.rect_stroke(cap, 2.0, theme::hairline(dark), egui::StrokeKind::Inside);
    let marker = Rect::from_center_size(cap.center(), Vec2::new(cap.width() - 4.0, 5.0));
    painter.rect_filled(marker, 1.0, dark);
    painter.hline(
        marker.shrink(1.0).x_range(),
        cap.center().y.round() + 0.5,
        egui::Stroke::new(2.0, theme::text_on(dark)),
    );
}

/// What a [`send_row`] shows.
pub struct SendRow<'a> {
    pub name: &'a str,
    pub db: f64,
    /// 0 to 1.
    pub position: f32,
    pub pre_fader: bool,
    /// The color of the track at the send's other end.
    pub color: Color32,
}

/// A send as a line of its own in `rect`, under others: a box as a strip's device rows are, filled
/// from its left up to the level as a pan's field is, in the other track's color, with a line in the
/// full color where it ends; the name at its left, the level at its right. The one look of a
/// send in a tall mixer strip and in the list under a track. `el` is the `send`, whose background
/// (its `:hover` too) a theme sets.
pub fn send_row(painter: &egui::Painter, rect: Rect, el: &super::element::Entered, row: &SendRow<'_>) {
    let fill = el.background();
    let ink = theme::text_on(fill);
    // As round as the sheet has a send; its level and its edge follow the same corners.
    let native = super::element::Native { radius: (rect.height() * 0.25).min(5.0), fill };
    let radius = el.paint_with(painter, rect, native).radius;
    if row.position > 0.0 {
        let to = rect.left() + rect.width() * row.position.min(1.0);
        let level = painter.with_clip_rect(painter.clip_rect().intersect(rect.with_max_x(to)));
        level.rect_filled(rect, radius, motion::mix(fill, row.color, 0.45));
        let end = to.clamp(rect.left() + 1.0, rect.right() - 1.0);
        // Fainter where it runs under the level's number.
        let line = if end > rect.right() - 42.0 { motion::mix(fill, row.color, 0.62) } else { row.color };
        painter.vline(end, rect.shrink(1.0).y_range(), egui::Stroke::new(2.0, line));
    }
    painter.rect_stroke(rect, radius, theme::hairline(motion::mix(fill, ink, 0.14)), egui::StrokeKind::Inside);
    let inside = rect.shrink2(Vec2::new(6.0, 0.0));
    let (mut label, value) = inside.split_left_right_at_x(inside.right() - 34.0);
    if row.pre_fader {
        painter.circle_filled(Pos2::new(label.left() + 1.5, label.center().y), 1.5, ink);
        label.min.x += 6.0;
    }
    widgets::text_in(painter, label, Align2::LEFT_CENTER, row.name, theme::ui_font(11.0), ink);
    let font = theme::mono_font(theme::TEXT_SMALL);
    widgets::text_in(painter, value, Align2::RIGHT_CENTER, &widgets::format_db(row.db), font, ink);
}

/// The color a frozen track's clips (`kind` "clip") are veiled with.
pub fn frozen_veil(kind: &'static str) -> Color32 {
    super::element::FROZEN.attribute("kind", kind).look().background()
}

/// The mark of a frozen track in `rect` of its header, in `ink` unless the sheet gives it a color:
/// a snowflake, a ring that fills while its file renders, or an exclamation mark when it could not
/// be rendered. Its hover text says which.
pub fn frozen_mark(
    ui: &egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: egui::Id,
    name: &str,
    state: &suhina_session::FreezeState,
    ink: Color32,
) {
    use suhina_session::FreezeState;
    let says = match state {
        FreezeState::Ready => "Frozen: its clips and devices are locked".to_owned(),
        FreezeState::Waiting => "Waiting to freeze: it plays live until then".to_owned(),
        FreezeState::Rendering(done) => format!("Freezing, {:.0} %", done.clamp(0.0, 1.0) * 100.0),
        FreezeState::Failed(why) => format!("Could not be frozen, it plays live: {why}"),
    };
    let response = ui.interact(rect.intersect(painter.clip_rect()), id, egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, format!("{name}: {says}")));
    response.on_hover_text(says);
    let ink = super::element::FROZEN.attribute("kind", "mark").look().own_color_or(ink);
    let (center, radius) = (rect.center(), 6.0);
    let stroke = egui::Stroke::new(1.2, ink);
    let at = |turn: f32, radius: f32| center + Vec2::angled(turn * std::f32::consts::TAU) * radius;
    match state {
        FreezeState::Ready => {
            for arm in 0..6 {
                let turn = arm as f32 / 6.0 + 0.25;
                painter.line_segment([center, at(turn, 8.0)], stroke);
                // Two branches near each arm's end: without them it reads as an asterisk.
                for side in [-0.09, 0.09] {
                    painter.line_segment([at(turn, 4.2), at(turn + side, 7.4)], stroke);
                }
            }
        }
        FreezeState::Waiting | FreezeState::Rendering(_) => {
            let done = if let FreezeState::Rendering(done) = state { done.clamp(0.0, 1.0) } else { 0.0 };
            painter.circle_stroke(center, radius, egui::Stroke::new(1.2, ink.gamma_multiply(0.35)));
            let steps = (done * 24.0).ceil() as u32;
            if steps > 0 {
                let arc: Vec<Pos2> = (0..=steps).map(|i| at(done * i as f32 / steps as f32 - 0.25, radius)).collect();
                painter.line(arc, egui::Stroke::new(2.0, ink));
            }
        }
        FreezeState::Failed(_) => {
            let (top, end) = (center - Vec2::new(0.0, 5.0), center + Vec2::new(0.0, 1.5));
            painter.line_segment([top, end], egui::Stroke::new(2.0, ink));
            painter.circle_filled(center + Vec2::new(0.0, 4.5), 1.2, ink);
        }
    }
}

/// Read-only track type, based on supported content rather than installed instruments.
#[allow(clippy::too_many_arguments)]
pub fn track_type(
    ui: &egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: egui::Id,
    name: &str,
    content: (bool, bool),
    color: Color32,
) {
    let (notes, audio) = content;
    let label = match content {
        (true, true) => "MIDI and audio track",
        (true, false) => "MIDI track",
        (false, true) => "Audio track",
        (false, false) => return,
    };
    let response = ui.interact(rect.intersect(painter.clip_rect()), id, egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, format!("{name}: {label}")));
    let state = super::skin::State::response(&response, false);
    response.on_hover_text(label);
    let center = rect.center();
    let stroke = egui::Stroke::new(1.2, color);
    if notes {
        let x = center.x - if audio { 4.0 } else { 0.0 };
        let icon = Rect::from_center_size(Pos2::new(x, center.y), Vec2::splat(if audio { 10.0 } else { 14.0 }));
        if !super::skin::paint(painter, icon, "track.midi", state, color, 0.0) {
            // A compact note remains readable if a custom renderer has no SVG texture.
            painter.line_segment([Pos2::new(x + 2.0, center.y - 5.0), Pos2::new(x + 2.0, center.y + 3.0)], stroke);
            painter.circle_filled(Pos2::new(x, center.y + 3.0), 2.0, color);
        }
    }
    if audio {
        let x = center.x + if notes { 5.0 } else { 0.0 };
        let scale = if notes { 0.6 } else { 1.0 };
        let icon = Rect::from_center_size(Pos2::new(x, center.y), Vec2::splat(if notes { 10.0 } else { 14.0 }));
        if super::skin::paint(painter, icon, "track.audio", state, color, 0.0) {
            return;
        }
        for (dx, height) in [(-4.0, 2.0), (-2.0, 4.0), (0.0, 5.0), (2.0, 3.0), (4.0, 1.5)] {
            painter.line_segment(
                [Pos2::new(x + dx * scale, center.y - height), Pos2::new(x + dx * scale, center.y + height)],
                stroke,
            );
        }
    }
}
