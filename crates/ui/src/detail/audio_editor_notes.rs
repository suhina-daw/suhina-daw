// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Experimental: the audio editor's Notes tab. The notes found in the struck chords of the clip's
//! file lie on the piano roll's key rows, over the editor's own ruler, each chord from its own
//! strike: a note dragged up or down is moved by semitones (Alt: freely), its right end dragged
//! makes it shorter or longer, a double-click silences it or brings it back, and a double-click
//! on an empty row adds a note there, made from the chord's found note nearest in pitch. Notes
//! are picked as in the piano roll (a click, Shift, a rectangle dragged from an empty row), and
//! a drag, a key or a menu's choice then changes all that are picked. The rows are the piano
//! roll's: every key, a key column down the left edge, the wheel to scroll them. The header has
//! the piano roll's tools that mean something here (Select, Draw, Erase, Mute), its clipboard
//! buttons and the grid, and while the tab has the keyboard the piano roll's keys act on the
//! picked notes. The view only pushes commands (`clip.findNotes`, `clip.takeNotes`,
//! `clip.setNote`, `clip.setNotes`, `clip.addNote`, `clip.removeNote`, `clip.clearNotes`).

use std::collections::BTreeSet;

use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::{Value, json};
use suhina_engine::model::{ClipId, ContentId};
use suhina_session::{AudioChord, NoteEdits, NoteSearchView, SearchPhase};

use super::{
    AudioClip, AudioEditorState, HEADER_HEIGHT, MAX_COLUMNS, beat_at, grid_lines, presses, round_beat, seconds_at,
    snap, with_address,
};
use crate::arrangement::timeline::AudioView;
use crate::detail::piano_roll::{
    ButtonPaint, DEFAULT_KEY_HEIGHT, KEY_HEIGHT_RANGE, KEY_ZOOM_PER_POINT, draw_key_column, selected_note_color,
};
use crate::detail::piano_roll_scale::{RowBase, row_fill};
use crate::interaction::key_name::key_name;
use crate::interaction::toolbar::IconButton;
use crate::kit::element::{caption_ink, hint_ink, title_ink};
use crate::kit::theme;
use crate::kit::waveform;
use crate::kit::widgets::{self, Action};
use crate::settings::{PianoKeyNames, PianoKeyStyle};

/// The rows in the middle while the clip has no notes: C2 to C3.
const EMPTY_ROWS: (f64, f64) = (48.0, 60.0);
/// The lowest a row is made to show more of a clip's notes when they come on show, in points.
const LEAST_FITTED: f32 = 9.0;
/// How wide the key column down the left edge is, in points.
pub(super) const KEYS_WIDTH: f32 = 46.0;
/// How close to the rows' top or bottom edge a drag scrolls them, and how far a picked note is
/// kept from an edge when a key has moved it, both in points.
const EDGE: f32 = 4.0;
const REVEAL_ROOM: f32 = 24.0;
/// How far a fine key step moves a note or its end, in seconds.
const FINE_STEP: f64 = 0.01;
/// How wide a tool's icon button in the header is, in points, how far from the header's left
/// edge the first is, and the room between the tools and the clipboard buttons.
const ICON_WIDTH: f32 = 22.0;
const ICONS_INSET: f32 = 4.0;
const ICONS_GAP: f32 = 6.0;
/// The room the tab's icon buttons take at the header's left end, which the file's name leaves
/// them: four tools and four clipboard buttons.
pub(super) const ICONS_WIDTH: f32 = ICONS_INSET + 8.0 * (ICON_WIDTH + 1.0) + ICONS_GAP;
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
    pub reversed: bool,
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
    /// A remove and an add in the same step can reuse an index without changing counts.
    membership: Option<u64>,
    /// The notes this view asked to have added, which are picked once they are there.
    adding: Option<(Vec<Pick>, u8)>,
    /// A selecting rectangle being dragged: where it began (its height counted from the top of
    /// the highest key's row, so it stays on its row while the rows scroll), and the notes
    /// picked before it.
    band: Option<(Pos2, BTreeSet<Pick>)>,
    /// Where the rows' right-click menu was opened.
    menu_at: Option<Pos2>,
    /// How high a key row is, in points (0 until the tab is first drawn), and how far the rows
    /// are scrolled down from the top of the highest key's row.
    key_height: f32,
    scroll: f32,
    /// The content whose notes the rows were last brought to the middle for, and whether it
    /// had notes then.
    centered: Option<(Option<ContentId>, bool)>,
    /// A key moved the picked notes: the rows scroll to show them at the next frame.
    reveal: bool,
    /// The tool the pointer has on the rows.
    tool: NoteTool,
    /// The notes copied last on the tab, and when the earliest of them started in its file.
    copied: Vec<Copied>,
    copied_from: f64,
    /// Notes were copied since the window last asked ([`NotesState::take_copy`]).
    copy_made: bool,
    /// What the keys need of the frame last drawn.
    seen: Option<Seen>,
}

/// The tool the pointer has on the Notes tab's rows: the piano roll's that mean something to
/// the notes of a chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteTool {
    /// A press picks, a drag moves, a double-click adds a note or silences one.
    #[default]
    Select,
    /// A click on an empty row adds a note; a note is moved as with Select.
    Draw,
    /// A click on a note silences a found note and removes an added one.
    Erase,
    /// A click on a note silences it or brings it back.
    Mute,
}

impl NoteTool {
    /// The tools, in the header's order, each with the piano roll's button for it.
    const ALL: [(Self, IconButton); 4] = [
        (Self::Select, IconButton::Select),
        (Self::Draw, IconButton::Draw),
        (Self::Erase, IconButton::Erase),
        (Self::Mute, IconButton::Mute),
    ];

    /// Whether a drag on a note moves it with this tool.
    fn moves(self) -> bool {
        matches!(self, Self::Select | Self::Draw)
    }
}

/// A copied note: the seconds it starts after the earliest note copied with it, the pitch it
/// sounds on, its level and how long it sounds.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Copied {
    after: f64,
    pitch: f64,
    gain: f64,
    sounds: f64,
}

/// What the tab's keys need of the frame last drawn: the file's length in seconds, the grid's
/// step in beats, where a paste goes, in file seconds (the time selection's start, else the
/// play start), and the room the rows have.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    duration: f64,
    step: f64,
    paste_at: Option<f64>,
    /// How high the key rows are together, in points.
    rows: f32,
}

impl NotesState {
    /// Clear wins even on the frame where a new search result arrives. Dispatch
    /// either the take or the clear, so undo never sees an intermediate take.
    fn apply_search(&mut self, actions: &mut Vec<Action>, address: &Value, clip: ClipId, running: bool, clear: bool) {
        if clear {
            if self.waiting.is_some_and(|waiting| waiting.clip == clip) {
                self.waiting = None;
            }
            if self.taken.take().is_some() || running {
                actions.push(Action::new("clip.cancelNoteSearch", json!({})));
            }
            actions.push(Action::new("clip.clearNotes", address.clone()));
        } else if self.taken.is_some() {
            actions.push(Action::new("clip.takeNotes", address.clone()));
        }
    }

    /// The notes picked, for tests: each its chord, and a found note's key or an added note's
    /// index.
    pub fn selected(&self) -> Vec<(usize, Result<u8, usize>)> {
        let which = |which: &Which| match which {
            Which::Found(key) => Ok(*key),
            Which::Added(index) => Err(*index),
        };
        self.selected.iter().map(|(chord, note)| (*chord, which(note))).collect()
    }

    /// The tool the pointer has on the rows, for tests.
    pub fn tool(&self) -> NoteTool {
        self.tool
    }

    /// How far the rows are scrolled down and how high a row is, in points, for tests.
    pub fn rows(&self) -> (f32, f32) {
        (self.scroll, self.key_height)
    }

    /// How many notes are copied on the tab, for tests.
    pub fn copied(&self) -> usize {
        self.copied.len()
    }

    /// Whether notes were copied on the tab since this was last asked: the window then marks
    /// the clipboard, so that the paste key comes to it.
    pub(super) fn take_copy(&mut self) -> bool {
        std::mem::take(&mut self.copy_made)
    }

    /// The notes of `clip` that are picked, as the project has them.
    fn picked(&self, clip: &AudioClip) -> Vec<Bar> {
        let edits = clip
            .notes
            .edits
            .as_ref()
            .filter(|e| self.selected_on == clip.notes.content && self.membership == Some(e.membership));
        let all = edits.map_or_else(Vec::new, bars);
        all.into_iter().filter(|bar| self.selected.contains(&bar.pick)).collect()
    }

    /// What Delete does on the tab: the found notes picked are silenced and the added ones
    /// removed, as one step. `None` when no note of `clip` is picked.
    pub(super) fn delete_key(&self, clip: &AudioClip) -> Option<Action> {
        let changes = erased(&self.picked(clip));
        (!changes.is_empty()).then(|| set_notes(&clip.address, changes))
    }

    /// What a key of the piano roll does on the tab ([`is_note_key`]): it acts on the picked
    /// notes of `clip`, or chooses a tool. Where it can do nothing, the tab says why.
    pub(super) fn key(&mut self, action: &str, clip: &AudioClip) -> Vec<Action> {
        let content = clip.notes.content;
        self.said = None;
        let tool = match action {
            "pianoRoll.tool1" => Some(NoteTool::Select),
            "pianoRoll.tool2" => Some(NoteTool::Draw),
            "pianoRoll.tool4" => Some(NoteTool::Erase),
            "pianoRoll.tool6" => Some(NoteTool::Mute),
            "pianoRoll.draw" => Some(if self.tool == NoteTool::Draw { NoteTool::Select } else { NoteTool::Draw }),
            _ => None,
        };
        if let Some(tool) = tool {
            self.tool = tool;
            return Vec::new();
        }
        let Some(edits) = clip.notes.edits.as_ref() else {
            self.said = Some((content, NO_NOTES));
            return Vec::new();
        };
        if action == "pianoRoll.deselect" {
            self.selected.clear();
            return Vec::new();
        }
        if action == "selection.paste" {
            let at = self.seen.and_then(|seen| seen.paste_at).unwrap_or(self.copied_from);
            let copied = self.copied.clone();
            return self.place(clip, edits, &copied, at, NOTHING_COPIED);
        }
        if matches!(action, "pianoRoll.selectNextNote" | "pianoRoll.selectPreviousNote") {
            self.step_selection(clip, edits, action == "pianoRoll.selectNextNote");
            return Vec::new();
        }
        let picked = self.picked(clip);
        // The rows as high as shows the picked notes, or all of them, with a row to spare at
        // each end, and those notes in the middle.
        if matches!(action, "pianoRoll.zoomSelection" | "pianoRoll.zoomClip") {
            let shown = if picked.is_empty() || action == "pianoRoll.zoomClip" { bars(edits) } else { picked };
            let (low, high) = spanned(&shown);
            if let Some(seen) = self.seen.filter(|seen| seen.rows > 0.0) {
                let count = ((high.ceil() - low.floor()) as f32 + 3.0).max(1.0);
                self.key_height = (seen.rows / count).clamp(KEY_HEIGHT_RANGE.0, KEY_HEIGHT_RANGE.1);
                let middle = ((127.0 - high) as f32 + (127.0 - low) as f32 + 1.0) / 2.0;
                self.scroll = middle * self.key_height - seen.rows / 2.0;
            }
            return Vec::new();
        }
        if picked.is_empty() {
            self.said = Some((content, PICK_FIRST));
            return Vec::new();
        }
        let address = &clip.address;
        match action {
            "selection.copy" | "selection.cut" => {
                let from = picked.iter().map(|bar| bar.start + bar.at).fold(f64::INFINITY, f64::min);
                self.copied = picked
                    .iter()
                    .map(|bar| Copied {
                        after: bar.start + bar.at - from,
                        pitch: bar.pitch(),
                        gain: bar.gain,
                        sounds: bar.sounds,
                    })
                    .collect();
                self.copied_from = from;
                self.copy_made = true;
                let changes = if action == "selection.cut" { erased(&picked) } else { Vec::new() };
                if changes.is_empty() { Vec::new() } else { vec![set_notes(address, changes)] }
            }
            "selection.duplicate" => {
                // The copies start where the last of the picked notes ends, on the next grid line.
                let from = picked.iter().map(|bar| bar.start + bar.at).fold(f64::INFINITY, f64::min);
                let end = picked.iter().map(|bar| bar.start + bar.at + bar.sounds).fold(from, f64::max);
                let copies: Vec<Copied> = picked
                    .iter()
                    .map(|bar| Copied {
                        after: bar.start + bar.at - from,
                        pitch: bar.pitch(),
                        gain: bar.gain,
                        sounds: bar.sounds,
                    })
                    .collect();
                let at = self.line(clip, end, true, false).unwrap_or(end);
                self.place(clip, edits, &copies, at, PICK_FIRST)
            }
            "selection.mute" => {
                // Silenced, or brought back when every one of them is silent.
                let gain = if picked.iter().all(|bar| bar.gain == 0.0) { 1.0 } else { 0.0 };
                let changes = picked.iter().filter(|bar| bar.gain != gain && (gain == 0.0 || bar.gain == 0.0));
                vec![set_notes(address, changes.map(|bar| bar.change(json!({ "gain": gain }))).collect())]
            }
            "pianoRoll.up" | "pianoRoll.down" | "pianoRoll.octaveUp" | "pianoRoll.octaveDown" => {
                let by = match action {
                    "pianoRoll.up" => 1.0,
                    "pianoRoll.down" => -1.0,
                    "pianoRoll.octaveUp" => 12.0,
                    _ => -12.0,
                };
                let limits = picked.iter().map(|bar| {
                    ((-FURTHEST - bar.semitones).max(-bar.pitch()), (FURTHEST - bar.semitones).min(127.0 - bar.pitch()))
                });
                let by = held_to(by, limits);
                let Some(first) = picked.first().filter(|_| by != 0.0) else {
                    self.said = Some((content, NO_FURTHER));
                    return Vec::new();
                };
                self.reveal = true;
                let changes = picked.iter().map(|bar| bar.change(json!({ "semitones": bar.semitones + by })));
                // The first of them is heard where it now sounds.
                vec![
                    hear(address, &Bar { semitones: first.semitones + by, ..*first }),
                    set_notes(address, changes.collect()),
                ]
            }
            "pianoRoll.earlier" | "pianoRoll.later" | "pianoRoll.earlierFine" | "pianoRoll.laterFine" => {
                // A found note sounds from its chord's strike: only the added ones move in time.
                let moved: Vec<&Bar> = picked.iter().filter(|bar| bar.added()).collect();
                let Some(first) = moved.iter().min_by(|a, b| (a.start + a.at).total_cmp(&(b.start + b.at))) else {
                    self.said = Some((content, FOUND_STAYS));
                    return Vec::new();
                };
                let later = matches!(action, "pianoRoll.later" | "pianoRoll.laterFine");
                let from = first.start + first.at;
                let by = self.line(clip, from, later, action.ends_with("Fine")).map_or(0.0, |to| to - from);
                let duration = self.seen.map_or(f64::INFINITY, |seen| seen.duration);
                let limits =
                    moved.iter().map(|b| (-b.at, (duration - b.start - BRIEFEST).min(LENGTHIEST).max(b.at) - b.at));
                let by = held_to(by, limits);
                if by == 0.0 {
                    self.said = Some((content, NO_FURTHER));
                    return Vec::new();
                }
                let changes = moved.iter().map(|bar| bar.change(json!({ "at": round_seconds(bar.at + by) })));
                vec![set_notes(address, changes.collect())]
            }
            "pianoRoll.shorter" | "pianoRoll.longer" | "pianoRoll.shorterFine" | "pianoRoll.longerFine" => {
                let Some(first) = picked.first() else { return Vec::new() };
                let longer = matches!(action, "pianoRoll.longer" | "pianoRoll.longerFine");
                let end = first.start + first.at + first.sounds;
                let by = self.line(clip, end, longer, action.ends_with("Fine")).map_or(0.0, |to| to - end);
                let duration = self.seen.map_or(f64::INFINITY, |seen| seen.duration);
                let limits = picked.iter().map(|b| (BRIEFEST.min(b.sounds) - b.sounds, b.longest(duration) - b.sounds));
                let by = held_to(by, limits);
                if by == 0.0 {
                    self.said = Some((content, NO_FURTHER));
                    return Vec::new();
                }
                let changes = picked.iter().map(|bar| bar.change(json!({ "length": round_seconds(bar.sounds + by) })));
                vec![set_notes(address, changes.collect())]
            }
            _ => Vec::new(),
        }
    }

    /// The grid line next after (`later`) or before `seconds` of `clip`'s file, in file seconds;
    /// with `fine`, or where the tab has drawn no grid, a fine step from it. `None` where that
    /// is no time.
    fn line(&self, clip: &AudioClip, seconds: f64, later: bool, fine: bool) -> Option<f64> {
        let step = self.seen.map(|seen| seen.step).filter(|step| step.is_finite() && *step > 0.0);
        let to = match step.filter(|_| !fine) {
            None => seconds + if later { FINE_STEP } else { -FINE_STEP },
            Some(step) => {
                let beat = beat_at(&super::readable(&clip.view), seconds) / step;
                // A note already on a line goes to the next one.
                let line = if later { (beat + 1e-6).floor() + 1.0 } else { (beat - 1e-6).ceil() - 1.0 };
                seconds_at(&clip.view, line * step)
            }
        };
        to.is_finite().then_some(to)
    }

    /// Adds `copies` to `clip` so that the earliest starts `at` seconds into the file, as one
    /// step, and has them picked once they are there. Each is made from the found note nearest
    /// in pitch of the chord struck last before it; one with no such note within reach, or in a
    /// chord that is full, is left out. Says `none` where there is nothing to add.
    fn place(
        &mut self,
        clip: &AudioClip,
        edits: &NoteEdits,
        copies: &[Copied],
        at: f64,
        none: &'static str,
    ) -> Vec<Action> {
        let content = clip.notes.content;
        if copies.is_empty() {
            self.said = Some((content, none));
            return Vec::new();
        }
        let duration = self.seen.map_or(f64::INFINITY, |seen| seen.duration);
        let mut counts: Vec<usize> = edits.chords.iter().map(|chord| chord.added.len()).collect();
        let (mut changes, mut picks) = (Vec::new(), Vec::new());
        for copy in copies {
            let starts = at + copy.after;
            let index = edits.chords.iter().rposition(|chord| chord.start <= starts + 1e-9).unwrap_or(0);
            let (Some(chord), Some(count)) = (edits.chords.get(index), counts.get_mut(index)) else { continue };
            let nearest = chord
                .notes
                .iter()
                .min_by(|a, b| (f64::from(a.key) - copy.pitch).abs().total_cmp(&(f64::from(b.key) - copy.pitch).abs()));
            let Some(nearest) = nearest else { continue };
            let semitones = copy.pitch - f64::from(nearest.key);
            let after = round_seconds((starts - chord.start).max(0.0));
            let room = duration - chord.start - after;
            if semitones.abs() > FURTHEST || *count >= suhina_session::MAX_ADDED_NOTES {
                continue;
            }
            if !(after <= LENGTHIEST && room >= BRIEFEST) {
                continue;
            }
            let length = round_seconds(copy.sounds.min(room).clamp(BRIEFEST, LENGTHIEST));
            changes.push(json!({
                "chord": index,
                "from": nearest.key,
                "semitones": semitones,
                "at": after,
                "gain": copy.gain,
                "length": length,
            }));
            picks.push((index, Which::Added(*count)));
            *count += 1;
        }
        if changes.is_empty() {
            self.said = Some((content, NO_PLACE));
            return Vec::new();
        }
        if changes.len() < copies.len() {
            self.said = Some((content, SOME_LEFT_OUT));
        }
        self.adding = Some((picks, PATIENCE));
        self.reveal = true;
        vec![set_notes(&clip.address, changes)]
    }

    /// Picks the note after (`next`) or before the picked ones of `clip`, in time and then from
    /// the lowest key: the first or the last where none is picked.
    fn step_selection(&mut self, clip: &AudioClip, edits: &NoteEdits, next: bool) {
        let mut all = bars(edits);
        all.sort_by(|a, b| (a.start + a.at).total_cmp(&(b.start + b.at)).then(a.pitch().total_cmp(&b.pitch())));
        let same = self.selected_on == clip.notes.content && self.membership == Some(edits.membership);
        let picked = |bar: &Bar| same && self.selected.contains(&bar.pick);
        let to = match next {
            true => all.iter().rposition(picked).map_or(0, |at| at + 1),
            false => all.iter().position(picked).map_or(all.len().saturating_sub(1), |at| at.wrapping_sub(1)),
        };
        let Some(bar) = all.get(to) else { return };
        self.selected = std::iter::once(bar.pick).collect();
        self.selected_on = clip.notes.content;
        self.membership = Some(edits.membership);
        self.reveal = true;
    }

    /// The wheel over the tab's rows (`rows`: the key column and the key rows): it scrolls them
    /// up and down, and with Alt, or with Ctrl and Shift, makes them higher or lower around the
    /// pointer. What is left of `zoom` and `scroll` for the editor's time axis.
    pub(super) fn wheel(&mut self, ui: &Ui, rows: Rect, zoom: f32, scroll: Vec2) -> (f32, Vec2) {
        let Some(pointer) = ui.input(|i| i.pointer.hover_pos()).filter(|p| rows.contains(*p)) else {
            return (zoom, scroll);
        };
        let (alt, shift) = ui.input(|i| (i.modifiers.alt, i.modifiers.shift));
        let mut resize = |factor: f32| {
            let height = self.key_height.max(KEY_HEIGHT_RANGE.0);
            let row = (pointer.y - rows.top() + self.scroll) / height;
            self.key_height = (height * factor).clamp(KEY_HEIGHT_RANGE.0, KEY_HEIGHT_RANGE.1);
            self.scroll = row * self.key_height - (pointer.y - rows.top());
        };
        if alt && zoom == 1.0 {
            // Some systems turn Alt and the wheel into a sideways scroll, so either axis counts.
            let steps = if scroll.y == 0.0 { scroll.x } else { scroll.y };
            if steps != 0.0 {
                resize((steps * KEY_ZOOM_PER_POINT).exp());
            }
            return (1.0, Vec2::ZERO);
        }
        if zoom != 1.0 && shift {
            resize(zoom);
            return (1.0, Vec2::ZERO);
        }
        self.scroll -= scroll.y;
        (zoom, Vec2::new(scroll.x, 0.0))
    }

    /// The middle button dragged over the editor takes the rows up and down with it.
    pub(super) fn pan(&mut self, by: f32) {
        self.scroll -= by;
    }

    /// Select all on the tab: every note of `clip` is picked.
    pub(super) fn select_all(&mut self, clip: &AudioClip) {
        let Some(edits) = &clip.notes.edits else { return };
        self.selected = bars(edits).iter().map(|bar| bar.pick).collect();
        self.selected_on = clip.notes.content;
        self.membership = Some(edits.membership);
    }
}

/// Whether `action` is a key the Notes tab takes for its notes while it has the keyboard: the
/// piano roll's edit keys that mean something to the notes of a chord. Delete and Select all
/// are the editor's own keys on every tab, and the grid keys set its grid.
pub fn is_note_key(action: &str) -> bool {
    matches!(
        action,
        "selection.copy"
            | "selection.cut"
            | "selection.paste"
            | "selection.duplicate"
            | "selection.mute"
            | "pianoRoll.deselect"
            | "pianoRoll.up"
            | "pianoRoll.down"
            | "pianoRoll.octaveUp"
            | "pianoRoll.octaveDown"
            | "pianoRoll.earlier"
            | "pianoRoll.later"
            | "pianoRoll.earlierFine"
            | "pianoRoll.laterFine"
            | "pianoRoll.shorter"
            | "pianoRoll.longer"
            | "pianoRoll.shorterFine"
            | "pianoRoll.longerFine"
            | "pianoRoll.selectNextNote"
            | "pianoRoll.selectPreviousNote"
            | "pianoRoll.zoomSelection"
            | "pianoRoll.zoomClip"
            | "pianoRoll.draw"
            | "pianoRoll.tool1"
            | "pianoRoll.tool2"
            | "pianoRoll.tool4"
            | "pianoRoll.tool6"
    )
}

/// What Delete, Cut and the Erase tool make of `notes`: a found note is silenced and an added
/// one removed. The changes of `clip.setNotes`; none where there is nothing left to take.
fn erased(notes: &[Bar]) -> Vec<Value> {
    notes
        .iter()
        .filter(|bar| bar.added() || bar.gain != 0.0)
        .map(|bar| bar.change(if bar.added() { json!({ "remove": true }) } else { json!({ "gain": 0.0 }) }))
        .collect()
}

/// Seconds to a millionth, so a value made of grid steps sends no float noise.
fn round_seconds(seconds: f64) -> f64 {
    (seconds * 1e6).round() / 1e6
}

/// Which note of a chord: a found one by its key, an added one by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Which {
    Found(u8),
    Added(usize),
}

/// A note of the clip: its chord, counted from 0, and which of the chord's notes.
type Pick = (usize, Which);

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
const NO_NOTES: &str = "The clip has no notes yet: click Find notes first";
const PICK_FIRST: &str = "No note is picked: click one, or drag across several";
const NOTHING_COPIED: &str = "No notes are copied: pick notes and copy them first";
const NO_PLACE: &str = "No room for the notes there: a note is added within two octaves of a chord's notes";
const SOME_LEFT_OUT: &str = "Some notes were left out: too far from the chord's notes, or the chord is full";
const NO_FURTHER: &str = "The picked notes go no further that way";
const FOUND_STAYS: &str = "A found note sounds from its chord's strike: only an added note moves in time";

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
    /// How far the rows were scrolled when the pointer took it.
    scroll: f32,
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
    /// The placement that requested this search, even if another clip shares its content.
    clip: ClipId,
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
    /// The key rows, under the strip to the editor's bottom, and the key column left of them.
    pub rows: Rect,
    pub keys: Rect,
    /// The keys' style and names, as the piano roll has them, and the keys' labels.
    pub key_look: (PianoKeyStyle, PianoKeyNames),
    pub keymap: &'a crate::settings::keymap::Keymap,
    pub header: Rect,
    /// Where the header's tabs begin and end.
    pub tabs_left: f32,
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

/// The lowest and the highest pitch of `bars`, where they were found and where they sound now:
/// what the rows are brought to the middle for. The rows of a clip without notes where there
/// are none.
fn spanned(bars: &[Bar]) -> (f64, f64) {
    let found = bars.iter().filter(|bar| !bar.added()).map(|bar| f64::from(bar.key));
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for pitch in found.chain(bars.iter().map(Bar::pitch)) {
        (low, high) = (low.min(pitch), high.max(pitch));
    }
    if low.is_finite() && high.is_finite() { (low, high) } else { EMPTY_ROWS }
}

/// The strip for the file's waveform and the key rows under it, in what the tab has under the
/// ruler.
pub(super) fn split(below: Rect) -> (Rect, Rect) {
    below.split_top_bottom_at_y(below.top() + (below.height() / 4.0).min(WAVE_HEIGHT))
}

/// The scroll that shows `from` to `to` (points down the rows) in rows `size` high now at
/// `scroll`: unchanged when they are in view, else the least move, with a little room where
/// there is some; a span higher than the rows shows its top.
fn shown_span(scroll: f32, size: f32, from: f32, to: f32) -> f32 {
    let room = REVEAL_ROOM.min(((size - (to - from)) / 2.0).max(0.0));
    if to - from + 2.0 * room > size || from - room < scroll {
        from - room
    } else if to + room > scroll + size {
        to + room - size
    } else {
        scroll
    }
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
fn text_tool(ui: &Ui, painter: &egui::Painter, cell: Rect, index: usize, text: &str, name: &str) -> egui::Response {
    tool_with_room(ui, painter, cell, index, text, name, 0.0)
}

/// [`text_tool`] with `room` points kept free of its words at its right end, for a menu's chevron.
fn tool_with_room(
    ui: &Ui,
    painter: &egui::Painter,
    cell: Rect,
    index: usize,
    text: &str,
    name: &str,
    room: f32,
) -> egui::Response {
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
    let words = Rect::from_min_max(cell.min, Pos2::new(cell.right() - room, cell.bottom()));
    widgets::text_in(painter, words, Align2::CENTER_CENTER, text, theme::ui_font(theme::TEXT_SMALL), color);
    if room > 0.0 {
        widgets::chevron(painter, Pos2::new(cell.right() - 9.0, cell.center().y), true, color);
    }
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
    if clip.notes.reversed {
        widgets::text_in(
            painter,
            f.rows,
            Align2::CENTER_CENTER,
            "Turn off Reverse to edit notes",
            theme::ui_font(theme::TEXT_SMALL),
            title_ink(),
        );
        return;
    }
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
    state.notes.said = state.notes.said.filter(|said| said.0 == content);
    // A search this view asked for: taken when ready, forgotten when it failed or never began.
    if let Some(waiting) = state.notes.waiting.filter(|w| w.content == content && w.clip == clip.id) {
        match search.filter(|s| Some(s.job) != waiting.after) {
            Some(s) if s.phase == SearchPhase::Ready => {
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
    let now = edits.map(|e| e.membership);
    let mut selected = std::mem::take(&mut state.notes.selected);
    let waited = state.notes.adding.take();
    if state.notes.selected_on != content || state.notes.membership != now {
        let same = state.notes.selected_on == content;
        let adding = waited.map_or_else(Vec::new, |(picks, _)| picks);
        selected = adding.into_iter().filter(|pick| same && bars.iter().any(|bar| bar.pick == *pick)).collect();
        state.notes.selected_on = content;
        state.notes.membership = now;
        state.notes.drag = None;
        state.notes.band = None;
    } else {
        // The command that adds the note runs after the frame: it is waited for a few frames.
        state.notes.adding = waited.and_then(|(picks, frames)| Some((picks, frames.checked_sub(1)?)));
    }
    // Where each lay in the frame before: there it is taken.
    let held = state.notes.drag;
    let laid: Vec<Bar> = bars.iter().map(|bar| held.map_or(*bar, |drag| drag.moved(bar, &selected))).collect();

    // The rows: every key, the highest at the top, each as high as the tab's rows are, as in
    // the piano roll; the wheel scrolls them. When a clip comes on show, and when a search first
    // gives it notes, its notes are in the middle, in rows as high as the piano roll's, or lower
    // where that shows more of them (no lower than [`LEAST_FITTED`]). After that the rows stay
    // as they are put, so a note dragged up or down goes over rows that keep still.
    if state.notes.key_height.is_nan() || state.notes.key_height < KEY_HEIGHT_RANGE.0 {
        state.notes.key_height = DEFAULT_KEY_HEIGHT;
    }
    if state.notes.centered != Some((content, edits.is_some())) {
        state.notes.centered = Some((content, edits.is_some()));
        let (low, high) = spanned(&bars);
        let count = ((high.ceil() - low.floor()) as f32 + 3.0).max(1.0);
        let fitted = (f.rows.height() / count).clamp(LEAST_FITTED, DEFAULT_KEY_HEIGHT);
        state.notes.key_height = fitted;
        let middle = ((127.0 - high) as f32 + (127.0 - low) as f32 + 1.0) / 2.0;
        state.notes.scroll = middle * fitted - f.rows.height() / 2.0;
    }
    let height = state.notes.key_height;
    let down_to = |pitch: f64| ((127.0 - pitch) as f32) * height;
    // A key moved the picked notes, or pasted some: the rows show them.
    if std::mem::take(&mut state.notes.reveal) {
        let pitches = laid.iter().filter(|bar| selected.contains(&bar.pick)).map(Bar::pitch);
        let (low, high) = pitches.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| (low.min(p), high.max(p)));
        if low.is_finite() && high.is_finite() {
            let (from, to) = (down_to(high), down_to(low) + height);
            state.notes.scroll = shown_span(state.notes.scroll, f.rows.height(), from, to);
        }
    }
    // A drag that holds the pointer at the rows' top or bottom edge, or past it, scrolls them
    // that way, faster the further past it is: a note is taken further than the rows on show.
    if (state.notes.drag.is_some_and(|drag| !drag.end) || state.notes.band.is_some())
        && let Some(p) = ui.input(|i| i.pointer.latest_pos())
    {
        let speed = |past: f32| (past.max(0.0) / 2.0 + 2.0).min(40.0);
        if p.y > f.rows.bottom() - EDGE {
            state.notes.scroll += speed(p.y - f.rows.bottom());
            ui.ctx().request_repaint();
        } else if p.y < f.rows.top() + EDGE {
            state.notes.scroll -= speed(f.rows.top() - p.y);
            ui.ctx().request_repaint();
        }
    }
    let furthest = (128.0 * height - f.rows.height()).max(0.0);
    state.notes.scroll = if state.notes.scroll.is_finite() { state.notes.scroll.max(0.0).min(furthest) } else { 0.0 };
    let scroll = state.notes.scroll;
    let tool = state.notes.tool;
    let top_of = |pitch: f64| f.rows.top() - scroll + down_to(pitch);
    let row_at = |p: Pos2| (127.0 - ((p.y - f.rows.top() + scroll) / height).floor()).clamp(0.0, 127.0) as u8;
    // The keys on show, lowest and highest.
    let (low, high) =
        (row_at(Pos2::new(f.rows.left(), f.rows.bottom() - 0.5)), row_at(Pos2::new(f.rows.left(), f.rows.top() + 0.5)));
    let base = RowBase::look();
    for row_key in low..=high {
        let top = top_of(f64::from(row_key));
        let row = Rect::from_min_size(Pos2::new(f.rows.left(), top), Vec2::new(f.rows.width(), height));
        let row = row.intersect(f.rows);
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
            let from = Pos2::new(p.x, p.y + scroll);
            state.notes.band = Some((from, if shift { selected.clone() } else { BTreeSet::new() }));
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
    // With the Draw tool a click on an empty row adds a note there, and moves nothing else.
    let draws = tool == NoteTool::Draw
        && edits.is_some()
        && rows.clicked()
        && rows.interact_pointer_pos().is_some_and(|p| f.rows.contains(p));
    if rows.clicked() && !rows.double_clicked() {
        state.span = None;
        if !shift {
            selected.clear();
        }
        // As on the Sample tab, an arrangement clip's play start moves to the click, on the grid
        // (Alt: free); a double-click's second press moves nothing again.
        let start = rows
            .interact_pointer_pos()
            .filter(|_| !draws && !clip.endless && presses(&rows) == 1)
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
                state.adding = Some((vec![(chord, Which::Added(index))], PATIENCE));
                selected.clear();
                state.said = None;
            }
            Err(why) => state.said = Some((content, why)),
        }
    };
    // With the Draw tool every click adds; with Select a double-click does.
    let adds = if tool == NoteTool::Draw { draws } else { tool == NoteTool::Select && rows.double_clicked() };
    if adds
        && let Some(p) = rows.interact_pointer_pos()
        && f.rows.contains(p)
    {
        add(p, &mut selected, &mut state.notes);
    }
    if rows.secondary_clicked() {
        state.notes.menu_at = rows.interact_pointer_pos();
    }
    // What a menu's choice asks of the picked notes, done once this frame's picks are kept: a
    // key's action, or a paste at a time of the file.
    let mut menu_key: Option<&'static str> = None;
    let mut paste_here: Option<f64> = None;
    if let (Some(edits), Some(p)) = (edits, state.notes.menu_at.filter(|p| f.rows.contains(*p))) {
        let again = with_key(edits, seconds_at(&clip.view, (f.beat_at_x)(p.x)), row_at(p));
        let copied = !state.notes.copied.is_empty();
        let paste_key = f.keymap.label("selection.paste");
        let chosen = egui::Popup::context_menu(&rows)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .style(egui::containers::menu::menu_style)
            .show(|ui| {
                use crate::kit::menu;
                let adds = menu::action(ui, "Add a note here", None, true).clicked();
                let pastes = menu::action(ui, "Paste here", paste_key.as_deref(), copied).clicked();
                let words = format!("Find a note on {} in this chord", key_name(row_at(p)));
                let finds = menu::action(ui, &words, None, !running && again.is_some()).clicked();
                if adds || pastes || finds {
                    ui.close();
                }
                (adds, pastes, finds)
            })
            .map(|shown| shown.inner);
        match (chosen, again) {
            (Some((true, _, _)), _) => add(p, &mut selected, &mut state.notes),
            // The copied notes from the grid line before the pointer (off the grid: under it).
            (Some((_, true, _)), _) => {
                let beat = (f.beat_at_x)(p.x);
                let on_grid = !f.free && f.step.is_finite() && f.step > 0.0;
                let line = if on_grid { (beat / f.step).floor() * f.step } else { beat };
                paste_here = Some(seconds_at(&clip.view, line).max(0.0)).filter(|at| at.is_finite());
            }
            (Some((_, _, true)), Some((range, keys))) => {
                state.notes.waiting = Some(find(actions, address, (clip.id, content, after), range, Some(keys)));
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
            if tool.moves()
                && response.drag_started_by(egui::PointerButton::Primary)
                && let Some(press) = pressed
            {
                if !selected.contains(&pick) {
                    if !shift {
                        selected.clear();
                    }
                    selected.insert(pick);
                }
                state.notes.drag =
                    Some(Drag { held: pick, end: at_end, press, semitones: 0.0, seconds: 0.0, heard: 0.0, scroll });
                // The note taken is heard as it is, and again on every key the drag takes it to.
                if !at_end {
                    actions.push(hear(address, bar));
                }
            }
        }
        if body.clicked() {
            match tool {
                // The Erase tool silences a found note and removes an added one.
                NoteTool::Erase => {
                    let changes = erased(std::slice::from_ref(bar));
                    if !changes.is_empty() {
                        actions.push(set_notes(address, changes));
                    }
                    if bar.added() {
                        selected.clear();
                    }
                }
                // The Mute tool silences a note or brings it back.
                NoteTool::Mute => {
                    let gain = if bar.gain == 0.0 { 1.0 } else { 0.0 };
                    actions.push(set_notes(address, vec![bar.change(json!({ "gain": gain }))]));
                }
                NoteTool::Select | NoteTool::Draw if !shift => {
                    actions.push(hear(address, bar));
                    selected.clear();
                    selected.insert(pick);
                }
                NoteTool::Select | NoteTool::Draw => {
                    if !selected.remove(&pick) {
                        selected.insert(pick);
                    }
                }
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
                    // The rows may have scrolled under the pointer since it took the note.
                    let to = bar.semitones - f64::from((p.y - drag.press.y + scroll - drag.scroll) / height);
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
        if tool == NoteTool::Select && body.double_clicked() {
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
            let icon = match (tool.moves(), bar.added()) {
                (false, _) => egui::CursorIcon::PointingHand,
                (true, true) => egui::CursorIcon::Move,
                (true, false) => egui::CursorIcon::ResizeVertical,
            };
            ui.ctx().set_cursor_icon(icon);
        }
        // The menu's choices change the note it was opened on, or all that are picked with it.
        let chosen = egui::Popup::context_menu(&body)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .style(egui::containers::menu::menu_style)
            .show(|ui| {
                let group: Vec<Bar> = match selected.contains(&pick) {
                    true => bars.iter().filter(|other| selected.contains(&other.pick)).copied().collect(),
                    false => vec![*bar],
                };
                let chord = chords.get(pick.0);
                let at = Menu {
                    clip: clip.id,
                    address,
                    bar,
                    group: &group,
                    chord,
                    running,
                    content,
                    after,
                    keymap: f.keymap,
                };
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
            // A key's action is of the picked notes: a note the menu was opened on unpicked
            // becomes the one picked.
            if chosen.key.is_some() && !selected.contains(&pick) {
                selected = std::iter::once(pick).collect();
            }
            menu_key = chosen.key.or(menu_key);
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
        let reach = Rect::from_two_pos(Pos2::new(from.x, from.y - scroll), p);
        selected = before.clone();
        selected.extend(bars.iter().zip(&rects).filter(|(_, rect)| rect.intersects(reach)).map(|(bar, _)| bar.pick));
        band = Some(reach.intersect(f.rows));
    }
    if rows.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
        state.notes.band = None;
    }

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
    state.notes.selected = selected;
    if let Some(action) = menu_key {
        actions.extend(state.notes.key(action, clip));
    }
    if let (Some(at), Some(edits)) = (paste_here, edits) {
        let copied = state.notes.copied.clone();
        actions.extend(state.notes.place(clip, edits, &copied, at, NOTHING_COPIED));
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

    // The key column down the left edge, as the piano roll draws it: the key under the pointer
    // is lit, and a click on a key picks the notes that sound on it (Shift: as well).
    if f.keys.width() >= 1.0 {
        let column = ui.interact(f.keys, egui::Id::unique(("audio-editor-note-keys", &key)), Sense::click());
        column.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, "Chord note keys"));
        let over = ui.input(|i| i.pointer.hover_pos()).filter(|p| f.keys.contains(*p) || f.rows.contains(*p));
        let y_of = |key: u8| top_of(f64::from(key));
        draw_key_column(painter, f.keys, f.key_look, height, &y_of, (low, high), over.map(row_at));
        if column.clicked()
            && let Some(p) = column.interact_pointer_pos()
        {
            let on = row_at(p);
            let mut picked = if shift { state.notes.selected.clone() } else { BTreeSet::new() };
            picked.extend(laid.iter().filter(|bar| bar.pitch().round() == f64::from(on)).map(|bar| bar.pick));
            state.notes.selected = picked;
        }
        let edge = theme::hairline(hint_ink().gamma_multiply(0.5));
        painter.vline(f.keys.right() - 0.5, f.keys.top()..=f.keys.bottom(), edge);
    }
    // What the keys need of this frame: the file's length, the grid, and where a paste goes
    // (the time selection's start, else the play start).
    let paste_at = state.span.map(|span| span.0).or(f.start_marker).map(|beat| seconds_at(&clip.view, beat));
    let paste_at = paste_at.filter(|at| at.is_finite());
    state.notes.seen = Some(Seen { duration: f.duration, step: f.step, paste_at, rows: f.rows.height() });

    // What the search is doing, how it ended where it gave no notes, why a step did nothing, or
    // what there is to do where no notes are yet.
    let progress = search.filter(|_| running).map(|s| match s.total {
        0 => "Finding notes…".to_owned(),
        total => format!("Finding notes… {} %", (s.done * 100 / total).min(100)),
    });
    let ended = search.and_then(|s| match (s.phase, &s.message) {
        (SearchPhase::Ready, Some(message)) if edits.is_some() => Some(message.clone()),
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
    let right = std::cell::Cell::new(f.header.right() - 4.0);
    // A cell `width` wide left of those laid so far; none where it would reach the tabs.
    let cell_of = |width: f32| {
        let left = right.get() - width;
        (left >= f.tabs_right + 8.0).then(|| {
            right.set(left - 3.0);
            Rect::from_min_size(Pos2::new(left, f.header.center().y - cell_height / 2.0), Vec2::new(width, cell_height))
        })
    };
    let cell = |ui: &Ui, text: &str| cell_of(widgets::text_width(ui, text, font.clone()) + 14.0);
    let mut asked = false;
    if running {
        if let Some(rect) = cell(ui, "Cancel")
            && text_tool(ui, painter, rect, 0, "Cancel", "Cancel the note search").clicked()
        {
            actions.push(Action::new("clip.cancelNoteSearch", json!({})));
            state.notes.waiting = None;
        }
    } else if let Some(rect) = cell(ui, "Find notes") {
        asked = text_tool(ui, painter, rect, 0, "Find notes", "Find notes").clicked();
    }
    if empty {
        let size = Vec2::new(widgets::text_width(ui, "Find notes", font.clone()) + 28.0, cell_height + 4.0);
        let rect = Rect::from_center_size(chip_center + Vec2::new(0.0, 28.0), size);
        if f.rows.contains_rect(rect) {
            asked |= text_tool(ui, painter, rect, 2, "Find notes", "Find the notes of this clip").clicked();
        }
    }
    if asked {
        match search_range(&f, state.span) {
            Some(range) => {
                state.notes.waiting = Some(find(actions, address, (clip.id, content, after), range, None));
                state.notes.said = None;
            }
            None => state.notes.said = Some((content, TOO_SHORT)),
        }
    }
    let clear = edits.is_some()
        && cell(ui, "Clear")
            .is_some_and(|rect| text_tool(ui, painter, rect, 1, "Clear", "Clear the found notes").clicked());
    state.notes.apply_search(actions, address, clip.id, running, clear);
    // The grid the notes snap to, as on the Sample tab: a click opens the grid's entries.
    let value = super::step_label(f.step, clip.bar_beats);
    if let Some(rect) = cell_of(widgets::text_width(ui, &value, font.clone()) + 28.0) {
        let name = format!("Editor grid: {value}");
        let response = tool_with_room(ui, painter, rect, 3, &value, &name, 14.0);
        if let Some(grid) = super::grid_popup(&response, state.grid, f.keymap) {
            state.grid = grid;
        }
    }
    // The piano roll's tools that mean something here and its clipboard buttons at the header's
    // left end, as it draws them, each with the key it has; the file's name gives them the room
    // ([`ICONS_WIDTH`]). The buttons do what their keys do. One that would reach the tabs is
    // left out.
    let icons = ButtonPaint { ui, painter, keymap: f.keymap, scale: 1.0 };
    let mut left = f.header.left() + ICONS_INSET;
    let mut icon = |gap: f32| {
        let at = left + gap;
        (at + ICON_WIDTH <= f.tabs_left - 8.0).then(|| {
            left = at + ICON_WIDTH + 1.0;
            Rect::from_min_size(
                Pos2::new(at, f.header.center().y - cell_height / 2.0),
                Vec2::new(ICON_WIDTH, cell_height),
            )
        })
    };
    for (own, button) in NoteTool::ALL {
        if let Some(rect) = icon(0.0)
            && icons.place(rect, button, state.notes.tool == own, true)
        {
            state.notes.tool = own;
        }
    }
    let any = !state.notes.selected.is_empty();
    let copied = !state.notes.copied.is_empty();
    let clipboard = [
        (IconButton::Cut, "selection.cut", any),
        (IconButton::Copy, "selection.copy", any),
        (IconButton::Paste, "selection.paste", copied),
        (IconButton::Duplicate, "selection.duplicate", any),
    ];
    for (index, (button, action, active)) in clipboard.into_iter().enumerate() {
        if let Some(rect) = icon(if index == 0 { ICONS_GAP } else { 0.0 })
            && icons.place(rect, button, false, active && edits.is_some())
        {
            actions.extend(state.notes.key(action, clip));
        }
    }
}

/// Asks for a search of `range` (file seconds) for `keys`, or for the notes there are. What the
/// view then waits for.
fn find(
    actions: &mut Vec<Action>,
    address: &Value,
    (clip, content, after): (ClipId, Option<ContentId>, Option<u64>),
    range: (f64, f64),
    keys: Option<Vec<u8>>,
) -> Waiting {
    let mut params = json!({ "start": range.0, "end": range.1 });
    if let Some(keys) = keys {
        params["keys"] = json!(keys);
    }
    actions.push(Action::new("clip.findNotes", with_address(address, params)));
    Waiting { clip, content, after, frames: 0 }
}

/// What a note's right-click menu is opened on: the clip, the note, the notes its choices
/// change (the note alone, or all that are picked with it), the note's chord and the search.
struct Menu<'a> {
    clip: ClipId,
    address: &'a Value,
    bar: &'a Bar,
    group: &'a [Bar],
    chord: Option<&'a AudioChord>,
    running: bool,
    content: Option<ContentId>,
    after: Option<u64>,
    keymap: &'a crate::settings::keymap::Keymap,
}

/// What a choice of a note's menu leaves the view to do: a search to wait for, whether notes
/// were removed, and a key's action for the notes the menu is of.
#[derive(Default)]
struct Chosen {
    waiting: Option<Waiting>,
    removed: bool,
    key: Option<&'static str>,
}

/// A note's right-click menu.
fn note_menu(ui: &mut Ui, at: &Menu<'_>, actions: &mut Vec<Action>) -> Chosen {
    use crate::kit::menu;
    let mut chosen = Chosen::default();
    let pick = |ui: &mut Ui, text: &str, enabled: bool| {
        let clicked = menu::action(ui, text, None, enabled).clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    let (bar, group) = (at.bar, at.group);
    if group.len() > 1 {
        menu::heading(ui, &format!("{} notes", group.len()));
    }
    // The clipboard, as the keys and the header's buttons have it.
    for (text, action) in [("Cut", "selection.cut"), ("Copy", "selection.copy"), ("Duplicate", "selection.duplicate")] {
        let key = at.keymap.label(action);
        if menu::action(ui, text, key.as_deref(), true).clicked() {
            ui.close();
            chosen.key = Some(action);
        }
    }
    menu::separator(ui);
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
                chosen.waiting = Some(find(actions, at.address, (at.clip, at.content, at.after), range, Some(left)));
            }
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_supersedes_a_running_or_just_finished_search() {
        let clip = ClipId(17);
        let address = json!({"clip":17});
        for running in [true, false] {
            let waiting = running.then_some(Waiting { clip, content: Some(ContentId(1)), after: None, frames: 0 });
            let mut state = NotesState { waiting, taken: (!running).then_some(2), ..Default::default() };
            let mut actions = Vec::new();
            state.apply_search(&mut actions, &address, clip, running, true);
            state.apply_search(&mut actions, &address, clip, false, false);
            assert!(state.waiting.is_none() && state.taken.is_none());
            assert_eq!(
                actions.iter().map(|action| action.id).collect::<Vec<_>>(),
                ["clip.cancelNoteSearch", "clip.clearNotes"]
            );
        }
    }
}
