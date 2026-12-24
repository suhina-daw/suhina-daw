// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A track's chain before its fader rendered offline, for freezing it
//! (`docs/spec/track-freeze.md` › The render). The node render of the export
//! (`render_offline_from` with a source) of the track alone ([`freeze_project`]), with its own
//! fader, pan, mute and solo neutral and its mixer lanes left out, so what is in the file is the
//! clips through the devices and nothing of the mixer strip: the strip stays live on a frozen
//! track, and no other track's latency moves the file. The same renderer as playback
//! (AGENTS.md rule 4), followed past the arrangement's end until the tail has died away.

use suhina_model::automation::MIXER_PARAMS;
use suhina_model::{
    ArrangementLane, Channel, ChannelId, ChannelRole, ClipContent, ContentId, CrossfadeAssign, Crossfader, Project,
    Track, TrackId, walk_devices,
};

use crate::{MAX_RENDER_SECONDS, RenderError, RenderInputs, RenderOptions, Renderer};

/// Below this level (−96 dBFS) a frame counts as silent for the tail.
pub(crate) const TAIL_SILENCE: f32 = 1.584_893_2e-5;
/// Seconds of silence that end the tail.
pub(crate) const TAIL_QUIET_SECONDS: u32 = 2;
/// The longest tail rendered after the arrangement's end, in seconds.
pub(crate) const TAIL_MAX_SECONDS: u32 = 30;

/// The render of a track's chain before its fader, taken a block at a time, so a caller writes it
/// to a file as it goes, shows its progress and stops it between blocks: the whole arrangement,
/// then on until the output has stayed below −96 dBFS for 2 s, at most 30 s past the end. The
/// chain's own latency is cut from the start, as the export cuts it: the first frame is the
/// project's first, and playing the file adds no latency.
///
/// [`FreezeRender::step`] until it returns `None`. Only the current block and the silence after
/// the arrangement's end, which the file leaves out unless a sound follows it, are in memory.
/// Dropping it leaves nothing behind.
pub struct FreezeRender {
    renderer: Renderer,
    buffer: Vec<f32>,
    /// The samples the last step gave out.
    ready: Vec<f32>,
    /// Samples rendered and not given out: the silence so far past the arrangement's end.
    held: Vec<f32>,
    /// Frames of the chain's latency still to be cut from the start.
    latency: u64,
    /// Frames of the arrangement.
    length: u64,
    /// Frames at most: the arrangement and the longest tail.
    most: u64,
    /// Frames rendered.
    done: u64,
    /// Frames given out.
    given: u64,
    /// Frames in a row below [`TAIL_SILENCE`] at the end so far.
    quiet: u64,
    quiet_needed: u64,
}

impl FreezeRender {
    /// Builds the render of `track`'s chain before its fader. Allocates; call it off the audio
    /// thread. A track without a channel is refused ([`RenderError::UnknownSource`]).
    pub fn new(project: &Project, inputs: RenderInputs, sample_rate: u32, track: TrackId) -> Result<Self, RenderError> {
        let neutral = freeze_project(project, track);
        let mut renderer = Renderer::build(
            &neutral,
            inputs,
            sample_rate,
            RenderOptions { source: Some(track), ..RenderOptions::PLAYING },
        )?;
        renderer.set_offline(true);
        renderer.set_follow_loop(false);
        let rate = u64::from(sample_rate);
        let latency = u64::from(renderer.latency());
        // The renderer's length has the latency in it.
        let length = renderer.length().saturating_sub(latency);
        let most = length.saturating_add(rate.saturating_mul(u64::from(TAIL_MAX_SECONDS)));
        let seconds = most as f64 / rate.max(1) as f64;
        if seconds > MAX_RENDER_SECONDS {
            return Err(RenderError::TooLong { seconds });
        }
        Ok(Self {
            renderer,
            buffer: Vec::new(),
            ready: Vec::new(),
            held: Vec::new(),
            latency,
            length,
            most,
            done: 0,
            given: 0,
            quiet: 0,
            quiet_needed: rate.saturating_mul(u64::from(TAIL_QUIET_SECONDS)),
        })
    }

    /// Whether a track with no instrument plays its notes as sine tones (on until it is said), as
    /// the project's playing engine does.
    pub fn set_implicit_tones(&mut self, on: bool) {
        self.renderer.set_implicit_tones(on);
    }

    /// How many blocks a plug-in has missed so far: a render with any is not the chain's sound.
    pub fn plugin_misses(&self) -> u64 {
        self.renderer.plugin_misses()
    }

    /// Renders up to `block_frames` more frames and returns the interleaved stereo that comes next
    /// in the file, or `None` once the render is complete: past the arrangement's end with 2 s of
    /// silence, or at the longest tail. The samples may be none (silence past the end, held back
    /// until a sound follows it) or more than the block (that silence, then the sound). The file
    /// stops at the end of the arrangement or of the last sound, whichever is later.
    pub fn step(&mut self, block_frames: usize) -> Option<&[f32]> {
        if self.complete() {
            return None;
        }
        let block = block_frames.max(1);
        self.ready.clear();
        if self.latency > 0 {
            let frames = usize::try_from(self.latency.min(block as u64)).unwrap_or(block);
            self.buffer.resize(frames.saturating_mul(2), 0.0);
            self.buffer.fill(0.0);
            self.renderer.process(&mut self.buffer);
            self.latency = self.latency.saturating_sub(frames as u64);
            return Some(&self.ready);
        }
        let frames = usize::try_from((self.most - self.done).min(block as u64)).unwrap_or(block);
        self.buffer.resize(frames.saturating_mul(2), 0.0);
        self.buffer.fill(0.0);
        self.renderer.process(&mut self.buffer);
        for frame in self.buffer.as_chunks::<2>().0 {
            let loud = frame.iter().any(|s| s.abs() >= TAIL_SILENCE || !s.is_finite());
            self.quiet = if loud { 0 } else { self.quiet.saturating_add(1) };
        }
        self.done = self.done.saturating_add(frames as u64);
        self.held.extend_from_slice(&self.buffer);
        // In the file for certain: the arrangement, and past it all up to the last sound.
        let certain = self.done.saturating_sub(self.quiet).max(self.length.min(self.done));
        let next = usize::try_from(certain.saturating_sub(self.given)).unwrap_or(usize::MAX);
        let samples = next.saturating_mul(2).min(self.held.len());
        self.ready.extend(self.held.drain(..samples));
        self.given = self.given.max(certain);
        Some(&self.ready)
    }

    fn complete(&self) -> bool {
        self.done >= self.most || (self.done >= self.length && self.quiet >= self.quiet_needed)
    }

    /// How far the render is, from 0 to 1: the arrangement counts, the tail finishes it.
    pub fn progress(&self) -> f32 {
        if self.complete() || self.length == 0 {
            return 1.0;
        }
        (self.done.min(self.length) as f64 / self.length as f64) as f32
    }
}

/// The project a freeze renders, and the one its cache key is taken from
/// (`docs/spec/track-freeze.md` › The cache): `track` alone with its channel, and the tracks its
/// devices' keys listen to (and what plays into those), each playing into a neutral main channel
/// with no devices, so neither another track's latency nor a fader above it moves the render.
/// `track`'s own strip is neutral: volume 1, centered, not muted, its mixer lanes left out and off
/// the crossfader; no channel is soloed and nothing sends. Names, colors, markers, take lanes,
/// the launcher's clips and the controller mappings are left out, as nothing of them is heard
/// in the arrangement. Allocates.
pub fn freeze_project(project: &Project, track: TrackId) -> Project {
    let own = project.track(track).and_then(|t| t.channel);
    // The channels heard in the render: the track's own, every device key's source, and what
    // plays into either, until nothing more is added.
    let mut kept: Vec<ChannelId> = own.into_iter().collect();
    loop {
        let before = kept.len();
        let mut found: Vec<ChannelId> = Vec::new();
        for channel in project.channels.iter().filter(|c| kept.contains(&c.id)) {
            for (_, device) in walk_devices(&channel.devices) {
                found.extend(device.inputs.iter().map(|input| input.source.channel()));
            }
        }
        found.extend(project.channels.iter().filter(|c| c.output.is_some_and(|o| kept.contains(&o))).map(|c| c.id));
        for id in found {
            if !kept.contains(&id) {
                kept.push(id);
            }
        }
        if kept.len() == before {
            break;
        }
    }
    let master = project.channels.iter().find(|c| c.role == ChannelRole::Master).map(|c| c.id);
    kept.retain(|id| Some(*id) != master);

    let mut out = Project {
        transport: project.transport.clone(),
        crossfader: Crossfader(Crossfader::CENTER),
        ..Project::default()
    };
    out.transport.loop_enabled = false;
    out.transport.loop_range = None;
    out.tracks = project
        .tracks
        .iter()
        .filter(|t| t.channel.is_some_and(|c| kept.contains(&c)))
        .map(|t| Track {
            id: t.id,
            content: t.content,
            channel: t.channel,
            parent: t.parent.filter(|p| project.track(*p).and_then(|p| p.channel).is_some_and(|c| kept.contains(&c))),
            crossfade_assign: CrossfadeAssign::Off,
            ..Track::new(t.id, "")
        })
        .collect();
    let kept_tracks: Vec<TrackId> = out.tracks.iter().map(|t| t.id).collect();
    out.channels = project
        .channels
        .iter()
        .filter(|c| kept.contains(&c.id))
        .map(|c| {
            let mut channel = Channel {
                output: c.output.filter(|o| kept.contains(o)),
                sends: Vec::new(),
                solo: false,
                cue: false,
                ..c.clone()
            };
            channel.name.clear();
            if Some(c.id) == own {
                channel.volume = 1.0;
                channel.pan = 0.0;
                channel.mute = false;
                channel.automation.retain(|lane| !MIXER_PARAMS.contains(&lane.param.as_str()));
            }
            channel
        })
        .collect();
    if let Some(id) = master {
        out.channels.push(Channel { role: ChannelRole::Master, ..Channel::new(id, "") });
    }
    out.modulations = project
        .modulations
        .iter()
        .filter(|m| {
            project.channels.iter().any(|c| {
                kept.contains(&c.id)
                    && walk_devices(&c.devices).into_iter().any(|(_, d)| d.id == m.source)
                    && walk_devices(&c.devices).into_iter().any(|(_, d)| d.id == m.target)
            })
        })
        .cloned()
        .collect();
    out.arrangement.lanes = project
        .arrangement
        .lanes
        .iter()
        // A clip on another track's lane can play on this one (`ContentLane::target`).
        .filter_map(|lane| {
            let own = lane.track.filter(|t| kept_tracks.contains(t));
            let plays_here = |clip: &suhina_model::Clip| {
                let lanes = project.content(clip.content).into_iter().flat_map(|c| c.lanes.iter());
                lanes.filter_map(|l| l.target).any(|t| kept_tracks.contains(&t))
            };
            (own.is_some() || lane.clips.iter().any(plays_here)).then(|| {
                let mut lane = ArrangementLane { name: String::new(), track: own, ..lane.clone() };
                if own.is_none() {
                    lane.clips.retain(plays_here);
                }
                lane
            })
        })
        .collect();
    let used: Vec<ContentId> =
        out.arrangement.lanes.iter().flat_map(|lane| lane.clips.iter().map(|clip| clip.content)).collect();
    out.contents = project
        .contents
        .iter()
        .filter(|c| used.contains(&c.id))
        .map(|c| {
            let mut content = ClipContent { name: String::new(), ..c.clone() };
            if content.lanes.iter().any(|l| l.target.is_some_and(|t| !kept_tracks.contains(&t))) {
                content.lanes =
                    c.lanes.iter().filter(|l| l.target.is_none_or(|t| kept_tracks.contains(&t))).cloned().collect();
            }
            content
        })
        .collect();
    // Above the ids kept, as a project's is, and not the project's own: that one moves with every
    // object made on another track.
    let used = out.max_object_id();
    out.next_id = if used == 0 { 0 } else { used.saturating_add(1) };
    out
}

#[cfg(test)]
#[path = "freeze_tests.rs"]
mod tests;
