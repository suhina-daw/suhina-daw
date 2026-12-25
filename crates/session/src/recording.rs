// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Recording ([`docs/spec/recording.md`](../../../docs/spec/recording.md)): takes of what the
//! armed tracks play, into a clip slot or the arrangement, with an optional count-in. The engine
//! hands out what it records (notes, and the input in chunks) through its recording rings; the
//! recording thread ([`crate::record_writer`]) empties them, writing audio takes to files, and
//! the session turns each finished take into a clip, one undo step per take.
//!
//! A take's start and end are beats: the launcher clock's for a slot (launch boundaries count in
//! it), the arrangement's for the arrangement. A take that has an end is finished once the clock
//! is past it by a moment (notes played before the end reach the engine a little after it) or,
//! for audio, once its file is.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use suhina_engine::{LaunchCommand, RecordedJump, RecordedNote};
use suhina_model::{
    AudioRegion, Clip, ClipContent, ContentId, ContentLane, DeviceId, InputChannels, LaneData, LoopRange, Note,
    Project, TakeLane, TrackId,
};

use crate::files::TrackKind;

use crate::commands::Args;
use crate::commands::{column_index, scene_id, scene_index, track_id};
use crate::record_writer::{Order, RecordThread, Report};
use crate::{CommandError, Session};

/// The count-ins that can be chosen, in bars.
pub const COUNT_IN_BARS: [u8; 4] = [0, 1, 2, 4];
/// The folder next to the project file that audio takes are written to.
pub const RECORDED_FOLDER: &str = "Recorded";
/// How long past its end a take waits for notes still on their way: played before the end,
/// they reach the engine one key-to-sound latency after it.
const SETTLE: Duration = Duration::from_millis(300);
/// How long a slot whose take became a clip is asked to play until the engine has the clip.
const RESUME_FOR: Duration = Duration::from_secs(2);
/// The shortest recorded note, in beats.
const MIN_NOTE: f64 = 1.0 / 128.0;

/// Where a take goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Sampler { device: DeviceId },
    Slot { scene: usize },
    Arrangement,
}

/// Where the transport is at the player's last published block: the launcher clock's beat and
/// tempo, the arrangement playhead's beat and tempo, the next launch boundary, and the play
/// start marker. A scene tempo can take the launcher off the project's tempo map, so a slot take
/// uses the launcher and the arrangement and Sampler takes use the arrangement.
#[derive(Debug, Clone, Copy)]
struct TransportClock {
    running: bool,
    launcher_beat: f64,
    arrangement_beat: f64,
    launch_beat: f64,
    start_marker: f64,
    launcher_tempo_bpm: f64,
    arrangement_tempo_bpm: f64,
}

impl TransportClock {
    fn beat_for(self, target: Target) -> f64 {
        match target {
            Target::Slot { .. } => self.launcher_beat,
            Target::Arrangement | Target::Sampler { .. } => self.arrangement_beat,
        }
    }

    fn tempo_bpm_for(self, target: Target) -> f64 {
        match target {
            Target::Slot { .. } => self.launcher_tempo_bpm,
            Target::Arrangement | Target::Sampler { .. } => self.arrangement_tempo_bpm,
        }
    }
}

/// One track's take.
struct Take {
    track: TrackId,
    target: Target,
    /// The file an audio take is written to; `None` for a MIDI take.
    file: Option<PathBuf>,
    /// The beat it starts at: the launcher clock's for a slot, the arrangement's otherwise.
    start: f64,
    /// The beat it ends at, once asked, and when that was asked.
    end: Option<f64>,
    asked: Option<Instant>,
    /// Whether the slot plays the clip once it is made.
    play: bool,
    notes: Vec<RecordedNote>,
    /// An audio take: frames written so far, whether it was told its end, and its file once
    /// finished (frames, channels, why it ended early).
    written: u64,
    end_sent: bool,
    finished: Option<(u64, u16, Option<String>)>,
    /// Where the arrangement's playhead jumped while it recorded (the loop wrapping, a click on
    /// the ruler): each jump begins a new pass, kept as a take of its own (#909).
    jumps: Vec<RecordedJump>,
    /// The renderer frame an audio take's first frame lines up with, once it is written.
    began: Option<u64>,
    /// An audio take's waveform so far: the peak of every [`crate::record_writer::PEAK_FRAMES`]
    /// frames written, for the window to draw while it records.
    peaks: Vec<f32>,
}

/// The most jumps one take keeps, and the most peaks of its waveform (about six hours at 48 kHz).
const MAX_JUMPS: usize = 4096;
const MAX_PEAKS: usize = 1 << 21;

/// A take as the window draws it while it records into the arrangement (#909): where it is,
/// its notes or waveform so far.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveTake {
    pub track: TrackId,
    /// The beats the pass covers on the arrangement: from where it started (or the playhead
    /// jumped to) to the playhead, or to where the next pass began.
    pub start: f64,
    pub end: f64,
    /// The pass's notes: start and length in beats from `start`, key. A held key reaches `end`.
    pub notes: Vec<(f64, f64, u8)>,
    /// An audio take's waveform in this pass: peaks from 0 to 1, evenly over `start` to where
    /// the file has got to (`peaks_end`).
    pub audio: bool,
    pub peaks: Vec<f32>,
    pub peaks_end: f64,
    /// A pass the loop or a jump already ended while the take goes on: drawn as a take lane
    /// under the track, not on it (#909).
    pub finished: bool,
}

/// The session's recording state; arming stays with the session.
#[derive(Default)]
pub(crate) struct Recording {
    /// The recording threads: the newest reads the playing engine; older ones finish the takes
    /// of an engine that was replaced.
    threads: Vec<RecordThread>,
    sample_rate: u32,
    count_in_bars: u8,
    /// The arrangement records (`transport.record`).
    arrangement: bool,
    takes: Vec<Take>,
    /// The engine was told to record and not yet told to stop.
    engine_on: bool,
    /// What the window has not shown yet.
    notices: Vec<String>,
    /// A copy for `record.state` readings, cleared once the window's frame has let every
    /// surface program read it; a notice made after that look stays for the next one.
    surface_notices: Vec<String>,
    /// Slots whose new clip should play: track, slot, the clock beat it started at, until when.
    resumes: Vec<(TrackId, usize, f64, Instant)>,
}

impl Recording {
    /// Reads what a new engine records from now on.
    pub(crate) fn attach(&mut self, receiver: Option<suhina_engine::RecordReceiver>, sample_rate: u32) {
        self.engine_on = false;
        self.sample_rate = sample_rate;
        let Some(receiver) = receiver else { return };
        match RecordThread::start(receiver, sample_rate) {
            Ok(thread) => self.threads.push(thread),
            Err(e) => self.note(e),
        }
        // Threads of engines gone with nothing left to write are let go.
        let keep = self.threads.len().saturating_sub(4);
        if keep > 0 && self.takes.iter().all(|t| t.file.is_none()) {
            self.threads.drain(..keep);
        }
    }

    /// Queues a notice for the window and for `record.state` readings. The surface copy is
    /// taken again until the frame's program poll has run, so every subscription sees it.
    fn note(&mut self, notice: String) {
        self.notices.push(notice.clone());
        self.surface_notices.push(notice);
    }

    /// Whether `track` has a take that has not been put in the project yet.
    pub(crate) fn records_on(&self, track: TrackId) -> bool {
        self.take_on(track).is_some()
    }

    fn take_on(&self, track: TrackId) -> Option<&Take> {
        self.takes.iter().find(|t| t.track == track)
    }
}

/// What an armed track records: audio when it has an audio input, notes when it plays notes.
fn kind_of(p: &Project, track: TrackId) -> Option<bool> {
    let t = p.track(track)?;
    if t.audio_input.channels != InputChannels::None {
        Some(true)
    } else if t.content.notes {
        Some(false)
    } else {
        None
    }
}

fn track_name(p: &Project, track: TrackId) -> String {
    p.shown_track_name(track)
}

impl Session {
    pub fn recording_sampler(&self, track: TrackId, device: DeviceId) -> bool {
        self.live
            .recording
            .takes
            .iter()
            .any(|t| t.track == track && t.target == Target::Sampler { device } && t.end.is_none())
    }
    /// The count-in recording waits for when it starts the transport, in bars (0 for none).
    /// Where the metronome's click joins the output, as `transport.setMetronome` left it.
    pub fn click_route(&self) -> suhina_engine::ClickRoute {
        self.live.click_route
    }

    pub fn count_in_bars(&self) -> u8 {
        self.live.recording.count_in_bars
    }

    /// Whether `track` holds no clip, on its lane, take lanes or slots: such a track takes the
    /// kind of what is dropped on it (#945).
    pub fn track_is_empty(&self, track: TrackId) -> bool {
        crate::track_kind::is_empty(&self.project, track)
    }

    /// Counts the project's changes, edits and kept takes alike: a view built from the project
    /// is out of date when it moved (a take kept while polling, #909).
    pub fn change_count(&self) -> u64 {
        self.history.changes
    }

    /// Whether a take is being recorded now, into the arrangement or a slot: what auto-arm
    /// (#834) leaves the arm alone for, so a take is not cut off. A take asked to end counts
    /// until it is a clip: a slot's records on to its launch boundary, and either waits a
    /// moment after for the notes on their way.
    pub fn is_recording(&self) -> bool {
        !self.live.recording.takes.is_empty()
    }

    /// Whether the arrangement records (`transport.record`).
    pub fn records_arrangement(&self) -> bool {
        self.live.recording.arrangement
    }

    /// Live arrangement take spans, read on the UI thread without editing the project.
    /// A stopped take remains visible until its writer commits it.
    pub fn arrangement_recording_spans(&self) -> Vec<(TrackId, f64, f64)> {
        let beat = self.player().map_or(0.0, |player| player.monitor().arrangement_beat());
        self.live
            .recording
            .takes
            .iter()
            .filter(|take| take.target == Target::Arrangement)
            .filter_map(|take| {
                let end = take.end.unwrap_or(beat);
                (end.is_finite() && take.start.is_finite() && end >= take.start)
                    .then_some((take.track, take.start, end))
            })
            .collect()
    }

    /// The slot `track` records into (its scene index), while a take there has not ended.
    pub fn recording_slot(&self, track: TrackId) -> Option<usize> {
        self.live.recording.takes.iter().find(|t| t.track == track && t.end.is_none()).and_then(|t| match t.target {
            Target::Slot { scene } => Some(scene),
            Target::Arrangement | Target::Sampler { .. } => None,
        })
    }

    /// Where the transport is, from the player's monitor. `None` without a player.
    fn clock(&self) -> Option<TransportClock> {
        let monitor = self.player()?.monitor();
        Some(TransportClock {
            running: monitor.running(),
            launcher_beat: monitor.beat(),
            arrangement_beat: monitor.arrangement_beat(),
            launch_beat: monitor.launch_beat(),
            start_marker: monitor.start_beat(),
            launcher_tempo_bpm: monitor.tempo_bpm(),
            arrangement_tempo_bpm: monitor.arrangement_tempo_bpm(),
        })
    }

    /// The file an audio take of `track` starting at `start` goes to: one no take writes to,
    /// neither those already running nor `starting` (the files of the takes starting with it,
    /// which may be of tracks with the same name).
    fn take_file(&self, track: TrackId, start: f64, starting: &[Option<PathBuf>]) -> Result<PathBuf, CommandError> {
        let folder = self
            .source()
            .and_then(std::path::Path::parent)
            .map(|f| f.join(RECORDED_FOLDER))
            .ok_or("save the project first: recorded audio is written to a folder next to the project file")?;
        let p = &self.project;
        let bar = p.transport.meter().position(start.max(0.0)).bar + 1;
        let base = crate::editing::sanitized(&track_name(p, track));
        let name = format!("{base} bar {bar}");
        // A file another take of this session is writing is taken too.
        for n in 1..=crate::editing::MAX_NAME_TRIES {
            let file = if n == 1 { format!("{name}.wav") } else { format!("{name} {n}.wav") };
            let path = folder.join(file);
            let taken = self.live.recording.takes.iter().any(|t| t.file.as_ref() == Some(&path))
                || starting.iter().any(|f| f.as_ref() == Some(&path));
            if !path.exists() && !taken {
                return Ok(path);
            }
        }
        Err(format!("no free file name for {name:?} in {}", folder.display()).into())
    }

    /// Starts a take of each of `tracks` into `target` at `start`, turning the engine's recording
    /// on, and starts the transport (after the count-in) when it is stopped.
    fn begin_takes(
        &mut self,
        tracks: &[TrackId],
        target: Target,
        start: f64,
        running: bool,
    ) -> Result<(), CommandError> {
        let mut files = Vec::new();
        for &track in tracks {
            let audio = kind_of(&self.project, track).ok_or_else(|| {
                format!(
                    "track {:?} has nothing to record: no audio input and no notes",
                    track_name(&self.project, track)
                )
            })?;
            let file = if audio { Some(self.take_file(track, start, &files)?) } else { None };
            files.push(file);
        }
        let thread = self
            .live
            .recording
            .threads
            .last()
            .ok_or("the audio engine records nothing (it was opened without recording)")?;
        for (&track, file) in tracks.iter().zip(&files) {
            if let Some(path) = file {
                thread.send(Order::Start {
                    track,
                    path: path.clone(),
                    start,
                    by_clock: matches!(target, Target::Slot { .. }),
                })?;
            }
        }
        let player = self
            .sync
            .player
            .as_mut()
            .ok_or("no audio engine is attached; open the project in the app or with --audio")?;
        player.send(LaunchCommand::SetRecording { on: true })?;
        self.live.recording.engine_on = true;
        // A track recording into the arrangement does not play its arrangement meanwhile: the
        // take replaces what it covers, so an old clip there is not heard under it.
        if matches!(target, Target::Arrangement) {
            for &track in tracks {
                player.send(LaunchCommand::RecordArrangementOnTrack { track, on: true })?;
            }
        }
        if !running {
            let bars = f64::from(self.live.recording.count_in_bars);
            let bar_beats = self.project.transport.meter().position(start.max(0.0)).bar_beats;
            player.send(LaunchCommand::CountIn { beats: bars * bar_beats, bar_beats })?;
        }
        for (&track, file) in tracks.iter().zip(files) {
            self.live.recording.takes.push(Take {
                track,
                target,
                file,
                start,
                end: None,
                asked: None,
                play: false,
                notes: Vec::new(),
                written: 0,
                end_sent: false,
                finished: None,
                jumps: Vec::new(),
                began: None,
                peaks: Vec::new(),
            });
        }
        Ok(())
    }

    /// Ends every take where the transport is now, none of them played: the transport stops or
    /// the engine is replaced.
    pub(crate) fn end_takes_now(&mut self) {
        let Some(clock) = self.clock() else {
            for take in &mut self.live.recording.takes {
                take.end.get_or_insert(take.start);
                take.asked.get_or_insert_with(Instant::now);
            }
            self.live.recording.arrangement = false;
            self.send_ends();
            return;
        };
        for take in &mut self.live.recording.takes {
            let beat = clock.beat_for(take.target);
            let now = if take.end.is_some_and(|end| end < beat) { take.end } else { Some(beat) };
            take.end = now;
            take.asked = Some(Instant::now());
            take.play = false;
        }
        self.live.recording.arrangement = false;
        self.send_ends();
    }

    /// `clip.launch` on a slot that records: ends its take at the next launch boundary, and the
    /// new clip plays from there. Returns the answer, or `None` when the slot does not record.
    pub(crate) fn end_slot_take(&mut self, column: usize, scene: usize) -> Option<Value> {
        let track = self.project.launcher.columns.get(column)?.track;
        let boundary = self.clock().map(|clock| clock.launch_beat);
        let take = self
            .live
            .recording
            .takes
            .iter_mut()
            .find(|t| t.track == track && t.target == (Target::Slot { scene }) && t.end.is_none())?;
        let end = boundary.unwrap_or(take.start).max(take.start);
        take.end = Some(end);
        take.asked = Some(Instant::now());
        take.play = true;
        self.send_ends();
        Some(
            json!({ "scene": scene, "scene_id": scene_id(&self.project, scene), "queued": "end recording", "end_beat": end }),
        )
    }

    /// Takes in what the recording thread has, finishes the takes that are done (one undo step
    /// each), turns the engine's recording off when nothing records, and asks slots whose new
    /// clip should play to play. Call it often: the window does every frame, through
    /// [`crate::Projects::poll_plugins`]. Returns what the user should hear about.
    pub fn poll_recording(&mut self) -> Vec<String> {
        self.poll_recording_after(SETTLE, true)
    }

    /// Polls as [`Session::poll_recording`] does, but leaves the notices in the session's queue
    /// so a surface program's `record.state` reading and the window can both see them.
    pub(crate) fn poll_recording_keeping_notices(&mut self) {
        let _ = self.poll_recording_after(SETTLE, false);
    }

    /// Lets the notices the frame's program poll has already offered to `record.state` readings
    /// go. A notice made after that poll is not cleared, so the next reading still carries it.
    pub(crate) fn clear_surface_recording_notices(&mut self) {
        self.live.recording.surface_notices.clear();
    }

    /// Waits for the recording threads to take in what the engine has recorded so far, then polls
    /// as [`Session::poll_recording`] does, without the settling time: the notes and frames
    /// "on their way" are all here. For offline renders and tests, which render a fixed number of
    /// frames and need the same result however the threads are scheduled. With `finish`, no more
    /// audio is coming either, so a take that was ended is finished now.
    pub fn sync_recording(&mut self, finish: bool) -> Vec<String> {
        let settle = if finish { Duration::ZERO } else { SETTLE };
        // The first poll tells the threads where takes end; the second reads what they made of it.
        let mut notices = self.poll_recording_after(settle, true);
        for thread in &self.live.recording.threads {
            thread.sync(finish);
        }
        notices.extend(self.poll_recording_after(settle, true));
        notices
    }

    /// No renderer writes more frames after a project is parked. Finish its
    /// recording writers now, preserving notices for the next foreground poll.
    pub(crate) fn finish_suspended_recording(&mut self) {
        let notices = self.sync_recording(true);
        self.live.recording.notices.extend(notices);
    }

    fn poll_recording_after(&mut self, settle: Duration, take_notices: bool) -> Vec<String> {
        for thread in &self.live.recording.threads {
            while let Some(report) = thread.report() {
                match report {
                    Report::Note(note) => {
                        if let Some(take) = self.live.recording.takes.iter_mut().find(|t| t.track == note.track) {
                            take.notes.push(note);
                        }
                    }
                    Report::Written { track, frames, peaks } => {
                        if let Some(take) = self.live.recording.takes.iter_mut().find(|t| t.track == track) {
                            take.written = frames;
                            let room = MAX_PEAKS.saturating_sub(take.peaks.len());
                            take.peaks.extend(peaks.into_iter().take(room));
                        }
                    }
                    Report::Jump(jump) => {
                        // Every arrangement take not yet kept begins a new pass there. The engine
                        // reports jumps only while recording, so one that reaches us after Stop
                        // still belongs to the take Stop ended; a take that began after it does
                        // not get it.
                        for take in self.live.recording.takes.iter_mut().filter(|t| {
                            t.target == Target::Arrangement
                                && t.jumps.len() < MAX_JUMPS
                                && t.began.is_none_or(|began| jump.position >= began)
                        }) {
                            take.jumps.push(jump);
                        }
                    }
                    Report::Began { track, path, position } => {
                        if let Some(take) = self
                            .live
                            .recording
                            .takes
                            .iter_mut()
                            .find(|t| t.track == track && t.file.as_ref() == Some(&path))
                        {
                            take.began = Some(position);
                        }
                    }
                    Report::Finished { track, path, frames, channels, error } => {
                        if let Some(take) = self
                            .live
                            .recording
                            .takes
                            .iter_mut()
                            .find(|t| t.track == track && t.file.as_ref() == Some(&path))
                        {
                            take.written = frames;
                            take.finished = Some((frames, channels, error));
                        }
                    }
                }
            }
        }
        self.send_ends();
        let clock = self.clock();
        let running = clock.is_some_and(|clock| clock.running);
        let now_clock = clock.map_or(0.0, |clock| clock.launcher_beat);
        // A slot take is past its end once the clock is; an arrangement take ends where the
        // transport is when asked. Either then waits a moment for notes on their way.
        let mut done = Vec::new();
        for (index, take) in self.live.recording.takes.iter_mut().enumerate() {
            let (Some(end), Some(asked)) = (take.end, take.asked) else { continue };
            let past_end = match take.target {
                // The clock adds up a step per frame: a boundary is reached within rounding.
                Target::Slot { .. } if running => now_clock >= end - 1e-6,
                _ => true,
            };
            if !past_end {
                take.asked = Some(Instant::now());
                continue;
            }
            if asked.elapsed() < settle {
                continue;
            }
            if take.file.is_some() && take.finished.is_none() {
                continue;
            }
            done.push(index);
        }
        for index in done.into_iter().rev() {
            let take = self.live.recording.takes.remove(index);
            if let Err(e) = self.commit_take(take, now_clock) {
                self.live.recording.note(e.message);
            }
        }
        // The recorder off also ends every track's recording into the arrangement in the engine,
        // a column whose own end was refused included: while the engine's queue is full it is
        // sent again at the next poll, never given up.
        if self.live.recording.takes.is_empty() && self.live.recording.engine_on {
            let sent = self
                .sync
                .player
                .as_mut()
                .is_none_or(|player| player.send(LaunchCommand::SetRecording { on: false }).is_ok());
            if sent {
                self.live.recording.engine_on = false;
            }
        }
        self.resume_slots(now_clock);
        if take_notices {
            std::mem::take(&mut self.live.recording.notices)
        } else {
            self.live.recording.notices.clone()
        }
    }

    /// Tells the recording thread where each audio take ends, as soon as that is known, so it
    /// writes nothing past it.
    fn send_ends(&mut self) {
        let threads = &self.live.recording.threads;
        for take in self.live.recording.takes.iter_mut().filter(|t| t.file.is_some() && !t.end_sent) {
            let Some(end) = take.end else { continue };
            take.end_sent = true;
            // Every thread hears it; only the one writing the take acts on it.
            for thread in threads {
                let _ = thread.send(Order::End { track: take.track, beats: end - take.start });
            }
        }
    }

    /// Asks the engine to play each slot whose take just became a clip, as if launched at its
    /// beat, until it does.
    fn resume_slots(&mut self, now_clock: f64) {
        let resumes = std::mem::take(&mut self.live.recording.resumes);
        if self.sync.player.is_none() {
            return;
        }
        for (track, slot, at, until) in resumes {
            let Some(player) = self.sync.player.as_mut() else { return };
            let monitor = player.monitor();
            let playing = monitor.track_status(track).and_then(|column| column.status.playing) == Some(slot);
            if playing || !monitor.running() || Instant::now() > until {
                continue;
            }
            let elapsed = (now_clock - at).max(0.0);
            if player.send(LaunchCommand::ResumeTrack { track, slot: Some(slot), elapsed_beats: elapsed }).is_ok() {
                self.live.recording.resumes.push((track, slot, at, until));
            }
        }
    }

    /// Makes `take` a clip: one undo step.
    fn commit_take(&mut self, take: Take, now_clock: f64) -> Result<(), CommandError> {
        if let Target::Sampler { device } = take.target {
            let path = take.file.as_ref().ok_or("sampler recording has no audio file")?;
            if take.finished.as_ref().is_none_or(|(frames, _, _)| *frames < 2) {
                return Err(format!("sample recording was empty: {}", path.display()).into());
            }
            // A load refused now (a macro mapped one of the parameters it writes while the take
            // ran) keeps the recording: the notice names its file, so the audio stays reachable.
            self.execute(
                "device.loadSample",
                &json!({"track": take.track.0, "device": {"id": device.0}, "path": path.display().to_string()}),
            )
            .map_err(|e| format!("{}; the recording is kept at {}", e.message, path.display()))?;
            return Ok(());
        }
        if take.target == Target::Arrangement {
            return self.commit_arrangement_take(&take);
        }
        let end = take.end.unwrap_or(take.start);
        let tempo = self.clock().map_or(self.project.transport.tempo_bpm, |clock| clock.tempo_bpm_for(take.target));
        let (lane, length) = match &take.file {
            None => {
                let mut length = end - take.start;
                if (length.is_nan() || length <= 0.0) && take.target == Target::Arrangement {
                    // The playhead looped back past the start: the clip spans what was played.
                    let field = |n: &RecordedNote| n.beat - take.start;
                    let last = take.notes.iter().map(field).fold(0.0, f64::max);
                    length = (last.ceil()).max(self.project.transport.meter().position(take.start.max(0.0)).bar_beats);
                }
                if !(length > 0.0 && length.is_finite()) {
                    return Ok(());
                }
                (LaneData::Notes(notes_of(&take, length).into()), length)
            }
            Some(path) => {
                let (frames, channels, error) = take.finished.clone().unwrap_or((0, 1, None));
                if let Some(error) = error {
                    self.live.recording.note(error);
                }
                if frames == 0 {
                    self.live
                        .recording
                        .note(format!("nothing was recorded on {}", track_name(&self.project, take.track)));
                    let _ = std::fs::remove_file(path);
                    return Ok(());
                }
                let data = self
                    .decoded_audio(path)
                    .map_err(|e| format!("the recording {} could not be read back: {e}", path.display()))?;
                let rate = data.sample_rate.max(1);
                let seconds = frames as f64 / f64::from(rate);
                let length = seconds * tempo / 60.0;
                let key = crate::files::absolute(path).display().to_string();
                let region = AudioRegion {
                    file: key.clone(),
                    absolute_file: Some(key),
                    sample_rate: Some(rate),
                    channels: Some(channels),
                    duration_seconds: Some(seconds),
                    stream: None,
                };
                (LaneData::Audio(region), length)
            }
        };
        let name = track_name(&self.project, take.track);
        let kind = if take.file.is_some() { TrackKind::Audio } else { TrackKind::Midi };
        let before = self.project.clone();
        let mut placed_slot = None;
        let result = (|| -> Result<(), CommandError> {
            let p = &mut self.project;
            let source = crate::files::Source { kind, name, length, lane, audio: Default::default(), loops: true };
            match take.target {
                Target::Slot { scene } => {
                    let column = p
                        .launcher
                        .columns
                        .iter()
                        .position(|c| c.track == take.track)
                        .ok_or("the track has no clip slots")?;
                    let slots = &p.launcher.columns.get(column).ok_or("the track has no clip slots")?.slots;
                    // The slot it started in while still empty, else the first empty one below.
                    let row = (scene..slots.len())
                        .find(|&row| slots.get(row).is_some_and(|s| s.clip.is_none()))
                        .unwrap_or(p.launcher.scenes.len().max(slots.len()));
                    crate::files::place_clip(p, take.track, source, Some(row), 0.0, false)?;
                    if let Some(clip) = p
                        .launcher
                        .columns
                        .get_mut(column)
                        .and_then(|c| c.slots.get_mut(row))
                        .and_then(|s| s.clip.as_mut())
                    {
                        clip.loop_range = Some(LoopRange { start: 0.0, end: length });
                    }
                    placed_slot = Some((take.track, row));
                }
                Target::Sampler { .. } => return Err("sampler take must be committed as a source".into()),
                Target::Arrangement => {
                    crate::files::place_clip(p, take.track, source, None, take.start.max(0.0), false)?;
                }
            }
            // The take's clip, and the second part of a clip it split, get their ids (ADR 0025).
            p.assign_ids()?;
            p.validate()
                .map_err(|errors| CommandError::new(format!("the take would leave an invalid project: {errors:?}")))
        })();
        if let Err(e) = result {
            self.project = before;
            return Err(e);
        }
        self.color_new_clips(&before);
        self.history.changes = self.history.changes.wrapping_add(1);
        self.push_undo(before);
        self.update_player(None)?;
        self.send_armed();
        if let (Some((track, row)), true) = (placed_slot, take.play) {
            let at = end;
            if now_clock >= at - 1e-6 {
                self.live.recording.resumes.push((track, row, at, Instant::now() + RESUME_FOR));
            }
        }
        Ok(())
    }
}

/// One pass of an arrangement take over the beats: where it starts on the arrangement and how
/// long it is, the renderer frames it begins and ends at (`None` for the take's own start and
/// end), and beats per frame in it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pass {
    start: f64,
    length: f64,
    from: Option<u64>,
    until: Option<u64>,
    beats_per_frame: f64,
}

/// The shortest pass kept, in beats: a jump right after another leaves nothing to keep.
const MIN_PASS: f64 = 1.0 / 64.0;

/// The passes of an arrangement take: one, or one more after each jump of the playhead, the
/// last ending at `end`.
fn passes_of(start: f64, end: f64, jumps: &[RecordedJump]) -> Vec<Pass> {
    let mut passes = Vec::new();
    let mut pass = Pass { start, length: 0.0, from: None, until: None, beats_per_frame: 0.0 };
    for jump in jumps {
        passes.push(Pass { length: jump.from - pass.start, until: Some(jump.position), ..pass });
        pass = Pass {
            start: jump.beat,
            length: 0.0,
            from: Some(jump.position),
            until: None,
            beats_per_frame: jump.beats_per_frame,
        };
    }
    passes.push(Pass { length: end - pass.start, ..pass });
    passes
}

/// Whether `note` was played in `pass`, and where then, in beats from the pass's start.
fn in_pass(note: &RecordedNote, pass: &Pass, take_start: f64) -> Option<f64> {
    if pass.from.is_some_and(|from| note.position < from) || pass.until.is_some_and(|until| note.position >= until) {
        return None;
    }
    Some(match pass.from {
        None => note.beat - take_start,
        Some(from) => (note.position - from) as f64 * pass.beats_per_frame,
    })
}

impl Session {
    /// The takes recording into the arrangement now, as the window draws them (#909).
    pub fn live_takes(&self) -> Vec<LiveTake> {
        let Some(clock) = self.clock() else { return Vec::new() };
        let beat = clock.arrangement_beat;
        let tempo = clock.arrangement_tempo_bpm;
        let rate = f64::from(self.live.recording.sample_rate.max(1));
        self.live
            .recording
            .takes
            .iter()
            .filter(|t| t.target == Target::Arrangement)
            .flat_map(|take| {
                let end = take.end.unwrap_or(beat);
                let passes = passes_of(take.start, end, &take.jumps);
                let last = passes.len().saturating_sub(1);
                // Every pass of the take: the ones the loop or a jump already ended show as take
                // lanes while the take goes on, the last on the track (#909).
                passes.into_iter().enumerate().map(move |(index, pass)| {
                    let length = pass.length.max(0.0);
                    let played = take.notes.iter().filter_map(|n| in_pass(n, &pass, take.start).map(|at| (n, at)));
                    let notes = notes_in(played, length).into_iter().map(|n| (n.time, n.duration, n.key)).collect();
                    // The peaks of this pass: from the frame it began at to the one it ended at.
                    let peak_frames = crate::record_writer::PEAK_FRAMES;
                    let beats_per_peak = peak_frames as f64 / rate * tempo / 60.0;
                    let peak_at = |frame: Option<u64>| match (frame, take.began) {
                        (Some(frame), Some(began)) => {
                            usize::try_from(frame.saturating_sub(began) / peak_frames).unwrap_or(usize::MAX)
                        }
                        _ => 0,
                    };
                    let first = peak_at(pass.from).min(take.peaks.len());
                    let until =
                        pass.until.map_or(take.peaks.len(), |u| peak_at(Some(u))).clamp(first, take.peaks.len());
                    let peaks = take.peaks.get(first..until).unwrap_or_default().to_vec();
                    LiveTake {
                        track: take.track,
                        start: pass.start,
                        end: pass.start + length,
                        notes,
                        audio: take.file.is_some(),
                        peaks_end: pass.start + peaks.len() as f64 * beats_per_peak,
                        peaks,
                        finished: index < last,
                    }
                })
            })
            .collect()
    }

    /// Makes an arrangement take clips, one per pass over the beats: each on its track, the
    /// later passes over the earlier ones so the latest plays, and each kept as a take lane under
    /// the track (comping, #909). One undo step.
    fn commit_arrangement_take(&mut self, take: &Take) -> Result<(), CommandError> {
        let end = take.end.unwrap_or(take.start);
        let tempo = self.clock().map_or(self.project.transport.tempo_bpm, |clock| clock.tempo_bpm_for(take.target));
        let mut passes = passes_of(take.start, end, &take.jumps);
        suhina_plugins::trace!(
            "take on track {}: beats {:.3} to {end:.3}, {} jumps, {} passes {:?}",
            take.track.0,
            take.start,
            take.jumps.len(),
            passes.len(),
            passes.iter().map(|p| (p.start, p.length, p.from, p.until)).collect::<Vec<_>>()
        );
        let bar = self.project.transport.meter().position(take.start.max(0.0)).bar_beats;
        if let Some(last) = passes.last_mut()
            && take.file.is_none()
            && last.length.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
        {
            // The playhead ended before the pass began: it spans what was played in it.
            let in_last = take.notes.iter().filter_map(|n| in_pass(n, last, take.start));
            last.length = in_last.fold(0.0, f64::max).ceil().max(bar);
        }
        passes.retain(|p| p.length.is_finite() && p.length >= MIN_PASS && p.start.is_finite() && p.start >= 0.0);
        let name = track_name(&self.project, take.track);
        // An audio take is one file; its passes are clips of that file from where each began.
        let audio = match &take.file {
            None => None,
            Some(path) => {
                let (frames, channels, error) = take.finished.clone().unwrap_or((0, 1, None));
                if let Some(error) = error {
                    self.live.recording.note(error);
                }
                if frames == 0 {
                    self.live.recording.note(format!("nothing was recorded on {name}"));
                    let _ = std::fs::remove_file(path);
                    return Ok(());
                }
                let data = self
                    .decoded_audio(path)
                    .map_err(|e| format!("the recording {} could not be read back: {e}", path.display()))?;
                let rate = data.sample_rate.max(1);
                let seconds = frames as f64 / f64::from(rate);
                let key = crate::files::absolute(path).display().to_string();
                let region = AudioRegion {
                    file: key.clone(),
                    absolute_file: Some(key),
                    sample_rate: Some(rate),
                    channels: Some(channels),
                    duration_seconds: Some(seconds),
                    stream: None,
                };
                Some((region, frames, f64::from(rate)))
            }
        };
        if passes.is_empty() {
            return Ok(());
        }
        let before = self.project.clone();
        let result = (|| -> Result<(), CommandError> {
            let p = &mut self.project;
            let beats_per_second = tempo / 60.0;
            let audio_content = match &audio {
                Some((region, frames, rate)) => {
                    let length = *frames as f64 / rate * beats_per_second;
                    Some(add_content(p, &name, length, LaneData::Audio(region.clone()))?)
                }
                None => None,
            };
            suhina_plugins::trace!(
                "take on track {}: file began at renderer frame {:?}, {:?} frames written",
                take.track.0,
                take.began,
                audio.as_ref().map(|(_, frames, _)| *frames)
            );
            // New takes go on from the highest number the track's takes show, so a name is never
            // used twice after a take was deleted.
            let mut taken = p
                .arrangement
                .takes
                .iter()
                .filter(|t| t.track == take.track)
                .filter_map(suhina_model::TakeLane::name_number)
                .max()
                .unwrap_or(0);
            for pass in &passes {
                let (content, offset, length) = match (&audio, audio_content) {
                    (Some((_, frames, rate)), Some(content)) => {
                        let began = take.began.unwrap_or(0);
                        let first = pass.from.map_or(0, |from| from.saturating_sub(began)).min(*frames);
                        let last = pass.until.map_or(*frames, |until| until.saturating_sub(began)).min(*frames);
                        let offset = first as f64 / rate * beats_per_second;
                        let length = pass.length.min(last.saturating_sub(first) as f64 / rate * beats_per_second);
                        (content, offset, length)
                    }
                    _ => {
                        let played = take.notes.iter().filter_map(|n| in_pass(n, pass, take.start).map(|at| (n, at)));
                        let notes = notes_in(played, pass.length);
                        (add_content(p, &name, pass.length, LaneData::Notes(notes.into()))?, 0.0, pass.length)
                    }
                };
                suhina_plugins::trace!(
                    "take on track {}: pass at beat {:.3} for {:.3} beats, file from {offset:.3} for {length:.3}{}",
                    take.track.0,
                    pass.start,
                    pass.length,
                    if length < MIN_PASS { ", dropped: nothing of it in the file" } else { "" }
                );
                if length < MIN_PASS {
                    continue;
                }
                let clip = put_clip(p, take.track, content, pass.start, offset, length)?;
                taken += 1;
                p.arrangement.takes.push(TakeLane {
                    track: take.track,
                    name: format!("Take {taken}"),
                    clips: vec![Clip { id: suhina_model::ClipId::NONE, ..clip }],
                    color: None,
                });
            }
            // The takes' clips, and the second parts of clips they split, get their ids (ADR 0025).
            p.assign_ids()?;
            p.validate()
                .map_err(|errors| CommandError::new(format!("the take would leave an invalid project: {errors:?}")))
        })();
        if let Err(e) = result {
            self.project = before;
            return Err(e);
        }
        // The clip the take put on the track takes the track type's color, as a new clip does.
        self.color_new_clips(&before);
        self.history.changes = self.history.changes.wrapping_add(1);
        self.push_undo(before);
        self.update_player(None)?;
        self.send_armed();
        Ok(())
    }
}

/// Adds a content of `length` beats holding `data` and returns its id.
fn add_content(p: &mut Project, name: &str, length: f64, data: LaneData) -> Result<ContentId, CommandError> {
    let id = ContentId(p.contents.iter().map(|c| c.id.0).max().unwrap_or(0).checked_add(1).ok_or("too many clips")?);
    // A new MIDI clip takes the project's default scale (ADR 0001 › Amendment: clip scales).
    let scale = if matches!(data, LaneData::Notes(_)) { p.default_scale } else { None };
    p.contents.push(ClipContent {
        linked: false,
        id,
        name: name.to_string(),
        length,
        lanes: vec![ContentLane { target: None, data }].into(),
        extensions: Default::default(),
        scale,
    });
    Ok(id)
}

/// Puts a clip of `content` from `offset` beats into it on `track`'s arrangement lane at `start`,
/// `length` beats long, replacing what it covers; returns the clip.
fn put_clip(
    p: &mut Project,
    track: TrackId,
    content: ContentId,
    start: f64,
    offset: f64,
    length: f64,
) -> Result<Clip, CommandError> {
    let clip = Clip {
        id: p.new_clip_id()?,
        content,
        start,
        length,
        offset,
        loop_range: None,
        enabled: true,
        fade_in: 0.0,
        fade_out: 0.0,
        fade_in_curve: Default::default(),
        fade_out_curve: Default::default(),
        follow_action: Default::default(),
        launch: Default::default(),
        color: None,
        ara: None,
        audio: Default::default(),
        swing: Default::default(),
        extensions: Default::default(),
    };
    let lane = match p.arrangement.lanes.iter().position(|l| l.track == Some(track)) {
        Some(lane) => lane,
        None => {
            let name = track_name(p, track);
            let id = p.new_lane_id()?;
            p.arrangement.lanes.push(suhina_model::ArrangementLane { id, name, track: Some(track), clips: Vec::new() });
            p.arrangement.lanes.len() - 1
        }
    };
    let mut clips = std::mem::take(&mut p.arrangement.lanes.get_mut(lane).ok_or("the lane is missing")?.clips);
    crate::commands::make_room(p, &mut clips, start, start + length);
    clips.push(clip.clone());
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    p.arrangement.lanes.get_mut(lane).ok_or("the lane is missing")?.clips = clips;
    Ok(clip)
}

/// The notes of a MIDI take, in beats from its start, cut at `length`.
fn notes_of(take: &Take, length: f64) -> Vec<Note> {
    let by_clock = take.target != Target::Arrangement;
    let at = |n: &RecordedNote| if by_clock { n.clock } else { n.beat } - take.start;
    notes_in(take.notes.iter().map(|n| (n, at(n))), length)
}

/// Notes from keys played and let go, each with where it was in beats from the start, cut at
/// `length`.
fn notes_in<'a>(played: impl IntoIterator<Item = (&'a RecordedNote, f64)>, length: f64) -> Vec<Note> {
    let mut open: [Option<(f64, f32)>; 128] = [None; 128];
    let mut notes = Vec::new();
    let close = |notes: &mut Vec<Note>, key: u8, (start, velocity): (f64, f32), end: f64| {
        if start >= 0.0 && start < length {
            notes.push(Note {
                time: start,
                duration: (end.min(length) - start).max(MIN_NOTE),
                key,
                velocity: velocity.clamp(1.0 / 127.0, 1.0),
                release_velocity: 0.5,
                channel: 0,
                muted: false,
                velocity_range: 0,
                expression: None,
            });
        }
    };
    for (note, beat) in played {
        let Some(slot) = open.get_mut(usize::from(note.key)) else { continue };
        if !beat.is_finite() {
            continue;
        }
        match note.velocity {
            Some(velocity) => {
                if let Some(held) = slot.replace((beat, velocity)) {
                    close(&mut notes, note.key, held, beat);
                }
            }
            None => {
                if let Some(held) = slot.take() {
                    close(&mut notes, note.key, held, beat);
                }
            }
        }
    }
    for (key, held) in open.iter().enumerate() {
        if let (Some(held), Ok(key)) = (held, u8::try_from(key)) {
            close(&mut notes, key, *held, length);
        }
    }
    notes.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.key.cmp(&b.key)));
    notes
}

/// `clip.record`: records into an empty slot of an armed track from the next launch boundary.
pub(crate) fn record_clip(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.player_mut()?;
    let p = session.project();
    let track = track_id(p, params)?;
    let column = column_index(p, params)?;
    let scene = scene_index(p, params)?;
    let slot = p.launcher.columns.get(column).and_then(|c| c.slots.get(scene)).ok_or("the slot is missing")?;
    if slot.clip.is_some() {
        return Err("that slot has a clip; recording needs an empty slot".into());
    }
    if !session.is_armed(track) {
        return Err(format!("arm track {:?} first (track.setArm)", track_name(p, track)).into());
    }
    if session.live.recording.take_on(track).is_some() {
        return Err(format!("track {:?} is recording already", track_name(p, track)).into());
    }
    let clock = session.clock().ok_or("no audio engine is attached; open the project in the app or with --audio")?;
    let start = if clock.running { clock.launch_beat } else { clock.start_marker };
    session.begin_takes(&[track], Target::Slot { scene }, start, clock.running)?;
    Ok(json!({
        "track": track.0,
        "scene": scene,
        "scene_id": scene_id(session.project(), scene),
        "start_beat": start,
        "count_in_bars": if clock.running { 0 } else { session.live.recording.count_in_bars },
    }))
}

/// Record the track's selected audio input directly into its sampler source.
pub(crate) fn record_sample(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.player_mut()?;
    let track = track_id(session.project(), params)?;
    let (stored, mapped) = {
        let channel = crate::commands::device_channel_read(session, params)?;
        let path = crate::device_groups::device_path(&channel.devices, params, "device")?;
        let stored = suhina_model::device_at(&channel.devices, &path).ok_or("device is missing")?;
        // The take ends in `device.loadSample`, which refuses to overwrite a parameter a macro
        // maps: such a recording is refused before it starts, not after it is taken.
        (stored, crate::devices::refuse_mapped_sample_load(&channel.devices, &path, stored))
    };
    let device = stored.id;
    let on = Args::new(params).value("on").and_then(Value::as_bool).ok_or("on must be a boolean")?;
    let clock = session.clock().ok_or("open an audio output before recording a sample")?;
    if !on {
        let take = session
            .live
            .recording
            .takes
            .iter_mut()
            .find(|t| t.track == track && t.target == Target::Sampler { device } && t.end.is_none())
            .ok_or("this sampler is not recording")?;
        take.end = Some(clock.arrangement_beat.max(take.start));
        take.asked = Some(Instant::now());
        session.send_ends();
        return Ok(json!({"recording": false}));
    }
    if !matches!(&stored.kind, suhina_model::DeviceKind::Builtin(id) if id == "sampler") {
        return Err("recordSample needs a Sampler instrument".into());
    }
    if kind_of(&session.project, track) != Some(true) {
        return Err("select an audio input on this track before recording a sample".into());
    }
    if !session.is_armed(track) {
        return Err("arm this track before recording a sample".into());
    }
    if session.live.recording.take_on(track).is_some() {
        return Err("this track already has a recording in progress".into());
    }
    mapped.map_err(|e| format!("recording a sample: {}", e.message))?;
    let start = if clock.running { clock.arrangement_beat } else { clock.start_marker };
    session.begin_takes(&[track], Target::Sampler { device }, start, clock.running)?;
    Ok(json!({"recording": true}))
}

/// `transport.record`: records every armed track into the arrangement, or ends every take.
pub(crate) fn record_arrangement(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.player_mut()?;
    let on = Args::new(params).bool("on")?;
    let clock = session.clock().ok_or("no audio engine is attached; open the project in the app or with --audio")?;
    if !on {
        let mut ended = 0;
        for take in session.live.recording.takes.iter_mut().filter(|t| t.end.is_none()) {
            take.end = Some(match take.target {
                Target::Arrangement => clock.arrangement_beat,
                Target::Sampler { .. } => clock.arrangement_beat.max(take.start),
                Target::Slot { .. } if clock.running => clock.launch_beat.max(take.start),
                Target::Slot { .. } => take.start,
            });
            take.asked = Some(Instant::now());
            take.play = matches!(take.target, Target::Slot { .. }) && clock.running;
            ended += 1;
        }
        session.live.recording.arrangement = false;
        session.send_ends();
        // The tracks that recorded into the arrangement play it again.
        let tracks: Vec<TrackId> = session
            .live
            .recording
            .takes
            .iter()
            .filter(|t| matches!(t.target, Target::Arrangement))
            .map(|t| t.track)
            .collect();
        if let Some(player) = session.sync.player.as_mut() {
            for track in tracks {
                let _ = player.send(LaunchCommand::RecordArrangementOnTrack { track, on: false });
            }
        }
        return Ok(json!({ "recording": false, "ended": ended }));
    }
    if session.live.recording.arrangement {
        return Ok(json!({ "recording": true }));
    }
    let armed = session.armed();
    let tracks: Vec<TrackId> = armed.iter().copied().filter(|t| kind_of(session.project(), *t).is_some()).collect();
    if tracks.is_empty() {
        // Armed, but hearing no input: say which, so the input can be chosen (#682).
        if let Some(track) = armed.first() {
            return Err(format!(
                "track {:?} hears no audio input: choose one for it (track.setAudioInput), then record",
                track_name(session.project(), *track)
            )
            .into());
        }
        return Err("arm a track that has an audio input or plays notes first (track.setArm)".into());
    }
    if let Some(busy) = tracks.iter().find(|t| session.live.recording.take_on(**t).is_some()) {
        return Err(format!("track {:?} is recording into a slot already", track_name(session.project(), *busy)).into());
    }
    let start = if clock.running { clock.arrangement_beat } else { clock.start_marker };
    session.begin_takes(&tracks, Target::Arrangement, start, clock.running)?;
    session.live.recording.arrangement = true;
    Ok(json!({
        "recording": true,
        "start_beat": start,
        "tracks": tracks.iter().map(|t| t.0).collect::<Vec<_>>(),
        "count_in_bars": if clock.running { 0 } else { session.live.recording.count_in_bars },
    }))
}

/// `transport.setCountIn`.
pub(crate) fn set_count_in(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let bars = params
        .get("bars")
        .and_then(Value::as_u64)
        .and_then(|b| u8::try_from(b).ok())
        .filter(|b| COUNT_IN_BARS.contains(b))
        .ok_or("bars must be 0, 1, 2 or 4")?;
    session.live.recording.count_in_bars = bars;
    Ok(json!({ "count_in_bars": bars }))
}

/// `record.state`.
pub(crate) fn record_state(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    // A reading changes nothing: the frame's poll finishes takes and leaves its notices for
    // both this reading and the window, rather than a subscription taking them first. The
    // surface copy survives every reading in a frame and is cleared after the program poll.
    let notices = session.live.recording.surface_notices.clone();
    let count_in = session.player().map_or(0.0, |p| p.monitor().count_in_beats());
    let p = session.project();
    let takes: Vec<Value> = session
        .live.recording
        .takes
        .iter()
        .map(|t| {
            json!({
                "track": t.track.0,
                "track_name": track_name(p, t.track),
                "into": match t.target { Target::Slot { scene } => json!({ "scene": scene, "scene_id": scene_id(p, scene) }), Target::Arrangement => json!("arrangement"), Target::Sampler { device } => json!({"device": device.0}) },
                "kind": if t.file.is_some() { "audio" } else { "midi" },
                "start_beat": t.start,
                "end_beat": t.end,
                "notes": t.notes.iter().filter(|n| n.velocity.is_some()).count(),
                "frames": t.written,
                "file": t.file.as_ref().map(|f| f.display().to_string()),
            })
        })
        .collect();
    Ok(json!({
        "arrangement": session.live.recording.arrangement,
        "takes": takes,
        "count_in_bars": session.live.recording.count_in_bars,
        "count_in_left": (count_in * 1000.0).round() / 1000.0,
        "notices": notices,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reading reports the pending notices until the frame has offered them to every
    /// program, while the window's own poll still hears them.
    #[test]
    fn record_state_reports_notices_without_taking_them() {
        let mut session = Session::new(Project::default());
        session.live.recording.note("the disk is full".into());
        let read = record_state(&mut session, &json!({})).unwrap();
        assert_eq!(read["notices"], json!(["the disk is full"]));
        assert_eq!(record_state(&mut session, &json!({})).unwrap()["notices"], json!(["the disk is full"]));
        assert_eq!(session.poll_recording(), ["the disk is full"], "the window still hears it");
        session.clear_surface_recording_notices();
        assert_eq!(record_state(&mut session, &json!({})).unwrap()["notices"], json!([]));
    }

    /// A notice a take makes after the frame's program poll waits for the next reading: the
    /// clear after that poll cannot take it before any subscription sees it.
    #[test]
    fn a_notice_after_the_program_poll_stays_for_the_next_reading() {
        let mut session = Session::new(Project::default());
        session.clear_surface_recording_notices();
        session.live.recording.note("the writer failed".into());
        let read = record_state(&mut session, &json!({})).unwrap();
        assert_eq!(read["notices"], json!(["the writer failed"]));
    }
}
