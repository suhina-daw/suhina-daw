// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Plug-in slots in the renderer (ADR 0006) with stand-in processors: effects and instruments,
//! a plug-in that misses its deadline or is gone, latency compensation, processors arriving
//! while playing and carried through edits.

use crate::{RenderInputs, RenderOptions, render_offline_from};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use suhina_device_api::NoteEvent;
use suhina_model::*;

use crate::chain_tests::{BEAT, SR, blocks, device, left, max_diff, note, peak, project};
use crate::{
    AudioPool, OFFLINE_TIMEOUT, PluginHeld, PluginProcessor, PluginSlotInfo, Plugins, Renderer, Sent, SongPosition,
    plugin_devices, render_offline,
};

/// What a stand-in plug-in does with a block.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Behavior {
    /// Scales the sound.
    Gain(f32),
    /// Plays a constant 0.5 on both sides from each note on until its note off.
    Instrument,
    /// As [`Behavior::Instrument`], but ignores an all-notes-off: a voice ends only on its own
    /// note off, as in many plug-ins.
    Deaf,
    /// As [`Behavior::Instrument`], but applies an all-notes-off after the block's notes, as a
    /// plug-in that applies controller changes to the whole block: notes that start in that
    /// block are silenced too.
    WholeBlock,
    /// Delays the sound by this many frames, as a plug-in with latency does.
    Delay(usize),
    /// Never answers.
    Gone,
    /// Plays 1.0 on both sides for its first this many frames, then silence, whatever comes in:
    /// an ARA renderer playing its regions (#990).
    Render(usize),
    /// Plays 1.0 on both sides from the first frame to before the second, silence elsewhere: an
    /// ARA renderer whose region is there.
    RenderSpan(usize, usize),
}

struct Stand {
    behavior: Behavior,
    /// Bit `k`: key `k` sounds.
    sounding: u128,
    history: Vec<f32>,
    /// Every event it got, with its frame in the renderer's output.
    seen: Arc<std::sync::Mutex<Vec<(usize, NoteEvent)>>>,
    /// Frames it has processed.
    frames: usize,
    /// Set false to make it stop answering.
    answering: Arc<AtomicBool>,
    dropped: Arc<AtomicUsize>,
    /// The song's place it was told of with each block.
    songs: Arc<std::sync::Mutex<Vec<SongPosition>>>,
}

impl Stand {
    fn new(behavior: Behavior) -> Self {
        Self {
            behavior,
            sounding: 0,
            history: Vec::new(),
            seen: Arc::default(),
            frames: 0,
            answering: Arc::new(AtomicBool::new(true)),
            dropped: Arc::default(),
            songs: Arc::default(),
        }
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

impl PluginProcessor for Stand {
    fn transport(&mut self, song: &SongPosition) {
        if let Ok(mut songs) = self.songs.lock() {
            songs.push(*song);
        }
    }

    fn process(&mut self, buffer: &mut [f32], events: &[(usize, NoteEvent)], _timeout: Duration) -> bool {
        if !self.answering.load(Ordering::SeqCst) {
            return false;
        }
        if let Ok(mut seen) = self.seen.lock() {
            seen.extend(events.iter().map(|&(at, e)| (self.frames + at, e)));
        }
        let frames = buffer.len() / 2;
        match self.behavior {
            Behavior::Gain(gain) => buffer.iter_mut().for_each(|s| *s *= gain),
            Behavior::Instrument | Behavior::Deaf | Behavior::WholeBlock => {
                let whole_off =
                    self.behavior == Behavior::WholeBlock && events.iter().any(|(_, e)| *e == NoteEvent::AllNotesOff);
                let mut next = events.iter().peekable();
                for (frame, pair) in buffer.chunks_mut(2).enumerate() {
                    while let Some((_, event)) = next.next_if(|(at, _)| *at <= frame) {
                        match *event {
                            NoteEvent::On { key, .. } if key < 128 => self.sounding |= 1 << key,
                            NoteEvent::Off { key, .. } if key < 128 => self.sounding &= !(1 << key),
                            NoteEvent::AllNotesOff if self.behavior == Behavior::Instrument => self.sounding = 0,
                            _ => {}
                        }
                    }
                    if whole_off {
                        self.sounding = 0;
                    }
                    let value = if self.sounding != 0 { 0.5 } else { 0.0 };
                    pair.iter_mut().for_each(|s| *s = value);
                }
            }
            Behavior::Delay(by) => {
                // `history` holds the last `by` frames.
                if self.history.len() != by * 2 {
                    self.history = vec![0.0; by * 2];
                }
                for pair in buffer.chunks_mut(2) {
                    self.history.extend_from_slice(pair);
                    let oldest: Vec<f32> = self.history.drain(..2).collect();
                    pair.copy_from_slice(&oldest);
                }
            }
            Behavior::Gone => return false,
            Behavior::Render(until) => {
                for (frame, pair) in buffer.chunks_mut(2).enumerate() {
                    let value = if self.frames + frame < until { 1.0 } else { 0.0 };
                    pair.iter_mut().for_each(|s| *s = value);
                }
            }
            Behavior::RenderSpan(from, until) => {
                for (frame, pair) in buffer.chunks_mut(2).enumerate() {
                    let value = if (from..until).contains(&(self.frames + frame)) { 1.0 } else { 0.0 };
                    pair.iter_mut().for_each(|s| *s = value);
                }
            }
        }
        self.frames += frames;
        true
    }
}

fn plug(kind: DeviceKind) -> Device {
    let mut d = device("plug-in", &[]);
    d.kind = kind;
    d
}

fn vst3() -> DeviceKind {
    DeviceKind::Vst3 { id: "565354416263646566".into() }
}

/// The plug-ins of `project` (in order) running in `stands`.
fn plugins(project: &Project, stands: Vec<(Stand, PluginSlotInfo)>) -> Plugins {
    let mut plugins = Plugins::new();
    for (found, (stand, info)) in plugin_devices(project).into_iter().zip(stands) {
        plugins.insert(found.key, info, Box::new(stand));
    }
    plugins
}

const EFFECT: PluginSlotInfo = PluginSlotInfo { instrument: false, note_instances: false, latency: 0 };
const INSTRUMENT: PluginSlotInfo = PluginSlotInfo { instrument: true, note_instances: false, latency: 0 };

#[test]
fn disabled_hosted_instrument_silences_upstream_sound_and_retains_state() {
    let mut instrument = plug(vst3());
    instrument.state = Some(b"saved preset".to_vec().into());
    instrument.enabled = false;
    let mut p = project(vec![note(0., 1., 60)], 1., vec![device("fm-synth", &[]), instrument]);
    for enabled in [false, true] {
        p.channels[0].devices[1].enabled = enabled;
        let stand = Stand::new(Behavior::Instrument);
        let seen = Arc::clone(&stand.seen);
        let out = render_offline_from(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
            SR,
            512,
            None,
        )
        .unwrap();
        if enabled {
            assert!(peak(&out) > 0.4);
        } else {
            assert_eq!(peak(&out), 0.);
            assert!(!seen.lock().unwrap().iter().any(|(_, e)| matches!(e, NoteEvent::On { .. })));
        }
        assert_eq!(p.channels[0].devices[1].state.as_deref(), Some(b"saved preset".as_slice()));
    }
}

#[test]
fn a_hosted_instrument_enabled_during_playback_receives_later_notes() {
    let mut instrument = plug(vst3());
    instrument.enabled = false;
    let mut p = project(vec![note(0., 0.25, 60), note(1., 0.25, 64), note(2., 0.25, 67)], 4., vec![instrument]);
    p.assign_ids().unwrap();
    let stand = Stand::new(Behavior::Instrument);
    let seen = Arc::clone(&stand.seen);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    assert_eq!(peak(&blocks(&mut renderer, 25, 480)), 0.);
    p.channels[0].devices[0].enabled = true;
    controller.update(&p).unwrap();
    assert!(peak(&blocks(&mut renderer, 100, 480)) > 0.4);
    assert!(seen.lock().unwrap().iter().any(|(_, e)| matches!(e, NoteEvent::On { key: 64, .. })));
}

/// An EQ after a VST3 instrument rings what the EQ output: its defaults are flat, so its
/// output is the plug-in's (docs/spec/eq.md › The panel › The analyser).
#[test]
fn an_eq_after_a_plug_in_rings_its_output() {
    let p = project(vec![note(0.0, 8.0, 60)], 8.0, vec![plug(vst3()), device("eq", &[])]);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(Stand::new(Behavior::Instrument), INSTRUMENT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.controller().meter_monitor_arc();
    monitor.spectrum().watch(1, TrackId(1), 1);
    let out = blocks(&mut renderer, 4, 480);
    assert!(peak(&out) > 0.4, "the plug-in instrument plays 0.5");
    let (samples, valid) = monitor.spectrum().samples(TrackId(1), 1).expect("the EQ's ring has output");
    assert!(valid >= 4 * 480, "{valid} frames of a 4-block play");
    assert!(
        samples.iter().any(|&s| s.abs() > 0.25),
        "the EQ's output is in its ring, peak {}",
        samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    );
}

#[test]
fn a_plug_in_effect_processes_the_tracks_sound() {
    let notes = vec![note(0.0, 2.0, 69)];
    let p = project(notes.clone(), 2.0, vec![plug(vst3())]);
    let dry =
        render_offline(&project(notes, 2.0, vec![device("utility", &[])]), SR, 512, suhina_device_registry::factory())
            .unwrap();
    let wet = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(Stand::new(Behavior::Gain(0.5)), EFFECT)])),
        SR,
        512,
        None,
    )
    .unwrap();
    assert_eq!(wet.len(), dry.len());
    let half: Vec<f32> = dry.iter().map(|s| s * 0.5).collect();
    assert!(max_diff(&wet, &half) < 1e-6, "{}", max_diff(&wet, &half));

    // A plug-in with built-in effects and instruments around it: one after the other.
    let p = project(vec![note(0.0, 2.0, 69)], 2.0, vec![device("utility", &[("gain", -6.0206)]), plug(vst3())]);
    let both = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(Stand::new(Behavior::Gain(0.5)), EFFECT)])),
        SR,
        333,
        None,
    )
    .unwrap();
    let quarter: Vec<f32> = dry.iter().map(|s| s * 0.25).collect();
    assert!(max_diff(&both, &quarter) < 1e-4, "{}", max_diff(&both, &quarter));
}

#[test]
fn a_plug_in_is_told_the_loop_in_beats_and_in_seconds_through_the_tempo_map() {
    // 120 BPM to beat 4, then 60: the loop from beat 2 to 8 is 1 s to 2 s + 4 s.
    let mut p = project(vec![note(0.0, 1.0, 60)], 8.0, vec![plug(vst3())]);
    p.transport.tempo_changes = vec![TempoPoint { beat: 4.0, bpm: 60.0, ramp: false }].into();
    p.transport.loop_range = Some(LoopRange { start: 2.0, end: 8.0 });
    p.transport.loop_enabled = true;
    let stand = Stand::new(Behavior::Gain(1.0));
    let songs = Arc::clone(&stand.songs);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, EFFECT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    blocks(&mut renderer, 1, 512);
    let song = *songs.lock().unwrap().first().expect("told of the song");
    assert_eq!(song.cycle, Some((2.0, 8.0)));
    let (start, end) = song.cycle_seconds.expect("in seconds too");
    assert!((start - 1.0).abs() < 1e-3 && (end - 6.0).abs() < 1e-3, "{start} to {end}");
}

#[test]
fn an_offline_render_plays_through_the_loop_and_tells_plug_ins_of_no_cycle() {
    // A render does not repeat the loop (#873): the plug-ins see a song that plays straight on.
    let mut p = project(vec![note(0.0, 1.0, 60)], 8.0, vec![plug(vst3())]);
    p.transport.loop_range = Some(LoopRange { start: 2.0, end: 8.0 });
    p.transport.loop_enabled = true;
    let stand = Stand::new(Behavior::Gain(1.0));
    let songs = Arc::clone(&stand.songs);
    render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, EFFECT)])),
        SR,
        512,
        None,
    )
    .unwrap();
    let songs = songs.lock().unwrap();
    assert!(!songs.is_empty(), "told of the song");
    assert!(songs.iter().all(|song| song.cycle.is_none() && song.cycle_seconds.is_none()));
}

/// The user's case: live MIDI into the armed track, the VST3 instrument playing, and the EQ
/// after it — with the transport stopped, as monitoring plays. The EQ's defaults are flat, so
/// its output is the plug-in's (docs/spec/eq.md › The panel › The analyser).
#[test]
fn an_eq_hears_live_notes_after_a_plug_in_with_the_transport_stopped() {
    use crate::{LaunchCommand, LiveEvent};
    let p = project(Vec::new(), 1.0, vec![plug(vst3()), device("eq", &[])]);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(Stand::new(Behavior::Instrument), INSTRUMENT)])),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let monitor = controller.meter_monitor_arc();
    let spectrum = monitor.spectrum();
    spectrum.watch(1, TrackId(1), 1);
    controller.send(LaunchCommand::SetArmed { track: TrackId(1), armed: true, input: Default::default() }).unwrap();
    blocks(&mut renderer, 1, 256);
    let mut live = controller.take_live_input().unwrap();
    live.send(LiveEvent::NoteOn { key: 60, velocity: 1.0 });
    let out = blocks(&mut renderer, 4, 256);
    assert!(peak(&out) > 0.4, "the live note plays through the plug-in");
    let (samples, valid) = spectrum.samples(TrackId(1), 1).expect("the EQ's ring has output");
    assert!(valid > 0);
    assert!(
        samples.iter().any(|&s| s.abs() > 0.25),
        "the EQ's output is in its ring, peak {}",
        samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    );
}

#[test]
fn a_plug_in_instrument_gets_the_notes_at_their_frames() {
    let p = project(vec![note(0.0, 1.0, 60), note(1.5, 0.25, 64)], 2.0, vec![plug(vst3())]);
    let seen: Arc<std::sync::Mutex<Vec<(usize, NoteEvent)>>> = Arc::default();
    for block in [64, 512, 1_000] {
        let mut stand = Stand::new(Behavior::Instrument);
        stand.seen = Arc::clone(&seen);
        let out = render_offline_from(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
            SR,
            block,
            None,
        )
        .unwrap();
        let out = left(&out);
        let second = BEAT * 3 / 2;
        // No sine voices: the plug-in plays the notes, at the track's unity gain.
        assert!((out[0] - 0.5).abs() < 1e-6, "block {block}: {}", out[0]);
        assert_eq!(out[BEAT - 1], out[0]);
        assert_eq!(out[BEAT], 0.0, "released on its frame");
        assert_eq!(out[second - 1], 0.0);
        assert!(out[second] > 0.0, "the second note starts on its frame");
        let events = std::mem::take(&mut *seen.lock().unwrap());
        let ons: Vec<usize> =
            events.iter().filter(|(_, e)| matches!(e, NoteEvent::On { .. })).map(|(at, _)| *at).collect();
        assert_eq!(ons, [0, second], "block {block}");
    }
}

/// A plug-in instrument on an armed track gets what a MIDI controller plays besides notes: its
/// controllers, pitch bend and channel pressure (#812).
#[test]
fn a_plug_in_instrument_on_an_armed_track_gets_live_controllers() {
    use crate::{LaunchCommand, LiveEvent};
    let p = project(Vec::new(), 1.0, vec![plug(vst3())]);
    let stand = Stand::new(Behavior::Instrument);
    let seen = Arc::clone(&stand.seen);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut live = controller.take_live_input().unwrap();
    controller.send(LaunchCommand::SetArmed { track: TrackId(1), armed: true, input: Default::default() }).unwrap();
    blocks(&mut renderer, 1, 256);
    live.send(LiveEvent::NoteOn { key: 60, velocity: 1.0 });
    live.send(LiveEvent::PitchBend(0.5));
    live.send(LiveEvent::Controller { number: 1, value: 1.0 });
    live.send(LiveEvent::Pressure(0.25));
    blocks(&mut renderer, 4, 256);
    let got: Vec<NoteEvent> = seen.lock().unwrap().iter().map(|(_, e)| *e).collect();
    for wanted in [
        NoteEvent::On { key: 60, velocity: 1.0 },
        NoteEvent::PitchBend(0.5),
        NoteEvent::Controller { number: 1, value: 1.0 },
        NoteEvent::Pressure(0.25),
    ] {
        assert!(got.contains(&wanted), "{wanted:?} missing from {got:?}");
    }
}

/// A track that stops hearing a controller, disarmed or its port closed, has the pitch bend
/// and pressure it was given set back, so its instrument is not left bent or pressed (#812); a
/// source that never moved them sends nothing.
#[test]
fn letting_go_of_a_controller_sets_its_pitch_bend_and_pressure_back() {
    use crate::{LaunchCommand, LiveEvent};
    let bent_after = |let_go: &dyn Fn(&mut crate::Controller, &mut crate::LiveSender), moved: bool| {
        let p = project(Vec::new(), 1.0, vec![plug(vst3())]);
        let stand = Stand::new(Behavior::Instrument);
        let seen = Arc::clone(&stand.seen);
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
            SR,
            RenderOptions::STOPPED,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let mut live = controller.take_live_input().unwrap();
        controller.send(LaunchCommand::SetArmed { track: TrackId(1), armed: true, input: Default::default() }).unwrap();
        blocks(&mut renderer, 1, 256);
        live.send(LiveEvent::NoteOn { key: 60, velocity: 1.0 });
        if moved {
            live.send(LiveEvent::PitchBend(0.5));
            live.send(LiveEvent::Pressure(0.25));
        }
        blocks(&mut renderer, 2, 256);
        seen.lock().unwrap().clear();
        let_go(&mut controller, &mut live);
        blocks(&mut renderer, 2, 256);
        let got: Vec<NoteEvent> = seen.lock().unwrap().iter().map(|(_, e)| *e).collect();
        got
    };
    let disarm = |controller: &mut crate::Controller, _: &mut crate::LiveSender| {
        controller
            .send(LaunchCommand::SetArmed { track: TrackId(1), armed: false, input: Default::default() })
            .unwrap();
    };
    let close = |_: &mut crate::Controller, live: &mut crate::LiveSender| {
        live.send(LiveEvent::AllNotesOff);
    };
    for (what, let_go) in [("disarmed", &disarm as &dyn Fn(&mut _, &mut _)), ("port closed", &close)] {
        let got = bent_after(let_go, true);
        for wanted in [NoteEvent::PitchBend(0.0), NoteEvent::Pressure(0.0)] {
            assert!(got.contains(&wanted), "{what}: {wanted:?} missing from {got:?}");
        }
        let got = bent_after(let_go, false);
        assert!(
            !got.iter().any(|e| matches!(e, NoteEvent::PitchBend(_) | NoteEvent::Pressure(_))),
            "{what}, never moved: {got:?}"
        );
    }
}

/// Splits blocks, and refuses one unless it may wait (an offline render), as a host still
/// busy with an earlier block does; a block let through plays as an effect that silences the
/// sound, or an instrument that plays 0.5.
struct Busy {
    instrument: bool,
    sends: Arc<AtomicUsize>,
    processes: Arc<AtomicUsize>,
    /// The patience each block was handed over with.
    patience: Arc<std::sync::Mutex<Vec<Duration>>>,
}

impl Busy {
    fn new(instrument: bool) -> Self {
        Self { instrument, sends: Arc::default(), processes: Arc::default(), patience: Arc::default() }
    }
}

impl PluginProcessor for Busy {
    fn process(&mut self, _: &mut [f32], _: &[(usize, NoteEvent)], _: Duration) -> bool {
        self.processes.fetch_add(1, Ordering::SeqCst);
        false
    }
    fn send(&mut self, _: &[f32], _: &[(usize, NoteEvent)], patience: Duration) -> Sent {
        self.sends.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut seen) = self.patience.lock() {
            seen.push(patience);
        }
        if patience.is_zero() { Sent::Refused } else { Sent::Out }
    }
    fn wait(&mut self, buffer: &mut [f32], _: Duration) -> bool {
        buffer.fill(if self.instrument { 0.5 } else { 0.0 });
        true
    }
}

#[test]
fn a_block_a_plug_in_refuses_is_one_miss_and_is_not_run_again() {
    let notes = vec![note(0.0, 4.0, 69)];
    let dry_project = project(notes.clone(), 4.0, vec![device("utility", &[])]);
    let mut dry = Renderer::build(
        &dry_project,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let dry = blocks(&mut dry, 20, 480);
    let p = project(notes, 4.0, vec![plug(vst3())]);
    let busy = Busy::new(false);
    let (sends, processes, patience) =
        (Arc::clone(&busy.sends), Arc::clone(&busy.processes), Arc::clone(&busy.patience));
    let mut plugins = Plugins::new();
    plugins.insert(plugin_devices(&p)[0].key, EFFECT, Box::new(busy));
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let out = blocks(&mut renderer, 20, 480);
    assert_eq!(sends.load(Ordering::SeqCst), 20, "one hand-over a block");
    assert!(patience.lock().unwrap().iter().all(|p| p.is_zero()), "in real time nothing waits for a busy host");
    assert_eq!(processes.load(Ordering::SeqCst), 0, "a refused block is not run again");
    // Each block here is one round trip, so one miss a block.
    assert_eq!(renderer.graph.chains[0].missed(), 20, "one miss a round trip");
    assert_eq!(renderer.controller().plugin_time(), (20, 0), "refused blocks publish busy, not completed trips");
    // The effect is skipped: the dry sound.
    assert!(max_diff(&out, &dry) < 1e-6);
}

/// An instrument whose block is refused is silent for it, as when it misses its deadline.
#[test]
fn an_instrument_that_refuses_a_block_is_silent_for_it() {
    let p = project(vec![note(0.0, 4.0, 60)], 4.0, vec![plug(vst3())]);
    let busy = Busy::new(true);
    let mut plugins = Plugins::new();
    plugins.insert(plugin_devices(&p)[0].key, INSTRUMENT, Box::new(busy));
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let out = blocks(&mut renderer, 10, 480);
    assert_eq!(peak(&out), 0.0, "no sine voice, no plug-in sound: silence");
    assert_eq!(renderer.graph.chains[0].missed(), 10);
}

/// An offline render waits for a host busy with an earlier block (up to `OFFLINE_TIMEOUT`), so
/// no block is lost to it: what a restarted host refuses in real time, an offline render gets
/// through (ADR 0006, decision 4).
#[test]
fn an_offline_render_waits_for_a_busy_plug_in_and_loses_no_block() {
    let notes = vec![note(0.0, 2.0, 69)];
    for (instrument, info) in [(false, EFFECT), (true, INSTRUMENT)] {
        let p = project(notes.clone(), 2.0, vec![plug(vst3())]);
        let busy = Busy::new(instrument);
        let (processes, patience) = (Arc::clone(&busy.processes), Arc::clone(&busy.patience));
        let mut plugins = Plugins::new();
        plugins.insert(plugin_devices(&p)[0].key, info, Box::new(busy));
        let out = render_offline_from(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
            SR,
            480,
            None,
        )
        .unwrap();
        let patience = patience.lock().unwrap().clone();
        assert!(!patience.is_empty());
        assert!(patience.iter().all(|p| *p == OFFLINE_TIMEOUT), "offline every block may wait");
        assert_eq!(processes.load(Ordering::SeqCst), 0);
        if instrument {
            // The plug-in played every block: 0.5 throughout the notes' length.
            assert!((left(&out)[0] - 0.5).abs() < 1e-6);
            assert!((left(&out)[BEAT * 2 - 1] - 0.5).abs() < 1e-6);
        } else {
            assert_eq!(peak(&out), 0.0, "every block went through the silencing effect");
        }
    }
}

/// A processor that does not split blocks (the trait's default `send`) runs each block with
/// `process`, in real time and offline.
#[test]
fn a_processor_that_cannot_split_blocks_runs_them_whole() {
    struct Whole {
        processes: Arc<AtomicUsize>,
    }
    impl PluginProcessor for Whole {
        fn process(&mut self, buffer: &mut [f32], _: &[(usize, NoteEvent)], _: Duration) -> bool {
            self.processes.fetch_add(1, Ordering::SeqCst);
            buffer.fill(0.0);
            true
        }
    }
    let p = project(vec![note(0.0, 4.0, 69)], 4.0, vec![plug(vst3())]);
    let processes = Arc::new(AtomicUsize::new(0));
    let mut plugins = Plugins::new();
    plugins.insert(plugin_devices(&p)[0].key, EFFECT, Box::new(Whole { processes: Arc::clone(&processes) }));
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let out = blocks(&mut renderer, 10, 480);
    assert_eq!(processes.load(Ordering::SeqCst), 10, "one process a block");
    assert_eq!(peak(&out), 0.0);
    assert_eq!(renderer.graph.chains[0].missed(), 0);

    let processes = Arc::new(AtomicUsize::new(0));
    let mut plugins = Plugins::new();
    plugins.insert(plugin_devices(&p)[0].key, EFFECT, Box::new(Whole { processes: Arc::clone(&processes) }));
    let out = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        480,
        None,
    )
    .unwrap();
    assert!(processes.load(Ordering::SeqCst) > 0);
    assert_eq!(peak(&out), 0.0);
}

#[test]
fn a_plug_in_that_misses_passes_the_sound_or_stays_silent_and_the_engine_plays_on() {
    let notes = vec![note(0.0, 4.0, 69)];
    let dry_project = project(notes.clone(), 4.0, vec![device("utility", &[])]);
    let mut dry = Renderer::build(
        &dry_project,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let dry = blocks(&mut dry, 40, 480);

    let p = project(notes.clone(), 4.0, vec![plug(vst3())]);
    let effect = Stand::new(Behavior::Gain(0.5));
    let answering = Arc::clone(&effect.answering);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(effect, EFFECT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut out = blocks(&mut renderer, 20, 480);
    answering.store(false, Ordering::SeqCst);
    out.extend(blocks(&mut renderer, 20, 480));
    let at = 20 * 480 * 2;
    let half: Vec<f32> = dry[..at].iter().map(|s| s * 0.5).collect();
    assert!(max_diff(&out[..at], &half) < 1e-6);
    // A crashed or hung effect: the dry sound, every block, without waiting.
    assert!(max_diff(&out[at..], &dry[at..]) < 1e-6);
    assert_eq!(renderer.graph.chains[0].missed(), 20);

    // An instrument that is gone is silent; a track without one still plays.
    let p = project(notes, 4.0, vec![plug(vst3())]);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(Stand::new(Behavior::Gone), INSTRUMENT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    assert_eq!(peak(&blocks(&mut renderer, 20, 480)), 0.0);
}

#[test]
fn a_disabled_or_missing_plug_in_passes_the_sound_through() {
    let notes = vec![note(0.0, 1.0, 60)];
    let plain = render_offline(
        &project(notes.clone(), 1.0, vec![device("utility", &[])]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap();
    let mut off = plug(vst3());
    off.enabled = false;
    let p = project(notes.clone(), 1.0, vec![off]);
    let out = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(Stand::new(Behavior::Gain(0.0)), EFFECT)])),
        SR,
        512,
        None,
    )
    .unwrap();
    assert!(max_diff(&out, &plain) < 1e-6);
    // Missing: no slot at all, the track plays as if it were not there.
    let p = project(notes, 1.0, vec![plug(vst3())]);
    let bare = render_offline(&p, SR, 512, suhina_device_registry::factory()).unwrap();
    assert!(peak(&bare) > 0.1);
}

/// `notes` on two tracks: the first with `devices`, the second with a utility.
fn two_tracks(notes: Vec<Note>, devices: Vec<Device>) -> Project {
    let mut p = project(notes, 2.0, devices);
    let mut track = p.tracks[0].clone();
    track.id = TrackId(2);
    track.channel = Some(ChannelId(2));
    let mut channel = p.channels[0].clone();
    channel.id = ChannelId(2);
    channel.devices = vec![device("utility", &[])];
    let mut lane = p.arrangement.lanes[0].clone();
    lane.track = Some(TrackId(2));
    p.tracks.push(track);
    p.channels.push(channel);
    p.arrangement.lanes.push(lane);
    p.launcher.columns.clear();
    p
}

#[test]
fn latency_compensation_lines_every_track_up_with_the_slowest() {
    const LATENCY: usize = 300;
    let p = two_tracks(vec![note(0.0, 1.0, 69)], vec![plug(vst3())]);
    let out = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(
            &p,
            vec![(Stand::new(Behavior::Delay(LATENCY)), PluginSlotInfo { latency: LATENCY as u32, ..EFFECT })],
        )),
        SR,
        256,
        None,
    )
    .unwrap();
    // Both tracks play the same note: lined up, the sum is twice one track, delayed by the
    // latency.
    let one = render_offline(
        &project(vec![note(0.0, 1.0, 69)], 2.0, vec![device("utility", &[])]),
        SR,
        256,
        suhina_device_registry::factory(),
    )
    .unwrap();
    let out = left(&out);
    let one = left(&one);
    assert!(peak(&out[..LATENCY]) == 0.0, "everything waits for the slowest track");
    let doubled: Vec<f32> = one[..BEAT].iter().map(|s| s * 2.0).collect();
    assert!(max_diff(&out[LATENCY..LATENCY + BEAT], &doubled) < 1e-5);
    let renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(
            &p,
            vec![(Stand::new(Behavior::Gone), PluginSlotInfo { latency: LATENCY as u32, ..EFFECT })],
        )),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    assert_eq!(renderer.latency(), LATENCY as u32);
}

#[test]
fn a_plug_in_arrives_while_playing_and_stays_through_edits_and_restarts() {
    let notes = vec![note(0.0, 8.0, 69)];
    let p = project(notes.clone(), 8.0, vec![plug(vst3())]);
    let key = plugin_devices(&p)[0].key;
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut info = std::collections::HashMap::new();
    info.insert(key, EFFECT);
    controller.set_plugin_info(info);
    // Before it has loaded, the plug-in is not there: the sound passes.
    let before = blocks(&mut renderer, 5, 480);
    assert!(peak(&before) > 0.1);
    // The plug-in loads: it waits for a graph with its slot, then plays.
    let first = Stand::new(Behavior::Gain(0.0));
    let first_dropped = Arc::clone(&first.dropped);
    controller.send_plugin(key, Box::new(first)).unwrap();
    blocks(&mut renderer, 2, 480);
    controller.update(&p).unwrap();
    blocks(&mut renderer, 2, 480);
    assert_eq!(peak(&blocks(&mut renderer, 5, 480)), 0.0, "the plug-in silences the track");

    // An edit around it (a device added in front) keeps it running.
    let mut edited = p.clone();
    edited.channels[0].devices.insert(0, device("utility", &[]));
    controller.update(&edited).unwrap();
    assert_eq!(peak(&blocks(&mut renderer, 5, 480)), 0.0);
    controller.collect();
    assert_eq!(first_dropped.load(Ordering::SeqCst), 0, "the plug-in carried over");

    // A restarted plug-in replaces it; the old one goes back to be dropped off the audio
    // thread.
    controller.send_plugin(key, Box::new(Stand::new(Behavior::Gain(1.0)))).unwrap();
    assert!(peak(&blocks(&mut renderer, 5, 480)) > 0.1);
    controller.collect();
    assert_eq!(first_dropped.load(Ordering::SeqCst), 1);

    // Removing the device ends it with the graph it was in.
    let mut removed = edited.clone();
    removed.channels[0].devices.remove(1);
    let second_dropped = {
        let stand = Stand::new(Behavior::Gain(1.0));
        let dropped = Arc::clone(&stand.dropped);
        controller.send_plugin(key, Box::new(stand)).unwrap();
        dropped
    };
    blocks(&mut renderer, 2, 480);
    controller.update(&removed).unwrap();
    blocks(&mut renderer, 4, 480);
    controller.update(&removed).unwrap();
    blocks(&mut renderer, 4, 480);
    controller.collect();
    assert_eq!(second_dropped.load(Ordering::SeqCst), 1);
}

/// A muted track (or one left out by a solo) keeps its chain, so its plug-in keeps its
/// process and sounds again when the track does; a chain left out of the graph would give the
/// processor back and the plug-in would stay silent for good.
#[test]
fn a_plug_in_on_a_muted_track_keeps_running_and_sounds_again() {
    let p = project(vec![note(0.0, 16.0, 60)], 16.0, vec![plug(vst3())]);
    let key = plugin_devices(&p)[0].key;
    let stand = Stand::new(Behavior::Instrument);
    let dropped = Arc::clone(&stand.dropped);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    assert!(peak(&blocks(&mut renderer, 5, 480)) > 0.1);
    let mut muted = p.clone();
    muted.channels[0].mute = true;
    controller.update(&muted).unwrap();
    blocks(&mut renderer, 2, 480);
    assert_eq!(peak(&blocks(&mut renderer, 5, 480)), 0.0, "muted");
    controller.update(&p).unwrap();
    blocks(&mut renderer, 2, 480);
    assert!(peak(&blocks(&mut renderer, 5, 480)) > 0.1, "sounds again");
    controller.collect();
    assert_eq!(dropped.load(Ordering::SeqCst), 0, "the plug-in carried over");
    let _ = key;
}

/// A stopped preview's note-off reaches the track's instrument on the first frame of the block
/// the stop is applied in, whatever the block size (#156); it came one block late.
#[test]
fn a_stopped_preview_releases_its_note_on_the_frame_the_stop_applies() {
    for size in [512usize, 300] {
        let p = project(Vec::new(), 8.0, vec![plug(vst3())]);
        let stand = Stand::new(Behavior::Instrument);
        let seen = Arc::clone(&stand.seen);
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let notes = crate::preview_notes([(0.0, 64.0, 60, 1.0)], 120.0, SR, Some(TrackId(1)), None);
        controller.preview_notes(notes, 1.0).unwrap();
        blocks(&mut renderer, 2, size);
        controller.preview_stop().unwrap();
        blocks(&mut renderer, 2, size);
        let seen = seen.lock().unwrap();
        let off = seen.iter().find(|(_, e)| matches!(e, NoteEvent::Off { key: 60, .. })).map(|(at, _)| *at);
        assert_eq!(off, Some(2 * size), "block {size}: {seen:?}");
    }
}

/// Notes added to a held preview in quick succession, so that several arrive before the audio
/// thread's next block, all reach the plug-in instrument: none is replaced before it started (the
/// selecting rectangle swept fast over a chord).
#[test]
fn held_notes_added_within_one_block_all_reach_the_plug_in() {
    let p = project(Vec::new(), 8.0, vec![plug(vst3())]);
    let stand = Stand::new(Behavior::Instrument);
    let seen = Arc::clone(&stand.seen);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let mut controller = renderer.controller();
    for (key, add) in [(72, false), (76, true), (79, true)] {
        let notes = crate::preview_notes([(0.0, 0.5, key, 1.0)], 120.0, SR, Some(TrackId(1)), None);
        if add {
            controller.preview_note_add(notes, 1.0).unwrap();
        } else {
            controller.preview_note_on(notes, 1.0).unwrap();
        }
    }
    blocks(&mut renderer, 8, 512);
    let seen = seen.lock().unwrap();
    let on: Vec<u8> =
        seen.iter().filter_map(|(_, e)| if let NoteEvent::On { key, .. } = e { Some(*key) } else { None }).collect();
    assert_eq!(on, [72, 76, 79], "{seen:?}");
}

#[test]
fn a_plug_in_instrument_is_released_when_the_transport_stops() {
    let p = project(vec![note(0.0, 8.0, 60)], 8.0, vec![plug(vst3())]);
    let stand = Stand::new(Behavior::Instrument);
    let seen = Arc::clone(&stand.seen);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    assert!(peak(&blocks(&mut renderer, 10, 480)) > 0.1);
    renderer.handle(crate::LaunchCommand::Stop);
    assert_eq!(peak(&blocks(&mut renderer, 10, 480)[960..]), 0.0);
    // Each held key is released on its own before the all-notes-off, for instruments that
    // ignore it.
    let seen = seen.lock().unwrap();
    let off = seen.iter().position(|(_, e)| matches!(e, NoteEvent::Off { key: 60, .. }));
    let all = seen.iter().position(|(_, e)| *e == NoteEvent::AllNotesOff);
    assert!(off.is_some() && all.is_some() && off < all, "{seen:?}");
}

/// At the arrangement loop's wrap the held keys are released one by one and the notes at the
/// loop start play again in the same block, with no all-notes-off among them: a plug-in takes
/// that as controller changes, which many apply to the whole block, silencing the new notes.
#[test]
fn the_notes_at_the_loop_start_play_on_every_pass_with_no_all_notes_off() {
    let mut p = project(vec![note(0.0, 2.0, 60), note(2.0, 2.0, 62)], 4.0, vec![plug(vst3())]);
    p.transport.loop_range = Some(LoopRange { start: 0.0, end: 4.0 });
    p.transport.loop_enabled = true;
    let stand = Stand::new(Behavior::Instrument);
    let seen = Arc::clone(&stand.seen);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    // Three passes of four beats exactly (the fourth starts on the next frame), in blocks of 576
    // frames: three passes are 500 blocks, and the first two wraps fall inside a block.
    assert!((3 * 4 * BEAT).is_multiple_of(576) && !(4 * BEAT).is_multiple_of(576));
    blocks(&mut renderer, 3 * 4 * BEAT / 576, 576);
    let seen = seen.lock().unwrap();
    let starts = seen.iter().filter(|(_, e)| matches!(e, NoteEvent::On { key: 60, .. })).count();
    assert_eq!(starts, 3, "{seen:?}");
    assert!(!seen.iter().any(|(_, e)| *e == NoteEvent::AllNotesOff), "{seen:?}");
    let ends = seen.iter().filter(|(_, e)| matches!(e, NoteEvent::Off { key: 62, .. })).count();
    assert!(ends >= 2, "key 62 released at each wrap: {seen:?}");
    // The sustain pedal is lifted at each wrap, which stops nothing that starts after it.
    let lifted = seen.iter().filter(|(_, e)| *e == NoteEvent::Controller { number: 64, value: 0.0 }).count();
    assert_eq!(lifted, 2, "{seen:?}");
}

/// A new audio output (another buffer size, the same sample rate) builds a new renderer: the
/// old one gives its running processors back, including one still in its queue, and the new
/// one plays them without a restart.
#[test]
fn a_renderer_hands_its_plug_ins_to_the_next_one() {
    let notes = vec![note(0.0, 8.0, 69)];
    let p = project(notes, 8.0, vec![plug(vst3())]);
    let key = plugin_devices(&p)[0].key;
    let first = Stand::new(Behavior::Gain(0.0));
    let dropped = Arc::clone(&first.dropped);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(first, EFFECT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    assert_eq!(peak(&blocks(&mut renderer, 4, 480)), 0.0, "the plug-in silences the track");

    let plugins = renderer.into_plugins();
    assert_eq!(dropped.load(Ordering::SeqCst), 0, "handed over, not dropped");
    assert_eq!(plugins.info().get(&key), Some(&EFFECT));
    let mut next = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    assert_eq!(peak(&blocks(&mut next, 4, 256)), 0.0, "the same plug-in plays in the new renderer");

    // One sent but not placed yet comes back too.
    let mut controller = next.controller();
    let queued = Stand::new(Behavior::Gain(1.0));
    let queued_dropped = Arc::clone(&queued.dropped);
    controller.send_plugin(key, Box::new(queued)).unwrap();
    let back = next.into_plugins();
    assert_eq!(queued_dropped.load(Ordering::SeqCst), 0);
    assert_eq!(dropped.load(Ordering::SeqCst), 1, "the queued one, newer, replaced it");
    let mut third = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(back),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    assert!(peak(&blocks(&mut third, 4, 256)) > 0.1, "the queued plug-in plays");
}

/// A lane the controller was told to hold back after its renderer was built is carried into the
/// graph built from that renderer's processors, and not left as the copy the renderer was built
/// with (#1810).
#[test]
fn a_lane_held_back_after_the_renderer_was_built_is_carried_over() {
    let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![plug(vst3())]);
    let key = plugin_devices(&p)[0].key;
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut held = PluginHeld::new();
    held.insert(key, Arc::from(vec![(0u32, None::<u64>)]));
    controller.set_plugin_held(held.clone());
    let mut plugins = renderer.into_plugins();
    assert!(plugins.held().is_empty(), "the renderer was built before the lane was held");
    controller.carry_over(&mut plugins);
    assert_eq!(plugins.held(), &held, "the next graph holds the lane back");
    // Released since: the list the plug-ins still have goes too.
    controller.set_plugin_held(PluginHeld::new());
    controller.carry_over(&mut plugins);
    assert!(plugins.held().is_empty(), "the next graph plays the lane");
}

/// A plug-in that arrived while playing (its slot told to the controller after the renderer
/// was built, as the session does) is handed over too, with what its slot knew.
#[test]
fn a_plug_in_that_arrived_while_playing_is_handed_over_with_its_slot() {
    let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![plug(vst3())]);
    let key = plugin_devices(&p)[0].key;
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut info = std::collections::HashMap::new();
    let latency = PluginSlotInfo { instrument: false, note_instances: false, latency: 32 };
    info.insert(key, latency);
    controller.set_plugin_info(info);
    let stand = Stand::new(Behavior::Gain(0.0));
    let dropped = Arc::clone(&stand.dropped);
    controller.send_plugin(key, Box::new(stand)).unwrap();
    blocks(&mut renderer, 2, 480);
    controller.update(&p).unwrap();
    blocks(&mut renderer, 4, 480);
    assert_eq!(peak(&blocks(&mut renderer, 4, 480)), 0.0, "the plug-in plays");

    let plugins = renderer.into_plugins();
    assert_eq!(dropped.load(Ordering::SeqCst), 0);
    assert_eq!(plugins.info().get(&key), Some(&latency));
    let mut next = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    assert_eq!(peak(&blocks(&mut next, 40, 256)), 0.0, "and plays on in the next renderer");
    drop(controller);
}

/// A stand-in for a plug-in in a host process that runs several: it scales the sound by its
/// gain, and runs the plug-ins a joint block names after it in the same round trip, as the
/// host does.
struct Member {
    joint: crate::Joint,
    gain: f32,
    /// The gains of every member of its process, by number.
    process: Arc<std::sync::Mutex<std::collections::HashMap<u32, f32>>>,
    /// Round trips to its process (any member's).
    trips: Arc<AtomicUsize>,
    output: Vec<f32>,
    followed: Arc<std::sync::Mutex<Vec<crate::Followed>>>,
    /// Set false to make its process stop answering.
    answering: bool,
    /// The parameter events it was given ([`PluginProcessor::automate`]), by id.
    automated: Arc<std::sync::Mutex<Vec<u32>>>,
    /// The followers of its last joint block, whose processing times its host "measured" as
    /// 100 µs for each step of their number (#1262).
    last_followers: Vec<u32>,
    /// The processing times it was given as a follower ([`PluginProcessor::followed_process_us`]).
    times: Arc<std::sync::Mutex<Vec<u32>>>,
}

impl Member {
    fn new(
        process: u64,
        member: u32,
        gain: f32,
        gains: &Arc<std::sync::Mutex<std::collections::HashMap<u32, f32>>>,
        trips: &Arc<AtomicUsize>,
    ) -> Self {
        gains.lock().unwrap().insert(member, gain);
        Self {
            joint: crate::Joint { process, member },
            gain,
            process: Arc::clone(gains),
            trips: Arc::clone(trips),
            output: Vec::new(),
            followed: Arc::default(),
            answering: true,
            automated: Arc::default(),
            last_followers: Vec::new(),
            times: Arc::default(),
        }
    }
}

impl PluginProcessor for Member {
    fn process(&mut self, buffer: &mut [f32], _events: &[(usize, NoteEvent)], _timeout: Duration) -> bool {
        self.trips.fetch_add(1, Ordering::SeqCst);
        buffer.iter_mut().for_each(|s| *s *= self.gain);
        true
    }

    fn joint(&self) -> Option<crate::Joint> {
        Some(self.joint)
    }

    fn send(&mut self, buffer: &[f32], events: &[(usize, NoteEvent)], patience: Duration) -> Sent {
        self.send_joint(buffer, events, &[], patience)
    }

    fn send_joint(
        &mut self,
        buffer: &[f32],
        _events: &[(usize, NoteEvent)],
        followers: &[u32],
        _patience: Duration,
    ) -> Sent {
        self.trips.fetch_add(1, Ordering::SeqCst);
        let gains = self.process.lock().unwrap();
        self.last_followers = followers.to_vec();
        // One plug-in after the other, as the host runs them.
        self.output = buffer.iter().map(|s| s * self.gain).collect();
        for follower in followers {
            let gain = gains.get(follower).copied().unwrap_or(1.0);
            self.output.iter_mut().for_each(|s| *s *= gain);
        }
        Sent::Out
    }

    fn wait(&mut self, buffer: &mut [f32], _timeout: Duration) -> bool {
        if self.answering {
            buffer.copy_from_slice(&self.output);
        }
        self.answering
    }

    fn followed(&mut self, _events: &[(usize, NoteEvent)], how: crate::Followed) {
        self.followed.lock().unwrap().push(how);
    }

    /// The answer, late or not, is in by the time the engine asks.
    fn follower_process_us(&self, index: usize) -> Option<u32> {
        self.last_followers.get(index).map(|member| member * 100)
    }

    fn followed_process_us(&mut self, process_us: u32) {
        self.times.lock().unwrap().push(process_us);
    }

    fn automate(&mut self, params: &[crate::ParamEvent]) {
        self.automated.lock().unwrap().extend(params.iter().map(|p| p.id));
    }
}

#[test]
fn consecutive_plug_ins_of_one_process_share_a_round_trip_and_sound_the_same() {
    let clap = |id: &str| plug(DeviceKind::Clap { id: id.into() });
    let mut off = clap("c");
    off.enabled = false;
    // a, b, (c disabled), d share process 1; a built-in device; e in process 1; f in process 2.
    let devices = vec![clap("a"), clap("b"), off, clap("d"), device("utility", &[]), clap("e"), clap("f")];
    let p = project(vec![note(0.0, 2.0, 69)], 2.0, devices);
    let gains = [0.5, 0.8, 0.1, 0.9, 0.7, 0.6];
    let render = |processes: [u64; 6]| {
        let table = Arc::default();
        let trips = Arc::new(AtomicUsize::new(0));
        let mut plugins = Plugins::new();
        let mut followed = Vec::new();
        let mut times = Vec::new();
        for (n, found) in plugin_devices(&p).into_iter().enumerate() {
            let member = Member::new(processes[n], n as u32 + 1, gains[n], &table, &trips);
            followed.push(Arc::clone(&member.followed));
            times.push(Arc::clone(&member.times));
            plugins.insert(found.key, EFFECT, Box::new(member));
        }
        let out = render_offline_from(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
            SR,
            512,
            None,
        )
        .unwrap();
        let hows: Vec<Vec<crate::Followed>> = followed.iter().map(|f| f.lock().unwrap().clone()).collect();
        let times: Vec<Vec<u32>> = times.iter().map(|t| t.lock().unwrap().clone()).collect();
        (out, trips.load(Ordering::SeqCst), (hows, times))
    };
    // Each in a process of its own: five round trips a block (the disabled one makes none).
    let (alone, alone_trips, (alone_followed, _)) = render([1, 2, 3, 4, 5, 6]);
    // a, b and d in one round trip; e alone (after a built-in device); f in its own process.
    let (joint, joint_trips, (followed, times)) = render([1, 1, 1, 1, 1, 2]);
    let blocks = alone_trips / 5;
    assert!(blocks > 0);
    assert_eq!(alone_trips, blocks * 5);
    assert_eq!(joint_trips, blocks * 3);
    assert!(alone_followed.iter().all(Vec::is_empty));
    // b and d followed a in every block and were answered; nobody else followed anyone.
    for (n, hows) in followed.iter().enumerate() {
        let expected = if n == 1 || n == 3 { blocks } else { 0 };
        assert_eq!(hows.len(), expected, "plug-in {n}");
        assert!(hows.iter().all(|h| *h == crate::Followed::Answered));
        // #1262: each follower got its own processing time from a's answer, in every block.
        let member = n as u32 + 1;
        assert_eq!(times[n], vec![member * 100; expected], "plug-in {n}'s times");
    }
    // Sample for sample the same sound.
    assert_eq!(alone.len(), joint.len());
    assert!(alone.iter().zip(&joint).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(peak(&joint) > 0.0);
}

#[test]
fn a_joint_block_that_misses_is_a_miss_for_every_plug_in_in_it() {
    let clap = |id: &str| plug(DeviceKind::Clap { id: id.into() });
    let p = project(vec![note(0.0, 2.0, 69)], 2.0, vec![clap("a"), clap("b")]);
    let (table, trips) = (Arc::default(), Arc::new(AtomicUsize::new(0)));
    let mut first = Member::new(1, 1, 0.5, &table, &trips);
    first.answering = false;
    let second = Member::new(1, 2, 0.5, &table, &trips);
    let (followed, times) = (Arc::clone(&second.followed), Arc::clone(&second.times));
    let found = plugin_devices(&p);
    let mut plugins = Plugins::new();
    plugins.insert(found[0].key, EFFECT, Box::new(first));
    // The second is an instrument: a miss leaves it silent, as when it misses on its own.
    plugins.insert(found[1].key, INSTRUMENT, Box::new(second));
    let out = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        512,
        None,
    )
    .unwrap();
    assert_eq!(peak(&out), 0.0);
    let hows = followed.lock().unwrap();
    assert!(!hows.is_empty());
    assert!(hows.iter().all(|h| *h == crate::Followed::Late));
    assert_eq!(trips.load(Ordering::SeqCst), hows.len(), "one round trip a block, for both");
    // #1262: each late block's time reached the follower once its answer was in, before the
    // first plug-in sent anything again (the last block's, only if the render asks the first
    // plug-in to send once more).
    let times = times.lock().unwrap();
    assert!(times.iter().all(|t| *t == 200));
    assert!(
        times.len() + 1 >= hows.len() && times.len() <= hows.len(),
        "{} times for {} blocks",
        times.len(),
        hows.len()
    );
}

#[test]
fn a_plug_in_with_parameter_events_runs_on_its_own_and_gets_them() {
    let clap = |id: &str| plug(DeviceKind::Clap { id: id.into() });
    // b has a value set for parameter 7: it goes to b at the start of the first block.
    let mut set = clap("b");
    set.params = vec![DeviceParam::new("7", 0.5)];
    let p = project(vec![note(0.0, 2.0, 69)], 2.0, vec![clap("a"), set]);
    let (table, trips) = (Arc::default(), Arc::new(AtomicUsize::new(0)));
    let first = Member::new(1, 1, 0.5, &table, &trips);
    let second = Member::new(1, 2, 0.8, &table, &trips);
    let (followed, automated) = (Arc::clone(&second.followed), Arc::clone(&second.automated));
    let found = plugin_devices(&p);
    let mut plugins = Plugins::new();
    plugins.insert(found[0].key, EFFECT, Box::new(first));
    plugins.insert(found[1].key, EFFECT, Box::new(second));
    render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        512,
        None,
    )
    .unwrap();
    assert_eq!(*automated.lock().unwrap(), [7], "the value reached b, once");
    // The first block runs a and b in a round trip each, as the joint block's events are a's;
    // every later block runs them in one.
    let joint = followed.lock().unwrap().len();
    assert!(joint > 0);
    assert_eq!(trips.load(Ordering::SeqCst), joint + 2);
}

/// Two plug-ins of one process, the first with latency: the second hears its sound later and is
/// told another song, which a joint block (one event list, the first one's) cannot carry, so each
/// runs in a round trip of its own. Without latency between them they share one (the test
/// above).
#[test]
fn a_plug_in_after_a_delaying_one_of_its_process_runs_on_its_own() {
    let clap = |id: &str| plug(DeviceKind::Clap { id: id.into() });
    let p = project(vec![note(0.0, 2.0, 69)], 2.0, vec![clap("a"), clap("b")]);
    let (table, trips) = (Arc::default(), Arc::new(AtomicUsize::new(0)));
    let first = Member::new(1, 1, 0.5, &table, &trips);
    let second = Member::new(1, 2, 0.8, &table, &trips);
    let followed = Arc::clone(&second.followed);
    let found = plugin_devices(&p);
    let mut plugins = Plugins::new();
    plugins.insert(found[0].key, PluginSlotInfo { latency: 4_800, ..EFFECT }, Box::new(first));
    plugins.insert(found[1].key, EFFECT, Box::new(second));
    render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        512,
        None,
    )
    .unwrap();
    assert!(followed.lock().unwrap().is_empty(), "b never followed a");
    let trips = trips.load(Ordering::SeqCst);
    assert!(trips > 0 && trips % 2 == 0, "a round trip each, every block: {trips}");
}

fn grouped(branches: Vec<Vec<Device>>) -> Device {
    let branches = branches.into_iter().map(|devices| Branch { devices, ..Branch::new("B") }).collect();
    Device::group("G", DeviceGroup::with_branches(branches))
}

#[test]
fn a_plug_in_runs_in_a_group_branch_beside_a_dry_one() {
    let notes = vec![note(0.0, 2.0, 69)];
    let dry = render_offline(
        &project(notes.clone(), 2.0, vec![device("utility", &[])]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap();
    let p = project(notes, 2.0, vec![device("utility", &[]), grouped(vec![vec![plug(vst3())], vec![]])]);
    let out = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(Stand::new(Behavior::Gain(0.5)), EFFECT)])),
        SR,
        512,
        None,
    )
    .unwrap();
    let len = dry.len().min(out.len());
    let one_and_a_half: Vec<f32> = dry[..len].iter().map(|s| s * 1.5).collect();
    assert!(max_diff(&out[..len], &one_and_a_half) < 1e-5, "{}", max_diff(&out[..len], &one_and_a_half));
}

#[test]
fn a_plug_ins_latency_is_compensated_inside_its_group() {
    let notes = vec![note(0.0, 2.0, 69)];
    let delayed = PluginSlotInfo { instrument: false, note_instances: false, latency: 64 };
    let single = project(notes.clone(), 2.0, vec![device("utility", &[]), plug(vst3())]);
    let reference = render_offline_from(
        &single,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&single, vec![(Stand::new(Behavior::Delay(64)), delayed)])),
        SR,
        512,
        None,
    )
    .unwrap();
    let p = project(notes, 2.0, vec![device("utility", &[]), grouped(vec![vec![plug(vst3())], vec![]])]);
    let out = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(Stand::new(Behavior::Delay(64)), delayed)])),
        SR,
        512,
        None,
    )
    .unwrap();
    let len = reference.len().min(out.len());
    let doubled: Vec<f32> = reference[..len].iter().map(|s| s * 2.0).collect();
    assert!(peak(&reference) > 0.1);
    assert!(max_diff(&out[..len], &doubled) < 1e-5, "{}", max_diff(&out[..len], &doubled));
}

#[test]
fn plug_in_instruments_in_a_group_are_layered_and_a_gone_one_is_silent() {
    let notes = vec![note(0.0, 1.0, 60)];
    let p = project(notes, 2.0, vec![grouped(vec![vec![plug(vst3())], vec![plug(vst3())]])]);
    let out = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(
            &p,
            vec![(Stand::new(Behavior::Instrument), INSTRUMENT), (Stand::new(Behavior::Instrument), INSTRUMENT)],
        )),
        SR,
        512,
        None,
    )
    .unwrap();
    // Each plays 0.5 while the note sounds; the track's gains scale the sum the same for both.
    let one = render_offline_from(
        &project(vec![note(0.0, 1.0, 60)], 2.0, vec![plug(vst3())]),
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(
            &project(vec![note(0.0, 1.0, 60)], 2.0, vec![plug(vst3())]),
            vec![(Stand::new(Behavior::Instrument), INSTRUMENT)],
        )),
        SR,
        512,
        None,
    )
    .unwrap();
    let len = one.len().min(out.len());
    let doubled: Vec<f32> = one[..len].iter().map(|s| s * 2.0).collect();
    assert!(peak(&one) > 0.1);
    assert!(max_diff(&out[..len], &doubled) < 1e-5);
    // One of them gone: the other plays alone, the gone one is silent and the render goes on.
    let half = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(
            &p,
            vec![(Stand::new(Behavior::Instrument), INSTRUMENT), (Stand::new(Behavior::Gone), INSTRUMENT)],
        )),
        SR,
        512,
        None,
    )
    .unwrap();
    assert!(max_diff(&half[..len], &one[..len]) < 1e-5, "{}", max_diff(&half[..len], &one[..len]));
}

#[test]
fn a_plug_in_keeps_running_when_it_moves_into_a_group() {
    let notes = vec![note(0.0, 8.0, 69)];
    let p = project(notes, 8.0, vec![plug(vst3())]);
    let key = plugin_devices(&p)[0].key;
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut info = std::collections::HashMap::new();
    info.insert(key, EFFECT);
    controller.set_plugin_info(info);
    let stand = Stand::new(Behavior::Gain(0.0));
    let dropped = Arc::clone(&stand.dropped);
    controller.send_plugin(key, Box::new(stand)).unwrap();
    blocks(&mut renderer, 2, 480);
    controller.update(&p).unwrap();
    blocks(&mut renderer, 2, 480);
    assert_eq!(peak(&blocks(&mut renderer, 5, 480)), 0.0, "the plug-in silences the track");

    // Into a group of one branch: the same key, the same process, still silencing.
    let mut edited = p.clone();
    let moved = edited.channels[0].devices.remove(0);
    edited.channels[0].devices.push(grouped(vec![vec![moved]]));
    assert_eq!(plugin_devices(&edited)[0].key, key);
    controller.update(&edited).unwrap();
    assert_eq!(peak(&blocks(&mut renderer, 10, 480)), 0.0);
    controller.collect();
    assert_eq!(dropped.load(Ordering::SeqCst), 0, "the plug-in carried over into the group");

    // A restart reaches it inside the group.
    controller.send_plugin(key, Box::new(Stand::new(Behavior::Gain(1.0)))).unwrap();
    assert!(peak(&blocks(&mut renderer, 5, 480)) > 0.1);
}

/// An audio track playing a 0.5 file (or `level`) in two one-beat clips, the first marked for
/// the clip host, with `devices` on its channel.
fn hosted_project(level: f32, devices: Vec<Device>, first_ara: bool, second: bool) -> (Project, AudioPool) {
    let mut p = project(Vec::new(), 2.0, devices);
    p.tracks[0].content = ContentKinds { notes: false, audio: true };
    p.launcher.columns.clear();
    p.contents[0].lanes = vec![ContentLane { target: None, data: LaneData::Audio(AudioRegion::new("dc.wav")) }].into();
    let clip =
        |start: f64, ara: bool| Clip { ara: ara.then_some(DeviceId::NONE), ..Clip::new(ContentId(1), start, 1.0) };
    p.arrangement.lanes[0].clips =
        if second { vec![clip(0.0, first_ara), clip(1.0, false)] } else { vec![clip(0.0, first_ara)] };
    let mut pool = AudioPool::new();
    let data = crate::AudioData { sample_rate: SR, channels: 1, samples: vec![level; BEAT * 2] };
    pool.files.insert("dc.wav".into(), Arc::new(data));
    (p, pool)
}

/// The channel's clip host plays the ARA clips at their gains and fades, the other clips go past
/// it; disabled, every clip plays as it is (#990).
#[test]
fn a_clip_host_plays_its_clips_at_their_gains_and_the_others_go_past_it() {
    let mut host = plug(vst3());
    host.clip_host = true;
    let (p, pool) = hosted_project(0.5, vec![host.clone()], true, true);
    let stand = Stand::new(Behavior::Render(2 * BEAT));
    let out = render_offline_from(
        &p,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, EFFECT)])),
        SR,
        512,
        None,
    )
    .unwrap();
    let out = left(&out);
    // The first beat: the host's 1.0, at the gains a 1.0 file plays the clip at.
    let (reference, ref_pool) = hosted_project(1.0, Vec::new(), false, false);
    let full = left(
        &render_offline_from(
            &reference,
            RenderInputs::from_audio(&ref_pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    let middle = BEAT / 2;
    assert!(full[middle] > 0.0);
    assert!((out[middle] - full[middle]).abs() < 1e-5, "{} vs {}", out[middle], full[middle]);
    // The click guard at the clip's start scales the host's output too.
    assert!(out[0].abs() < 1e-6, "{}", out[0]);
    // The second beat: the plain clip, past the host even if it keeps rendering.
    let (plain, plain_pool) = hosted_project(0.5, Vec::new(), false, true);
    let raw = left(
        &render_offline_from(
            &plain,
            RenderInputs::from_audio(&plain_pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    let later = BEAT + BEAT / 2;
    assert!((out[later] - raw[later]).abs() < 1e-5, "{} vs {}", out[later], raw[later]);

    // A disabled host: every clip plays as it is.
    host.enabled = false;
    let (p, pool) = hosted_project(0.5, vec![host], true, true);
    let stand = Stand::new(Behavior::Render(BEAT));
    let off = left(
        &render_offline_from(
            &p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(stand, EFFECT)])),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    assert!((off[middle] - raw[middle]).abs() < 1e-5, "{} vs {}", off[middle], raw[middle]);
}

/// The default export range includes the last edited clip, even when the ordinary audio
/// ends earlier. Check the duration separately from the device tail (#1732).
#[test]
fn the_last_hosted_clip_sets_the_render_length() {
    let mut host = plug(vst3());
    host.clip_host = true;
    let (mut p, pool) = hosted_project(0.5, vec![host], false, true);
    p.arrangement.lanes[0].clips[1].ara = Some(DeviceId::NONE);
    let stand = Stand::new(Behavior::RenderSpan(BEAT, BEAT * 2));
    let out = render_offline_from(
        &p,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, EFFECT)])),
        SR,
        512,
        None,
    )
    .unwrap();
    let samples = left(&out);
    let tail = (crate::CHAIN_TAIL_SECONDS * f64::from(SR)) as usize;
    assert_eq!(samples.len(), 2 * BEAT + tail);
    let first = samples[BEAT / 2];
    let last = samples[BEAT + BEAT / 2];
    assert!(first > 0.0 && (last - 2.0 * first).abs() < 1e-5, "{first}, {last}");
}

/// Two clip hosts lead the chain, each with the clips that name it (ADR 0033 › Amendment: several
/// ARA plug-ins on a track): two clips of one track play through two hosts, the first beat's
/// through the first and the second beat's through the second, each at its own clip's gains. Each
/// erroneously renders both beats, as a plug-in can after a region is reassigned. Only the
/// renderer assigned to each clip may reach the mix.
#[test]
fn two_clips_play_through_two_clip_hosts() {
    let mut first = plug(vst3());
    first.clip_host = true;
    let second = first.clone();
    let (mut p, pool) = hosted_project(0.5, vec![first, second], true, true);
    p.assign_ids().unwrap();
    let (a, b) = (p.channels[0].devices[0].id, p.channels[0].devices[1].id);
    assert!(a.is_some() && b.is_some() && a != b);
    p.arrangement.lanes[0].clips[0].ara = Some(a);
    p.arrangement.lanes[0].clips[1].ara = Some(b);
    let out = left(
        &render_offline_from(
            &p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()).with_plugins(plugins(
                &p,
                vec![
                    (Stand::new(Behavior::Render(2 * BEAT)), EFFECT),
                    (Stand::new(Behavior::Render(2 * BEAT)), EFFECT),
                ],
            )),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    // Both clips played as they are from a file of 1.0: what each host's 1.0 is scaled to.
    let (reference, ref_pool) = hosted_project(1.0, Vec::new(), false, true);
    let full = left(
        &render_offline_from(
            &reference,
            RenderInputs::from_audio(&ref_pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    assert_eq!(out.len(), 2 * BEAT + (crate::CHAIN_TAIL_SECONDS * f64::from(SR)) as usize);
    for at in [BEAT / 2, BEAT + BEAT / 2] {
        assert!(full[at] > 0.0);
        assert!((out[at] - full[at]).abs() < 1e-5, "frame {at}: {} vs {}", out[at], full[at]);
    }
}

/// A disabled clip host keeps its slot so the host after it still plays its clips, while the
/// disabled host's own clips play as they are (#990).
#[test]
fn a_disabled_clip_host_does_not_hide_the_hosts_after_it() {
    let (reference, ref_pool) = hosted_project(1.0, Vec::new(), false, true);
    let full = left(
        &render_offline_from(
            &reference,
            RenderInputs::from_audio(&ref_pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    let (plain, plain_pool) = hosted_project(0.5, Vec::new(), false, true);
    let raw = left(
        &render_offline_from(
            &plain,
            RenderInputs::from_audio(&plain_pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    let (middle, later) = (BEAT / 2, BEAT + BEAT / 2);
    assert!(full[middle] > 0.0 && raw[middle] > 0.0);
    // First host disabled, second enabled: the first clip plays as it is, the second through
    // the enabled host after the disabled one.
    let first = Device { clip_host: true, enabled: false, ..plug(vst3()) };
    let second = Device { clip_host: true, ..plug(vst3()) };
    let (mut p, pool) = hosted_project(0.5, vec![first, second], true, true);
    p.assign_ids().unwrap();
    let (first_id, second_id) = (p.channels[0].devices[0].id, p.channels[0].devices[1].id);
    p.arrangement.lanes[0].clips[0].ara = Some(first_id);
    p.arrangement.lanes[0].clips[1].ara = Some(second_id);
    let out = left(
        &render_offline_from(
            &p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()).with_plugins(plugins(
                &p,
                vec![
                    (Stand::new(Behavior::Render(2 * BEAT)), EFFECT),
                    (Stand::new(Behavior::Render(2 * BEAT)), EFFECT),
                ],
            )),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    assert!((out[middle] - raw[middle]).abs() < 1e-5, "the disabled host's clip: {} vs {}", out[middle], raw[middle]);
    assert!((out[later] - full[later]).abs() < 1e-5, "the enabled host after it: {} vs {}", out[later], full[later]);

    // An enabled host after a disabled middle host still finds its clips.
    let a = Device { clip_host: true, ..plug(vst3()) };
    let b = Device { clip_host: true, enabled: false, ..plug(vst3()) };
    let c = Device { clip_host: true, ..plug(vst3()) };
    let (mut p, pool) = hosted_project(0.5, vec![a, b, c], true, true);
    p.assign_ids().unwrap();
    let (a_id, c_id) = (p.channels[0].devices[0].id, p.channels[0].devices[2].id);
    p.arrangement.lanes[0].clips[0].ara = Some(a_id);
    p.arrangement.lanes[0].clips[1].ara = Some(c_id);
    let out = left(
        &render_offline_from(
            &p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()).with_plugins(plugins(
                &p,
                vec![
                    (Stand::new(Behavior::Render(2 * BEAT)), EFFECT),
                    (Stand::new(Behavior::Render(2 * BEAT)), EFFECT),
                    (Stand::new(Behavior::Render(2 * BEAT)), EFFECT),
                ],
            )),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    for at in [middle, later] {
        assert!((out[at] - full[at]).abs() < 1e-5, "frame {at}: {} vs {}", out[at], full[at]);
    }
}

/// A clip host's gain and fades follow the source frames its delayed output came from, so a
/// latency host keeps the whole clip and its envelope in time instead of shifting or cutting it.
#[test]
fn a_latency_host_keeps_its_clip_gain_fades_and_tail() {
    const LATENCY: u32 = 128;
    let host = Device { clip_host: true, ..plug(vst3()) };
    let (mut p, pool) = hosted_project(0.5, vec![host], true, false);
    let clip = &mut p.arrangement.lanes[0].clips[0];
    clip.fade_in = 0.25;
    clip.fade_out = 0.25;
    clip.audio.gain = 0.5;
    let info = |latency| PluginSlotInfo { latency, ..EFFECT };
    let reference = left(
        &render_offline_from(
            &p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(Stand::new(Behavior::RenderSpan(0, BEAT)), info(0))])),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    let out = left(
        &render_offline_from(
            &p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()).with_plugins(plugins(
                &p,
                vec![(Stand::new(Behavior::RenderSpan(LATENCY as usize, BEAT + LATENCY as usize)), info(LATENCY))],
            )),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    let latency = LATENCY as usize;
    assert!(out[..latency].iter().all(|s| s.abs() < 1e-6), "nothing before the host's latency");
    for source in [16, BEAT / 4, BEAT / 2, BEAT - 2000, BEAT - 64] {
        let want = reference[source];
        let got = out[source + latency];
        assert!((got - want).abs() < 1e-5, "source {source}: {got} vs {want}");
    }
    assert!(reference[BEAT - 64] > 1e-4, "the last latency frames are still audible");
}

/// Parallel clip hosts do not delay each other's song position, line their outputs and the clips
/// going past them up to the longest host latency, and report that parallel latency downstream.
#[test]
fn parallel_clip_hosts_share_one_latency_timeline_and_song_position() {
    const SHORT: u32 = 64;
    const LONG: u32 = 128;
    let first = Device { clip_host: true, ..plug(vst3()) };
    let second = Device { clip_host: true, ..plug(vst3()) };
    let (mut p, pool) = hosted_project(0.5, vec![first, second], true, true);
    p.assign_ids().unwrap();
    p.arrangement.lanes[0].clips[0].ara = Some(p.channels[0].devices[0].id);
    // A shorter first clip leaves silence before the bypass clip, so its delayed start is visible.
    p.arrangement.lanes[0].clips[0].length = 0.5;
    // The second clip has no ARA host: it goes past the hosts as the bypass signal.
    let info = |latency| PluginSlotInfo { latency, ..EFFECT };
    let a = Stand::new(Behavior::RenderSpan(SHORT as usize, BEAT + SHORT as usize));
    let b = Stand::new(Behavior::Gain(1.0));
    let (heard_a, heard_b) = (Arc::clone(&a.songs), Arc::clone(&b.songs));
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(a, info(SHORT)), (b, info(LONG))])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    blocks(&mut renderer, 20, 512);
    assert_eq!(renderer.latency(), LONG, "the parallel hosts add the longest latency once, not their sum");
    let (song_a, song_b) = (
        *heard_a.lock().unwrap().last().expect("the first host is told the song"),
        *heard_b.lock().unwrap().last().expect("the second host is told the song"),
    );
    assert!(song_a.playing && song_b.playing);
    assert_eq!(song_a.position, song_b.position, "neither host adds its sibling's latency to the song it hears");

    let info = |latency| PluginSlotInfo { latency, ..EFFECT };
    let out = left(
        &render_offline_from(
            &p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()).with_plugins(plugins(
                &p,
                vec![
                    (Stand::new(Behavior::RenderSpan(SHORT as usize, BEAT + SHORT as usize)), info(SHORT)),
                    (Stand::new(Behavior::Gain(1.0)), info(LONG)),
                ],
            )),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    let (reference, ref_pool) = hosted_project(1.0, Vec::new(), false, true);
    let full = left(
        &render_offline_from(
            &reference,
            RenderInputs::from_audio(&ref_pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    let (plain, plain_pool) = hosted_project(0.5, Vec::new(), false, true);
    let raw = left(
        &render_offline_from(
            &plain,
            RenderInputs::from_audio(&plain_pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    // The short host's output waits for the long host's latency, so nothing plays before it.
    assert!(full[SHORT as usize + 32] > 0.0 && raw[BEAT + 64] > 0.0);
    assert!(out[SHORT as usize + 32].abs() < 1e-5, "the short host is aligned to the long one");
    assert!(
        (out[LONG as usize + 100] - full[LONG as usize + 100]).abs() < 1e-5,
        "the short host's output plays at the long host's latency"
    );
    assert!(out[BEAT + 64].abs() < 1e-5, "the bypass signal waits for the hosts' latency too");
    assert!(
        (out[BEAT + LONG as usize + 100] - raw[BEAT + 100]).abs() < 1e-5,
        "the bypass signal is aligned with the hosts: {} vs {}",
        out[BEAT + LONG as usize + 100],
        raw[BEAT + 100]
    );
}

#[test]
fn a_carried_instrument_releases_old_notes_before_the_new_engine_chases_them() {
    let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![plug(vst3())]);
    let stand = Stand::new(Behavior::Instrument);
    let seen = Arc::clone(&stand.seen);
    let mut current = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    blocks(&mut current, 1, 1024);
    for size in [1024, 2048, 1024, 2048] {
        seen.lock().unwrap().clear();
        let carried = current.into_plugins();
        current = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(carried),
            SR,
            RenderOptions::STOPPED,
        )
        .unwrap();
        current.handle(crate::LaunchCommand::SetPosition { beat: 1.0 });
        current.handle(crate::LaunchCommand::Play);
        blocks(&mut current, 1, size);
        let events = seen.lock().unwrap();
        let off = events.iter().position(|(_, e)| matches!(e, NoteEvent::Off { key: 69, .. }));
        let on = events.iter().position(|(_, e)| matches!(e, NoteEvent::On { .. }));
        assert!(off.zip(on).is_some_and(|(off, on)| off < on), "old voices must be released before chase: {events:?}");
    }
}

#[test]
fn play_chases_a_plugin_note_without_a_step_from_silence() {
    let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![plug(vst3())]);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(Stand::new(Behavior::Instrument), INSTRUMENT)])),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let before = blocks(&mut renderer, 1, 128);
    assert_eq!(peak(&before), 0.0);
    renderer.handle(crate::LaunchCommand::SetPosition { beat: 2.0 });
    renderer.handle(crate::LaunchCommand::Play);
    let after = blocks(&mut renderer, 4, 32);
    assert_eq!(after[0], 0.0, "Play must begin continuously from the previous output sample");
    assert!(after[after.len() - 2] > 0.4, "the guard must not mute the note");
    let largest_step = left(&after).windows(2).map(|s| (s[1] - s[0]).abs()).fold(0.0, f32::max);
    assert!(largest_step < 0.01, "the attack must be short and smooth: {largest_step}");
}

#[test]
fn play_guard_reaches_a_plugin_note_after_reported_processing_latency() {
    for beat in [0.0, 2.0] {
        let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![plug(vst3()), plug(vst3())]);
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(
                &p,
                vec![
                    (Stand::new(Behavior::Instrument), INSTRUMENT),
                    (Stand::new(Behavior::Delay(512)), PluginSlotInfo { latency: 512, ..EFFECT }),
                ],
            )),
            SR,
            RenderOptions::STOPPED,
        )
        .unwrap();
        blocks(&mut renderer, 1, 128);
        renderer.handle(crate::LaunchCommand::SetPosition { beat });
        renderer.handle(crate::LaunchCommand::Play);
        let after = blocks(&mut renderer, 24, 32);
        assert!(peak(&after) > 0.4);
        let largest_step = left(&after).windows(2).map(|s| (s[1] - s[0]).abs()).fold(0.0, f32::max);
        assert!(largest_step < 0.01, "delayed onset at beat {beat} has step {largest_step}");
    }
}

/// A latency on Main delays the whole mix after the tracks have been lined up, so the start
/// and stop guards wait for that delay too.
#[test]
fn transport_guards_wait_for_a_latency_on_main() {
    for beat in [0.0, 2.0] {
        let mut p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![plug(vst3())]);
        p.channels.push(Channel {
            role: ChannelRole::Master,
            devices: vec![plug(vst3())],
            ..Channel::new(ChannelId(2), "Main")
        });
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(
                &p,
                vec![
                    (Stand::new(Behavior::Instrument), INSTRUMENT),
                    (Stand::new(Behavior::Delay(512)), PluginSlotInfo { latency: 512, ..EFFECT }),
                ],
            )),
            SR,
            RenderOptions::STOPPED,
        )
        .unwrap();
        blocks(&mut renderer, 1, 128);
        renderer.handle(crate::LaunchCommand::SetPosition { beat });
        renderer.handle(crate::LaunchCommand::Play);
        let after = blocks(&mut renderer, 24, 32);
        assert!(peak(&after) > 0.4, "beat {beat}");
        let largest_step = left(&after).windows(2).map(|s| (s[1] - s[0]).abs()).fold(0.0, f32::max);
        assert!(largest_step < 0.01, "main-delayed onset at beat {beat} has step {largest_step}");
    }
    for stop in [crate::LaunchCommand::Stop, crate::LaunchCommand::StopHere] {
        let mut p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![plug(vst3())]);
        p.channels.push(Channel {
            role: ChannelRole::Master,
            devices: vec![plug(vst3())],
            ..Channel::new(ChannelId(2), "Main")
        });
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(
                &p,
                vec![
                    (Stand::new(Behavior::Instrument), INSTRUMENT),
                    (Stand::new(Behavior::Delay(512)), PluginSlotInfo { latency: 512, ..EFFECT }),
                ],
            )),
            SR,
            RenderOptions::STOPPED,
        )
        .unwrap();
        renderer.handle(crate::LaunchCommand::SetPosition { beat: 2.0 });
        renderer.handle(crate::LaunchCommand::Play);
        let before = blocks(&mut renderer, 32, 32);
        assert!(before.last().copied().unwrap() > 0.4, "{stop:?}");
        renderer.handle(stop);
        let after = blocks(&mut renderer, 32, 32);
        let mut joined = vec![*before.last().unwrap()];
        joined.extend(left(&after));
        let largest_step = joined.windows(2).map(|s| (s[1] - s[0]).abs()).fold(0.0, f32::max);
        assert!(largest_step < 0.01, "main-delayed stop has step {largest_step}");
        assert_eq!(*after.last().unwrap(), 0.0, "{stop:?}");
    }
}

#[test]
fn pitch_releases_the_transposed_plugin_note_on_repeated_transport_starts() {
    let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![device("pitch", &[("pitch", 12.0)]), plug(vst3())]);
    let stand = Stand::new(Behavior::Instrument);
    let seen = Arc::clone(&stand.seen);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    for beat in [0.0, 2.0, 2.0, 0.0] {
        seen.lock().unwrap().clear();
        renderer.handle(crate::LaunchCommand::SetPosition { beat });
        renderer.handle(crate::LaunchCommand::Play);
        blocks(&mut renderer, 1, 256);
        renderer.handle(crate::LaunchCommand::Stop);
        blocks(&mut renderer, 1, 256);
        let events = seen.lock().unwrap();
        let notes: Vec<_> = events
            .iter()
            .filter_map(|(_, e)| match e {
                NoteEvent::On { key, .. } => Some((true, *key)),
                NoteEvent::Off { key, .. } => Some((false, *key)),
                _ => None,
            })
            .collect();
        assert_eq!(notes, vec![(true, 81), (false, 81)], "beat {beat}");
    }
}

#[test]
fn stopping_a_plugin_note_joins_the_delayed_release_without_a_step() {
    for latency in [0, 512] {
        for stop in [crate::LaunchCommand::Stop, crate::LaunchCommand::StopHere] {
            let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![plug(vst3()), plug(vst3())]);
            let mut renderer = Renderer::build(
                &p,
                RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(
                    &p,
                    vec![
                        (Stand::new(Behavior::Instrument), INSTRUMENT),
                        (Stand::new(Behavior::Delay(latency)), PluginSlotInfo { latency: latency as u32, ..EFFECT }),
                    ],
                )),
                SR,
                RenderOptions::STOPPED,
            )
            .unwrap();
            renderer.handle(crate::LaunchCommand::SetPosition { beat: 2.0 });
            renderer.handle(crate::LaunchCommand::Play);
            let before = blocks(&mut renderer, 32, 32);
            assert!(before.last().copied().unwrap() > 0.4);
            renderer.handle(stop);
            let after = blocks(&mut renderer, 32, 32);
            let mut joined = vec![*before.last().unwrap()];
            joined.extend(left(&after));
            let largest_step = joined.windows(2).map(|s| (s[1] - s[0]).abs()).fold(0.0, f32::max);
            assert!(largest_step < 0.01, "stop with latency {latency} has step {largest_step}");
            assert_eq!(*after.last().unwrap(), 0.0);
        }
    }
}

/// A hosted instrument takes identified notes only when its slot says it does: one with
/// `note_instances` gets the occurrence id, its expression and its off; one without gets
/// ordinary-note compatibility and no expression.
#[test]
fn identified_notes_reach_a_hosted_instrument_that_takes_them() {
    use crate::{LaunchCommand, LiveEvent, LiveSource};
    use suhina_device_api::{NoteExpressionKind, NoteExpressionState, NoteInstanceEvent, NoteInstanceId};

    let id = NoteInstanceId::from_parts(99, 1).unwrap();
    let on =
        NoteInstanceEvent::On { key: 60, velocity: 0.5, expression: NoteExpressionState::new(12.0, 0.4, 0.2).unwrap() };
    let pressure = NoteInstanceEvent::Expression { kind: NoteExpressionKind::Pressure, value: 0.6 };
    let off = NoteInstanceEvent::Off { key: 60, velocity: 0.5 };

    for note_instances in [false, true] {
        let mut p = project(Vec::new(), 1., vec![plug(vst3())]);
        p.assign_ids().unwrap();
        let stand = Stand::new(Behavior::Instrument);
        let seen = Arc::clone(&stand.seen);
        let info = PluginSlotInfo { instrument: true, note_instances, latency: 0 };
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(stand, info)])),
            SR,
            RenderOptions::STOPPED,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let mut live = controller.take_live_input().unwrap();
        controller.send(LaunchCommand::SetArmed { track: TrackId(1), armed: true, input: Default::default() }).unwrap();
        for event in [on, pressure, off] {
            assert!(live.send_from(LiveSource { port: 1, channel: 1 }, LiveEvent::Instance { id, event }));
            blocks(&mut renderer, 2, 64);
        }
        let seen = seen.lock().unwrap();
        let instances: Vec<_> = seen
            .iter()
            .filter_map(|(_, event)| matches!(event, NoteEvent::Instance { .. }).then_some(*event))
            .collect();
        if note_instances {
            assert!(
                matches!(
                    instances.as_slice(),
                    [
                        NoteEvent::Instance { event: NoteInstanceEvent::On { key: 60, .. }, .. },
                        NoteEvent::Instance {
                            event: NoteInstanceEvent::Expression { kind: NoteExpressionKind::Pressure, .. },
                            ..
                        },
                        NoteEvent::Instance { event: NoteInstanceEvent::Off { key: 60, .. }, .. }
                    ]
                ),
                "{instances:?}"
            );
        } else {
            assert!(instances.is_empty(), "{instances:?}");
            assert!(seen.iter().any(|(_, event)| matches!(event, NoteEvent::On { key: 60, .. })));
        }
    }
}

fn diagnostic_slot(processor: Box<dyn PluginProcessor>) -> crate::plugin::PluginSlot {
    crate::plugin::PluginSlot {
        song_delay: 0,
        keyed: false,
        key: 1,
        processor: Some(processor),
        instrument: false,
        note_instances: false,
        latency: 0,
        enabled: true,
        missed: 0,
        busy: 0,
        longest_us: 0,
        sent_at: None,
        late_followers: Box::default(),
        release: false,
        sounding: crate::plugin::Sounding::default(),
        pending_release: crate::plugin::Sounding::default(),
        released: crate::plugin::PluginSlot::released_events(),
        params: crate::plugin_params::SlotParams::new(&plug(vst3()), BEAT as f64, &[]),
    }
}

#[test]
fn unanswered_trips_do_not_replace_the_longest_answered_trip() {
    use std::time::Instant;
    let mut slot = diagnostic_slot(Box::new(Stand::new(Behavior::Gone)));
    slot.longest_us = 7;
    let deadline = Some(Instant::now() + Duration::from_secs(1));
    let mut samples = [0.0; 16];
    slot.run(&mut samples, &[], deadline);
    assert_eq!(slot.longest_us, 7);
    slot.sent_at = Instant::now().checked_sub(Duration::from_millis(10));
    assert!(!slot.finish(&mut samples, deadline));
    assert_eq!(slot.longest_us, 7);
    assert!(slot.sent_at.is_none());
}

#[test]
fn joint_sends_record_busy_and_successful_trip_timing() {
    use std::time::Instant;
    struct JointProbe(bool);
    impl PluginProcessor for JointProbe {
        fn process(&mut self, _: &mut [f32], _: &[(usize, NoteEvent)], _: Duration) -> bool {
            false
        }
        fn send_joint(&mut self, _: &[f32], _: &[(usize, NoteEvent)], _: &[u32], _: Duration) -> Sent {
            if self.0 { Sent::Out } else { Sent::Refused }
        }
        fn wait(&mut self, _: &mut [f32], _: Duration) -> bool {
            self.0
        }
    }
    let deadline = Some(Instant::now() + Duration::from_secs(1));
    let mut samples = [0.0; 16];
    let mut slot = diagnostic_slot(Box::new(JointProbe(false)));
    assert_eq!(slot.send_joint(&mut samples, &[], &[2], deadline), Sent::Refused);
    assert_eq!((slot.busy, slot.missed), (1, 1));
    assert!(slot.sent_at.is_none());
    slot.processor = Some(Box::new(JointProbe(true)));
    assert_eq!(slot.send_joint(&mut samples, &[], &[2], deadline), Sent::Out);
    assert!(slot.sent_at.is_some());
    slot.sent_at = Instant::now().checked_sub(Duration::from_millis(10));
    assert!(slot.finish(&mut samples, deadline));
    assert!(slot.longest_us >= 10_000);
    let longest = slot.longest_us;
    assert_eq!(slot.send_joint(&mut samples, &[], &[2], None), Sent::Out);
    assert!(slot.finish(&mut samples, None));
    assert_eq!(slot.longest_us, longest, "offline work does not pollute real-time diagnostics");
}

/// A plug-in in a host process with others that reads a key: what it was handed as its key.
struct KeyedMember {
    joint: crate::Joint,
    heard: Arc<std::sync::Mutex<f32>>,
    followed: Arc<AtomicUsize>,
}

impl PluginProcessor for KeyedMember {
    fn process(&mut self, _buffer: &mut [f32], _events: &[(usize, NoteEvent)], _timeout: Duration) -> bool {
        true
    }

    fn joint(&self) -> Option<crate::Joint> {
        Some(self.joint)
    }

    fn followed(&mut self, _events: &[(usize, NoteEvent)], _how: crate::Followed) {
        self.followed.fetch_add(1, Ordering::SeqCst);
    }

    fn set_key(&mut self, key: &[f32]) {
        if let Ok(mut heard) = self.heard.lock() {
            *heard = key.iter().fold(*heard, |m, v| m.max(v.abs()));
        }
    }
}

/// A plug-in that reads a key, right after another plug-in of the same host process: it runs
/// its blocks on its own and hears its key, rather than following the other in a joint round
/// trip that carries only the first one's key.
#[test]
fn a_keyed_plug_in_after_another_of_its_process_hears_its_key() {
    let clap = |id: &str| plug(DeviceKind::Clap { id: id.into() });
    let mut p = two_tracks(vec![note(0.0, 2.0, 69)], vec![clap("a"), clap("b")]);
    p.channels[0].devices[1].inputs =
        vec![suhina_model::DeviceInput::key(ChannelId(2), suhina_model::TapPoint::PostFx)];
    let table = Arc::default();
    let trips = Arc::new(AtomicUsize::new(0));
    let heard = Arc::new(std::sync::Mutex::new(0.0f32));
    let followed = Arc::new(AtomicUsize::new(0));
    let mut plugins = Plugins::new();
    let found = plugin_devices(&p);
    plugins.insert(found[0].key, EFFECT, Box::new(Member::new(1, 1, 1.0, &table, &trips)));
    let keyed = KeyedMember {
        joint: crate::Joint { process: 1, member: 2 },
        heard: Arc::clone(&heard),
        followed: Arc::clone(&followed),
    };
    plugins.insert(found[1].key, EFFECT, Box::new(keyed));
    render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        512,
        None,
    )
    .unwrap();
    assert!(*heard.lock().unwrap() > 0.1, "the key reached it: {}", heard.lock().unwrap());
    assert_eq!(followed.load(Ordering::SeqCst), 0, "it never followed the other plug-in");
}

/// The track's notes end at its instrument: a plug-in effect after it (one with a MIDI input,
/// such as a compressor that MIDI notes can trigger) gets none, as an effect on a mixer channel
/// gets none of its instrument's notes; one before the instrument still gets them. The same in
/// a device group's branch.
#[test]
fn notes_end_at_the_instrument_and_an_effect_after_it_gets_none() {
    let seen = || -> Arc<std::sync::Mutex<Vec<(usize, NoteEvent)>>> { Arc::default() };
    let render = |devices: Vec<Device>, stands: Vec<(Stand, PluginSlotInfo)>| {
        let p = project(vec![note(0.0, 1.0, 60)], 2.0, devices);
        render_offline_from(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, stands)),
            SR,
            512,
            None,
        )
        .unwrap()
    };
    let stands = |before: &Arc<std::sync::Mutex<Vec<(usize, NoteEvent)>>>,
                  instrument: &Arc<std::sync::Mutex<Vec<(usize, NoteEvent)>>>,
                  after: &Arc<std::sync::Mutex<Vec<(usize, NoteEvent)>>>| {
        let mut a = Stand::new(Behavior::Gain(1.0));
        a.seen = Arc::clone(before);
        let mut b = Stand::new(Behavior::Instrument);
        b.seen = Arc::clone(instrument);
        let mut c = Stand::new(Behavior::Gain(1.0));
        c.seen = Arc::clone(after);
        vec![(a, EFFECT), (b, INSTRUMENT), (c, EFFECT)]
    };
    let ons = |s: &Arc<std::sync::Mutex<Vec<(usize, NoteEvent)>>>| {
        s.lock().unwrap().iter().filter(|(_, e)| matches!(e, NoteEvent::On { .. })).count()
    };
    let (before, instrument, after) = (seen(), seen(), seen());
    let out = render(vec![plug(vst3()), plug(vst3()), plug(vst3())], stands(&before, &instrument, &after));
    assert!(peak(&out) > 0.0);
    assert_eq!((ons(&before), ons(&instrument), ons(&after)), (1, 1, 0));
    // In a branch of a device group.
    let (before, instrument, after) = (seen(), seen(), seen());
    render(vec![grouped(vec![vec![plug(vst3()), plug(vst3()), plug(vst3())]])], stands(&before, &instrument, &after));
    assert_eq!((ons(&before), ons(&instrument), ons(&after)), (1, 1, 0));
}

/// A plug-in after one with latency hears its sound that much later, so it is told the song that
/// much earlier: a tempo-synced shape lines up with what it hears (#1446). The first plug-in is
/// told the song as it is.
#[test]
fn a_plug_in_after_a_delaying_one_is_told_the_song_of_what_it_hears() {
    const LATENCY: u32 = 4_800;
    let p = project(vec![note(0.0, 1.0, 60)], 8.0, vec![plug(vst3()), plug(vst3())]);
    let (first, second) = (Stand::new(Behavior::Delay(LATENCY as usize)), Stand::new(Behavior::Gain(1.0)));
    let (heard_first, heard_second) = (Arc::clone(&first.songs), Arc::clone(&second.songs));
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(first, PluginSlotInfo { latency: LATENCY, ..EFFECT }), (second, EFFECT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    blocks(&mut renderer, 40, 512);
    let first = *heard_first.lock().unwrap().last().expect("told of the song");
    let second = *heard_second.lock().unwrap().last().expect("told of the song");
    assert!(first.playing && second.playing);
    assert_eq!(first.position - second.position, u64::from(LATENCY));
    let beats = f64::from(LATENCY) * first.tempo / (60.0 * f64::from(SR));
    assert!((first.beat - second.beat - beats).abs() < 1e-9, "{} and {}", first.beat, second.beat);
}

/// Stepping back across a barline steps the bar back too.
#[test]
fn an_earlier_song_position_steps_back_over_a_barline() {
    let song = SongPosition {
        playing: true,
        position: 96_000,
        tempo: 120.0,
        beat: 4.25,
        bar: 1,
        bar_start: 4.0,
        ..SongPosition::default()
    };
    // Half a beat back at 120 BPM and 48 kHz: 12 000 frames.
    let earlier = song.earlier(12_000, 48_000.0);
    assert_eq!((earlier.position, earlier.bar, earlier.bar_start), (84_000, 0, 0.0));
    assert!((earlier.beat - 3.75).abs() < 1e-12);
    // Stopped, nothing moves.
    let stopped = SongPosition { playing: false, ..song };
    assert_eq!(stopped.earlier(12_000, 48_000.0), stopped);
}

/// A playing song at `beat` and `tempo`, in bar 0 of 4/4.
fn playing(position: u64, beat: f64, tempo: f64) -> SongPosition {
    SongPosition { playing: true, position, tempo, beat, ..SongPosition::default() }
}

/// Blocks of 4800 frames (a tenth of a second at 48 kHz) recorded one after another.
fn history(songs: &[SongPosition]) -> crate::plugin::SongHistory {
    let mut history = crate::plugin::SongHistory::new(SR);
    for song in songs {
        history.record(*song, 4_800);
    }
    history
}

/// Across a tempo change the song heard late is the one the transport played then, at its
/// tempo: 120 BPM until beat 0.8, 60 BPM after it.
#[test]
fn the_song_heard_late_keeps_the_tempo_it_was_played_at() {
    let songs = history(&[
        playing(0, 0.0, 120.0),
        playing(4_800, 0.2, 120.0),
        playing(9_600, 0.4, 120.0),
        playing(14_400, 0.6, 120.0),
        playing(19_200, 0.8, 60.0),
        playing(24_000, 0.9, 60.0),
        playing(28_800, 1.0, 60.0),
    ]);
    // Two blocks back: the first block at 60 BPM, as it started.
    let heard = songs.heard(9_600);
    assert_eq!((heard.position, heard.tempo), (19_200, 60.0));
    assert!((heard.beat - 0.8).abs() < 1e-12);
    // Half a block further back: within the last block at 120 BPM.
    let heard = songs.heard(12_000);
    assert_eq!((heard.position, heard.tempo), (16_800, 120.0));
    assert!((heard.beat - 0.7).abs() < 1e-12, "{}", heard.beat);
    // Nothing late: the current block.
    assert_eq!(songs.heard(0), playing(28_800, 1.0, 60.0));
}

/// After a loop's wrap, a plug-in that hears its sound late still hears the end of the pass
/// before; on the first way into the loop it hears what came before the loop.
#[test]
fn the_song_heard_late_follows_a_loop_wrap() {
    let looped = |position, beat| SongPosition {
        cycle: Some((4.0, 7.0)),
        cycle_seconds: Some((2.0, 3.5)),
        bar: 1,
        bar_start: 4.0,
        ..playing(position, beat, 120.0)
    };
    // The pass ends at beat 7 (frame 168 000); the next block starts at beat 4 again.
    let wrapped = history(&[looped(158_400, 6.6), looped(163_200, 6.8), looped(96_000, 4.0), looped(100_800, 4.2)]);
    let heard = wrapped.heard(7_200);
    assert!((heard.beat - 6.9).abs() < 1e-12, "{}", heard.beat);
    assert_eq!(heard.position, 165_600);
    // Into the loop from before it: beat 3.6 on, played straight into beat 4.
    let entered = history(&[
        SongPosition { bar: 0, bar_start: 0.0, ..looped(86_400, 3.6) },
        SongPosition { bar: 0, bar_start: 0.0, ..looped(91_200, 3.8) },
        looped(96_000, 4.0),
        looped(100_800, 4.2),
    ]);
    let heard = entered.heard(7_200);
    assert!((heard.beat - 3.9).abs() < 1e-12, "{}", heard.beat);
    assert_eq!((heard.position, heard.bar, heard.bar_start), (93_600, 0, 0.0));
}

/// Across a time signature change the song heard late is in the bar and signature it was played
/// in: bar 0 in 4/4, bar 1 from beat 4 in 3/4.
#[test]
fn the_song_heard_late_keeps_its_time_signature() {
    let three =
        |position, beat| SongPosition { bar: 1, bar_start: 4.0, numerator: 3, ..playing(position, beat, 120.0) };
    let songs =
        history(&[playing(86_400, 3.6, 120.0), playing(91_200, 3.8, 120.0), three(96_000, 4.0), three(100_800, 4.2)]);
    let heard = songs.heard(7_200);
    assert!((heard.beat - 3.9).abs() < 1e-12, "{}", heard.beat);
    assert_eq!((heard.bar, heard.bar_start, heard.numerator, heard.denominator), (0, 0.0, 4, 4));
    // Before the first block played, the oldest steps back at its own tempo.
    let first = history(&[playing(0, 0.0, 120.0)]);
    assert!((first.heard(4_800).beat + 0.2).abs() < 1e-12);
    // With nothing played, the song stands at the start.
    assert_eq!(crate::plugin::SongHistory::new(SR).heard(4_800), SongPosition::default());
}

/// Two plug-ins one after the other in a group's branch: the second hears the first's latency,
/// as after one in the chain; a plug-in in a branch beside them hears none.
#[test]
fn plug_ins_in_a_group_branch_are_told_the_song_of_the_devices_before_them() {
    const LATENCY: u32 = 4_800;
    let p = project(
        vec![note(0.0, 1.0, 60)],
        8.0,
        vec![grouped(vec![vec![plug(vst3()), plug(vst3())], vec![plug(vst3())]])],
    );
    let stands = [
        Stand::new(Behavior::Delay(LATENCY as usize)),
        Stand::new(Behavior::Gain(1.0)),
        Stand::new(Behavior::Gain(1.0)),
    ];
    let heard: Vec<_> = stands.iter().map(|s| Arc::clone(&s.songs)).collect();
    let infos = [PluginSlotInfo { latency: LATENCY, ..EFFECT }, EFFECT, EFFECT];
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, stands.into_iter().zip(infos).collect())),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    blocks(&mut renderer, 40, 512);
    let last = |i: usize| *heard[i].lock().unwrap().last().expect("told of the song");
    let (first, second, beside) = (last(0), last(1), last(2));
    assert_eq!(first.position - second.position, u64::from(LATENCY));
    assert_eq!(beside.position, first.position, "a parallel branch has nothing before it");
}

/// The main channel's plug-ins hear the whole mix, as late as its latest path: they are told the
/// song that much earlier, and as it is when nothing delays the mix.
#[test]
fn the_main_channels_plug_ins_are_told_the_song_of_the_mix_they_hear() {
    for latency in [0_u32, 4_800] {
        let mut p = project(vec![note(0.0, 1.0, 60)], 8.0, vec![plug(vst3())]);
        p.channels.push(Channel {
            role: ChannelRole::Master,
            devices: vec![plug(vst3())],
            ..Channel::new(ChannelId(2), "Main")
        });
        let (track, main) = (Stand::new(Behavior::Delay(latency as usize)), Stand::new(Behavior::Gain(1.0)));
        let (heard_track, heard_main) = (Arc::clone(&track.songs), Arc::clone(&main.songs));
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(track, PluginSlotInfo { latency, ..EFFECT }), (main, EFFECT)])),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        blocks(&mut renderer, 40, 512);
        let track = *heard_track.lock().unwrap().last().expect("told of the song");
        let main = *heard_main.lock().unwrap().last().expect("the main channel's plug-in is told too");
        assert_eq!(track.position - main.position, u64::from(latency), "latency {latency}");
    }
}

/// A plug-in reports its latency once it has loaded, after the graph was built: the plug-in after
/// it is told the song that much earlier from the next graph on, as it is when the latency was
/// known from the start (the running slot takes the new delay with the rest of its settings).
#[test]
fn a_latency_reported_later_moves_the_song_the_next_plug_in_is_told() {
    const LATENCY: u32 = 2_401;
    let p = project(vec![note(0.0, 8.0, 60)], 8.0, vec![plug(vst3()), plug(vst3())]);
    let keys: Vec<u64> = plugin_devices(&p).iter().map(|d| d.key).collect();
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let info = |first: u32| {
        let mut info = std::collections::HashMap::new();
        info.insert(keys[0], PluginSlotInfo { latency: first, ..EFFECT });
        info.insert(keys[1], EFFECT);
        info
    };
    controller.set_plugin_info(info(0));
    let (first, second) = (Stand::new(Behavior::Gain(1.0)), Stand::new(Behavior::Gain(1.0)));
    let (heard_first, heard_second) = (Arc::clone(&first.songs), Arc::clone(&second.songs));
    controller.send_plugin(keys[0], Box::new(first)).unwrap();
    controller.send_plugin(keys[1], Box::new(second)).unwrap();
    blocks(&mut renderer, 2, 480);
    controller.update(&p).unwrap();
    blocks(&mut renderer, 4, 480);
    let gap = |a: &Arc<std::sync::Mutex<Vec<SongPosition>>>, b: &Arc<std::sync::Mutex<Vec<SongPosition>>>| {
        let (a, b) = (*a.lock().unwrap().last().unwrap(), *b.lock().unwrap().last().unwrap());
        a.position - b.position
    };
    assert_eq!(gap(&heard_first, &heard_second), 0, "no latency yet");
    // The first one tells its latency: a new graph, the same running plug-ins.
    controller.set_plugin_info(info(LATENCY));
    controller.update(&p).unwrap();
    blocks(&mut renderer, 4, 480);
    assert_eq!(gap(&heard_first, &heard_second), u64::from(LATENCY));
}

/// More plug-ins can finish starting between two blocks than the queue to the audio thread
/// holds (a big project opening, #1831). The ones it has no room for come back, are sent again
/// once the audio thread has taken the first, and every one of them plays.
#[test]
fn a_full_plug_in_queue_hands_a_processor_back_and_takes_it_after_a_block() {
    // Five tracks of thirty: a channel holds at most 64 devices.
    const COUNT: usize = 150;
    let mut p = project(vec![note(0.0, 8.0, 69)], 8.0, (0..30).map(|_| plug(vst3())).collect());
    for id in 2..=5 {
        let (mut track, mut channel) = (p.tracks[0].clone(), p.channels[0].clone());
        (track.id, track.channel, channel.id) = (TrackId(id), Some(ChannelId(id)), ChannelId(id));
        let mut lane = p.arrangement.lanes[0].clone();
        lane.track = Some(TrackId(id));
        p.tracks.push(track);
        p.channels.push(channel);
        p.arrangement.lanes.push(lane);
    }
    p.launcher.columns.clear();
    let keys: Vec<u64> = plugin_devices(&p).iter().map(|d| d.key).collect();
    assert_eq!(keys.len(), COUNT);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    controller.set_plugin_info(keys.iter().map(|key| (*key, EFFECT)).collect());
    controller.update(&p).unwrap();
    blocks(&mut renderer, 4, 480);

    let mut heard = Vec::new();
    let mut waiting = Vec::new();
    for key in &keys {
        let stand = Stand::new(Behavior::Gain(1.0));
        heard.push(Arc::clone(&stand.songs));
        if let Err(crate::PluginNotTaken(back)) = controller.send_plugin(*key, Box::new(stand)) {
            waiting.push((*key, back));
        }
    }
    assert!(!waiting.is_empty() && waiting.len() < COUNT, "{} of {COUNT} came back", waiting.len());
    // Each block the audio thread takes what the queue holds, so the rest fit after it.
    let mut rounds = 0;
    while !waiting.is_empty() {
        blocks(&mut renderer, 1, 480);
        let before = waiting.len();
        let mut still = Vec::new();
        for (key, processor) in waiting {
            if let Err(crate::PluginNotTaken(back)) = controller.send_plugin(key, processor) {
                still.push((key, back));
            }
        }
        waiting = still;
        assert!(waiting.len() < before, "a block made no room in the queue");
        rounds += 1;
        assert!(rounds <= COUNT, "the queue never emptied");
    }
    blocks(&mut renderer, 2, 480);
    let silent = heard.iter().filter(|songs| songs.lock().unwrap().is_empty()).count();
    assert_eq!(silent, 0, "{silent} of {COUNT} plug-ins were never run");
}

/// A group holding a plug-in instrument switched off and on again while playing plays again:
/// with the group off the graph has no slot for the plug-in, and its processor went back with
/// the old graph and was dropped, so the instrument stayed silent once switched on. The
/// plug-in alone and inside the group, which keep their slot, are checked too.
#[test]
fn a_plug_in_in_a_group_switched_off_and_on_while_playing_plays_again() {
    let notes: Vec<_> = (0..32).map(|i| note(f64::from(i) * 0.25, 0.2, 60)).collect();
    let grouped = |d: Device| {
        Device::group("G", DeviceGroup::with_branches(vec![Branch { devices: vec![d], ..Branch::new("B") }]))
    };
    for (name, devices, path) in [
        ("the plug-in", vec![plug(vst3())], vec![0usize]),
        ("its group", vec![grouped(plug(vst3()))], vec![0]),
        ("the plug-in in its group", vec![grouped(plug(vst3()))], vec![0, 0, 0]),
    ] {
        let mut p = project(notes.clone(), 8., devices);
        p.assign_ids().unwrap();
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(Stand::new(Behavior::Instrument), INSTRUMENT)])),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        assert!(peak(&blocks(&mut renderer, 25, 480)) > 0.4, "{name}: plays first");
        for on in [false, true] {
            device_at_mut(&mut p.channels[0].devices, &path).unwrap().enabled = on;
            controller.update(&p).unwrap();
            let heard = peak(&blocks(&mut renderer, 50, 480)[24_000..]);
            if on {
                assert!(heard > 0.4, "{name}: plays again once switched on: {heard}");
            } else {
                assert_eq!(heard, 0., "{name}: silent while off");
            }
        }
    }
}

/// A note that ends while its plug-in instrument is off (switched off itself, or its group, or
/// it inside its group) does not sound on once it is on again: the plug-in heard none of the
/// note offs meanwhile, so its first block back starts with an all-notes-off. No note follows,
/// so nothing else would end it.
#[test]
fn a_note_that_ended_while_its_plug_in_was_off_does_not_sound_on() {
    let grouped = |d: Device| {
        Device::group("G", DeviceGroup::with_branches(vec![Branch { devices: vec![d], ..Branch::new("B") }]))
    };
    for (name, devices, path) in [
        ("the plug-in", vec![plug(vst3())], vec![0usize]),
        ("its group", vec![grouped(plug(vst3()))], vec![0]),
        ("the plug-in in its group", vec![grouped(plug(vst3()))], vec![0, 0, 0]),
    ] {
        let mut p = project(vec![note(0.0, 1.0, 60)], 8., devices);
        p.assign_ids().unwrap();
        let stand = Stand::new(Behavior::Instrument);
        let seen = Arc::clone(&stand.seen);
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let beat = BEAT / 480;
        assert!(peak(&blocks(&mut renderer, beat / 4, 480)) > 0.4, "{name}: plays first");
        // Off at a quarter beat, while the note sounds; on again at two beats, after its end.
        for on in [false, true] {
            device_at_mut(&mut p.channels[0].devices, &path).unwrap().enabled = on;
            controller.update(&p).unwrap();
            if !on {
                blocks(&mut renderer, 2 * beat, 480);
            }
        }
        let heard = peak(&blocks(&mut renderer, beat, 480)[24_000..]);
        assert_eq!(heard, 0., "{name}: the ended note sounds on");
        let offs = seen.lock().unwrap().iter().filter(|(_, e)| matches!(e, NoteEvent::Off { key: 60, .. })).count();
        assert!(offs >= 1, "{name}: key 60 not released");
    }
}

/// The release at the start of a slot's first block back names each key the plug-in was handed
/// and not released, on its own channel, and the pedals left down; no all-notes-off.
#[test]
fn the_release_names_each_held_key_on_its_channel() {
    use crate::plugin::{Sounding, released};
    let mut sounding = Sounding::default();
    sounding.hear(
        &[
            (0, NoteEvent::On { key: 60, velocity: 1.0 }),
            (0, NoteEvent::On { key: 62, velocity: 1.0 }),
            (5, NoteEvent::Channel(3)),
            (5, NoteEvent::On { key: 64, velocity: 1.0 }),
            (6, NoteEvent::Channel(3)),
            (6, NoteEvent::Controller { number: 64, value: 1.0 }),
            (9, NoteEvent::Off { key: 62, velocity: 0.5 }),
        ],
        true,
    );
    let mut room = crate::plugin::PluginSlot::released_events();
    let new = [(10, NoteEvent::On { key: 67, velocity: 1.0 })];
    let (out, prefix) = released(&mut room, true, &sounding, &new);
    let off = |key| NoteEvent::Off { key, velocity: 0.5 };
    assert_eq!(prefix, 5);
    assert_eq!(
        out,
        [
            (0, off(60)),
            (0, NoteEvent::Channel(3)),
            (0, NoteEvent::Controller { number: 64, value: 0.0 }),
            (0, NoteEvent::Channel(3)),
            (0, off(64)),
            (10, NoteEvent::On { key: 67, velocity: 1.0 }),
        ]
    );
    // Not delivered, a note off does not count: the key may still sound.
    sounding.hear(&[(0, off(60))], false);
    assert!(released(&mut room, true, &sounding, &[]).0.contains(&(0, off(60))));
    let (out, prefix) = released(&mut room, false, &sounding, &new);
    assert_eq!((out, prefix), (&new[..], 0));
}

/// A plug-in switched on again releases what it held also when it ignores an all-notes-off
/// (`Deaf`), and a note that starts in its first block back sounds also when it applies an
/// all-notes-off to the whole block (`WholeBlock`).
#[test]
fn a_plug_in_switched_on_again_releases_its_notes_and_plays_the_new_ones() {
    for behavior in [Behavior::Deaf, Behavior::WholeBlock] {
        // Key 60 ends while the plug-in is off; key 64 starts in its first block back (at frame
        // 240 of it: 2.25 beats, the block starting at 112 blocks of 480).
        let mut p = project(vec![note(0.0, 1.0, 60), note(2.25, 0.25, 64)], 8., vec![plug(vst3())]);
        p.assign_ids().unwrap();
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(Stand::new(behavior), INSTRUMENT)])),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let beat = BEAT / 480;
        assert!(peak(&blocks(&mut renderer, beat / 4, 480)) > 0.4, "{behavior:?}: plays first");
        for on in [false, true] {
            p.channels[0].devices[0].enabled = on;
            controller.update(&p).unwrap();
            if !on {
                blocks(&mut renderer, 2 * beat, 480);
            }
        }
        let out = blocks(&mut renderer, beat, 480);
        assert!(peak(&out[480..960]) > 0.4, "{behavior:?}: the note in the first block back is lost");
        assert_eq!(peak(&out[24_000..]), 0., "{behavior:?}: the ended note sounds on");
    }
}

/// More plug-ins than the queues between the threads hold (64), in groups switched off in one
/// edit and on again in the next, all play again, and a plug-in removed while its group is off
/// goes back with the graph: the plug-ins of a switched-off group keep a slot in the graph, so
/// how many there are does not matter.
#[test]
fn many_plug_ins_in_groups_switched_off_and_on_all_play_again() {
    const EACH: usize = 30;
    let group = || {
        let devices = (0..EACH).map(|_| plug(vst3())).collect();
        Device::group("G", DeviceGroup::with_branches(vec![Branch { devices, ..Branch::new("B") }]))
    };
    let notes: Vec<_> = (0..32).map(|i| note(f64::from(i) * 0.25, 0.2, 60)).collect();
    // Three tracks, each with a group of 30 plug-ins.
    let mut p = project(notes, 8., vec![group()]);
    for n in 2..=3 {
        p.tracks.push(Track { channel: Some(ChannelId(n)), ..p.tracks[0].clone() });
        p.tracks.last_mut().unwrap().id = TrackId(n);
        p.channels.push(Channel { devices: vec![group()], ..Channel::new(ChannelId(n), "C") });
        let mut lane = p.arrangement.lanes[0].clone();
        lane.track = Some(TrackId(n));
        p.arrangement.lanes.push(lane);
    }
    p.assign_ids().unwrap();
    let stands: Vec<Stand> = (0..3 * EACH).map(|_| Stand::new(Behavior::Instrument)).collect();
    let seen: Vec<_> = stands.iter().map(|s| Arc::clone(&s.seen)).collect();
    let dropped: Vec<_> = stands.iter().map(|s| Arc::clone(&s.dropped)).collect();
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, stands.into_iter().map(|s| (s, INSTRUMENT)).collect())),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    blocks(&mut renderer, 25, 480);
    for on in [false, true] {
        for channel in &mut p.channels {
            channel.devices[0].enabled = on;
        }
        controller.update(&p).unwrap();
        blocks(&mut renderer, 25, 480);
    }
    controller.collect();
    for s in &seen {
        s.lock().unwrap().clear();
    }
    blocks(&mut renderer, 50, 480);
    let silent = seen.iter().filter(|s| s.lock().unwrap().is_empty()).count();
    assert_eq!(silent, 0, "{silent} of {} plug-ins got no notes once on again", 3 * EACH);
    let gone = dropped.iter().filter(|d| d.load(Ordering::SeqCst) > 0).count();
    assert_eq!(gone, 0, "{gone} plug-ins were dropped");
    // The first group off, then its first plug-in removed: that one goes back, no other.
    p.channels[0].devices[0].enabled = false;
    controller.update(&p).unwrap();
    blocks(&mut renderer, 25, 480);
    if let DeviceKind::Group(g) = &mut p.channels[0].devices[0].kind {
        g.branches[0].devices.remove(0);
    }
    controller.update(&p).unwrap();
    blocks(&mut renderer, 25, 480);
    controller.update(&p).unwrap();
    blocks(&mut renderer, 25, 480);
    controller.collect();
    let gone: Vec<usize> = (0..dropped.len()).filter(|&i| dropped[i].load(Ordering::SeqCst) > 0).collect();
    assert_eq!(gone, vec![0], "the removed plug-in goes back, and only it");
}

/// A plug-in in a drum kit return and a plug-in on a high pad keep their processors when the kit
/// is switched off and on: the kept-slot walk must cover all `MAX_DRUM_PADS` pads and returns.
#[test]
fn a_drum_kit_plug_in_on_a_high_pad_or_return_survives_the_kit_switched_off_and_on() {
    let notes: Vec<Note> = (0..32).map(|i| note(f64::from(i) * 0.25, 0.2, 0)).collect();
    let mut high_pad = (0..MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect::<Vec<_>>();
    high_pad[MAX_DRUM_PADS - 1].devices = vec![plug(vst3())];
    for (name, kit, notes) in [
        ("return", drum_kit_with_return_plugin(1.0), notes.clone()),
        (
            "high pad",
            Device::drum_kit("Kit", high_pad),
            (0..32).map(|i| note(f64::from(i) * 0.25, 0.2, (MAX_DRUM_PADS - 1) as u8)).collect(),
        ),
    ] {
        let mut p = project(notes, 8., vec![kit]);
        p.assign_ids().unwrap();
        let stand = Stand::new(if name == "return" { Behavior::Gain(0.5) } else { Behavior::Instrument });
        let dropped = Arc::clone(&stand.dropped);
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, vec![(stand, if name == "return" { EFFECT } else { INSTRUMENT })])),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        assert!(peak(&blocks(&mut renderer, 25, 480)) > 0.01, "{name}: plays first");
        for on in [false, true] {
            p.channels[0].devices[0].enabled = on;
            controller.update(&p).unwrap();
            let heard = peak(&blocks(&mut renderer, 50, 480)[24_000..]);
            if on {
                assert!(heard > 0.01, "{name}: plays again once switched on: {heard}");
            } else {
                assert_eq!(heard, 0., "{name}: silent while off");
            }
        }
        controller.collect();
        assert_eq!(dropped.load(Ordering::SeqCst), 0, "{name}: plug-in was dropped");
    }
}

/// A Faust device inside a switched-off group keeps its processor too, like the other hosted
/// kinds.
#[test]
fn a_faust_plug_in_in_a_group_switched_off_and_on_plays_again() {
    let notes: Vec<_> = (0..32).map(|i| note(f64::from(i) * 0.25, 0.2, 60)).collect();
    let mut faust = plug(DeviceKind::Faust { path: "/plugins/synth.dsp".into() });
    faust.instrument = true;
    let grouped =
        Device::group("G", DeviceGroup::with_branches(vec![Branch { devices: vec![faust], ..Branch::new("B") }]));
    let mut p = project(notes, 8., vec![grouped]);
    p.assign_ids().unwrap();
    let stand = Stand::new(Behavior::Instrument);
    let dropped = Arc::clone(&stand.dropped);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![(stand, INSTRUMENT)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    assert!(peak(&blocks(&mut renderer, 25, 480)) > 0.4, "plays first");
    for on in [false, true] {
        p.channels[0].devices[0].enabled = on;
        controller.update(&p).unwrap();
        let heard = peak(&blocks(&mut renderer, 50, 480)[24_000..]);
        if on {
            assert!(heard > 0.4, "plays again once switched on: {heard}");
        } else {
            assert_eq!(heard, 0., "silent while off");
        }
    }
    controller.collect();
    assert_eq!(dropped.load(Ordering::SeqCst), 0, "the plug-in was dropped");
}

/// A joint block records its events on the lead and on every follower, so switching either off
/// and on again releases what it held; a refused follower block did not deliver the events.
#[test]
fn joint_blocks_update_what_each_plug_in_may_hold() {
    use crate::plugin::{PluginSlot, released};
    use crate::{Followed, Joint};
    struct Joined;
    impl PluginProcessor for Joined {
        fn process(&mut self, _: &mut [f32], _: &[(usize, NoteEvent)], _: Duration) -> bool {
            true
        }
        fn joint(&self) -> Option<Joint> {
            Some(Joint { process: 1, member: 1 })
        }
        fn send_joint(&mut self, _: &[f32], _: &[(usize, NoteEvent)], _: &[u32], _: Duration) -> Sent {
            Sent::Out
        }
        fn followed(&mut self, _: &[(usize, NoteEvent)], _: Followed) {}
    }
    let on = [(0, NoteEvent::On { key: 60, velocity: 1.0 })];
    let off = [(5, NoteEvent::Off { key: 60, velocity: 0.5 })];
    let released_event = (0, NoteEvent::Off { key: 60, velocity: 0.5 });
    let mut room = PluginSlot::released_events();
    let mut lead = diagnostic_slot(Box::new(Joined));
    let mut span = [0.0f32; 2];
    assert_eq!(lead.send_joint(&mut span, &on, &[], None), Sent::Out);
    assert!(released(&mut room, true, &lead.sounding, &[]).0.contains(&released_event), "lead");
    let mut follower = diagnostic_slot(Box::new(Joined));
    follower.followed(&mut span, &on, Followed::Answered);
    assert!(released(&mut room, true, &follower.sounding, &[]).0.contains(&released_event), "follower");
    follower.followed(&mut span, &off, Followed::Refused);
    assert!(
        released(&mut room, true, &follower.sounding, &[]).0.contains(&released_event),
        "a refused block must not clear a held note"
    );
    follower.followed(&mut span, &off, Followed::Answered);
    assert!(released(&mut room, true, &follower.sounding, &[]).0.is_empty(), "an answered block delivers the note off");
}

/// Identified notes are tracked by their occurrence id, cleared by a delivered off or choke,
/// and released with matching `NoteInstanceEvent`s rather than an ordinary note off.
#[test]
fn identified_notes_are_released_by_their_id() {
    use crate::plugin::{PluginSlot, Sounding, released};
    use suhina_device_api::{NoteExpressionState, NoteInstanceEvent, NoteInstanceId};
    let id = NoteInstanceId::from_parts(7, 1).unwrap();
    let on = [(
        0,
        NoteEvent::Instance {
            id,
            event: NoteInstanceEvent::On { key: 60, velocity: 1.0, expression: NoteExpressionState::NEUTRAL },
        },
    )];
    let off = NoteEvent::Instance { id, event: NoteInstanceEvent::Off { key: 60, velocity: 0.5 } };
    let choke = NoteEvent::Instance { id, event: NoteInstanceEvent::Choke { key: 60 } };
    let mut sounding = Sounding::default();
    let mut room = PluginSlot::released_events();
    sounding.hear(&on, true);
    let (out, _) = released(&mut room, true, &sounding, &[]);
    let out = out.to_vec();
    assert_eq!(out, [(0, off)], "the held identified note is released by id");
    sounding.hear(&out, true);
    assert!(released(&mut room, true, &sounding, &[]).0.is_empty(), "a delivered release clears it");
    sounding.hear(&on, true);
    sounding.hear(&[(5, off)], true);
    assert!(released(&mut room, true, &sounding, &[]).0.is_empty(), "a delivered off clears it");
    sounding.hear(&on, true);
    sounding.hear(&[(5, choke)], true);
    assert!(released(&mut room, true, &sounding, &[]).0.is_empty(), "a delivered choke clears it");
    sounding.hear(&on, true);
    sounding.hear(&[(5, off)], false);
    assert_eq!(released(&mut room, true, &sounding, &[]).0, [(0, off)], "an undelivered off keeps it");
    sounding.hear(&[(0, NoteEvent::AllNotesOff)], true);
    assert!(released(&mut room, true, &sounding, &[]).0.is_empty(), "all notes off clears it");
    let id2 = NoteInstanceId::from_parts(7, 2).unwrap();
    let on2 = NoteEvent::Instance {
        id: id2,
        event: NoteInstanceEvent::On { key: 64, velocity: 1.0, expression: NoteExpressionState::NEUTRAL },
    };
    let mut channeled = Sounding::default();
    channeled.hear(&[(0, NoteEvent::Channel(3)), (0, on2)], true);
    assert_eq!(
        released(&mut room, true, &channeled, &[]).0,
        [
            (0, NoteEvent::Channel(3)),
            (0, NoteEvent::Instance { id: id2, event: NoteInstanceEvent::Off { key: 64, velocity: 0.5 } }),
        ]
    );
}

/// Releases take more than one block when the held keys exceed one batch, and a note that
/// starts in the first block back is not released with them.
#[test]
fn releases_continue_across_blocks_without_releasing_notes_started_meanwhile() {
    use crate::plugin::{PluginSlot, released};
    let stand = Stand::new(Behavior::Gain(1.0));
    let seen = Arc::clone(&stand.seen);
    let mut slot = diagnostic_slot(Box::new(stand));
    // 127 keys on channel 1 and 127 on channel 2 need 508 release entries; two more keys on
    // channel 3 fill the batch, and its third key waits for the next block. Key 127 stays out
    // of the held notes for the new note below.
    let mut held = Vec::new();
    for (channel, key) in (1u8..=2).flat_map(|c| (0u8..127).map(move |k| (c, k))) {
        held.push((0, NoteEvent::Channel(channel)));
        held.push((0, NoteEvent::On { key, velocity: 1.0 }));
    }
    for key in 0u8..3 {
        held.push((0, NoteEvent::Channel(3)));
        held.push((0, NoteEvent::On { key, velocity: 1.0 }));
    }
    slot.sounding.hear(&held, true);
    slot.begin_release();
    let new_note = [(0, NoteEvent::On { key: 127, velocity: 1.0 })];
    let mut span = [0.0f32; 2];
    slot.run(&mut span, &new_note, None);
    assert!(slot.release, "the third key on channel 3 still waits");
    assert!(!slot.pending_release.is_empty(), "the pending release is kept until delivered");
    slot.run(&mut span, &[], None);
    assert!(!slot.release, "the remaining key is released in the next block");
    let seen: Vec<NoteEvent> = seen.lock().unwrap().iter().map(|(_, event)| *event).collect();
    let offs = seen.iter().filter(|event| matches!(event, NoteEvent::Off { .. })).count();
    assert_eq!(offs, 257, "every held key is released once: {offs} releases");
    assert!(
        !seen.iter().any(|event| matches!(event, NoteEvent::Off { key: 127, .. })),
        "the note started in the first block back is not released"
    );
    let mut room = PluginSlot::released_events();
    assert_eq!(
        released(&mut room, true, &slot.sounding, &[]).0,
        [(0, NoteEvent::Off { key: 127, velocity: 0.5 })],
        "the new note stays tracked as sounding"
    );
}

/// A new note on a key whose old release is still waiting in a later batch cancels that
/// pending release, so the later batch does not end the new note.
#[test]
fn a_new_note_cancels_a_pending_release_for_its_key() {
    use crate::plugin::{PluginSlot, released};
    let stand = Stand::new(Behavior::Gain(1.0));
    let seen = Arc::clone(&stand.seen);
    let mut slot = diagnostic_slot(Box::new(stand));
    let mut held = Vec::new();
    for (channel, key) in (1u8..=2).flat_map(|c| (0u8..127).map(move |k| (c, k))) {
        held.push((0, NoteEvent::Channel(channel)));
        held.push((0, NoteEvent::On { key, velocity: 1.0 }));
    }
    for key in 125u8..128 {
        held.push((0, NoteEvent::Channel(3)));
        held.push((0, NoteEvent::On { key, velocity: 1.0 }));
    }
    slot.sounding.hear(&held, true);
    slot.begin_release();
    // Channel 3 key 127 is the one release entry that did not fit in the first batch.
    let new_note = [(0, NoteEvent::Channel(3)), (0, NoteEvent::On { key: 127, velocity: 1.0 })];
    let mut span = [0.0f32; 2];
    slot.run(&mut span, &new_note, None);
    assert!(!slot.release, "the new note superseded the pending key, emptying the release");
    slot.run(&mut span, &[], None);
    let seen: Vec<NoteEvent> = seen.lock().unwrap().iter().map(|(_, event)| *event).collect();
    assert!(
        !seen.iter().any(|event| matches!(event, NoteEvent::Off { key: 127, .. })),
        "the delayed release must not end the new note on key 127: {seen:?}"
    );
    let mut room = PluginSlot::released_events();
    assert_eq!(
        released(&mut room, true, &slot.sounding, &[]).0,
        [(0, NoteEvent::Channel(3)), (0, NoteEvent::Off { key: 127, velocity: 0.5 })],
        "the new note stays tracked as sounding"
    );
}

/// `Sounding::retire` forgets keys, pedals, occurrences and all-notes-off state superseded by
/// delivered events without adding new held state.
#[test]
fn retire_clears_pending_state_superseded_by_newer_events() {
    use crate::plugin::Sounding;
    use suhina_device_api::{NoteExpressionState, NoteInstanceEvent, NoteInstanceId};
    let id = NoteInstanceId::from_parts(9, 1).unwrap();
    let on_instance = NoteEvent::Instance {
        id,
        event: NoteInstanceEvent::On { key: 60, velocity: 1.0, expression: NoteExpressionState::NEUTRAL },
    };
    let off_instance = NoteEvent::Instance { id, event: NoteInstanceEvent::Off { key: 60, velocity: 0.5 } };
    let mut sounding = Sounding::default();
    sounding.hear(
        &[
            (0, NoteEvent::On { key: 60, velocity: 1.0 }),
            (0, NoteEvent::Channel(3)),
            (0, NoteEvent::Controller { number: 64, value: 1.0 }),
            (0, on_instance),
        ],
        true,
    );
    sounding.retire(&[
        (0, NoteEvent::On { key: 60, velocity: 1.0 }),
        (0, NoteEvent::Channel(3)),
        (0, NoteEvent::Controller { number: 64, value: 0.0 }),
        (0, off_instance),
    ]);
    assert!(sounding.is_empty(), "newer key, pedal and occurrence events retire the old ones");
    let mut sounding = Sounding::default();
    sounding.hear(
        &[
            (0, NoteEvent::On { key: 62, velocity: 1.0 }),
            (0, NoteEvent::Controller { number: 64, value: 1.0 }),
            (0, on_instance),
        ],
        true,
    );
    sounding.retire(&[(0, NoteEvent::AllNotesOff)]);
    assert!(sounding.is_empty(), "all-notes-off retires the keys, pedal and occurrences");
}

/// A drum kit with one FM Synth pad sending `send` into a return holding one VST3 plug-in.
fn drum_kit_with_return_plugin(send: f64) -> Device {
    let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    pads[0].devices = vec![device("fm-synth", &[])];
    pads[0].sends = vec![send];
    let mut kit = Device::drum_kit("Kit", pads);
    if let DeviceKind::Group(group) = &mut kit.kind {
        group.returns = vec![ReturnChain { devices: vec![plug(vst3())], ..ReturnChain::new("Fx") }];
    }
    kit
}

/// A hosted effect plug-in that only answers through `send`/`wait`, as a real host process does.
struct DeferredGain {
    gain: f32,
    pending: Vec<f32>,
    sends: Arc<AtomicUsize>,
    waits: Arc<AtomicUsize>,
}

impl DeferredGain {
    fn new(gain: f32) -> Self {
        Self { gain, pending: Vec::with_capacity(1024 * 2), sends: Arc::default(), waits: Arc::default() }
    }
}

impl PluginProcessor for DeferredGain {
    fn process(&mut self, _: &mut [f32], _: &[(usize, NoteEvent)], _: Duration) -> bool {
        false
    }

    fn send(&mut self, buffer: &[f32], _: &[(usize, NoteEvent)], _: Duration) -> Sent {
        self.sends.fetch_add(1, Ordering::SeqCst);
        self.pending.clear();
        self.pending.extend(buffer.iter().map(|sample| sample * self.gain));
        Sent::Out
    }

    fn wait(&mut self, buffer: &mut [f32], _: Duration) -> bool {
        self.waits.fetch_add(1, Ordering::SeqCst);
        if buffer.len() != self.pending.len() {
            return false;
        }
        buffer.copy_from_slice(&self.pending);
        true
    }
}

#[test]
fn an_effect_plugin_in_a_drum_kit_return_runs_over_the_pads_sends() {
    let render = |send: f64| {
        let p = project(vec![note(0.0, 0.3, 0)], 0.4, vec![drum_kit_with_return_plugin(send)]);
        let plugins = plugins(&p, vec![(Stand::new(Behavior::Gain(0.5)), EFFECT)]);
        render_offline_from(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
            SR,
            512,
            None,
        )
        .unwrap_or_else(|e| panic!("return plug-in render: {e:?}"))
    };
    let dry = render(0.0);
    let wet = render(1.0);
    assert!(peak(&dry) > 0.01);
    let expected: Vec<f32> = dry.iter().map(|s| s * 1.5).collect();
    let diff = max_diff(&wet, &expected);
    assert!(diff < 1e-4, "the return plug-in halves the sent pad sound: diff {diff}");
}

#[test]
fn a_deferred_effect_plugin_in_a_drum_kit_return_is_waited_for() {
    let p = project(vec![note(0.0, 0.3, 0)], 0.4, vec![drum_kit_with_return_plugin(1.0)]);
    let dry_p = project(vec![note(0.0, 0.3, 0)], 0.4, vec![drum_kit_with_return_plugin(0.0)]);
    let dry = render_offline_from(
        &dry_p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        512,
        None,
    )
    .unwrap();
    assert!(peak(&dry) > 0.01);
    let key = plugin_devices(&p)[0].key;
    let deferred = DeferredGain::new(0.5);
    let (sends, waits) = (Arc::clone(&deferred.sends), Arc::clone(&deferred.waits));
    let mut plugins = Plugins::new();
    plugins.insert(key, EFFECT, Box::new(deferred));
    let wet = render_offline_from(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        512,
        None,
    )
    .unwrap();
    assert!(sends.load(Ordering::SeqCst) > 0, "the return plug-in received blocks");
    assert!(waits.load(Ordering::SeqCst) > 0, "the group waited for the return plug-in");
    let expected: Vec<f32> = dry.iter().map(|s| s * 1.5).collect();
    let diff = max_diff(&wet, &expected);
    assert!(diff < 1e-4, "the return plug-in halves the sent pad sound: diff {diff}");
}

#[test]
fn a_drum_kit_return_plugin_arrives_and_survives_an_edit() {
    let p = project(vec![note(0.0, 4.0, 0)], 4.0, vec![drum_kit_with_return_plugin(1.0)]);
    let key = plugin_devices(&p)[0].key;
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut info = std::collections::HashMap::new();
    info.insert(key, EFFECT);
    controller.set_plugin_info(info);
    let deferred = DeferredGain::new(0.0);
    let (sends, waits) = (Arc::clone(&deferred.sends), Arc::clone(&deferred.waits));
    controller.send_plugin(key, Box::new(deferred)).unwrap();
    blocks(&mut renderer, 2, 480);
    controller.update(&p).unwrap();
    blocks(&mut renderer, 4, 480);
    assert!(sends.load(Ordering::SeqCst) > 0, "the return plug-in received blocks");
    assert!(waits.load(Ordering::SeqCst) > 0, "the group waited for the return plug-in");
    let (sent_before, waited_before) = (sends.load(Ordering::SeqCst), waits.load(Ordering::SeqCst));

    // A device added before the kit swaps the graph and carries the running return plug-in.
    let mut edited = p.clone();
    edited.channels[0].devices.insert(0, device("utility", &[]));
    controller.update(&edited).unwrap();
    blocks(&mut renderer, 4, 480);
    assert!(sends.load(Ordering::SeqCst) > sent_before, "the carried return plug-in kept running");
    assert!(waits.load(Ordering::SeqCst) > waited_before, "and kept being waited for");
}
