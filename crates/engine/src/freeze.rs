// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A track's chain before its fader rendered offline, for freezing it
//! (`docs/spec/track-freeze.md` › The render). The node render of the export
//! (`render_offline_from` with a source) with the node's own fader, pan, mute and solo neutral and
//! its mixer lanes left out, so what is in the file is the clips through the devices and nothing
//! of the mixer strip: the strip stays live on a frozen track. The same renderer as playback
//! (AGENTS.md rule 4), followed past the arrangement's end until the tail has died away.

use suhina_model::automation::MIXER_PARAMS;
use suhina_model::{CrossfadeAssign, Project, TrackId};

use crate::{MAX_RENDER_SECONDS, RenderError, RenderInputs, RenderOptions, Renderer};

/// Below this level (−96 dBFS) a frame counts as silent for the tail.
pub(crate) const TAIL_SILENCE: f32 = 1.584_893_2e-5;
/// Seconds of silence that end the tail.
pub(crate) const TAIL_QUIET_SECONDS: u32 = 2;
/// The longest tail rendered after the arrangement's end, in seconds.
pub(crate) const TAIL_MAX_SECONDS: u32 = 30;

/// Renders `track`'s chain before its fader into interleaved stereo, `block_frames` at a time:
/// the whole arrangement, then on until the output has stayed below −96 dBFS for 2 s, at most
/// 30 s past the end. Latency compensation is the node render's, so the file lines up with the
/// live chain. A track without a channel is refused ([`RenderError::UnknownSource`]).
pub fn render_before_fader(
    project: &Project,
    inputs: RenderInputs,
    sample_rate: u32,
    block_frames: usize,
    track: TrackId,
) -> Result<Vec<f32>, RenderError> {
    let mut render = FreezeRender::new(project, inputs, sample_rate, track)?;
    while render.step(block_frames) {}
    Ok(render.finish())
}

/// The freeze render as a job taken a block at a time, so a caller can show its progress and
/// stop it between blocks: [`FreezeRender::step`] until it returns `false`, then
/// [`FreezeRender::finish`]. Dropping it leaves nothing behind.
pub struct FreezeRender {
    renderer: Renderer,
    out: Vec<f32>,
    buffer: Vec<f32>,
    /// Frames of the arrangement.
    length: u64,
    /// Frames at most: the arrangement and the longest tail.
    most: u64,
    done: u64,
    /// Frames in a row below [`TAIL_SILENCE`] at the end so far.
    quiet: u64,
    quiet_needed: u64,
}

impl FreezeRender {
    /// Builds the render of `track`'s chain before its fader. Allocates; call it off the audio
    /// thread. A track without a channel is refused ([`RenderError::UnknownSource`]).
    pub fn new(project: &Project, inputs: RenderInputs, sample_rate: u32, track: TrackId) -> Result<Self, RenderError> {
        let neutral = before_fader(project, track);
        let mut renderer = Renderer::build(
            &neutral,
            inputs,
            sample_rate,
            RenderOptions { source: Some(track), ..RenderOptions::PLAYING },
        )?;
        renderer.set_offline(true);
        renderer.set_follow_loop(false);
        let rate = u64::from(sample_rate);
        let length = renderer.length();
        let most = length.saturating_add(rate.saturating_mul(u64::from(TAIL_MAX_SECONDS)));
        let seconds = most as f64 / rate.max(1) as f64;
        if seconds > MAX_RENDER_SECONDS {
            return Err(RenderError::TooLong { seconds });
        }
        Ok(Self {
            renderer,
            out: Vec::new(),
            buffer: Vec::new(),
            length,
            most,
            done: 0,
            quiet: 0,
            quiet_needed: rate.saturating_mul(u64::from(TAIL_QUIET_SECONDS)),
        })
    }

    /// Renders up to `block_frames` more frames; `false` once the render is complete: past the
    /// arrangement's end with 2 s of silence, or at the longest tail.
    pub fn step(&mut self, block_frames: usize) -> bool {
        if self.complete() {
            return false;
        }
        let block = block_frames.max(1);
        let frames = usize::try_from((self.most - self.done).min(block as u64)).unwrap_or(block);
        self.buffer.resize(frames.saturating_mul(2), 0.0);
        self.buffer.fill(0.0);
        self.renderer.process(&mut self.buffer);
        self.out.extend_from_slice(&self.buffer);
        for frame in self.buffer.as_chunks::<2>().0 {
            let loud = frame.iter().any(|s| s.abs() >= TAIL_SILENCE || !s.is_finite());
            self.quiet = if loud { 0 } else { self.quiet.saturating_add(1) };
        }
        self.done = self.done.saturating_add(frames as u64);
        !self.complete()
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

    /// The rendered interleaved stereo. The tail's silent end is not kept: the file stops at the
    /// end of the arrangement or of the last sound, whichever is later.
    pub fn finish(mut self) -> Vec<f32> {
        let frames = self.out.len() / 2;
        let end = frames.saturating_sub(usize::try_from(self.quiet).unwrap_or(0));
        let keep = end.max(usize::try_from(self.length).unwrap_or(usize::MAX)).min(frames);
        self.out.truncate(keep.saturating_mul(2));
        self.out
    }
}

/// `project` with `track`'s own mixer strip neutral: volume 1, centered, not muted, its mixer
/// lanes left out and off the crossfader, and no channel soloed, so another track's solo does
/// not silence it. Its devices, their lanes and every channel under it are unchanged. Allocates.
fn before_fader(project: &Project, track: TrackId) -> Project {
    let mut out = project.clone();
    for channel in &mut out.channels {
        channel.solo = false;
    }
    let own = out.track(track).and_then(|t| t.channel);
    if let Some(t) = out.tracks.iter_mut().find(|t| t.id == track) {
        t.crossfade_assign = CrossfadeAssign::Off;
    }
    if let Some(channel) = own.and_then(|id| out.channel_mut(id)) {
        channel.volume = 1.0;
        channel.pan = 0.0;
        channel.mute = false;
        channel.automation.retain(|lane| !MIXER_PARAMS.contains(&lane.param.as_str()));
    }
    out
}

#[cfg(test)]
#[path = "freeze_tests.rs"]
mod tests;
