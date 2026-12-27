// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Feed one editor's rendered region to the next without printing the track mix.

use crate::{CommandError, PluginEnv, ProjectId, Projects, Session};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use suhina_engine::{AudioData, AudioPool};
use suhina_model::{
    AudioRegion, Clip, ClipId, ContentId, ContentLane, DeviceId, GainPoint, LaneData, Project, TrackId, envelope_db_at,
};
use suhina_plugins::{Event, offline};

/// An ARA editor's edit as it gave it ([`Session::read_ara_editor`]): its state and its
/// parameters, read off the window thread.
pub struct AraCapture {
    pub(crate) state: suhina_plugins::SavedState,
    pub(crate) params: Vec<suhina_plugins::ParamInfo>,
}

/// A snapshot for a worker. Only the selected editor runs, before clip gain and fades.
pub struct AraRenderJob {
    project: Project,
    audio: AudioPool,
    env: Arc<PluginEnv>,
    key: u64,
    reader: Option<suhina_plugins::RenderReader>,
    volatile_component: bool,
    stamp: Option<(u64, u64, u64)>,
    hidden: Vec<(u32, u64)>,
    state: suhina_plugins::SavedState,
    settings: Vec<(u32, f64)>,
    rate: u32,
    folder: PathBuf,
    track: TrackId,
    clip: Clip,
    host: DeviceId,
    next: String,
}

/// The project, audio and plug-in revision a render was prepared from, so installation can
/// refuse a result whose timing, sources or edit changed during the worker render.
struct RenderSnapshot {
    project: Project,
    audio: AudioPool,
    key: u64,
    stamp: Option<(u64, u64, u64)>,
}

/// A finished intermediate file. Its samples can go straight into the audio pool.
pub struct AraRender {
    track: TrackId,
    clip: Clip,
    host: DeviceId,
    next: String,
    path: PathBuf,
    data: AudioData,
    snapshot: Option<RenderSnapshot>,
}

impl Session {
    /// Clip editors in signal order, with their device positions and pending refresh flags.
    pub fn ara_chain(&self, track: TrackId, id: ClipId) -> Vec<(usize, String, bool)> {
        let Some(channel) = self.project.channel_of_track(track) else { return Vec::new() };
        let Some(clip) = self.project.clip(id) else { return Vec::new() };
        let mut chain: Vec<_> = clip
            .audio
            .ara_stages
            .iter()
            .filter_map(|s| {
                let (i, d) = channel.devices.iter().enumerate().find(|(_, d)| d.clip_host && d.id == s.host)?;
                Some((i, d.name.clone(), s.stale))
            })
            .collect();
        if let Some(i) = self.project.clip_host_of(track, clip)
            && let Some(d) = channel.devices.get(i)
        {
            chain.push((i, d.name.clone(), false));
        }
        chain
    }

    /// The clip's signal path first, followed by the track's other editors.
    /// Viewing another host never changes which clips it plays.
    pub fn ara_tabs(&self, track: TrackId, id: ClipId) -> Vec<(usize, String, bool)> {
        let mut tabs = self.ara_chain(track, id);
        if let Some(channel) = self.project.channel_of_track(track) {
            for (i, device) in channel.devices.iter().enumerate() {
                if device.clip_host && !tabs.iter().any(|(at, _, _)| *at == i) {
                    tabs.push((i, device.name.clone(), false));
                }
            }
        }
        tabs
    }

    /// Keep the selected clip when possible. A host with no regions has no render target.
    pub fn ara_target(&self, track: TrackId, preferred: ClipId, device: usize) -> Option<ClipId> {
        let host = self.project.channel_of_track(track)?.devices.get(device)?.id;
        self.project
            .arrangement
            .lanes
            .iter()
            .filter(|l| l.track == Some(track))
            .flat_map(|l| &l.clips)
            .filter(|c| {
                self.project.clip_host_of(track, c) == Some(device) || c.audio.ara_stages.iter().any(|s| s.host == host)
            })
            .map(|c| c.id)
            .min_by_key(|id| *id != preferred)
    }

    /// Audition a retained editor in place of the final output, without changing its
    /// document, the saved project, undo history, or any of the later audio sources.
    pub fn ara_preview(&self) -> Option<(TrackId, ClipId, usize)> {
        self.player()?.ara_preview
    }

    pub fn listen_ara(&mut self, target: Option<(TrackId, ClipId, usize)>) -> Result<(), CommandError> {
        if self.ara_preview() == target {
            return Ok(());
        }
        let Some((track, clip, device)) = target else {
            if let Some(player) = &mut self.sync.player {
                player.update(&self.project)?;
            }
            return Ok(());
        };
        let host = self
            .project
            .channel_of_track(track)
            .and_then(|c| c.devices.get(device))
            .filter(|d| d.enabled && d.clip_host)
            .ok_or("Enable the ARA editor first")?
            .id;
        if self.ara_target(track, clip, device) != Some(clip)
            || !self.plugin_report(track, device).is_some_and(|r| r.status == crate::PluginStatus::Running)
        {
            return Err("Wait for the ARA editor to be ready".into());
        }
        let mut audition = self.project.clone();
        let source = audition.clip_mut(clip).ok_or("Missing clip")?;
        if !source.audio.ara_stages.iter().any(|s| s.host == host) {
            return Err("Only a rendered stage needs a live preview".into());
        }
        source.ara = Some(host);
        let player = self.player_mut()?;
        player.update(&audition)?;
        player.ara_preview = target;
        Ok(())
    }

    /// A cheap hint for the idle timer. A hit is always validated against a fresh snapshot.
    pub fn ara_cache_stamp(&self, track: TrackId, device: usize) -> Option<(u64, u64, u64, u64)> {
        let channel = self.project.channel_of_track(track)?;
        let host = channel.devices.get(device)?;
        if !host.enabled || !host.clip_host {
            return None;
        }
        let key = if host.id.is_some() {
            suhina_engine::plugin_key(channel.id, &host.kind, host.id, 0)?
        } else {
            crate::plugin_key_at(&self.project, track, device)?
        };
        let (generation, document, params) = self.plugins.ara_stamp(key)?;
        Some((self.change_count(), generation, document, params))
    }

    /// No host requests on the window thread for speculative work.
    pub fn prepare_ara_cache(
        &mut self,
        track: TrackId,
        id: ClipId,
        device: usize,
    ) -> Result<AraRenderJob, CommandError> {
        self.ara_job(track, id, Some(device), String::new(), None)
    }

    /// Asks the clip's ARA editor for its current edit on a thread of its own; the answer
    /// comes on the channel returned, for [`Session::prepare_ara_render`]. The window thread
    /// never waits for the host: one placing an embedded editor waits for the window thread.
    /// `Ok(None)` while the editor is busy with other work; ask again on a later frame.
    pub fn read_ara_editor(
        &mut self,
        track: TrackId,
        id: ClipId,
        selected: Option<usize>,
    ) -> Result<Option<mpsc::Receiver<Option<AraCapture>>>, CommandError> {
        let device = selected.or_else(|| self.clip_ara_device(track, id)).ok_or("The clip has no ARA editor")?;
        self.project
            .channel_of_track(track)
            .and_then(|c| c.devices.get(device))
            .filter(|d| d.clip_host && d.enabled)
            .ok_or("Enable the ARA editor first")?;
        let key = crate::plugin_key_at(&self.project, track, device).ok_or("The ARA editor is missing")?;
        self.plugins.read_capture(key)
    }

    /// Capture the current edit, refusing stale state or a missing source. `capture` is what
    /// [`Session::read_ara_editor`] sent.
    pub fn prepare_ara_render(
        &mut self,
        track: TrackId,
        id: ClipId,
        selected: Option<usize>,
        next: String,
        capture: AraCapture,
    ) -> Result<AraRenderJob, CommandError> {
        self.ara_job(track, id, selected, next, Some(capture))
    }

    /// `capture` is the editor's edit for a render the user asked for; `None` reads it later,
    /// on the speculative render's own worker.
    fn ara_job(
        &mut self,
        track: TrackId,
        id: ClipId,
        selected: Option<usize>,
        next: String,
        capture: Option<AraCapture>,
    ) -> Result<AraRenderJob, CommandError> {
        let folder =
            self.source().and_then(|p| p.parent()).ok_or("Save the project before rendering an ARA edit")?.join("ARA");
        let device = selected.or_else(|| self.clip_ara_device(track, id)).ok_or("The clip has no ARA editor")?;
        let host = self
            .project
            .channel_of_track(track)
            .and_then(|c| c.devices.get(device))
            .filter(|d| d.clip_host && d.enabled)
            .ok_or("Enable the ARA editor first")?
            .id;
        let clip = self.project.clip(id).ok_or("The clip no longer exists")?.clone();
        if !next.is_empty()
            && self.ara_chain(track, id).iter().any(|(i, _, _)| self.device_spec(track, *i).as_deref() == Some(&next))
        {
            return Err("That editor is already in this clip’s ARA chain".into());
        }
        if clip.audio.ara_stages.len() >= 32 && !clip.audio.ara_stages.iter().any(|s| s.host == host) {
            return Err("The ARA chain is full".into());
        }
        if !clip.enabled
            || !crate::ara::Layout::of(&self.project, self.audio(), track, device).has_region(&format!("clip-{}", id.0))
        {
            return Err("Enable the clip and make sure its audio is available".into());
        }
        let key = crate::plugin_key_at(&self.project, track, device).ok_or("The ARA editor is missing")?;
        let env = self.plugins.env_handle().ok_or("Plug-in hosting is unavailable")?;
        if clip.audio.ara_stages.iter().take_while(|s| s.host != host).any(|s| s.stale) {
            return Err("Render the first stage marked * before rendering a later stage".into());
        }
        let (reader, state, params) = match capture {
            None => (Some(self.plugins.render_reader(key)?), Default::default(), Vec::new()),
            Some(AraCapture { state, params }) => (None, state, params),
        };
        let mut rate = self.player().map_or(48000, crate::Player::sample_rate);
        if let Some(at) = clip.audio.ara_stages.iter().position(|stage| stage.host == host) {
            let output = clip.audio.ara_stages.get(at + 1).map_or(clip.content, |s| s.input);
            let audio = self
                .project
                .content(output)
                .and_then(|c| {
                    c.lanes.iter().find_map(|l| match &l.data {
                        LaneData::Audio(r) => self.audio().files.get(r.pool_key().as_ref()),
                        _ => None,
                    })
                })
                .ok_or("The previous ARA render is missing")?;
            rate = audio.sample_rate;
            let map = self.project.transport.tempo_map(f64::from(rate));
            let frames = map.time_at(clip.start + clip.length).round() - map.time_at(clip.start).round();
            if frames as usize != audio.samples.len() / 2 {
                return Err(
                    "The clip duration changed. Restore its original length before refreshing this stage".into()
                );
            }
        }
        Ok(AraRenderJob {
            project: self.project.clone(),
            audio: self.audio().clone(),
            env,
            key,
            reader,
            volatile_component: false,
            stamp: self.plugins.ara_stamp(key),
            hidden: hidden_values(&params),
            state,
            settings: render_settings(params),
            rate,
            folder,
            host,
            track,
            clip,
            next,
        })
    }
}

fn hidden_values(params: &[suhina_plugins::ParamInfo]) -> Vec<(u32, u64)> {
    params.iter().filter(|p| p.hidden && !p.read_only).map(|p| (p.id, p.value.to_bits())).collect()
}

// Some components emit different opaque bytes even across consecutive reads.
// This can include the length. Never interpret the component format. Only
// compare ARA-backed snapshots with identical nonempty archives and controllers.
fn component_pair<'a>(
    a: &'a suhina_plugins::SavedState,
    b: &'a suhina_plugins::SavedState,
) -> Option<(&'a [u8], &'a [u8])> {
    let (left, archive) = suhina_plugins::protocol::unwrap_ara_state(&a.data);
    let (right, other) = suhina_plugins::protocol::unwrap_ara_state(&b.data);
    if left.is_empty() || right.is_empty() || a.controller != b.controller || archive != other || archive?.1.is_empty()
    {
        return None;
    }
    Some((left, right))
}

fn render_settings(params: Vec<suhina_plugins::ParamInfo>) -> Vec<(u32, f64)> {
    params.into_iter().filter(|p| !p.read_only && !p.hidden && p.value.is_finite()).map(|p| (p.id, p.value)).collect()
}

/// Only a successful explicit render writes to the project. This single-use
/// candidate stays in memory and does not own a file or a live plug-in.
pub struct AraCache {
    job: AraRenderJob,
    samples: Vec<f32>,
}

const STAGE_FRAMES: u32 = 8192;
const ENGINE_FRAMES: u32 = suhina_engine::MAX_BLOCK_FRAMES as u32;

/// The host samples tempo and meter once per block. Keep their live resolution
/// when either changes. Otherwise batch more audio into each offline round trip.
fn stage_frames(project: &Project) -> u32 {
    let transport = &project.transport;
    if transport.tempo_changes.is_empty() && transport.time_signature_changes.is_empty() {
        STAGE_FRAMES
    } else {
        ENGINE_FRAMES
    }
}

/// Transport events must refer to the original song position, even for a trimmed clip.
fn events(project: &Project, rate: u32, start: u64, total: u32, block: u32) -> Vec<Event> {
    let map = project.transport.tempo_map(f64::from(rate));
    let meter = project.transport.meter();
    let mut events = Vec::new();
    for frame in (0..total).step_by(block as usize) {
        let position = start + u64::from(frame);
        let beat = map.beat_at(position as f64);
        let bar = meter.position(beat);
        let ts = bar.time_signature;
        for event in [
            Event::transport(true, position),
            Event::tempo(map.bpm_at(beat) as f32),
            Event::beat(beat),
            Event::bar(bar.bar, bar.bar_start, ts.numerator, ts.denominator),
        ] {
            events.push(Event { frame, ..event });
        }
    }
    events
}

impl AraRenderJob {
    /// Run off the window thread. A refused archive or a silent render must not replace the clip.
    pub fn render(self) -> Result<AraRender, String> {
        self.render_with_progress(|_| {})
    }

    /// The range 0..100 covers audio processing. At 100 the WAV is being saved.
    pub fn render_with_progress(self, progress: impl FnMut(u8)) -> Result<AraRender, String> {
        self.render_cached(None, progress)
    }

    fn accepts_state(&self, current: &suhina_plugins::SavedState) -> bool {
        if self.state == *current {
            return true;
        }
        self.volatile_component && component_pair(&self.state, current).is_some()
    }

    fn same_input(&self, other: &Self) -> bool {
        self.key == other.key
            && self.track == other.track
            && self.host == other.host
            && self.clip == other.clip
            && self.rate == other.rate
            && self.stamp == other.stamp
            && self.hidden == other.hidden
            && other.accepts_state(&self.state)
            && self.settings == other.settings
            && self.project == other.project
            && Arc::ptr_eq(&self.env, &other.env)
            && self.audio.files.len() == other.audio.files.len()
            && self
                .audio
                .files
                .iter()
                .all(|(key, data)| other.audio.files.get(key).is_some_and(|d| Arc::ptr_eq(data, d)))
    }

    pub fn prefetch(mut self, cancel: Arc<AtomicBool>, mut progress: impl FnMut(u8)) -> Option<AraCache> {
        let map = self.project.transport.tempo_map(f64::from(self.rate));
        let frames = map.time_at(self.clip.start + self.clip.length) - map.time_at(self.clip.start);
        // Cap the speculative stereo result at 128 MiB.
        if !(1.0..=16_777_216.0).contains(&frames) || cancel.load(Ordering::Relaxed) {
            return None;
        }
        let reader = self.reader.take()?;
        let (state, params) = reader.snapshot()?;
        self.hidden = hidden_values(&params);
        self.state = state;
        self.settings = render_settings(params);
        if !cancel.load(Ordering::Relaxed)
            && !self.settings.is_empty()
            && let Some((a, _)) = component_pair(&self.state, &self.state)
            && a.len() <= 65536
            && self.state.data.len() <= 2 * 1024 * 1024
        {
            let (second, controls) = reader.snapshot()?;
            if self.hidden != hidden_values(&controls) || self.settings != render_settings(controls) {
                return None;
            }
            let (_, b) = component_pair(&self.state, &second)?;
            if a != b {
                let (third, controls) = reader.snapshot()?;
                if self.hidden != hidden_values(&controls) || self.settings != render_settings(controls) {
                    return None;
                }
                let (_, c) = component_pair(&self.state, &third)?;
                self.volatile_component = a != c && b != c;
            }
        }
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let mut blocks = 0u32;
        let samples = self
            .process(Some(cancel.clone()), |n| {
                progress(n.min(99));
                blocks += 1;
                // Cooperatively leave time for foreground work, including on Windows.
                if blocks.is_multiple_of(16) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                !cancel.load(Ordering::Relaxed)
            })
            .ok()?;
        (!cancel.load(Ordering::Relaxed)).then_some(AraCache { job: self, samples })
    }

    pub fn render_cached(self, cache: Option<AraCache>, progress: impl FnMut(u8)) -> Result<AraRender, String> {
        self.render_cached_cancellable(cache, None, progress)
    }

    /// [`Self::render_cached`], ending the offline render when `cancel` is set (a project change
    /// or close during the worker render).
    pub fn render_cached_cancellable(
        self,
        cache: Option<AraCache>,
        cancel: Option<Arc<AtomicBool>>,
        mut progress: impl FnMut(u8),
    ) -> Result<AraRender, String> {
        if self.reader.is_some() {
            return Err("A speculative render cannot be applied directly".into());
        }
        if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("The ARA render was cancelled".into());
        }
        let samples = if let Some(cached) = cache.filter(|c| self.same_input(&c.job)) {
            suhina_plugins::trace!("ARA stage cache hit");
            progress(100);
            cached.samples
        } else {
            self.process(cancel.clone(), |n| {
                progress(n);
                !cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
            })?
        };
        if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("The ARA render was cancelled".into());
        }
        self.save(samples, cancel.as_deref())
    }

    fn process(&self, cancel: Option<Arc<AtomicBool>>, progress: impl FnMut(u8) -> bool) -> Result<Vec<f32>, String> {
        let map = self.project.transport.tempo_map(f64::from(self.rate));
        let start = map.time_at(self.clip.start).round();
        let frames = map.time_at(self.clip.start + self.clip.length).round() - start;
        if !(start >= 0.0 && frames >= 1.0 && frames <= f64::from(self.rate) * offline::MAX_RENDER_SECONDS) {
            return Err("The ARA render needs a clip up to one hour long".into());
        }
        let mut block = stage_frames(&self.project);
        let start_stage = |frames| {
            crate::rack::start_single(
                &self.project,
                &self.audio,
                &self.env,
                self.key,
                self.rate,
                crate::rack::OfflineSetup {
                    state: Some(self.state.clone()),
                    stage_frames: Some(frames),
                    cancel: cancel.clone(),
                },
            )
        };
        // A plug-in may reject the larger processing setup. Retry the ordinary
        // engine size before processing any samples, never after a crash or timeout.
        let started = if block > ENGINE_FRAMES {
            match start_stage(block) {
                Err(suhina_plugins::PluginError::Host(_)) => {
                    block = ENGINE_FRAMES;
                    start_stage(block)
                }
                result => result,
            }
        } else {
            start_stage(block)
        };
        let mut device = started.map_err(|e| e.to_string())?.ok_or("The ARA editor is unavailable")?;
        if let Some(reason) = device.refused {
            return Err(format!("The ARA editor refused its settings: {reason}"));
        }
        // Restore only differences, so the document's own settings stay untouched
        // when the plug-in has already restored them from its state.
        if !self.settings.is_empty() {
            let restored = device
                .control
                .params()
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|p| !p.read_only && !p.hidden)
                .map(|p| (p.id, p.value))
                .collect::<std::collections::HashMap<_, _>>();
            for &(id, value) in &self.settings {
                if restored.get(&id).is_some_and(|v| (v - value).abs() > 1e-7) {
                    device.control.set_param(id, value).map_err(|e| e.to_string())?;
                }
            }
        }
        // The latency the settings bring, settled once before planning: the event span, frame
        // count and skip all use that same latency, and the stage render does not ask again.
        let plan = offline::plan_render_while(&mut device.control, 0, frames as usize, block, || {
            cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
        })
        .map_err(|e| {
            if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
                "The ARA render was cancelled".to_string()
            } else {
                e.to_string()
            }
        })?;
        // The printed stage is a project source, even when the offline renderer could fit more.
        suhina_media::project_sample_count(self.rate, 2, frames as usize).map_err(|e| e.to_string())?;
        let total = u32::try_from(plan.total_frames()).map_err(|_| "ARA render is too long".to_string())?;
        let transport = events(&self.project, self.rate, start as u64, total, block);
        let rendered =
            offline::render_cancellable(&mut device.control, &mut device.audio, &[], &transport, plan, progress)
                .map_err(|e| e.to_string())?;
        let samples = rendered.samples;
        if !samples.iter().all(|s| s.is_finite()) || !samples.iter().any(|s| *s != 0.0) {
            return Err("The ARA editor returned no usable audio. The clip was left unchanged".into());
        }
        Ok(samples)
    }

    fn save(self, samples: Vec<f32>, cancel: Option<&AtomicBool>) -> Result<AraRender, String> {
        let cancelled = || cancel.is_some_and(|c| c.load(Ordering::Relaxed));
        if cancelled() {
            return Err("The ARA render was cancelled".into());
        }
        let AraRenderJob { project, audio, key, stamp, folder, rate, track, clip, host, next, .. } = self;
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let path = crate::editing::free_path(&folder, &format!("ARA clip {}", clip.id.0))
            .map_err(|e| e.message().to_owned())?;
        if cancelled() {
            return Err("The ARA render was cancelled".into());
        }
        suhina_media::write::write_project_wav(&path, &samples, rate, 2).map_err(|e| e.to_string())?;
        Ok(AraRender {
            track,
            clip,
            host,
            next,
            path,
            data: AudioData { sample_rate: rate, channels: 2, samples },
            snapshot: Some(RenderSnapshot { project, audio, key, stamp }),
        })
    }
}

/// The part of `curve` between two time fractions `from..to` of its segment, or a straight line
/// when the curve cannot be split that way; the levels at the ends stay those the envelope has.
fn curve_part(curve: suhina_model::automation::Curve, from: f64, to: f64) -> suhina_model::automation::Curve {
    let (from, to) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
    if to <= from {
        return suhina_model::automation::Curve::STRAIGHT;
    }
    if from <= 1e-12 && to >= 1.0 - 1e-12 {
        return curve;
    }
    let mut curve = curve;
    let mut from = from;
    if to < 1.0 - 1e-12 {
        let Some(split) = curve.split(to) else { return suhina_model::automation::Curve::STRAIGHT };
        curve = split.before;
        from = if to > 0.0 { from / to } else { 0.0 };
    }
    if from > 1e-12 {
        let Some(split) = curve.split(from) else { return suhina_model::automation::Curve::STRAIGHT };
        curve = split.after;
    }
    curve
}

/// The curve between two beats of the envelope `points`, whose values at the ends are the
/// envelope's own.
fn curve_between(points: &[GainPoint], from: (f64, f64), to: (f64, f64)) -> suhina_model::automation::Curve {
    if (from.1 - to.1).abs() < 1e-12 {
        return suhina_model::automation::Curve::STRAIGHT;
    }
    let (a, b) = (from.0, to.0);
    let index = points.partition_point(|p| p.beat <= a);
    let prev = index.checked_sub(1).and_then(|i| points.get(i));
    let next = points.get(index);
    (|| {
        let (prev, next) = (prev?, next?);
        if next.beat <= prev.beat || a < prev.beat - 1e-12 || b > next.beat + 1e-12 {
            return None;
        }
        let span = next.beat - prev.beat;
        let ta = ((a - prev.beat) / span).clamp(0.0, 1.0);
        let tb = ((b - prev.beat) / span).clamp(0.0, 1.0);
        Some(curve_part(prev.curve, ta, tb))
    })()
    .unwrap_or(suhina_model::automation::Curve::STRAIGHT)
}

/// The envelope `points` over the beat span `from..to`, with boundary points at both ends and
/// every original point inside kept.
fn envelope_slice(points: &[GainPoint], from: f64, to: f64) -> Vec<GainPoint> {
    if !from.is_finite() || !to.is_finite() || to <= from {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(points.len() + 2);
    out.push(GainPoint {
        beat: from,
        db: envelope_db_at(points, from),
        curve: suhina_model::automation::Curve::STRAIGHT,
    });
    for point in points.iter().filter(|p| p.beat > from && p.beat < to) {
        out.push(*point);
    }
    out.push(GainPoint { beat: to, db: envelope_db_at(points, to), curve: suhina_model::automation::Curve::STRAIGHT });
    for index in 0..out.len().saturating_sub(1) {
        let Some(&a) = out.get(index) else { continue };
        let Some(&b) = out.get(index + 1) else { continue };
        let curve = curve_between(points, (a.beat, a.db), (b.beat, b.db));
        if let Some(slot) = out.get_mut(index) {
            slot.curve = curve;
        }
    }
    out
}

/// The gain envelope a fresh print needs: the WAV starts at the clip's old play position, so its
/// content beats run from 0 with no loop. The old envelope's levels at every time since the clip
/// start are kept, including every pass through a loop.
fn rebase_envelope(clip: &Clip) -> Vec<GainPoint> {
    let points = clip.audio.envelope_points();
    if points.is_empty() {
        return points;
    }
    let new_rate = {
        let rate = 2f64.powf(clip.audio.transpose / 12.0);
        if rate.is_finite() && rate > 0.0 { rate } else { 1.0 }
    };
    let old_rate = if clip.audio.warped { 1.0 } else { new_rate };
    let ratio = old_rate / new_rate;
    if !(ratio.is_finite() && ratio > 0.0) {
        return points;
    }
    let loop_range = clip
        .loop_range
        .filter(|r| r.start.is_finite() && r.end.is_finite() && r.end > r.start)
        .map(|r| (r.start, r.end));
    let old_offset = match loop_range {
        Some((start, end)) if clip.offset >= end => start,
        _ => clip.offset,
    };
    let Some((start, end)) = loop_range else {
        return points.into_iter().map(|p| GainPoint { beat: (p.beat - old_offset) / ratio, ..p }).collect();
    };
    let max_beat = clip.length * new_rate;
    let mut out: Vec<GainPoint> = Vec::new();
    let mut z0 = 0.0f64;
    let mut old_start = old_offset;
    while z0 < max_beat - 1e-9 && out.len() < suhina_model::MAX_GAIN_POINTS {
        if old_start >= end {
            old_start = start;
            if old_start >= end {
                break;
            }
        }
        let span = (end - old_start) / ratio;
        if !span.is_finite() || span <= 1e-9 {
            break;
        }
        let z1 = (z0 + span).min(max_beat);
        let old_end = old_start + (z1 - z0) * ratio;
        let slice = envelope_slice(&points, old_start, old_end.min(end));
        for point in slice {
            if out.len() >= suhina_model::MAX_GAIN_POINTS {
                break;
            }
            out.push(GainPoint { beat: z0 + (point.beat - old_start) / ratio, db: point.db, curve: point.curve });
        }
        z0 = z1;
        old_start = start;
    }
    out
}

/// `clip.renderAra {clips, device?, plugin?}`: render one clip's selected ARA stage now, on the
/// calling thread, for a script, CLI or MCP caller; the window's own path keeps its background
/// progress display and uses the same render and install code.
pub(crate) fn render_ara_command(
    session: &mut Session,
    params: &serde_json::Value,
) -> Result<serde_json::Value, CommandError> {
    let clips = crate::commands::clip_list(&session.project, params)?;
    let &[(track, index)] = clips.as_slice() else { return Err("Select one clip to render".into()) };
    let clip = session
        .project
        .arrangement
        .lanes
        .iter()
        .find(|l| l.track == Some(track))
        .and_then(|l| l.clips.get(index))
        .ok_or("the clip is missing")?;
    let clip_id = clip.id;
    let device = match crate::commands::Args::new(params).value("device") {
        None => None,
        Some(value) => {
            Some(value.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("device must be a whole number")?)
        }
    };
    let next = crate::commands::Args::new(params).raw_str("plugin").map(str::to_string);
    let answer = session.read_ara_editor(track, clip_id, device)?.ok_or("The ARA editor is busy; try again")?;
    let capture = answer
        .recv()
        .map_err(|_| CommandError::new("The ARA editor did not give its edit; try again".into()))?
        .ok_or("The ARA editor did not give its edit; try again")?;
    let next_spec = next.clone().unwrap_or_default();
    let job = session.prepare_ara_render(track, clip_id, device, next_spec.clone(), capture)?;
    let render = job.render().map_err(CommandError::new)?;
    let mut action = serde_json::json!({"clips": [{"clip": clip_id.0}], "on": true});
    if let Some(spec) = next {
        action["plugin"] = serde_json::json!(spec);
    }
    session.pending_ara_render = Some(render);
    let result = crate::clip_ara::set_ara(session, &action);
    session.pending_ara_render = None;
    let result = result?;
    Ok(serde_json::json!({"rendered": true, "clip": clip_id.0, "result": result}))
}

/// `clip.listenAra {clips, device?, on?}`: preview a rendered stage live, or end the preview
/// (`on: false`), through the engine's player rather than a window-only action.
pub(crate) fn listen_ara_command(
    session: &mut Session,
    params: &serde_json::Value,
) -> Result<serde_json::Value, CommandError> {
    let on = match crate::commands::Args::new(params).value("on") {
        None => true,
        Some(value) => value.as_bool().ok_or("on must be true or false")?,
    };
    if !on {
        session.listen_ara(None)?;
        return Ok(serde_json::json!({"listening": false}));
    }
    // A transport command: without an audio engine it refuses before looking at the clip.
    session.player_mut()?;
    let clips = crate::commands::clip_list(&session.project, params)?;
    let &[(track, index)] = clips.as_slice() else { return Err("Select one clip to listen to".into()) };
    let clip = session
        .project
        .arrangement
        .lanes
        .iter()
        .find(|l| l.track == Some(track))
        .and_then(|l| l.clips.get(index))
        .ok_or("the clip is missing")?;
    let clip_id = clip.id;
    let device = match crate::commands::Args::new(params).value("device") {
        None => session.clip_ara_device(track, clip_id).ok_or("the clip has no ARA editor")?,
        Some(value) => value.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("device must be a whole number")?,
    };
    session.listen_ara(Some((track, clip_id, device)))?;
    Ok(serde_json::json!({"listening": true, "clip": clip_id.0, "device": device}))
}

impl Projects {
    /// Install the new source and choose the next editor in one undoable edit.
    pub fn apply_ara_render(&mut self, id: ProjectId, render: AraRender) -> Result<(), CommandError> {
        let mut params = serde_json::json!({"clips":[{"clip":render.clip.id.0}],"on":true});
        if !render.next.is_empty() {
            params["plugin"] = serde_json::json!(render.next);
        }
        self.session_mut(Some(id))?.pending_ara_render = Some(render);
        let result = self.execute_in(Some(id), "clip.setAra", &params);
        self.session_mut(Some(id))?.pending_ara_render = None;
        result.map(|_| ())
    }
}

impl AraRender {
    pub(crate) fn install(
        self,
        session: &mut Session,
        clips: &[(TrackId, usize)],
        wanted: Option<&str>,
    ) -> Result<(), CommandError> {
        let [(track, index)] = clips else { return Err("Select one clip to render".into()) };
        {
            let p = &session.project;
            let current =
                p.arrangement.lanes.iter().find(|l| l.track == Some(*track)).and_then(|l| l.clips.get(*index));
            if *track != self.track || current != Some(&self.clip) || wanted.unwrap_or_default() != self.next {
                return Err("The clip changed during the ARA render. Render it again".into());
            }
            if let Some(snapshot) = &self.snapshot {
                if p.transport != snapshot.project.transport {
                    return Err(
                        "The project tempo or time signature changed during the ARA render. Render it again".into()
                    );
                }
                if session.plugins.ara_stamp(snapshot.key) != snapshot.stamp {
                    return Err("The ARA editor changed during the render. Render it again".into());
                }
                let at = |project: &Project| {
                    project
                        .channel_of_track(self.track)
                        .and_then(|channel| channel.devices.iter().position(|device| device.id == self.host))
                };
                let (Some(before_at), Some(now_at)) = (at(&snapshot.project), at(p)) else {
                    return Err("The ARA editor changed during the render. Render it again".into());
                };
                let before = crate::ara::Layout::of(&snapshot.project, &snapshot.audio, self.track, before_at);
                let now = crate::ara::Layout::of(p, session.audio(), self.track, now_at);
                if before != now || !before.same_sources(&snapshot.audio, session.audio()) {
                    return Err("The clip's source or timing changed during the ARA render. Render it again".into());
                }
            }
        }
        let envelope = rebase_envelope(&self.clip);
        let p = &mut session.project;
        let key = crate::files::absolute(&self.path).display().to_string();
        let region = AudioRegion {
            file: key.clone(),
            absolute_file: Some(key.clone()),
            sample_rate: Some(self.data.sample_rate),
            channels: Some(2),
            duration_seconds: Some((self.data.samples.len() / 2) as f64 / f64::from(self.data.sample_rate)),
            stream: None,
        };
        if let Some(at) = self.clip.audio.ara_stages.iter().position(|s| s.host == self.host) {
            // Preserve the downstream modification ID, and change only this edge's samples.
            let output = self.clip.audio.ara_stages.get(at + 1).map_or(self.clip.content, |s| s.input);
            if p.all_clips().any(|c| {
                c.id != self.clip.id && (c.content == output || c.audio.ara_stages.iter().any(|s| s.input == output))
            }) {
                return Err("This render is shared by other clips. Make a separate copy before refreshing it".into());
            }
            let target = p.contents.iter_mut().find(|c| c.id == output).ok_or("Missing intermediate source")?;
            target.lanes = vec![ContentLane { target: None, data: LaneData::Audio(region) }].into();
            crate::ara::mark_render_content(target);
            let clip = p.clip_mut(self.clip.id).ok_or("Missing clip")?;
            for (index, stage) in clip.audio.ara_stages.iter_mut().enumerate().skip(at) {
                stage.stale = index > at;
            }
            session.add_audio(key, self.data);
            return Ok(());
        }
        let mut content =
            p.contents.iter().find(|c| c.id == self.clip.content).ok_or("Missing source content")?.clone();
        content.id =
            ContentId(p.contents.iter().map(|c| c.id.0).max().unwrap_or(0).checked_add(1).ok_or("Too many clips")?);
        content.linked = false;
        content.length = self.clip.length;
        content.lanes = vec![ContentLane { target: None, data: LaneData::Audio(region) }].into();
        crate::ara::mark_render_content(&mut content);
        let passes = crate::ara::source_passes(&self.clip, p.transport.tempo_bpm);
        let clip = p.clip_mut(self.clip.id).ok_or("Missing clip")?;
        clip.audio.ara_stages.push(suhina_model::AraStage {
            input: clip.content,
            host: self.host,
            passes,
            stale: false,
        });
        clip.ara = None;
        clip.content = content.id;
        clip.offset = 0.0;
        clip.loop_range = None;
        clip.audio.warped = false;
        clip.audio.warp_markers.clear();
        clip.audio.tempo_source = None;
        clip.audio.gain_envelope = envelope;
        p.contents.push(content);
        session.add_audio(key, self.data);
        Ok(())
    }
}

#[cfg(test)]
#[path = "ara_render_tests.rs"]
mod tests;
