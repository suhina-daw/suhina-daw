// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Experimental: the audio editor's Notes tab. The notes found in the struck chords of the clip's
//! file lie on the piano roll's key rows, over the editor's own ruler, each chord from its own
//! strike: a note dragged up or down is moved by semitones (Alt: freely), its right end dragged
//! makes it shorter, a double-click silences it or brings it back, and a double-click on an
//! empty row says a note sounds on that key too. The view only pushes commands
//! (`clip.findNotes`, `clip.takeNotes`, `clip.setNote`, `clip.clearNotes`).

use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::json;
use suhina_engine::model::ContentId;
use suhina_session::{AudioChord, AudioNote, NoteEdits, NoteSearchView, SearchPhase};

use super::{
    AudioClip, AudioEditorState, HEADER_HEIGHT, MAX_COLUMNS, beat_at, grid_lines, presses, round_beat, seconds_at,
    snap, with_address,
};
use crate::arrangement::timeline::AudioView;
use crate::detail::piano_roll_scale::{RowBase, row_fill};
use crate::interaction::key_name::key_name;
use crate::kit::element::{caption_ink, hint_ink, title_ink};
use crate::kit::theme;
use crate::kit::waveform;
use crate::kit::widgets::{self, Action};

/// The fewest key rows on show, and the rows kept free above and below the notes.
const LEAST_ROWS: u8 = 13;
const ROOM: u8 = 2;
/// The rows shown while the clip has no notes: C2 to C3.
const EMPTY_ROWS: (u8, u8) = (48, 60);
/// The longest range a search is asked for, in seconds, and the shortest.
const LONGEST: f64 = suhina_session::MAX_NOTE_SEARCH_SECONDS;
const SHORTEST: f64 = 0.1;
/// How wide the part of a note's right end is that a drag makes it shorter by, in points.
const END_GRIP: f32 = 6.0;
/// How far a note is moved, in semitones.
const FURTHEST: f64 = 24.0;
/// The most the waveform strip over the rows takes of the tab's height, in points.
pub(super) const WAVE_HEIGHT: f32 = 44.0;
/// The frames a search asked for is waited for before it is given up as refused.
const PATIENCE: u8 = 4;

/// The found notes of the clip on show, as the project has them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClipNotes {
    /// The content the clip plays, which a note search names.
    pub content: Option<ContentId>,
    pub edits: Option<NoteEdits>,
}

/// What the Notes tab keeps between frames.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NotesState {
    /// The tab is on show.
    pub(super) open: bool,
    drag: Option<Drag>,
    /// A search this view asked for, whose notes it takes when they are ready.
    waiting: Option<Waiting>,
    /// The search whose notes this view asked to have put on the clip in the frame before.
    taken: Option<u64>,
    /// Why the tab's last step on a clip's content did nothing, until its next one.
    said: Option<(Option<ContentId>, &'static str)>,
}

/// What the tab says where a step of its own did nothing.
const TOO_SHORT: &str = "Nothing to search: select at least a tenth of a second";
const NOT_STARTED: &str = "The search did not start: the status bar says why";
const NOT_TAKEN: &str = "The found notes were not put on the clip: the status bar says why";

/// A note being dragged: its chord and its key in the file, what it was at and is at now
/// (semitones, or for its end the seconds it sounds), and where the pointer took it (down the
/// rows, or for its end along the time).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    chord: usize,
    key: u8,
    end: bool,
    from: f64,
    to: f64,
    press: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Waiting {
    /// The content the search was asked for.
    content: Option<ContentId>,
    /// The search on show when this one was asked for: not the one waited for.
    after: Option<u64>,
    frames: u8,
}

/// What the editor's frame hands the tab: where it draws and the editor's time axis.
pub(super) struct Frame<'a> {
    /// The strip under the ruler that shows the file's waveform, its color and its samples.
    pub wave: Rect,
    pub wave_ink: Color32,
    pub peaks: &'a waveform::Peaks,
    /// The key rows, under the strip to the editor's bottom.
    pub rows: Rect,
    pub header: Rect,
    pub tabs_right: f32,
    pub clip: &'a AudioClip,
    /// The clip's view, read back from seconds.
    pub inverse: &'a AudioView,
    /// The file's length in seconds.
    pub duration: f64,
    /// Where playback starts next and where it is, in content beats.
    pub start_marker: Option<f64>,
    pub playhead: Option<f64>,
    pub visible: (f64, f64),
    pub step: f64,
    pub free: bool,
    pub panel: Color32,
    pub search: Option<&'a NoteSearchView>,
    pub x_of: &'a dyn Fn(f64) -> f32,
    pub beat_at_x: &'a dyn Fn(f32) -> f64,
}

/// A black key's row.
fn black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

/// The key rows on show, lowest and highest: the notes where they are found and where they are
/// moved to, with room around them.
fn shown_keys(edits: Option<&NoteEdits>, drag: Option<Drag>) -> (u8, u8) {
    let chords = edits.into_iter().flat_map(|edits| edits.chords.iter().enumerate());
    let pitches = chords.flat_map(|(index, chord)| chord.notes.iter().map(move |note| (index, note))).flat_map(
        |(index, note)| {
            let held = drag.filter(|d| !d.end && d.chord == index && d.key == note.key);
            [f64::from(note.key), f64::from(note.key) + held.map_or(note.semitones, |d| d.to)]
        },
    );
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for pitch in pitches {
        (low, high) = (low.min(pitch), high.max(pitch));
    }
    if !(low.is_finite() && high.is_finite()) {
        return EMPTY_ROWS;
    }
    let mut low = (low.floor().clamp(0.0, 127.0) as u8).saturating_sub(ROOM);
    let mut high = (high.ceil().clamp(0.0, 127.0) as u8).saturating_add(ROOM).min(127);
    while high - low + 1 < LEAST_ROWS {
        (low, high) = (low.saturating_sub(1), high.saturating_add(1).min(127));
    }
    (low, high)
}

/// A note's name as its bar shows it: the key it sounds on now, and the cents it is off it.
fn pitch_name(pitch: f64) -> String {
    let key = pitch.round().clamp(0.0, 127.0);
    let cents = ((pitch - key) * 100.0).round() as i32;
    let name = key_name(key as u8);
    if cents == 0 { name } else { format!("{name} {cents:+}") }
}

/// The range Find notes looks in, in file seconds: the time selection, else what the clip plays
/// of its file.
fn search_range(f: &Frame<'_>, span: Option<(f64, f64)>) -> Option<(f64, f64)> {
    let view = &f.clip.view;
    let (from, to) = span.unwrap_or_else(|| super::played(view, f.clip.length));
    let (start, end) = (seconds_at(view, from), seconds_at(view, to));
    let start = start.max(0.0);
    let end = end.min(f.duration).min(start + LONGEST);
    (start.is_finite() && end - start >= SHORTEST).then_some((start, end))
}

/// One of the tab's own tools at the header's right end, in the editor's tab look. Its response.
fn tool(ui: &Ui, painter: &egui::Painter, cell: Rect, index: usize, text: &str, name: &str) -> egui::Response {
    let response = widgets::button_area(ui, cell, egui::Id::unique(("audio-editor-note-tool", index)), name);
    let id = format!("note-tool-{index}");
    let look = widgets::lit_toggle_words(
        ui,
        &response,
        crate::kit::element::EDITOR_TAB.id(&id),
        &[crate::kit::element::Checked],
        false,
        "switch",
    );
    let (fill, color) = look.colors();
    look.el.paint_with(painter, cell, crate::kit::element::Native { radius: 2.0, fill });
    drop(look);
    widgets::text_in(painter, cell, Align2::CENTER_CENTER, text, theme::ui_font(theme::TEXT_SMALL), color);
    response
}

/// Draws the tab in `f.rows` and its tools in the header; the edits go to `actions`.
pub(super) fn show(
    ui: &mut Ui,
    painter: &egui::Painter,
    f: Frame<'_>,
    state: &mut AudioEditorState,
    actions: &mut Vec<Action>,
) {
    let clip = f.clip;
    let address = &clip.address;
    let key = address.to_string();
    let edits = clip.notes.edits.as_ref();
    let content = clip.notes.content;
    let search = f.search.filter(|s| Some(s.content) == content);
    let running = search.is_some_and(|s| s.phase == SearchPhase::Running);

    // Notes asked for in the frame before that are still not on the clip were refused.
    if let Some(job) = state.notes.taken.take()
        && edits.is_none()
        && search.is_some_and(|s| s.job == job && s.phase == SearchPhase::Ready)
    {
        state.notes.said = Some((content, NOT_TAKEN));
    }
    // Another clip came on show: what was waited for and said belongs to the one before.
    state.notes.waiting = state.notes.waiting.filter(|waiting| waiting.content == content);
    state.notes.said = state.notes.said.filter(|said| said.0 == content);
    // A search this view asked for: taken when ready, forgotten when it failed or never began.
    if let Some(waiting) = state.notes.waiting {
        match search.filter(|s| Some(s.job) != waiting.after) {
            Some(s) if s.phase == SearchPhase::Ready => {
                actions.push(Action::new("clip.takeNotes", address.clone()));
                state.notes.waiting = None;
                state.notes.taken = Some(s.job);
            }
            Some(s) if s.phase == SearchPhase::Running => {}
            Some(_) => state.notes.waiting = None,
            None if waiting.frames >= PATIENCE => {
                state.notes.waiting = None;
                state.notes.said = Some((content, NOT_STARTED));
            }
            None => {
                state.notes.waiting = Some(Waiting { frames: waiting.frames + 1, ..waiting });
                ui.ctx().request_repaint();
            }
        }
    }
    if running {
        ui.ctx().request_repaint();
    }
    let after = search.map(|s| s.job);

    // The rows: every key from the lowest shown to the highest, the lowest at the bottom.
    let (low, high) = shown_keys(edits, state.notes.drag);
    let count = f32::from(high - low) + 1.0;
    let height = (f.rows.height() / count).max(1.0);
    let top_of = |pitch: f64| f.rows.bottom() - ((pitch - f64::from(low) + 1.0) as f32) * height;
    let base = RowBase::look();
    for row_key in low..=high {
        let top = top_of(f64::from(row_key));
        let row = Rect::from_min_size(Pos2::new(f.rows.left(), top), Vec2::new(f.rows.width(), height));
        painter.rect_filled(row, 0.0, row_fill(None, row_key, black(row_key), clip.color, base));
        if row_key % 12 == 0 {
            let line = theme::hairline(hint_ink().gamma_multiply(0.5));
            painter.line_segment([row.left_bottom(), row.right_bottom()], line);
        }
    }
    grid_lines(&painter.with_clip_rect(f.rows), f.rows, clip.bar_beats, &f.x_of, f.visible, f.step, f.panel);

    // The file's sound along the top, as the Sample tab draws it: where a chord is struck is seen.
    let count = (f.wave.width().ceil() as usize).min(MAX_COLUMNS);
    let columns: Vec<waveform::Column> = (0..count)
        .map(|i| {
            let x = f.wave.left() + i as f32;
            let (a, b) = (seconds_at(&clip.view, (f.beat_at_x)(x)), seconds_at(&clip.view, (f.beat_at_x)(x + 1.0)));
            waveform::Column { x: x + 0.5, from: a.min(b), to: a.max(b), gain: 1.0 }
        })
        .collect();
    let shape = waveform::geometry(f.peaks, f.wave.shrink2(Vec2::new(0.0, 2.0)), &columns, waveform::scale(ui.ctx()));
    waveform::paint(&painter.with_clip_rect(f.wave), &shape, waveform::Colors::from(f.wave_ink));
    painter
        .line_segment([f.wave.left_bottom(), f.wave.right_bottom()], theme::hairline(hint_ink().gamma_multiply(0.5)));

    // The strip and the rows take a drag, which paints the time selection a search looks in; a
    // row takes a double-click, which says a note sounds on its key as well.
    let whole = f.wave.union(f.rows);
    let rows = ui.interact(whole, egui::Id::unique(("audio-editor-notes", &key)), Sense::click_and_drag());
    rows.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, "Chord notes"));
    if rows.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = ui.input(|i| i.pointer.press_origin())
    {
        state.painting = Some(snap((f.beat_at_x)(p.x), f.step, f.free));
    }
    if rows.dragged_by(egui::PointerButton::Primary)
        && let (Some(from), Some(p)) = (state.painting, rows.interact_pointer_pos())
    {
        let to = snap((f.beat_at_x)(p.x), f.step, f.free);
        state.span = (to != from).then_some((from.min(to), from.max(to)));
    }
    if rows.drag_stopped() {
        state.painting = None;
    }
    if rows.clicked() && !rows.double_clicked() {
        state.span = None;
        // As on the Sample tab, an arrangement clip's play start moves to the click, on the grid
        // (Alt: free); a double-click's second press moves nothing again.
        let start = rows
            .interact_pointer_pos()
            .filter(|_| !clip.endless && presses(&rows) == 1)
            .and_then(|p| clip.arrangement_beat(snap((f.beat_at_x)(p.x), f.step, f.free)))
            .map(|at| Action::new("transport.setStart", json!({ "beats": round_beat(at) })));
        actions.extend(start);
    }
    if rows.double_clicked()
        && let (Some(edits), Some(p)) = (edits, rows.interact_pointer_pos())
        && !running
        && f.rows.contains(p)
    {
        // The chord struck last before the pointer takes the note.
        let at = seconds_at(&clip.view, (f.beat_at_x)(p.x));
        let row = ((f.rows.bottom() - p.y) / height).floor();
        let added = (f32::from(low) + row).clamp(0.0, 127.0) as u8;
        if let Some(chord) = edits.chords.iter().rfind(|chord| chord.start <= at).or(edits.chords.first()) {
            let mut keys: Vec<u8> = chord.notes.iter().map(|n| n.key).collect();
            if !keys.contains(&added) && keys.len() < suhina_session::MAX_CHORD_NOTES {
                keys.push(added);
                keys.sort_unstable();
                let range = (chord.start, chord.end);
                state.notes.waiting = Some(find(actions, address, (content, after), range, Some(keys)));
                state.notes.said = None;
            }
        }
    }
    if let Some((from, to)) = state.span {
        let band = Rect::from_x_y_ranges((f.x_of)(from)..=(f.x_of)(to), whole.y_range()).intersect(whole);
        painter.rect_filled(band, 0.0, title_ink().gamma_multiply(0.1));
    }

    // Each chord's notes from its strike for as long as they sound, on the row of the key they
    // are moved to; where a note was found, and how long, stays as an outline. A line marks
    // each strike and the end of the last chord.
    let beat_of = |seconds: f64| beat_at(f.inverse, seconds);
    let mut bars: Vec<Rect> = Vec::new();
    // The note under the pointer or held, said in words beside it: its rows are often too low
    // for its name.
    let mut said: Option<(Pos2, String)> = None;
    let chords = edits.map_or(&[][..], |edits| edits.chords.as_slice());
    let clipped = painter.with_clip_rect(f.rows);
    let alt = ui.input(|i| i.modifiers.alt);
    for (index, chord) in chords.iter().enumerate() {
        let ends = chords.len() == index + 1;
        for seconds in [Some(chord.start), ends.then_some(chord.end)].into_iter().flatten() {
            let x = (f.x_of)(beat_of(seconds)).round() + 0.5;
            let line = Stroke::new(1.0, caption_ink().gamma_multiply(0.7));
            painter.with_clip_rect(whole).vline(x, whole.y_range(), line);
        }
        // What a screen reader and a test call a note of this chord.
        let said_chord = if index == 0 { String::new() } else { format!(", chord {}", index + 1) };
        for note in &chord.notes {
            let held = state.notes.drag.filter(|d| d.chord == index && d.key == note.key);
            let (moving, ending) = (held.filter(|d| !d.end), held.filter(|d| d.end));
            let left = (f.x_of)(beat_of(chord.start));
            let right_at = |seconds: f64| (f.x_of)(beat_of(chord.start + seconds.max(0.05))).max(left + 8.0);
            let sounds = ending.map_or(note.sounds(), |d| d.to);
            let bar_at = |pitch: f64, seconds: f64| {
                let (top, right) = (top_of(pitch), right_at(seconds));
                Rect::from_min_max(Pos2::new(left, top + 0.5), Pos2::new(right, top + height - 0.5))
            };
            let found = bar_at(f64::from(note.key), note.seconds);
            let name = key_name(note.key);
            // It is taken where it lay in the frame before; drawn where the drag has it now.
            let lay = bar_at(f64::from(note.key) + moving.map_or(note.semitones, |d| d.to), sounds);
            let response = ui.interact(
                lay.intersect(f.rows),
                egui::Id::unique(("audio-editor-note", &key, index, note.key)),
                Sense::click_and_drag(),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Unknown, true, format!("Chord note {name}{said_chord}"))
            });
            // Its right end, over the note: a drag along the time makes it shorter.
            let grip = Rect::from_min_max(Pos2::new((lay.right() - END_GRIP).max(lay.left()), lay.top()), lay.max);
            let end = ui.interact(
                grip.intersect(f.rows),
                egui::Id::unique(("audio-editor-note-end", &key, index, note.key)),
                Sense::drag(),
            );
            end.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Unknown, true, format!("End of chord note {name}{said_chord}"))
            });
            let set = |own: serde_json::Value| {
                let mut params = with_address(address, own);
                (params["chord"], params["key"]) = (json!(index), json!(note.key));
                Action::new("clip.setNote", params)
            };
            let taken =
                |end: bool, from: f64, press: f32| Drag { chord: index, key: note.key, end, from, to: from, press };
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = ui.input(|i| i.pointer.press_origin())
            {
                state.notes.drag = Some(taken(false, note.semitones, p.y));
            }
            if end.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = ui.input(|i| i.pointer.press_origin())
            {
                state.notes.drag = Some(taken(true, note.sounds(), p.x));
            }
            // The frame the button is let go on moves it too: a quick drag has no other.
            if let Some(mut drag) = moving
                && (response.dragged_by(egui::PointerButton::Primary) || response.drag_stopped())
                && let Some(p) = response.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.latest_pos()))
            {
                let moved = drag.from - f64::from((p.y - drag.press) / height);
                let moved = if alt { (moved * 100.0).round() / 100.0 } else { moved.round() };
                let (lowest, highest) = (-f64::from(note.key), 127.0 - f64::from(note.key));
                drag.to = moved.clamp(-FURTHEST, FURTHEST).clamp(lowest, highest);
                state.notes.drag = Some(drag);
            }
            if let Some(mut drag) = ending
                && (end.dragged_by(egui::PointerButton::Primary) || end.drag_stopped())
                && let Some(p) = end.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.latest_pos()))
            {
                // The end follows the pointer from where it was taken, on the grid (Alt: free),
                // no shorter than a note may be and no longer than it was found.
                let was = (f.x_of)(beat_of(chord.start + drag.from));
                let beat = snap((f.beat_at_x)(was + p.x - drag.press), f.step, f.free || alt);
                let seconds = seconds_at(&clip.view, beat) - chord.start;
                drag.to = seconds.clamp(suhina_session::MIN_NOTE_LENGTH.min(note.seconds), note.seconds);
                state.notes.drag = Some(drag);
            }
            let dragged = state.notes.drag.filter(|d| d.chord == index && d.key == note.key);
            let semitones = dragged.filter(|d| !d.end).map_or(note.semitones, |d| d.to);
            let sounds = dragged.filter(|d| d.end).map_or(note.sounds(), |d| d.to);
            let bar = bar_at(f64::from(note.key) + semitones, sounds);
            bars.push(bar);
            if (response.drag_stopped() || end.drag_stopped())
                && let Some(drag) = state.notes.drag.take().filter(|d| d.chord == index && d.key == note.key)
                && drag.to != drag.from
            {
                actions.push(set(if drag.end {
                    json!({ "length": drag.to })
                } else {
                    json!({ "semitones": drag.to })
                }));
            }
            if response.double_clicked() {
                actions.push(set(json!({ "gain": if note.gain == 0.0 { 1.0 } else { 0.0 } })));
            }
            let at_end = end.hovered() || dragged.is_some_and(|d| d.end);
            if at_end {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            } else if response.hovered() || dragged.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            egui::Popup::context_menu(&response)
                .layout(egui::Layout::top_down_justified(egui::Align::Min))
                .style(egui::containers::menu::menu_style)
                .show(|ui| {
                    let at = Menu { address, index, chord, running, content, after };
                    if let Some(waiting) = note_menu(ui, note, &at, actions) {
                        state.notes.waiting = Some(waiting);
                        state.notes.said = None;
                    }
                });

            let lit = response.hovered() || end.hovered() || dragged.is_some();
            let ink = if lit { title_ink() } else { clip.color };
            if lit {
                let mut words = name.clone();
                if semitones != 0.0 {
                    words = format!("{words} to {} ({semitones:+} st)", pitch_name(f64::from(note.key) + semitones));
                }
                if sounds < note.seconds {
                    words = format!("{words}, {sounds:.2} s of {:.2}", note.seconds);
                }
                if note.gain == 0.0 {
                    words.push_str(", silent");
                }
                let x = ui.input(|i| i.pointer.latest_pos()).map_or(bar.left(), |p| p.x);
                said = Some((Pos2::new(x, bar.top()), words));
            }
            if semitones != 0.0 {
                clipped.rect_stroke(found, 2.0, Stroke::new(1.0, hint_ink()), egui::StrokeKind::Inside);
                let x = left + 3.0;
                clipped.line_segment(
                    [Pos2::new(x, found.center().y), Pos2::new(x, bar.center().y)],
                    Stroke::new(1.0, hint_ink()),
                );
            } else if sounds < note.seconds {
                // As long as it was found, behind the note as it is now.
                clipped.rect_stroke(found, 2.0, Stroke::new(1.0, hint_ink()), egui::StrokeKind::Inside);
            }
            // A silent note is its outline alone; a quieter one is paler.
            let fill = clip.color.gamma_multiply((0.45 + 0.55 * note.gain.min(1.0)) as f32);
            if note.gain > 0.0 {
                clipped.rect_filled(bar, 2.0, fill);
            }
            clipped.rect_stroke(bar, 2.0, Stroke::new(1.0, ink), egui::StrokeKind::Inside);
            if height >= 8.0 {
                let words = if note.gain > 0.0 { theme::text_on(fill.to_opaque()) } else { caption_ink() };
                let font = theme::ui_font(theme::TEXT_TINY.min(height - 1.0));
                let room = bar.shrink2(Vec2::new(6.0, 0.0)).intersect(f.rows);
                let label = pitch_name(f64::from(note.key) + semitones);
                widgets::text_in(&clipped, room, Align2::LEFT_CENTER, &label, font, words);
            }
        }
    }

    // Where playback starts next, then where it is while the transport runs: a line down the
    // strip and the rows, as on the Sample tab.
    for (beat, playing) in [(f.start_marker, false), (f.playhead, true)] {
        let Some(beat) = beat else { continue };
        let x = (f.x_of)(beat).round() + 0.5;
        if !(whole.left()..=whole.right()).contains(&x) {
            continue;
        }
        let ink = if playing {
            crate::kit::element::PLAYHEAD.attribute("kind", "piano").look().color()
        } else {
            crate::kit::element::START_MARKER.attribute("kind", "piano").look().color()
        };
        painter.vline(x, whole.y_range(), Stroke::new(1.0, if playing { ink } else { ink.gamma_multiply(0.6) }));
        let zone = Rect::from_center_size(Pos2::new(x, whole.center().y), Vec2::new(3.0, whole.height()));
        let (name, label) = if playing {
            ("audio-editor-notes-playhead", format!("Playhead at beat {beat:.3}"))
        } else {
            ("audio-editor-notes-start-marker", format!("Play start at beat {beat:.3}"))
        };
        ui.interact(zone, egui::Id::unique((name, &key)), Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, &label));
    }

    if let Some((at, words)) = said {
        let font = theme::ui_font(theme::TEXT_SMALL);
        let size = Vec2::new(widgets::text_width(ui, &words, font.clone()) + 12.0, 16.0);
        let above = at.y - 11.0 >= f.rows.top() + 8.0;
        let center = Pos2::new(at.x, if above { at.y - 11.0 } else { at.y + height + 11.0 });
        let chip = Rect::from_center_size(center, size);
        let chip = chip.translate(Vec2::new(
            (f.rows.left() + 2.0 - chip.left()).max(0.0) - (chip.right() - f.rows.right() + 2.0).max(0.0),
            0.0,
        ));
        painter.rect_filled(chip, 3.0, crate::detail::detail_fill("control"));
        widgets::text_in(painter, chip, Align2::CENTER_CENTER, &words, font, title_ink());
    }

    // The octaves' names at the left edge, out of the way of a note that lies there.
    if height >= 7.0 {
        for row_key in (low..=high).filter(|k| k % 12 == 0) {
            let top = top_of(f64::from(row_key));
            let chip = Rect::from_min_size(Pos2::new(f.rows.left() + 2.0, top), Vec2::new(26.0, height));
            if bars.iter().any(|bar| bar.intersects(chip)) {
                continue;
            }
            let font = theme::ui_font(theme::TEXT_TINY.min(height));
            widgets::text_in(painter, chip, Align2::LEFT_CENTER, &key_name(row_key), font, hint_ink());
        }
    }

    // What the search is doing, how it ended where it gave no notes, why a step did nothing, or
    // what there is to do where no notes are yet.
    let progress = search.filter(|_| running).map(|s| match s.total {
        0 => "Finding notes…".to_owned(),
        total => format!("Finding notes… {} %", (s.done * 100 / total).min(100)),
    });
    let ended = search.and_then(|s| match (s.phase, &s.message) {
        (SearchPhase::Failed, Some(message)) => Some(format!("No notes: {message}")),
        (SearchPhase::Cancelled, Some(message)) => Some(format!("The search stopped: {message}")),
        _ => None,
    });
    let empty = edits.is_none() && !running;
    let words = progress.or_else(|| state.notes.said.map(|said| said.1.to_owned())).or(ended).or_else(|| {
        empty.then(|| "Click Find notes to find the notes of the clip, or drag across a part of it first".to_owned())
    });
    let chip_center = Pos2::new(f.rows.center().x, f.rows.top() + 16.0);
    if let Some(words) = words {
        let font = theme::ui_font(theme::TEXT_TINY + 2.0);
        let width = widgets::text_width(ui, &words, font.clone()) + 16.0;
        let chip = Rect::from_center_size(chip_center, Vec2::new(width, 18.0));
        painter.rect_filled(chip, 3.0, crate::detail::detail_fill("control"));
        widgets::text_in(painter, chip, Align2::CENTER_CENTER, &words, font, title_ink());
        // Read out, and found by a test, as the words it shows.
        ui.interact(chip, egui::Id::unique(("audio-editor-notes-said", &key)), Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
    }

    // The tab's tools at the header's right end: Find notes (Cancel while a search runs) and,
    // with notes on the clip, Clear. A clip without notes has Find notes under its hint as well,
    // where it is looked for first.
    let font = theme::ui_font(theme::TEXT_SMALL);
    let cell_height = HEADER_HEIGHT - 4.0;
    let mut right = f.header.right() - 4.0;
    let mut cell = |ui: &Ui, text: &str| {
        let width = widgets::text_width(ui, text, font.clone()) + 14.0;
        let left = right - width;
        (left >= f.tabs_right + 8.0).then(|| {
            right = left - 3.0;
            Rect::from_min_size(Pos2::new(left, f.header.center().y - cell_height / 2.0), Vec2::new(width, cell_height))
        })
    };
    let mut asked = false;
    if running {
        if let Some(rect) = cell(ui, "Cancel")
            && tool(ui, painter, rect, 0, "Cancel", "Cancel the note search").clicked()
        {
            actions.push(Action::new("clip.cancelNoteSearch", json!({})));
            state.notes.waiting = None;
        }
    } else if let Some(rect) = cell(ui, "Find notes") {
        asked = tool(ui, painter, rect, 0, "Find notes", "Find notes").clicked();
    }
    if empty {
        let size = Vec2::new(widgets::text_width(ui, "Find notes", font.clone()) + 28.0, cell_height + 4.0);
        let rect = Rect::from_center_size(chip_center + Vec2::new(0.0, 28.0), size);
        if f.rows.contains_rect(rect) {
            asked |= tool(ui, painter, rect, 2, "Find notes", "Find the notes of this clip").clicked();
        }
    }
    if asked {
        match search_range(&f, state.span) {
            Some(range) => {
                state.notes.waiting = Some(find(actions, address, (content, after), range, None));
                state.notes.said = None;
            }
            None => state.notes.said = Some((content, TOO_SHORT)),
        }
    }
    if edits.is_some()
        && let Some(rect) = cell(ui, "Clear")
        && tool(ui, painter, rect, 1, "Clear", "Clear the found notes").clicked()
    {
        actions.push(Action::new("clip.clearNotes", address.clone()));
    }
}

/// Asks for a search of `range` (file seconds) for `keys`, or for the notes there are. What the
/// view then waits for.
fn find(
    actions: &mut Vec<Action>,
    address: &serde_json::Value,
    (content, after): (Option<ContentId>, Option<u64>),
    range: (f64, f64),
    keys: Option<Vec<u8>>,
) -> Waiting {
    let mut params = json!({ "start": range.0, "end": range.1 });
    if let Some(keys) = keys {
        params["keys"] = json!(keys);
    }
    actions.push(Action::new("clip.findNotes", with_address(address, params)));
    Waiting { content, after, frames: 0 }
}

/// What a note's right-click menu is opened on: the clip, the note's chord and the search.
struct Menu<'a> {
    address: &'a serde_json::Value,
    index: usize,
    chord: &'a AudioChord,
    running: bool,
    content: Option<ContentId>,
    after: Option<u64>,
}

/// A found note's right-click menu. A search it asked for, to wait for.
fn note_menu(ui: &mut Ui, note: &AudioNote, at: &Menu<'_>, actions: &mut Vec<Action>) -> Option<Waiting> {
    use crate::kit::menu;
    let pick = |ui: &mut Ui, text: &str, enabled: bool| {
        let clicked = menu::action(ui, text, None, enabled).clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    let set = |own: serde_json::Value| {
        let mut params = with_address(at.address, own);
        (params["chord"], params["key"]) = (json!(at.index), json!(note.key));
        Action::new("clip.setNote", params)
    };
    if pick(ui, if note.gain == 0.0 { "Unmute" } else { "Mute" }, true) {
        actions.push(set(json!({ "gain": if note.gain == 0.0 { 1.0 } else { 0.0 } })));
    }
    if pick(ui, "As long as it was found", note.length.is_some()) {
        actions.push(set(json!({ "length": note.seconds })));
    }
    if pick(ui, "Back to where it was found", note.edited()) {
        actions.push(set(json!({ "semitones": 0.0, "gain": 1.0, "length": note.seconds })));
    }
    menu::separator(ui);
    // Without it the chord is shared out among the notes left, so it is searched again.
    let left: Vec<u8> = at.chord.notes.iter().map(|n| n.key).filter(|key| *key != note.key).collect();
    if pick(ui, "No note sounds here", !at.running) {
        if left.is_empty() {
            actions.push(Action::new("clip.clearNotes", with_address(at.address, json!({ "chord": at.index }))));
        } else {
            let range = (at.chord.start, at.chord.end);
            return Some(find(actions, at.address, (at.content, at.after), range, Some(left)));
        }
    }
    None
}
