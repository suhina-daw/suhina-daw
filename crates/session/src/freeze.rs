// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The frozen tracks' renders (`docs/spec/track-freeze.md` › The render): [`Session::sync_freezes`]
//! compares the tracks the project says are frozen with the files in the cache and renders what is
//! missing, one track at a time on a thread of its own. Freezing a track, undoing an unfreeze,
//! opening a project and an edit that changes what a frozen track holds all come to the same: a
//! frozen track whose key has no file. Once it is there, its sound is in memory and the playing
//! engine plays it instead of the track's clips and devices (› The player).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Weak};

use suhina_engine::{AudioData, AudioPool, DeviceAssets, FreezeRender, FrozenAudio, FrozenTracks, RenderInputs};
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
    /// Its file is there and plays in place of its clips and devices.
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
#[derive(Debug, Clone)]
enum File {
    /// Not in memory: to be read from the cache when it was there (`cached`), or rendered.
    Missing {
        cached: bool,
    },
    Loaded(Arc<FrozenAudio>),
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
    /// The sounds the graphs are built with: those of `tracks` the project still renders to.
    playing: FrozenTracks,
    /// The player does not have `playing` yet.
    unsent: bool,
    /// The tracks whose clips and devices the player's graph leaves out, their plug-ins resting.
    replaced: Vec<TrackId>,
    /// Each decoded file's stamp, taken when it was first asked for, with the audio it is of: a
    /// file changed on disk afterwards is not what is rendered.
    stamps: Stamps,
    /// The settings folder the cache is in.
    pub(crate) folder: Option<PathBuf>,
    /// A file was written since [`Session::take_freeze_written`].
    written: bool,
}

/// Each decoded file's stamp ([`Freezes::stamps`]).
pub(crate) type Stamps = HashMap<String, (Weak<AudioData>, Stamp)>;

impl Freezes {
    /// The sounds the player's graphs are built with.
    pub(crate) fn playing(&self) -> &FrozenTracks {
        &self.playing
    }

    /// Takes the stamps out, for [`Session::freeze_stamp`]; [`Freezes::put_stamps`] puts them back.
    pub(crate) fn take_stamps(&mut self) -> Stamps {
        std::mem::take(&mut self.stamps)
    }

    pub(crate) fn put_stamps(&mut self, stamps: Stamps) {
        self.stamps = stamps;
    }

    /// A new player has none of the sounds.
    pub(crate) fn resend(&mut self) {
        self.unsent = !self.playing.is_empty();
    }

    /// Whether the player has yet to get the sounds.
    pub(crate) fn changed(&self) -> bool {
        self.unsent
    }

    /// The sounds, when the player does not have them yet.
    pub(crate) fn take_unsent(&mut self) -> Option<FrozenTracks> {
        std::mem::take(&mut self.unsent).then(|| self.playing.clone())
    }
}

/// What a job on its thread came to: the sound, and whether it was rendered rather than read from
/// the cache; `None` when it was cancelled.
type Made = Option<(FrozenAudio, bool)>;

/// A render on its thread. Dropped, it is cancelled and leaves no file.
struct Job {
    track: TrackId,
    key: String,
    shared: Arc<Shared>,
    done: Receiver<Result<Made, String>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.shared.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Shared {
    cancelled: AtomicBool,
    /// There was no file to read: it renders.
    rendering: AtomicBool,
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
    /// The track's sound: from its file of the cache, or rendered into it when there is none that
    /// can be read. A chain whose plug-ins do not all run as saved is refused, since its file would go on
    /// playing without them once they do.
    fn run(&self, shared: &Shared) -> Result<Made, String> {
        let cancelled = || shared.cancelled.load(Ordering::Relaxed);
        if freeze_cache::path(&self.settings, &self.key).is_file()
            && let Ok(audio) = freeze_cache::load(&self.settings, &self.key, self.sample_rate, &cancelled)
        {
            return Ok(audio.map(|audio| (audio, false)));
        }
        shared.rendering.store(true, Ordering::Relaxed);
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
        let mut audio = FrozenAudio::new(self.sample_rate);
        loop {
            if cancelled() {
                return Ok(None);
            }
            let Some(samples) = render.step(BLOCK_FRAMES) else { break };
            file.write(samples).map_err(|e| e.to_string())?;
            audio.push(samples);
            if render.plugin_misses() > 0 {
                return Err("a plug-in did not answer while it rendered".into());
            }
            shared.progress.store(render.progress().to_bits(), Ordering::Relaxed);
        }
        file.finish().map_err(|e| e.to_string())?;
        Ok(Some((audio, true)))
    }
}

impl Session {
    /// Brings the cache in line with the frozen tracks: takes in a finished render, cancels one
    /// that is no longer wanted and starts the next. `settings` is the settings folder and
    /// `sample_rate` the engine's. The playing engine gets each sound once it is there. Never waits
    /// for a render; call it often, as the window does every frame. Returns what the user should
    /// hear about.
    pub fn sync_freezes(&mut self, settings: &Path, sample_rate: u32) -> Vec<String> {
        self.set_freeze_folder(settings);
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
            // The sounds of tracks whose plug-ins still load play on; the others went with the edit.
            let Freezes { playing, unsent, replaced, folder, written, .. } = std::mem::take(&mut self.freezes);
            self.freezes = Freezes { playing, unsent, replaced, folder, written, ..Freezes::default() };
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
        self.play_freezes();
        if self.freezes.job.is_none()
            && let Some(next) = self.freezes.tracks.iter().find(|t| matches!(t.file, File::Missing { .. }))
        {
            let (track, key) = (next.track, next.key.clone());
            match self.start_freeze(settings, sample_rate, track, &key) {
                Ok(job) => self.freezes.job = Some(job),
                Err(why) => notices.extend(self.fail_freeze(track, &key, why)),
            }
        }
        notices
    }

    /// Whether a file was written into the cache since this was last asked.
    pub(crate) fn take_freeze_written(&mut self) -> bool {
        std::mem::take(&mut self.freezes.written)
    }

    /// The keys of the files this project's frozen tracks play; `None` while one is not known,
    /// as before its first look.
    pub(crate) fn freeze_keys(&self) -> Option<Vec<String>> {
        let key = |track| self.freezes.tracks.iter().find(|f| f.track == track).map(|f| f.key.clone());
        self.project.tracks.iter().filter(|t| t.frozen).map(|t| key(t.id)).collect()
    }

    /// Whether some frozen track has yet to be rendered.
    pub fn freezing(&self) -> bool {
        let waits = |t: &suhina_model::Track| {
            matches!(self.freeze_state(t.id), Some(FreezeState::Waiting | FreezeState::Rendering(_)))
        };
        self.project.tracks.iter().any(waits)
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
            None | Some(File::Missing { .. }) => FreezeState::Waiting,
            // Until the next look, an edited track plays live.
            Some(File::Loaded(_)) if self.freezes.playing.get(track).is_none() => FreezeState::Waiting,
            Some(File::Loaded(_)) => FreezeState::Ready,
            Some(File::Failed(why)) => FreezeState::Failed(why.clone()),
        })
    }

    /// Stops playing the sounds the project no longer renders to: from the next graph on their
    /// tracks play live. Returns whether there were any.
    pub(crate) fn drop_stale_freezes(&mut self) -> bool {
        let Self { freezes, project, .. } = self;
        let mut changed = false;
        // An unfrozen track's file plays on until its plug-ins, which rest, run again.
        for track in freezes.playing.tracks().collect::<Vec<_>>() {
            let frozen = project.track(track).is_none_or(|t| t.frozen);
            let has_plugins = || suhina_engine::plugin_devices(project).iter().any(|d| d.track == Some(track));
            let lingers = !frozen && freezes.replaced.contains(&track) && has_plugins();
            changed |= freezes.playing.set_lingering(track, lingers);
        }
        changed |= freezes.playing.drop_stale(project);
        freezes.unsent |= changed;
        changed
    }

    /// Takes in which tracks a graph built now plays from their files.
    pub(crate) fn follow_freezes(&mut self) {
        let Freezes { playing, replaced, taken, .. } = &mut self.freezes;
        let rate = self.sync.player.as_ref().map(crate::Player::sample_rate).or(taken.as_ref().map(|t| t.sample_rate));
        *replaced = rate.map_or_else(Vec::new, |rate| playing.replaced(&self.project, rate));
        // The ones that linger have had their plug-ins stopped; what starts now is to stay.
        let resting: Vec<TrackId> = replaced.iter().copied().filter(|t| !playing.lingers(*t)).collect();
        if !resting.is_empty() {
            self.plugins.leave(&self.project, &resting);
        }
    }

    /// Tells the rack whose plug-ins rest: the tracks that play from their files, but for the ones
    /// that were unfrozen. The plug-ins of a frozen track whose file may be about to play (it is in
    /// the cache, or that is not known yet) are not started, so opening a project does not load
    /// them in vain.
    pub(crate) fn rest_frozen_plugins(&mut self) {
        let freezes = &self.freezes;
        let resting = freezes.replaced.iter().copied().filter(|t| !freezes.playing.lingers(*t)).collect();
        let rendering = |track| {
            freezes.job.as_ref().is_some_and(|job| job.track == track && job.shared.rendering.load(Ordering::Relaxed))
        };
        let known = freezes.taken.as_ref().is_some_and(|taken| taken.changes == self.history.changes);
        let waits = |track: TrackId| match freezes.tracks.iter().find(|t| t.track == track).map(|t| &t.file) {
            _ if freezes.seen.is_none() => false,
            _ if !known => true,
            Some(File::Missing { cached }) => *cached && !rendering(track),
            // Its signal before its devices is listened to: it plays live ([`FrozenTracks`]).
            Some(File::Loaded(_) | File::Failed(_)) => false,
            None => true,
        };
        let waiting = self.project.tracks.iter().filter(|t| t.frozen && waits(t.id)).map(|t| t.id).collect();
        self.plugins.rest(resting, waiting);
        // Also the ones that still run while the file renders are not to be touched.
        let frozen: Vec<TrackId> = self.project.tracks.iter().filter(|t| t.frozen).map(|t| t.id).collect();
        if !frozen.is_empty() {
            self.plugins.close_editors(&self.project, &frozen);
        }
    }

    /// Has the unfrozen tracks whose plug-ins run again play them instead of their files. Returns
    /// what the user should hear about.
    pub(crate) fn end_lingering_freezes(&mut self) -> Option<String> {
        let playing = &self.freezes.playing;
        let ready: Vec<TrackId> =
            playing.tracks().filter(|t| playing.lingers(*t) && !self.plugins.starting(&self.project, *t)).collect();
        if ready.is_empty() {
            return None;
        }
        for track in ready {
            self.freezes.unsent |= self.freezes.playing.remove(track);
        }
        let sent = self.follow_player(None);
        self.sync.behind = sent.as_ref().is_err_and(|lag| lag.transient);
        sent.err().filter(|lag| !lag.transient).map(|lag| lag.error.message)
    }

    /// Has the playing engine play the sounds that are there and not playing yet, and no more the
    /// ones whose key changed without an edit (a file on disk, the tones).
    fn play_freezes(&mut self) {
        let Freezes { tracks, playing, unsent, .. } = &mut self.freezes;
        let mut changed = false;
        for frozen in tracks {
            let File::Loaded(audio) = &frozen.file else {
                changed |= playing.remove(frozen.track);
                continue;
            };
            // One that is kept is current: an edit drops it at once ([`Session::drop_stale_freezes`]).
            if !playing.get(frozen.track).is_some_and(|now| Arc::ptr_eq(now, audio)) {
                playing.insert(&self.project, frozen.track, Arc::clone(audio));
                changed = true;
            }
        }
        *unsent |= changed;
        if changed {
            let sent = self.follow_player(None);
            self.sync.behind = sent.is_err_and(|lag| lag.transient);
        }
    }

    /// Takes the frozen tracks' keys, and the sounds that are still theirs. A render that failed stays failed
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
                let before = self.freezes.tracks.iter().find(|f| f.key == key);
                let file = before.map_or_else(
                    || File::Missing { cached: freeze_cache::path(&now.settings, &key).is_file() },
                    |f| f.file.clone(),
                );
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
    pub(crate) fn freeze_stamp(&self, source: Source<'_>, stamps: &mut Stamps) -> Stamp {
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
    fn take_freeze(&mut self, result: Result<Made, String>) -> Option<String> {
        let job = self.freezes.job.take()?;
        match result {
            Ok(made) => {
                if let Some((audio, rendered)) = made {
                    self.freezes.written |= rendered;
                    let audio = Arc::new(audio);
                    let same = self.freezes.tracks.iter_mut().filter(|t| t.key == job.key);
                    same.for_each(|t| t.file = File::Loaded(Arc::clone(&audio)));
                }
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
