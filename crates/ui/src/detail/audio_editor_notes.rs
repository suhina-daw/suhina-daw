// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Experimental: the audio editor's Notes tab. The notes found in the struck chords of the clip's
//! file lie on the piano roll's key rows, over the editor's own ruler, each chord from its own
//! strike: a note dragged up or down is moved by semitones (Alt: freely), its right end dragged
//! makes it shorter or longer, a double-click silences it or brings it back, and a double-click
//! on an empty row adds a note there, made from the chord's found note nearest in pitch. Notes
//! are picked as in the piano roll (a click, Shift, a rectangle dragged from an empty row), and
//! a drag or a menu's choice then changes all that are picked. The view only pushes commands
//! (`clip.findNotes`, `clip.takeNotes`, `clip.setNote`, `clip.setNotes`, `clip.addNote`,
//! `clip.removeNote`, `clip.clearNotes`).

use std::collections::BTreeSet;

use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::{Value, json};
use suhina_engine::model::ContentId;
use suhina_session::{AudioChord, NoteEdits, NoteSearchView, SearchPhase};

use super::{
    AudioClip, AudioEditorState, HEADER_HEIGHT, MAX_COLUMNS, beat_at, grid_lines, presses, round_beat, seconds_at,
    snap, with_address,
};
use crate::arrangement::timeline::AudioView;
use crate::detail::piano_roll::selected_note_color;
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
/// How wide the part of a note's right end is that a drag changes its length by, in points.
const END_GRIP: f32 = 6.0;
/// How far a note is moved, in semitones, and how far from a found note one is added.
const FURTHEST: f64 = suhina_session::MAX_NOTE_SEMITONES;
/// The shortest and the longest a note is made, in seconds.
const BRIEFEST: f64 = suhina_session::MIN_NOTE_LENGTH;
const LENGTHIEST: f64 = suhina_session::MAX_NOTE_LENGTH;
/// How far the pointer goes sideways before an added note it holds moves in time, in points.
const SIDEWAYS: f32 = 4.0;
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
    /// The notes picked, and the content whose notes they are.
    selected: BTreeSet<Pick>,
    selected_on: Option<ContentId>,
    /// How many notes each chord had, found and added, when the notes were picked: when that
    /// changes, an added note's index may name another note, and nothing is picked any more.
    shape: Vec<(usize, usize)>,
    /// A note this view asked to have added, which is picked once it is there.
    adding: Option<(Pick, u8)>,
    /// A selecting rectangle being dragged: where it began, and the notes picked before it.
    band: Option<(Pos2, BTreeSet<Pick>)>,
    /// Where the rows' right-click menu was opened.
    menu_at: Option<Pos2>,
}

impl NotesState {
    /// The notes picked, for tests: each its chord, and a found note's key or an added note's
    /// index.
    pub fn selected(&self) -> Vec<(usize, Result<u8, usize>)> {
        let which = |which: &Which| match which {
            Which::Found(key) => Ok(*key),
            Which::Added(index) => Err(*index),
        };
        self.selected.iter().map(|(chord, note)| (*chord, which(note))).collect()
    }

    /// What Delete does on the tab: the found notes picked are silenced and the added ones
    /// removed, as one step. `None` when no note of `clip` is picked.
    pub(super) fn delete_key(&self, clip: &AudioClip) -> Option<Action> {
        let edits = clip.notes.edits.as_ref().filter(|_| self.selected_on == clip.notes.content)?;
        let picked: Vec<Bar> = bars(edits).into_iter().filter(|bar| self.selected.contains(&bar.pick)).collect();
        let changes: Vec<Value> = picked
            .iter()
            .filter(|bar| bar.added() || bar.gain != 0.0)
            .map(|bar| bar.change(if bar.added() { json!({ "remove": true }) } else { json!({ "gain": 0.0 }) }))
            .collect();
        (!changes.is_empty()).then(|| set_notes(&clip.address, changes))
    }

    /// Select all on the tab: every note of `clip` is picked.
    pub(super) fn select_all(&mut self, clip: &AudioClip) {
        let Some(edits) = &clip.notes.edits else { return };
        self.selected = bars(edits).iter().map(|bar| bar.pick).collect();
        self.selected_on = clip.notes.content;
        self.shape = shape(edits);
    }
}

/// Which note of a chord: a found one by its key, an added one by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Which {
    Found(u8),
    Added(usize),
}

/// A note of the clip: its chord, counted from 0, and which of the chord's notes.
type Pick = (usize, Which);

/// How many notes each chord has, found and added.
fn shape(edits: &NoteEdits) -> Vec<(usize, usize)> {
    edits.chords.iter().map(|chord| (chord.notes.len(), chord.added.len())).collect()
}

/// One note as the tab lays it out: a found one, or one added to its chord.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bar {
    pick: Pick,
    /// Its chord's strike in the file, in seconds.
    start: f64,
    /// The key it was found on; for an added note, the key of the note it is made from.
    key: u8,
    semitones: f64,
    gain: f64,
    /// The seconds after the strike it starts at: 0 for a found note.
    at: f64,
    /// How long it sounds, and how long it does left as it was found.
    sounds: f64,
    found: f64,
    /// Whether anything of it is changed that the menu takes back.
    edited: bool,
}

impl Bar {
    fn added(&self) -> bool {
        matches!(self.pick.1, Which::Added(_))
    }

    fn pitch(&self) -> f64 {
        f64::from(self.key) + self.semitones
    }

    /// The longest it may be made: to the file's end, and no longer than a note is.
    fn longest(&self, duration: f64) -> f64 {
        (duration - self.start - self.at).min(LENGTHIEST).max(self.sounds)
    }

    /// One change of `clip.setNotes` to it: which note it is, and `own`.
    fn change(&self, own: Value) -> Value {
        let mut change = match self.pick.1 {
            Which::Found(key) => json!({ "chord": self.pick.0, "key": key }),
            Which::Added(index) => json!({ "chord": self.pick.0, "added": index }),
        };
        if let (Some(change), Value::Object(own)) = (change.as_object_mut(), own) {
            change.extend(own);
        }
        change
    }

    /// What a screen reader and a test call it and its right end: a found note by the key it
    /// was found on, an added one by the key it sounds on.
    fn names(&self) -> (String, String) {
        let chord = if self.pick.0 == 0 { String::new() } else { format!(", chord {}", self.pick.0 + 1) };
        match self.pick.1 {
            Which::Found(key) => {
                let name = key_name(key);
                (format!("Chord note {name}{chord}"), format!("End of chord note {name}{chord}"))
            }
            Which::Added(_) => {
                let name = pitch_name(self.pitch());
                (format!("Added note {name}{chord}"), format!("End of added note {name}{chord}"))
            }
        }
    }
}

/// Every note of `edits`: each chord's found notes, then the notes added to it.
fn bars(edits: &NoteEdits) -> Vec<Bar> {
    let mut bars = Vec::new();
    for (index, chord) in edits.chords.iter().enumerate() {
        bars.extend(chord.notes.iter().map(|note| Bar {
            pick: (index, Which::Found(note.key)),
            start: chord.start,
            key: note.key,
            semitones: note.semitones,
            gain: note.gain,
            at: 0.0,
            sounds: note.sounds(),
            found: note.seconds,
            edited: note.edited(),
        }));
        bars.extend(chord.added.iter().enumerate().map(|(at, note)| Bar {
            pick: (index, Which::Added(at)),
            start: chord.start,
            key: note.from,
            semitones: note.semitones,
            gain: note.gain,
            at: note.at,
            sounds: chord.sounds(note),
            found: chord.source(note).map_or(0.0, |source| source.seconds),
            edited: note.gain != 1.0 || note.length.is_some(),
        }));
    }
    bars
}

/// `clip.setNotes` with `changes` on the clip at `address`.
fn set_notes(address: &Value, changes: Vec<Value>) -> Action {
    Action::new("clip.setNotes", with_address(address, json!({ "notes": changes })))
}

/// `clip.hearNote` for `bar` where it is now: the note it is, or is made from, played alone at
/// the pitch it has there.
fn hear(address: &Value, bar: &Bar) -> Action {
    let mut own = json!({ "chord": bar.pick.0, "key": bar.key, "semitones": bar.semitones });
    // A silenced note is heard as it would sound again.
    if bar.gain > 0.0 {
        own["gain"] = json!(bar.gain);
    }
    Action::new("clip.hearNote", with_address(address, own))
}

/// `value` held to what every one of `limits` (lowest and highest) lets it be; 0 where they
/// leave it no room.
fn held_to(value: f64, limits: impl Iterator<Item = (f64, f64)>) -> f64 {
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    for (lowest, highest) in limits {
        (low, high) = (low.max(lowest), high.min(highest));
    }
    if low <= high && value.is_finite() { value.max(low).min(high) } else { 0.0 }
}

/// How far a drag takes a note, in semitones, before it is played to be heard again.
const HEARD_STEP: f64 = 0.5;

/// What the tab says where a step of its own did nothing.
const TOO_SHORT: &str = "Nothing to search: select at least a tenth of a second";
const NOT_STARTED: &str = "The search did not start: the status bar says why";
const NOT_TAKEN: &str = "The found notes were not put on the clip: the status bar says why";
const TOO_FAR: &str = "Too far from the chord's notes: a note is added within two octaves of one";
const FULL: &str = "This chord has all the notes that can be added to it";
const NO_ROOM: &str = "No room for a note there: the file ends";

/// The notes picked being dragged by one of them, or by its end: where the pointer took it, and
/// how far the drag has taken them since, in semitones up and in seconds along the time (for an
/// end, the seconds they are longer by).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    held: Pick,
    end: bool,
    press: Pos2,
    semitones: f64,
    seconds: f64,
    /// How far the drag had taken the held note when it was last played to be heard.
    heard: f64,
}

impl Drag {
    /// `bar` where the drag has it now, if it is one of the notes `selected`.
    fn moved(&self, bar: &Bar, selected: &BTreeSet<Pick>) -> Bar {
        let mut moved = *bar;
        if !selected.contains(&bar.pick) {
            return moved;
        }
        if self.end {
            moved.sounds += self.seconds;
        } else {
            moved.semitones += self.semitones;
            // A found note sounds from its chord's strike, wherever the drag goes.
            if bar.added() {
                moved.at += self.seconds;
            }
        }
        moved
    }

    fn changes(&self) -> bool {
        self.semitones != 0.0 || self.seconds != 0.0
    }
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
/// moved to (`moved`: each as a drag has it now), with room around them.
fn shown_keys(bars: &[Bar], moved: &[Bar]) -> (u8, u8) {
    let found = bars.iter().filter(|bar| !bar.added()).map(|bar| f64::from(bar.key));
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for pitch in found.chain(moved.iter().map(Bar::pitch)) {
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

/// The note a double-click at `p`, on the row of key `row`, adds: its chord, the key of the
/// found note it is made from, how far from it in semitones, and the seconds after the chord's
/// strike it starts at. Why not, where no note can be added.
fn drawn(f: &Frame<'_>, edits: &NoteEdits, p: Pos2, row: u8) -> Result<(usize, u8, f64, f64), &'static str> {
    let view = &f.clip.view;
    let beat = (f.beat_at_x)(p.x);
    // The chord struck last before the pointer takes the note.
    let under = seconds_at(view, beat);
    let index = edits.chords.iter().rposition(|chord| chord.start <= under).unwrap_or(0);
    let chord = edits.chords.get(index).ok_or(TOO_FAR)?;
    if chord.added.len() >= suhina_session::MAX_ADDED_NOTES {
        return Err(FULL);
    }
    let nearest = chord.notes.iter().min_by_key(|note| note.key.abs_diff(row)).ok_or(TOO_FAR)?;
    let semitones = f64::from(row) - f64::from(nearest.key);
    if semitones.abs() > FURTHEST {
        return Err(TOO_FAR);
    }
    // It starts on the grid line before the pointer (off the grid: under it), no earlier than
    // the strike.
    let line = if f.free || f.step.is_nan() || f.step <= 0.0 { beat } else { (beat / f.step).floor() * f.step };
    let at = (seconds_at(view, line) - chord.start).max(0.0);
    if at.is_nan() || at > LENGTHIEST || chord.start + at + BRIEFEST > f.duration {
        return Err(NO_ROOM);
    }
    Ok((index, nearest.key, semitones, (at * 1e6).round() / 1e6))
}

/// The search that says the chord struck last before `seconds` has a note on `row` as well: its
/// range in the file and the keys to look for. `None` where the chord has that note, or as many
/// as a chord takes.
fn with_key(edits: &NoteEdits, seconds: f64, row: u8) -> Option<((f64, f64), Vec<u8>)> {
    let chord = edits.chords.iter().rfind(|chord| chord.start <= seconds).or(edits.chords.first())?;
    let mut keys: Vec<u8> = chord.notes.iter().map(|n| n.key).collect();
    if keys.contains(&row) || keys.len() >= suhina_session::MAX_CHORD_NOTES {
        return None;
    }
    keys.push(row);
    keys.sort_unstable();
    Some(((chord.start, chord.end), keys))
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

    // The notes as the project has them, and which of them are picked. Where the chords have
    // other notes than when they were picked (a search, an undo, a note added or removed), an
    // added note's index may name another note: nothing is picked then but a note this view
    // just asked to have added.
    let bars = edits.map_or_else(Vec::new, bars);
    let now = edits.map_or_else(Vec::new, shape);
    let mut selected = std::mem::take(&mut state.notes.selected);
    let waited = state.notes.adding.take();
    if state.notes.selected_on != content || state.notes.shape != now {
        let same = state.notes.selected_on == content;
        let adding = waited.map(|(pick, _)| pick).filter(|pick| same && bars.iter().any(|bar| bar.pick == *pick));
        selected = adding.into_iter().collect();
        state.notes.selected_on = content;
        state.notes.shape = now;
        state.notes.drag = None;
        state.notes.band = None;
    } else {
        // The command that adds the note runs after the frame: it is waited for a few frames.
        state.notes.adding = waited.and_then(|(pick, frames)| Some((pick, frames.checked_sub(1)?)));
    }
    // Where each lay in the frame before: there it is taken.
    let held = state.notes.drag;
    let laid: Vec<Bar> = bars.iter().map(|bar| held.map_or(*bar, |drag| drag.moved(bar, &selected))).collect();

    // The rows: every key from the lowest shown to the highest, the lowest at the bottom.
    let (low, high) = shown_keys(&bars, &laid);
    let count = f32::from(high - low) + 1.0;
    let height = (f.rows.height() / count).max(1.0);
    let top_of = |pitch: f64| f.rows.bottom() - ((pitch - f64::from(low) + 1.0) as f32) * height;
    let row_at = |p: Pos2| (f32::from(low) + ((f.rows.bottom() - p.y) / height).floor()).clamp(0.0, 127.0) as u8;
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

    // The strip takes a drag, which paints the time selection a search looks in; so do the rows
    // of a clip without notes. The rows of a clip with notes take a drag as the piano roll does:
    // it draws a rectangle that picks the notes it reaches (Shift: more). A double-click on a
    // row adds a note there.
    let whole = f.wave.union(f.rows);
    let rows = ui.interact(whole, egui::Id::unique(("audio-editor-notes", &key)), Sense::click_and_drag());
    rows.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, "Chord notes"));
    let (alt, shift) = ui.input(|i| (i.modifiers.alt, i.modifiers.shift));
    let pressed = ui.input(|i| i.pointer.press_origin());
    if rows.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = pressed
    {
        if edits.is_some() && f.rows.contains(p) {
            state.notes.band = Some((p, if shift { selected.clone() } else { BTreeSet::new() }));
        } else {
            state.painting = Some(snap((f.beat_at_x)(p.x), f.step, f.free));
        }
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
        if !shift {
            selected.clear();
        }
        // As on the Sample tab, an arrangement clip's play start moves to the click, on the grid
        // (Alt: free); a double-click's second press moves nothing again.
        let start = rows
            .interact_pointer_pos()
            .filter(|_| !clip.endless && presses(&rows) == 1)
            .and_then(|p| clip.arrangement_beat(snap((f.beat_at_x)(p.x), f.step, f.free)))
            .map(|at| Action::new("transport.setStart", json!({ "beats": round_beat(at) })));
        actions.extend(start);
    }
    // A note is added where the rows are double-clicked, or from their menu.
    let mut add = |at: Pos2, selected: &mut BTreeSet<Pick>, state: &mut NotesState| {
        let Some(edits) = edits else { return };
        match drawn(&f, edits, at, row_at(at)) {
            Ok((chord, from, semitones, seconds)) => {
                let own = json!({ "chord": chord, "from": from, "semitones": semitones, "at": seconds });
                actions.push(Action::new("clip.addNote", with_address(address, own)));
                let index = edits.chords.get(chord).map_or(0, |chord| chord.added.len());
                state.adding = Some(((chord, Which::Added(index)), PATIENCE));
                selected.clear();
                state.said = None;
            }
            Err(why) => state.said = Some((content, why)),
        }
    };
    if rows.double_clicked()
        && let Some(p) = rows.interact_pointer_pos()
        && f.rows.contains(p)
    {
        add(p, &mut selected, &mut state.notes);
    }
    if rows.secondary_clicked() {
        state.notes.menu_at = rows.interact_pointer_pos();
    }
    if let (Some(edits), Some(p)) = (edits, state.notes.menu_at.filter(|p| f.rows.contains(*p))) {
        let again = with_key(edits, seconds_at(&clip.view, (f.beat_at_x)(p.x)), row_at(p));
        let chosen = egui::Popup::context_menu(&rows)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .style(egui::containers::menu::menu_style)
            .show(|ui| {
                use crate::kit::menu;
                let adds = menu::action(ui, "Add a note here", None, true).clicked();
                let words = format!("Find a note on {} in this chord", key_name(row_at(p)));
                let finds = menu::action(ui, &words, None, !running && again.is_some()).clicked();
                if adds || finds {
                    ui.close();
                }
                (adds, finds)
            })
            .map(|shown| shown.inner);
        match (chosen, again) {
            (Some((true, _)), _) => add(p, &mut selected, &mut state.notes),
            (Some((_, true)), Some((range, keys))) => {
                state.notes.waiting = Some(find(actions, address, (content, after), range, Some(keys)));
                state.notes.said = None;
            }
            _ => {}
        }
    }
    if let Some((from, to)) = state.span {
        let band = Rect::from_x_y_ranges((f.x_of)(from)..=(f.x_of)(to), whole.y_range()).intersect(whole);
        painter.rect_filled(band, 0.0, title_ink().gamma_multiply(0.1));
    }

    // A line marks each chord's strike and the end of the last chord.
    let beat_of = |seconds: f64| beat_at(f.inverse, seconds);
    let chords = edits.map_or(&[][..], |edits| edits.chords.as_slice());
    for (index, chord) in chords.iter().enumerate() {
        let ends = chords.len() == index + 1;
        for seconds in [Some(chord.start), ends.then_some(chord.end)].into_iter().flatten() {
            let x = (f.x_of)(beat_of(seconds)).round() + 0.5;
            let line = Stroke::new(1.0, caption_ink().gamma_multiply(0.7));
            painter.with_clip_rect(whole).vline(x, whole.y_range(), line);
        }
    }

    // Each note from where it starts for as long as it sounds, on the row of the key it sounds
    // on. First every note is taken where it lay in the frame before, then all are drawn where a
    // drag has them now.
    let rect_of = |bar: &Bar| {
        let left = (f.x_of)(beat_of(bar.start + bar.at));
        let right = (f.x_of)(beat_of(bar.start + bar.at + bar.sounds.max(0.05))).max(left + 8.0);
        let top = top_of(bar.pitch());
        Rect::from_min_max(Pos2::new(left, top + 0.5), Pos2::new(right, top + height - 0.5))
    };
    let mut lit = vec![false; bars.len()];
    let mut rects: Vec<Rect> = Vec::with_capacity(bars.len());
    for (n, (bar, laid)) in bars.iter().zip(&laid).enumerate() {
        let pick = bar.pick;
        let lay = rect_of(laid);
        rects.push(lay);
        let (name, end_name) = bar.names();
        let body = ui.interact(
            lay.intersect(f.rows),
            egui::Id::unique(("audio-editor-note", &key, pick)),
            Sense::click_and_drag(),
        );
        body.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, &name));
        // Its right end, over the note: a drag along the time makes it shorter or longer.
        let grip = Rect::from_min_max(Pos2::new((lay.right() - END_GRIP).max(lay.left()), lay.top()), lay.max);
        let end =
            ui.interact(grip.intersect(f.rows), egui::Id::unique(("audio-editor-note-end", &key, pick)), Sense::drag());
        end.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, &end_name));

        // A press on a note that is not picked picks it alone (Shift: as well); the drag then
        // takes every note picked.
        for (response, at_end) in [(&body, false), (&end, true)] {
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(press) = pressed
            {
                if !selected.contains(&pick) {
                    if !shift {
                        selected.clear();
                    }
                    selected.insert(pick);
                }
                state.notes.drag =
                    Some(Drag { held: pick, end: at_end, press, semitones: 0.0, seconds: 0.0, heard: 0.0 });
                // The note taken is heard as it is, and again on every key the drag takes it to.
                if !at_end {
                    actions.push(hear(address, bar));
                }
            }
        }
        if body.clicked() {
            if !shift {
                actions.push(hear(address, bar));
                selected.clear();
                selected.insert(pick);
            } else if !selected.remove(&pick) {
                selected.insert(pick);
            }
        }
        if body.secondary_clicked() && !selected.contains(&pick) {
            selected.clear();
            selected.insert(pick);
        }

        if let Some(mut drag) = state.notes.drag.filter(|drag| drag.held == pick) {
            let response = if drag.end { &end } else { &body };
            // The frame the button is let go on moves it too: a quick drag has no other.
            if (response.dragged_by(egui::PointerButton::Primary) || response.drag_stopped())
                && let Some(p) = response.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.latest_pos()))
            {
                let group = || bars.iter().filter(|other| selected.contains(&other.pick));
                let sideways = p.x - drag.press.x;
                if drag.end {
                    // The end follows the pointer from where it was taken, on the grid (Alt:
                    // free); no note is made shorter than a note may be, or longer than to the
                    // file's end.
                    let was = (f.x_of)(beat_of(bar.start + bar.at + bar.sounds));
                    let beat = snap((f.beat_at_x)(was + sideways), f.step, f.free || alt);
                    let by = seconds_at(&clip.view, beat) - bar.start - bar.at - bar.sounds;
                    let limits = group().map(|b| (BRIEFEST.min(b.sounds) - b.sounds, b.longest(f.duration) - b.sounds));
                    drag.seconds = held_to(by, limits);
                } else {
                    let to = bar.semitones - f64::from((p.y - drag.press.y) / height);
                    let to = if alt { (to * 100.0).round() / 100.0 } else { to.round() };
                    let limits = group().map(|b| {
                        ((-FURTHEST - b.semitones).max(-b.pitch()), (FURTHEST - b.semitones).min(127.0 - b.pitch()))
                    });
                    drag.semitones = held_to(to - bar.semitones, limits);
                    // Heard on each key it comes to; moved freely, every half a key.
                    if (drag.semitones - drag.heard).abs() >= HEARD_STEP {
                        drag.heard = drag.semitones;
                        actions.push(hear(address, &drag.moved(bar, &selected)));
                    }
                    // An added note goes along the time as well, on the grid (Alt: free).
                    drag.seconds = 0.0;
                    if bar.added() && sideways.abs() >= SIDEWAYS {
                        let was = (f.x_of)(beat_of(bar.start + bar.at));
                        let beat = snap((f.beat_at_x)(was + sideways), f.step, f.free || alt);
                        let by = seconds_at(&clip.view, beat) - bar.start - bar.at;
                        let limits = group()
                            .filter(|b| b.added())
                            .map(|b| (-b.at, (f.duration - b.start - BRIEFEST).min(LENGTHIEST).max(b.at) - b.at));
                        drag.seconds = held_to(by, limits);
                    }
                }
                state.notes.drag = Some(drag);
            }
            if response.drag_stopped() {
                state.notes.drag = None;
                if drag.changes() {
                    let changes = bars.iter().filter(|other| selected.contains(&other.pick)).map(|other| {
                        let moved = drag.moved(other, &selected);
                        other.change(match (drag.end, other.added() && drag.seconds != 0.0) {
                            (true, _) => json!({ "length": moved.sounds }),
                            (false, true) => json!({ "semitones": moved.semitones, "at": moved.at }),
                            (false, false) => json!({ "semitones": moved.semitones }),
                        })
                    });
                    actions.push(set_notes(address, changes.collect()));
                }
            }
        }
        // A double-click silences a found note or brings it back, and removes an added one.
        if body.double_clicked() {
            match pick.1 {
                Which::Found(_) => {
                    let gain = if bar.gain == 0.0 { 1.0 } else { 0.0 };
                    actions.push(set_notes(address, vec![bar.change(json!({ "gain": gain }))]));
                }
                Which::Added(index) => {
                    let own = json!({ "chord": pick.0, "added": index });
                    actions.push(Action::new("clip.removeNote", with_address(address, own)));
                    selected.clear();
                }
            }
        }
        let dragged = state.notes.drag.filter(|drag| drag.held == pick);
        if end.hovered() || dragged.is_some_and(|drag| drag.end) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        } else if body.hovered() || dragged.is_some() {
            let icon = if bar.added() { egui::CursorIcon::Move } else { egui::CursorIcon::ResizeVertical };
            ui.ctx().set_cursor_icon(icon);
        }
        // The menu's choices change the note it was opened on, or all that are picked with it.
        let group: Vec<Bar> = match selected.contains(&pick) {
            true => bars.iter().filter(|other| selected.contains(&other.pick)).copied().collect(),
            false => vec![*bar],
        };
        let chosen = egui::Popup::context_menu(&body)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .style(egui::containers::menu::menu_style)
            .show(|ui| {
                let chord = chords.get(pick.0);
                let at = Menu { address, bar, group: &group, chord, running, content, after };
                note_menu(ui, &at, actions)
            })
            .map(|shown| shown.inner);
        if let Some(chosen) = chosen {
            if let Some(waiting) = chosen.waiting {
                state.notes.waiting = Some(waiting);
                state.notes.said = None;
            }
            if chosen.removed {
                selected.clear();
            }
        }
        if let Some(slot) = lit.get_mut(n) {
            *slot = body.hovered() || end.hovered() || dragged.is_some();
        }
    }

    // The selecting rectangle picks the notes it reaches, with those picked before it.
    let mut band = None;
    if let Some((from, before)) = &state.notes.band
        && let Some(p) = ui.input(|i| i.pointer.latest_pos())
    {
        let reach = Rect::from_two_pos(*from, p);
        selected = before.clone();
        selected.extend(bars.iter().zip(&rects).filter(|(_, rect)| rect.intersects(reach)).map(|(bar, _)| bar.pick));
        band = Some(reach.intersect(f.rows));
    }
    if rows.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
        state.notes.band = None;
    }

    let mut drawn_bars: Vec<Rect> = Vec::with_capacity(bars.len());
    // The note under the pointer or held, said in words beside it: its rows are often too low
    // for its name.
    let mut said: Option<(Pos2, String)> = None;
    let clipped = painter.with_clip_rect(f.rows);
    let outline = crate::kit::element::PIANO_NOTE.attribute("kind", "outline").look().color();
    let accent = crate::kit::element::PIANO_NOTE.attr(crate::kit::element::Selected, true).look().accent();
    let picked_color = selected_note_color(clip.color, accent, outline);
    let drag = state.notes.drag;
    for (bar, lit) in bars.iter().zip(&lit) {
        let now = drag.map_or(*bar, |drag| drag.moved(bar, &selected));
        let rect = rect_of(&now);
        drawn_bars.push(rect);
        let picked = selected.contains(&bar.pick);
        let ink = if *lit || picked { title_ink() } else { clip.color };
        if *lit {
            let mut words = match bar.pick.1 {
                Which::Found(key) if now.semitones != 0.0 => {
                    format!("{} to {} ({:+} st)", key_name(key), pitch_name(now.pitch()), now.semitones)
                }
                Which::Found(key) => key_name(key),
                Which::Added(_) if now.at > 0.0 => {
                    format!("Added {}, {:.2} s after the strike", pitch_name(now.pitch()), now.at)
                }
                Which::Added(_) => format!("Added {}", pitch_name(now.pitch())),
            };
            if (now.sounds - bar.found).abs() > 0.005 {
                words = format!("{words}, {:.2} s of {:.2}", now.sounds, bar.found);
            }
            if bar.gain == 0.0 {
                words.push_str(", silent");
            }
            let x = ui.input(|i| i.pointer.latest_pos()).map_or(rect.left(), |p| p.x);
            said = Some((Pos2::new(x, rect.top()), words));
        }
        // Where a found note was found, and how long, stays as an outline behind it.
        if !bar.added() {
            let found = rect_of(&Bar { semitones: 0.0, sounds: bar.found, ..*bar });
            if now.semitones != 0.0 {
                clipped.rect_stroke(found, 2.0, Stroke::new(1.0, hint_ink()), egui::StrokeKind::Inside);
                let x = found.left() + 3.0;
                clipped.line_segment(
                    [Pos2::new(x, found.center().y), Pos2::new(x, rect.center().y)],
                    Stroke::new(1.0, hint_ink()),
                );
            } else if now.sounds != bar.found {
                clipped.rect_stroke(found, 2.0, Stroke::new(1.0, hint_ink()), egui::StrokeKind::Inside);
            }
        }
        // A silent note is its outline alone; a quieter one is paler; a picked one is lit as the
        // piano roll's.
        let own = if picked { picked_color } else { clip.color };
        let fill = own.gamma_multiply((0.45 + 0.55 * bar.gain.min(1.0)) as f32);
        if bar.gain > 0.0 {
            clipped.rect_filled(rect, 2.0, fill);
        }
        clipped.rect_stroke(rect, 2.0, Stroke::new(1.0, ink), egui::StrokeKind::Inside);
        if height >= 8.0 {
            let words = if bar.gain > 0.0 { theme::text_on(fill.to_opaque()) } else { caption_ink() };
            let font = theme::ui_font(theme::TEXT_TINY.min(height - 1.0));
            let room = rect.shrink2(Vec2::new(6.0, 0.0)).intersect(f.rows);
            // An added note says so with a plus before its name.
            let name = pitch_name(now.pitch());
            let label = if bar.added() { format!("+{name}") } else { name };
            widgets::text_in(&clipped, room, Align2::LEFT_CENTER, &label, font, words);
        }
    }
    if let Some(reach) = band {
        let edge = crate::kit::element::MARQUEE.attribute("kind", "notes").look().color();
        clipped.rect_stroke(reach, 0.0, theme::hairline(edge), egui::StrokeKind::Inside);
    }
    let bars = drawn_bars;
    state.notes.selected = selected;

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
    address: &Value,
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

/// What a note's right-click menu is opened on: the clip, the note, the notes its choices
/// change (the note alone, or all that are picked with it), the note's chord and the search.
struct Menu<'a> {
    address: &'a Value,
    bar: &'a Bar,
    group: &'a [Bar],
    chord: Option<&'a AudioChord>,
    running: bool,
    content: Option<ContentId>,
    after: Option<u64>,
}

/// What a choice of a note's menu leaves the view to do: a search to wait for, and whether
/// notes were removed.
#[derive(Default)]
struct Chosen {
    waiting: Option<Waiting>,
    removed: bool,
}

/// A note's right-click menu.
fn note_menu(ui: &mut Ui, at: &Menu<'_>, actions: &mut Vec<Action>) -> Chosen {
    use crate::kit::menu;
    let pick = |ui: &mut Ui, text: &str, enabled: bool| {
        let clicked = menu::action(ui, text, None, enabled).clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    let mut chosen = Chosen::default();
    let (bar, group) = (at.bar, at.group);
    if group.len() > 1 {
        menu::heading(ui, &format!("{} notes", group.len()));
    }
    let silent = bar.gain == 0.0;
    if pick(ui, if silent { "Unmute" } else { "Mute" }, true) {
        let gain = if silent { 1.0 } else { 0.0 };
        actions.push(set_notes(at.address, group.iter().map(|b| b.change(json!({ "gain": gain }))).collect()));
    }
    // A note is given a length it may have: one found shorter than that keeps its own.
    let resized = |b: &&Bar| b.sounds != b.found && b.found >= BRIEFEST;
    if pick(ui, "As long as it was found", group.iter().any(|b| resized(&b))) {
        let changes = group.iter().filter(resized).map(|b| b.change(json!({ "length": b.found })));
        actions.push(set_notes(at.address, changes.collect()));
    }
    let moved = |b: &&Bar| !b.added() && b.edited;
    if pick(ui, "Back to where it was found", group.iter().any(|b| moved(&b))) {
        let changes = group.iter().filter(moved).map(|b| {
            let mut own = json!({ "semitones": 0.0, "gain": 1.0 });
            if resized(&b) {
                own["length"] = json!(b.found);
            }
            b.change(own)
        });
        actions.push(set_notes(at.address, changes.collect()));
    }
    let added: Vec<Value> = group.iter().filter(|b| b.added()).map(|b| b.change(json!({ "remove": true }))).collect();
    if !added.is_empty() {
        menu::separator(ui);
        if pick(ui, if group.len() > 1 { "Remove the added notes" } else { "Remove" }, true) {
            actions.push(set_notes(at.address, added));
            chosen.removed = true;
        }
    } else if let ([_], Some(chord)) = (group, at.chord) {
        menu::separator(ui);
        // Without it the chord is shared out among the notes left, so it is searched again.
        let left: Vec<u8> = chord.notes.iter().map(|n| n.key).filter(|key| *key != bar.key).collect();
        if pick(ui, "No note sounds here", !at.running) {
            if left.is_empty() {
                actions.push(Action::new("clip.clearNotes", with_address(at.address, json!({ "chord": bar.pick.0 }))));
            } else {
                let range = (chord.start, chord.end);
                chosen.waiting = Some(find(actions, at.address, (at.content, at.after), range, Some(left)));
            }
        }
    }
    chosen
}
