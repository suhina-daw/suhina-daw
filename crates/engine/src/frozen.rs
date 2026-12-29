// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The player of a frozen track (`docs/spec/track-freeze.md` › The player): the track's output
//! before its fader read from memory at the play position, in place of its clips and devices. It
//! sits where the chain's devices would run, so everything after them (the fader and its lanes,
//! the sends, the compensation delay, a key that listens to the track) is the same code as for a
//! live chain.
//!
//! A file is only played while the project renders to it: [`FrozenTracks`] keeps what each was
//! rendered from and every new graph compares it with the project it is built from, so an edit
//! that changes the track plays it live from that graph on, whoever made the edit.

use std::collections::HashMap;
use std::sync::Arc;

use suhina_model::{Project, TapPoint, TrackId};

use crate::plugin::Delay;

/// Frames kept together: a part that is silent throughout takes no memory.
const PART_FRAMES: usize = 4096;
/// How long the sound that a stop, a jump or a loop's wrap cuts off goes on, fading out.
const FADE_SECONDS: f64 = 0.005;

/// A frozen track's sound, interleaved stereo from the project's first frame, decoded in memory.
/// Its silent stretches take none. Filled off the audio thread with [`FrozenAudio::push`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrozenAudio {
    sample_rate: u32,
    /// The whole parts, `PART_FRAMES` each; `None` is silence.
    parts: Vec<Option<Box<[f32]>>>,
    /// The samples after them, fewer than a part.
    rest: Vec<f32>,
}

impl FrozenAudio {
    /// No sound yet, at `sample_rate`.
    pub fn new(sample_rate: u32) -> Self {
        Self { sample_rate, ..Self::default() }
    }

    /// Adds interleaved stereo `samples`. One that is not a finite number (a damaged file) is
    /// taken as silence.
    pub fn push(&mut self, samples: &[f32]) {
        let mut samples = samples;
        while !samples.is_empty() {
            let (now, after) = samples.split_at(samples.len().min(PART_FRAMES * 2 - self.rest.len()));
            self.rest.extend(now.iter().map(|s| if s.is_finite() { *s } else { 0.0 }));
            samples = after;
            if self.rest.len() >= PART_FRAMES * 2 {
                let part = std::mem::take(&mut self.rest);
                self.parts.push(part.iter().any(|s| *s != 0.0).then(|| part.into_boxed_slice()));
            }
        }
    }

    /// The sample rate it was rendered at.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// The bytes its samples take in memory.
    pub fn bytes(&self) -> usize {
        let parts: usize = self.parts.iter().flatten().map(|p| p.len()).sum();
        (parts + self.rest.len()) * size_of::<f32>()
    }

    /// The frame at `at`, silent past the end. Never allocates.
    fn frame(&self, at: u64) -> [f32; 2] {
        let Ok(at) = usize::try_from(at) else { return [0.0; 2] };
        let (part, frame) = (at / PART_FRAMES, at % PART_FRAMES);
        let samples = match self.parts.get(part) {
            Some(Some(samples)) => samples,
            None if part == self.parts.len() => self.rest.as_slice(),
            _ => return [0.0; 2],
        };
        samples.as_chunks::<2>().0.get(frame).copied().unwrap_or_default()
    }
}

/// A frozen track's sound and the project it was rendered from ([`crate::freeze_project`]).
#[derive(Debug, Clone)]
struct FrozenTrack {
    rendered: Arc<Project>,
    audio: Arc<FrozenAudio>,
    /// It plays though the track is no longer frozen ([`FrozenTracks::set_lingering`]).
    lingers: bool,
}

/// The sounds a graph may play in place of frozen tracks' clips and devices. Cheap to clone.
#[derive(Debug, Clone, Default)]
pub struct FrozenTracks {
    tracks: HashMap<TrackId, FrozenTrack>,
}

impl FrozenTracks {
    /// Plays `audio` for `track` in every graph of a project in which the track is frozen and
    /// renders as it does in `project`.
    pub fn insert(&mut self, project: &Project, track: TrackId, audio: Arc<FrozenAudio>) {
        let rendered = Arc::new(crate::freeze_project(project, track));
        self.tracks.insert(track, FrozenTrack { rendered, audio, lingers: false });
    }

    /// Takes `track`'s sound out; whether it had one.
    pub fn remove(&mut self, track: TrackId) -> bool {
        self.tracks.remove(&track).is_some()
    }

    /// The sound kept for `track`, whatever the project is now.
    pub fn get(&self, track: TrackId) -> Option<&Arc<FrozenAudio>> {
        self.tracks.get(&track).map(|t| &t.audio)
    }

    /// Keeps `track`'s sound playing after the track is unfrozen, for as long as its plug-ins take
    /// to load (`docs/spec/track-freeze.md` › Unfreezing), or no longer. Returns whether that
    /// changed anything.
    pub fn set_lingering(&mut self, track: TrackId, on: bool) -> bool {
        self.tracks.get_mut(&track).is_some_and(|t| std::mem::replace(&mut t.lingers, on) != on)
    }

    /// Whether `track`'s sound plays on after the track was unfrozen.
    pub fn lingers(&self, track: TrackId) -> bool {
        self.tracks.get(&track).is_some_and(|t| t.lingers)
    }

    /// The tracks that have a sound, in no order.
    pub fn tracks(&self) -> impl Iterator<Item = TrackId> {
        self.tracks.keys().copied()
    }

    /// The tracks whose clips and devices a graph of `project` at `sample_rate` leaves out, in no
    /// order.
    pub fn replaced(&self, project: &Project, sample_rate: u32) -> Vec<TrackId> {
        self.playing(project, sample_rate).into_keys().collect()
    }

    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// The sound `track` plays, when it is frozen in `project` (or lingers) and still renders to
    /// it.
    pub fn current(&self, project: &Project, track: TrackId) -> Option<&Arc<FrozenAudio>> {
        let frozen = self.tracks.get(&track)?;
        let is_frozen = project.track(track).is_some_and(|t| (t.frozen || frozen.lingers) && t.channel.is_some());
        (is_frozen && crate::freeze_project(project, track) == *frozen.rendered).then_some(&frozen.audio)
    }

    /// Drops the sounds `project` no longer renders to; whether there were any.
    pub fn drop_stale(&mut self, project: &Project) -> bool {
        let stale: Vec<TrackId> =
            self.tracks.keys().copied().filter(|track| self.current(project, *track).is_none()).collect();
        for track in &stale {
            self.tracks.remove(track);
        }
        !stale.is_empty()
    }

    /// The tracks a graph of `project` at `sample_rate` plays from their files. One whose signal
    /// before its devices a live track's key listens to is not among them: its file does not hold
    /// that signal, so it plays live.
    pub(crate) fn playing(&self, project: &Project, sample_rate: u32) -> HashMap<TrackId, Arc<FrozenAudio>> {
        let mut playing: HashMap<TrackId, Arc<FrozenAudio>> = self
            .tracks
            .keys()
            .filter_map(|track| Some((*track, Arc::clone(self.current(project, *track)?))))
            .filter(|(_, audio)| audio.sample_rate == sample_rate)
            .collect();
        if playing.is_empty() {
            return playing;
        }
        let keys = crate::buses::key_edges(project);
        // A track that plays live can make the one it listens to play live too.
        while let Some(track) = keys
            .iter()
            .find(|(reader, _, source, tap, _)| {
                *tap == TapPoint::PreFx && playing.contains_key(source) && !playing.contains_key(reader)
            })
            .map(|(_, _, source, _, _)| *source)
        {
            playing.remove(&track);
        }
        playing
    }
}

/// What a frozen track's chain plays instead of running devices.
pub(crate) struct FrozenPlayer {
    audio: Arc<FrozenAudio>,
    /// The frame after the last one played, while it plays.
    next: Option<u64>,
    /// The sound cut off by a stop or a jump: the frame it goes on at and the frames left of its
    /// fade.
    fading: Option<(u64, u32)>,
    fade_frames: u32,
    /// The block's sound.
    block: Vec<f32>,
}

impl FrozenPlayer {
    /// Allocates.
    pub(crate) fn new(audio: Arc<FrozenAudio>) -> Self {
        let fade_frames = ((FADE_SECONDS * f64::from(audio.sample_rate)) as u32).max(1);
        Self { audio, next: None, fading: None, fade_frames, block: vec![0.0; crate::MAX_BLOCK_FRAMES * 2] }
    }

    /// Prepares a block of `frames` frames from arrangement frame `time`, `None` while the
    /// transport stands; `heard` says for a frame of the block whether the arrangement is heard on
    /// the track. Never allocates.
    pub(crate) fn play(&mut self, time: Option<u64>, frames: usize, heard: impl Fn(usize) -> bool) {
        for (frame, out) in self.block.as_chunks_mut::<2>().0.iter_mut().enumerate().take(frames) {
            let now = time.map(|t| t.saturating_add(frame as u64)).filter(|_| heard(frame));
            if self.next != now
                && let Some(from) = self.next
            {
                self.fading = Some((from, self.fade_frames));
            }
            *out = now.map_or([0.0; 2], |at| self.audio.frame(at));
            if let Some((at, left)) = self.fading {
                let gain = left as f32 / self.fade_frames as f32;
                let [l, r] = self.audio.frame(at);
                out[0] += l * gain;
                out[1] += r * gain;
                self.fading = (left > 1).then(|| (at.saturating_add(1), left - 1));
            }
            self.next = now.map(|at| at.saturating_add(1));
        }
    }

    /// An export cutoff is exact, with no fade into material beyond the selection.
    pub(crate) fn silence_from(&mut self, frame: usize) {
        if let Some(rest) = self.block.get_mut(frame.saturating_mul(2)..) {
            rest.fill(0.0);
        }
    }

    /// The prepared block in place of what is in `buffer`: what plays into the track, from its
    /// own clips or from another track, is in the file. Never allocates.
    pub(crate) fn put(&self, buffer: &mut [f32]) {
        for (to, from) in buffer.iter_mut().zip(&self.block) {
            *to = *from;
        }
    }

    /// Goes on where `old` was, so a new graph in the middle of a fade or at a jump hears no cut.
    /// Never allocates.
    pub(crate) fn adopt(&mut self, old: &Self) {
        self.next = old.next;
        self.fading = old.fading;
    }

    /// Fills a delay with the sound just before arrangement frame `time`, as it would hold it had
    /// the file played so far: a track that goes from its devices to its file while it plays then
    /// has no gap as long as its compensation delay. Never allocates.
    pub(crate) fn prime(&self, delay: &mut Delay, time: u64) {
        let length = delay.frames() as u64;
        delay.fill(|frame| {
            time.saturating_add(frame as u64).checked_sub(length).map_or([0.0; 2], |at| self.audio.frame(at))
        });
    }
}

#[cfg(test)]
#[path = "frozen_tests.rs"]
mod tests;
