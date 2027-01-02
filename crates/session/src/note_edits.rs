// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Experimental: the notes of the struck chords in an audio clip, found on a worker and edited
//! in place (`clip.findNotes`, `clip.takeNotes`, `clip.setNote`, `clip.setNotes`, `clip.addNote`,
//! `clip.removeNote`, `clip.clearNotes`).
//!
//! The notes and their edits are kept on the clip's content as the `suhina/note_edits`
//! extension, so undo and the project file carry them. The edited sound is a file of its own in
//! [`FOLDER`] next to the project file, which the content's audio lane points at; the file the
//! notes were found in stays as it was and is named in the extension, so every edit starts from
//! it again. A search runs on one worker per session and changes nothing: `clip.takeNotes` puts
//! what it found on the clip.
//!
//! A search without keys splits its range at the strikes in it, and each stretch from a strike
//! to the next is a chord of its own, measured and edited apart from the others.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use serde_json::{Value, json};
use suhina_engine::AudioData;
use suhina_instrument_analysis::chord_edit::{self, Added, Analysis, Edit};
use suhina_instrument_analysis::modal::{self, Report, SourceNote};
use suhina_model::{AudioRegion, ClipContent, ContentId, Extension, LaneData};

use crate::commands::Args;
use crate::{CommandError, Session};

/// The folder next to the project file that edited notes' audio is written to.
pub(crate) const FOLDER: &str = "Note edits";
const EXTENSION: &str = "note_edits";
const VERSION: u64 = 1;
/// The most notes a chord is split into, the most chords a clip has, and the most bytes their
/// extension may hold.
pub const MAX_NOTES: usize = 16;
pub const MAX_CHORDS: usize = 32;
const MAX_BYTES: usize = 256 * 1024;
/// The most notes added to one chord.
pub const MAX_ADDED: usize = 16;
/// A chord's range in its file: at least and at most this long, in seconds.
const MIN_SECONDS: f64 = 0.1;
const MAX_SECONDS: f64 = 20.0;
/// The longest range one search splits into chords, in seconds.
pub const MAX_RANGE_SECONDS: f64 = 120.0;
/// How far a note may be moved, in semitones, and how much louder it may be made.
pub const MAX_SEMITONES: f64 = 24.0;
pub const MAX_GAIN: f64 = 4.0;
/// The shortest a note may be made, in seconds; the longest is a chord's longest, [`MAX_LENGTH`].
pub const MIN_LENGTH: f64 = 0.02;
pub const MAX_LENGTH: f64 = MAX_SECONDS;
/// Two lengths this close, in seconds, are the same length.
const SAME_LENGTH: f64 = 1e-6;
/// The key the fit starts looking from; a chord's notes are found around any key.
const REFERENCE_KEY: u8 = 60;
/// Two strikes are told apart when they are at least this far from each other, in seconds.
const STRIKE_GAP: f64 = 0.12;
/// A note that rings on into the next chord sounds at least this long in it, in seconds, so
/// that how long it sounds says which chords it reaches.
const RUNG_LEAST: f64 = 0.02;
/// A note rings on into the next chord when it still sounds this close to its chord's end, and
/// two chords follow each other when the gap between them is at most [`JOINED`], in seconds.
const RUNG_CLOSE: f64 = 0.03;
const JOINED: f64 = 0.05;
/// What a search's progress counts each chord as.
const PROGRESS_STEPS: usize = 1000;

static NEXT_JOB: AtomicU64 = AtomicU64::new(1);

/// One note of a chord in an audio clip: what was found, and what the user made of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioNote {
    pub key: u8,
    pub f0_hz: f64,
    pub inharmonicity: f64,
    /// How loud it starts, in the file's sample units.
    pub level: f64,
    /// How long it sounds from the chord's start: past the chord's end when it rings on under
    /// the chords struck after it.
    pub seconds: f64,
    /// The edit: semitones up or down, a linear gain (0 mutes), and the seconds from the chord's
    /// start it sounds for: shorter than it was found lets it go early, longer slows its decay
    /// (as long as it was found without one).
    pub semitones: f64,
    pub gain: f64,
    pub length: Option<f64>,
}

impl AudioNote {
    pub fn edited(&self) -> bool {
        self.semitones != 0.0 || self.gain != 1.0 || self.length.is_some()
    }

    /// How long it sounds now: as long as it was found, or as it was made.
    pub fn sounds(&self) -> f64 {
        self.length.unwrap_or(self.seconds)
    }
}

/// A note added to a chord: the found note on `from` played once more, `semitones` from where it
/// was found, at a linear `gain`, from `at` seconds after the chord's strike, for `length`
/// seconds (as long as the note it is made from was found, without one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AddedNote {
    pub from: u8,
    pub semitones: f64,
    pub gain: f64,
    pub at: f64,
    pub length: Option<f64>,
}

impl AddedNote {
    /// The pitch it sounds at, as a key with a fraction.
    pub fn pitch(&self) -> f64 {
        f64::from(self.from) + self.semitones
    }
}

/// One struck chord of an audio clip's file: its range in the file in seconds, from its strike,
/// and its notes with their edits.
#[derive(Debug, Clone, PartialEq)]
pub struct Chord {
    pub start: f64,
    pub end: f64,
    pub notes: Vec<AudioNote>,
    /// The notes added to it, in the order they were added.
    pub added: Vec<AddedNote>,
}

impl Chord {
    fn frames(&self, rate: u32) -> Range<usize> {
        let at = |seconds: f64| (seconds * f64::from(rate)).round() as usize;
        at(self.start)..at(self.end)
    }

    fn seconds(&self) -> f64 {
        self.end - self.start
    }

    /// The notes added to it, as they are played: one as long as the note it is made from,
    /// which rings on past the chord, is told how long that is.
    fn added(&self) -> Vec<Added> {
        let added = |n: &AddedNote| {
            let found = self.source(n).map(|note| note.seconds).filter(|found| *found > self.seconds());
            Added { from: n.from, semitones: n.semitones, gain: n.gain, at: n.at, length: n.length.or(found) }
        };
        self.added.iter().map(added).collect()
    }

    /// The found note an added one is made from.
    pub fn source(&self, added: &AddedNote) -> Option<&AudioNote> {
        self.notes.iter().find(|note| note.key == added.from)
    }

    /// How long an added note sounds: as it was made, else as long as its source was found.
    pub fn sounds(&self, added: &AddedNote) -> f64 {
        added.length.unwrap_or_else(|| self.source(added).map_or(0.0, |note| note.seconds))
    }

    fn json(&self) -> Value {
        let notes: Vec<Value> = self
            .notes
            .iter()
            .map(|n| {
                json!({
                    "key": n.key, "hz": n.f0_hz, "level": n.level, "seconds": n.seconds,
                    "semitones": n.semitones, "gain": n.gain, "length": n.length,
                })
            })
            .collect();
        let added: Vec<Value> = self
            .added
            .iter()
            .map(|n| {
                json!({
                    "from": n.from, "pitch": n.pitch(), "semitones": n.semitones, "gain": n.gain,
                    "at": n.at, "length": n.length, "seconds": self.sounds(n),
                })
            })
            .collect();
        json!({ "start": self.start, "end": self.end, "notes": notes, "added": added })
    }
}

/// The chords found in an audio clip's file, in the order they are struck, with their edits.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteEdits {
    /// Changes when a search or a structural edit can give a note index a new meaning.
    pub membership: u64,
    /// The pool key of the file the notes were found in, and its absolute path if it had one.
    pub source: String,
    pub source_absolute: Option<String>,
    pub chords: Vec<Chord>,
}

impl NoteEdits {
    /// What `content` carries, if it carries notes that read whole.
    pub fn of(content: &ClipContent) -> Option<Self> {
        let data = &content.extensions.0.iter().find(|e| e.format == "suhina" && e.key == EXTENSION)?.data;
        if data.len() > MAX_BYTES {
            return None;
        }
        let value: Value = serde_json::from_slice(data).ok()?;
        if value.get("version")?.as_u64()? != VERSION {
            return None;
        }
        let number = |value: &Value, low: f64, high: f64| value.as_f64().filter(|x| (low..=high).contains(x));
        let list = value.get("chords")?.as_array().filter(|list| (1..=MAX_CHORDS).contains(&list.len()))?;
        let mut chords: Vec<Chord> = Vec::with_capacity(list.len());
        for item in list {
            // The chords follow each other in the file.
            let after = chords.last().map_or(0.0, |chord| chord.end);
            let start = number(item.get("start")?, after, f64::MAX)?;
            let end = number(item.get("end")?, start, f64::MAX)?;
            let list = item.get("notes")?.as_array().filter(|list| list.len() <= MAX_NOTES)?;
            let mut notes = Vec::with_capacity(list.len());
            for item in list {
                let field = |index: usize, low: f64, high: f64| number(item.get(index)?, low, high);
                let key = field(0, 0.0, 127.0).filter(|key| key.fract() == 0.0)? as u8;
                if notes.iter().any(|note: &AudioNote| note.key == key) {
                    return None;
                }
                let length = match item.get(7) {
                    None | Some(Value::Null) => None,
                    Some(_) => Some(field(7, MIN_LENGTH, MAX_SECONDS)?),
                };
                notes.push(AudioNote {
                    key,
                    f0_hz: field(1, 1.0, 30_000.0)?,
                    inharmonicity: field(2, 0.0, 0.1)?,
                    level: field(3, 0.0, 1e6)?,
                    seconds: field(4, 0.0, MAX_SECONDS)?,
                    semitones: field(5, -MAX_SEMITONES, MAX_SEMITONES)?,
                    gain: field(6, 0.0, MAX_GAIN)?,
                    length,
                });
            }
            // Added notes are left out of a file written before there were any.
            let list = match item.get("added") {
                None | Some(Value::Null) => &[][..],
                Some(list) => list.as_array().filter(|list| list.len() <= MAX_ADDED)?.as_slice(),
            };
            let mut added = Vec::with_capacity(list.len());
            for item in list {
                let field = |index: usize, low: f64, high: f64| number(item.get(index)?, low, high);
                let from = field(0, 0.0, 127.0).filter(|key| key.fract() == 0.0)? as u8;
                if !notes.iter().any(|note| note.key == from) {
                    return None;
                }
                let length = match item.get(4) {
                    None | Some(Value::Null) => None,
                    Some(_) => Some(field(4, MIN_LENGTH, MAX_SECONDS)?),
                };
                added.push(AddedNote {
                    from,
                    semitones: field(1, -MAX_SEMITONES, MAX_SEMITONES)?,
                    gain: field(2, 0.0, MAX_GAIN)?,
                    at: field(3, 0.0, MAX_SECONDS)?,
                    length,
                });
            }
            chords.push(Chord { start, end, notes, added });
        }
        Some(Self {
            membership: value.get("membership").and_then(Value::as_u64).unwrap_or_default(),
            source: value.get("source")?.as_str()?.to_owned(),
            source_absolute: value.get("absolute").and_then(Value::as_str).map(str::to_owned),
            chords,
        })
    }

    /// As the extension keeps them; refused when they take more room than is read back.
    fn encoded(&self) -> Result<Vec<u8>, CommandError> {
        let chords: Vec<Value> = self
            .chords
            .iter()
            .map(|chord| {
                let notes: Vec<Value> = chord
                    .notes
                    .iter()
                    .map(|n| {
                        json!([n.key, n.f0_hz, n.inharmonicity, n.level, n.seconds, n.semitones, n.gain, n.length])
                    })
                    .collect();
                let mut value = json!({ "start": chord.start, "end": chord.end, "notes": notes });
                if !chord.added.is_empty() {
                    let added = |n: &AddedNote| json!([n.from, n.semitones, n.gain, n.at, n.length]);
                    value["added"] = chord.added.iter().map(added).collect();
                }
                value
            })
            .collect();
        let value = json!({
            "version": VERSION,
            "membership": self.membership,
            "source": self.source,
            "absolute": self.source_absolute,
            "chords": chords,
        });
        let data = value.to_string().into_bytes();
        if data.len() > MAX_BYTES {
            return Err("the clip's chords hold more notes than a clip keeps".into());
        }
        Ok(data)
    }

    fn json(&self) -> Value {
        json!({ "source": self.source, "chords": self.chords.iter().map(Chord::json).collect::<Vec<_>>() })
    }

    /// A collected copy is the same recording. Keep the edits and change only their source.
    pub(crate) fn collected(mut self, content: &mut ClipContent, key: &str) -> Result<(), CommandError> {
        self.source = key.to_owned();
        self.source_absolute = Some(key.to_owned());
        let data = self.encoded()?;
        clear(content);
        content.extensions.0.push(Extension { format: "suhina".into(), key: EXTENSION.into(), data });
        Ok(())
    }

    /// Every note of every chord.
    pub fn notes(&self) -> impl Iterator<Item = &AudioNote> {
        self.chords.iter().flat_map(|chord| &chord.notes)
    }
}

/// A note that rings on into a chord from an earlier one: the chord it was struck in, the note,
/// the seconds from its strike to the chord's start, and how long it sounds on from there.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rung {
    chord: usize,
    note: AudioNote,
    since: f64,
    sounds: f64,
}

/// The notes of earlier chords that ring on into chord `index` of `chords`, latest struck
/// first: those that still sound where the chord before it ends ([`RUNG_CLOSE`]), through
/// chords that follow each other without a gap, and that no chord since struck again on the
/// same key. As many as the chord has room for beside its own notes.
fn rings_into(chords: &[Chord], index: usize) -> Vec<Rung> {
    let (Some(chord), Some(before)) = (chords.get(index), index.checked_sub(1).and_then(|i| chords.get(i))) else {
        return Vec::new();
    };
    let room = MAX_NOTES.saturating_sub(chord.notes.len());
    let mut rung: Vec<Rung> = Vec::new();
    // Keys struck since: in the chord itself, and in each chord passed on the way back.
    let mut struck: Vec<u8> = chord.notes.iter().map(|n| n.key).collect();
    let mut next = chord;
    for (from, earlier) in chords.iter().enumerate().take(index).rev() {
        if next.start - earlier.end > JOINED {
            break;
        }
        for note in &earlier.notes {
            let sounds = earlier.start + note.seconds;
            if rung.len() < room && sounds >= before.end - RUNG_CLOSE && !struck.contains(&note.key) {
                let since = chord.start - earlier.start;
                let here = (sounds - chord.start).min(chord.seconds()).max(0.0);
                rung.push(Rung { chord: from, note: *note, since, sounds: here });
            }
        }
        struck.extend(earlier.notes.iter().map(|n| n.key));
        next = earlier;
    }
    rung
}

/// The change `note` asks for in a chord that starts `since` seconds after its strike (0 in its
/// own chord), where it sounds for `here` seconds and rings on into the next chord (`through`)
/// or ends: `None` when nothing of it changes there. A length is counted from the note's
/// strike: where the note is let go early, the chords after that have it silent; where it is
/// made longer, the last chord it reaches slows its decay.
fn edit_in(note: &AudioNote, since: f64, here: f64, through: bool) -> Option<Edit> {
    if !note.edited() {
        return None;
    }
    let plain = Edit { key: note.key, semitones: note.semitones, gain: note.gain, length: None };
    let edit = match note.length {
        None => plain,
        Some(length) if length > note.seconds => match through {
            true => plain,
            false => Edit { length: Some(length - since).filter(|left| *left > 0.0), ..plain },
        },
        Some(length) => match length - since {
            left if left <= 0.0 => Edit { gain: 0.0, ..plain },
            // Let go later than it sounds here: in a chord after this one, or past the last.
            left if left >= here - SAME_LENGTH => plain,
            left => Edit { length: Some(left), ..plain },
        },
    };
    (edit.semitones != 0.0 || edit.gain != 1.0 || edit.length.is_some()).then_some(edit)
}

pub(crate) fn clear(content: &mut ClipContent) {
    content.extensions.0.retain(|e| !(e.format == "suhina" && e.key == EXTENSION));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchPhase {
    Running,
    /// The notes wait for `clip.takeNotes`.
    Ready,
    Failed,
    Cancelled,
}

/// What a front end shows of the session's note search.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteSearchView {
    pub job: u64,
    pub content: ContentId,
    pub phase: SearchPhase,
    pub done: usize,
    pub total: usize,
    pub message: Option<String>,
}

/// The session's one note search, what it found last, and the chords measured since.
#[derive(Default)]
pub(crate) struct Search {
    job: Option<Job>,
    found: Option<Found>,
    /// A command can still fail validation (for example on a frozen track). Keep its
    /// output in memory until the edit has passed the project and caller checks.
    pub(crate) pending: Option<(PathBuf, AudioData)>,
    /// Only files we created may be evicted and loaded again on undo or paste.
    renders: HashSet<String>,
    /// The audio the measured chords were measured in, and the chords: what an edit is made with.
    measured: Option<(Arc<AudioData>, Vec<Measured>)>,
    /// What single changes to notes of those chords do to the sound, latest last: a change made
    /// again (every note's but the one a step changes) is not worked out again.
    changed: Vec<Changed>,
}

/// What one change to a note of a measured chord adds to the sound from the chord's strike on.
struct Changed {
    analysis: Arc<Analysis>,
    what: What,
    sound: Arc<Vec<f32>>,
}

/// One change to a chord: to a note found in it or ringing on into it (and whether the note
/// rings on into the next chord, where its change goes on), or a note added to it.
#[derive(Clone, Copy, PartialEq)]
enum What {
    Edit(Edit, bool),
    Added(Added),
}

/// The samples of worked-out changes kept at most: about 64 MB.
const MAX_CHANGED_SAMPLES: usize = 16 << 20;

impl Search {
    fn measured(&self, pcm: &Arc<AudioData>, frames: &Range<usize>) -> Option<&Measured> {
        let (audio, chords) = self.measured.as_ref()?;
        chords.iter().find(|chord| Arc::ptr_eq(audio, pcm) && chord.frames == *frames)
    }

    /// Keeps `chord` for the edits to come; one measured on the same frames before gives way.
    fn keep(&mut self, pcm: &Arc<AudioData>, chord: Measured) {
        let (_, chords) = match &mut self.measured {
            Some(kept) if Arc::ptr_eq(&kept.0, pcm) => kept,
            kept => {
                // The changes worked out were of another file's chords.
                self.changed.clear();
                kept.insert((pcm.clone(), Vec::new()))
            }
        };
        chords.retain(|other| other.frames != chord.frames);
        if chords.len() >= MAX_CHORDS * 2 {
            chords.remove(0);
        }
        chords.push(chord);
    }

    /// What `what` adds to the sound of the chord `analysis` measured, from its strike on, in a
    /// file with `frames` frames left from there: kept from the last time when there is one.
    fn change(&mut self, analysis: &Arc<Analysis>, what: What, frames: usize) -> Result<Arc<Vec<f32>>, String> {
        let same = |kept: &Changed| Arc::ptr_eq(&kept.analysis, analysis) && kept.what == what;
        if let Some(at) = self.changed.iter().position(same) {
            // The latest used is the last given up.
            let kept = self.changed.remove(at);
            let sound = kept.sound.clone();
            self.changed.push(kept);
            return Ok(sound);
        }
        let change = match what {
            What::Edit(edit, through) => {
                let through = if through { vec![edit.key] } else { Vec::new() };
                analysis.change_through(frames, &[edit], &[], &through)
            }
            What::Added(added) => analysis.change(frames, &[], &[added]),
        };
        let sound = Arc::new(change.map_err(|e| e.to_string())?.iter().map(|x| *x as f32).collect::<Vec<f32>>());
        self.changed.push(Changed { analysis: analysis.clone(), what, sound: sound.clone() });
        let mut held: usize = self.changed.iter().map(|kept| kept.sound.len()).sum();
        while held > MAX_CHANGED_SAMPLES && self.changed.len() > 1 {
            held -= self.changed.remove(0).sound.len();
        }
        Ok(sound)
    }
}

struct Job {
    id: u64,
    content: ContentId,
    source: String,
    /// Avoid parsing the notes again on every frame of the same rendered clip.
    checked_file: String,
    pcm: Arc<AudioData>,
    cancel: Arc<AtomicBool>,
    progress: Arc<[AtomicUsize; 2]>,
    receiver: Option<mpsc::Receiver<Result<Found, String>>>,
    phase: SearchPhase,
    message: Option<String>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

/// One measured chord: from its strike to its end.
#[derive(Clone)]
struct Measured {
    frames: Range<usize>,
    report: Arc<Report>,
    analysis: Arc<Analysis>,
}

impl Measured {
    /// The keys of the notes struck in it.
    fn keys(&self) -> Vec<u8> {
        self.analysis.notes().iter().filter(|n| n.since.is_none()).map(|n| n.note.key).collect()
    }

    /// The notes that ring on into it: each one's key, the seconds since its strike and how
    /// long it sounds on.
    fn rung(&self) -> Vec<(u8, f64, f64)> {
        let rung = |n: &chord_edit::NoteSummary| n.since.map(|since| (n.note.key, since, n.seconds));
        self.analysis.notes().iter().filter_map(rung).collect()
    }

    /// Whether it was measured with these notes: those struck in it, and those ringing on.
    fn holds(&self, keys: &[u8], rung: &[Rung]) -> bool {
        let same = |(a, b): (&(u8, f64, f64), &Rung)| {
            a.0 == b.note.key && (a.1 - b.since).abs() < 1e-9 && (a.2 - b.sounds).abs() < 1e-9
        };
        let measured = self.rung();
        self.keys() == keys && measured.len() == rung.len() && measured.iter().zip(rung).all(same)
    }
}

/// What a search found: the chords in the range it was asked for, which `clip.takeNotes` puts
/// on the clip in place of the chords it had there.
struct Found {
    content: ContentId,
    source: String,
    pcm: Arc<AudioData>,
    asked: Range<usize>,
    /// The chords found, each with its notes as found.
    chords: Vec<(Measured, Vec<AudioNote>)>,
    /// Chords after the range, measured again to follow the notes that ring on into them.
    after: Vec<Measured>,
}

/// The fit of `frames` of `pcm`: `known` when that is the fit of the same frames.
fn fitted(
    pcm: &AudioData,
    frames: &Range<usize>,
    known: Option<Arc<Report>>,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Arc<Report>, String> {
    match known {
        Some(report) => Ok(report),
        None => modal::fit(&pcm.samples, pcm.sample_rate, pcm.channels, frames.clone(), REFERENCE_KEY, &mut *progress)
            .map(Arc::new)
            .map_err(|e| e.to_string()),
    }
}

/// The notes the chord `report` is the fit of is split into: those of `notes`, else those
/// struck where it starts.
fn struck(
    pcm: &AudioData,
    report: &Report,
    frames: &Range<usize>,
    notes: Option<Notes>,
) -> Result<Vec<SourceNote>, String> {
    let notes = match notes {
        Some(Notes::Keys(keys)) => chord_edit::notes_from_keys(report, &keys),
        Some(Notes::Fitted(notes)) => notes,
        None => {
            // The notes struck where the chord starts; in a stretch nothing is struck in (a
            // selection inside a ringing chord), the notes the fit tells apart.
            let struck = chord_edit::struck_notes(&pcm.samples, pcm.sample_rate, pcm.channels, frames.clone())
                .map_err(|e| e.to_string())?;
            let found = if struck.is_empty() { report.source_notes.clone() } else { struck };
            found.into_iter().take(MAX_NOTES).collect()
        }
    };
    match notes.is_empty() {
        true => Err("no notes were found in the range".into()),
        false => Ok(notes),
    }
}

/// The chord `report` is the fit of measured with its `notes` and the notes that ring on into
/// it; how long each of those sounds on is told to the result afterwards.
fn analyzed(
    pcm: &AudioData,
    report: &Report,
    frames: &Range<usize>,
    notes: &[SourceNote],
    rung: &[Rung],
) -> Result<Analysis, String> {
    let ringing: Vec<chord_edit::Ringing> = rung
        .iter()
        .map(|rung| chord_edit::Ringing {
            note: SourceNote { key: rung.note.key, f0_hz: rung.note.f0_hz, inharmonicity: rung.note.inharmonicity },
            since: rung.since,
        })
        .collect();
    chord_edit::analyze_range(&pcm.samples, pcm.sample_rate, pcm.channels, report, frames.clone(), notes, &ringing)
        .map_err(|e| e.to_string())
}

/// `analysis` told how long each of `rung` sounds on in it.
fn told(mut analysis: Analysis, rung: &[Rung]) -> Result<Analysis, String> {
    for rung in rung {
        analysis.found(rung.note.key, rung.sounds).map_err(|e| e.to_string())?;
    }
    Ok(analysis)
}

const CANCELLED: &str = "the note search was cancelled";

/// The notes a chord is split into: given by key, or as they were fitted before.
enum Notes {
    Keys(Vec<u8>),
    Fitted(Vec<SourceNote>),
}

/// The chords in `asked`: each from its strike to the frame before the next one's, the last to
/// the end of the range. Strikes are told apart when they are at least [`STRIKE_GAP`] from each
/// other; a chord is measured for at most [`MAX_SECONDS`], and at most [`MAX_CHORDS`] are told
/// apart.
fn chords_in(pcm: &AudioData, asked: &mut Range<usize>) -> Vec<Range<usize>> {
    let rate = f64::from(pcm.sample_rate);
    let first = chord_edit::strike(&pcm.samples, pcm.sample_rate, pcm.channels, asked.clone());
    let (gap, lead) = ((STRIKE_GAP * rate) as usize, pcm.sample_rate as usize / 500);
    let least = (MIN_SECONDS * rate).ceil() as usize;
    // Where a chord's stretch begins: the first strike, then two milliseconds before each later.
    let mut bounds = vec![first];
    let later = chord_edit::strikes(&pcm.samples, pcm.sample_rate, pcm.channels, first..asked.end, gap.max(least));
    for strike in later {
        let at = strike.saturating_sub(lead);
        let last = bounds.last().copied().unwrap_or(first);
        if at >= last + gap.max(least) && at + least <= asked.end {
            // Strike 33 ends chord 32. Never edit it as part of the preceding chord
            // or replace existing notes in the unsearched remainder.
            if bounds.len() == MAX_CHORDS {
                asked.end = at;
                break;
            }
            bounds.push(at);
        }
    }
    let ends = bounds.iter().skip(1).copied().chain([asked.end]);
    bounds
        .iter()
        .zip(ends)
        .map(|(from, to)| {
            let start = chord_edit::strike(&pcm.samples, pcm.sample_rate, pcm.channels, *from..to);
            start..to.min(start + (MAX_SECONDS * rate) as usize)
        })
        .filter(|frames| frames.len() >= least)
        .collect()
}

/// What `analysis` of chord `index` says of the notes in it. With `own`, how loud each note
/// struck in it starts and how long it sounds. For every note of this search (those `fallen`
/// knows) that rings on into it: how long it sounds on, which lengthens the note.
fn follow(
    chords: &mut [Chord],
    index: usize,
    analysis: &Analysis,
    rung: &[Rung],
    fallen: &mut HashMap<(usize, u8), f64>,
    own: bool,
) -> Result<(), String> {
    let length = chords.get(index).map_or(0.0, Chord::seconds);
    for summary in analysis.notes().iter().filter(|summary| own && summary.since.is_none()) {
        let key = summary.note.key;
        let (_, down) = analysis.sounding(key, 0.0).map_err(|e| e.to_string())?;
        fallen.insert((index, key), down);
        if let Some(note) = chords.get_mut(index).and_then(|chord| chord.notes.iter_mut().find(|n| n.key == key)) {
            (note.f0_hz, note.inharmonicity) = (summary.note.f0_hz, summary.note.inharmonicity);
            (note.level, note.seconds) = (summary.level, summary.seconds);
        }
    }
    for rung in rung {
        // A note the clip had before the search stays as long as it was.
        let Some(down) = fallen.get(&(rung.chord, rung.note.key)).copied() else { continue };
        let (sounds, down) = analysis.sounding(rung.note.key, down).map_err(|e| e.to_string())?;
        fallen.insert((rung.chord, rung.note.key), down);
        let note = chords.get_mut(rung.chord).and_then(|chord| chord.notes.iter_mut().find(|n| n.key == rung.note.key));
        if let Some(note) = note {
            note.seconds = (rung.since + sounds.max(RUNG_LEAST).min(length)).min(MAX_SECONDS);
        }
    }
    Ok(())
}

impl Session {
    /// Takes a finished search's result, and ends one whose clip or audio is gone.
    pub fn refresh_note_search(&mut self) {
        let Some(job) = &mut self.note_search.job else { return };
        // Ready proposals survive deleting and undoing a clip, but never a replacement
        // of the decoded source or a relink of the same content to a different file.
        if matches!(job.phase, SearchPhase::Running | SearchPhase::Ready) {
            let current = self.audio.pool.files.get(&job.source).is_some_and(|audio| Arc::ptr_eq(audio, &job.pcm));
            let same = match self.project.content(job.content) {
                None => job.phase == SearchPhase::Ready,
                Some(content) => crate::audio_timing::region(&self.project, job.content).is_some_and(|region| {
                    let file = region.pool_key();
                    if file == job.checked_file {
                        return true;
                    }
                    if file == job.source || NoteEdits::of(content).is_some_and(|edits| edits.source == job.source) {
                        job.checked_file = file.into_owned();
                        return true;
                    }
                    false
                }),
            };
            if !current || !same {
                job.cancel.store(true, Ordering::Release);
                job.phase = SearchPhase::Cancelled;
                job.message = Some("the clip or its audio changed".into());
                self.note_search.found = None;
            }
        }
        // A cancelled worker still owns its slot until it signals completion.
        if job.phase == SearchPhase::Cancelled {
            if !matches!(job.receiver.as_ref().map(mpsc::Receiver::try_recv), Some(Err(mpsc::TryRecvError::Empty))) {
                job.receiver = None;
            }
            return;
        }
        if job.phase != SearchPhase::Running {
            return;
        }
        match job.receiver.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(Ok(found))) => {
                job.phase = SearchPhase::Ready;
                job.receiver = None;
                // What it measured is what the edits to come are made with.
                for chord in found.chords.iter().map(|(chord, _)| chord).chain(&found.after) {
                    self.note_search.keep(&found.pcm, chord.clone());
                }
                self.note_search.found = Some(found);
            }
            Some(Ok(Err(message))) => {
                job.phase = SearchPhase::Failed;
                job.message = Some(message);
                job.receiver = None;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                job.phase = SearchPhase::Failed;
                job.message = Some("the note search stopped without a result".into());
                job.receiver = None;
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
    }

    /// The note search as it stands, for a front end to show.
    pub fn note_search_view(&mut self) -> Option<NoteSearchView> {
        self.refresh_note_search();
        let job = self.note_search.job.as_ref()?;
        Some(NoteSearchView {
            job: job.id,
            content: job.content,
            phase: job.phase,
            done: job.progress[0].load(Ordering::Acquire),
            total: job.progress[1].load(Ordering::Acquire),
            message: job.message.clone(),
        })
    }

    /// Waits for the running note search to finish: for tests and the command line, which have
    /// no frame to come back on.
    pub fn sync_note_search(&mut self) {
        if let Some(job) = &mut self.note_search.job
            && let Some(receiver) = job.receiver.take()
        {
            let (send, kept) = mpsc::sync_channel(1);
            if let Ok(result) = receiver.recv() {
                let _ = send.send(result);
            }
            job.receiver = Some(kept);
        }
        self.refresh_note_search();
    }

    /// The notes on the content `id`, if it carries some.
    pub fn note_edits(&self, id: ContentId) -> Option<NoteEdits> {
        NoteEdits::of(self.project.content(id)?)
    }
}

/// The audio of the file notes were found in: from the pool, else read now (a project opened
/// again plays the edited file, so nothing has loaded the one behind it).
pub(crate) fn source_audio(
    session: &mut Session,
    source: &str,
    absolute: Option<&str>,
) -> Result<Arc<AudioData>, CommandError> {
    if let Some(pcm) = session.audio.pool.files.get(source) {
        return Ok(pcm.clone());
    }
    // Found the way opening finds a file, so a project cannot name one it may not read.
    let path = suhina_media::locate(source, absolute, &session.audio_from(), &session.audio.trusted)
        .ok_or("the audio file the notes were found in is missing")?;
    let pcm = session
        .decoded_audio(&path)
        .map_err(|e| format!("the audio file the notes were found in could not be read: {e}"))?;
    session.audio.pool.files.insert(source.to_owned(), pcm.clone());
    session.audio.changed = true;
    Ok(pcm)
}

fn content_of(session: &Session, params: &Value) -> Result<ContentId, CommandError> {
    let (_, content, _) = crate::notes::locate(&session.project, params)?;
    if crate::reverse::is_reversed(&session.project, content) {
        return Err("turn off Reverse before editing the notes of this clip".into());
    }
    match crate::audio_timing::region(&session.project, content) {
        Some(region) if region.stream.is_none() => Ok(content),
        Some(_) => Err("notes are not found in one stream of a file with several".into()),
        None => Err("only an audio clip has notes to find".into()),
    }
}

/// `clip.findNotes`: starts the search for the notes of the chords in a range of the clip's file,
/// or with `keys` for those notes in the one chord the range holds.
pub(crate) fn find(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.refresh_note_search();
    if session.note_search.job.as_ref().is_some_and(|job| job.receiver.is_some()) {
        return Err("the previous note search is still running".into());
    }
    let content = content_of(session, params)?;
    let args = Args::new(params);
    let (start, end) = (args.f64("start")?, args.f64("end")?);
    let keys = match args.has("keys") {
        true => Some(keys(&args.numbers("keys", MAX_NOTES)?)?),
        false => None,
    };
    // Notes are always found in the file as it was, not in an edited copy of it.
    let (source, absolute) = match session.note_edits(content) {
        Some(edits) => (edits.source, edits.source_absolute),
        None => crate::audio_timing::region(&session.project, content)
            .map(|region| (region.pool_key().into_owned(), region.absolute_file.clone()))
            .ok_or("the clip is missing")?,
    };
    let permit = crate::instrument_analysis::Permit::acquire()?;
    let pcm = source_audio(session, &source, absolute.as_deref())?;
    let rate = f64::from(pcm.sample_rate);
    let seconds = pcm.frames() as f64 / rate;
    if !(start >= 0.0 && end <= seconds && end - start >= MIN_SECONDS) {
        return Err(format!(
            "start and end must lie in the file's {seconds:.3} seconds, at least {MIN_SECONDS} apart, got {start} and {end}"
        )
        .into());
    }
    // One chord is measured for so long, and so much is split into chords.
    let requested = end;
    let end = end.min(start + if keys.is_some() { MAX_SECONDS } else { MAX_RANGE_SECONDS });
    let mut asked = (start * rate).round() as usize..((end * rate).round() as usize).min(pcm.frames());
    let pieces = match &keys {
        Some(_) => {
            let struck = chord_edit::strike(&pcm.samples, pcm.sample_rate, pcm.channels, asked.clone());
            std::iter::once(struck..asked.end).collect()
        }
        None => chords_in(&pcm, &mut asked),
    };
    let limit = if asked.end < (end * rate).round() as usize {
        Some(format!("Stopped at {MAX_CHORDS} chords ({:.2} s)", asked.end as f64 / rate))
    } else if end < requested {
        Some(format!("Searched only the first {:.0} seconds", end - start))
    } else {
        None
    };
    // The fit of the same range is kept: a search with other keys only shares it out again.
    let pieces: Vec<(Range<usize>, Option<Arc<Report>>)> = pieces
        .into_iter()
        .map(|frames| {
            let known = session.note_search.measured(&pcm, &frames).map(|chord| chord.report.clone());
            (frames, known)
        })
        .collect();
    // With keys the chord found on those frames gives way; without, every chord in the range.
    let replaced = match (&keys, pieces.first()) {
        (Some(_), Some((frames, _))) => frames.clone(),
        _ => asked,
    };
    // The chords the clip keeps around the range: the notes of those before it may ring on
    // into what is found, and what is found may ring on into those after it.
    let (from, to) = (replaced.start as f64 / rate, replaced.end as f64 / rate);
    let had = session.note_edits(content).filter(|edits| edits.source == source).map_or_else(Vec::new, |e| e.chords);
    let before: Vec<Chord> = had.iter().filter(|chord| chord.end <= from).cloned().collect();
    let after: Vec<(Chord, Option<Arc<Report>>)> = had
        .iter()
        .filter(|chord| chord.start >= to)
        .map(|chord| {
            let known = session.note_search.measured(&pcm, &chord.frames(pcm.sample_rate));
            (chord.clone(), known.map(|chord| chord.report.clone()))
        })
        .collect();

    let id = NEXT_JOB
        .try_update(Ordering::AcqRel, Ordering::Acquire, |id| id.checked_add(1))
        .map_err(|_| CommandError::from("note search identities are exhausted"))?;
    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
    let (send, receiver) = mpsc::sync_channel(1);
    let (worker_cancel, worker_progress) = (cancel.clone(), progress.clone());
    let (worker_pcm, worker_source) = (pcm.clone(), source.clone());
    let measure = move || -> Result<Found, String> {
        let whole = pieces.len().max(1) * PROGRESS_STEPS;
        let pcm = worker_pcm;
        let rate = f64::from(pcm.sample_rate);
        // The clip's chords as far as they are known, in the order they are struck: those
        // before the range, then each chord found.
        let mut chords = before;
        let first = chords.len();
        // The notes struck in this search: how far each fell by the end of the last chord it
        // was followed through, in dB.
        let mut fallen: HashMap<(usize, u8), f64> = HashMap::new();
        let mut measured: Vec<(Range<usize>, Arc<Report>, Analysis)> = Vec::new();
        let mut failed: Option<String> = None;
        let cancelled = || worker_cancel.load(Ordering::Acquire);
        for (index, (frames, known)) in pieces.into_iter().enumerate() {
            let mut progress = |done: usize, total: usize| -> bool {
                if let Some(part) = (done.min(total) * PROGRESS_STEPS).checked_div(total) {
                    worker_progress[1].store(whole, Ordering::Release);
                    worker_progress[0].store(index * PROGRESS_STEPS + part, Ordering::Release);
                }
                !worker_cancel.load(Ordering::Acquire)
            };
            let at = chords.len();
            let mut measure = || -> Result<(Arc<Report>, Analysis), String> {
                let report = fitted(&pcm, &frames, known.clone(), &mut progress)?;
                let notes = struck(&pcm, &report, &frames, keys.clone().map(Notes::Keys))?;
                if cancelled() {
                    return Err(CANCELLED.into());
                }
                // The chord as far as it is known: its notes say what does not ring into it.
                let note = |n: &SourceNote| AudioNote {
                    key: n.key,
                    f0_hz: n.f0_hz,
                    inharmonicity: n.inharmonicity,
                    level: 0.0,
                    seconds: 0.0,
                    semitones: 0.0,
                    gain: 1.0,
                    length: None,
                };
                let (start, end) = (frames.start as f64 / rate, frames.end as f64 / rate);
                chords.push(Chord { start, end, notes: notes.iter().map(note).collect(), added: Vec::new() });
                let rung = rings_into(&chords, at);
                let analysis = analyzed(&pcm, &report, &frames, &notes, &rung)?;
                follow(&mut chords, at, &analysis, &rung, &mut fallen, true)?;
                Ok((report, analysis))
            };
            match measure() {
                Ok((report, analysis)) => measured.push((frames, report, analysis)),
                // A stretch without notes is left out; the search goes on with the next.
                Err(message) => {
                    chords.truncate(at);
                    failed = failed.or(Some(message));
                }
            }
            if cancelled() {
                return Err(CANCELLED.into());
            }
        }
        // The chords the clip keeps after the range, for as long as a note found rings on
        // into them: measured as they are, with that note among theirs.
        let found = chords.len();
        for (chord, known) in after {
            let at = chords.len();
            let frames = chord.frames(pcm.sample_rate);
            let own: Vec<SourceNote> = chord
                .notes
                .iter()
                .map(|n| SourceNote { key: n.key, f0_hz: n.f0_hz, inharmonicity: n.inharmonicity })
                .collect();
            chords.push(chord);
            let rung = rings_into(&chords, at);
            let measure = || -> Result<(Arc<Report>, Analysis), String> {
                if !rung.iter().any(|rung| fallen.contains_key(&(rung.chord, rung.note.key))) {
                    return Err(String::new());
                }
                let report = fitted(&pcm, &frames, known, &mut |_, _| !cancelled())?;
                let analysis = analyzed(&pcm, &report, &frames, &own, &rung)?;
                follow(&mut chords, at, &analysis, &rung, &mut fallen, false)?;
                Ok((report, analysis))
            };
            match measure() {
                Ok((report, analysis)) => measured.push((frames, report, analysis)),
                Err(_) => {
                    chords.truncate(at);
                    break;
                }
            }
            if cancelled() {
                return Err(CANCELLED.into());
            }
        }
        worker_progress[1].store(whole, Ordering::Release);
        worker_progress[0].store(whole, Ordering::Release);
        // Every chord measured is told how long the notes that ring into it sound on, now
        // that it is known how far each rings.
        let mut told_chords = Vec::with_capacity(measured.len());
        for (index, (frames, report, analysis)) in (first..).zip(measured) {
            let rung = rings_into(&chords, index);
            let analysis = told(analysis, &rung)?;
            told_chords.push((index, Measured { frames, report, analysis: Arc::new(analysis) }));
        }
        let notes = |index: usize| chords.get(index).map_or_else(Vec::new, |chord| chord.notes.clone());
        let (mut new, mut later) = (Vec::new(), Vec::new());
        for (index, chord) in told_chords {
            match index < found {
                true => new.push((chord, notes(index))),
                false => later.push(chord),
            }
        }
        match new.is_empty() {
            true => Err(failed.unwrap_or_else(|| "no notes were found in the range".into())),
            false => Ok(Found { content, source: worker_source, pcm, asked: replaced, chords: new, after: later }),
        }
    };
    let worker = std::thread::Builder::new()
        .name("note-search".into())
        .spawn(move || {
            let result = measure();
            drop(permit);
            let _ = send.send(result);
        })
        .map_err(|error| format!("could not start the note search: {error}"))?;
    drop(worker);
    session.note_search.found = None;
    session.note_search.job = Some(Job {
        checked_file: source.clone(),
        id,
        content,
        source,
        pcm,
        cancel,
        progress,
        receiver: Some(receiver),
        phase: SearchPhase::Running,
        message: limit,
    });
    Ok(json!({ "job": id.to_string(), "status": "running" }))
}

fn keys(numbers: &[f64]) -> Result<Vec<u8>, CommandError> {
    let mut keys = Vec::with_capacity(numbers.len());
    for number in numbers {
        if !(number.fract() == 0.0 && (0.0..=127.0).contains(number)) {
            return Err(format!("keys must be whole numbers from 0 to 127, got {number}").into());
        }
        let key = *number as u8;
        if keys.contains(&key) {
            return Err(format!("keys names {key} twice").into());
        }
        keys.push(key);
    }
    if keys.is_empty() {
        return Err("keys must name at least one key".into());
    }
    Ok(keys)
}

/// `clip.noteSearch`: how the session's note search stands.
pub(crate) fn status(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let Some(view) = session.note_search_view() else { return Ok(json!({ "status": "none" })) };
    let status = match view.phase {
        SearchPhase::Running => "running",
        SearchPhase::Ready => "ready",
        SearchPhase::Failed => "failed",
        SearchPhase::Cancelled => "cancelled",
    };
    let chords = session.note_search.found.as_ref().filter(|_| view.phase == SearchPhase::Ready).map(|found| {
        let rate = f64::from(found.pcm.sample_rate.max(1));
        let chord = |chord: &Measured| {
            let (start, end) = (chord.frames.start as f64 / rate, chord.frames.end as f64 / rate);
            json!({ "start": start, "end": end, "keys": chord.keys() })
        };
        found.chords.iter().map(|(measured, _)| chord(measured)).collect::<Vec<_>>()
    });
    Ok(json!({
        "job": view.job.to_string(), "status": status, "done": view.done, "total": view.total,
        "message": view.message, "chords": chords,
    }))
}

/// `clip.cancelNoteSearch`: stops the search, or drops what it found and nobody took. A search
/// that finished while the command was on its way is cancelled all the same.
pub(crate) fn cancel(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    match &mut session.note_search.job {
        Some(job) if matches!(job.phase, SearchPhase::Running | SearchPhase::Ready) => {
            job.cancel.store(true, Ordering::Release);
            session.note_search.found = None;
            job.phase = SearchPhase::Cancelled;
            job.message = None;
            Ok(json!({ "cancelled": true }))
        }
        _ => Ok(json!({ "cancelled": false })),
    }
}

/// `clip.takeNotes`: puts the chords the search found on the clip, in place of the chords it
/// had in the searched range. Notes found again on a chord with the same strike keep their
/// edits.
pub(crate) fn take(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.refresh_note_search();
    let content = content_of(session, params)?;
    let ready = session.note_search.job.as_ref().is_some_and(|job| job.phase == SearchPhase::Ready);
    let found = session
        .note_search
        .found
        .as_ref()
        .filter(|found| ready && found.content == content)
        .filter(|found| session.audio.pool.files.get(&found.source).is_some_and(|a| Arc::ptr_eq(a, &found.pcm)))
        .ok_or("no found notes wait for this clip: run clip.findNotes first")?;
    let rate = f64::from(found.pcm.sample_rate);
    let seconds = |frames: &Range<usize>| (frames.start as f64 / rate, frames.end as f64 / rate);
    // A clip that has notes plays their edited file: where its source is, the notes say.
    let had = session.note_edits(content).filter(|edits| edits.source == found.source);
    let source_absolute = match &had {
        Some(edits) => edits.source_absolute.clone(),
        None => crate::audio_timing::region(&session.project, content).and_then(|r| r.absolute_file.clone()),
    };
    let membership = had.as_ref().map_or(1, |e| e.membership.wrapping_add(1));
    let before = had.map_or_else(Vec::new, |edits| edits.chords);
    let (from, to) = seconds(&found.asked);
    let mut chords: Vec<Chord> =
        before.iter().filter(|chord| chord.end <= from || chord.start >= to).cloned().collect();
    for (measured, found) in &found.chords {
        let (start, end) = seconds(&measured.frames);
        let same = before.iter().find(|chord| chord.start == start);
        let kept = |key: u8| same.and_then(|chord| chord.notes.iter().find(|n| n.key == key)).copied();
        let notes: Vec<AudioNote> = found
            .iter()
            .map(|n| AudioNote {
                semitones: kept(n.key).map_or(0.0, |k| k.semitones),
                gain: kept(n.key).map_or(1.0, |k| k.gain),
                length: kept(n.key).and_then(|k| k.length).filter(|length| (length - n.seconds).abs() > SAME_LENGTH),
                ..*n
            })
            .collect();
        // The notes added to it stay while the note each is made from is still found.
        let added = same.map_or_else(Vec::new, |chord| {
            chord.added.iter().filter(|a| notes.iter().any(|n| n.key == a.from)).copied().collect()
        });
        // A chord kept from before that this one reaches into gives way as well.
        chords.retain(|chord| chord.end <= start || chord.start >= end);
        chords.push(Chord { start, end, notes, added });
    }
    chords.sort_by(|a, b| a.start.total_cmp(&b.start));
    if chords.len() > MAX_CHORDS {
        return Err(format!("a clip has at most {MAX_CHORDS} chords: search a shorter range").into());
    }
    let edits = NoteEdits { membership, source: found.source.clone(), source_absolute, chords };
    apply(session, params, content, &edits)
}

/// The chord a command names: `chord` counts from 0 in the order they are struck, and is the
/// first without one.
fn chord_index(args: &Args, edits: &NoteEdits) -> Result<usize, CommandError> {
    let index = args.opt_index("chord", "from 0")?.unwrap_or(0);
    match index < edits.chords.len() {
        true => Ok(index),
        false => Err(format!("the clip has {} chords, there is no chord {index}", edits.chords.len()).into()),
    }
}

/// Which note of a chord a change names: a found one by its key, an added one by its index, or
/// a new one by the key of the found note it is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Found(u8),
    Added(usize),
    New(u8),
}

/// One change to a note: of `clip.setNote`, or one of `clip.setNotes`' list.
struct Change {
    chord: usize,
    which: Which,
    semitones: Option<f64>,
    gain: Option<f64>,
    length: Option<f64>,
    at: Option<f64>,
    remove: bool,
}

fn within(name: &str, value: Option<f64>, low: f64, high: f64) -> Result<Option<f64>, CommandError> {
    match value.filter(|x| !(low..=high).contains(x)) {
        Some(value) => Err(format!("{name} must be from {low} to {high}, got {value}").into()),
        None => Ok(value),
    }
}

/// The settings a note takes, each within what a note may be.
fn settings(args: &Args) -> Result<[Option<f64>; 4], CommandError> {
    Ok([
        within("semitones", args.opt_f64("semitones")?, -MAX_SEMITONES, MAX_SEMITONES)?,
        within("gain", args.opt_f64("gain")?, 0.0, MAX_GAIN)?,
        within("length", args.opt_f64("length")?, MIN_LENGTH, MAX_LENGTH)?,
        within("at", args.opt_f64("at")?, 0.0, MAX_SECONDS)?,
    ])
}

/// The change `args` asks for on a note of `edits`.
fn change(args: &Args, edits: &NoteEdits) -> Result<Change, CommandError> {
    let chord = chord_index(args, edits)?;
    let key =
        |name: &str| Ok::<u8, CommandError>(keys(&[args.f64(name)?])?.first().copied().ok_or("the key is missing")?);
    let which = match (args.has("key"), args.opt_index("added", "from 0")?, args.has("from")) {
        (true, None, false) => Which::Found(key("key")?),
        (false, Some(index), false) => Which::Added(index),
        (false, None, true) => Which::New(key("from")?),
        _ => return Err("name the note by key, an added note by added, or a new note by from: one of them".into()),
    };
    let [semitones, gain, length, at] = settings(args)?;
    let remove = args.flag("remove")?;
    if matches!(which, Which::Found(_)) && (at.is_some() || remove) {
        return Err("only an added note is moved in time or removed".into());
    }
    if matches!(which, Which::New(_)) {
        if remove {
            return Err("a new note is not removed: leave it out".into());
        }
    } else if semitones.is_none() && gain.is_none() && length.is_none() && at.is_none() && !remove {
        return Err("give semitones, gain, length, at, remove or several of them".into());
    }
    Ok(Change { chord, which, semitones, gain, length, at, remove })
}

/// Makes `changes` on `edits`: the settings first, then the removals, then the new notes, so
/// that every change names the notes as they were before the command. The new notes, each its
/// chord and its index among the chord's added notes.
fn make(edits: &mut NoteEdits, changes: &[Change]) -> Result<Vec<(usize, usize)>, CommandError> {
    for (index, change) in changes.iter().enumerate() {
        // Several new notes may be made from one found note.
        let new = matches!(change.which, Which::New(_));
        let twice = |other: &Change| other.chord == change.chord && other.which == change.which;
        if !new && changes.iter().take(index).any(twice) {
            return Err("a note is named twice".into());
        }
        let chord = edits.chords.get_mut(change.chord).ok_or("the chord is missing")?;
        match change.which {
            Which::Found(key) => {
                let note = chord
                    .notes
                    .iter_mut()
                    .find(|n| n.key == key)
                    .ok_or_else(|| format!("no found note is on key {key}"))?;
                note.semitones = change.semitones.unwrap_or(note.semitones);
                note.gain = change.gain.unwrap_or(note.gain);
                // As long as it was found is the note as it is in the file.
                if let Some(length) = change.length {
                    note.length = Some(length).filter(|length| (length - note.seconds).abs() > SAME_LENGTH);
                }
            }
            Which::Added(index) => {
                let count = chord.added.len();
                // An added note as long as the one it is made from has no length of its own.
                let found = chord.added.get(index).and_then(|n| chord.source(n)).map(|n| n.seconds);
                let note = chord
                    .added
                    .get_mut(index)
                    .ok_or_else(|| format!("the chord has {count} added notes, there is no added note {index}"))?;
                note.semitones = change.semitones.unwrap_or(note.semitones);
                note.gain = change.gain.unwrap_or(note.gain);
                note.at = change.at.unwrap_or(note.at);
                if let Some(length) = change.length {
                    note.length = Some(length).filter(|length| found.is_none_or(|f| (length - f).abs() > SAME_LENGTH));
                }
            }
            Which::New(_) => {}
        }
    }
    let mut removed: Vec<(usize, usize)> = changes
        .iter()
        .filter(|change| change.remove)
        .filter_map(|change| match change.which {
            Which::Added(index) => Some((change.chord, index)),
            Which::Found(_) | Which::New(_) => None,
        })
        .collect();
    // From the last, so that an index still names the note it named.
    removed.sort_unstable_by(|a, b| b.cmp(a));
    for (chord, index) in removed {
        if let Some(chord) = edits.chords.get_mut(chord).filter(|chord| index < chord.added.len()) {
            chord.added.remove(index);
        }
    }
    let mut made = Vec::new();
    for change in changes {
        let Which::New(from) = change.which else { continue };
        let chord = edits.chords.get_mut(change.chord).ok_or("the chord is missing")?;
        made.push((change.chord, add_to(chord, from, [change.semitones, change.gain, change.length, change.at])?));
    }
    if !made.is_empty() || changes.iter().any(|change| change.remove) {
        edits.membership = edits.membership.wrapping_add(1);
    }
    Ok(made)
}

/// Adds a note to `chord`, made from its found note on `from`, with the settings given (each
/// as the found note's when left out). Its index among the chord's added notes.
fn add_to(chord: &mut Chord, from: u8, [semitones, gain, length, at]: [Option<f64>; 4]) -> Result<usize, CommandError> {
    let found = chord.notes.iter().find(|n| n.key == from).ok_or_else(|| format!("no found note is on key {from}"))?;
    if chord.added.len() >= MAX_ADDED {
        return Err(format!("a chord takes at most {MAX_ADDED} added notes").into());
    }
    // An added note as long as the one it is made from has no length of its own.
    let length = length.filter(|length| (length - found.seconds).abs() > SAME_LENGTH);
    chord.added.push(AddedNote {
        from,
        semitones: semitones.unwrap_or(0.0),
        gain: gain.unwrap_or(1.0),
        at: at.unwrap_or(0.0),
        length,
    });
    Ok(chord.added.len() - 1)
}

fn found_notes(session: &Session, content: ContentId) -> Result<NoteEdits, CommandError> {
    session.note_edits(content).ok_or_else(|| "the clip has no found notes: run clip.findNotes first".into())
}

/// `clip.setNote`: moves one note of a chord by semitones, sets its gain or how long it sounds;
/// an added note is moved in time as well.
pub(crate) fn set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let content = content_of(session, params)?;
    let mut edits = found_notes(session, content)?;
    let change = change(&Args::new(params), &edits)?;
    make(&mut edits, &[change])?;
    apply(session, params, content, &edits)
}

/// `clip.setNotes`: several notes changed, taken away or added as one step, and one new file.
pub(crate) fn set_many(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let content = content_of(session, params)?;
    let mut edits = found_notes(session, content)?;
    let most = MAX_CHORDS * (MAX_NOTES + MAX_ADDED);
    let list = params.get("notes").and_then(Value::as_array).filter(|list| (1..=most).contains(&list.len()));
    let list = list.ok_or_else(|| format!("notes must be a list of 1 to {most} changes"))?;
    let mut changes = Vec::with_capacity(list.len());
    for item in list {
        const FIELDS: [&str; 9] = ["chord", "key", "added", "from", "semitones", "gain", "length", "at", "remove"];
        let Some(fields) = item.as_object() else {
            return Err("notes must be a list of changes, each {chord, key or added or from, …}".into());
        };
        if let Some(unknown) = fields.keys().find(|name| !FIELDS.contains(&name.as_str())) {
            return Err(format!("a change of notes has no {unknown}; it has {}", FIELDS.join(", ")).into());
        }
        changes.push(change(&Args::new(item), &edits)?);
    }
    let made = make(&mut edits, &changes)?;
    let mut result = apply(session, params, content, &edits)?;
    let made: Vec<Value> = made.iter().map(|(chord, added)| json!({ "chord": chord, "added": added })).collect();
    result["added"] = json!(made);
    Ok(result)
}

/// `clip.addNote`: plays a found note of a chord once more, at another pitch or time.
pub(crate) fn add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let content = content_of(session, params)?;
    let mut edits = found_notes(session, content)?;
    let args = Args::new(params);
    let index = chord_index(&args, &edits)?;
    let from = keys(&[args.f64("from")?])?.first().copied().ok_or("from is missing")?;
    let settings = settings(&args)?;
    let chord = edits.chords.get_mut(index).ok_or("the chord is missing")?;
    let added = add_to(chord, from, settings)?;
    edits.membership = edits.membership.wrapping_add(1);
    let mut result = apply(session, params, content, &edits)?;
    (result["chord"], result["added"]) = (json!(index), json!(added));
    Ok(result)
}

/// `clip.removeNote`: takes an added note away.
pub(crate) fn remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let content = content_of(session, params)?;
    let mut edits = found_notes(session, content)?;
    let args = Args::new(params);
    let chord = chord_index(&args, &edits)?;
    let index = args.index("added", "from 0")?;
    let count = edits.chords.get(chord).map_or(0, |chord| chord.added.len());
    if index >= count {
        return Err(format!("the chord has {count} added notes, there is no added note {index}").into());
    }
    let change =
        Change { chord, which: Which::Added(index), semitones: None, gain: None, length: None, at: None, remove: true };
    make(&mut edits, &[change])?;
    apply(session, params, content, &edits)
}

/// How much of a note `clip.hearNote` plays at most, in seconds.
const HEARD_SECONDS: f64 = 1.5;

/// `clip.hearNote`: one found note of a chord played alone through the preview, where it is or
/// `semitones` from where it was found: what a move there would be heard as. Nothing of the
/// project changes.
pub(crate) fn hear(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.player_mut()?;
    let content = content_of(session, params)?;
    let edits = found_notes(session, content)?;
    let args = Args::new(params);
    let index = chord_index(&args, &edits)?;
    let key = keys(&[args.f64("key")?])?.first().copied().ok_or("key is missing")?;
    let chord = edits.chords.get(index).ok_or("the chord is missing")?;
    let note = chord.notes.iter().find(|n| n.key == key).ok_or_else(|| format!("no found note is on key {key}"))?;
    let semitones = within("semitones", args.opt_f64("semitones")?, -MAX_SEMITONES, MAX_SEMITONES)?;
    let semitones = semitones.unwrap_or(note.semitones);
    let gain = within("gain", args.opt_f64("gain")?, 0.0, MAX_GAIN)?.unwrap_or(1.0);
    let pcm = source_audio(session, &edits.source, edits.source_absolute.as_deref())?;
    let analysis = analysis(session, &edits, index, &pcm)?;
    let most = (HEARD_SECONDS * f64::from(pcm.sample_rate)) as usize;
    let samples = analysis.heard(key, semitones, gain, most).map_err(|e| e.to_string())?;
    let seconds = (samples.len() / usize::from(pcm.channels.max(1))) as f64 / f64::from(pcm.sample_rate.max(1));
    let data = Arc::new(AudioData { sample_rate: pcm.sample_rate, channels: pcm.channels, samples });
    session.player_mut()?.controller_mut().preview_sample(data, 0.0, 1.0).map_err(CommandError::from)?;
    Ok(json!({ "chord": index, "key": key, "semitones": semitones, "seconds": seconds }))
}

/// `clip.clearNotes`: forgets the clip's found notes and plays its file as it was; with `chord`,
/// that chord's notes alone.
pub(crate) fn clear_notes(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let content = content_of(session, params)?;
    let mut edits = session.note_edits(content).ok_or("the clip has no found notes")?;
    let args = Args::new(params);
    if args.has("chord") {
        let index = chord_index(&args, &edits)?;
        edits.chords.remove(index);
        edits.membership = edits.membership.wrapping_add(1);
        if !edits.chords.is_empty() {
            return apply(session, params, content, &edits);
        }
    }
    edits.chords.clear();
    apply(session, params, content, &edits)
}

fn apply(session: &mut Session, params: &Value, id: ContentId, edits: &NoteEdits) -> Result<Value, CommandError> {
    let empty = edits.chords.is_empty();
    let data = (!empty).then(|| edits.encoded()).transpose()?;
    let region = render(session, id, edits)?;
    crate::notes::copy_on_write(&mut session.project, params, |p| {
        let content = p.contents.iter_mut().find(|c| c.id == id).ok_or("the clip is missing")?;
        clear(content);
        if let Some(data) = data {
            content.extensions.0.push(Extension { format: "suhina".into(), key: EXTENSION.into(), data });
        }
        let mut result = if empty { json!({}) } else { edits.json() };
        result["file"] = json!(region.file);
        point(content, region);
        Ok(result)
    })
}

fn point(content: &mut ClipContent, region: AudioRegion) {
    if let Some(slot) = content.lanes.iter_mut().find_map(|lane| match &mut lane.data {
        LaneData::Audio(slot) => Some(slot),
        LaneData::Notes(_) => None,
    }) {
        *slot = region;
    }
}

/// The audio `edits` make of their source: the source itself when no note is edited, else a new
/// file next to the project, in the pool under its path.
fn render(session: &mut Session, content: ContentId, edits: &NoteEdits) -> Result<AudioRegion, CommandError> {
    let pcm = source_audio(session, &edits.source, edits.source_absolute.as_deref())?;
    let seconds = pcm.frames() as f64 / f64::from(pcm.sample_rate.max(1));
    // Per chord, what changes in it: its own notes' edits, those of the notes that ring on
    // into it, and the notes added to it.
    let rings: Vec<Vec<Rung>> = (0..edits.chords.len()).map(|index| rings_into(&edits.chords, index)).collect();
    let through = |from: usize, key: u8, index: usize| {
        let next = rings.get(index + 1).map_or(&[][..], Vec::as_slice);
        next.iter().any(|rung| rung.chord == from && rung.note.key == key)
    };
    let mut edited: Vec<(usize, Vec<What>)> = Vec::new();
    for (index, chord) in edits.chords.iter().enumerate() {
        let mut list: Vec<What> = Vec::new();
        for note in &chord.notes {
            let on = through(index, note.key, index);
            let edit = edit_in(note, 0.0, note.seconds.min(chord.seconds()), on);
            list.extend(edit.map(|edit| What::Edit(edit, on)));
        }
        for rung in rings.get(index).map_or(&[][..], Vec::as_slice) {
            let on = through(rung.chord, rung.note.key, index);
            let edit = edit_in(&rung.note, rung.since, rung.sounds, on);
            list.extend(edit.map(|edit| What::Edit(edit, on)));
        }
        list.extend(chord.added().into_iter().map(What::Added));
        if !list.is_empty() {
            edited.push((index, list));
        }
    }
    if edited.is_empty() {
        return Ok(AudioRegion {
            file: edits.source.clone(),
            absolute_file: edits.source_absolute.clone(),
            sample_rate: Some(pcm.sample_rate),
            channels: Some(pcm.channels),
            duration_seconds: Some(seconds),
            stream: None,
        });
    }
    let folder = session
        .source()
        .and_then(std::path::Path::parent)
        .map(|folder| folder.join(FOLDER))
        .ok_or("save the project first: edited notes are written to a folder next to the project file")?;
    // Each chord's changes are made in its own stretch of the file, one after the other: a
    // note that rings on is changed in every chord it reaches; a note made longer, and an added
    // one, may sound on into the next.
    suhina_media::write::check_clip_wav(pcm.sample_rate, pcm.channels, pcm.frames())?;
    let mut sound = Vec::new();
    sound.try_reserve_exact(pcm.samples.len()).map_err(|_| "not enough memory to edit the recording")?;
    sound.extend_from_slice(&pcm.samples);
    let channels = usize::from(pcm.channels.max(1));
    for (index, list) in edited {
        let analysis = analysis(session, edits, index, &pcm)?;
        let start = edits.chords.get(index).map_or(0, |chord| chord.frames(pcm.sample_rate).start);
        let left = pcm.frames().saturating_sub(start);
        for what in list {
            let change = session.note_search.change(&analysis, what, left)?;
            for (slot, value) in sound.iter_mut().skip(start * channels).zip(change.iter()) {
                *slot += value;
            }
        }
    }
    let name = session.project.content(content).map_or_else(String::new, |c| c.name.clone());
    let path = crate::editing::free_path(&folder, &format!("{} notes", crate::editing::sanitized(&name)))?;
    let key = crate::files::absolute(&path).display().to_string();
    session.note_search.pending =
        Some((path, AudioData { sample_rate: pcm.sample_rate, channels: pcm.channels, samples: sound }));
    Ok(AudioRegion {
        file: key.clone(),
        absolute_file: Some(key),
        sample_rate: Some(pcm.sample_rate),
        channels: Some(pcm.channels),
        duration_seconds: Some(seconds),
        stream: None,
    })
}

/// The measured chord the changes in chord `index` of `edits` are made with: the one a search
/// or an edit left, else measured now from the notes as they are written on the clip, its own
/// and those that ring on into it (a project opened again has no search behind it).
fn analysis(
    session: &mut Session,
    edits: &NoteEdits,
    index: usize,
    pcm: &Arc<AudioData>,
) -> Result<Arc<Analysis>, CommandError> {
    let chord = edits.chords.get(index).ok_or("the chord is missing")?;
    let frames = chord.frames(pcm.sample_rate);
    let keys: Vec<u8> = chord.notes.iter().map(|n| n.key).collect();
    let rung = rings_into(&edits.chords, index);
    let kept = session.note_search.measured(pcm, &frames);
    if let Some(measured) = kept.filter(|measured| measured.holds(&keys, &rung)) {
        return Ok(measured.analysis.clone());
    }
    let known = kept.map(|measured| measured.report.clone());
    let notes =
        chord.notes.iter().map(|n| SourceNote { key: n.key, f0_hz: n.f0_hz, inharmonicity: n.inharmonicity }).collect();
    let report = fitted(pcm, &frames, known, &mut |_, _| true)?;
    let notes = struck(pcm, &report, &frames, Some(Notes::Fitted(notes)))?;
    let analysis = Arc::new(told(analyzed(pcm, &report, &frames, &notes, &rung)?, &rung)?);
    session.note_search.keep(pcm, Measured { frames, report, analysis: analysis.clone() });
    Ok(analysis)
}

/// A generated render is a normal WAV. Keep its file for history, but only keep the
/// decoded samples while a clip or sampler actually uses them. Never evict imported audio.
impl Session {
    pub(crate) fn finish_note_render(
        &mut self,
        check: &dyn Fn(&Path) -> Result<(), String>,
    ) -> Result<(), CommandError> {
        if let Some((path, audio)) = self.note_search.pending.take() {
            let folder = path.parent().ok_or("the edited file has no folder")?;
            check(folder)?;
            std::fs::create_dir_all(folder).map_err(|e| format!("could not make {}: {e}", folder.display()))?;
            suhina_media::write::write_clip_wav(&path, &audio).map_err(|e| e.to_string())?;
            let key = crate::files::absolute(&path).display().to_string();
            self.note_search.renders.insert(key.clone());
            self.add_audio(key, audio);
        }
        Ok(())
    }

    /// A locally generated render may live outside the original audio folder after
    /// Save As. Only resolve files registered by this session, inside their own project.
    pub(crate) fn note_render_path(&self, file: &str) -> Option<PathBuf> {
        if !self.note_search.renders.contains(file) {
            return None;
        }
        let root = Path::new(file).parent()?.parent()?;
        suhina_media::locate(file, None, root, &Default::default())
    }

    /// Check the target before swapping history. A missing render must not replace a
    /// working project with a silent one. Pasting an earlier clip can need a reload too.
    pub(crate) fn note_audio_for(
        &self,
        project: &suhina_model::Project,
    ) -> Result<Vec<(String, AudioData)>, CommandError> {
        let mut loaded = Vec::new();
        if self.note_search.renders.is_empty() {
            return Ok(loaded);
        }
        for file in render_keys(project, &self.note_search.renders) {
            if self.audio.pool.files.contains_key(file) {
                continue;
            }
            let path = self.note_render_path(file).ok_or_else(|| format!("the edited audio file {file} is missing"))?;
            let audio = suhina_media::decode_file(&path).map_err(|e| format!("could not reload {file}: {e}"))?;
            loaded.push((file.to_owned(), audio));
        }
        Ok(loaded)
    }

    pub(crate) fn sync_note_audio(&mut self, loaded: Vec<(String, AudioData)>) {
        if self.note_search.renders.is_empty() {
            return;
        }
        let keep = render_keys(&self.project, &self.note_search.renders);
        let release: Vec<_> = self
            .audio
            .pool
            .files
            .keys()
            .filter(|key| self.note_search.renders.contains(*key) && !keep.contains(key.as_str()))
            .cloned()
            .collect();
        for key in release {
            self.drop_audio(&key);
            self.audio.changed = true;
        }
        for (key, data) in loaded {
            self.add_audio(key, data);
        }
    }
}

/// Reverse and delete can leave unplaced contents in the project. They must not
/// keep old recordings decoded or make Collect require a file nobody plays.
pub(crate) fn placed_contents(project: &suhina_model::Project) -> impl Iterator<Item = &ClipContent> {
    let takes = project.arrangement.takes.iter().flat_map(|lane| &lane.clips);
    let placed: HashSet<_> = project.all_clips().chain(takes).map(|clip| clip.content).collect();
    project.contents.iter().filter(move |content| placed.contains(&content.id))
}

fn render_keys<'a>(project: &'a suhina_model::Project, generated: &HashSet<String>) -> HashSet<&'a str> {
    let clips = placed_contents(project).flat_map(|c| &c.lanes).filter_map(|lane| match &lane.data {
        LaneData::Audio(region) => Some(region.file.as_str()),
        LaneData::Notes(_) => None,
    });
    let samplers = suhina_media::sampler_devices(project).into_iter().filter_map(|device| device.sample_file());
    clips.chain(samplers).filter(|key| generated.contains(*key)).collect()
}

/// Active note renders made by Save As. Only decoded recordings are eligible: a save must
/// never open a file just because the project names it. Drop the new files on a failed save.
#[derive(Default)]
pub(crate) struct RenderCopies(HashMap<String, (PathBuf, Arc<AudioData>)>);

impl Drop for RenderCopies {
    fn drop(&mut self) {
        for (path, _) in self.0.values() {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl RenderCopies {
    pub(crate) fn prepare(session: &Session, to: &Path) -> Result<Self, CommandError> {
        let mut copies = Self::default();
        let to = crate::files::absolute(to);
        let folder = to.join(FOLDER);
        for content in placed_contents(&session.project) {
            let Some(notes) = NoteEdits::of(content) else { continue };
            let Some(region) = crate::audio_timing::region(&session.project, content.id) else { continue };
            let file = &region.file;
            if file == &notes.source || copies.0.contains_key(file) {
                continue;
            }
            let Some(audio) = session.audio.pool.files.get(file) else { continue };
            let Some(path) = session.loaded_path(file, region.absolute_file.as_deref()) else { continue };
            let Some(parent) = path.parent() else { continue };
            if parent == folder || parent.file_name().and_then(|n| n.to_str()) != Some(FOLDER) {
                continue;
            }
            // The project destination is granted, a directory link out of it is not.
            std::fs::create_dir_all(&folder).map_err(|e| format!("could not make {}: {e}", folder.display()))?;
            if !std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir() && !m.is_symlink())
                || folder.canonicalize().ok().and_then(|p| p.parent().map(Path::to_owned)) != to.canonicalize().ok()
            {
                return Err("the Note edits folder must be inside the new project folder".into());
            }
            let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("Clip notes");
            let copy = crate::editing::free_path(&folder, &crate::editing::sanitized(name))?;
            suhina_media::write::write_clip_wav(&copy, audio).map_err(|e| e.to_string())?;
            copies.0.insert(file.clone(), (copy, audio.clone()));
        }
        Ok(copies)
    }

    pub(crate) fn point(&self, project: &mut suhina_model::Project) {
        if self.0.is_empty() {
            return;
        }
        for content in &mut project.contents {
            for lane in &mut content.lanes {
                if let LaneData::Audio(region) = &mut lane.data
                    && let Some((path, _)) = self.0.get(&region.file)
                {
                    region.file = path.display().to_string();
                    region.absolute_file = Some(region.file.clone());
                }
            }
        }
    }

    pub(crate) fn commit(mut self, session: &mut Session) {
        if self.0.is_empty() {
            return;
        }
        self.point(&mut session.project);
        for (_, (path, audio)) in self.0.drain() {
            let key = path.display().to_string();
            session.note_search.renders.insert(key.clone());
            session.audio.origins.insert(key.clone(), path);
            session.audio.pool.files.insert(key, audio);
        }
        session.audio.changed = true;
        session.sync_note_audio(Vec::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_keeps_its_content_placed_until_the_last_clip_is_gone() {
        let mut project = crate::demo_project();
        let clip = project.all_clips().next().unwrap().clone();
        let id = clip.content;
        project.launcher.columns.clear();
        project.arrangement.lanes.clear();
        assert_eq!(placed_contents(&project).count(), 0);
        project.arrangement.takes.push(suhina_model::TakeLane {
            track: project.tracks[0].id,
            name: "Take".into(),
            color: None,
            clips: vec![clip],
        });
        assert_eq!(placed_contents(&project).map(|c| c.id).collect::<Vec<_>>(), [id]);
    }

    #[test]
    fn strike_after_the_limit_ends_the_last_chord_and_the_replacement_range() {
        let step = 4000;
        let mut samples = vec![0.0; step * (MAX_CHORDS + 2)];
        // A 25 ms burst at 1 kHz. Each 5 ms analysis window needs changing samples.
        for strike in samples.chunks_exact_mut(step) {
            for (i, sample) in strike[..400].iter_mut().enumerate() {
                *sample = 0.5 * (std::f32::consts::TAU * i as f32 / 16.0).sin();
            }
        }
        let mut range = 0..samples.len();
        let pcm = AudioData { sample_rate: 16000, channels: 1, samples };
        let pieces = chords_in(&pcm, &mut range);
        assert_eq!(pieces.len(), MAX_CHORDS);
        assert_eq!(pieces.last().map(|p| p.end), Some(range.end));
        assert!(range.end.abs_diff(step * MAX_CHORDS) < 400, "{range:?}");
    }
}
