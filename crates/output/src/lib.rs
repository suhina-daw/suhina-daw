// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The audio device: lists the system's hosts and output devices and plays an engine
//! [`Renderer`] on the one chosen ([`OutputChoice`]), or on the default output.
//!
//! The renderer is built on the audio owner's thread and then moved to a render thread of its
//! own, which runs it ahead of the device in blocks of the chosen buffer size (see
//! [`engine_block`]) into a lock-free ring ([`rtrb`]); the device's callback only copies from
//! the ring, converts samples and sets atomics: no allocation, locks or I/O on either thread
//! (AGENTS.md rule 3). The plug-ins of a block get the time the frames queued before it play,
//! counting complete device periods less a margin (ADR 0006), so a return's plug-ins, which run after the
//! tracks that send to them, are not left a fraction of a block. The ring keeps four blocks
//! ahead, or a device buffer and a block when the device asks for more at once; while a track
//! is armed to play a MIDI controller, one block or a device buffer, so a key sounds sooner
//! (ADR 0017). Launcher
//! commands reach the renderer through its lock-free command queue, and stretched clips are
//! rendered ahead on a worker thread of their own (ADR 0003).
//!
//! The ring carries four samples a frame: the main output's left and right, then the cue's
//! (the engine's cue bus, [`Renderer::process_with_cue`]). The device's callback writes the
//! main pair to channels 1 and 2 and, when the chosen cue pair is on the device
//! ([`OutputChoice::cue_pair`]), the cue to that pair; otherwise the cue plays with the main
//! output (the engine adds the preview there) and is not written.
//!
//! Hosts are cpal's (WASAPI shared on Windows, ASIO with the `asio` feature, ALSA, JACK,
//! CoreAudio), and WASAPI exclusive mode through the `wasapi` crate. A stream is opened and
//! closed on the audio owner's thread, never on the render or device thread. The buffer size
//! chosen is fitted to what the device declares ([`devices`]) and a driver is never asked for a
//! size outside the range it reports; where the device's own buffer is not ours to set (WASAPI
//! shared mode, where Windows plays the period it gives the device) the number is the engine's
//! block alone, and `audio.info` reports the device's measured buffer next to it.
//!
//! In detail: The audio device: lists the hosts and their output devices (`devices`: cpal's WASAPI,
//! ASIO with the `asio` feature, ALSA, JACK, CoreAudio; sample rates and the buffer sizes the
//! driver allows, and a driver is never asked for a size outside the range it declared: a range
//! holding no size the engine renders in leaves the driver its own buffer size, with a notice) and
//! plays a `Renderer` on the output an `OutputChoice` names, or the default one, falling back with
//! a notice when it is gone. The engine renders ahead on a real-time render thread in blocks of the
//! chosen buffer size (64 … 4096 frames, 1024 when none is chosen) into a lock-free ring the
//! device's callback reads, four blocks ahead, or one while a track is armed (ADR 0017), four
//! samples a frame: the main pair, written to outputs 1 and 2, and the cue, written to the cue pair
//! the choice names when the device has it (cue spec (`docs/spec/cue-output.md`)). Where the
//! device's own buffer is not Suhina's to set (WASAPI shared mode, which plays the period Windows
//! gives the device) that size is the engine's block alone, and `audio.info` reports the device's
//! measured buffer next to it. WASAPI exclusive mode goes through the `wasapi` crate (`exclusive`),
//! since cpal opens WASAPI shared only. The input device chosen is opened beside it on the same
//! host (`input`, ADR 0017). `open_chosen` gives a `Player` whose stream lives on its own thread;
//! `DeviceOutput` is the session's `AudioSystem`. The only code that opens an audio device.

pub mod devices;
#[cfg(windows)]
mod exclusive;
mod input;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use suhina_engine::{RenderInputs, RenderOptions};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use suhina_engine::model::Project;
use suhina_engine::{AudioPool, Controller, LaunchCommand, Plugins, Renderer};
pub use suhina_realtime::Priority;
use suhina_realtime::RealTime;
use suhina_session::Player;
use suhina_session::audio::{
    AudioSystem, HostInfo, LiveOutput, MAX_BUFFER_FRAMES, MIN_BUFFER_FRAMES, Opened, OutputChoice, OutputInfo,
};

/// Samples per frame in the ring: the main output's left and right, then the cue's.
pub(crate) const RING_CHANNELS: usize = 4;

/// Frames the engine renders per block when no buffer size is chosen.
pub const ENGINE_BLOCK: usize = 1024;
/// Blocks the ring keeps ahead of the device: the latency from the engine to the device is up
/// to this many blocks (more when the device takes more than a block at once).
const RING_BLOCKS: usize = 4;
/// Blocks the ring keeps ahead while a track is armed (ADR 0017): a key pressed waits for a
/// shallow queue, and the render thread has one device buffer's time to fill the next.
const LIVE_RING_BLOCKS: usize = 1;
/// The largest device buffer the ring makes room for, in frames.
const MAX_DEVICE_FRAMES: usize = 8192;
/// How long the render thread waits when the ring is full before looking again.
const RENDER_WAIT: Duration = Duration::from_millis(1);
/// How long closing a stream may take before its plug-ins are given up.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
/// How long starting a stream waits for the render thread to say what priority it got: longer
/// than asking rtkit may take ([`suhina_realtime`]). The thread plays on whatever it got.
const PRIORITY_WAIT: Duration = Duration::from_secs(3);

/// Whether an ASIO stream is open: only one ASIO driver can be loaded, so listing ASIO devices
/// meanwhile shows the ones listed before.
static ASIO_OPEN: AtomicBool = AtomicBool::new(false);

/// Whether the user has been told that the render thread could not have real-time priority:
/// once per process, not at every stream.
static PRIORITY_TOLD: AtomicBool = AtomicBool::new(false);

/// The device's end of the ring.
pub(crate) type Ring = rtrb::Consumer<f32>;

mod transition;

/// State the audio callback shares with the main thread.
#[derive(Default)]
pub struct Progress {
    transition: transition::Control,
    frames: AtomicU64,
    underruns: AtomicU64,
    stream_error: AtomicBool,
    /// Why the device reported its error ([`Failure`] as a number; 0 before one).
    failure: AtomicU8,
    /// Frames the device asked for in its last callback.
    callback_frames: AtomicUsize,
    /// The last measured latency, engine to speaker, in microseconds.
    latency_us: AtomicU64,
    /// The render thread keeps the shallower queue of live playing (a track is armed).
    live: AtomicBool,
    /// The input device's own latency, measured in its callback, in frames: from the last frame
    /// of a buffer being captured to the buffer reaching the ring.
    input_latency: AtomicUsize,
    /// Frames the engine renders per block, set when the render thread starts.
    block: AtomicUsize,
    /// The render thread, woken when the device has taken from the ring.
    render: std::sync::OnceLock<std::thread::Thread>,
    /// An input on the output's ASIO driver wakes the render thread instead of the output
    /// ([`Progress::input_wakes_render`]).
    input_wakes: AtomicBool,
    /// The output took from the ring in this driver cycle and the input's frames of it are not
    /// in yet ([`Progress::input_due`]).
    input_due: AtomicBool,
    output_cycles: AtomicU64,
    input_callbacks: AtomicU64,
    rendered_blocks: AtomicU64,
    max_cycle_blocks: AtomicU64,
    extra_cycle_blocks: AtomicU64,
    input_timeouts: AtomicU64,
    input_diagnostics: std::sync::OnceLock<Arc<suhina_engine::InputDiagnostics>>,
    /// When the device last took from the ring: a block's plug-ins may use what is left until
    /// its next take (#1494).
    last_take: LastTake,
}

/// An instant one thread writes and another reads without a lock: nanoseconds after the moment
/// it was made, plus one, so that 0 means never. Never allocates.
pub(crate) struct LastTake {
    epoch: Instant,
    nanos: AtomicU64,
}

impl Default for LastTake {
    fn default() -> Self {
        Self { epoch: Instant::now(), nanos: AtomicU64::new(0) }
    }
}

impl LastTake {
    pub(crate) fn mark(&self, at: Instant) {
        let since = u64::try_from(at.saturating_duration_since(self.epoch).as_nanos()).unwrap_or(u64::MAX - 1);
        self.nanos.store(since.saturating_add(1), Ordering::Release);
    }

    pub(crate) fn get(&self) -> Option<Instant> {
        let nanos = self.nanos.load(Ordering::Acquire).checked_sub(1)?;
        self.epoch.checked_add(Duration::from_nanos(nanos))
    }
}

impl Progress {
    /// Frames the device has been given so far.
    pub fn frames(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }

    /// Device buffers the render thread had not filled in time, so far: those played silence
    /// for what was missing.
    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    /// Whether the device reported an error.
    pub fn failed(&self) -> bool {
        self.stream_error.load(Ordering::Relaxed)
    }

    /// Frames the device asked for in its last callback; 0 before the first.
    pub fn callback_frames(&self) -> usize {
        self.callback_frames.load(Ordering::Relaxed)
    }

    /// The last measured time from the engine rendering a frame to the device playing it.
    pub fn latency(&self) -> Duration {
        Duration::from_micros(self.latency_us.load(Ordering::Relaxed))
    }

    /// Whether the render thread keeps the shallower queue of live playing (ADR 0017).
    pub fn live(&self) -> bool {
        self.live.load(Ordering::Relaxed)
    }

    /// The time from a key pressed on a MIDI controller to the speaker: the measured latency,
    /// and the fixed delay a stamped note is played after (#269), the longest the render thread
    /// waits between blocks (a block, or a device buffer) and one block more.
    pub fn live_latency(&self, sample_rate: u32) -> Duration {
        let block = self.block.load(Ordering::Relaxed);
        let delay = block.max(self.callback_frames()).saturating_add(block);
        self.latency().saturating_add(Duration::from_secs_f64(delay as f64 / f64::from(sample_rate.max(1))))
    }

    /// The input device's own latency in frames, as last measured; 0 without one.
    pub fn input_latency(&self) -> usize {
        self.input_latency.load(Ordering::Relaxed)
    }

    pub(crate) fn set_input_latency(&self, frames: usize) {
        self.input_latency.store(frames, Ordering::Relaxed);
    }

    pub(crate) fn fail(&self) {
        self.stream_error.store(true, Ordering::Relaxed);
    }

    /// [`Progress::fail`], keeping why. Lock-free and without allocation, as it may be called
    /// from the device's own thread.
    pub(crate) fn fail_because(&self, failure: Failure) {
        self.failure.store(failure as u8, Ordering::Relaxed);
        self.fail();
    }

    /// Why the device reported its error, in words; `None` before one, or when it did not say.
    pub fn failure(&self) -> Option<&'static str> {
        Failure::from_code(self.failure.load(Ordering::Relaxed)).map(Failure::describe)
    }
}

/// Why an output stopped playing and is opened again, for the trace and `audio.info`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Failure {
    /// The ASIO driver asked to be reset, as after a setting changed in its control panel.
    ResetRequested = 1,
    /// The ASIO driver said its buffer size changed.
    BufferSizeChanged = 2,
    /// The ASIO driver asked to be started again after losing data.
    Resynchronised = 3,
    /// The driver's sample rate changed.
    SampleRateChanged = 4,
    /// Suhina asked the ASIO driver, and it now answers other buffer sizes.
    DriverChanged = 5,
    /// The device is gone, or another program took it.
    DeviceGone = 6,
    /// Any other error the device reported.
    Other = 7,
    /// A renderer exchange did not complete; this output cannot accept more.
    ProjectSwitch = 8,
}

impl Failure {
    fn from_code(code: u8) -> Option<Self> {
        [
            Self::ResetRequested,
            Self::BufferSizeChanged,
            Self::Resynchronised,
            Self::SampleRateChanged,
            Self::DriverChanged,
            Self::DeviceGone,
            Self::Other,
            Self::ProjectSwitch,
        ]
        .into_iter()
        .find(|failure| *failure as u8 == code)
    }

    fn describe(self) -> &'static str {
        match self {
            Self::ResetRequested => "the driver asked for a reset",
            Self::BufferSizeChanged => "the driver changed its buffer size",
            Self::Resynchronised => "the driver asked to start again",
            Self::SampleRateChanged => "the driver's sample rate changed",
            Self::DriverChanged => "the driver's buffer sizes changed",
            Self::DeviceGone => "the device is gone or taken",
            Self::Other => "the device reported an error",
            Self::ProjectSwitch => "the audio project switch did not complete",
        }
    }

    /// The reason a stream error gives: its kind, and for an invalidated ASIO stream the
    /// driver's message. Compares text only, no allocation.
    fn of(error: &cpal::Error) -> Self {
        let message = error.message().unwrap_or_default();
        match error.kind() {
            cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::DeviceBusy => Self::DeviceGone,
            cpal::ErrorKind::StreamInvalidated if message.contains("buffer size") => Self::BufferSizeChanged,
            cpal::ErrorKind::StreamInvalidated if message.contains("reset") => Self::ResetRequested,
            cpal::ErrorKind::StreamInvalidated if message.contains("resynchronization") => Self::Resynchronised,
            cpal::ErrorKind::StreamInvalidated if message.contains("Sample rate") => Self::SampleRateChanged,
            _ => Self::Other,
        }
    }
}

impl Progress {
    pub(crate) fn set_latency(&self, latency: Duration) {
        self.latency_us.store(u64::try_from(latency.as_micros()).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    pub(crate) fn set_callback_frames(&self, frames: usize) {
        self.callback_frames.store(frames, Ordering::Relaxed);
    }

    pub(crate) fn add_frames(&self, frames: usize) {
        self.frames.fetch_add(frames as u64, Ordering::Relaxed);
    }

    /// Whether an input on the same ASIO driver wakes the render thread, and the output's
    /// callback leaves it alone ([`Progress::set_input_wakes_render`]).
    pub(crate) fn input_wakes_render(&self) -> bool {
        self.input_wakes.load(Ordering::Acquire)
    }

    /// From now on, with `wakes`, the input's callback wakes the render thread and the output's
    /// does not. An ASIO driver calls the output's callback and the input's one after the other
    /// in each cycle, the output's first (its stream is made first): woken by the output, the
    /// render thread read the input before that cycle's frames were written, found too little
    /// and filled the block's input with silence, an input underrun in every cycle it won the
    /// race, more often the smaller the buffer. Woken after the input has written, it reads
    /// that cycle's frames. The render thread still looks every millisecond by itself, so an
    /// input that stops does not stop the output.
    pub(crate) fn set_input_wakes_render(&self, wakes: bool) {
        self.input_wakes.store(wakes, Ordering::Release);
        if !wakes {
            self.input_due.store(false, Ordering::Release);
        }
    }

    /// Whether the output has taken from the ring in this driver cycle and the input's
    /// callback, which comes after it, has not written its frames yet: the render thread waits
    /// for them rather than read the input too early, also when its own look every millisecond
    /// lands between the two callbacks. Only while the input wakes it.
    pub(crate) fn input_due(&self) -> bool {
        self.input_wakes_render() && self.input_due.load(Ordering::Acquire)
    }

    /// The input's callback has written this cycle's frames: wakes the render thread to render
    /// with them. Lock-free, never allocates.
    pub(crate) fn input_written(&self) {
        self.input_callbacks.fetch_add(1, Ordering::Relaxed);
        self.input_due.store(false, Ordering::Release);
        self.wake_render();
    }

    /// Wakes the render thread, if there is one, to fill what the device took: no waiting for
    /// its next look, which a coarse system timer can make late. Lock-free, never allocates.
    pub(crate) fn wake_render(&self) {
        if let Some(render) = self.render.get() {
            render.unpark();
        }
    }
}

/// Fills `out` (whole frames of [`RING_CHANNELS`] samples) from the ring, with silence, counted
/// as an underrun, for what is not there yet. Never allocates.
pub(crate) fn read_ring(ring: &mut Ring, out: &mut [f32], progress: &Progress) {
    progress.output_cycles.fetch_add(1, Ordering::Release);
    let took = Instant::now();
    // Before taking from the ring: a render thread that sees the room made sees this too.
    if progress.input_wakes_render() {
        progress.input_due.store(true, Ordering::Release);
    }
    let ready = ring.slots().min(out.len()) / RING_CHANNELS * RING_CHANNELS;
    match ring.read_chunk(ready) {
        Ok(chunk) => {
            for (sample, slot) in chunk.into_iter().zip(out.iter_mut()) {
                *slot = sample;
            }
        }
        Err(_) => out.fill(0.0),
    }
    // The block after what is queued is due a device period after this take, and later ones a
    // period apart: the render thread's plug-in deadline counts from here (#1494). Marked once
    // the frames are gone, so a render thread that sees this take sees its frames gone too and
    // never counts a taken period as still queued.
    progress.last_take.mark(took);
    if ready < out.len() {
        if let Some(missing) = out.get_mut(ready..) {
            missing.fill(0.0);
        }
        progress.underruns.fetch_add(1, Ordering::Relaxed);
    }
    if !progress.input_wakes_render() {
        progress.wake_render();
    }
}

fn read_device_ring(
    ring: &mut Ring,
    out: &mut [f32],
    progress: &Progress,
    envelope: &mut transition::Envelope,
    delay: Duration,
) {
    read_ring(ring, out, progress);
    envelope.apply(out, &progress.transition, delay, progress.callback_frames());
}

/// The time from the engine to the speaker: the frames queued in the ring, played at
/// `sample_rate`, and the device's own delay after the callback.
pub(crate) fn measure_latency(queued_frames: usize, device: Duration, sample_rate: u32) -> Duration {
    let ring = Duration::from_secs_f64(queued_frames as f64 / f64::from(sample_rate.max(1)));
    ring.saturating_add(device)
}

/// The frames the engine renders per block: `SUHINA_ENGINE_BLOCK` (64 to 4096) when set, to
/// try a size in tests; else the buffer size chosen, within 64 … 4096; else [`ENGINE_BLOCK`].
pub fn engine_block(chosen: Option<u32>) -> usize {
    let overridden = std::env::var("SUHINA_ENGINE_BLOCK").ok();
    block_for(chosen, overridden.as_deref())
}

fn block_for(chosen: Option<u32>, overridden: Option<&str>) -> usize {
    let range = MIN_BUFFER_FRAMES as usize..=MAX_BUFFER_FRAMES as usize;
    overridden
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| range.contains(n))
        .or_else(|| chosen.map(|n| (n as usize).clamp(*range.start(), *range.end())))
        .unwrap_or(ENGINE_BLOCK)
}

/// Frames the render thread keeps ahead in the ring: four blocks, or a device buffer and a
/// block when the device takes more at once. While someone may be playing live (`live`, a
/// track armed), one block or one device buffer: the device's next callback is then all the
/// render thread has to fill the ring again, so underruns tell when it is too little.
///
/// Four rather than two: a block's plug-in round trip is given a share of what is queued
/// ahead of the device ([ADR 0006, decision 4]), and with two the 3 ms margin kept for the
/// device left a heavy plug-in less than a quarter of a block's playing time — measured on an
/// M3, Arturia-class synth blocks missed it from 3 % (three busy processes on the machine)
/// to 81 % (the time-constraint policy deferred their work) of blocks, which is the crackle
/// users hear with just a synth on a track. Four leave it near a whole block of room; the
/// cost is two blocks more of output latency, which the measured latency reports anyway.
fn ring_target(block: usize, device_frames: usize, live: bool) -> usize {
    let device = device_frames.min(MAX_DEVICE_FRAMES);
    if live { (LIVE_RING_BLOCKS * block).max(device) } else { (RING_BLOCKS * block).max(device + block) }
}

/// The first channel (counted from 0) the cue is written to on a device with `channels`
/// output channels, for the chosen cue `pair` (1 is channels 3 and 4): `None` when no pair is
/// chosen or the device does not have it, so the cue plays with the main output.
pub(crate) fn cue_channel(pair: Option<u16>, channels: u16) -> Option<usize> {
    let first = usize::from(pair.filter(|p| *p > 0)?) * 2;
    (first + 2 <= usize::from(channels)).then_some(first)
}

/// The channel count to open a device with so that the cue `pair` fits: the default's when it
/// is enough, else the fewest of `offered` (the counts the device offers at the rate) that
/// hold the pair; `None` when none does.
pub(crate) fn channels_for_cue(pair: u16, default: u16, offered: &[u16]) -> Option<u16> {
    let needed = u32::from(pair) * 2 + 2;
    if u32::from(default) >= needed {
        return Some(default);
    }
    offered.iter().copied().filter(|c| u32::from(*c) >= needed).min()
}

/// The sample for `channel` of a device with `channels` channels, from a ring frame (main left
/// and right, cue left and right): mono gets the main output's average, channels 1 and 2 the
/// main output, the cue's pair from `cue` the cue, the rest silence.
pub(crate) fn channel_sample(frame: &[f32; RING_CHANNELS], channels: usize, channel: usize, cue: Option<usize>) -> f32 {
    let [left, right, cue_left, cue_right] = *frame;
    match channel {
        _ if channels == 1 => (left + right) * 0.5,
        0 => left,
        1 => right,
        c if Some(c) == cue => cue_left,
        c if cue.is_some_and(|first| c == first + 1) => cue_right,
        _ => 0.0,
    }
}

/// The device's side of a playing stream.
enum DeviceStream {
    Cpal(cpal::Stream),
    #[cfg(windows)]
    Exclusive(exclusive::ExclusiveStream),
}

impl DeviceStream {
    fn control_panel(&self) -> Result<(), String> {
        #[cfg(all(windows, feature = "asio"))]
        if let Self::Cpal(stream) = self
            && let cpal::platform::StreamInner::Asio(stream) = stream.as_inner()
        {
            return stream.control_panel().map_err(|e| e.to_string());
        }
        Err("this output has no native ASIO control panel".into())
    }

    fn play(&self) -> Result<(), String> {
        match self {
            Self::Cpal(stream) => stream.play().map_err(|e| e.to_string()),
            #[cfg(windows)]
            Self::Exclusive(stream) => {
                stream.play();
                Ok(())
            }
        }
    }

    /// Frames per device buffer, when the device says before it plays.
    fn buffer_frames(&self) -> Option<u32> {
        match self {
            Self::Cpal(stream) => stream.buffer_size().ok().filter(|n| *n > 0),
            #[cfg(windows)]
            Self::Exclusive(stream) => Some(stream.buffer_frames),
        }
    }
}

/// A playing stream: the device's, and the render thread that feeds it. Dropping it stops
/// both.
pub struct Stream {
    device: Option<DeviceStream>,
    progress: Arc<Progress>,
    stop: Arc<AtomicBool>,
    render: Option<std::thread::JoinHandle<Renderer>>,
    asio: bool,
    /// The render thread's priority; `None` when it did not say in time.
    priority: Option<Priority>,
    /// Why the render thread could not have real-time priority, the first time in this process.
    priority_notice: Option<String>,
    exchange: ExchangeControl,
}

/// Each direction has one slot. The control side owns destruction of retired
/// renderers; the render side only moves their boxes between these queues.
struct ExchangeControl {
    next: rtrb::Producer<Box<Renderer>>,
    retired: rtrb::Consumer<Box<Renderer>>,
}

struct ExchangeRender {
    next: rtrb::Consumer<Box<Renderer>>,
    retired: rtrb::Producer<Box<Renderer>>,
    pending: Option<Box<Renderer>>,
}

fn renderer_exchange() -> (ExchangeControl, ExchangeRender) {
    let (send, next) = rtrb::RingBuffer::new(1);
    let (retired, receive) = rtrb::RingBuffer::new(1);
    (ExchangeControl { next: send, retired: receive }, ExchangeRender { next, retired, pending: None })
}

/// The session supplies the current cue level; the retained device supplies its
/// actual routing. Its opening cue level may have changed since it was opened.
fn prepare_project_renderer(renderer: &mut Renderer, separate_cue: bool, frames: usize) {
    renderer.handle(LaunchCommand::SetCue { gain: None, separate: Some(separate_cue) });
    renderer.join_real_time(frames);
}

impl ExchangeRender {
    fn between_blocks(&mut self, current: &mut Box<Renderer>) -> bool {
        let mut changed = false;
        // If retirement has not been collected, retain ownership instead of
        // destroying a renderer or accepting another switch on this thread.
        if self.pending.is_none()
            && self.retired.slots() > 0
            && let Ok(mut next) = self.next.pop()
        {
            current.exchange_audio_input(&mut next);
            std::mem::swap(current, &mut next);
            self.pending = Some(next);
            changed = true;
        }
        if let Some(old) = self.pending.take()
            && let Err(rtrb::PushError::Full(old)) = self.retired.push(old)
        {
            self.pending = Some(old);
        }
        changed
    }
}

/// Smooths the boundary from the last queued frame into a new project's engine.
/// The device ring is never flushed, and both main and cue share the same ramp.
struct ProjectFade {
    last: [f32; 4],
    from: [f32; 4],
    total: usize,
    left: usize,
}

impl ProjectFade {
    fn new(rate: u32) -> Self {
        Self { last: [0.0; 4], from: [0.0; 4], total: (rate as usize / 200).max(1), left: 0 }
    }

    fn begin(&mut self) {
        self.from = self.last;
        self.left = self.total;
    }

    fn apply(&mut self, main: &mut [f32], cue: &mut [f32]) {
        for (main, cue) in main.as_chunks_mut::<2>().0.iter_mut().zip(cue.as_chunks_mut::<2>().0.iter_mut()) {
            let gain = 1.0 - self.left as f32 / self.total as f32;
            for ((sample, previous), last) in main.iter_mut().chain(cue.iter_mut()).zip(self.from).zip(&mut self.last) {
                if self.left > 0 {
                    *sample = previous * (1.0 - gain) + *sample * gain;
                }
                *last = *sample;
            }
            self.left = self.left.saturating_sub(1);
        }
    }
}

impl Stream {
    /// Exchanges whole project engines while leaving the device and input open.
    /// Only the owner thread waits; rendering and device callbacks never do.
    fn exchange_renderer(&mut self, next: Box<Renderer>) -> Result<Box<Renderer>, String> {
        if self.progress.failed() {
            return Err("the audio output needs to be reopened before switching projects".into());
        }
        self.exchange.next.push(next).map_err(|_| "an audio project switch is already pending".to_owned())?;
        let started = Instant::now();
        loop {
            if let Ok(old) = self.exchange.retired.pop() {
                return Ok(old);
            }
            if self.progress.failed() || started.elapsed() >= CLOSE_TIMEOUT {
                self.progress.fail_because(Failure::ProjectSwitch);
                self.stop.store(true, Ordering::Release);
                return Err("the audio renderer did not finish the project switch".into());
            }
            if let Some(render) = &self.render {
                render.thread().unpark();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    /// The priority the render thread got; `None` when it did not say in time.
    pub fn priority(&self) -> Option<Priority> {
        self.priority
    }

    /// Why the render thread could not have real-time priority, for the user: given by the
    /// first stream in a process only, so it is told once.
    pub fn priority_notice(&self) -> Option<&str> {
        self.priority_notice.as_deref()
    }

    /// Fades and drains the device, then stops the render thread and returns the renderer, so its plug-ins
    /// can move to the next one ([`Renderer::into_plugins`]).
    pub fn close(mut self) -> Option<Renderer> {
        self.stop_all()
    }

    fn stop_all(&mut self) -> Option<Renderer> {
        if self.device.is_some() {
            let _drained = self.progress.transition.finish(Duration::from_millis(500), || self.progress.failed());
        }
        drop(self.device.take());
        if self.asio {
            ASIO_OPEN.store(false, Ordering::Release);
            self.asio = false;
        }
        self.stop.store(true, Ordering::Release);
        self.render.take().and_then(|render| render.join().ok())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _renderer = self.stop_all();
    }
}

enum Backend {
    Cpal {
        device: cpal::Device,
        config: cpal::StreamConfig,
        format: cpal::SampleFormat,
    },
    /// WASAPI exclusive mode, on the device with this name (the default when `None`).
    #[cfg(windows)]
    Exclusive {
        device: Option<String>,
        buffer: Option<u32>,
        /// The chosen cue pair; whether the device has it is known once it is opened.
        cue_pair: Option<u16>,
    },
}

/// An output device, the format it is opened with and the engine's block on it.
pub struct Output {
    backend: Backend,
    host: String,
    device_name: String,
    sample_rate: u32,
    channels: u16,
    block: usize,
    exclusive: bool,
    /// The first device channel (from 0) the cue is written to, or `None` when it plays with
    /// the main output.
    cue: Option<usize>,
    /// The cue volume, linear.
    cue_gain: f32,
    /// What could not be had as chosen.
    notices: Vec<String>,
    /// The buffer size the device is asked for (`cpal::BufferSize::Fixed`), when one is: an
    /// ASIO input on the same driver is opened at the same size.
    asked: Option<u32>,
    /// What the ASIO driver answered about its buffer sizes when this was chosen.
    driver: Option<devices::DriverBuffers>,
    /// Keeps the ASIO driver loaded from the answer to the stream, so it is not loaded twice.
    _driver_hold: Option<devices::DriverHold>,
    /// Whether [`Output::driver_changed`] wrote an unchanged answer to the trace already: once
    /// per output, since Settings › Audio asks on every focus.
    driver_checked: AtomicBool,
}

impl Output {
    /// The default output device in the format it asks for.
    pub fn open() -> Result<Self, String> {
        Self::choose(&OutputChoice::default())
    }

    /// The output `choice` names, made to fit what the device offers: a host or device that is
    /// not there, or a sample rate it does not offer, falls back to the default with a notice
    /// ([`Output::notices`]); a buffer size goes to the nearest the driver allows, and the
    /// device is never asked for one outside the range its driver declared — a driver whose
    /// sizes the engine cannot render in is asked for none and keeps its own, with a notice.
    pub fn choose(choice: &OutputChoice) -> Result<Self, String> {
        Self::choose_sized(choice, false)
    }

    /// [`Output::choose`], or with `driver_keeps_size` the device asked for no buffer size at
    /// all: the retry when a driver refused the size it was asked for. An ASIO driver then plays
    /// the size it prefers, and the engine renders in that size when it can.
    fn choose_sized(choice: &OutputChoice, driver_keeps_size: bool) -> Result<Self, String> {
        let mut notices = Vec::new();
        let default_host = devices::default_host_id();
        let host_id = match &choice.host {
            Some(name) => match cpal::available_hosts().into_iter().find(|h| devices::same_name(h.name(), name)) {
                Some(id) => id,
                None => {
                    notices.push(format!("the audio host {name} is not available; {} plays", default_host.name()));
                    default_host
                }
            },
            None => default_host,
        };
        let host = cpal::host_from_id(host_id).map_err(|e| format!("audio host {}: {e}", host_id.name()))?;
        let host_name = host_id.name().to_string();
        let chosen = choice.device.as_ref().and_then(|name| {
            let found =
                devices::output_devices(&host).ok().and_then(|list| list.into_iter().find(|d| devices::named(d, name)));
            if found.is_none() {
                notices.push(format!("the audio device {name} is not there; the default output plays"));
            }
            found
        });
        let device = match chosen {
            Some(device) => device,
            None => devices::default_output(&host).ok_or("no audio output device found")?,
        };
        let device_name = devices::name_of(&device).ok_or("the audio output was just disconnected")?;
        let default = device.default_output_config().map_err(|e| format!("audio output {device_name}: {e}"))?;

        #[cfg(windows)]
        if choice.exclusive && host_name == "WASAPI" {
            let sample_rate = choice.sample_rate.unwrap_or(default.sample_rate());
            // The device is asked for this period itself, so it stays within what the engine
            // renders in; the device aligns it further, or refuses it and says why (`exclusive`).
            let buffer = devices::exclusive_buffer(choice.buffer_frames);
            let channels = default.channels().max(1);
            let cue = cue_channel(choice.cue_pair, channels);
            if let Some(pair) = choice.cue_pair.filter(|_| cue.is_none()) {
                notices.push(cue_missing(&device_name, pair, channels));
            }
            return Ok(Self {
                backend: Backend::Exclusive {
                    device: Some(device_name.clone()),
                    buffer,
                    cue_pair: cue.and(choice.cue_pair),
                },
                host: host_name,
                device_name,
                sample_rate,
                channels,
                block: engine_block(buffer),
                exclusive: true,
                cue,
                cue_gain: choice.cue_gain,
                notices,
                asked: None,
                driver: None,
                _driver_hold: None,
                driver_checked: AtomicBool::new(false),
            });
        }

        let mut supported = default;
        // A sound server converts what it is given, and its own format may be one `build` has no
        // arm for, so it is given the one the engine renders.
        let server = devices::server_converts(&host_name);
        if server && supported.sample_format() != cpal::SampleFormat::F32 {
            let (channels, rate) = (supported.channels(), supported.sample_rate());
            let float = device.supported_output_configs().ok().and_then(|mut configs| {
                configs
                    .find(|c| c.channels() == channels && c.sample_format() == cpal::SampleFormat::F32)
                    .and_then(|c| c.try_with_sample_rate(rate))
            });
            if let Some(config) = float {
                supported = config;
            }
        }
        if let Some(rate) = choice.sample_rate.filter(|r| *r != supported.sample_rate()) {
            let channels = supported.channels();
            let format = supported.sample_format();
            let found = device.supported_output_configs().ok().and_then(|configs| {
                let fitting: Vec<_> = configs
                    .filter(|c| c.channels() == channels && (c.min_sample_rate()..=c.max_sample_rate()).contains(&rate))
                    .collect();
                let same_format = fitting.iter().position(|c| c.sample_format() == format);
                let index = same_format.or(if fitting.is_empty() { None } else { Some(0) })?;
                fitting.into_iter().nth(index).and_then(|c| c.try_with_sample_rate(rate))
            });
            match found {
                Some(config) => supported = config,
                None => notices.push(format!(
                    "{device_name} does not play at {rate} Hz; it plays at {} Hz",
                    supported.sample_rate()
                )),
            }
        }
        // A cue pair past the format's channels: the same rate and format with more channels.
        if let Some(pair) = choice.cue_pair.filter(|p| cue_channel(Some(*p), supported.channels()).is_none()) {
            let rate = supported.sample_rate();
            let format = supported.sample_format();
            // A sound server offers every channel count, whatever the device has.
            let own = supported.channels();
            let fitting: Vec<cpal::SupportedStreamConfigRange> = device
                .supported_output_configs()
                .map(|configs| {
                    configs
                        .filter(|c| (c.min_sample_rate()..=c.max_sample_rate()).contains(&rate))
                        .filter(|c| !server || c.channels() == own)
                        .collect()
                })
                .unwrap_or_default();
            let offered: Vec<u16> = fitting.iter().map(cpal::SupportedStreamConfigRange::channels).collect();
            let wider = channels_for_cue(pair, supported.channels(), &offered).and_then(|channels| {
                let same = |c: &&cpal::SupportedStreamConfigRange| c.channels() == channels;
                let found = fitting.iter().filter(same).find(|c| c.sample_format() == format);
                found.or_else(|| fitting.iter().find(same)).and_then(|c| c.try_with_sample_rate(rate))
            });
            match wider {
                Some(config) => supported = config,
                None => notices.push(cue_missing(
                    &device_name,
                    pair,
                    offered.iter().copied().max().unwrap_or(supported.channels()),
                )),
            }
        }
        // An ASIO driver is asked again: a size set in its control panel since the device was
        // listed (the driver then asks for a reset, and the output opens again here) shows only
        // this way. Its preferred size, the control panel's, plays when none is chosen. The
        // driver stays loaded from this answer to the stream (`_driver_hold`): loaded once.
        let (driver, driver_hold) = match devices::ask_driver(&device) {
            Some((driver, hold)) => (Some(driver), hold),
            None => (None, None),
        };
        let range = devices::buffer_range(supported.buffer_size());
        let chosen = choice.buffer_frames.filter(|_| !driver_keeps_size);
        let fitted = match &driver {
            // Asked for no size, the driver plays the size it prefers: the engine renders in it
            // when it renders in it at all.
            Some(driver) if driver_keeps_size => Some(driver.preferred)
                .filter(|n| (MIN_BUFFER_FRAMES..=MAX_BUFFER_FRAMES).contains(n))
                .map(|size| (size, None)),
            Some(driver) => devices::plan_for_driver(chosen, driver),
            None => devices::wanted_buffer(&host_name, chosen, ENGINE_BLOCK as u32)
                .map(|wanted| devices::fit_for_host(&host_name, wanted, range)),
        };
        if let (Some(wanted), Some((block, asked))) = (chosen, fitted) {
            notices.extend(match &driver {
                Some(driver) => devices::driver_notice(&device_name, wanted, block, asked, driver),
                None => devices::buffer_notice(&host_name, &device_name, wanted, block, asked, range),
            });
        }
        let buffer = fitted.map(|(block, _)| block);
        let asked = fitted.and_then(|(_, asked)| asked);
        if let Some(driver) = &driver {
            // Without a hold the driver could not be asked, and the answer is the one kept from
            // when it was asked last.
            let source = if driver_hold.is_some() { "answers" } else { "could not be asked; kept answer" };
            suhina_plugins::trace!(
                "audio driver: {device_name} {source} {}; chosen {chosen:?}, asked {asked:?}, block {}",
                driver.trace_text(),
                engine_block(buffer)
            );
        }
        let format = supported.sample_format();
        let mut config: cpal::StreamConfig = supported.into();
        if config.channels == 0 {
            return Err(format!("audio output {device_name} reports no channels"));
        }
        if let Some(frames) = asked {
            config.buffer_size = cpal::BufferSize::Fixed(frames);
        }
        let exclusive = host_name == "ASIO";
        Ok(Self {
            backend: Backend::Cpal { device, config, format },
            host: host_name,
            device_name,
            sample_rate: config.sample_rate,
            channels: config.channels,
            block: engine_block(buffer),
            exclusive,
            cue: cue_channel(choice.cue_pair, config.channels),
            cue_gain: choice.cue_gain,
            notices,
            asked,
            driver,
            _driver_hold: driver_hold,
            driver_checked: AtomicBool::new(false),
        })
    }

    /// Whether the ASIO driver now answers differently about its buffer sizes from when this
    /// output was chosen: a size set in the driver's control panel that the driver did not
    /// announce. The output is then opened again, so what plays, the engine's block and the
    /// sizes Settings › Audio lists all follow the new answer, even when the size chosen stays.
    /// Asks the driver loaded for the stream; another host's output never differs.
    fn driver_changed(&self) -> bool {
        let device = match &self.backend {
            Backend::Cpal { device, .. } => device,
            #[cfg(windows)]
            Backend::Exclusive { .. } => return false,
        };
        let (Some(before), Some((now, hold))) = (self.driver, devices::ask_driver(device)) else {
            return false;
        };
        if hold.is_none() {
            suhina_plugins::trace!("audio driver check: {} could not be asked", self.device_name);
        } else if now != before {
            suhina_plugins::trace!(
                "audio driver check: {} answers differently; before {}; now {}",
                self.device_name,
                before.trace_text(),
                now.trace_text()
            );
        } else if !self.driver_checked.swap(true, Ordering::Relaxed) {
            suhina_plugins::trace!("audio driver check: {} answers as when opened", self.device_name);
        }
        now != before
    }

    /// The pair the cue plays on (1 is channels 3 and 4), or `None` with the main output.
    pub fn cue_pair(&self) -> Option<u16> {
        self.cue.and_then(|first| u16::try_from(first / 2).ok())
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Frames the engine renders per block on this output.
    pub fn block(&self) -> usize {
        self.block
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    /// What could not be had as chosen.
    pub fn notices(&self) -> &[String] {
        &self.notices
    }

    /// The device's name, host, sample rate and channels, for messages.
    pub fn describe(&self) -> String {
        let mode = match &self.backend {
            Backend::Cpal { format, .. } => format!("{format}"),
            #[cfg(windows)]
            Backend::Exclusive { .. } => "exclusive".to_string(),
        };
        let cue = match self.cue {
            Some(first) => format!(", cue on {}/{}", first + 1, first + 2),
            None => String::new(),
        };
        format!(
            "{} ({}, {} Hz, {} channels, {mode}, {}-frame blocks{cue})",
            self.device_name, self.host, self.sample_rate, self.channels, self.block
        )
    }

    /// Opens the device's stream, reading from `ring`; it plays once [`DeviceStream::play`]
    /// is called.
    fn open_device(&self, ring: Ring, progress: &Arc<Progress>) -> Result<DeviceStream, String> {
        match &self.backend {
            Backend::Cpal { device, config, format } => {
                let (device, config, cue) = (device, *config, self.cue);
                let stream = match format {
                    cpal::SampleFormat::F32 => build::<f32>(device, config, cue, ring, progress),
                    cpal::SampleFormat::I16 => build::<i16>(device, config, cue, ring, progress),
                    cpal::SampleFormat::I32 => build::<i32>(device, config, cue, ring, progress),
                    cpal::SampleFormat::U16 => build::<u16>(device, config, cue, ring, progress),
                    other => {
                        return Err(format!(
                            "audio output {device} uses sample format {other}, which is not supported yet"
                        ));
                    }
                }?;
                Ok(DeviceStream::Cpal(stream))
            }
            #[cfg(windows)]
            Backend::Exclusive { device, buffer, cue_pair } => {
                exclusive::open(device.clone(), self.sample_rate, *buffer, *cue_pair, ring, progress)
                    .map(DeviceStream::Exclusive)
            }
        }
    }

    /// Starts playing `renderer` on the device, rendered ahead on a thread of its own, with
    /// its stretched clips rendered ahead on a worker thread that `controller` keeps (and
    /// stops when it is dropped). The stream plays until it is dropped.
    pub fn start(
        &self,
        mut renderer: Renderer,
        controller: &mut Controller,
        progress: &Arc<Progress>,
    ) -> Result<Stream, String> {
        let (producer, consumer) = ring(self.block);
        let device = self.open_device(consumer, progress)?;
        controller.run_stretch_worker(&mut renderer).map_err(|e| format!("could not start the stretch worker: {e}"))?;
        self.play(device, renderer, producer, progress)
    }

    fn play(
        &self,
        device: DeviceStream,
        mut renderer: Renderer,
        mut producer: rtrb::Producer<f32>,
        progress: &Arc<Progress>,
    ) -> Result<Stream, String> {
        // The cue's volume, and whether it has outputs of its own, apply from the first block.
        renderer.handle(LaunchCommand::SetCue { gain: Some(self.cue_gain), separate: Some(self.cue.is_some()) });
        if let Some(frames) = device.buffer_frames() {
            progress.set_callback_frames(frames as usize);
        }
        // A driver may call back immediately in play(), before the render thread's
        // first block. Begin with the normal queue lead, not an empty underrunning ring.
        prime_ring(&mut producer, self.block, progress.callback_frames(), renderer.live_armed());
        let stop = Arc::new(AtomicBool::new(false));
        let (stopping, watching, block) = (Arc::clone(&stop), Arc::clone(progress), self.block);
        let (joined, priority) = mpsc::sync_channel(1);
        let (exchange, exchanging) = renderer_exchange();
        let render = std::thread::Builder::new()
            .name("suhina-render".into())
            .spawn(move || render_ahead(renderer, producer, block, &stopping, &watching, &joined, exchanging))
            .map_err(|e| format!("could not start the render thread: {e}"))?;
        let _set = progress.render.set(render.thread().clone());
        let asio = self.host == "ASIO";
        if asio {
            ASIO_OPEN.store(true, Ordering::Release);
        }
        // Before the device starts: the render thread has its priority, and the user hears of a
        // refusal, before anything plays.
        let (priority, notice) = priority.recv_timeout(PRIORITY_WAIT).map_or((None, None), |(p, n)| (Some(p), n));
        let priority_notice = tell_once(&PRIORITY_TOLD, notice);
        let stream = Stream {
            device: Some(device),
            progress: Arc::clone(progress),
            stop,
            render: Some(render),
            asio,
            priority,
            priority_notice,
            exchange,
        };
        stream
            .device
            .as_ref()
            .map_or(Ok(()), DeviceStream::play)
            .map_err(|e| format!("could not start audio output {}: {e}", self.device_name))?;
        Ok(stream)
    }
}

/// Primes the queue before the first device callback can run.
fn prime_ring(ring: &mut rtrb::Producer<f32>, block: usize, device: usize, live: bool) {
    // ASIO can request both halves before hardware starts. Other backends may
    // also burst initially; the extra reserve drains to the normal target.
    let initial = ring_target(block, device, live).max(2 * device.min(MAX_DEVICE_FRAMES));
    let samples = initial.saturating_mul(RING_CHANNELS).min(ring.slots());
    if let Ok(chunk) = ring.write_chunk_uninit(samples) {
        chunk.fill_from_iter(std::iter::repeat_n(0.0, samples));
    }
}

/// A ring for blocks of `block` frames: room for the target and a device buffer more.
fn ring(block: usize) -> (rtrb::Producer<f32>, Ring) {
    let target = ring_target(block, MAX_DEVICE_FRAMES, false).max(2 * MAX_DEVICE_FRAMES);
    rtrb::RingBuffer::<f32>::new((target + block) * RING_CHANNELS)
}

/// Counts render starts between observed output callbacks. Owned only by the render thread.
/// Cycle zero (before the first callback) is startup, excluded from per-cycle counts.
#[derive(Default)]
struct RenderCycles {
    cycle: u64,
    blocks: u64,
}

impl RenderCycles {
    fn started(&mut self, progress: &Progress) {
        progress.rendered_blocks.fetch_add(1, Ordering::Relaxed);
        let cycle = progress.output_cycles.load(Ordering::Relaxed);
        if cycle == 0 {
            return;
        }
        if cycle != self.cycle {
            self.cycle = cycle;
            self.blocks = 0;
        }
        self.blocks = self.blocks.saturating_add(1);
        progress.max_cycle_blocks.fetch_max(self.blocks, Ordering::Relaxed);
        if self.blocks > 1 {
            progress.extra_cycle_blocks.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The render thread: runs the engine a block at a time whenever the ring holds less than its
/// target, until told to stop; then gives the renderer back. Real-time: at the highest priority
/// the system allows ([`RealTime`]), which it says through `joined` before it renders, and never
/// allocating after its scratch block.
fn render_ahead(
    renderer: Renderer,
    mut ring: rtrb::Producer<f32>,
    frames: usize,
    stop: &AtomicBool,
    progress: &Progress,
    joined: &mpsc::SyncSender<(Priority, Option<String>)>,
    mut exchanging: ExchangeRender,
) -> Renderer {
    let mut renderer = Box::new(renderer);
    let mut realtime = RealTime::join(frames, renderer.sample_rate());
    // The render workers, when there are any (`SUHINA_RENDER_THREADS`), join it too.
    renderer.join_real_time(frames);
    let _unheard = joined.try_send((realtime.priority(), realtime.notice()));
    let mut block = vec![0.0f32; frames * 2];
    let mut cue = vec![0.0f32; frames * 2];
    let capacity = ring.buffer().capacity();
    progress.block.store(frames, Ordering::Relaxed);
    // Since when the render thread has waited for the input's frames of this cycle.
    let mut input_wait = InputWait::default();
    let mut cycles = RenderCycles::default();
    let mut project_fade = ProjectFade::new(renderer.sample_rate());
    while !stop.load(Ordering::Acquire) {
        if exchanging.between_blocks(&mut renderer) {
            project_fade.begin();
        }
        // The device's last take before what is queued: a take marks itself once its frames
        // are gone, so read in this order a take in between can only shorten the deadline.
        let last_take = progress.last_take.get();
        let queued = (capacity - ring.slots()) / RING_CHANNELS;
        // Arming shrinks the queue as the device drains it, and disarming fills it again: no
        // jump either way.
        let live = renderer.live_armed();
        progress.live.store(live, Ordering::Relaxed);
        let target = ring_target(frames, progress.callback_frames(), live);
        if queued >= target || ring.slots() < frames * RING_CHANNELS {
            std::thread::park_timeout(RENDER_WAIT);
            realtime.waited();
            continue;
        }
        // The input's frames of this driver cycle are due right after the output's callback:
        // wait for them, though not so long that the device is kept waiting by an input that
        // stopped calling back.
        if input_wait.waiting(progress, Instant::now(), renderer.sample_rate()) {
            std::thread::park_timeout(RENDER_WAIT);
            realtime.waited();
            continue;
        }
        let started = Instant::now();
        // A stamped live note plays this long after it was played (#269): the longest the
        // thread waits between blocks (a block, or a device buffer that takes several at once)
        // and the block it lands in.
        let delay = frames.max(progress.callback_frames()).saturating_add(frames);
        renderer.set_live_clock(suhina_engine::live_now(), u32::try_from(delay).unwrap_or(u32::MAX));
        // A take is lined up with what was heard (docs/spec/recording.md): the output's
        // latency and the input device's, in frames.
        let output = progress.latency().as_secs_f64() * f64::from(renderer.sample_rate());
        let input = u32::try_from(progress.input_latency()).unwrap_or(u32::MAX);
        renderer.set_record_latency(output.round().clamp(0.0, f64::from(u32::MAX)) as u32, input);
        // How long the device can wait for this block: what is queued before it.
        renderer.set_render_lead(queued, progress.callback_frames());
        renderer.set_last_take(last_take);
        cycles.started(progress);
        renderer.process_with_cue(&mut block, &mut cue);
        project_fade.apply(&mut block, &mut cue);
        // A device that takes faster than it plays, or a project too heavy to render in time,
        // keeps the thread from waiting: it rests rather than outlive its real-time limit.
        realtime.worked(started.elapsed());
        if let Ok(chunk) = ring.write_chunk_uninit(frames * RING_CHANNELS) {
            let frames = block.as_chunks::<2>().0.iter().zip(cue.as_chunks::<2>().0);
            chunk.fill_from_iter(frames.flat_map(|([l, r], [cl, cr])| [*l, *r, *cl, *cr]));
        }
    }
    *renderer
}

/// Render-thread-owned grace period. Expiry belongs to one output cycle, so catching up
/// cannot restart it and cannot clear a newer callback's shared input-due flag.
#[derive(Default)]
struct InputWait {
    cycle: u64,
    started: Option<Instant>,
    expired: bool,
}

impl InputWait {
    fn waiting(&mut self, progress: &Progress, now: Instant, sample_rate: u32) -> bool {
        let due = progress.input_due();
        let cycle = progress.output_cycles.load(Ordering::Acquire);
        if cycle != self.cycle {
            self.cycle = cycle;
            self.started = None;
            self.expired = false;
        }
        if !due {
            self.started = None;
            return false;
        }
        if self.expired {
            return false;
        }
        let since = *self.started.get_or_insert(now);
        if now.saturating_duration_since(since) < input_grace(progress.callback_frames(), sample_rate) {
            true
        } else {
            self.expired = true;
            progress.input_timeouts.fetch_add(1, Ordering::Relaxed);
            false
        }
    }
}

/// How long the render thread waits for an ASIO input's frames after the output took from the
/// ring: a quarter of the device's buffer, at least half a millisecond. The input's callback
/// comes microseconds after the output's in the same driver cycle; past this the input is taken
/// to have stopped, and the block renders without its frames rather than keep the device
/// waiting.
pub(crate) fn input_grace(device_frames: usize, sample_rate: u32) -> Duration {
    let buffer = device_frames as f64 / f64::from(sample_rate.max(1));
    Duration::from_secs_f64(buffer / 4.0).max(Duration::from_micros(500))
}

/// `notice` the first time one is given with `told` not yet set, `None` after: what is told once
/// per process.
fn tell_once(told: &AtomicBool, notice: Option<String>) -> Option<String> {
    notice.filter(|_| !told.swap(true, Ordering::Relaxed))
}

/// Opens the device for `choice` and its stream: as chosen, then without a buffer size of its
/// own, then shared instead of exclusive, then the default output, saying why in the notices. A
/// driver can refuse a size it declared — an ASIO range with a step its sizes have to sit on,
/// which cpal's range cannot tell us about — and the device is not given up over it. The stream
/// does not play yet.
fn open_fitting(choice: &OutputChoice) -> Result<(Output, DeviceStream, rtrb::Producer<f32>, Arc<Progress>), String> {
    // Each try with whether the device is asked for no buffer size at all. With no size chosen
    // an ASIO driver is still asked for the size it prefers, so it gets that retry too.
    let mut tries = vec![(choice.clone(), false)];
    let asio = choice.host.as_deref().is_some_and(|host| devices::same_name(host, "ASIO"));
    if choice.buffer_frames.is_some() || asio {
        tries.push((OutputChoice { buffer_frames: None, ..choice.clone() }, true));
    }
    if choice.exclusive {
        tries.push((OutputChoice { exclusive: false, ..choice.clone() }, false));
    }
    // The default output keeps the cue's settings; it may have the cue's pair too.
    if choice.device_only() != OutputChoice::default() {
        tries.push((OutputChoice::default().with_cue_of(choice), false));
    }
    let mut notices = Vec::new();
    let mut last = String::from("no audio output");
    for (i, (attempt, keeps_size)) in tries.iter().enumerate() {
        let output = match Output::choose_sized(attempt, *keeps_size) {
            Ok(output) => output,
            Err(e) => {
                last = e;
                continue;
            }
        };
        let progress = Arc::new(Progress::default());
        let (producer, consumer) = ring(output.block);
        match output.open_device(consumer, &progress) {
            Ok(device) => {
                let mut output = output;
                notices.append(&mut output.notices);
                output.notices = notices;
                return Ok((output, device, producer, progress));
            }
            Err(e) => {
                let next = match tries.get(i + 1) {
                    Some((_, true)) => "it keeps its own buffer size",
                    Some((next, _)) if !next.exclusive && attempt.exclusive => "it plays shared",
                    Some(_) => "the default output plays",
                    None => "",
                };
                if !next.is_empty() {
                    notices.push(format!("{} could not be opened ({e}); {next}", output.device_name));
                }
                last = e;
            }
        }
    }
    Err(last)
}

/// What keeps a player's output open: closing it ends the stream on the owner's thread, which
/// hands back the renderer's plug-ins.
struct Owner {
    close: mpsc::Sender<OwnerRequest>,
    back: Option<mpsc::Receiver<Option<(u32, Plugins)>>>,
    /// Tests synchronize with channels instead of depending on the scheduler
    /// completing shutdown within the production deadline.
    #[cfg(test)]
    wait_without_timeout: bool,
}

enum OwnerRequest {
    Exchange {
        renderer: Box<Renderer>,
        reply: mpsc::Sender<Result<Box<Renderer>, String>>,
    },
    Close {
        keep_plugins: bool,
    },
    ControlPanel,
    /// Ask the ASIO driver whether its buffer sizes changed ([`Output::driver_changed`]).
    CheckDriver,
}

impl suhina_session::OutputHandle for Owner {
    fn can_exchange_renderer(&self) -> bool {
        true
    }
    fn exchange_renderer(&mut self, renderer: Box<Renderer>) -> Result<Box<Renderer>, String> {
        let (reply, answer) = mpsc::channel();
        self.close
            .send(OwnerRequest::Exchange { renderer, reply })
            .map_err(|_| "the audio owner stopped".to_owned())?;
        #[cfg(test)]
        let received = if self.wait_without_timeout {
            answer.recv().map_err(|_| "the audio owner stopped".to_owned())
        } else {
            answer
                .recv_timeout(CLOSE_TIMEOUT)
                .map_err(|_| "the audio owner did not finish the project switch".to_owned())
        };
        #[cfg(not(test))]
        let received = answer
            .recv_timeout(CLOSE_TIMEOUT)
            .map_err(|_| "the audio owner did not finish the project switch".to_owned());
        let result = received.and_then(|result| result);
        if result.is_err() {
            // A late exchange cannot acknowledge a different project's request.
            let _ = self.close.send(OwnerRequest::Close { keep_plugins: false });
        }
        result
    }

    fn close(self: Box<Self>) -> Option<(u32, Plugins)> {
        Owner::close(*self)
    }
}

impl Owner {
    /// Reserves the output until a background joiner has observed the whole audio
    /// thread finish. No driver may open after a close timeout while it still runs.
    fn start(
        occupied: Arc<AtomicBool>,
        run: impl FnOnce(mpsc::Sender<OwnerRequest>, mpsc::Receiver<OwnerRequest>) -> Option<(u32, Plugins)>
        + Send
        + 'static,
    ) -> Result<Self, String> {
        occupied.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).map_err(|_| {
            "the previous audio output is still open or shutting down; retry after it closes".to_string()
        })?;
        let (close, requests) = mpsc::channel();
        let owner_requests = close.clone();
        let (done, back) = mpsc::channel();
        let joining = Arc::clone(&occupied);
        std::thread::Builder::new()
            .name("suhina-audio-join".into())
            .spawn(move || {
                let thread = std::thread::Builder::new()
                    .name("suhina-audio".into())
                    .spawn(move || run(owner_requests, requests));
                let result = match thread {
                    Ok(thread) => match thread.join() {
                        Ok(result) => {
                            joining.store(false, Ordering::Release);
                            result
                        }
                        // A panic may leave the driver partially destroyed. Keep the
                        // slot occupied until process exit instead of reopening it.
                        Err(_) => None,
                    },
                    Err(_) => {
                        joining.store(false, Ordering::Release);
                        None
                    }
                };
                let _ = done.send(result);
            })
            .map_err(|e| {
                // No audio thread exists if the joiner itself could not start.
                occupied.store(false, Ordering::Release);
                format!("could not start the audio joiner: {e}")
            })?;
        Ok(Self {
            close,
            back: Some(back),
            #[cfg(test)]
            wait_without_timeout: false,
        })
    }

    fn finish(&mut self, keep_plugins: bool, timeout: Duration) -> Option<(u32, Plugins)> {
        let back = self.back.take()?;
        let _ = self.close.send(OwnerRequest::Close { keep_plugins });
        #[cfg(test)]
        if self.wait_without_timeout {
            return back.recv().ok().flatten();
        }
        back.recv_timeout(timeout).ok().flatten()
    }

    /// Closes the stream and returns its sample rate and plug-ins, when they come back in
    /// time.
    fn close(mut self) -> Option<(u32, Plugins)> {
        self.finish(true, CLOSE_TIMEOUT)
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.finish(false, CLOSE_TIMEOUT);
    }
}

static OUTPUT_OCCUPIED: std::sync::LazyLock<Arc<AtomicBool>> =
    std::sync::LazyLock::new(|| Arc::new(AtomicBool::new(false)));

/// What a playing output runs with, for `audio.info`.
struct Live {
    owner: mpsc::Sender<OwnerRequest>,
    panel_pending: Arc<AtomicBool>,
    progress: Arc<Progress>,
    host: String,
    device: String,
    sample_rate: u32,
    block: usize,
    exclusive: bool,
    fallback: bool,
    channels: u16,
    cue_pair: Option<u16>,
    /// The input device open beside it: its name, channels and the engine's count of blocks
    /// that found too little input.
    input: Option<(String, usize, Arc<AtomicU64>)>,
}

impl LiveOutput for Live {
    fn control_panel_open(&self) -> bool {
        self.panel_pending.load(Ordering::Acquire)
    }

    fn open_control_panel(&self) -> Result<(), String> {
        if self.host != "ASIO" {
            return Err("only the active ASIO output has a native control panel".into());
        }
        if self.panel_pending.swap(true, Ordering::AcqRel) {
            return Err("the ASIO control panel is already open or requested".into());
        }
        if self.owner.send(OwnerRequest::ControlPanel).is_err() {
            self.panel_pending.store(false, Ordering::Release);
            return Err("the audio owner has stopped".into());
        }
        Ok(())
    }

    fn check_driver(&self) {
        if self.host == "ASIO" {
            // The owner thread holds the driver; it is gone only when the output closes.
            let _ = self.owner.send(OwnerRequest::CheckDriver);
        }
    }

    fn info(&self) -> OutputInfo {
        OutputInfo {
            host: self.host.clone(),
            device: self.device.clone(),
            sample_rate: self.sample_rate,
            buffer_frames: u32::try_from(self.progress.callback_frames()).unwrap_or(u32::MAX),
            engine_block: u32::try_from(self.block).unwrap_or(u32::MAX),
            exclusive: self.exclusive,
            latency_ms: self.progress.latency().as_secs_f64() * 1000.0,
            live: self.progress.live(),
            live_latency_ms: self.progress.live_latency(self.sample_rate).as_secs_f64() * 1000.0,
            underruns: self.progress.underruns(),
            failed: self.progress.failed(),
            failure: self.progress.failure(),
            fallback: self.fallback,
            channels: self.channels,
            cue_pair: self.cue_pair,
            input: self.input.as_ref().map(|(name, _, _)| name.clone()),
            input_channels: self
                .input
                .as_ref()
                .map_or(0, |(_, channels, _)| u16::try_from(*channels).unwrap_or(u16::MAX)),
            input_underruns: self.input.as_ref().map_or(0, |(_, _, underruns)| underruns.load(Ordering::Relaxed)),
            input_diagnostics: self.progress.input_diagnostics.get().map(|d| d.snapshot()).unwrap_or_default(),
            render_diagnostics: [
                &self.progress.output_cycles,
                &self.progress.input_callbacks,
                &self.progress.rendered_blocks,
                &self.progress.max_cycle_blocks,
                &self.progress.extra_cycle_blocks,
                &self.progress.input_timeouts,
            ]
            .map(|counter| counter.load(Ordering::Relaxed)),
            // The player fills in the engine's render threads and their missed blocks.
            ..OutputInfo::default()
        }
    }
}

/// Closes the previous output and takes its plug-ins back, carrying the controller's latest
/// plug-in parameter and step maps onto them.
fn close_previous(player: Player) -> Option<(u32, Plugins)> {
    let (controller, keep) = player.into_parts();
    let steps = controller.plugin_steps().clone();
    let param_info = controller.plugin_params().clone();
    let mut back = keep.and_then(|owner| owner.close());
    // The renderer's own copy is from its build; the controller heard the plug-ins' latest
    // listings and steps since then. Carry those into the replacement renderer.
    if let Some((_, plugins)) = back.as_mut() {
        plugins.set_param_maps(steps, param_info);
    }
    drop(controller);
    back
}

/// Plays `project` with its transport stopped on the output `choice` names (see
/// [`AudioSystem::open`]), from a thread that owns the stream. `previous` is closed first; its
/// plug-ins carry over, reconfigured while quiescent when the sample rate changes.
pub fn open_chosen(
    project: &Project,
    audio: &AudioPool,
    assets: &suhina_engine::DeviceAssets,
    choice: &OutputChoice,
    previous: Option<Player>,
) -> Result<Opened, String> {
    let carried = previous.and_then(close_previous);
    let (project, audio, assets, choice) =
        (project.clone(), audio.clone(), std::sync::Arc::new(assets.clone()), choice.clone());
    let (ready, opened) = mpsc::channel();
    let owner = Owner::start(Arc::clone(&OUTPUT_OCCUPIED), move |owner_requests, closed| {
        let started = (|| {
            let (mut output, device, producer, progress) = open_fitting(&choice)?;
            let (plugins, kept) = match carried {
                Some((rate, mut plugins)) => {
                    if rate != output.sample_rate {
                        plugins.reconfigure(output.sample_rate, std::time::Duration::from_secs(10))?;
                    }
                    (plugins, true)
                }
                _ => (Plugins::new(), false),
            };
            let mut renderer = Renderer::build(
                &project,
                RenderInputs::from_audio(&audio, suhina_session::devices()).with_assets(&assets).with_plugins(plugins),
                output.sample_rate,
                RenderOptions::STOPPED,
            )
            .map_err(|e| e.to_string())?;
            // The input device, when one is chosen: a failure leaves the output playing.
            // Its buffer rides the render thread's block (or, on ASIO, the output's), so
            // the input's delivery and the engine's reads share the device's cycle.
            let input = match input::open(
                &output.host,
                &choice.input,
                output.sample_rate,
                output.asked,
                Arc::clone(&progress),
                output.block,
            ) {
                Ok(Some((stream, ring))) => {
                    renderer.set_audio_input(ring, stream.channels, Arc::clone(&stream.underruns));
                    Some(stream)
                }
                Ok(None) => None,
                Err(e) => {
                    output.notices.push(format!("{e}; there is no audio input"));
                    None
                }
            };
            let mut controller = renderer.controller();
            controller
                .run_stretch_worker(&mut renderer)
                .map_err(|e| format!("could not start the stretch worker: {e}"))?;
            let _ = progress.input_diagnostics.set(renderer.input_diagnostics());
            let stream = output.play(device, renderer, producer, &progress)?;
            output.notices.extend(stream.priority_notice().map(str::to_owned));
            Ok::<_, String>((output, controller, progress, stream, kept, input))
        })();
        match started {
            Ok((output, controller, progress, mut stream, kept, input)) => {
                suhina_plugins::trace!(
                    "audio device opened: {} on {}, {} Hz",
                    output.device_name,
                    output.host,
                    output.sample_rate
                );
                let panel_pending = Arc::new(AtomicBool::new(false));
                let watched = Arc::clone(&progress);
                let live = Live {
                    owner: owner_requests,
                    panel_pending: Arc::clone(&panel_pending),
                    progress,
                    host: output.host.clone(),
                    device: output.device_name.clone(),
                    sample_rate: output.sample_rate,
                    block: output.block,
                    exclusive: output.exclusive,
                    fallback: in_place_of(&choice, &output.host, &output.device_name),
                    channels: output.channels,
                    cue_pair: output.cue_pair(),
                    input: input.as_ref().map(|i| (i.name.clone(), i.channels, Arc::clone(&i.underruns))),
                };
                let notice = (!output.notices.is_empty()).then(|| output.notices.join("; "));
                let mut keep_plugins = false;
                if ready.send(Ok((controller, live, notice, kept))).is_ok() {
                    // Returns once the player, which holds `close`, closes or is dropped.
                    while let Ok(request) = closed.recv() {
                        match request {
                            OwnerRequest::Exchange { mut renderer, reply } => {
                                let next = std::ptr::from_ref(renderer.as_ref());
                                prepare_project_renderer(&mut renderer, output.cue.is_some(), output.block);
                                let exchanged = stream.exchange_renderer(renderer);
                                match &exchanged {
                                    Ok(previous) => suhina_plugins::trace!(
                                        "audio project swap: {:p} -> {next:p}; device retained",
                                        previous.as_ref()
                                    ),
                                    Err(error) => suhina_plugins::trace!("audio project swap failed: {error}"),
                                }
                                let _ = reply.send(exchanged);
                            }
                            OwnerRequest::Close { keep_plugins: keep } => {
                                keep_plugins = keep;
                                break;
                            }
                            OwnerRequest::ControlPanel => {
                                if let Some(device) = &stream.device
                                    && let Err(error) = device.control_panel()
                                {
                                    eprintln!("ASIO control panel: {error}");
                                }
                                panel_pending.store(false, Ordering::Release);
                            }
                            // Asked on this thread, which holds the driver: a size set in
                            // its control panel that the driver did not announce opens the
                            // output again, as a reset it asked for does.
                            OwnerRequest::CheckDriver => {
                                if output.driver_changed() {
                                    watched.fail_because(Failure::DriverChanged);
                                }
                            }
                        }
                    }
                }
                suhina_plugins::trace!("audio device closing: {} on {}", output.device_name, output.host);
                let plugins = stream.close().map(Renderer::into_plugins);
                drop(input);
                if keep_plugins {
                    plugins.map(|plugins| (output.sample_rate, plugins))
                } else {
                    // Plug-in processor destruction can wait for its host. Keep
                    // that work on the audio owner, within the caller's timeout.
                    drop(plugins);
                    None
                }
            }
            Err(e) => {
                let _unheard = ready.send(Err(e));
                None
            }
        }
    })?;
    let (controller, live, notice, plugins_kept) =
        opened.recv().map_err(|_| "the audio thread stopped".to_string())??;
    let player = Player::with_output(controller, Some(Box::new(owner)), Arc::new(live));
    Ok(Opened { player, notice, plugins_kept })
}

/// Whether an output opened on `host`'s `device` plays in place of what `choice` names: the
/// chosen host or device was not there.
fn in_place_of(choice: &OutputChoice, host: &str, device: &str) -> bool {
    choice.host.as_deref().is_some_and(|h| !devices::same_name(h, host))
        || choice.device.as_deref().is_some_and(|d| !devices::same_name(d, device))
}

/// Whether the host and device `choice` names can be found now. Only names are read, no
/// formats, so it is quick; an ASIO host is not looked at while an ASIO stream is open (one
/// driver at a time). Runs on a thread of its own ([`DeviceOutput::chosen_present`]).
fn chosen_device_present(choice: &OutputChoice) -> bool {
    let id = match &choice.host {
        Some(name) => match cpal::available_hosts().into_iter().find(|h| devices::same_name(h.name(), name)) {
            Some(id) => id,
            None => return false,
        },
        None => devices::default_host_id(),
    };
    let Some(device) = &choice.device else { return true };
    if id.name() == "ASIO" && ASIO_OPEN.load(Ordering::Acquire) {
        return false;
    }
    let Ok(host) = cpal::host_from_id(id) else { return false };
    host.output_devices().is_ok_and(|mut list| list.any(|d| devices::named(&d, device)))
}

/// The background look for the chosen device: one at a time, its answer kept for the next ask.
#[derive(Default)]
struct Watch {
    looking: bool,
    answer: Option<(OutputChoice, bool)>,
}

/// How long after a look for the devices' names the next one starts.
const NAMES_LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// The background look for the devices' names: one at a time, each [`NAMES_LOOK_EVERY`] at most.
#[derive(Default)]
struct NamesWatch {
    looking: bool,
    started: Option<std::time::Instant>,
    answer: Option<Vec<String>>,
}

impl NamesWatch {
    /// Whether the next look is due at `now`.
    fn due(&self, now: std::time::Instant) -> bool {
        !self.looking && self.started.is_none_or(|started| now.duration_since(started) >= NAMES_LOOK_EVERY)
    }
}

/// The system's audio devices for the session ([`AudioSystem`]): the hosts cpal offers here
/// and opening a project on the device chosen.
#[derive(Default)]
pub struct DeviceOutput {
    watch: Arc<std::sync::Mutex<Watch>>,
    names: Arc<std::sync::Mutex<NamesWatch>>,
}

impl DeviceOutput {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AudioSystem for DeviceOutput {
    fn hosts(&self) -> Vec<HostInfo> {
        devices::list_hosts()
    }

    fn open(
        &self,
        project: &Project,
        audio: &AudioPool,
        assets: &suhina_engine::DeviceAssets,
        choice: &OutputChoice,
        previous: Option<Player>,
    ) -> Result<Opened, String> {
        open_chosen(project, audio, assets, choice, previous)
    }

    /// Gives the answer of the last look for `choice`'s device, once, and starts the next look
    /// on a thread of its own, so the caller never waits for the system's device list.
    fn chosen_present(&self, choice: &OutputChoice) -> Option<bool> {
        let Ok(mut watch) = self.watch.lock() else { return None };
        let answer = watch.answer.take().filter(|(asked, _)| asked == choice).map(|(_, present)| present);
        if !watch.looking {
            let (shared, choice) = (Arc::clone(&self.watch), choice.clone());
            let look = move || {
                let present = chosen_device_present(&choice);
                if let Ok(mut watch) = shared.lock() {
                    watch.answer = Some((choice, present));
                    watch.looking = false;
                }
            };
            watch.looking = std::thread::Builder::new().name("suhina-device-watch".into()).spawn(look).is_ok();
        }
        answer
    }

    /// Gives the answer of the last look, once, and starts the next one when it is due, on a thread
    /// of its own, so the caller never waits for the system's device list.
    fn device_names(&self) -> Option<Vec<String>> {
        let Ok(mut watch) = self.names.lock() else { return None };
        let answer = watch.answer.take();
        let now = std::time::Instant::now();
        if watch.due(now) {
            let shared = Arc::clone(&self.names);
            let look = move || {
                let names = devices::device_names();
                if let Ok(mut watch) = shared.lock() {
                    watch.answer = Some(names);
                    watch.looking = false;
                }
            };
            watch.started = Some(now);
            watch.looking = std::thread::Builder::new().name("suhina-device-names".into()).spawn(look).is_ok();
        }
        answer
    }
}

/// The device's stream: its callback takes what the render thread put in the ring, and
/// silence (counted as an underrun) for what is not there yet, and measures the latency.
fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    cue: Option<usize>,
    mut ring: Ring,
    progress: &Arc<Progress>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels);
    let sample_rate = config.sample_rate;
    let mut scratch = vec![0.0f32; MAX_DEVICE_FRAMES * RING_CHANNELS];
    let on_data = Arc::clone(progress);
    let on_error = Arc::clone(progress);
    let mut envelope = transition::Envelope::new(sample_rate);

    device
        .build_output_stream(
            config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                let timestamp = info.timestamp();
                let device_delay = timestamp.playback.duration_since(timestamp.callback);
                let queued = ring.slots() / RING_CHANNELS;
                on_data.set_callback_frames(data.len() / channels.max(1));
                on_data.set_latency(measure_latency(queued, device_delay, sample_rate));
                for block in data.chunks_mut(MAX_DEVICE_FRAMES * channels) {
                    let frames = block.len() / channels;
                    let Some(ringed) = scratch.get_mut(..frames * RING_CHANNELS) else { return };
                    read_device_ring(&mut ring, ringed, &on_data, &mut envelope, device_delay);
                    write_frames(block, channels, ringed, cue);
                    on_data.add_frames(frames);
                }
            },
            move |err: cpal::Error| match err.kind() {
                // The driver was late (an ASIO overload): heard as a dropout, counted as one.
                cpal::ErrorKind::Xrun => {
                    on_error.underruns.fetch_add(1, Ordering::Relaxed);
                }
                // Rerouted to the new default device, or no real-time rights: it plays on.
                cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied => {}
                // A reset the driver asked for, a device gone: the output is opened again.
                _ => on_error.fail_because(Failure::of(&err)),
            },
            None,
        )
        .map_err(|e| format!("could not open audio output {device}: {e}"))
}

/// Writes ring frames (main left and right, cue left and right) into a device buffer with any
/// channel count, as [`channel_sample`] maps them: the main output on channels 1 and 2 (mono
/// gets the average), the cue on its pair from channel `cue`, silence on the rest.
fn write_frames<T: SizedSample + FromSample<f32>>(out: &mut [T], channels: usize, ringed: &[f32], cue: Option<usize>) {
    if channels == 0 {
        return;
    }
    for (frame, ring_frame) in out.chunks_mut(channels).zip(ringed.as_chunks::<RING_CHANNELS>().0) {
        for (channel, sample) in frame.iter_mut().enumerate() {
            *sample = T::from_sample(channel_sample(ring_frame, channels, channel, cue));
        }
    }
}

/// Says that `device`, with `channels` output channels, has no cue `pair`, so the cue plays
/// with the main output.
fn cue_missing(device: &str, pair: u16, channels: u16) -> String {
    let (first, second) = suhina_session::audio::cue_channels(pair);
    format!("{device} has {channels} output channels, not {first}/{second}; the cue plays with the main output")
}

#[cfg(test)]
mod tests;
