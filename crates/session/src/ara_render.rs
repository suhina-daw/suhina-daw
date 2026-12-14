// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Feed one editor's rendered region to the next without printing the track mix.

use crate::{CommandError, PluginEnv, ProjectId, Projects, Session};
use std::path::PathBuf;
use std::sync::Arc;
use suhina_engine::{AudioData, AudioPool};
use suhina_model::{AudioRegion, Clip, ClipId, ContentId, ContentLane, LaneData, Project, TrackId};
use suhina_plugins::{Event, offline};

/// A snapshot for a worker. Only the selected editor runs, before clip gain and fades.
pub struct AraRenderJob {
    project: Project,
    audio: AudioPool,
    env: Arc<PluginEnv>,
    key: u64,
    state: suhina_plugins::SavedState,
    rate: u32,
    folder: PathBuf,
    track: TrackId,
    clip: Clip,
    next: String,
}

/// A finished intermediate file. Its samples can go straight into the audio pool.
pub struct AraRender {
    track: TrackId,
    clip: Clip,
    next: String,
    path: PathBuf,
    data: AudioData,
}

impl Session {
    /// Capture the current edit, refusing stale state or a missing source.
    pub fn prepare_ara_render(
        &mut self,
        track: TrackId,
        id: ClipId,
        next: String,
    ) -> Result<AraRenderJob, CommandError> {
        let folder =
            self.source().and_then(|p| p.parent()).ok_or("Save the project before rendering an ARA edit")?.join("ARA");
        let device = self.clip_ara_device(track, id).ok_or("The clip has no ARA editor")?;
        let clip = self.project.clip(id).ok_or("The clip no longer exists")?.clone();
        if !clip.enabled
            || !crate::ara::Layout::of(&self.project, self.audio(), track, device).has_region(&format!("clip-{}", id.0))
        {
            return Err("Enable the clip and make sure its audio is available".into());
        }
        let key = crate::plugin_key_at(&self.project, track, device).ok_or("The ARA editor is missing")?;
        let env = self.plugins.env_handle().ok_or("Plug-in hosting is unavailable")?;
        let state = self.plugins.state_now(key)?;
        let rate = self.player().map_or(48000, crate::Player::sample_rate);
        Ok(AraRenderJob {
            project: self.project.clone(),
            audio: self.audio().clone(),
            env,
            key,
            state,
            rate,
            folder,
            track,
            clip,
            next,
        })
    }
}

/// Transport events must refer to the original song position, even for a trimmed clip.
fn events(project: &Project, rate: u32, start: u64, total: u32) -> Vec<Event> {
    let map = project.transport.tempo_map(f64::from(rate));
    let meter = project.transport.meter();
    let mut events = Vec::new();
    for frame in (0..total).step_by(offline::BLOCK_FRAMES as usize) {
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
        let map = self.project.transport.tempo_map(f64::from(self.rate));
        let start = map.time_at(self.clip.start).round();
        let frames = map.time_at(self.clip.start + self.clip.length).round() - start;
        if !(start >= 0.0 && frames >= 1.0 && frames <= f64::from(self.rate) * 3600.0) {
            return Err("The ARA render needs a clip up to one hour long".into());
        }
        let mut device =
            crate::start_offline_device(&self.project, &self.audio, &self.env, self.key, self.rate, Some(self.state))
                .map_err(|e| e.to_string())?
                .ok_or("The ARA editor is unavailable")?;
        if let Some(reason) = device.refused {
            return Err(format!("The ARA editor refused its settings: {reason}"));
        }
        let total = (frames as u32).checked_add(device.control.latency()).ok_or("ARA render is too long")?;
        let transport = events(&self.project, self.rate, start as u64, total);
        let rendered =
            offline::render_started(&mut device.control, &mut device.audio, &[], &transport, frames as usize)
                .map_err(|e| e.to_string())?;
        let samples = rendered.samples;
        if !samples.iter().all(|s| s.is_finite()) || !samples.iter().any(|s| *s != 0.0) {
            return Err("The ARA editor returned no usable audio. The clip was left unchanged".into());
        }
        std::fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        let path = crate::editing::free_path(&self.folder, &format!("ARA clip {}", self.clip.id.0))
            .map_err(|e| e.message().to_owned())?;
        use suhina_media::write::{AudioFileSpec, WriteMode, write_audio_file};
        write_audio_file(&path, &samples, &AudioFileSpec::float_wav(self.rate), WriteMode::Export { overwrite: false })
            .map_err(|e| e.to_string())?;
        Ok(AraRender {
            track: self.track,
            clip: self.clip,
            next: self.next,
            path,
            data: AudioData { sample_rate: self.rate, channels: 2, samples },
        })
    }
}

impl Projects {
    /// Install the new source and choose the next editor in one undoable edit.
    pub fn apply_ara_render(&mut self, id: ProjectId, render: AraRender) -> Result<(), CommandError> {
        let params = serde_json::json!({"clips":[{"clip":render.clip.id.0}],"on":true,"plugin":render.next});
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
        if *track != self.track || current != Some(&self.clip) || wanted != Some(self.next.as_str()) {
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
        let mut content =
            p.contents.iter().find(|c| c.id == self.clip.content).ok_or("Missing source content")?.clone();
        content.id =
            ContentId(p.contents.iter().map(|c| c.id.0).max().unwrap_or(0).checked_add(1).ok_or("Too many clips")?);
        content.linked = false;
        content.length = self.clip.length;
        content.lanes = vec![ContentLane { target: None, data: LaneData::Audio(region) }].into();
        let clip = p.clip_mut(self.clip.id).ok_or("Missing clip")?;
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
    fn offline_editor_gets_continuous_absolute_transport() {
        let events = events(&Project::default(), 48000, 96000, 513);
        assert_eq!(events[0], Event::transport(true, 96000));
        assert_eq!(events[4], Event { frame: 512, ..Event::transport(true, 96512) });
    }
}
