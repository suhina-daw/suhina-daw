// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Feed one editor's rendered region to the next without printing the track mix.

use crate::{CommandError, PluginEnv, ProjectId, Projects, Session};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use suhina_engine::{AudioData, AudioPool};
use suhina_model::{AudioRegion, Clip, ClipId, ContentId, ContentLane, DeviceId, LaneData, Project, TrackId};
use suhina_plugins::{Event, offline};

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

/// A finished intermediate file. Its samples can go straight into the audio pool.
pub struct AraRender {
    track: TrackId,
    clip: Clip,
    host: DeviceId,
    next: String,
    path: PathBuf,
    data: AudioData,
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
        self.ara_job(track, id, Some(device), String::new(), true)
    }

    /// Capture the current edit, refusing stale state or a missing source.
    pub fn prepare_ara_render(
        &mut self,
        track: TrackId,
        id: ClipId,
        selected: Option<usize>,
        next: String,
    ) -> Result<AraRenderJob, CommandError> {
        self.ara_job(track, id, selected, next, false)
    }

    fn ara_job(
        &mut self,
        track: TrackId,
        id: ClipId,
        selected: Option<usize>,
        next: String,
        background: bool,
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
        let (reader, state, params) = if background {
            (Some(self.plugins.render_reader(key)?), Default::default(), Vec::new())
        } else {
            (None, self.plugins.state_now(key)?, self.plugins.params(key)?)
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

    pub fn render_cached(self, cache: Option<AraCache>, mut progress: impl FnMut(u8)) -> Result<AraRender, String> {
        if self.reader.is_some() {
            return Err("A speculative render cannot be applied directly".into());
        }
        let samples = if let Some(cached) = cache.filter(|c| self.same_input(&c.job)) {
            suhina_plugins::trace!("ARA stage cache hit");
            progress(100);
            cached.samples
        } else {
            self.process(None, |n| {
                progress(n);
                true
            })?
        };
        self.save(samples)
    }

    fn process(&self, cancel: Option<Arc<AtomicBool>>, progress: impl FnMut(u8) -> bool) -> Result<Vec<f32>, String> {
        let map = self.project.transport.tempo_map(f64::from(self.rate));
        let start = map.time_at(self.clip.start).round();
        let frames = map.time_at(self.clip.start + self.clip.length).round() - start;
        if !(start >= 0.0 && frames >= 1.0 && frames <= f64::from(self.rate) * 3600.0) {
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
        let total = (frames as u32).checked_add(device.control.latency()).ok_or("ARA render is too long")?;
        let transport = events(&self.project, self.rate, start as u64, total, block);
        let rendered = offline::render_cancellable(
            &mut device.control,
            &mut device.audio,
            &[],
            &transport,
            frames as usize,
            block,
            progress,
        )
        .map_err(|e| e.to_string())?;
        let samples = rendered.samples;
        if !samples.iter().all(|s| s.is_finite()) || !samples.iter().any(|s| *s != 0.0) {
            return Err("The ARA editor returned no usable audio. The clip was left unchanged".into());
        }
        Ok(samples)
    }

    fn save(self, samples: Vec<f32>) -> Result<AraRender, String> {
        std::fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        let path = crate::editing::free_path(&self.folder, &format!("ARA clip {}", self.clip.id.0))
            .map_err(|e| e.message().to_owned())?;
        use suhina_media::write::{AudioFileSpec, WriteMode, write_audio_file};
        write_audio_file(&path, &samples, &AudioFileSpec::float_wav(self.rate), WriteMode::Export { overwrite: false })
            .map_err(|e| e.to_string())?;
        Ok(AraRender {
            track: self.track,
            clip: self.clip,
            host: self.host,
            next: self.next,
            path,
            data: AudioData { sample_rate: self.rate, channels: 2, samples },
        })
    }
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
        let p = &mut session.project;
        let current = p.arrangement.lanes.iter().find(|l| l.track == Some(*track)).and_then(|l| l.clips.get(*index));
        if *track != self.track || current != Some(&self.clip) || wanted.unwrap_or_default() != self.next {
            return Err("The clip changed during the ARA render. Render it again".into());
        }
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
        p.contents.push(content);
        session.add_audio(key, self.data);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use suhina_model::{ArrangementLane, ClipContent};
    #[test]
    fn ara_cache_requires_an_exact_signal_match_but_not_the_destination() {
        let env = Arc::new(PluginEnv::new(Default::default(), PathBuf::from("host")));
        let mut audio = AudioPool::new();
        audio
            .files
            .insert("voice".into(), Arc::new(AudioData { sample_rate: 48000, channels: 2, samples: vec![0.1, 0.2] }));
        let job = || AraRenderJob {
            project: Project::default(),
            audio: audio.clone(),
            env: env.clone(),
            key: 1,
            reader: None,
            volatile_component: false,
            stamp: None,
            hidden: vec![],
            state: Default::default(),
            settings: vec![(3, 0.2)],
            rate: 48000,
            folder: PathBuf::new(),
            track: TrackId(1),
            clip: Clip::new(ContentId(1), 0.0, 1.0),
            host: DeviceId(1),
            next: String::new(),
        };
        let original = job();
        let mut other = job();
        other.next = "Melodyne".into();
        assert!(original.same_input(&other));
        other.stamp = Some((1, 1, 1));
        assert!(!original.same_input(&other));
        other.stamp = None;
        other.state.data.push(1);
        assert!(!original.same_input(&other));
        let mut stable = job();
        stable.state.data = suhina_plugins::protocol::wrap_ara_state(vec![1, 2], Some(("id".into(), vec![8])));
        let mut repeated = job();
        repeated.state.data = suhina_plugins::protocol::wrap_ara_state(vec![1, 3], Some(("id".into(), vec![8])));
        assert!(!stable.same_input(&repeated));
        repeated.volatile_component = true;
        assert!(stable.same_input(&repeated));
        repeated.hidden = vec![(3, 5)];
        assert!(!stable.same_input(&repeated));
        repeated.hidden.clear();
        repeated.state.data = suhina_plugins::protocol::wrap_ara_state(vec![1, 3], Some(("id".into(), vec![9])));
        assert!(!stable.same_input(&repeated));
        let mut other = job();
        other.settings[0].1 = 0.7;
        assert!(!original.same_input(&other));
        let mut other = job();
        other.project.transport.tempo_bpm += 1.0;
        assert!(!original.same_input(&other));
        let mut other = job();
        other.clip.start += 1.0;
        assert!(!original.same_input(&other));
        let mut other = job();
        other
            .audio
            .files
            .insert("voice".into(), Arc::new(AudioData { sample_rate: 48000, channels: 2, samples: vec![0.4, 0.1] }));
        assert!(!original.same_input(&other));
    }

    #[test]
    fn intermediate_replaces_only_the_selected_source_and_preserves_mix_settings() {
        let mut p = Project::default();
        let mut clip = Clip::new(ContentId(1), 4.0, 1.0);
        clip.id = ClipId(1);
        clip.audio.gain = 0.25;
        clip.fade_in = 0.1;
        clip.offset = 2.0;
        let mut other = clip.clone();
        other.id = ClipId(2);
        other.start = 8.0;
        let track = TrackId(1);
        p.arrangement.lanes.push(ArrangementLane {
            track: Some(track),
            clips: vec![clip.clone(), other.clone()],
            ..Default::default()
        });
        p.contents.push(ClipContent {
            linked: true,
            id: clip.content,
            name: "Vocal".into(),
            length: 4.0,
            lanes: Default::default(),
            extensions: Default::default(),
            scale: None,
        });
        let mut session = Session::new(p);
        let path = std::env::temp_dir().join("ara-render-test.wav");
        let make = || AraRender {
            track,
            clip: clip.clone(),
            host: DeviceId(7),
            next: "next".into(),
            path: path.clone(),
            data: AudioData { sample_rate: 48000, channels: 2, samples: vec![0.5; 48000] },
        };
        assert!(make().install(&mut session, &[(track, 1)], Some("next")).is_err());
        make().install(&mut session, &[(track, 0)], Some("next")).unwrap();
        let edited = session.project.clip(clip.id).unwrap();
        assert_ne!(edited.content, clip.content);
        assert_eq!(edited.offset, 0.0);
        assert_eq!(edited.audio.gain, 0.25);
        assert_eq!(edited.fade_in, 0.1);
        assert_eq!(session.project.clip(other.id), Some(&other));
        let layout = crate::ara::Layout::of(&session.project, session.audio(), track, 0);
        assert!(layout.has_region("clip-1"));
        assert_eq!(session.audio().files[&path.display().to_string()].samples[0], 0.5);
    }

    #[test]
    fn refresh_preserves_downstream_edits_and_survives_reopen_and_undo() {
        use suhina_model::{Device, DeviceKind};
        use suhina_test_support::ProjectBuilder;
        let mut p = ProjectBuilder::new()
            .audio_track(1, "Vocal")
            .audio(1, "Take", 4.0, AudioRegion::new("take.wav"))
            .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
            .build();
        let track = TrackId(1);
        let channel = p.tracks[0].channel.unwrap();
        for name in ["Tune", "Pitch", "Time"] {
            let mut d = Device::new(name, DeviceKind::Vst3 { id: name.to_string() });
            d.clip_host = true;
            p.channel_mut(channel).unwrap().devices.push(d);
        }
        p.assign_ids().unwrap();
        let devices = &p.channel_of_track(track).unwrap().devices;
        let hosts = [devices[0].id, devices[1].id, devices[2].id];
        let id = p.arrangement.lanes[0].clips[0].id;
        p.clip_mut(id).unwrap().ara = Some(hosts[0]);
        let mut s = Session::new(p);
        let data = |v| AudioData { sample_rate: 48000, channels: 2, samples: vec![v; 192000] };
        s.add_audio("take.wav".into(), data(0.1));
        let mut duplicate = s.project.clone();
        let channel = duplicate.channel_mut(channel).unwrap();
        channel.devices.push(channel.devices[0].clone());
        assert!(crate::clip_ara::check_unique_hosts(&s.project, &duplicate).is_err());
        assert!(crate::clip_ara::check_unique_hosts(&duplicate, &duplicate).is_ok());
        assert_eq!(s.ara_tabs(track, id).len(), 3);
        assert_eq!(s.ara_chain(track, id).len(), 1);
        assert_eq!(s.ara_target(track, ClipId::NONE, 0), Some(id));
        assert_eq!(s.ara_target(track, id, 1), None);
        let render = |s: &mut Session, host: DeviceId, n: u32| {
            let clip = s.project.clip(id).unwrap().clone();
            let path = std::env::temp_dir().join(format!("ara-stage-{n}.wav"));
            s.pending_ara_render =
                Some(AraRender { track, clip, next: String::new(), host, path, data: data(n as f32 / 10.0) });
            s.execute("clip.setAra", &serde_json::json!({"clips":[{"clip":id.0}],"on":true})).unwrap();
        };
        render(&mut s, hosts[0], 2);
        s.project.clip_mut(id).unwrap().ara = Some(hosts[1]);
        render(&mut s, hosts[1], 3);
        s.project.clip_mut(id).unwrap().ara = Some(hosts[2]);
        assert_eq!(s.ara_target(track, id, 0), Some(id));
        assert_eq!(s.ara_target(track, id, 2), Some(id));
        assert_eq!(s.ara_tabs(track, id), s.ara_chain(track, id));
        let before = s.project.clone();
        let document =
            |s: &Session, i| crate::ara::Layout::of(&s.project, s.audio(), track, i).document(s.audio()).unwrap().0;
        let mid = document(&s, 1);
        let last = document(&s, 2);
        render(&mut s, hosts[0], 4);
        let now = document(&s, 1);
        assert_eq!(mid.sources[0].id, now.sources[0].id);
        assert_ne!(mid.sources[0].name, now.sources[0].name);
        assert_eq!(mid.regions, now.regions);
        assert_eq!(document(&s, 2).sources[0].name, last.sources[0].name);
        assert_eq!(
            s.ara_chain(track, id),
            vec![(0, "Tune".into(), false), (1, "Pitch".into(), true), (2, "Time".into(), false)]
        );
        let saved = suhina_project_file::to_json(&s.project);
        let reopened = suhina_project_file::from_json(&saved).unwrap();
        assert_eq!(reopened, s.project);
        assert_eq!(reopened.clip_host_of(track, reopened.clip(id).unwrap()), Some(2));
        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert_eq!(s.project, before);
        s.execute("device.remove", &serde_json::json!({"track":track.0,"device":0})).unwrap();
        assert_eq!(s.project.clip(id).unwrap().content, before.clip(id).unwrap().content);
        assert_eq!(s.project.clip(id).unwrap().audio.ara_stages.len(), 1);
        assert_eq!(s.ara_tabs(track, id).len(), 2);
        s.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert_eq!(s.project, before);
    }

    #[test]
    fn offline_editor_gets_continuous_absolute_transport() {
        let mut project = Project::default();
        assert_eq!(stage_frames(&project), STAGE_FRAMES);
        for block in [STAGE_FRAMES, ENGINE_FRAMES] {
            let stamps = events(&project, 48000, 96000, block + 1, block);
            assert_eq!(stamps.len(), 8);
            assert_eq!(stamps[0], Event::transport(true, 96000));
            assert_eq!(stamps[4], Event { frame: block, ..Event::transport(true, 96000 + u64::from(block)) });
        }
        project
            .transport
            .time_signature_changes
            .push(suhina_model::TimeSignatureChange { bar: 2, time_signature: project.transport.time_signature });
        assert_eq!(stage_frames(&project), ENGINE_FRAMES);
    }
}
