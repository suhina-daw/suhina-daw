// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Read the same block at several mixer outputs, or route a selection through one
//! isolated mix. Selection and compensation are prepared off the render thread.

use crate::{Chain, Delay, Graph, MAX_BLOCK, Project, RenderError, RenderInputs, RenderOptions, Renderer, TrackId};
use suhina_model::ChannelRole;

/// One offline traversal of the arrangement, for one or more files.
#[derive(Clone, Copy, Debug)]
pub enum ExportMode<'a> {
    /// Main and these direct, post-fader outputs. An empty slice renders only Main.
    Shared(&'a [TrackId]),
    /// A separate pass. The block returned by [`Renderer::process`] is this mix.
    Mix {
        /// Strips to sum, including inputs to any selected bus or return.
        tracks: &'a [TrackId],
        /// Follow primary outputs and bus sends, processing common buses once.
        routed: bool,
        /// Also follow sends to effects returns.
        returns: bool,
        /// Run the sum through Main's devices and fader.
        main_fx: bool,
    },
}

impl Renderer {
    /// A forward-only renderer on the offline worker pool. The caller skips
    /// [`Renderer::latency`] frames from every output, including Main.
    pub fn for_export(
        project: &Project,
        inputs: RenderInputs,
        sample_rate: u32,
        mode: ExportMode<'_>,
    ) -> Result<Self, RenderError> {
        let mut renderer = Self::build_with_outputs(project, inputs, sample_rate, RenderOptions::PLAYING, Some(mode))?;
        renderer.set_follow_loop(false);
        Ok(renderer)
    }

    /// The last block at a requested [`ExportMode::Shared`] strip, interleaved stereo
    /// on Main's sample clock. Process at most [`crate::MAX_BLOCK_FRAMES`] at a time,
    /// since longer calls leave only the last internal block.
    pub fn export_tap(&self, track: TrackId) -> Option<&[f32]> {
        let outputs = self.export.as_ref().filter(|o| o.stage == Stage::Shared)?;
        let tap = outputs.taps.iter().find(|t| t.track == track)?;
        tap.block.get(..outputs.samples)
    }

    /// Before the first block, end arrangement input at this exclusive frame. Notes
    /// release there, clips stop and the renderer continues processing devices and
    /// draining delay lines. For a decay render, use live devices in place of frozen
    /// audio whose effect tails and later notes cannot be separated.
    pub fn set_export_end(&mut self, frame: u64) {
        self.export_end = frame;
        let notes = &mut self.graph.events;
        notes.truncate(notes.partition_point(|event| event.start < frame));
        for note in notes {
            note.end = note.end.min(frame);
        }
    }
}

/// Additional compensation storage and one block per tap. Independent of song length.
const MAX_TAP_FRAMES: usize = 256 * 1024 * 1024 / size_of::<[f32; 2]>();

struct Tap {
    track: TrackId,
    chain: usize,
    delay: Delay,
    block: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Shared,
    BeforeMain,
    BypassMain,
}

pub(crate) struct Outputs {
    stage: Stage,
    taps: Vec<Tap>,
    samples: usize,
}

impl Outputs {
    pub(crate) fn new(project: &Project, graph: &mut Graph, mode: ExportMode<'_>) -> Result<Self, RenderError> {
        let tracks = match mode {
            ExportMode::Shared(tracks) | ExportMode::Mix { tracks, .. } => tracks,
        };
        let mut selected = vec![false; graph.chains.len()];
        for &track in tracks {
            let Some((_, select)) = graph
                .chains
                .iter()
                .zip(&mut selected)
                .find(|(chain, _)| chain.track == track && track != TrackId::MAIN)
            else {
                return Err(RenderError::UnknownSource(track));
            };
            *select = true;
        }

        let (stage, latency) = match mode {
            ExportMode::Shared(_) => (Stage::Shared, graph.latency),
            ExportMode::Mix { routed, returns, main_fx, .. } => {
                isolate(project, graph, &mut selected, routed, returns);
                match graph.chains.iter().find(|chain| chain.track == TrackId::MAIN) {
                    Some(main) if main_fx => (Stage::BeforeMain, main.input_latency),
                    _ => (Stage::BypassMain, graph.latency),
                }
            }
        };

        // A chain's staged signal already waits for its immediate bus. Its tap
        // waits only the rest of the way, without touching that bus's input.
        let mut taps = Vec::new();
        let mut remaining = MAX_TAP_FRAMES;
        for (index, (chain, take)) in graph.chains.iter().zip(selected).enumerate() {
            if !take {
                continue;
            }
            let at = chain.input_latency.saturating_add(chain.latency) as usize + chain.delay.frames();
            let delay = (latency as usize).saturating_sub(at);
            remaining = remaining.checked_sub(MAX_BLOCK + delay).ok_or(RenderError::ExportTapLimit)?;
            taps.push(Tap {
                track: chain.track,
                chain: index,
                delay: Delay::new(delay),
                block: vec![0.0; MAX_BLOCK * 2],
            });
        }
        Ok(Self { stage, taps, samples: 0 })
    }

    pub(crate) fn isolated(&self) -> bool {
        self.stage != Stage::Shared
    }

    pub(crate) fn bypass_main(&self) -> bool {
        self.stage == Stage::BypassMain
    }

    pub(crate) fn begin(&mut self) {
        self.samples = 0;
    }

    /// Called once all feeders have returned from the workers. Keep the chain order
    /// used by the mixer, independent of selection order or which worker finished first.
    pub(crate) fn read(&mut self, chains: &[Chain], out: &mut [f32]) {
        // The exclusive cutoff can split one caller block in two. Return the
        // complete block, with the decay immediately after the final input.
        let count = out.len().min(MAX_BLOCK * 2);
        if self.samples + count > MAX_BLOCK * 2 {
            self.begin();
        }
        let start = self.samples;
        self.samples += count;
        let isolated = self.isolated();
        if isolated {
            out.fill(0.0);
        }
        for tap in &mut self.taps {
            let Some(block) = tap.block.get_mut(start..self.samples) else { continue };
            let Some(post) = chains.get(tap.chain).and_then(|chain| chain.staged.post.get(..count)) else {
                block.fill(0.0);
                continue;
            };
            block.copy_from_slice(post);
            tap.delay.run(block);
            if isolated {
                for (sum, sample) in out.iter_mut().zip(block) {
                    *sum += *sample;
                }
            }
        }
    }
}

/// Chains are ordered before their outputs and sends. Walk backwards to include
/// the sources of a selected bus, then forwards to put only that material through
/// shared downstream buses and returns. This walk never follows a detector input.
fn isolate(project: &Project, graph: &mut Graph, selected: &mut [bool], routed: bool, returns: bool) {
    let chains = &mut graph.chains;
    let effects: Vec<_> = chains
        .iter()
        .map(|chain| project.channel_of_track(chain.track).is_some_and(|c| c.role == ChannelRole::Effect))
        .collect();
    let effect = |i: usize| effects.get(i) == Some(&true);
    let mut upstream = selected.to_vec();
    let mut dry = selected.to_vec();
    for (i, chain) in chains.iter().enumerate().rev() {
        // A selected return needs all its sends, including any previous returns.
        // Those senders are inputs to the wet sound, not additional dry stems.
        for to in chain.target.into_iter().chain(chain.sends.iter().map(|s| s.target)) {
            if upstream.get(to) == Some(&true)
                && (!effect(i) || effect(to))
                && let Some(input) = upstream.get_mut(i)
            {
                *input = true;
            }
            if dry.get(to) == Some(&true)
                && !effect(to)
                && !effect(i)
                && let Some(input) = dry.get_mut(i)
            {
                *input = true;
            }
        }
    }

    let mut through = selected.to_vec();
    for (i, chain) in chains.iter().enumerate() {
        let output = through.get(i) == Some(&true);
        if !output && dry.get(i) != Some(&true) {
            continue;
        }
        if routed
            && output
            && let Some(target) = chain.target.and_then(|to| through.get_mut(to))
        {
            *target = true;
        }
        for send in &chain.sends {
            let follow = if effect(send.target) { returns } else { routed };
            if follow && let Some(target) = through.get_mut(send.target) {
                *target = true;
            }
        }
    }

    // A selected child already heard through a selected parent contributes once.
    // In direct mode, take the wet return itself unless it flows into that sum.
    let included: Vec<_> = upstream.iter().zip(&through).map(|(&input, &output)| input || output).collect();
    for (i, (chain, take)) in chains.iter().zip(selected).enumerate() {
        let in_sum = chain.target.is_some_and(|to| through.get(to) == Some(&true) || dry.get(to) == Some(&true));
        *take = through.get(i) == Some(&true) && !in_sum;
    }

    // A downstream bus may carry clips of its own. Preserve the project's full
    // duration and automation but admit only selected material to that bus.
    let keep = |bus: u32| {
        let Some(i) = (bus as usize).checked_sub(1) else { return false };
        included.get(i) != Some(&true) || upstream.get(i) == Some(&true)
    };
    graph.events.retain(|e| keep(e.bus));
    graph.audio_events.retain(|e| keep(e.bus));
    graph.hosted.retain(|e| keep(e.bus));
    // A stretch voice and its event share an index, so keep the event in place.
    for event in graph.stretch_events.iter_mut().filter(|e| !keep(e.bus)) {
        event.gain_left = 0.0;
        event.gain_right = 0.0;
    }

    // Cut only audio edges entering the isolated mix from outside. Other paths
    // continue running for their keys, including groups used as key sources.
    for (i, chain) in chains.iter_mut().enumerate() {
        if dry.get(i) != Some(&true) && through.get(i) != Some(&true) {
            let allowed = |to: usize| {
                included.get(to) != Some(&true) || (upstream.get(i) == Some(&true) && upstream.get(to) == Some(&true))
            };
            chain.target = chain.target.filter(|&to| allowed(to));
            chain.sends.retain(|send| allowed(send.target));
        }
    }
    crate::sends::plan_turns(chains);
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
