// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Experimental: the notes of a struck chord in an audio clip, found on a worker and edited in
//! place (`clip.findNotes`, `clip.takeNotes`, `clip.setNote`, `clip.clearNotes`).
//!
//! The notes and their edits are kept on the clip's content as the `suhina/note_edits`
//! extension, so undo and the project file carry them. The edited sound is a file of its own in
//! [`FOLDER`] next to the project file, which the content's audio lane points at; the file the
//! notes were found in stays as it was and is named in the extension, so every edit starts from
//! it again. A search runs on one worker per session and changes nothing: `clip.takeNotes` puts
//! what it found on the clip.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use serde_json::{Value, json};
use suhina_engine::AudioData;
use suhina_instrument_analysis::chord_edit::{self, Analysis, Edit};
use suhina_instrument_analysis::modal::{self, Report, SourceNote};
use suhina_model::{AudioRegion, ClipContent, ContentId, Extension, LaneData};

use crate::commands::Args;
use crate::{CommandError, Session};

/// The folder next to the project file that edited notes' audio is written to.
pub(crate) const FOLDER: &str = "Note edits";
const EXTENSION: &str = "note_edits";
const VERSION: u64 = 1;
/// The most notes a chord is split into, and the most bytes its extension may hold.
pub const MAX_NOTES: usize = 16;
const MAX_BYTES: usize = 16 * 1024;
/// A chord's range in its file: at least and at most this long, in seconds.
const MIN_SECONDS: f64 = 0.1;
const MAX_SECONDS: f64 = 20.0;
/// How far a note may be moved, in semitones, and how much louder it may be made.
pub const MAX_SEMITONES: f64 = 24.0;
pub const MAX_GAIN: f64 = 4.0;
/// The key the fit starts looking from; a chord's notes are found around any key.
const REFERENCE_KEY: u8 = 60;

static NEXT_JOB: AtomicU64 = AtomicU64::new(1);

/// One note of a chord in an audio clip: what was found, and what the user made of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioNote {
    pub key: u8,
    pub f0_hz: f64,
    pub inharmonicity: f64,
    /// How loud it starts, in the file's sample units.
    pub level: f64,
    /// How long it sounds from the chord's start.
    pub seconds: f64,
    /// The edit: semitones up or down, and a linear gain (0 mutes).
    pub semitones: f64,
    pub gain: f64,
}

impl AudioNote {
    pub fn edited(&self) -> bool {
        self.semitones != 0.0 || self.gain != 1.0
    }
}

/// The notes found in one chord of an audio clip's file, with their edits.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteEdits {
    /// The pool key of the file the notes were found in, and its absolute path if it had one.
    pub source: String,
    pub source_absolute: Option<String>,
    /// The chord's range in that file, in seconds: from its strike.
    pub start: f64,
    pub end: f64,
    pub notes: Vec<AudioNote>,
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
        let start = number(value.get("start")?, 0.0, f64::MAX)?;
        let end = number(value.get("end")?, start, f64::MAX)?;
        let list = value.get("notes")?.as_array().filter(|list| list.len() <= MAX_NOTES)?;
        let mut notes = Vec::with_capacity(list.len());
        for item in list {
            let field = |index: usize, low: f64, high: f64| number(item.get(index)?, low, high);
            let key = field(0, 0.0, 127.0).filter(|key| key.fract() == 0.0)? as u8;
            if notes.iter().any(|note: &AudioNote| note.key == key) {
                return None;
            }
            notes.push(AudioNote {
                key,
                f0_hz: field(1, 1.0, 30_000.0)?,
                inharmonicity: field(2, 0.0, 0.1)?,
                level: field(3, 0.0, 1e6)?,
                seconds: field(4, 0.0, MAX_SECONDS)?,
                semitones: field(5, -MAX_SEMITONES, MAX_SEMITONES)?,
                gain: field(6, 0.0, MAX_GAIN)?,
            });
        }
        Some(Self {
            source: value.get("source")?.as_str()?.to_owned(),
            source_absolute: value.get("absolute").and_then(Value::as_str).map(str::to_owned),
            start,
            end,
            notes,
        })
    }

    fn write(&self, content: &mut ClipContent) {
        let notes: Vec<Value> = self
            .notes
            .iter()
            .map(|n| json!([n.key, n.f0_hz, n.inharmonicity, n.level, n.seconds, n.semitones, n.gain]))
            .collect();
        let value = json!({
            "version": VERSION,
            "source": self.source,
            "absolute": self.source_absolute,
            "start": self.start,
            "end": self.end,
            "notes": notes,
        });
        clear(content);
        content.extensions.0.push(Extension {
            format: "suhina".into(),
            key: EXTENSION.into(),
            data: value.to_string().into_bytes(),
        });
    }

    fn json(&self) -> Value {
        let notes: Vec<Value> = self
            .notes
            .iter()
            .map(|n| {
                json!({
                    "key": n.key, "hz": n.f0_hz, "level": n.level, "seconds": n.seconds,
                    "semitones": n.semitones, "gain": n.gain,
                })
            })
            .collect();
        json!({ "start": self.start, "end": self.end, "source": self.source, "notes": notes })
    }

    fn frames(&self, rate: u32) -> Range<usize> {
        let at = |seconds: f64| (seconds * f64::from(rate)).round() as usize;
        at(self.start)..at(self.end)
    }
}

fn clear(content: &mut ClipContent) {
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

/// The session's one note search, and the chord it measured last.
#[derive(Default)]
pub(crate) struct Search {
    job: Option<Job>,
    found: Option<Found>,
}

struct Job {
    id: u64,
    content: ContentId,
    source: String,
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

/// A measured chord: what `clip.takeNotes` puts on the clip and every edit is made with.
struct Found {
    content: ContentId,
    source: String,
    pcm: Arc<AudioData>,
    /// From the strike to the end of the range.
    frames: Range<usize>,
    report: Arc<Report>,
    analysis: Arc<Analysis>,
}

impl Found {
    fn keys(&self) -> Vec<u8> {
        self.analysis.notes().iter().map(|n| n.note.key).collect()
    }
}

/// The chord in `frames` of `pcm` measured: fitted (unless `known` is the fit of that range),
/// its notes taken from `notes`, else found by the fit.
fn measure(
    content: ContentId,
    source: String,
    pcm: Arc<AudioData>,
    frames: Range<usize>,
    notes: Option<Notes>,
    known: Option<Arc<Report>>,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Found, String> {
    let report = match known.filter(|report| report.range == frames) {
        Some(report) => report,
        None => Arc::new(
            modal::fit(&pcm.samples, pcm.sample_rate, pcm.channels, frames.clone(), REFERENCE_KEY, &mut *progress)
                .map_err(|e| e.to_string())?,
        ),
    };
    let notes = match notes {
        Some(Notes::Keys(keys)) => chord_edit::notes_from_keys(&report, &keys),
        Some(Notes::Fitted(notes)) => notes,
        None => report.source_notes.iter().take(MAX_NOTES).copied().collect(),
    };
    if notes.is_empty() {
        return Err("no notes were found in the range".into());
    }
    if !progress(0, 0) {
        return Err("the note search was cancelled".into());
    }
    let analysis =
        chord_edit::analyze(&pcm.samples, pcm.sample_rate, pcm.channels, &report, &notes).map_err(|e| e.to_string())?;
    Ok(Found { content, source, pcm, frames, report, analysis: Arc::new(analysis) })
}

/// The notes a chord is split into: given by key, or as they were fitted before.
enum Notes {
    Keys(Vec<u8>),
    Fitted(Vec<SourceNote>),
}

impl Session {
    /// Takes a finished search's result, and ends one whose clip or audio is gone.
    pub fn refresh_note_search(&mut self) {
        let Some(job) = &mut self.note_search.job else { return };
        if job.phase != SearchPhase::Running {
            return;
        }
        let current = self.audio.pool.files.get(&job.source).is_some_and(|audio| Arc::ptr_eq(audio, &job.pcm));
        if !current || self.project.content(job.content).is_none() {
            job.cancel.store(true, Ordering::Release);
            job.receiver = None;
            job.phase = SearchPhase::Cancelled;
            job.message = Some("the clip or its audio changed".into());
            return;
        }
        match job.receiver.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(Ok(found))) => {
                self.note_search.found = Some(found);
                job.phase = SearchPhase::Ready;
                job.receiver = None;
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
            && job.phase == SearchPhase::Running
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
fn source_audio(session: &mut Session, source: &str, absolute: Option<&str>) -> Result<Arc<AudioData>, CommandError> {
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
    match crate::audio_timing::region(&session.project, content) {
        Some(region) if region.stream.is_none() => Ok(content),
        Some(_) => Err("notes are not found in one stream of a file with several".into()),
        None => Err("only an audio clip has notes to find".into()),
    }
}

/// `clip.findNotes`: starts the search for the notes of the chord in a range of the clip's file.
pub(crate) fn find(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.refresh_note_search();
    if session.note_search.job.as_ref().is_some_and(|job| job.phase == SearchPhase::Running) {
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
    let pcm = source_audio(session, &source, absolute.as_deref())?;
    let rate = f64::from(pcm.sample_rate);
    let seconds = pcm.frames() as f64 / rate;
    if !(start >= 0.0 && end <= seconds && end - start >= MIN_SECONDS) {
        return Err(format!(
            "start and end must lie in the file's {seconds:.3} seconds, at least {MIN_SECONDS} apart, got {start} and {end}"
        )
        .into());
    }
    let end = end.min(start + MAX_SECONDS);
    let asked = (start * rate).round() as usize..((end * rate).round() as usize).min(pcm.frames());
    let frames = chord_edit::strike(&pcm.samples, pcm.sample_rate, pcm.channels, asked.clone())..asked.end;
    // The fit of the same range is kept: a search with other keys only shares it out again.
    let known = session
        .note_search
        .found
        .as_ref()
        .filter(|found| Arc::ptr_eq(&found.pcm, &pcm) && found.frames == frames)
        .map(|found| found.report.clone());

    let id = NEXT_JOB
        .try_update(Ordering::AcqRel, Ordering::Acquire, |id| id.checked_add(1))
        .map_err(|_| CommandError::from("note search identities are exhausted"))?;
    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
    let (send, receiver) = mpsc::sync_channel(1);
    let (worker_cancel, worker_progress) = (cancel.clone(), progress.clone());
    let (worker_pcm, worker_source) = (pcm.clone(), source.clone());
    // Dropping the handle detaches the worker: nothing joins it, the channel says it is done.
    let worker = std::thread::Builder::new()
        .name("note-search".into())
        .spawn(move || {
            let mut progress = |done: usize, total: usize| -> bool {
                if total > 0 {
                    worker_progress[1].store(total, Ordering::Release);
                    worker_progress[0].store(done, Ordering::Release);
                }
                !worker_cancel.load(Ordering::Acquire)
            };
            let notes = keys.map(Notes::Keys);
            let _ = send.send(measure(content, worker_source, worker_pcm, frames, notes, known, &mut progress));
        })
        .map_err(|error| format!("could not start the note search: {error}"))?;
    drop(worker);
    session.note_search.job = Some(Job {
        id,
        content,
        source,
        pcm,
        cancel,
        progress,
        receiver: Some(receiver),
        phase: SearchPhase::Running,
        message: None,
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
    let keys =
        (view.phase == SearchPhase::Ready).then(|| session.note_search.found.as_ref().map(Found::keys)).flatten();
    Ok(json!({
        "job": view.job.to_string(), "status": status, "done": view.done, "total": view.total,
        "message": view.message, "keys": keys,
    }))
}

/// `clip.cancelNoteSearch`: stops the search, or drops what it found and nobody took. A search
/// that finished while the command was on its way is cancelled all the same.
pub(crate) fn cancel(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    match &mut session.note_search.job {
        Some(job) if matches!(job.phase, SearchPhase::Running | SearchPhase::Ready) => {
            job.cancel.store(true, Ordering::Release);
            job.receiver = None;
            job.phase = SearchPhase::Cancelled;
            Ok(json!({ "cancelled": true }))
        }
        _ => Ok(json!({ "cancelled": false })),
    }
}

/// `clip.takeNotes`: puts the notes the search found on the clip. Notes the clip already had on
/// the same chord keep their edits.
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
    let (start, end) = (found.frames.start as f64 / rate, found.frames.end as f64 / rate);
    // A clip that has notes plays their edited file: where its source is, the notes say.
    let had = session.note_edits(content).filter(|edits| edits.source == found.source);
    let source_absolute = match &had {
        Some(edits) => edits.source_absolute.clone(),
        None => crate::audio_timing::region(&session.project, content).and_then(|r| r.absolute_file.clone()),
    };
    let before = had.filter(|edits| edits.start == start);
    let kept = |key: u8| before.as_ref().and_then(|edits| edits.notes.iter().find(|n| n.key == key)).copied();
    let notes = found
        .analysis
        .notes()
        .iter()
        .map(|n| AudioNote {
            key: n.note.key,
            f0_hz: n.note.f0_hz,
            inharmonicity: n.note.inharmonicity,
            level: n.level,
            seconds: n.seconds,
            semitones: kept(n.note.key).map_or(0.0, |k| k.semitones),
            gain: kept(n.note.key).map_or(1.0, |k| k.gain),
        })
        .collect();
    let edits = NoteEdits { source: found.source.clone(), source_absolute, start, end, notes };
    apply(session, content, &edits)
}

/// `clip.setNote`: moves one found note by semitones, or sets its gain.
pub(crate) fn set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let content = content_of(session, params)?;
    let args = Args::new(params);
    let key = keys(&[args.f64("key")?])?.first().copied().ok_or("key is missing")?;
    let (semitones, gain) = (args.opt_f64("semitones")?, args.opt_f64("gain")?);
    if semitones.is_none() && gain.is_none() {
        return Err("give semitones, gain or both".into());
    }
    if let Some(semitones) = semitones.filter(|s| !(-MAX_SEMITONES..=MAX_SEMITONES).contains(s)) {
        return Err(format!("semitones must be from -{MAX_SEMITONES} to {MAX_SEMITONES}, got {semitones}").into());
    }
    if let Some(gain) = gain.filter(|g| !(0.0..=MAX_GAIN).contains(g)) {
        return Err(format!("gain must be from 0 to {MAX_GAIN}, got {gain}").into());
    }
    let mut edits = session.note_edits(content).ok_or("the clip has no found notes: run clip.findNotes first")?;
    let note = edits.notes.iter_mut().find(|n| n.key == key).ok_or_else(|| format!("no found note is on key {key}"))?;
    note.semitones = semitones.unwrap_or(note.semitones);
    note.gain = gain.unwrap_or(note.gain);
    apply(session, content, &edits)
}

/// `clip.clearNotes`: forgets the clip's found notes and plays its file as it was.
pub(crate) fn clear_notes(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let content = content_of(session, params)?;
    let mut edits = session.note_edits(content).ok_or("the clip has no found notes")?;
    edits.notes.clear();
    let region = render(session, content, &edits)?;
    let content = session.project.contents.iter_mut().find(|c| c.id == content).ok_or("the clip is missing")?;
    clear(content);
    point(content, region.clone());
    Ok(json!({ "file": region.file }))
}

/// Writes `edits` on the content and points its audio at the sound they make.
fn apply(session: &mut Session, id: ContentId, edits: &NoteEdits) -> Result<Value, CommandError> {
    let region = render(session, id, edits)?;
    let content = session.project.contents.iter_mut().find(|c| c.id == id).ok_or("the clip is missing")?;
    edits.write(content);
    point(content, region.clone());
    let mut result = edits.json();
    result["file"] = json!(region.file);
    Ok(result)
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
    let list: Vec<Edit> = edits
        .notes
        .iter()
        .filter(|n| n.edited())
        .map(|n| Edit { key: n.key, semitones: n.semitones, gain: n.gain })
        .collect();
    if list.is_empty() {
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
    let analysis = analysis(session, content, edits, &pcm)?;
    let edited = analysis.apply(&pcm.samples, &list).map_err(|e| e.to_string())?;
    // The writer takes stereo.
    let samples: Vec<f32> = match pcm.channels {
        2 => edited,
        _ => edited.iter().flat_map(|x| [*x, *x]).collect(),
    };
    std::fs::create_dir_all(&folder).map_err(|e| format!("could not make {}: {e}", folder.display()))?;
    let name = session.project.content(content).map_or_else(String::new, |c| c.name.clone());
    let path = crate::editing::free_path(&folder, &format!("{} notes", crate::editing::sanitized(&name)))?;
    crate::editing::write_wav(&path, pcm.sample_rate, &samples)?;
    let key = crate::files::absolute(&path).display().to_string();
    session.add_audio(key.clone(), AudioData { sample_rate: pcm.sample_rate, channels: 2, samples });
    Ok(AudioRegion {
        file: key.clone(),
        absolute_file: Some(key),
        sample_rate: Some(pcm.sample_rate),
        channels: Some(2),
        duration_seconds: Some(seconds),
        stream: None,
    })
}

/// The measured chord `edits` are made with: the one a search left, else measured now from the
/// notes as they are written on the clip (a project opened again has no search behind it).
fn analysis(
    session: &mut Session,
    content: ContentId,
    edits: &NoteEdits,
    pcm: &Arc<AudioData>,
) -> Result<Arc<Analysis>, CommandError> {
    let frames = edits.frames(pcm.sample_rate);
    let keys: Vec<u8> = edits.notes.iter().map(|n| n.key).collect();
    let fits = |found: &&Found| Arc::ptr_eq(&found.pcm, pcm) && found.frames == frames;
    if let Some(found) = session.note_search.found.as_ref().filter(fits).filter(|found| found.keys() == keys) {
        return Ok(found.analysis.clone());
    }
    let known = session.note_search.found.as_ref().filter(fits).map(|found| found.report.clone());
    let notes =
        edits.notes.iter().map(|n| SourceNote { key: n.key, f0_hz: n.f0_hz, inharmonicity: n.inharmonicity }).collect();
    let found =
        measure(content, edits.source.clone(), pcm.clone(), frames, Some(Notes::Fitted(notes)), known, &mut |_, _| {
            true
        })?;
    let analysis = found.analysis.clone();
    session.note_search.found = Some(found);
    Ok(analysis)
}
