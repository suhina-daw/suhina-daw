// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The left of the piano roll (`docs/spec/ui-clip-editor.md` › Key column and scale strip): the keys
//! drawn as a keyboard in a key style the theme can override, the scale strip that names the row
//! under the pointer and zooms the rows, the range a drag on the keys is selecting, and the corner's
//! menu.

use super::*;
use crate::kit::element::Attr;
use crate::kit::menu;
use crate::settings::{PianoKeyNames, PianoKeyStyle};

/// How wide a black key is, as a share of the key column.
const BLACK_KEY_SHARE: f32 = 2.0 / 3.0;
/// How far a white key's name, and a black key's, is from the key's right end.
const NAME_INSET: f32 = 5.0;
const BLACK_NAME_INSET: f32 = 4.0;
/// The line marking where a selected note's bend ends: its length, and its gap to the key's name.
const BEND_MARK_LENGTH: f32 = 16.0;
const BEND_MARK_GAP: f32 = 3.0;
/// Rows lower than this show no key names.
const LEAST_NAMED_ROW: f32 = 8.0;
/// The name of the row under the pointer, in the scale strip.
const POINTER_NAME: Vec2 = Vec2::new(23.0, 13.0);
/// How much one point of a sideways drag in the scale strip scales the rows, right making them taller.
const STRIP_ZOOM_PER_POINT: f32 = 0.012;
/// The size of the magnifier drawn for the pointer where a drag zooms.
const MAGNIFIER_RADIUS: f32 = 5.0;
/// How much of the accent a selected range lays over the note rows.
const RANGE_TINT: f32 = 0.11;

/// A choice made in the corner's menu this frame, for the window to keep in the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewPick {
    KeyStyle(PianoKeyStyle),
    KeyNames(PianoKeyNames),
    /// Whether the rows of the clip's scale are tinted (the toolbar's Highlight).
    HighlightScale(bool),
    /// Whether notes of one key may overlap.
    AllowStacked(bool),
    /// Whether a note covered from its start goes whole (Covered notes).
    CoveredWhole(bool),
    /// Whether a note whose pitch bends is drawn bent (the right-click menu's Pitch bends).
    BentNotes(bool),
}

/// What the key column is painted with: a key style's values, and over them what the theme sets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct KeyColors {
    white: Color32,
    white_c: Color32,
    white_hover: Color32,
    white_playing: Color32,
    white_selected: Color32,
    black: Color32,
    black_hover: Color32,
    black_playing: Color32,
    black_selected: Color32,
    line: Color32,
    text: Color32,
    text_black: Color32,
    text_selected: Color32,
    text_playing: Color32,
    scale: Color32,
    sheen_left: Color32,
    sheen_right: Color32,
    black_sheen: Color32,
}

/// `over` laid over `base` at `share` (0 to 1). Both alphas count (source-over on the
/// premultiplied channels): a translucent key stays translucent, and a faint color adds only
/// what it shows.
fn mix(base: Color32, over: Color32, share: f32) -> Color32 {
    let share = share.clamp(0.0, 1.0);
    let (base, over) = (base.to_array(), over.to_array());
    let cover = share * f32::from(over[3]) / 255.0;
    let channel = |i: usize| (f32::from(over[i]) * share + f32::from(base[i]) * (1.0 - cover)).round().min(255.0) as u8;
    Color32::from_rgba_premultiplied(channel(0), channel(1), channel(2), channel(3))
}

fn shine(r: u8, g: u8, b: u8, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (alpha * 255.0).round() as u8)
}

/// What lights a key, from the sheet: the `accent-color` of `piano-key`, what a playing or
/// selected key is lit with, and the `color` of `piano-key[playing]`, its name on that light.
fn key_lights() -> (Color32, Color32) {
    use crate::kit::element::{PIANO_KEY, Playing};
    let plain = PIANO_KEY.probe();
    let playing = PIANO_KEY.attr(Playing, true).probe();
    (plain.accent(), playing.color())
}

/// The values of a built-in key style, lit with `accent` and its names on it in `dark`.
fn style_colors(style: PianoKeyStyle, (accent, dark): (Color32, Color32)) -> KeyColors {
    let rgb = Color32::from_rgb;
    let colors = |white,
                  white_c,
                  white_hover,
                  black,
                  black_hover,
                  line,
                  (text, text_black, text_selected),
                  scale,
                  (selected_white, selected_black),
                  (sheen_left, sheen_right, black_sheen)| KeyColors {
        white,
        white_c,
        white_hover,
        white_playing: accent,
        white_selected: mix(white, accent, selected_white),
        black,
        black_hover,
        black_playing: accent,
        black_selected: mix(black, accent, selected_black),
        line,
        text,
        text_black,
        text_selected,
        text_playing: dark,
        scale,
        sheen_left,
        sheen_right,
        black_sheen,
    };
    match style {
        PianoKeyStyle::Bone => colors(
            rgb(0xC9, 0xC4, 0xBB),
            rgb(0xAB, 0xA6, 0x9C),
            rgb(0xDA, 0xD5, 0xCB),
            rgb(0x2A, 0x29, 0x26),
            rgb(0x45, 0x43, 0x3F),
            rgb(0x8F, 0x8A, 0x80),
            (rgb(0x1D, 0x1C, 0x1A), rgb(0xC9, 0xC4, 0xBB), rgb(0x1D, 0x1C, 0x1A)),
            rgb(0x8F, 0x8A, 0x80),
            (0.55, 0.40),
            (shine(29, 28, 26, 0.20), shine(255, 255, 255, 0.22), shine(255, 255, 255, 0.16)),
        ),
        PianoKeyStyle::Stone => colors(
            rgb(0x66, 0x63, 0x5C),
            rgb(0x57, 0x54, 0x4E),
            rgb(0x75, 0x72, 0x6A),
            rgb(0x1D, 0x1C, 0x1A),
            rgb(0x34, 0x33, 0x2F),
            rgb(0x45, 0x43, 0x3F),
            (rgb(0xEC, 0xE8, 0xE1), rgb(0xC9, 0xC4, 0xBB), rgb(0x1D, 0x1C, 0x1A)),
            rgb(0xC9, 0xC4, 0xBB),
            (0.60, 0.40),
            (shine(29, 28, 26, 0.22), shine(255, 255, 255, 0.12), shine(255, 255, 255, 0.12)),
        ),
        PianoKeyStyle::Night => colors(
            rgb(0x34, 0x33, 0x2F),
            rgb(0x45, 0x43, 0x3F),
            rgb(0x4A, 0x48, 0x43),
            rgb(0x1A, 0x19, 0x17),
            rgb(0x2E, 0x2D, 0x2A),
            rgb(0x1D, 0x1C, 0x1A),
            (rgb(0xC9, 0xC4, 0xBB), rgb(0x9A, 0x95, 0x8C), rgb(0xEC, 0xE8, 0xE1)),
            rgb(0x9A, 0x95, 0x8C),
            (0.30, 0.30),
            (shine(0, 0, 0, 0.22), shine(255, 255, 255, 0.07), shine(255, 255, 255, 0.08)),
        ),
    }
}

/// Whether the theme's sheet sets the keys' colors, so a key style has no say over them.
pub(super) fn theme_sets_keys() -> bool {
    part_style("piano-key", &[]).background.is_some()
        || part_style("piano-key-black", &[]).background.is_some()
        || has_gradient("piano-key")
        || has_gradient("piano-key-black")
}

/// Whether the sheet gives `class` a gradient: it is then painted in place of the style's shading.
fn has_gradient(class: &str) -> bool {
    crate::kit::element::named(class).and_then(|part| part.enter().style()).is_some_and(|c| c.has_gradient())
}

/// A state's color from the sheet, when it differs from the base rule's: a rule for `piano-key`
/// alone also answers for `piano-key[selected]`, and must not hide the state.
fn state_color(class: &str, state: Attr, base: Option<Color32>) -> Option<Color32> {
    part_style(class, &[state]).background.filter(|c| Some(*c) != base)
}

/// The colors this frame: the key style's, with whatever the sheet sets over them.
pub(super) fn key_colors(style: PianoKeyStyle) -> KeyColors {
    let lights = key_lights();
    let accent = lights.0;
    let mut c = style_colors(style, lights);
    let key = part_style("piano-key", &[]);
    let black = part_style("piano-key-black", &[]);
    let set = |target: &mut Color32, value: Option<Color32>| {
        if let Some(value) = value {
            *target = value;
        }
    };
    if let Some(white) = key.background {
        c.white = white;
        c.white_c = white;
        c.white_selected = mix(white, accent, 0.5);
    }
    if let Some(dark) = black.background {
        c.black = dark;
        c.black_selected = mix(dark, accent, 0.4);
    }
    set(&mut c.text, key.color);
    set(&mut c.text_black, black.color);
    set(&mut c.white_c, part_style("piano-key-c", &[]).background);
    set(&mut c.white_hover, part_style("piano-key-hover", &[]).background);
    set(&mut c.black_hover, part_style("piano-key-black-hover", &[]).background);
    set(&mut c.white_selected, state_color("piano-key", Attr::Selected, key.background));
    set(&mut c.black_selected, state_color("piano-key-black", Attr::Selected, black.background));
    set(&mut c.white_playing, state_color("piano-key", Attr::Playing, key.background));
    set(&mut c.black_playing, state_color("piano-key-black", Attr::Playing, black.background));
    set(&mut c.line, part_style("piano-key-line", &[]).background);
    set(&mut c.scale, part_style("piano-scale-mark", &[]).background);
    c
}

/// A horizontal shading over `rect`, from `left` to `right`.
fn shade(painter: &egui::Painter, rect: Rect, left: Color32, right: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), left);
    mesh.colored_vertex(rect.right_top(), right);
    mesh.colored_vertex(rect.right_bottom(), right);
    mesh.colored_vertex(rect.left_bottom(), left);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

/// Paints what the sheet's gradient for `class` gives `rect`.
fn sheet_gradient(painter: &egui::Painter, element: crate::kit::element::Name, rect: Rect) {
    element.enter().paint_background(painter, rect, 0.0);
}

/// What state each key is in this frame.
struct KeyStates<'a> {
    colors: &'a KeyColors,
    playing: Option<u8>,
    hover: Option<u8>,
    ranges: Vec<(u8, u8)>,
}

impl KeyStates<'_> {
    fn selected(&self, key: u8) -> bool {
        self.ranges.iter().any(|(low, high)| (*low..=*high).contains(&key))
    }

    /// The fill of a white key; a key that starts an octave stands out over its whole shape.
    fn white(&self, key: u8) -> Color32 {
        let c = self.colors;
        if self.playing == Some(key) {
            c.white_playing
        } else if self.hover == Some(key) {
            c.white_hover
        } else if self.selected(key) {
            c.white_selected
        } else if key.is_multiple_of(12) {
            c.white_c
        } else {
            c.white
        }
    }

    fn black(&self, key: u8) -> Color32 {
        let c = self.colors;
        if self.playing == Some(key) {
            c.black_playing
        } else if self.hover == Some(key) {
            c.black_hover
        } else if self.selected(key) {
            c.black_selected
        } else {
            c.black
        }
    }

    /// The color of a key's name on its fill.
    fn text(&self, key: u8) -> Color32 {
        let c = self.colors;
        if self.playing == Some(key) {
            c.text_playing
        } else if is_black(key) {
            c.text_black
        } else if self.selected(key) {
            c.text_selected
        } else {
            c.text
        }
    }
}

/// Whether `key`'s row is named, with `names` chosen and rows `height` points high: a folded view
/// names every row, as the keys beside each other are no longer neighbours.
pub(super) fn named(key: u8, names: PianoKeyNames, folded: bool, height: f32) -> bool {
    if height < LEAST_NAMED_ROW {
        return false;
    }
    folded
        || match names {
            PianoKeyNames::OnlyC => key.is_multiple_of(12),
            PianoKeyNames::White => !is_black(key),
            PianoKeyNames::All => true,
        }
}

/// One key of an unfolded keyboard in its `row`: a white key over the whole row, a black key as a
/// cap that ends at `black_right` with the white keys either side running on past its tip.
/// `edge` is where a white key's shading turns, as a share of the row's width.
fn key_shape(
    painter: &egui::Painter,
    row: Rect,
    key: u8,
    (black_right, edge): (f32, f32),
    states: &KeyStates<'_>,
    (white_gradient, black_gradient): (bool, bool),
) {
    if is_black(key) {
        // The white keys either side run on past the black key's tip, each to the row's middle.
        let middle = row.center().y.round();
        let above = Rect::from_min_max(Pos2::new(black_right, row.top()), Pos2::new(row.right(), middle));
        let below = Rect::from_min_max(Pos2::new(black_right, middle), row.max);
        painter.rect_filled(above, 0.0, states.white(key.saturating_add(1).min(127)));
        painter.rect_filled(below, 0.0, states.white(key.saturating_sub(1)));
        let tip = Rect::from_min_max(Pos2::new(black_right, row.top()), row.max);
        if white_gradient {
            sheet_gradient(painter, crate::kit::element::PIANO_KEY, tip);
        } else {
            shade(painter, tip, Color32::TRANSPARENT, states.colors.sheen_right);
        }
        let cap = Rect::from_min_max(row.min, Pos2::new(black_right, row.bottom()));
        painter.rect_filled(cap, 0.0, states.black(key));
        if black_gradient {
            sheet_gradient(painter, crate::kit::element::PIANO_KEY_BLACK, cap);
        } else {
            shade(painter, cap, Color32::TRANSPARENT, states.colors.black_sheen);
        }
    } else {
        painter.rect_filled(row, 0.0, states.white(key));
        if white_gradient {
            sheet_gradient(painter, crate::kit::element::PIANO_KEY, row);
        } else {
            let split = row.left() + row.width() * edge;
            shade(
                painter,
                Rect::from_min_max(row.min, Pos2::new(split, row.bottom())),
                states.colors.sheen_left,
                Color32::TRANSPARENT,
            );
            shade(
                painter,
                Rect::from_min_max(Pos2::new(split, row.top()), row.max),
                Color32::TRANSPARENT,
                states.colors.sheen_right,
            );
        }
        // White keys meet only between E and F and between B and C.
        if matches!(key % 12, 0 | 5) {
            painter.hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0, states.colors.line));
        }
    }
}

/// A plain key column for a view that has no piano roll clip (the audio editor's Notes tab): the
/// keyboard in `keys`, each key's row `key_height` high with its top at `y_of(key)`, the keys from
/// `shown.0` up to `shown.1`, in the key style and with the names the piano roll has. `hover` is
/// the key under the pointer.
pub(crate) fn draw_key_column(
    painter: &egui::Painter,
    keys: Rect,
    (style, names): (PianoKeyStyle, PianoKeyNames),
    key_height: f32,
    y_of: &dyn Fn(u8) -> f32,
    shown: (u8, u8),
    hover: Option<u8>,
) {
    let key_painter = painter.with_clip_rect(keys);
    let colors = key_colors(style);
    let states = KeyStates { colors: &colors, playing: None, hover, ranges: Vec::new() };
    let gradients = (has_gradient("piano-key"), has_gradient("piano-key-black"));
    let black_right = keys.left() + (keys.width() * BLACK_KEY_SHARE).round();
    let edge = (keys.width() * BLACK_KEY_SHARE).round() / keys.width().max(1.0);
    key_painter.rect_filled(keys, 0.0, colors.black);
    for key in shown.0..=shown.1.min(127) {
        let y = y_of(key);
        let row =
            Rect::from_min_max(Pos2::new(keys.left(), y.round()), Pos2::new(keys.right(), (y + key_height).round()));
        key_shape(&key_painter, row, key, (black_right, edge), &states, gradients);
        if named(key, names, false, key_height) {
            let right = if is_black(key) { black_right - BLACK_NAME_INSET } else { row.right() - NAME_INSET };
            key_painter.text(
                Pos2::new(right, row.center().y),
                Align2::RIGHT_CENTER,
                key_name(key),
                theme::mono_font(theme::TEXT_TINY),
                states.text(key),
            );
        }
    }
}

/// The key column: a keyboard, with the row height's rows. Folded, the rows beside each other are
/// not neighbouring keys, so they are drawn as plain rows.
pub(super) fn draw_keys(painter: &egui::Painter, layout: &Layout, clip: &PianoClip, state: &PianoRollState) {
    let key_painter = painter.with_clip_rect(layout.keys);
    let colors = key_colors(state.key_style);
    let selecting = matches!(state.gesture, Some(Gesture::KeySelect { .. }));
    let states = KeyStates {
        colors: &colors,
        playing: state.playing_key(),
        hover: if selecting { None } else { state.hover_key() },
        ranges: state.key_live.into_iter().collect(),
    };
    let folded = layout.rows.folded() || clip.drum_rows.is_some();
    let (white_gradient, black_gradient) = (has_gradient("piano-key"), has_gradient("piano-key-black"));
    let black_right = layout.keys.left() + (layout.keys.width() * BLACK_KEY_SHARE).round();
    let edge = (layout.keys.width() * BLACK_KEY_SHARE).round() / layout.keys.width().max(1.0);
    let first = layout.key_at(layout.grid.bottom() - 0.5).unwrap_or(0);
    let last = layout.key_at(layout.grid.top() + 0.5).unwrap_or(127);
    key_painter.rect_filled(layout.keys, 0.0, colors.black);
    for key in (first..=last).filter(|k| layout.rows.shows(*k)) {
        let y = layout.y_of(key);
        let row = Rect::from_min_max(
            Pos2::new(layout.keys.left(), y.round()),
            Pos2::new(layout.keys.right(), (y + layout.key_height).round()),
        );
        let black = is_black(key);
        if folded {
            key_painter.rect_filled(row, 0.0, if black { states.black(key) } else { states.white(key) });
            key_painter.hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0, colors.line));
        } else {
            key_shape(&key_painter, row, key, (black_right, edge), &states, (white_gradient, black_gradient));
        }
        scale_view::key_mark(&key_painter, clip.scale.filter(|_| state.highlight_scale), key, row, colors.scale);
        let label = clip
            .drum_row_label(key)
            .filter(|_| layout.key_height >= LEAST_NAMED_ROW)
            .map(str::to_owned)
            .or_else(|| named(key, state.key_names, folded, layout.key_height).then(|| key_name(key)));
        if let Some(label) = label {
            let right = if black && !folded { black_right - BLACK_NAME_INSET } else { row.right() - NAME_INSET };
            key_painter.text(
                Pos2::new(right, row.center().y),
                Align2::RIGHT_CENTER,
                &label,
                theme::mono_font(theme::TEXT_TINY),
                states.text(key),
            );
        }
    }
    // Where the selected notes' bends end, a line at that pitch left of its key's name (› MPE).
    if state.expression.is_some() || layout.bent {
        let (ink, halo) = super::expression::center_inks();
        let font = theme::mono_font(theme::TEXT_TINY);
        for y in super::expression::bend_ends(layout, clip, state) {
            let Some(key) = layout.key_at(y) else { continue };
            let black = is_black(key) && !folded;
            let right = if black { black_right - BLACK_NAME_INSET } else { layout.keys.right() - NAME_INSET };
            let name = if named(key, state.key_names, folded, layout.key_height) {
                key_painter.layout_no_wrap(key_name(key), font.clone(), halo).size().x
            } else {
                0.0
            };
            let end = right - name - BEND_MARK_GAP;
            let start = (end - BEND_MARK_LENGTH).max(layout.keys.left() + 1.0);
            let mark = Rect::from_min_max(Pos2::new(start, y - 2.5), Pos2::new(end, y + 2.5));
            key_painter.rect_filled(mark, 1.5, ink);
            key_painter.rect_stroke(mark, 1.5, Stroke::new(1.0, halo), egui::StrokeKind::Outside);
        }
    }
}

/// The scale strip: the octaves' names, and the name of the row under the pointer at its row.
pub(super) fn draw_strip(ui: &Ui, layout: &Layout, clip: &PianoClip, state: &PianoRollState) {
    let strip = layout.strip;
    if strip.width() < 1.0 {
        return;
    }
    let style = part_style("piano-scale-strip", &[]);
    let look = crate::kit::element::PIANO_SCALE_STRIP.look();
    let painter = ui.painter_at(strip);
    painter.rect_filled(strip, 0.0, style.background.unwrap_or_else(|| crate::detail::detail_fill("panel")));
    painter.vline(strip.right() - 0.5, strip.y_range(), theme::hairline(look.border()));
    let text = look.color();
    let font = theme::mono_font(theme::TEXT_TINY);
    let first = layout.key_at(layout.grid.bottom() - 0.5).unwrap_or(0);
    let last = layout.key_at(layout.grid.top() + 0.5).unwrap_or(127);
    // A drag here has no pointer to name a row for.
    let pointer = state.hover_key().filter(|_| state.strip_drag.is_none());
    for key in (first..=last).filter(|k| k.is_multiple_of(12) && layout.rows.shows(*k) && pointer != Some(*k)) {
        let center = Pos2::new(strip.center().x, layout.y_of(key) + layout.key_height / 2.0);
        painter.text(center, Align2::CENTER_CENTER, key_name(key), font.clone(), text);
    }
    if let Some(key) = pointer.filter(|k| layout.rows.shows(*k)) {
        let center = Pos2::new(strip.center().x, layout.y_of(key) + layout.key_height / 2.0);
        // `piano-scale-strip[kind="pointer"]`: its `background-color` and `color`, so the chip
        // stands out on a strip a theme colors.
        let own = crate::kit::element::PIANO_SCALE_STRIP.attribute("kind", "pointer").look();
        let name = clip.drum_row_label(key).map(str::to_owned).unwrap_or_else(|| key_name(key));
        let ink = own.color();
        let galley = painter.layout_no_wrap(name.clone(), font.clone(), ink);
        let width = (galley.size().x + 8.0).max(POINTER_NAME.x).min(strip.width());
        let chip = Rect::from_center_size(center, Vec2::new(width, POINTER_NAME.y));
        painter.rect_filled(chip, 1.0, own.background());
        painter.text(center, Align2::CENTER_CENTER, &name, font, ink);
        let response = ui.interact(chip.intersect(strip), Id::unique("piano-roll-pointer-key"), Sense::hover());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Unknown, true, format!("Row under the pointer: {name}"))
        });
    }
}

/// A drag in the scale strip in progress: where the press was, how far the drag has gone since, the
/// row height then and the row at the press.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct StripDrag {
    from: Pos2,
    moved: Vec2,
    height: f32,
    row: f32,
}

/// A drag in the scale strip: sideways it makes the rows taller (right) or lower (left), and up or
/// down it scrolls them, the row where the drag began staying where the pointer would be. The pointer
/// hides as on a value control, and comes back where it was pressed. The ruler does the same the
/// other way round.
pub(super) fn strip_zoom(ui: &Ui, strip: Rect, grid: Rect, state: &mut PianoRollState) {
    if strip.width() < 1.0 || strip.height() < 1.0 {
        return;
    }
    let response = ui.interact(strip, Id::unique("piano-roll-scale-strip"), Sense::drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, "Row height strip"));
    if response.hovered() && !response.dragged() {
        state.magnifier = true;
    }
    if response.drag_started() {
        let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(strip.center());
        let row = (from.y - grid.top() + state.scroll.y) / state.key_height;
        state.strip_drag = Some(StripDrag { from, moved: Vec2::ZERO, height: state.key_height, row });
    }
    if !response.dragged() {
        state.strip_drag = None;
    } else if let Some(drag) = &mut state.strip_drag {
        drag.moved += widgets::value_drag_delta(ui, &response);
        let wanted = drag.height * (drag.moved.x * STRIP_ZOOM_PER_POINT).exp();
        state.key_height = wanted.clamp(KEY_HEIGHT_RANGE.0, KEY_HEIGHT_RANGE.1);
        state.scroll.y = drag.row * state.key_height - (drag.from.y + drag.moved.y - grid.top());
        state.scrolled_by_hand = true;
    }
}

/// The pointer where a drag zooms: the windowing layer has no magnifier cursor on every system, so
/// the pointer is hidden and a magnifier is drawn where it is, as the drawing tools' icons are.
pub(crate) fn draw_magnifier(ui: &Ui, pos: Pos2) {
    ui.ctx().set_cursor_icon(CursorIcon::None);
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("piano-roll-magnifier")));
    // `icon[kind="magnifier"]`: its `color`.
    let line = crate::kit::element::ICON.attribute("kind", "magnifier").look().color();
    let halo = crate::detail::detail_fill("window");
    let handle = [pos + Vec2::splat(MAGNIFIER_RADIUS * 0.7), pos + Vec2::splat(MAGNIFIER_RADIUS * 1.7)];
    painter.line_segment(handle, Stroke::new(4.0, halo));
    painter.circle_stroke(pos, MAGNIFIER_RADIUS, Stroke::new(3.5, halo));
    painter.circle_stroke(pos, MAGNIFIER_RADIUS, Stroke::new(1.5, line));
    painter.line_segment(handle, Stroke::new(2.0, line));
    let cross = MAGNIFIER_RADIUS * 0.5;
    painter.hline(pos.x - cross..=pos.x + cross, pos.y, Stroke::new(1.0, line));
    painter.vline(pos.x, pos.y - cross..=pos.y + cross, Stroke::new(1.0, line));
}

/// The range a drag on the keys is selecting, across the note rows: a tint with dashed edges at its
/// top and bottom. Once let go it is the notes that show what is selected.
pub(super) fn draw_ranges(painter: &egui::Painter, layout: &Layout, state: &PianoRollState) {
    let Some((low, high)) = state.key_live else { return };
    let style = part_style("piano-range", &[]);
    // Its `accent-color` where it gives one, else the theme's, is what it is drawn in.
    let accent = crate::kit::element::PIANO_RANGE.look().accent();
    let edge = style.border.unwrap_or(accent);
    let tint = style.background.unwrap_or_else(|| accent.gamma_multiply(RANGE_TINT));
    let tops = (low..=high).filter(|k| layout.rows.shows(*k)).map(|k| layout.y_of(k));
    let (top, bottom) = tops.fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), y| (a.min(y), b.max(y)));
    if !top.is_finite() {
        return;
    }
    let bottom = bottom + layout.key_height;
    let rect = Rect::from_min_max(Pos2::new(layout.grid.left(), top), Pos2::new(layout.grid.right(), bottom));
    painter.rect_filled(rect, 0.0, tint);
    for y in [top + 0.5, bottom - 0.5] {
        let line = [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)];
        painter.extend(egui::Shape::dashed_line(&line, Stroke::new(1.0, edge), 4.0, 3.0));
    }
}

/// The corner above the keys (› Layout): at its left the three dots of the piano roll's own
/// settings, Key style and Key names, each a submenu with its value dim at the right; at its right
/// the audition headphones (› Playing the keys). The workflow and Allow stacked notes are in the
/// toolbar's workflow menu.
pub(super) fn corner(
    ui: &mut Ui,
    corner: Rect,
    state: &mut PianoRollState,
    keymap: &crate::settings::keymap::Keymap,
    scale: f32,
) {
    if corner.width() < 1.0 || corner.height() < 1.0 {
        return;
    }
    let painter = ui.painter_at(corner);
    let side = (TOOL_ICON * scale).min(corner.height() - 4.0).max(8.0);
    let more = Rect::from_min_size(Pos2::new(corner.left() + 3.0, corner.center().y - side / 2.0), Vec2::splat(side));
    let audition = Rect::from_min_size(Pos2::new(corner.right() - 3.0 - side, more.top()), Vec2::splat(side));
    let paint = super::ButtonPaint { ui, painter: &painter, keymap, scale };
    if audition.left() > more.right() && paint.place(audition, IconButton::Audition, state.audition, true) {
        state.audition = !state.audition;
        if !state.audition {
            state.audition_pending.clear();
        }
    }
    let response = widgets::button_area(ui, more, Id::unique("piano-roll-settings"), IconButton::More.name());
    // `piano-tool#piano-more`, as the toolbar's buttons.
    let el =
        crate::kit::element::PIANO_TOOL.id("piano-more").attribute("kind", "piano-more").response(&response).enter();
    let fill = el.hover_fade(widgets::hover(ui, &response), crate::kit::element::Look::background);
    let ink = el.color();
    painter.rect_filled(more, el.radius_or(3.0), fill);
    IconButton::More.draw(&painter, more, ink, scale);
    drop(el);
    let theme_keys = theme_sets_keys();
    let mut picked = None;
    egui::Popup::menu(&response).show(|ui| {
        // A submenu with its value dim at the right, named with the value for readers and tests.
        let submenu = |ui: &mut Ui, name: &str, value: &str, label: String, entries: &mut dyn FnMut(&mut Ui)| {
            menu::Entry::new(name).value(value).named(&label).compact().submenu(ui, |ui| entries(ui));
        };
        let style = if theme_keys { "Theme" } else { state.key_style.name() };
        submenu(ui, "Key style", style, format!("Key style ({style})"), &mut |ui| {
            if theme_keys {
                menu::Entry::new("Theme").chosen(true).named("Key style: Theme").compact().show(ui);
            }
            for style in PianoKeyStyle::ALL {
                let on = !theme_keys && state.key_style == style;
                let name = format!("Key style: {}", style.name());
                let entry = menu::Entry::new(style.name()).chosen(on).enabled(!theme_keys).named(&name);
                if entry.compact().show(ui).clicked() {
                    picked = Some(ViewPick::KeyStyle(style));
                    ui.close();
                }
            }
        });
        let names = state.key_names.name();
        submenu(ui, "Key names", names, format!("Key names ({names})"), &mut |ui| {
            for names in PianoKeyNames::ALL {
                let on = state.key_names == names;
                let name = format!("Key names: {}", names.name());
                if menu::Entry::new(names.name()).chosen(on).named(&name).compact().show(ui).clicked() {
                    picked = Some(ViewPick::KeyNames(names));
                    ui.close();
                }
            }
        });
    });
    response.on_hover_text("Piano roll settings: how the keys look and are named");
    if picked.is_some() {
        state.view_picked = picked;
    }
}

impl PianoRollState {
    /// Starts a selection from the key column at `key`: `add` keeps what is selected.
    pub(super) fn begin_key_selection(&mut self, key: u8, add: bool) {
        self.key_base = if add { self.selected.clone() } else { BTreeSet::new() };
        self.key_live = Some((key, key));
    }

    /// The selection while a drag in the key column runs from `anchor` to `at`: what it began
    /// with, and every note of the keys between the two that the rows show.
    pub(super) fn select_key_range(&mut self, clip: &PianoClip, rows: &KeyRows, anchor: u8, at: u8) {
        let (low, high) = (anchor.min(at), anchor.max(at));
        self.key_live = Some((low, high));
        self.selected = self.key_base.clone();
        for (index, note) in clip.notes.iter().enumerate() {
            if (low..=high).contains(&note.key) && rows.shows(note.key) {
                self.selected.insert(index);
            }
        }
    }

    /// Ends a drag in the key column: what it selected stays selected, to add to. The keys already
    /// sounded as the drag reached them.
    pub(super) fn end_key_selection(&mut self) {
        self.key_live = None;
    }

    /// The rectangle a drag is selecting with is at `rect`: the keys of the notes it covers, lowest
    /// first, each once, for the audition to sound (see `audition_frame`).
    pub(super) fn audition_swept(&mut self, layout: &Layout, clip: &PianoClip, rect: Rect) {
        let mut keys: Vec<u8> =
            clip.notes.iter().filter(|n| layout.note_rect(n).intersects(rect)).map(|n| n.key).collect();
        keys.sort_unstable();
        keys.dedup();
        self.sweep_wanted = Some(keys);
    }

    /// With stacked notes off, what an edit of the selected notes does to the notes under them: it
    /// makes no room while they stay selected (a move through other notes erases nothing on the
    /// way), only once they are let go ([`Self::settle_frame`]). With nothing selected, the
    /// command replaces at once (`replace`).
    pub(crate) fn replacing(&mut self, params: &mut Value) {
        if !self.notes_replace {
            return;
        }
        if self.acting().is_empty() {
            self.replacing_now(params);
        } else {
            self.settle_pending = true;
        }
    }

    /// `replace` at once, for notes that are not left selected (a note drawn, a paint stroke), and
    /// what happens to a note covered from its start (Covered notes).
    pub(crate) fn replacing_now(&self, params: &mut Value) {
        if self.notes_replace {
            params["replace"] = json!(true);
            params["covered"] = json!(self.covered());
        }
    }

    /// The `covered` a command or `note.makeRoom` takes: "delete" or "cut".
    pub(super) fn covered(&self) -> &'static str {
        if self.covered_whole { "delete" } else { "cut" }
    }

    /// Once a frame: the notes edited while selected, once let go (another selection, none, another
    /// clip), make room under them with one `note.makeRoom`, when they overlap a note of their key.
    /// They are named by id, taken once the clip shows them (a paste's copies a frame later), so a
    /// note deleted meanwhile is left out.
    pub(super) fn settle_frame(&mut self, clip: &PianoClip, actions: &mut Vec<Action>) {
        // Stacked notes allowed (turned on while notes waited): nothing makes room, then or later.
        if !self.notes_replace {
            self.settling = None;
            self.settle_pending = false;
            return;
        }
        let acting = self.acting().clone();
        if let Some(settling) = &mut self.settling {
            let same_clip = settling.address == clip.address;
            let let_go = !same_clip || settling.notes != acting;
            // The ids are taken on the first frame the clip shows, even when the notes are let go
            // on that very frame (Escape right after an arrow key), so the room is still made.
            if settling.ids.is_empty() && same_clip {
                settling.ids = settling.notes.iter().filter_map(|i| clip.notes.id(*i)).collect();
            }
            if let_go && let Some(settling) = self.settling.take() {
                // Another clip shown now: the notes are not in it to check, so the room is made by
                // id in their own clip; a command that changes nothing makes no undo step.
                actions.extend(if same_clip {
                    settling.action(clip)
                } else {
                    (!settling.ids.is_empty()).then(|| settling.make_room())
                });
            }
        }
        if std::mem::take(&mut self.settle_pending) && !self.acting().is_empty() {
            let notes = self.acting().clone();
            match &self.settling {
                Some(settling) if settling.notes == notes && settling.address == clip.address => {}
                _ => {
                    self.settling = Some(Settling {
                        address: clip.address.clone(),
                        notes,
                        ids: Vec::new(),
                        covered: self.covered(),
                    })
                }
            }
        }
    }

    /// For a piano roll no longer shown: the notes edited while selected make room now.
    pub fn settle_on_hide(&mut self) -> Option<Action> {
        self.settle_pending = false;
        let settling = self.settling.take()?;
        (self.notes_replace && !settling.ids.is_empty()).then(|| settling.make_room())
    }

    /// `note.add` for `notes`, under the rule for stacked notes.
    pub(super) fn add_action(&self, clip: &PianoClip, notes: &[Note]) -> Action {
        let mut params = add_params(clip, notes);
        self.replacing_now(&mut params);
        Action::new("note.add", params)
    }

    /// The notes at `replaced` are gone (a command placed notes over them): the selection stays on
    /// the same notes as the indices close up.
    pub fn notes_replaced(&mut self, replaced: &[usize]) {
        let moved = |index: usize| index - replaced.partition_point(|r| *r < index);
        self.selected = after_replaced(&self.selected, replaced);
        self.span_notes_replaced(replaced);
        self.click_added = self.click_added.map(moved);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selected_key_mixes_keep_both_alphas() {
        let opaque = mix(Color32::from_rgb(200, 0, 0), Color32::from_rgb(0, 0, 200), 0.5);
        assert_eq!(opaque, Color32::from_rgb(100, 0, 100));
        // A translucent key stays translucent.
        let clear = Color32::from_rgba_unmultiplied(255, 255, 255, 0);
        let mixed = mix(clear, Color32::from_rgb(0, 0, 200), 0.5);
        assert_eq!(mixed.a(), 128, "{mixed:?}");
        // A faint color adds only what it shows: a nearly clear red barely tints white, which
        // stays opaque.
        let faint = mix(Color32::WHITE, Color32::from_rgba_unmultiplied(255, 0, 0, 10), 0.5);
        let [r, g, _, a] = faint.to_srgba_unmultiplied();
        assert!(a == 255 && r == 255 && g > 245, "{faint:?}");
    }
}
