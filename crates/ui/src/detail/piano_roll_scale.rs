// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The piano roll's scale (`docs/spec/ui-clip-editor.md` › Scale and key, › Zoom and scroll ›
//! Fold): the toolbar's Scale menu, the rows and key-column marks of the keys in the clip's scale,
//! and folding the rows to the keys that have notes or to the scale's keys.
//!
//! Folding is window state, like the ghost menu's choice: the rows the grid shows are a list of
//! keys ([`KeyRows`]), and every place that turns a height into a key or a key into a height goes
//! through it, so a folded view draws, hits and adds notes on the rows it shows.

use egui::{Id, Pos2, Rect, Sense, Ui, Vec2};
use suhina_engine::model::Scale;

use crate::detail::piano_roll::PianoClip;
use crate::interaction::key_name::key_name;

/// Which key rows the piano roll shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fold {
    /// Every key, 0 to 127.
    #[default]
    Off,
    /// Only the keys that have notes (every key while the clip has none).
    Notes,
    /// Only the keys in the clip's scale, and any key that has a note, so no note is hidden
    /// (every key while the clip has no scale).
    Scale,
}

/// The key rows the grid shows, from the top: every key, or the keys a fold leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRows {
    /// The shown keys from the highest down; the first `len` are used.
    keys: [u8; 128],
    len: usize,
    /// The row of each key, from the top, or [`HIDDEN`] for a key the fold hides.
    row: [u8; 128],
}

const HIDDEN: u8 = u8::MAX;

impl Default for KeyRows {
    fn default() -> Self {
        let mut rows = Self { keys: [0; 128], len: 128, row: [HIDDEN; 128] };
        for (row, key) in (0..=127u8).rev().enumerate() {
            if let (Some(slot), Some(at)) = (rows.keys.get_mut(row), rows.row.get_mut(usize::from(key))) {
                *slot = key;
                *at = row as u8;
            }
        }
        rows
    }
}

impl KeyRows {
    /// The rows of the keys `shown` keeps, highest first; every key when it keeps none.
    pub fn of(shown: impl Fn(u8) -> bool) -> Self {
        let rows = Self::only(shown);
        if rows.len == 0 { Self::default() } else { rows }
    }

    /// The rows of the keys `shown` keeps, highest first; none when it keeps none.
    pub fn only(shown: impl Fn(u8) -> bool) -> Self {
        let mut rows = Self { keys: [0; 128], len: 0, row: [HIDDEN; 128] };
        for key in (0..=127u8).rev() {
            if shown(key)
                && let (Some(slot), Some(row)) = (rows.keys.get_mut(rows.len), rows.row.get_mut(usize::from(key)))
            {
                *slot = key;
                *row = rows.len as u8;
                rows.len += 1;
            }
        }
        rows
    }

    /// How many rows there are.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether there are none (an empty fold falls back to every key; a drum kit with no
    /// populated pad has no rows).
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether some keys are folded away.
    pub fn folded(&self) -> bool {
        self.len < 128
    }

    /// The row of `key`, from the top; `None` when the fold hides it.
    pub fn row_of(&self, key: u8) -> Option<usize> {
        self.row.get(usize::from(key)).filter(|r| **r != HIDDEN).map(|r| usize::from(*r))
    }

    /// The key in row `row`, from the top.
    pub fn key_of(&self, row: usize) -> Option<u8> {
        (row < self.len).then(|| self.keys.get(row).copied()).flatten()
    }

    /// Whether `key` has a row.
    pub fn shows(&self, key: u8) -> bool {
        self.row_of(key).is_some()
    }

    /// The semitones a vertical drag of `rows_up` rows moves a note on `key` by: it steps through
    /// the shown rows, stopping at the top and the bottom one. A note on a hidden key steps first
    /// to the nearest shown key in the move's direction, then through the rows from there; with no
    /// shown key in that direction it stays on its key. Unfolded, a row is a semitone.
    pub fn semitones(&self, key: u8, rows_up: i32) -> i32 {
        if rows_up == 0 || !self.folded() {
            return rows_up;
        }
        if let Some(row) = self.row_of(key) {
            let last = self.len.saturating_sub(1) as i64;
            let target = (row as i64 - i64::from(rows_up)).clamp(0, last);
            return self.key_of(target as usize).map_or(0, |to| i32::from(to) - i32::from(key));
        }
        if self.len == 0 {
            return 0;
        }
        let shown = self.keys.iter().take(self.len).copied();
        let first = if rows_up > 0 { shown.filter(|k| *k > key).min() } else { shown.filter(|k| *k < key).max() };
        let Some(first) = first else { return 0 };
        let Some(row) = self.row_of(first) else { return 0 };
        let remaining = i64::from(rows_up) - i64::from(rows_up.signum());
        let last = self.len as i64 - 1;
        let target = (row as i64 - remaining).clamp(0, last) as usize;
        let to = self.key_of(target).unwrap_or(first);
        i32::from(to) - i32::from(key)
    }

    /// The row the middle of `low` to `high` falls in, for centring the view on the notes; the row
    /// nearest each when a key is hidden.
    pub fn middle_row(&self, low: u8, high: u8) -> f32 {
        let near = |key: u8| -> f32 {
            (0..=127u8)
                .flat_map(|d| [key.checked_sub(d), key.checked_add(d).filter(|k| *k <= 127)])
                .flatten()
                .find_map(|k| self.row_of(k))
                .unwrap_or(0) as f32
        };
        (near(low) + near(high)) / 2.0
    }
}

/// The rows `clip` shows with `fold`: a drum kit's populated pads alone, or the keyboard's keys
/// folded to notes or the clip's scale.
pub fn rows(clip: &PianoClip, fold: Fold) -> KeyRows {
    let mut has_note = [false; 128];
    for note in &clip.notes {
        if let Some(slot) = has_note.get_mut(usize::from(note.key)) {
            *slot = true;
        }
    }
    let noted = |key: u8| has_note.get(usize::from(key)).copied().unwrap_or(false);
    if clip.drum_rows.is_some() {
        let pad = |key: u8| clip.drum_row_label(key).is_some();
        let kept = match (fold, clip.scale) {
            (Fold::Notes, _) => KeyRows::only(|key| pad(key) && noted(key)),
            (Fold::Scale, Some(scale)) => KeyRows::only(|key| pad(key) && (scale.contains(key) || noted(key))),
            (Fold::Off, _) | (Fold::Scale, None) => KeyRows::only(pad),
        };
        return if kept.is_empty() { KeyRows::only(pad) } else { kept };
    }
    match (fold, clip.scale) {
        (Fold::Notes, _) => KeyRows::of(noted),
        (Fold::Scale, Some(scale)) => KeyRows::of(|key| scale.contains(key) || noted(key)),
        (Fold::Off, _) | (Fold::Scale, None) => KeyRows::default(),
    }
}

/// The plain rows' own fills, read once for a frame: the `background-color` of `piano-row` (the
/// lighter row) and of `piano-row-black` (the darker one, the color a scale's rows are tinted
/// from).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowBase {
    pub light: egui::Color32,
    pub dark: egui::Color32,
}

impl RowBase {
    /// The fills the sheet gives the plain rows.
    pub(crate) fn look() -> Self {
        Self {
            light: crate::kit::element::PIANO_ROW.look().background(),
            dark: crate::kit::element::PIANO_ROW_BLACK.look().background(),
        }
    }
}

/// How a key row is filled: with a scale, every row dark and the keys in it tinted with the
/// clip's `color` (a little, [`SCALE_TINT`]; the root more, [`ROOT_TINT`]); without one, white
/// keys lighter than black keys.
pub(crate) fn row_fill(
    scale: Option<Scale>,
    key: u8,
    black: bool,
    color: egui::Color32,
    base: RowBase,
) -> egui::Color32 {
    let tinted = |amount: f32| base.dark.lerp_to_gamma(color.to_opaque(), amount);
    match scale {
        Some(scale) if scale.contains(key) && key % 12 == scale.root() => tinted(ROOT_TINT),
        Some(scale) if scale.contains(key) => tinted(SCALE_TINT),
        Some(_) => dark_row(base),
        None if black => dark_row(base),
        None => light_row(base),
    }
}

/// How much of the clip's color a row in the clip's scale takes, and its root's row.
const SCALE_TINT: f32 = 0.08;
const ROOT_TINT: f32 = 0.14;

/// The lighter plain row. Under an authored surface it paints nothing: the region already painted
/// that surface, and painting it again would stack its alpha; else it is the panel color.
fn light_row(base: RowBase) -> egui::Color32 {
    if crate::kit::style_class::has_surface() { egui::Color32::TRANSPARENT } else { base.light }
}

/// The darker plain row: the window color; under an authored surface, that surface pulled toward
/// the window color (black, then white, where that leaves it as it is), painted over it so it reads
/// darker than the light row, which paints nothing.
fn dark_row(base: RowBase) -> egui::Color32 {
    if !crate::kit::style_class::has_surface() {
        return base.dark;
    }
    let surface = crate::kit::style_class::surface_or(base.dark);
    [base.dark, egui::Color32::BLACK, egui::Color32::WHITE]
        .into_iter()
        .map(|toward| surface.lerp_to_gamma(toward, 0.5))
        .find(|row| *row != egui::Color32::TRANSPARENT && *row != surface)
        .unwrap_or(surface)
}

/// The 2 px mark at the right of the key column on a key in the scale (the root's brighter).
pub(crate) fn key_mark(painter: &egui::Painter, scale: Option<Scale>, key: u8, row: Rect, color: egui::Color32) {
    if !scale.is_some_and(|s| s.contains(key)) {
        return;
    }
    let mark = Rect::from_min_max(Pos2::new(row.right() - 2.0, row.top()), row.max);
    painter.rect_filled(mark, 0.0, color);
}

/// Labels the key column's rows in view for readers and tests ("Key C3 in scale", "Key C#3"),
/// while the clip has a scale or the rows are folded. The labels sense nothing, so a press there
/// still plays the key.
pub(crate) fn key_readers(
    ui: &Ui,
    keys: Rect,
    clip: &PianoClip,
    rows: &KeyRows,
    y_of: impl Fn(u8) -> f32,
    height: f32,
) {
    if clip.scale.is_none() && !rows.folded() && clip.drum_rows.is_none() {
        return;
    }
    for row in 0..rows.len() {
        let Some(key) = rows.key_of(row) else { continue };
        let top = y_of(key);
        let rect = Rect::from_min_size(Pos2::new(keys.left(), top), Vec2::new(keys.width(), height)).intersect(keys);
        if !rect.is_positive() {
            continue;
        }
        let drum_name = clip.drum_row_label(key);
        let label = match drum_name {
            Some(name) => format!("Key {name}"),
            None => match clip.scale {
                Some(scale) if scale.contains(key) => format!("Key {} in scale", key_name(key)),
                _ => format!("Key {}", key_name(key)),
            },
        };
        let response = ui.interact(rect, Id::unique(("piano-roll-key-row", key)), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, &label));
        if let Some(name) = drum_name {
            let _ = response.on_hover_text(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::theme;
    use suhina_engine::model::ScaleMode;

    fn scale(root: u8, mode: ScaleMode) -> Scale {
        Scale::new(root, mode).unwrap()
    }

    #[test]
    fn unfolded_rows_are_every_key_one_semitone_each() {
        let rows = KeyRows::default();
        assert_eq!(rows.len(), 128);
        assert!(!rows.folded());
        assert_eq!(rows.row_of(127), Some(0));
        assert_eq!(rows.row_of(0), Some(127));
        assert_eq!(rows.key_of(67), Some(60));
        assert_eq!(rows.key_of(128), None);
        assert_eq!(rows.semitones(60, 5), 5, "a row is a semitone");
    }

    #[test]
    fn a_fold_keeps_the_chosen_keys_in_order_and_maps_both_ways() {
        let rows = KeyRows::of(|k| [36, 40, 43, 60].contains(&k));
        assert_eq!(rows.len(), 4);
        assert!(rows.folded());
        assert_eq!((0..4).map(|r| rows.key_of(r)).collect::<Vec<_>>(), [Some(60), Some(43), Some(40), Some(36)]);
        for key in [36, 40, 43, 60] {
            assert_eq!(rows.row_of(key).and_then(|r| rows.key_of(r)), Some(key));
        }
        assert_eq!(rows.row_of(41), None);
        assert!(!rows.shows(61));
        // A drag steps through the rows, and stops at the ends.
        assert_eq!(rows.semitones(40, 1), 3, "40 up one row is 43");
        assert_eq!(rows.semitones(40, 2), 20, "two rows is 60");
        assert_eq!(rows.semitones(40, 9), 20, "never past the top row");
        assert_eq!(rows.semitones(40, -9), -4, "never past the bottom row");
        assert_eq!(rows.middle_row(36, 60), 1.5);
    }

    #[test]
    fn an_empty_fold_shows_every_key() {
        assert_eq!(KeyRows::of(|_| false).len(), 128);
        assert!(KeyRows::only(|_| false).is_empty());
        assert_eq!(KeyRows::only(|_| false).len(), 0);
    }

    #[test]
    fn row_colors_follow_the_scale() {
        let c = Some(scale(0, ScaleMode::Major));
        let red = egui::Color32::from_rgb(220, 40, 40);
        let dark = theme::studio("window-background");
        let base = RowBase { light: theme::studio("panel-background"), dark };
        let (root, inside) = (row_fill(c, 60, false, red, base), row_fill(c, 62, false, red, base));
        assert_eq!(root, dark.lerp_to_gamma(red, ROOT_TINT), "the root, the clip's color a little more");
        assert_eq!(inside, dark.lerp_to_gamma(red, SCALE_TINT), "in the scale, a little of the clip's color");
        assert_ne!(root, inside, "the root stands out");
        assert_eq!(row_fill(c, 61, true, red, base), dark, "outside it");
        assert_eq!(row_fill(c, 61, false, red, base), dark, "white or black alike");
        assert_eq!(row_fill(None, 61, true, red, base), theme::studio("window-background"));
        assert_eq!(row_fill(None, 60, false, red, base), theme::studio("panel-background"));
    }

    #[test]
    fn plain_rows_stay_distinct_under_an_authored_surface() {
        let surface = egui::Color32::from_rgba_unmultiplied(20, 30, 40, 100);
        let base = RowBase { light: theme::studio("panel-background"), dark: theme::studio("window-background") };
        crate::kit::style_class::with_surface(surface, || {
            let (white, black) = (
                row_fill(None, 60, false, egui::Color32::RED, base),
                row_fill(None, 61, true, egui::Color32::RED, base),
            );
            assert_eq!(white, egui::Color32::TRANSPARENT, "the light row paints nothing over the surface");
            assert_ne!(white, black, "the dark row is a tint");
            assert_eq!(
                row_fill(Some(scale(0, ScaleMode::Major)), 61, true, egui::Color32::RED, base),
                black,
                "outside a scale too"
            );
        });
    }

    /// `top` painted over `under`, both premultiplied: what the screen shows.
    fn over(top: egui::Color32, under: egui::Color32) -> egui::Color32 {
        let (top, under) = (top.to_array(), under.to_array());
        let keep = 255 - u32::from(top[3]);
        let mix =
            |channel: usize| (u32::from(top[channel]) + (u32::from(under[channel]) * keep + 127) / 255).min(255) as u8;
        egui::Color32::from_rgba_premultiplied(mix(0), mix(1), mix(2), mix(3))
    }

    #[test]
    fn plain_rows_look_different_on_any_surface() {
        let opaque_window = theme::studio("window-background").to_opaque();
        let base = RowBase { light: theme::studio("panel-background"), dark: theme::studio("window-background") };
        let surfaces = [
            theme::studio("window-background"),
            opaque_window,
            egui::Color32::BLACK,
            egui::Color32::WHITE,
            egui::Color32::TRANSPARENT,
            egui::Color32::from_rgba_unmultiplied(20, 30, 40, 100),
        ];
        for surface in surfaces {
            crate::kit::style_class::with_surface(surface, || {
                // The region paints the surface, then each row paints its fill over it.
                let white = over(row_fill(None, 60, false, egui::Color32::RED, base), surface);
                let black = over(row_fill(None, 61, true, egui::Color32::RED, base), surface);
                assert_ne!(white, black, "surface {surface:?}");
            });
        }
    }
}
