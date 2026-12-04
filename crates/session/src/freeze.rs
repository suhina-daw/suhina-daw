// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The frozen tracks' renders (`docs/spec/track-freeze.md` › The render): [`Session::sync_freezes`]
//! compares the tracks the project says are frozen with the files in the cache and renders what is
//! missing, one track at a time on a thread of its own. Freezing a track, undoing an unfreeze,
//! opening a project and an edit that changes what a frozen track holds all come to the same: a
//! frozen track whose key has no file.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Weak};

use suhina_engine::{AudioData, AudioPool, DeviceAssets, FreezeRender, RenderInputs};
use suhina_model::{Project, TrackId};

use crate::freeze_cache::{self, Source, Stamp};
use crate::{PluginEnv, Session};

/// Frames rendered between two looks at whether the freeze was cancelled.
const BLOCK_FRAMES: usize = 512;

/// How far a frozen track's render is ([`Session::freeze_state`]).
#[derive(Debug, Clone, PartialEq)]
pub enum FreezeState {
    /// Its file is not there and another track's render, or the next look, comes first.
    Waiting,
    /// Its file is being rendered: how far, from 0 to 1.
    Rendering(f32),
    /// Its file is in the cache.
    Ready,
    /// Its render failed, and why; tried again once what it renders changes.
    Failed(String),
}

/// What the keys were taken from: while it stays the same, so do they.
#[derive(Debug, Clone, PartialEq)]
struct Taken {
    settings: PathBuf,
    changes: u64,
    sample_rate: u32,
    tones: bool,
    /// Decoded files: audio that arrives after the project opened is no edit.
    files: usize,
}

/// A frozen track's file in the cache.
#[derive(Debug, Clone, PartialEq)]
enum File {
    Missing,
    There,
    Failed(String),
}

struct Frozen {
    track: TrackId,
    key: String,
    file: File,
}

/// The session's frozen tracks, their keys and the render that runs.
#[derive(Default)]
pub(crate) struct Freezes {
    /// What the last look saw; the keys are taken once two looks in a row see the same, so a drag
    /// takes none while it moves.
    seen: Option<Taken>,
    /// What `tracks` was taken from.
    taken: Option<Taken>,
    /// The frozen tracks, in track order.
    tracks: Vec<Frozen>,
    job: Option<Job>,
    /// Each decoded file's stamp, taken when it was first asked for, with the audio it is of: a
    /// file changed on disk afterwards is not what is rendered.
    stamps: HashMap<String, (Weak<AudioData>, Stamp)>,
}

/// A render on its thread. Dropped, it is cancelled and leaves no file.
struct Job {
    track: TrackId,
    key: String,
    shared: Arc<Shared>,
    done: Receiver<Result<(), String>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.shared.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Shared {
    cancelled: AtomicBool,
    /// An `f32`'s bits, from 0 to 1.
    progress: AtomicU32,
}

/// Everything a render needs, off the session.
struct Work {
    /// The freeze project: only the track's own plug-ins, and its keys' sources', are started.
    project: Project,
    track: TrackId,
    audio: AudioPool,
    assets: DeviceAssets,
    plugins: Option<Arc<PluginEnv>>,
    tones: bool,
    sample_rate: u32,
    settings: PathBuf,
    key: String,
}

impl Work {
    /// Renders the track into its file of the cache. `Ok` without a file when it was cancelled.
    /// A chain whose plug-ins do not all run as saved is refused, since its file would go on
    /// playing without them once they do.
    fn run(&self, shared: &Shared) -> Result<(), String> {
        let started = match &self.plugins {
            Some(env) => crate::start_offline(&self.project, &self.audio, env, self.sample_rate),
            None if suhina_engine::plugin_devices(&self.project).is_empty() => crate::OfflinePlugins::none(),
            None => return Err("its plug-ins cannot run here".into()),
        };
        // `started` stays until the render is done: its controls end the host processes.
        if !started.notices.is_empty() {
            return Err(started.notices.join("; "));
        }
        let inputs = RenderInputs::from_audio(&self.audio, crate::devices())
            .with_assets(&self.assets)
            .with_plugins(started.plugins);
        let mut render =
            FreezeRender::new(&self.project, inputs, self.sample_rate, self.track).map_err(|e| e.to_string())?;
        render.set_implicit_tones(self.tones);
        let mut file = freeze_cache::create(&self.settings, &self.key, self.sample_rate)?;
        loop {
            if shared.cancelled.load(Ordering::Relaxed) {
                return Ok(());
            }
            let Some(samples) = render.step(BLOCK_FRAMES) else { break };
            file.write(samples).map_err(|e| e.to_string())?;
            if render.plugin_misses() > 0 {
                return Err("a plug-in did not answer while it rendered".into());
            }
            shared.progress.store(render.progress().to_bits(), Ordering::Relaxed);
        }
        file.finish().map_err(|e| e.to_string())
    }
}

impl Session {
    /// Brings the cache in line with the frozen tracks: takes in a finished render, cancels one
    /// that is no longer wanted and starts the next. `settings` is the settings folder and
    /// `sample_rate` the engine's. Never waits for a render; call it often, as the window does
    /// every frame. Returns what the user should hear about.
    pub fn sync_freezes(&mut self, settings: &Path, sample_rate: u32) -> Vec<String> {
        let mut notices = Vec::new();
        if let Some(job) = &self.freezes.job {
            match job.done.try_recv() {
                Ok(result) => notices.extend(self.take_freeze(result)),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    notices.extend(self.take_freeze(Err("its render stopped".into())));
                }
            }
        }
        if !self.project.tracks.iter().any(|t| t.frozen) {
            self.freezes = Freezes::default();
            return notices;
        }
        let now = Taken {
            settings: settings.to_path_buf(),
            changes: self.history.changes,
            sample_rate,
            tones: self.live.implicit_tones,
            files: self.audio.pool.files.len(),
        };
        if self.freezes.seen.as_ref() != Some(&now) {
            self.freezes.seen = Some(now);
            return notices;
        }
        if self.freezes.taken.as_ref() != Some(&now) {
            self.take_freeze_keys(&now);
            self.freezes.taken = Some(now);
        }
        if self.freezes.job.is_none()
            && let Some(next) = self.freezes.tracks.iter().find(|t| t.file == File::Missing)
        {
            let (track, key) = (next.track, next.key.clone());
            match self.start_freeze(settings, sample_rate, track, &key) {
                Ok(job) => self.freezes.job = Some(job),
                Err(why) => notices.extend(self.fail_freeze(track, &key, why)),
            }
        }
        notices
    }

    /// How far `track`'s render is; `None` when it is not frozen.
    pub fn freeze_state(&self, track: TrackId) -> Option<FreezeState> {
        if !self.project.track(track)?.frozen {
            return None;
        }
        if let Some(job) = self.freezes.job.as_ref().filter(|job| job.track == track) {
            return Some(FreezeState::Rendering(f32::from_bits(job.shared.progress.load(Ordering::Relaxed))));
        }
        Some(match self.freezes.tracks.iter().find(|t| t.track == track).map(|t| &t.file) {
            None | Some(File::Missing) => FreezeState::Waiting,
            Some(File::There) => FreezeState::Ready,
            Some(File::Failed(why)) => FreezeState::Failed(why.clone()),
        })
    }

    /// Takes the frozen tracks' keys and looks for their files. A render that failed stays failed
    /// for the same key; one that runs for a key no track has now is cancelled.
    fn take_freeze_keys(&mut self, now: &Taken) {
        // The devices' files as they are on disk now, as their stamps are.
        self.sync_device_files();
        let stamps = RefCell::new(std::mem::take(&mut self.freezes.stamps));
        let stamp = |source: Source<'_>| self.freeze_stamp(source, &mut stamps.borrow_mut());
        let tracks: Vec<Frozen> = self
            .project
            .tracks
            .iter()
            .filter(|t| t.frozen)
            .map(|t| {
                let key = freeze_cache::key(&self.project, t.id, now.sample_rate, now.tones, &stamp);
                let failed = self.freezes.tracks.iter().find(|f| f.key == key && matches!(f.file, File::Failed(_)));
                let file = if freeze_cache::path(&now.settings, &key).is_file() {
                    File::There
                } else {
                    failed.map_or(File::Missing, |f| f.file.clone())
                };
                Frozen { track: t.id, key, file }
            })
            .collect();
        self.freezes.stamps = stamps.into_inner();
        if self.freezes.job.as_ref().is_some_and(|job| !tracks.iter().any(|t| t.key == job.key)) {
            self.freezes.job = None;
        }
        self.freezes.tracks = tracks;
    }

    /// The stamp of the file `source` is played from.
    fn freeze_stamp(&self, source: Source<'_>, stamps: &mut HashMap<String, (Weak<AudioData>, Stamp)>) -> Stamp {
        let (file, absolute) = match source {
            Source::Device(path) => return freeze_cache::stamp_of(&self.resolve_device_file(path)?),
            Source::Audio { file, absolute } => (file, absolute),
        };
        let files = &self.audio.pool.files;
        let data = files.get(file).or_else(|| files.get(&suhina_model::stream_key(file, 0)))?;
        if let Some((of, stamp)) = stamps.get(file)
            && std::ptr::eq(of.as_ptr(), Arc::as_ptr(data))
        {
            return *stamp;
        }
        let stamp = self.loaded_path(file, absolute).and_then(|path| freeze_cache::stamp_of(&path));
        stamps.insert(file.to_string(), (Arc::downgrade(data), stamp));
        stamp
    }

    fn start_freeze(&self, settings: &Path, sample_rate: u32, track: TrackId, key: &str) -> Result<Job, String> {
        let work = Work {
            project: suhina_engine::freeze_project(&self.project, track),
            track,
            audio: self.audio.pool.clone(),
            assets: self.device_assets().clone(),
            plugins: self.plugins.env_handle(),
            tones: self.live.implicit_tones,
            sample_rate,
            settings: settings.to_path_buf(),
            key: key.to_string(),
        };
        let shared = Arc::new(Shared::default());
        let (sender, done) = channel();
        let of_thread = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("suhina-freeze".into())
            .spawn(move || {
                // Nobody listens any more when it was cancelled.
                let _ = sender.send(work.run(&of_thread));
            })
            .map_err(|e| e.to_string())?;
        Ok(Job { track, key: key.to_string(), shared, done })
    }

    /// Takes in the result of the render that ran.
    fn take_freeze(&mut self, result: Result<(), String>) -> Option<String> {
        let job = self.freezes.job.take()?;
        match result {
            Ok(()) => {
                self.freezes.tracks.iter_mut().filter(|t| t.key == job.key).for_each(|t| t.file = File::There);
                None
            }
            Err(why) => self.fail_freeze(job.track, &job.key, why),
        }
    }

    fn fail_freeze(&mut self, track: TrackId, key: &str, why: String) -> Option<String> {
        let frozen = self.freezes.tracks.iter_mut().find(|t| t.key == key)?;
        frozen.file = File::Failed(why.clone());
        Some(format!("{} could not be frozen and plays live: {why}", self.project.shown_track_name(track)))
    }
}

#[cfg(test)]
#[path = "freeze_tests.rs"]
mod tests;
