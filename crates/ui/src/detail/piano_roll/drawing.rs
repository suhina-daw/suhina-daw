// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Drawing the piano roll: the key column, the notes, the playhead, and what it says to screen readers.

use super::*;

/// The key the drag at height `y` is on: the row there, or the nearest one in view above or below.
fn key_at_height(layout: &Layout, y: f32) -> Option<u8> {
    layout.key_at(y.clamp(layout.grid.top() + 0.5, layout.grid.bottom() - 0.5))
}

/// The key column: a press selects the notes of that key and plays it, and a drag up or down makes
/// that a range of keys, the key under the pointer playing. Shift adds the range to the selection;
/// Ctrl selects without playing anything.
pub(super) fn key_column(
    ui: &mut Ui,
    keys: &Rect,
    layout: &Layout,
    clip: &PianoClip,
    state: &mut PianoRollState,
    inputs: Inputs,
    actions: &mut Vec<Action>,
) {
    if keys.height() <= 1.0 {
        return;
    }
    // Short of the grid's left edge: a curve point on that edge is the point's, not the keys'
    // (the keys are made after the MPE handles, and egui gives a tie to the later widget).
    let pressed_rect = keys.with_max_x(keys.right() - 0.5);
    let response = ui.interact(pressed_rect, Id::unique("piano-roll-keys"), Sense::click_and_drag());
    // The key under the pointer along the keys and the grid: the strip names it and the keys light
    // it. Over the strip itself the pointer is zooming, not reading a row.
    let rows = keys.union(layout.grid);
    let hovered = ui.ctx().pointer_hover_pos().filter(|p| rows.contains(*p)).and_then(|p| layout.key_at(p.y));
    let down = ui.input(|i| i.pointer.primary_down());
    let pressed = response.interact_pointer_pos().and_then(|p| key_at_height(layout, p.y));
    if let Some(key) = pressed
        && down
    {
        state.focused = true;
        let (anchor, silent) = match state.gesture {
            Some(Gesture::KeySelect { anchor, silent }) => (anchor, silent),
            _ => {
                let silent = inputs.command;
                state.gesture = Some(Gesture::KeySelect { anchor: key, silent });
                state.begin_key_selection(key, inputs.shift);
                (key, silent)
            }
        };
        state.select_key_range(clip, &layout.rows, anchor, key);
        if !silent {
            play_key(state, clip, actions, key);
        }
    }
    // Let go: the note goes off and the notes stay selected. A gesture that belongs to another part
    // of the piano roll (the grid's) is left alone.
    if matches!(state.gesture, Some(Gesture::KeySelect { .. })) && !down {
        state.gesture = None;
        if let Some(action) = state.key_release(clip) {
            actions.push(action);
        }
        state.end_key_selection();
    }
    state.hover_key = hovered;
}

/// Plays `key`: the key that was sounding goes off and `key` goes on, so a drag up and down the
/// column sounds one key at a time.
pub(super) fn play_key(state: &mut PianoRollState, clip: &PianoClip, actions: &mut Vec<Action>, key: u8) {
    if state.playing_key() == Some(key) {
        return;
    }
    if let Some(action) = state.key_release(clip) {
        actions.push(action);
    }
    if let Some(action) = state.key_press(clip, key) {
        actions.push(action);
    }
}

/// The play start marker at content beat `beat`: a thin line through the ruler and the notes, as
/// the Arrangement's start marker is (#951).
pub(super) fn draw_start_marker(ui: &Ui, layout: &Layout, beat: f64) {
    let x = layout.x_of(beat).round() + 0.5;
    if !(layout.grid.left()..=layout.grid.right()).contains(&x) {
        return;
    }
    let area = layout.ruler.union(layout.grid);
    let painter = ui.painter_at(area);
    // `start-marker[kind="piano"]`, as in the Arrangement.
    let ink = crate::kit::element::START_MARKER.attribute("kind", "piano").look().color();
    painter.vline(x, area.y_range(), Stroke::new(1.0, ink.gamma_multiply(0.6)));
    // A small flag on the ruler, so it reads as the start, not the playhead.
    let top = layout.ruler.top();
    painter.add(egui::Shape::convex_polygon(
        vec![Pos2::new(x - 4.0, top), Pos2::new(x + 4.0, top), Pos2::new(x, top + 6.0)],
        ink,
        Stroke::NONE,
    ));
    let response = ui.interact(
        Rect::from_center_size(Pos2::new(x, layout.ruler.center().y), Vec2::new(3.0, layout.ruler.height())),
        Id::unique("piano-roll-start-marker"),
        Sense::hover(),
    );
    let label = format!("Play start at beat {}", round_beat(beat));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, &label));
}

pub(super) fn draw_playhead(ui: &Ui, layout: &Layout, beat: f64) {
    let x = layout.x_of(beat).round() + 0.5;
    let area = layout.ruler.union(layout.grid).union(layout.lane);
    if !(layout.grid.left()..=layout.grid.right()).contains(&x) {
        return;
    }
    let painter = ui.painter_at(area);
    let ink = crate::kit::element::PLAYHEAD.attribute("kind", "piano").look().color();
    painter.vline(x, area.y_range(), Stroke::new(1.0, ink));
    let response = ui.interact(
        Rect::from_center_size(Pos2::new(x, area.center().y), Vec2::new(3.0, area.height())),
        Id::unique("piano-roll-playhead"),
        Sense::hover(),
    );
    let label = format!("Playhead at beat {}", round_beat(beat));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, &label));
}

/// The note a draw drag from `from` to `now` makes: it starts where the press was, and its end
/// follows the pointer on the grid (`free`: as it is), at least one step long. A drag back to or
/// before the start keeps it one step long, never the last note's length, which a click draws.
pub(super) fn drawn_note(
    state: &PianoRollState,
    layout: &Layout,
    clip: &PianoClip,
    grid: TimelineGrid,
    from: Pos2,
    now: Pos2,
    free: bool,
) -> Option<Note> {
    let mut note = state.new_note(layout, clip, grid, from, free)?;
    let end = grid.place(layout.beat_at(now.x), free, false);
    let least = if grid.snaps && !free { grid.step } else { MIN_LENGTH };
    note.duration = (end - note.time).max(least);
    Some(note)
}

/// What is left of `note` once the notes `covers` (each a key, a start and an end) make room as
/// `note.makeRoom` does: nothing when they cover it from its start to its end, the part before the
/// first one that starts inside it, or the part after those that cover its start (nothing with
/// `whole`, Covered notes' Delete them).
pub(super) fn left_after(note: &Note, covers: &[(u8, f64, f64)], whole: bool) -> Option<Note> {
    let end = note.time + note.duration;
    let mut row: Vec<(f64, f64)> = covers.iter().filter(|c| c.0 == note.key).map(|c| (c.1, c.2)).collect();
    if row.is_empty() {
        return Some(note.clone());
    }
    row.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut start = note.time;
    for (from, to) in row {
        if to <= start + EPSILON {
            continue;
        }
        if from >= end - EPSILON {
            break;
        }
        if start < from - EPSILON {
            return Some(Note { time: start, duration: from - start, ..note.clone() });
        }
        start = start.max(to);
    }
    let covered_start = start > note.time + EPSILON;
    (start < end - EPSILON && !(whole && covered_start)).then_some(Note {
        time: start,
        duration: end - start,
        ..note.clone()
    })
}

/// A paint stroke at `now`: the slot of the stroke's note length under the pointer gets a note
/// in the row under it, unless the stroke has one there already.
pub(super) fn paint(state: &mut PianoRollState, layout: &Layout, clip: &PianoClip, now: Pos2) {
    let Some(first) = state.stroke.first().cloned() else { return };
    let Some(key) = layout.key_at(now.y) else { return };
    let length = first.duration.max(MIN_LENGTH);
    let slots = ((layout.beat_at(now.x) - first.time) / length).floor();
    let time = first.time + slots * length;
    // A stroke never paints before the content's start or past the furthest beat.
    if !(time.is_finite() && time >= -EPSILON && time <= f64::from(BEAT_LIMIT)) || state.stroke.len() >= 10_000 {
        return;
    }
    let time = time.max(0.0);
    if state.stroke.iter().any(|n| (n.time - time).abs() < EPSILON) {
        return;
    }
    let taken = clip.notes.iter().any(|n| n.key == key && (n.time - time).abs() < EPSILON);
    if !taken {
        state.stroke.push(Note { time, key, ..first.clone() });
    }
}

/// A dashed 1 px outline: how a muted note is edged, so it reads as present but not playing.
pub(super) fn dashed_outline(painter: &egui::Painter, rect: Rect, color: Color32) {
    if !(rect.width().is_finite() && rect.height().is_finite()) || rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let (dash, gap) = (3.0, 2.0);
    let stroke = Stroke::new(1.0, color);
    let mut x = rect.left();
    while x < rect.right() {
        let end = (x + dash).min(rect.right());
        painter.line_segment([Pos2::new(x, rect.top() + 0.5), Pos2::new(end, rect.top() + 0.5)], stroke);
        painter.line_segment([Pos2::new(x, rect.bottom() - 0.5), Pos2::new(end, rect.bottom() - 0.5)], stroke);
        x = end + gap;
    }
    let mut y = rect.top();
    while y < rect.bottom() {
        let end = (y + dash).min(rect.bottom());
        painter.line_segment([Pos2::new(rect.left() + 0.5, y), Pos2::new(rect.left() + 0.5, end)], stroke);
        painter.line_segment([Pos2::new(rect.right() - 0.5, y), Pos2::new(rect.right() - 0.5, end)], stroke);
        y = end + gap;
    }
}

/// What the theme's sheet says for one part of the piano roll (`docs/spec/theme-skins.md` ›
/// Piano roll): its background, border, text color and radius, each only when the sheet sets it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PartStyle {
    pub(crate) background: Option<Color32>,
    pub(crate) border: Option<Color32>,
    pub(crate) color: Option<Color32>,
    pub(crate) radius: Option<f32>,
}

pub(crate) fn part_style(class: &str, states: &[crate::kit::element::Attr]) -> PartStyle {
    let part = crate::kit::element::named(class).map(|name| {
        let builder = name.native(crate::kit::element::Native::default());
        states.iter().fold(builder, |builder, state| builder.attr(*state, true)).enter()
    });
    part.and_then(|part| part.style()).map_or_else(PartStyle::default, |c| PartStyle {
        background: c.authored.background.then_some(c.background),
        border: c.authored.border.then_some(c.border),
        color: c.authored.color.then_some(c.color),
        radius: c.authored.radius.then_some(c.radius),
    })
}

/// Draws the grid, the notes, the velocity lane, the key column and the ruler's bar numbers;
/// `played` is the part of the content the clip plays (› Ruler): the grid and the notes outside
/// it are shaded.
/// `el` is the piano roll, whose background lies over the grid.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &Ui,
    el: &crate::kit::element::Entered,
    layout: &Layout,
    clip: &PianoClip,
    state: &PianoRollState,
    grid: TimelineGrid,
    preview: Option<Effect>,
    played: (f64, f64),
) {
    let painter =
        ui.painter_at(layout.strip.union(layout.keys).union(layout.ruler).union(layout.grid).union(layout.lane));
    let grid_painter = painter.with_clip_rect(layout.grid);
    let first_key = layout.key_at(layout.grid.bottom() - 0.5).unwrap_or(0);
    let last_key = layout.key_at(layout.grid.top() + 0.5).unwrap_or(127);

    use crate::kit::element::Attr;
    // The theme's parts: `piano-grid` (its border-color for the lines), `piano-row` and
    // `piano-row-black`, `piano-key` and `piano-key-black`, `piano-note` (`[selected]`,
    // `[muted]`; the `piano-roll` has the clip's color as `[color]`), `velocity`.
    let grid_style = part_style("piano-grid", &[]);
    let row_style = part_style("piano-row", &[]);
    let black_row_style = part_style("piano-row-black", &[]);
    let note_style = part_style("piano-note", &[]);
    let selected_style = part_style("piano-note", &[Attr::Selected]);
    let muted_style = part_style("piano-note", &[Attr::Muted]);
    // What a selected note is lit with where the sheet gives it no background: its `accent-color`.
    let selected_accent = crate::kit::element::PIANO_NOTE.attr(Attr::Selected, true).look().accent();
    // The notes' own inks, which a theme's rule for a note's text does not reach: the outline and
    // the plain color of a selected note, the dashes of a muted one, the name on a note.
    let outline = crate::kit::element::PIANO_NOTE.attribute("kind", "outline").look().color();
    let dashes = crate::kit::element::PIANO_NOTE.attribute("kind", "dashes").look().color();
    let name_ink = |strong: bool| {
        crate::kit::element::PIANO_NOTE.attribute("kind", "name").attr(Attr::Checked, strong).look().color()
    };
    let (name_on_light, name_on_dark) = (name_ink(true), name_ink(false));
    let rows = scale_view::RowBase::look();
    // What a note is seen against: the grid under it and its key's row, so its fill and its name
    // can be kept readable where the clip's color comes close to them.
    let grid_background = grid_style.background.unwrap_or_else(|| crate::detail::detail_fill("window"));
    let grid_background = composite_note_color(el.background_or(Color32::TRANSPARENT), grid_background);
    let row_fill = |key| {
        let own = if is_black(key) { black_row_style.background } else { row_style.background };
        let highlighted = clip.scale.filter(|_| state.highlight_scale);
        match (highlighted, own) {
            (None, Some(own)) => own,
            _ => scale_view::row_fill(highlighted, key, is_black(key), clip.color, rows),
        }
    };
    // The velocity stems: a line takes only the color its own rule declares, not the text
    // color of the `piano-roll` around it, so muted and selected stems keep their distinction.
    let velocity_look = crate::kit::element::VELOCITY.look();
    let muted_stem = crate::kit::element::VELOCITY.attr(crate::kit::element::Muted, true).look();
    let selected_stem = crate::kit::element::VELOCITY.attr(crate::kit::element::Selected, true).look();
    // The row under the pointer: `piano-row[kind="hover"]`'s background.
    let hover_row = crate::kit::element::PIANO_ROW.attribute("kind", "hover").look();
    let (weak_line, strong_line) = (
        crate::kit::element::PIANO_GRID.look().border(),
        crate::kit::element::PIANO_GRID.attribute("kind", "strong").look().border(),
    );
    let line_color = |strong: bool| {
        grid_style.border.map_or_else(
            || if strong { strong_line } else { weak_line },
            |c| {
                if strong { c } else { c.gamma_multiply(0.6) }
            },
        )
    };
    // Rows: black keys darker, a stronger line under each C.
    painter.rect_filled(
        layout.grid,
        0.0,
        grid_style.background.unwrap_or_else(|| crate::detail::detail_fill("window")),
    );
    el.paint_background(&painter, layout.grid, 0.0);
    for key in (first_key..=last_key).filter(|k| layout.rows.shows(*k)) {
        let top = layout.y_of(key);
        let row = Rect::from_min_max(
            Pos2::new(layout.grid.left(), top),
            Pos2::new(layout.grid.right(), top + layout.key_height),
        );
        // With a scale highlighted, its keys are lighter; without one, the white keys are
        // (› Scale and key).
        let fill = row_fill(key);
        grid_painter.rect_filled(row, 0.0, fill);
        // The row under the pointer, so it can be followed to the strip that names it.
        if state.hover_key() == Some(key) {
            let tint = hover_row
                .themed(crate::kit::element::Paint::Background)
                .unwrap_or_else(|| hover_row.background().gamma_multiply(0.05));
            grid_painter.rect_filled(row, 0.0, tint);
        }
        grid_painter.hline(row.x_range(), row.bottom() - 0.5, theme::hairline(line_color(key % 12 == 0)));
    }
    draw_ranges(&grid_painter, layout, state);

    // Vertical lines: the grid, bars stronger; the ruler's bar numbers.
    let first_beat = layout.beat_at(layout.grid.left()).max(0.0);
    let last_beat = layout.beat_at(layout.grid.right());
    let bar = clip.bar_beats.max(EPSILON);
    let lane_painter = painter.with_clip_rect(layout.lane);
    let lane_background =
        composite_note_color(velocity_look.background_or(Color32::TRANSPARENT), crate::detail::detail_fill("panel"));
    lane_painter.rect_filled(layout.lane, 0.0, lane_background);
    for (beat, on_bar) in grid.lines(first_beat, last_beat, MAX_LINES) {
        let x = layout.x_of(beat).round() + 0.5;
        let color = line_color(on_bar);
        grid_painter.vline(x, layout.grid.y_range(), theme::hairline(color));
        lane_painter.vline(x, layout.lane.y_range(), theme::hairline(color));
    }
    // The ruler, `ruler`, entered after the grid's lines (it does not hold them) and kept while its
    // lines and numbers are drawn: `ruler-tick` and `ruler-number` inside it, as in the
    // Arrangement, so `ruler > ruler-number` reaches them and they inherit its text color.
    let ruler = crate::kit::element::RULER.enter();
    painter.rect_filled(layout.ruler, 0.0, ruler.background_or(crate::detail::detail_fill("panel")));
    let ruler_painter = painter.with_clip_rect(layout.ruler);
    let (tick, number) = (crate::kit::element::RULER_TICK.look(), crate::kit::element::RULER_NUMBER.look());
    let (tick, number) = (tick.own_color_or(ruler.border()), number.color());
    let bar_points = (clip.bar_beats as f32 * layout.beat_width).max(1.0);
    let label_every = (36.0 / bar_points).ceil().max(1.0) as u64;
    let first_bar = (first_beat / bar).floor() as u64;
    let last_bar = (last_beat / bar).ceil().max(0.0) as u64;
    for n in (first_bar..=last_bar).filter(|n| n % label_every == 0).take(MAX_LINES) {
        let x = layout.x_of(n as f64 * bar).round() + 0.5;
        ruler_painter.vline(x, layout.ruler.y_range(), theme::hairline(tick));
        // The bar numbers sit under the ruler's loop row.
        let top = layout.ruler.top() + ruler_view::LOOP_ROW;
        let label = Rect::from_min_max(Pos2::new(x + 3.0, top), Pos2::new(x + 40.0, layout.ruler.bottom()));
        widgets::text_in(
            &ruler_painter,
            label,
            Align2::LEFT_CENTER,
            &(n + 1).to_string(),
            theme::mono_font(theme::TEXT_TINY),
            number,
        );
    }
    drop(ruler);

    // Outside the part the clip plays (before its start marker or its loop, past its loop's end
    // or its end marker): shaded, and the notes there with it.
    let shade = Color32::from_black_alpha(90);
    let (played_start, played_end) = played;
    let end = layout.x_of(played_end);
    if end < layout.grid.right() {
        let past = Rect::from_min_max(Pos2::new(end.max(layout.grid.left()), layout.grid.top()), layout.grid.max);
        grid_painter.rect_filled(past, 0.0, shade);
    }
    let start = layout.x_of(played_start);
    if start > layout.grid.left() {
        let before =
            Rect::from_min_max(layout.grid.min, Pos2::new(start.min(layout.grid.right()), layout.grid.bottom()));
        grid_painter.rect_filled(before, 0.0, shade);
    }
    let outside =
        |note: &Note| note.time + note.duration <= played_start + EPSILON || note.time >= played_end - EPSILON;
    draw_time_span(&grid_painter, layout, state);
    // Ghost notes of other clips, under the clip's own (› Ghost notes).
    ghost_view::paint(&grid_painter, &clip.ghosts, layout.grid, |g| layout.note_rect(&g.note()));

    // Notes, where a drag in progress puts them.
    let shown = |i: usize, note: &Note| -> Note {
        if let Some(Effect::VelocityLine { set, .. }) = &preview {
            return match set.iter().find(|(index, _)| *index == i) {
                Some((_, midi)) => Note { velocity: (midi.clamp(1.0, 127.0) / 127.0) as f32, ..note.clone() },
                None => note.clone(),
            };
        }
        if !state.selected.contains(&i) {
            return note.clone();
        }
        match preview {
            Some(Effect::Move(beats, keys, rows)) => Note {
                time: note.time + beats,
                key: super::edits::moved_key(&layout.rows, note.key, keys, rows),
                ..note.clone()
            },
            Some(Effect::Resize(by)) => Note { duration: (note.duration + by).max(MIN_LENGTH), ..note.clone() },
            Some(Effect::ResizeStart(by)) => {
                Note { time: note.time + by, duration: (note.duration - by).max(MIN_LENGTH), ..note.clone() }
            }
            Some(Effect::Velocity(by)) => {
                let midi = (f64::from(suhina_session::midi_velocity(note.velocity)) + by).clamp(1.0, 127.0);
                Note { velocity: (midi / 127.0) as f32, ..note.clone() }
            }
            Some(Effect::VelocityRange(range)) => {
                Note { velocity_range: i8::try_from(range.clamp(-127, 127)).unwrap_or(0), ..note.clone() }
            }
            _ => note.clone(),
        }
    };
    let selecting = match preview {
        Some(Effect::Select(rect)) => Some(rect),
        _ => None,
    };
    // The velocity line being drawn, over the lane.
    if let Some(Effect::VelocityLine { from, to, .. }) = &preview {
        let ink = crate::kit::element::VELOCITY.attribute("kind", "line").look().color();
        lane_painter.line_segment([*from, *to], Stroke::new(1.0, ink));
    }
    // A copying drag (Ctrl): the selected notes stay where they are, their copies move.
    if matches!(state.gesture, Some(Gesture::Move { copy: true, .. })) && matches!(preview, Some(Effect::Move(..))) {
        for (_, note) in clip.notes.iter().enumerate().filter(|(i, _)| state.selected.contains(i)) {
            let rect = layout.note_rect(note);
            if rect.intersects(layout.grid) {
                let velocity = f32::from(suhina_session::midi_velocity(note.velocity));
                grid_painter.rect_filled(rect, 0.0, clip.color.gamma_multiply(0.4 + 0.6 * velocity / 127.0));
            }
        }
    }
    // With stacked notes off, the notes of a key under selected notes that are to make room for
    // them (moved, resized or nudged and not let go yet, or being dragged) show what is left of them
    // once they do, as `note.makeRoom` leaves them: gone where covered whole, cut where covered in
    // part. Moved off them before being let go, they show whole again (› Resizing).
    let making_room = state.notes_replace
        && (state.settle_pending
            || state.settling.as_ref().is_some_and(|s| s.notes == *state.acting())
            || matches!(preview, Some(Effect::Move(..) | Effect::Resize(_) | Effect::ResizeStart(_))));
    let covers: Vec<(u8, f64, f64)> = if making_room {
        state
            .selected
            .iter()
            .filter_map(|&i| clip.notes.get(i).map(|n| shown(i, n)))
            .map(|n| (n.key, n.time, n.time + n.duration))
            .collect()
    } else {
        Vec::new()
    };
    // The selected notes are drawn last, over the others: a note moved onto another of its key is
    // seen while it is moved.
    let order = (0..clip.notes.len()).filter(|i| !state.selected.contains(i)).chain(state.selected.iter().copied());
    // The velocity lane's stems, gathered while the notes are drawn and drawn after them: every
    // note in time has one, its row in view or not (› Velocity lane).
    let mut stems: Vec<Stem> = Vec::new();
    let any_selected = !state.selected.is_empty();
    for i in order {
        let Some(note) = clip.notes.get(i) else { continue };
        let note = shown(i, note);
        let note = if covers.is_empty() || state.selected.contains(&i) {
            note
        } else {
            match left_after(&note, &covers, state.covered_whole) {
                Some(left) => left,
                None => continue,
            }
        };
        let rect = layout.note_rect(&note);
        {
            let muted = if state.muting.contains(&i) { state.mute_target } else { note.muted };
            let selected = state.selected.contains(&i) || selecting.is_some_and(|r| r.intersects(rect));
            let ink = if muted {
                muted_stem.color()
            } else if selected {
                selected_stem.color()
            } else {
                // Kept visible against the lane, as a dark clip color on a dark lane is not.
                visible_note_fill(velocity_look.own_color_or(clip.color), lane_background, 1.0)
            };
            // With notes selected, the others step back, so the selection's stems stand out.
            let ink = if any_selected && !selected { ink.gamma_multiply(0.45) } else { ink };
            stems.push(Stem { note: note.clone(), ink, selected });
        }
        // A note whose pitch bends, drawn bent: a band along its curve (› MPE › Bent notes).
        let note = super::expression::with_lfo_drag(state, clip.notes.id(i), note);
        let curve = super::expression::shown_curve(
            state,
            (i, clip.notes.id(i)),
            &note,
            suhina_engine::model::ExpressionKind::Pitch,
        );
        let band = super::expression::band_line(layout, &note, &curve);
        // Zoomed far out, a wave too dense to follow: the band along the curve without its LFO,
        // the swing's range faint under it.
        let (band, swing) = match super::expression::dense_band(layout, &note, &curve, &band) {
            Some((base, columns)) => (base, columns),
            None => (band, Vec::new()),
        };
        let band_rect = Rect::from_points(&band).expand(layout.key_height);
        if !rect.intersects(layout.grid) && !(band.len() > 1 && band_rect.intersects(layout.grid)) {
            continue;
        }
        let velocity = f32::from(suhina_session::midi_velocity(note.velocity));
        // A note an erase stroke has passed over is nearly gone; a muted note is faded with a
        // dashed edge, so it is clearly there and clearly not playing. A note a mute stroke has
        // passed over is drawn as the stroke leaves it, muted or unmuted, before the button is
        // up (› Muting).
        let muted = if state.muting.contains(&i) { state.mute_target } else { note.muted };
        let erasing = state.erasing.contains(&i);
        let selected = state.selected.contains(&i) || selecting.is_some_and(|r| r.intersects(rect));
        let alpha = note_alpha(velocity, NoteLook { erasing, muted, selected, outside: outside(&note) });
        let style = if selected {
            selected_style
        } else if muted {
            muted_style
        } else {
            note_style
        };
        let radius = style.radius.unwrap_or(0.0);
        let own = if selected { selected_note_color(clip.color, selected_accent, outline) } else { clip.color };
        let background = composite_note_color(row_fill(note.key), grid_background);
        let background = if outside(&note) { composite_note_color(shade, background) } else { background };
        let fill = visible_note_fill(style.background.unwrap_or(own), background, alpha);
        let fill = if muted || erasing || outside(&note) {
            style.background.unwrap_or(own).gamma_multiply(alpha)
        } else {
            fill
        };
        if band.len() > 1 {
            let width = super::expression::band_width(layout);
            // The row it starts in stays, faint, behind it: where the bend starts from.
            grid_painter.rect_filled(rect, radius, fill.gamma_multiply(0.22));
            if swing.len() > 1 {
                // the envelope as one strip of quads, top and bottom joined point by point
                let color = fill.gamma_multiply(0.4);
                let mut mesh = egui::Mesh::default();
                for &(x, top, bottom) in &swing {
                    mesh.colored_vertex(Pos2::new(x, top), color);
                    mesh.colored_vertex(Pos2::new(x, bottom), color);
                }
                for i in 0..swing.len() as u32 - 1 {
                    let at = i * 2;
                    mesh.add_triangle(at, at + 1, at + 2);
                    mesh.add_triangle(at + 1, at + 3, at + 2);
                }
                grid_painter.add(egui::Shape::mesh(mesh));
            }
            let edge = if selected { Some(style.border.unwrap_or(outline)) } else { style.border.filter(|_| !muted) };
            if let Some(edge) = edge {
                grid_painter.add(egui::Shape::line(band.clone(), Stroke::new(width + 2.0, edge)));
            }
            grid_painter.add(egui::Shape::line(band.clone(), Stroke::new(width, fill)));
            if muted {
                grid_painter.add(egui::Shape::dashed_line(
                    &band,
                    Stroke::new(1.0, muted_style.border.unwrap_or(dashes)),
                    3.0,
                    3.0,
                ));
            }
            let shown_fill = composite_note_color(fill, background);
            let themed = if alpha >= 0.55 { name_on_light } else { name_on_dark };
            let ink = if theme::text_contrast(themed, shown_fill) >= 4.5 { themed } else { theme::text_on(shown_fill) };
            grid_painter.text(
                Pos2::new(rect.left() + 2.0, band[0].y),
                Align2::LEFT_CENTER,
                key_name(note.key),
                theme::mono_font(theme::TEXT_TINY),
                style.color.unwrap_or(ink),
            );
            continue;
        }
        grid_painter.rect_filled(rect, radius, fill);
        // A muted note's edge is its dashes alone: a solid edge under them in the same color would
        // hide them. A selected one keeps its selection's edge.
        if let Some(border) = style.border.filter(|_| selected || !muted) {
            grid_painter.rect_stroke(rect, radius, Stroke::new(1.0, border), StrokeKind::Inside);
        }
        if muted {
            dashed_outline(&grid_painter, rect, muted_style.border.unwrap_or(dashes));
        }
        if selected && style.border.is_none() {
            grid_painter.rect_stroke(rect, radius, Stroke::new(1.0, outline), StrokeKind::Inside);
        }
        // Every note says which it is; on a block too small for its name, as much as fits.
        // The theme's name ink for a strong or a faint note, kept where it reads on the note as
        // seen over its row; otherwise the readable ink for that color.
        let shown_fill = composite_note_color(fill, background);
        let themed = if alpha >= 0.55 { name_on_light } else { name_on_dark };
        let ink = if theme::text_contrast(themed, shown_fill) >= 4.5 { themed } else { theme::text_on(shown_fill) };
        grid_painter.with_clip_rect(rect.intersect(layout.grid)).text(
            Pos2::new(rect.left() + 2.0, rect.center().y),
            Align2::LEFT_CENTER,
            key_name(note.key),
            theme::mono_font(theme::TEXT_TINY),
            style.color.unwrap_or(ink),
        );
    }
    paint_lane_scale(&lane_painter, layout);
    for stem in &stems {
        paint_stem(&lane_painter, layout, stem);
    }
    if let Some(rect) = selecting {
        let edge = crate::kit::element::MARQUEE.attribute("kind", "notes").look().color();
        grid_painter.rect_stroke(rect, 0.0, theme::hairline(edge), StrokeKind::Inside);
    }
    // Notes a draw or paint drag is making, outlined until they are added.
    let drawn = match &preview {
        Some(Effect::Draw(Some(note))) => vec![note.clone()],
        _ => state.stroke.clone(),
    };
    // `piano-note[kind="draft"]`.
    let draft = (!drawn.is_empty()).then(|| crate::kit::element::PIANO_NOTE.attribute("kind", "draft").look());
    let (draft_fill, draft_edge) = draft.map_or((clip.color.gamma_multiply(0.7), outline), |look| {
        (look.background_or(clip.color.gamma_multiply(0.7)), look.border())
    });
    for note in &drawn {
        let rect = layout.note_rect(note);
        grid_painter.rect_filled(rect, 0.0, draft_fill);
        let edge = draft_edge;
        grid_painter.rect_stroke(rect, 0.0, Stroke::new(1.0, edge), StrokeKind::Inside);
    }
    // The cut line of a slice drag, and a mark where it cuts each note; the right button's slice
    // is drawn in the recording red and fades the piece of each note it deletes.
    if let Some(Effect::Slice(cut)) = &preview {
        // `piano-slice`, `[kind="delete"]` for the right button's: its `color` and, over what it
        // deletes, its `background-color`.
        let look = crate::kit::element::PIANO_SLICE.attribute("kind", if cut.delete { "delete" } else { "cut" }).look();
        let ink = look.color();
        grid_painter.line_segment(cut.line, Stroke::new(1.5, ink));
        for &(index, at) in &cut.cuts {
            let Some(note) = clip.notes.get(index) else { continue };
            let rect = layout.note_rect(note);
            if cut.delete {
                let (start, end) = edits::SliceCut::removed(note, at);
                let gone = Rect::from_x_y_ranges(layout.x_of(start)..=layout.x_of(end), rect.y_range());
                let fill = look
                    .themed(crate::kit::element::Paint::Background)
                    .unwrap_or_else(|| look.background().gamma_multiply(0.75));
                grid_painter.rect_filled(gone.intersect(rect), 0.0, fill);
            }
            grid_painter.vline(layout.x_of(at).round() + 0.5, rect.y_range().expand(1.0), Stroke::new(2.0, ink));
        }
    }
    let band = crate::kit::element::SEPARATOR.attribute("kind", "band").look().color();
    painter.hline(layout.lane.x_range(), layout.lane.top() + 0.5, theme::hairline(band));

    draw_keys(&painter, layout, clip, state);
    let corner = Rect::from_min_max(
        Pos2::new(layout.strip.left(), layout.ruler.top()),
        Pos2::new(layout.keys.right(), layout.ruler.bottom()),
    );
    painter.rect_filled(corner, 0.0, crate::detail::detail_fill("panel"));
    let lane_keys = Rect::from_min_max(
        Pos2::new(layout.strip.left(), layout.lane.top()),
        Pos2::new(layout.keys.right(), layout.lane.bottom()),
    );
    painter.rect_filled(lane_keys, 0.0, crate::detail::detail_fill("panel"));
    if lane_keys.height() >= 24.0 {
        let font = theme::mono_font(theme::TEXT_TINY);
        let hint = crate::kit::element::LABEL.attribute("kind", "hint").look().color();
        widgets::text_in(
            &painter,
            Rect::from_min_size(lane_keys.min, Vec2::new(lane_keys.width() - 3.0, 10.0)),
            Align2::RIGHT_CENTER,
            "127",
            font.clone(),
            hint,
        );
        widgets::text_in(
            &painter,
            Rect::from_min_max(
                Pos2::new(lane_keys.left(), lane_keys.bottom() - 10.0),
                Pos2::new(lane_keys.right() - 3.0, lane_keys.bottom()),
            ),
            Align2::RIGHT_CENTER,
            "1",
            font.clone(),
            hint,
        );
        // The middle of the scale, where the lane draws its faint line, once there is room for it.
        if lane_keys.height() >= 48.0 {
            let y = layout.lane.bottom() - 2.0 - velocity_height(64.0 / 127.0, layout.lane);
            widgets::text_in(
                &painter,
                Rect::from_min_max(Pos2::new(lane_keys.left(), y - 5.0), Pos2::new(lane_keys.right() - 3.0, y + 5.0)),
                Align2::RIGHT_CENTER,
                "64",
                font,
                hint,
            );
        }
    }
    painter.vline(layout.keys.right() - 0.5, layout.keys.y_range(), theme::hairline(band));
}

/// Names the piano roll's parts for screen readers and tests: the grid, each note in view and
/// its velocity stem.
pub(super) fn for_readers(ui: &Ui, layout: &Layout, clip: &PianoClip, state: &PianoRollState) {
    let grid = ui.interact(layout.grid, Id::unique("piano-roll-readers"), Sense::hover());
    let count = clip.notes.len();
    grid.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, format!("Piano roll, {count} notes")));
    ghost_view::for_readers(ui, &clip.ghosts, layout.grid, |g| layout.note_rect(&g.note()));
    for (i, note) in clip.notes.iter().enumerate() {
        let rect = layout.note_rect(note).intersect(layout.grid);
        if !rect.is_positive() {
            continue;
        }
        let selected = state.selected.contains(&i);
        // A muted note says so, so a reader and a test tell it from the others.
        let label = if note.muted {
            format!("Note {} at beat {} (muted)", key_name(note.key), round_beat(note.time))
        } else {
            format!("Note {} at beat {}", key_name(note.key), round_beat(note.time))
        };
        let response = ui.interact(rect, Id::unique(("piano-roll-note", i)), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Unknown, true, selected, &label));
        let x = layout.x_of(note.time);
        let stem = Rect::from_min_max(Pos2::new(x - 2.0, layout.lane.top()), Pos2::new(x + 2.0, layout.lane.bottom()))
            .intersect(layout.lane);
        if stem.is_positive() {
            let velocity = suhina_session::midi_velocity(note.velocity);
            let label =
                format!("Velocity of note {} at beat {}: {velocity}", key_name(note.key), round_beat(note.time));
            let response = ui.interact(stem, Id::unique(("piano-roll-stem", i)), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, &label));
        }
    }
}

/// A note's velocity stem as the lane draws it: the note where it is shown, its ink, and whether
/// it is selected.
struct Stem {
    note: Note,
    ink: Color32,
    selected: bool,
}

/// The lane's scale: a faint line at velocity 64, between the 127 and 1 the key column names
/// (› Velocity lane).
fn paint_lane_scale(painter: &egui::Painter, layout: &Layout) {
    if layout.lane.height() < 24.0 {
        return;
    }
    let y = (layout.lane.bottom() - 2.0 - velocity_height(64.0 / 127.0, layout.lane)).round() + 0.5;
    let ink = crate::kit::element::PIANO_GRID.look().border().gamma_multiply(0.6);
    painter.hline(layout.lane.x_range(), y, Stroke::new(1.0, ink));
}

/// A note's velocity stem (› Velocity lane): a line 2 px wide from the lane's foot up to its
/// velocity, a round head there to grab, and from the head a thin line along the note's length, so
/// notes starting together (a chord) are told apart by their heights. A velocity range shows as a
/// faint whisker beside the head, from the velocity to the furthest the note may play, with a tick
/// at that end (› Velocity range).
fn paint_stem(painter: &egui::Painter, layout: &Layout, stem: &Stem) {
    let note = &stem.note;
    let x = layout.x_of(note.time).round() + 0.5;
    let end = layout.x_of(note.time + note.duration.max(0.0));
    if end < layout.lane.left() - 4.0 || x > layout.lane.right() + 4.0 {
        return;
    }
    let top = layout.lane.bottom() - 2.0 - velocity_height(note.velocity, layout.lane);
    let ink = stem.ink;
    if end > x + 4.0 {
        painter.hline(x..=end, top, Stroke::new(1.0, ink.gamma_multiply(0.7)));
    }
    if note.velocity_range != 0 {
        let own = f32::from(suhina_session::midi_velocity(note.velocity));
        let far = (own + f32::from(note.velocity_range)).clamp(1.0, 127.0);
        let far_top = layout.lane.bottom() - 2.0 - velocity_height(far / 127.0, layout.lane);
        let whisker = x + 6.0;
        painter.vline(
            whisker,
            egui::Rangef::new(top.min(far_top), top.max(far_top)),
            Stroke::new(3.0, ink.gamma_multiply(0.35)),
        );
        painter.hline(whisker - 2.5..=whisker + 2.5, far_top, Stroke::new(1.0, ink.gamma_multiply(0.7)));
    }
    painter.vline(x, egui::Rangef::new(top, layout.lane.bottom()), Stroke::new(2.0, ink));
    let radius = if stem.selected { 3.5 } else { 3.0 };
    painter.circle_filled(Pos2::new(x, top), radius, ink);
    if stem.selected {
        painter.circle_stroke(Pos2::new(x, top), radius + 1.0, Stroke::new(1.0, ink.gamma_multiply(0.5)));
    }
}

/// What a note's look depends on besides its velocity.
#[derive(Clone, Copy)]
struct NoteLook {
    /// An erase stroke has passed over it.
    erasing: bool,
    muted: bool,
    selected: bool,
    /// Outside the clip's window.
    outside: bool,
}

/// Composite premultiplied sRGBA before choosing contrasting ink.
fn composite_note_color(color: Color32, background: Color32) -> Color32 {
    let [r, g, b, a] = color.to_array();
    let [br, bg, bb, _] = background.to_array();
    let blend = |front: u8, back: u8| (u16::from(front) + u16::from(back) * u16::from(255 - a) / 255).min(255) as u8;
    Color32::from_rgb(blend(r, br), blend(g, bg), blend(b, bb))
}

/// Keep an active note visible without changing the stored clip color.
fn visible_note_fill(color: Color32, background: Color32, alpha: f32) -> Color32 {
    let fill = composite_note_color(color.gamma_multiply(alpha), background);
    let target = theme::text_on(background);
    for step in 0..=32 {
        let candidate = crate::kit::motion::mix(fill, target, step as f32 / 32.0);
        if theme::contrast(candidate, background) >= 3.0 {
            return candidate;
        }
    }
    target
}

/// Velocity dims notes; muted, erased and out-of-window notes remain quieter still.
fn note_alpha(velocity: f32, look: NoteLook) -> f32 {
    let alpha = if look.erasing {
        0.12
    } else if look.muted {
        0.25
    } else {
        0.4 + 0.6 * velocity / 127.0
    };
    let alpha = if look.outside { alpha * 0.45 } else { alpha };
    if look.selected && !look.muted && !look.erasing { alpha.max(0.75) } else { alpha }
}

#[cfg(test)]
mod note_alpha_tests {
    use super::*;

    /// `text_on` reads the theme's inks from the style engine, so the checks run in a frame of the
    /// built-in theme, not in whatever another test left behind.
    fn in_built_in_theme(check: impl Fn()) {
        let ctx = egui::Context::default();
        theme::use_colors(&ctx, &theme::Colors::new());
        theme::in_style_frame(&ctx, |_| check());
    }

    #[test]
    fn faded_white_note_labels_use_the_composited_dark_background() {
        in_built_in_theme(|| {
            let shown = composite_note_color(Color32::WHITE.gamma_multiply(0.12), Color32::BLACK);
            assert!(theme::contrast(theme::text_on(shown), shown) >= 4.5);
            assert!(theme::text_on(shown).to_array()[0] > 128);
        });
    }

    #[test]
    fn dark_imported_notes_remain_visible_with_readable_labels() {
        in_built_in_theme(|| {
            for background in [Color32::BLACK, Color32::WHITE] {
                for color in [Color32::from_rgb(23, 17, 17), Color32::BLACK, Color32::WHITE] {
                    for alpha in [0.4, 0.85, 1.0] {
                        let fill = visible_note_fill(color, background, alpha);
                        assert!(theme::contrast(fill, background) >= 3.0);
                        assert!(theme::contrast(theme::text_on(fill), fill) >= 4.5);
                    }
                }
            }
        });
    }

    #[test]
    fn an_erase_stroke_dims_a_selected_note_too() {
        let look = NoteLook { erasing: false, muted: false, selected: true, outside: false };
        assert!(note_alpha(10.0, look) >= 0.75, "selected stays bright");
        let erased = note_alpha(127.0, NoteLook { erasing: true, ..look });
        assert!((erased - 0.12).abs() < 1e-6, "erased, selected or not: {erased}");
        let plain = NoteLook { selected: false, ..look };
        assert!((note_alpha(127.0, NoteLook { erasing: true, ..plain }) - erased).abs() < 1e-6);
    }
}
