// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Running audio through a plug-in offline, as fast as it goes: the same host process and
//! link as playback, but each block waits for the plug-in instead of a real-time deadline.

use std::time::Duration;

use suhina_ipc::Outcome;

use crate::{Event, Health, Launch, Plugin, PluginError, SavedState};

/// Frames per block offline.
pub const BLOCK_FRAMES: u32 = 512;
/// How long one block may take offline before the plug-in counts as stuck.
pub const BLOCK_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest latency a render runs through, in seconds, as for a project's render: a plug-in
/// reporting more is refused, so a hostile report cannot size the render's buffers.
pub const MAX_LATENCY_SECONDS: f64 = 2.0;
/// The longest render, in seconds, latency and tail included, as for a project's render: a longer
/// one is refused before its buffer is sized.
pub const MAX_RENDER_SECONDS: f64 = 60.0 * 60.0;
/// The most bytes a render's samples take, as for a project's export.
pub const MAX_RENDER_BYTES: usize = 2 * 1024 * 1024 * 1024;

/// What an offline run gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    /// Interleaved stereo: the input's length plus the tail, lined up with the input (the
    /// plug-in's latency taken out).
    pub samples: Vec<f32>,
    /// The latency the plug-in reported, in frames.
    pub latency: u32,
    /// Why the plug-in did not take the state it was given, if it did not; it ran with its own
    /// default settings then.
    pub state_refused: Option<String>,
}

/// A render's settled latency and checked frame counts, made before anything is allocated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderPlan {
    latency: u32,
    input_frames: usize,
    wanted: usize,
    total: usize,
    block: usize,
}

impl RenderPlan {
    /// The latency the render takes out from its start, in frames.
    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// How many frames the render runs, latency included.
    pub fn total_frames(&self) -> usize {
        self.total
    }
}

/// Runs interleaved stereo `input` through the plug-in `launch` names, then `tail_frames` of
/// silence so effects ring out. `launch.channels` and `launch.max_frames` are set here.
pub fn render(launch: Launch, input: &[f32], tail_frames: usize) -> Result<Rendered, PluginError> {
    render_with_state(launch, None, input, tail_frames)
}

/// [`render`] with the plug-in set to `state` first, as a project saved it. A plug-in that
/// refuses the state still runs, with its defaults, and [`Rendered::state_refused`] says why.
pub fn render_with_state(
    launch: Launch,
    state: Option<SavedState>,
    input: &[f32],
    tail_frames: usize,
) -> Result<Rendered, PluginError> {
    render_with_events(launch, state, input, &[], tail_frames)
}

/// [`render_with_state`] with notes and controllers for an instrument: `events`, sorted by
/// frame, each frame counted from the start of `input`.
pub fn render_with_events(
    mut launch: Launch,
    state: Option<SavedState>,
    input: &[f32],
    events: &[Event],
    tail_frames: usize,
) -> Result<Rendered, PluginError> {
    launch.channels = 2;
    launch.max_frames = BLOCK_FRAMES;
    let (mut plugin, mut audio) = Plugin::start(launch)?;
    let mut state_refused = None;
    if let Some(state) = state {
        match plugin.load_state(state) {
            Ok(()) => {}
            Err(PluginError::Host(why)) => state_refused = Some(why),
            Err(other) => return Err(other),
        }
    }
    let rendered = render_started(&mut plugin, &mut audio, input, events, tail_frames)?;
    drop(plugin);
    Ok(Rendered { state_refused, ..rendered })
}

/// [`render_with_events`] through a plug-in already started (as a project's offline render
/// starts it) and given its state, in blocks of [`BLOCK_FRAMES`] (its `max_frames` must be at
/// least that). [`Rendered::state_refused`] is `None`: the caller gave the state.
pub fn render_started(
    plugin: &mut Plugin,
    audio: &mut crate::PluginAudio,
    input: &[f32],
    events: &[Event],
    tail_frames: usize,
) -> Result<Rendered, PluginError> {
    render_with_progress(plugin, audio, input, events, tail_frames, BLOCK_FRAMES, |_| {})
}

/// As render_started, with the caller's transport block size and completed frames.
pub fn render_with_progress(
    plugin: &mut Plugin,
    audio: &mut crate::PluginAudio,
    input: &[f32],
    events: &[Event],
    tail_frames: usize,
    block_frames: u32,
    mut progress: impl FnMut(u8),
) -> Result<Rendered, PluginError> {
    let plan = plan_render(plugin, input.len() / 2, tail_frames, block_frames)?;
    render_cancellable(plugin, audio, input, events, plan, |n| {
        progress(n);
        true
    })
}

/// Settles the plug-in's latency once and checks that a render of `input_frames` plus
/// `tail_frames` fits its limits, before any buffer is sized. Refuses with an error when the
/// host cannot confirm the latency.
pub fn plan_render(
    plugin: &mut Plugin,
    input_frames: usize,
    tail_frames: usize,
    block_frames: u32,
) -> Result<RenderPlan, PluginError> {
    plan_render_while(plugin, input_frames, tail_frames, block_frames, || false)
}

/// [`plan_render`], giving up while `cancelled` holds, without waiting for the host's timeout.
pub fn plan_render_while(
    plugin: &mut Plugin,
    input_frames: usize,
    tail_frames: usize,
    block_frames: u32,
    mut cancelled: impl FnMut() -> bool,
) -> Result<RenderPlan, PluginError> {
    validate_block(plugin, block_frames)?;
    let settled = plugin.settle_latency_while(&mut cancelled);
    if cancelled() {
        return Err(PluginError::Protocol("offline render cancelled".into()));
    }
    let Some(latency) = settled else {
        return Err(PluginError::Host("the plug-in's latency could not be confirmed".into()));
    };
    plan_latency(plugin, latency, input_frames, tail_frames, block_frames)
}

fn validate_block(plugin: &Plugin, block_frames: u32) -> Result<(), PluginError> {
    if block_frames == 0 || block_frames > plugin.launch.max_frames {
        return Err(PluginError::Protocol("invalid offline block size".into()));
    }
    Ok(())
}

fn plan_latency(
    plugin: &Plugin,
    latency: u32,
    input_frames: usize,
    tail_frames: usize,
    block_frames: u32,
) -> Result<RenderPlan, PluginError> {
    // A sample rate that is no number gives a limit of 0 frames.
    let limit = (MAX_LATENCY_SECONDS * plugin.launch.sample_rate) as u64;
    if u64::from(latency) > limit {
        return Err(PluginError::Host(format!(
            "the plug-in reports a latency of {latency} frames; the limit is {limit} frames ({MAX_LATENCY_SECONDS} seconds)"
        )));
    }
    let wanted = input_frames.saturating_add(tail_frames);
    // Run long enough that the delayed output covers what is wanted.
    let total = wanted.saturating_add(latency as usize);
    let most = (MAX_RENDER_SECONDS * plugin.launch.sample_rate) as usize;
    if total > most {
        return Err(PluginError::Host(format!(
            "the render would be {total} frames; the limit is {most} frames ({MAX_RENDER_SECONDS} seconds)"
        )));
    }
    let block = block_frames as usize;
    let capacity = total.saturating_add(block).saturating_mul(2);
    if capacity.saturating_mul(size_of::<f32>()) > MAX_RENDER_BYTES {
        return Err(PluginError::Host(format!(
            "the render would take more than {} GiB of samples",
            MAX_RENDER_BYTES >> 30
        )));
    }
    Ok(RenderPlan { latency, input_frames, wanted, total, block })
}

/// Returns false from the callback to discard the incomplete output. `plan` carries the
/// latency settled and checked with [`plan_render`] or [`plan_render_while`]; the render uses
/// that same latency for its frame count, event span and skip, and does not settle it again.
pub fn render_cancellable(
    plugin: &mut Plugin,
    audio: &mut crate::PluginAudio,
    input: &[f32],
    events: &[Event],
    plan: RenderPlan,
    mut progress: impl FnMut(u8) -> bool,
) -> Result<Rendered, PluginError> {
    if plan.input_frames != input.len() / 2 {
        return Err(PluginError::Protocol("offline input does not match the render plan".into()));
    }
    let RenderPlan { latency, wanted, total, block, .. } = plan;
    // A link started as a project's plug-ins are carries a key (silence here) in its third and
    // fourth channels: the stereo sound goes in the first two, and comes back from them.
    let channels = (audio.channels() as usize).max(2);
    let capacity = total.saturating_add(block).saturating_mul(2);
    let mut output = Vec::with_capacity(capacity);
    let mut chunk_in = vec![0.0f32; block * 2];
    let mut chunk_out = vec![0.0f32; block * 2];
    let mut link_in = vec![0.0f32; block * channels];
    let mut link_out = vec![0.0f32; block * channels];
    let mut frame = 0;
    let mut next_event = 0;
    let mut block_events: Vec<Event> = Vec::with_capacity(crate::MAX_EVENTS);
    while frame < total {
        let frames = block.min(total - frame);
        let samples = frames * 2;
        chunk_in.fill(0.0);
        let from = (frame * 2).min(input.len());
        let to = ((frame + frames) * 2).min(input.len());
        if let (Some(source), Some(target)) = (input.get(from..to), chunk_in.get_mut(..to - from)) {
            target.copy_from_slice(source);
        }
        let (Some(block_in), Some(block_out)) = (chunk_in.get(..samples), chunk_out.get_mut(..samples)) else {
            break;
        };
        // The events in this block, their frames counted from its start.
        block_events.clear();
        let end = (frame + frames) as u64;
        while let Some(event) = events.get(next_event).filter(|e| u64::from(e.frame) < end) {
            block_events.push(Event { frame: (u64::from(event.frame).saturating_sub(frame as u64)) as u32, ..*event });
            next_event += 1;
        }
        let outcome = if channels == 2 {
            audio.process_with_events(block_in, &block_events, block_out, BLOCK_TIMEOUT)
        } else {
            let (Some(wide_in), Some(wide_out)) =
                (link_in.get_mut(..frames * channels), link_out.get_mut(..frames * channels))
            else {
                break;
            };
            wide_in.fill(0.0);
            for (to, from) in wide_in.chunks_exact_mut(channels).zip(block_in.as_chunks::<2>().0) {
                to.iter_mut().zip(from).for_each(|(t, f)| *t = *f);
            }
            let outcome = audio.process_with_events(wide_in, &block_events, wide_out, BLOCK_TIMEOUT);
            for (to, from) in block_out.as_chunks_mut::<2>().0.iter_mut().zip(wide_out.chunks_exact(channels)) {
                to.iter_mut().zip(from).for_each(|(t, f)| *t = *f);
            }
            outcome
        };
        match outcome {
            Outcome::Done => output.extend_from_slice(block_out),
            // A host that died with the block (a plug-in that crashed) is told apart from one
            // that is stuck in it.
            Outcome::Missed | Outcome::Busy if plugin.health() == Health::Crashed => {
                return Err(PluginError::Protocol("the plug-in crashed while running a block offline".into()));
            }
            Outcome::Missed | Outcome::Busy => {
                return Err(PluginError::Timeout("a block offline (the plug-in stopped answering)"));
            }
        }
        frame += frames;
        if !progress((frame.saturating_mul(100) / total) as u8) {
            return Err(PluginError::Protocol("offline render cancelled".into()));
        }
    }
    let skip = (latency as usize * 2).min(output.len());
    let mut samples = output.split_off(skip);
    samples.truncate(wanted * 2);
    samples.resize(wanted * 2, 0.0);
    Ok(Rendered { samples, latency, state_refused: None })
}
