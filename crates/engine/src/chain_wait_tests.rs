// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Chains that wait for their own plug-ins only (#151): a chain goes on to its next plug-in as
//! soon as the one it handed its block to answers, while the other chains' plug-ins are still
//! out, and a slow or hung plug-in holds up only its own chain, and that only until the block's
//! deadline. Stand-in plug-ins answer after a set time, measured on the engine's manual clock
//! (`Manual`): waiting moves it and nothing sleeps, so a test gives the same result on a slow
//! machine as on a fast one.

use crate::clock::{self, Manual};
use crate::{RenderInputs, RenderOptions};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use suhina_device_api::NoteEvent;
use suhina_model::*;

use crate::chain_tests::{device, max_diff, note, peak, project};
use crate::{AudioPool, PluginProcessor, PluginSlotInfo, Plugins, Renderer, Sent, plugin_devices};

/// A low sample rate, so a block of the most frames a chain runs at once (1024) has a deadline
/// (60 % of 128 ms) long enough for plug-ins that take tens of milliseconds.
const SR: u32 = 8000;
const FRAMES: usize = 1024;
const EFFECT: PluginSlotInfo = PluginSlotInfo { instrument: false, note_instances: false, latency: 0 };
/// How long a slow stand-in takes to answer, and a quick one.
const SLOW: Duration = Duration::from_millis(25);
const QUICK: Duration = Duration::from_millis(1);
/// Longer than any block's deadline: a plug-in that hangs.
const HUNG: Duration = Duration::from_secs(3600);

/// When a stand-in was handed a block and when its answer was due.
#[derive(Clone, Copy, Debug)]
struct Hand {
    name: &'static str,
    sent: Instant,
    due: Instant,
}

/// A plug-in that scales the sound by `gain` and answers each block `delay` after it is handed
/// over, logging each hand-over.
struct Timed {
    name: &'static str,
    gain: f32,
    delay: Duration,
    due: Option<Instant>,
    result: Vec<f32>,
    log: Arc<Mutex<Vec<Hand>>>,
}

impl Timed {
    fn new(name: &'static str, gain: f32, delay: Duration, log: &Arc<Mutex<Vec<Hand>>>) -> Self {
        Self { name, gain, delay, due: None, result: Vec::new(), log: Arc::clone(log) }
    }
}

impl PluginProcessor for Timed {
    fn process(&mut self, buffer: &mut [f32], _: &[(usize, NoteEvent)], timeout: Duration) -> bool {
        if self.delay > timeout {
            Manual::advance_to(clock::now() + timeout);
            return false;
        }
        Manual::advance_to(clock::now() + self.delay);
        buffer.iter_mut().for_each(|s| *s *= self.gain);
        true
    }

    fn send(&mut self, buffer: &[f32], _: &[(usize, NoteEvent)], _: Duration) -> Sent {
        let sent = clock::now();
        let due = sent + self.delay;
        self.due = Some(due);
        self.result = buffer.iter().map(|s| s * self.gain).collect();
        self.log.lock().unwrap().push(Hand { name: self.name, sent, due });
        Sent::Out
    }

    fn poll(&mut self, until: Instant) -> bool {
        let Some(due) = self.due else { return true };
        Manual::advance_to(until.min(due));
        clock::now() >= due
    }

    fn wait(&mut self, buffer: &mut [f32], timeout: Duration) -> bool {
        let Some(due) = self.due.take() else { return false };
        let limit = clock::now() + timeout;
        if due > limit {
            Manual::advance_to(limit);
            return false;
        }
        Manual::advance_to(due);
        buffer.copy_from_slice(&self.result[..buffer.len()]);
        true
    }
}

/// A plug-in whose blocks take the times in `delays`, one each. One it is late with stays out, as
/// in a real host: until its answer is due, it takes no block.
struct Catching {
    name: &'static str,
    delays: std::vec::IntoIter<Duration>,
    due: Option<Instant>,
    result: Vec<f32>,
    log: Arc<Mutex<Vec<Hand>>>,
}

impl Catching {
    fn answer_in(&self, until: Instant) -> bool {
        let Some(due) = self.due else { return true };
        Manual::advance_to(until.min(due));
        clock::now() >= due
    }
}

impl PluginProcessor for Catching {
    fn process(&mut self, _: &mut [f32], _: &[(usize, NoteEvent)], _: Duration) -> bool {
        false
    }

    fn send(&mut self, buffer: &[f32], _: &[(usize, NoteEvent)], _: Duration) -> Sent {
        let sent = clock::now();
        if self.due.is_some_and(|due| due > sent) {
            return Sent::Refused;
        }
        let due = sent + self.delays.next().unwrap_or(QUICK);
        self.due = Some(due);
        self.result = buffer.to_vec();
        self.log.lock().unwrap().push(Hand { name: self.name, sent, due });
        Sent::Out
    }

    fn poll(&mut self, until: Instant) -> bool {
        self.answer_in(until)
    }

    fn ready(&mut self, until: Instant) -> bool {
        self.answer_in(until)
    }

    fn wait(&mut self, buffer: &mut [f32], timeout: Duration) -> bool {
        if !self.answer_in(clock::now() + timeout) {
            return false;
        }
        buffer.copy_from_slice(&self.result[..buffer.len()]);
        true
    }
}

fn plug() -> Device {
    let mut d = device("plug-in", &[]);
    d.kind = DeviceKind::Vst3 { id: "565354416263646566".into() };
    d
}

/// A project of one track per entry of `chains`, each playing a long note through its devices.
fn tracks(chains: Vec<Vec<Device>>) -> Project {
    let mut p = project(vec![note(0.0, 64.0, 69)], 64.0, Vec::new());
    let (track, channel, lane, column) =
        (p.tracks[0].clone(), p.channels[0].clone(), p.arrangement.lanes[0].clone(), p.launcher.columns[0].clone());
    p.tracks.clear();
    p.channels.clear();
    p.arrangement.lanes.clear();
    p.launcher.columns.clear();
    for (n, devices) in chains.into_iter().enumerate() {
        let id = n as u32 + 1;
        p.tracks.push(Track { id: TrackId(id), channel: Some(ChannelId(id)), ..track.clone() });
        p.channels.push(Channel { id: ChannelId(id), devices, ..channel.clone() });
        p.arrangement.lanes.push(ArrangementLane { track: Some(TrackId(id)), ..lane.clone() });
        p.launcher.columns.push(LauncherColumn { track: TrackId(id), ..column.clone() });
    }
    p
}

/// The project's plug-ins, in order, running in `stands`; and the manual clock they run on is
/// started, at a standstill.
fn plugins(p: &Project, stands: Vec<Timed>) -> Plugins {
    Manual::start();
    let mut plugins = Plugins::new();
    for (found, stand) in plugin_devices(p).into_iter().zip(stands) {
        plugins.insert(found.key, EFFECT, Box::new(stand));
    }
    plugins
}

/// Runs `count` blocks in real time (on the manual clock); the longest a block took.
fn play(renderer: &mut Renderer, count: usize) -> (Vec<f32>, Duration) {
    let mut out = Vec::new();
    let mut block = vec![0.0f32; FRAMES * 2];
    let mut longest = Duration::ZERO;
    for _ in 0..count {
        let started = clock::now();
        renderer.process(&mut block);
        longest = longest.max(clock::now().duration_since(started));
        out.extend_from_slice(&block);
    }
    (out, longest)
}

fn find(log: &[Hand], name: &str) -> Hand {
    *log.iter().find(|hand| hand.name == name).unwrap()
}

#[test]
fn a_large_device_period_does_not_cut_plugin_time_to_a_quarter_block() {
    let p = tracks(vec![vec![plug()]]);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    renderer.set_render_lead(FRAMES, FRAMES * 2);
    let now = Instant::now();
    assert_eq!(renderer.deadline_at(FRAMES, now), Some(now + Duration::from_millis(64)));
}

#[test]
fn a_queued_device_period_leaves_time_for_the_next_plugin_block() {
    let p = tracks(vec![vec![plug()]]);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    renderer.set_render_lead(FRAMES * 2, FRAMES * 2);
    let now = Instant::now();
    assert_eq!(renderer.deadline_at(FRAMES, now), Some(now + Duration::from_millis(253)));
}

/// That `deadline` is `ms` milliseconds after `now`, to the microsecond (the deadline is
/// computed in floating-point seconds).
fn assert_due(deadline: Option<Instant>, now: Instant, ms: u64) {
    let deadline = deadline.expect("a deadline in real time");
    let want = now + Duration::from_millis(ms);
    let off = if deadline > want { deadline - want } else { want - deadline };
    assert!(off < Duration::from_micros(1), "due {:?} after now, not {ms} ms", deadline - now);
}

/// A renderer of one track with one plug-in, playing.
fn one_plug_in() -> Renderer {
    let p = tracks(vec![vec![plug()]]);
    Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap()
}

/// An armed track keeps one block queued, so the queue is empty right after the device takes
/// it; the block is still not due until the device's next take, a period later, and its
/// plug-ins have that period less the margin, not half a block (#1494).
#[test]
fn an_empty_queue_right_after_a_take_leaves_the_plugins_the_device_period() {
    let mut renderer = one_plug_in();
    let now = Instant::now();
    renderer.set_render_lead(0, FRAMES);
    renderer.set_last_take(Some(now));
    assert_due(renderer.deadline_at(FRAMES, now), now, 125);
}

const PERIOD_128: Duration = Duration::from_nanos(2_666_667);
const TRIP: Duration = Duration::from_micros(600);

/// An armed input through three serial effects alongside a silent but busy backing track.
fn monitored_project() -> Project {
    let effects = ["amp1", "echo", "verb"].map(|id| Device::new(id, DeviceKind::Au { id: format!("aufx/{id}/test") }));
    let mut p = tracks(vec![effects.into(), vec![plug()]]);
    p.tracks[0].content = ContentKinds { audio: true, notes: false };
    p.tracks[0].audio_input = AudioInput { channels: InputChannels::Mono(1), monitor: Monitor::Auto };
    p.arrangement.lanes.remove(0);
    p
}

fn monitored_effects(log: &Arc<Mutex<Vec<Hand>>>, trips: [Duration; 3]) -> Vec<Timed> {
    let mut stands: Vec<_> =
        ["amp", "echo", "verb"].into_iter().zip(trips).map(|(name, trip)| Timed::new(name, 0.5, trip, log)).collect();
    stands.push(Timed::new("backing", 0.0, QUICK, log));
    stands
}

fn monitor(p: &Project, stands: Vec<Timed>) -> (Renderer, rtrb::Producer<f32>) {
    let mut renderer = Renderer::build(
        p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(p, stands)),
        48_000,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let (input, ring) = rtrb::RingBuffer::new(128);
    renderer.set_audio_input(ring, 1, Arc::default());
    renderer.handle(crate::LaunchCommand::SetArmed { track: TrackId(1), armed: true, input: Default::default() });
    assert!(renderer.live_armed());
    renderer.set_render_lead(0, 128);
    (renderer, input)
}

fn monitor_block(renderer: &mut Renderer, input: &mut rtrb::Producer<f32>, take: Instant) -> [f32; 256] {
    for _ in 0..128 {
        input.push(0.5).unwrap();
    }
    renderer.set_last_take(Some(take));
    let mut out = [0.0; 256];
    renderer.process(&mut out);
    assert!(clock::now() < take + PERIOD_128, "the next callback already needed this block");
    out
}

/// Three 600 µs round trips fit in 2.67 ms, but the half-block floor lost the last effect.
#[test]
fn an_armed_input_keeps_all_three_effects_at_128_frames() {
    let stands = monitored_effects(&Arc::default(), [TRIP; 3]);
    let (mut renderer, mut input) = monitor(&monitored_project(), stands);
    for _ in 0..4 {
        let take = clock::now();
        let out = monitor_block(&mut renderer, &mut input, take);
        assert_eq!(renderer.plugin_misses(), 0);
        assert!(out.iter().all(|s| (*s - 0.0625).abs() < 1e-5), "all three gains reach both channels");
        Manual::advance_to(take + PERIOD_128);
    }
}

/// A hung last effect consumes the full wait budget. A late wake leaves less than
/// a full period, and there must still be time to finish the mix after the miss.
#[test]
fn a_hung_third_effect_leaves_room_after_a_late_wake_at_128_frames() {
    let stands = monitored_effects(&Arc::default(), [TRIP, TRIP, HUNG]);
    let (mut renderer, mut input) = monitor(&monitored_project(), stands);
    let take = clock::now();
    Manual::advance_to(take + Duration::from_micros(150));
    let out = monitor_block(&mut renderer, &mut input, take);
    assert_eq!(renderer.plugin_misses(), 1);
    assert!(out.iter().all(|s| (*s - 0.125).abs() < 1e-5), "the first two effects still sound");
    assert!(clock::now() + Duration::from_micros(500) < take + PERIOD_128);
}

/// Main keeps a quarter of the wait. The third effect would fit without Main,
/// but here it misses at 1.6 ms and Main still processes the first two effects.
#[test]
fn main_keeps_its_share_after_three_monitored_effects_at_128_frames() {
    let mut p = monitored_project();
    p.channels.push(Channel { role: ChannelRole::Master, devices: vec![plug()], ..Channel::new(ChannelId(3), "Main") });
    let log = Arc::default();
    let mut stands = monitored_effects(&log, [TRIP; 3]);
    stands.push(Timed::new("main", 0.25, Duration::from_micros(400), &log));
    let (mut renderer, mut input) = monitor(&p, stands);
    let take = clock::now();
    let out = monitor_block(&mut renderer, &mut input, take);
    assert_eq!(missed_on(&mut renderer, 1), 1);
    assert_eq!(missed_on(&mut renderer, TrackId::MAIN.0), 0);
    let main = find(&log.lock().unwrap(), "main");
    assert!(main.sent.duration_since(take).abs_diff(Duration::from_micros(1600)) < Duration::from_micros(1));
    assert!(out.iter().all(|s| (*s - 0.03125).abs() < 1e-5));
}

#[test]
fn a_loop_wrap_mid_block_does_not_restart_the_monitored_effects_deadline() {
    let mut p = monitored_project();
    p.transport.loop_range = Some(LoopRange { start: 0.0, end: 64.0 / 24_000.0 });
    p.transport.loop_enabled = true;
    let log = Arc::default();
    let stands = monitored_effects(&log, [Duration::from_micros(300); 3]);
    let (mut renderer, mut input) = monitor(&p, stands);
    assert_eq!(renderer.frames_to_loop_end(), Some(64));
    let take = clock::now();
    monitor_block(&mut renderer, &mut input, take);
    assert_eq!(renderer.observed_deadlines.0, 2);
    assert_eq!(renderer.observed_deadlines.1[0], renderer.observed_deadlines.1[1]);
    assert_eq!(log.lock().unwrap().iter().filter(|h| h.name != "backing").count(), 6);
    assert_eq!(renderer.plugin_misses(), 0);
}

/// A late start does not restart the clock. Each batch gets its share of the
/// remaining period, even when the device takes several batches at once.
#[test]
fn a_short_period_keeps_a_margin_and_respects_the_remaining_share() {
    let mut renderer = one_plug_in();
    let now = Instant::now();
    // At 8 kHz the device takes 16 ms. With 3.5 ms gone, the first of two
    // batches has 6.25 ms left, of which the plug-ins can use 5 ms.
    renderer.set_render_lead(0, 128);
    renderer.set_last_take(Some(now - Duration::from_micros(3500)));
    assert_due(renderer.deadline_at(64, now), now, 5);
    // The final batch gets the same time if the first used its whole share.
    renderer.set_render_lead(64, 128);
    renderer.set_last_take(Some(now - Duration::from_micros(9750)));
    assert_due(renderer.deadline_at(64, now), now, 5);
    // No reliable upcoming take: the existing half-block fallback still applies.
    renderer.set_last_take(None);
    assert_due(renderer.deadline_at(64, now), now, 4);
}

/// What is left until the next take: a take 28 ms ago leaves 100 ms of the 128 ms period.
#[test]
fn a_take_some_time_ago_leaves_what_is_left_of_its_period() {
    let mut renderer = one_plug_in();
    let now = Instant::now();
    renderer.set_render_lead(0, FRAMES);
    renderer.set_last_take(Some(now - Duration::from_millis(28)));
    assert_due(renderer.deadline_at(FRAMES, now), now, 97);
}

/// A take more than a period ago is overdue: the next one may come at any moment, so it adds
/// nothing and the half-block floor stays, as before any take.
#[test]
fn an_overdue_take_keeps_the_half_block_floor() {
    let mut renderer = one_plug_in();
    let now = Instant::now();
    renderer.set_render_lead(0, FRAMES);
    renderer.set_last_take(Some(now - Duration::from_millis(200)));
    assert_due(renderer.deadline_at(FRAMES, now), now, 64);
    renderer.set_last_take(None);
    assert_due(renderer.deadline_at(FRAMES, now), now, 64);
}

/// The four blocks of ordinary playback play from the next take as well: the block after them
/// has their time and what is left until that take, never less than before.
#[test]
fn a_full_queue_adds_the_time_until_the_next_take() {
    let mut renderer = one_plug_in();
    let now = Instant::now();
    renderer.set_render_lead(FRAMES * 4, FRAMES);
    renderer.set_last_take(Some(now - Duration::from_millis(28)));
    assert_due(renderer.deadline_at(FRAMES, now), now, 609);
}

/// A device period of four blocks needs four blocks for its next take: each has a quarter of
/// the time left until it, so a late plug-in in the first does not leave the others only the
/// floor after the take is due. Right after the take the first has 128 ms of the 512 ms period;
/// with one block queued and 128 ms gone, the second has a third of the 384 ms left.
#[test]
fn a_long_device_period_shares_the_time_until_the_take_among_its_blocks() {
    let mut renderer = one_plug_in();
    let now = Instant::now();
    renderer.set_render_lead(0, FRAMES * 4);
    renderer.set_last_take(Some(now));
    assert_due(renderer.deadline_at(FRAMES, now), now, 125);
    renderer.set_render_lead(FRAMES, FRAMES * 4);
    renderer.set_last_take(Some(now - Duration::from_millis(128)));
    assert_due(renderer.deadline_at(FRAMES, now), now, 125);
}

/// A track that plays into a return with a plug-in keeps a quarter of the block's time less
/// (#1261), now a quarter of the time until the next take: with an empty queue right after a
/// take its plug-in has about 94 ms of a 128 ms period, so one that takes 90 ms is in time.
/// With the half-block floor it had 48 ms and missed every block.
#[test]
fn an_armed_queue_keeps_the_bus_share_of_the_time_until_the_next_take() {
    let p = with_return(tracks(vec![vec![plug()]]), &[1], vec![plug()]);
    let log = Arc::default();
    let stands = vec![Timed::new("track", 0.5, Duration::from_millis(90), &log), Timed::new("ret", 0.5, QUICK, &log)];
    let mut renderer = playing(&p, stands);
    let levels = renderer.graph.chains.iter().find(|c| c.track == TrackId(1)).map(|c| c.turn.levels_after);
    assert_eq!(levels, Some(1), "one bus level with a plug-in after the track");
    renderer.set_render_lead(0, FRAMES);
    renderer.set_last_take(Some(clock::now()));
    play(&mut renderer, 1);
    assert_eq!(missed_on(&mut renderer, 1), 0, "the track's plug-in had the period less a quarter");
    assert_eq!(missed_on(&mut renderer, 2), 0, "the return's plug-in had the rest");
}

/// Two chains of three plug-ins whose slow plug-ins are at different places: one chain's first,
/// the other's last. In stages the block would take both slow plug-ins one after another (the
/// second stage of every chain waiting for the first chain's slow one); a chain that goes on
/// as its own plug-in answers takes the block about one slow plug-in long.
#[test]
fn a_chain_goes_on_as_soon_as_its_own_plug_in_answers() {
    if let Err(why) = one_block_with_slow_plug_ins_at_different_places() {
        panic!("a chain did not go on as its own plug-in answered: {why}");
    }
}

/// The block of [`a_chain_goes_on_as_soon_as_its_own_plug_in_answers`]; why it failed.
fn one_block_with_slow_plug_ins_at_different_places() -> Result<(), String> {
    let p = tracks(vec![vec![plug(), plug(), plug()], vec![plug(), plug(), plug()]]);
    let log = Arc::default();
    let stands = vec![
        Timed::new("a1", 0.5, SLOW, &log),
        Timed::new("a2", 0.5, QUICK, &log),
        Timed::new("a3", 0.5, QUICK, &log),
        Timed::new("b1", 0.5, QUICK, &log),
        Timed::new("b2", 0.5, QUICK, &log),
        Timed::new("b3", 0.5, SLOW, &log),
    ];
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, stands)),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let (out, longest) = play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    assert_eq!(log.len(), 6, "every plug-in had the block: {log:?}");
    assert_eq!(renderer.graph.chains.iter_mut().map(|c| c.missed()).sum::<u64>(), 0);
    assert!(peak(&out) > 0.0);
    // The second chain's slow plug-in had its block before the first chain's slow one answered.
    if find(&log, "b3").sent >= find(&log, "a1").due {
        return Err(format!("b3 went out after a1 answered: {log:?}"));
    }
    // And the first chain went on as soon as its slow plug-in answered, not after the other's.
    if find(&log, "a2").sent >= find(&log, "b3").due {
        return Err(format!("a2 went out after b3 answered: {log:?}"));
    }
    if longest >= SLOW * 2 - QUICK * 4 {
        return Err(format!("the block took {longest:?}, as long as two slow plug-ins"));
    }
    Ok(())
}

/// A chain whose plug-in hangs misses that block at the deadline; the other chains, whose
/// plug-ins answer in time, are not held up by it: they run all their plug-ins long before the
/// deadline, and the block returns at the deadline, not later.
#[test]
fn a_hung_plug_in_holds_up_only_its_own_chain_and_only_until_the_deadline() {
    let p = tracks(vec![vec![plug(), plug()], vec![plug(), plug(), plug()], vec![plug(), plug()]]);
    let log = Arc::default();
    let stands = vec![
        Timed::new("hung", 0.5, HUNG, &log),
        Timed::new("after-hung", 0.5, QUICK, &log),
        Timed::new("b1", 0.5, QUICK, &log),
        Timed::new("b2", 0.5, QUICK, &log),
        Timed::new("b3", 0.5, QUICK, &log),
        Timed::new("slow", 0.5, SLOW, &log),
        Timed::new("c2", 0.5, QUICK, &log),
    ];
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, stands)),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let deadline = Duration::from_secs_f64(FRAMES as f64 / f64::from(SR) * crate::plugin::DEADLINE_SHARE);
    let started = clock::now();
    let (_, longest) = play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    // The quick chain finished in a few quick round trips, the slow one after its slow plug-in:
    // neither waited for the hung plug-in.
    let b3 = find(&log, "b3");
    assert!(b3.due.duration_since(started) < SLOW, "{log:?}");
    let c2 = find(&log, "c2");
    assert!(c2.sent < started + SLOW + QUICK * 8, "{log:?}");
    // The block took until the deadline, for the hung plug-in, and no longer.
    assert!(longest >= deadline.mul_f64(0.9), "{longest:?}");
    assert!(longest <= deadline + QUICK, "{longest:?} past the {deadline:?} deadline");
    let missed: Vec<u64> = renderer.graph.chains.iter_mut().map(|c| c.missed()).collect();
    // The hung plug-in missed, and the one after it, handed the block past the deadline, too.
    assert!(missed[0] >= 1, "{missed:?}");
    assert_eq!(&missed[1..], [0, 0], "the other chains answered in time");
}

/// A plug-in that takes longer than a whole block over a burst of work (the notes of a start or a
/// stop) misses that block only: the next block goes to it as soon as it has caught up, in time
/// for that block's deadline, rather than being refused and lost too (#506). While its chain waits
/// for that, the other chain goes on.
#[test]
fn a_plug_in_catching_up_costs_that_block_only_and_holds_up_no_other_chain() {
    const BURST: Duration = Duration::from_millis(140);
    let p = tracks(vec![vec![plug()], vec![plug()]]);
    let log: Arc<Mutex<Vec<Hand>>> = Arc::default();
    Manual::start();
    let stands: Vec<Box<dyn PluginProcessor>> = vec![
        Box::new(Catching {
            name: "slow",
            delays: vec![BURST, QUICK].into_iter(),
            due: None,
            result: Vec::new(),
            log: Arc::clone(&log),
        }),
        Box::new(Timed::new("other", 0.5, QUICK, &log)),
    ];
    let mut plugs = Plugins::new();
    for (found, stand) in plugin_devices(&p).into_iter().zip(stands) {
        plugs.insert(found.key, EFFECT, stand);
    }
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugs),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let started = clock::now();
    play(&mut renderer, 1);
    let missed: Vec<u64> = renderer.graph.chains.iter_mut().map(|c| c.missed()).collect();
    assert_eq!(missed, [1, 0], "the burst is past the block's deadline");

    // The next block starts in time, with the burst over a little into it.
    let second = started + Duration::from_secs_f64(FRAMES as f64 / f64::from(SR));
    assert!(second < started + BURST);
    Manual::advance_to(second);
    play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    let last = |name: &str| *log.iter().rev().find(|hand| hand.name == name).unwrap();
    assert_eq!(last("other").sent, second, "the other chain did not wait for the plug-in catching up: {log:?}");
    assert!(last("slow").sent >= started + BURST, "{log:?}");
    assert_eq!(log.iter().filter(|hand| hand.name == "slow").count(), 2, "not refused: {log:?}");
    let missed: Vec<u64> = renderer.graph.chains.iter_mut().map(|c| c.missed()).collect();
    assert_eq!(missed, [1, 0], "the burst cost its own block only");
}

/// An offline render sounds the same whatever order the chains' plug-ins answer in, and the
/// same as plug-ins that each answer at once: one render path, bit for bit. A built-in device
/// and an `.sd` device between the plug-ins run in the same loop.
#[test]
fn offline_the_order_plug_ins_answer_in_changes_nothing() {
    let mut graph =
        suhina_device_sdk::DeviceGraph::new("test.gain", "Test Gain", suhina_device_sdk::DeviceRole::Effect);
    graph.parameters.push(suhina_device_sdk::Parameter::new("gain", "Gain", (0.0, 2.0), 0.5));
    graph.nodes = vec![
        suhina_device_sdk::Node::audio_input("in"),
        suhina_device_sdk::Node::gain("gain", "gain"),
        suhina_device_sdk::Node::audio_output("out"),
    ];
    graph.connections =
        vec![suhina_device_sdk::Connection::new("in", "gain"), suhina_device_sdk::Connection::new("gain", "out")];
    let mut sd = device("sd", &[]);
    sd.kind = DeviceKind::Sd;
    sd.state = graph.to_sd().ok().map(String::into_bytes).map(Into::into);
    let mut p =
        tracks(vec![vec![plug(), device("utility", &[("gain", -6.0)]), plug()], vec![plug(), sd, plug(), plug()]]);
    for content in &mut p.contents {
        content.length = 2.0;
    }
    for lane in &mut p.arrangement.lanes {
        for clip in &mut lane.clips {
            clip.length = 2.0;
        }
    }
    let render = |delays: [Duration; 5]| {
        let log = Arc::default();
        let gains = [0.5, 0.8, 0.7, 0.9, 0.6];
        let names = ["a1", "a2", "b1", "b2", "b3"];
        let stands = (0..5).map(|i| Timed::new(names[i], gains[i], delays[i], &log)).collect();
        crate::render_offline_from(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
                .with_plugins(plugins(&p, stands)),
            SR,
            512,
            None,
        )
        .unwrap()
    };
    let at_once = render([Duration::ZERO; 5]);
    let first_slow = render([QUICK * 3, Duration::ZERO, Duration::ZERO, QUICK, Duration::ZERO]);
    let last_slow = render([Duration::ZERO, QUICK, Duration::ZERO, Duration::ZERO, QUICK * 3]);
    assert!(peak(&at_once) > 0.01);
    assert_eq!(at_once, first_slow);
    assert_eq!(at_once, last_slow);
    // And it is the plug-ins' sound: not the dry track.
    let dry = crate::render_offline(&tracks(vec![vec![], vec![]]), SR, 512, suhina_device_registry::factory()).unwrap();
    assert!(max_diff(&at_once[..dry.len().min(at_once.len())], &dry) > 1e-3);
}

#[test]
fn late_plugin_diagnostics_capture_render_time_and_queue_lead() {
    let p = tracks(vec![vec![plug()]]);
    let log = Arc::default();
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![Timed::new("hung", 0.5, HUNG, &log)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    renderer.set_render_lead(FRAMES * 2, FRAMES * 2);
    play(&mut renderer, 1);
    assert!(renderer.plugin_misses() > 0);
    let (elapsed, queued, period, frames) = renderer.cpu.monitor.late_render();
    assert!(elapsed > 0);
    assert_eq!((queued, period, frames), ((FRAMES * 2) as u64, (FRAMES * 2) as u64, FRAMES as u64));
}

#[test]
fn queued_audio_covers_a_start_burst_longer_than_an_internal_chunk() {
    let p = tracks(vec![vec![plug()]]);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    renderer.set_render_lead(FRAMES * 3, FRAMES);
    let now = Instant::now();
    assert_eq!(renderer.deadline_at(FRAMES * 2, now), Some(now + Duration::from_millis(381)));
}

#[test]
fn internal_chunks_share_the_device_deadline_instead_of_restarting_it() {
    let p = tracks(vec![vec![plug()]]);
    let log = Arc::default();
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
            .with_plugins(plugins(&p, vec![Timed::new("instant", 0.5, Duration::ZERO, &log)])),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    renderer.set_render_lead(FRAMES * 2, FRAMES);
    renderer.process(&mut vec![0.0; FRAMES * 4]);
    assert_eq!(renderer.observed_deadlines.0, 2);
    assert!(renderer.observed_deadlines.1[0].is_some());
    assert_eq!(renderer.observed_deadlines.1[0], renderer.observed_deadlines.1[1], "chunks share an absolute deadline");
}

/// `p` with a return track after its tracks, its channel holding `devices`, fed by a send at
/// unity from each track in `from`.
fn with_return(mut p: Project, from: &[u32], devices: Vec<Device>) -> Project {
    let id = p.tracks.len() as u32 + 1;
    for channel in p.channels.iter_mut().filter(|c| from.contains(&c.id.0)) {
        channel.sends.push(Send { target: ChannelId(id), level: 1.0, pre_fader: true });
    }
    let track = Track { id: TrackId(id), channel: Some(ChannelId(id)), ..p.tracks[0].clone() };
    let channel =
        Channel { id: ChannelId(id), role: ChannelRole::Effect, devices, sends: Vec::new(), ..p.channels[0].clone() };
    p.tracks.push(Track { content: ContentKinds { notes: false, audio: false }, ..track });
    p.channels.push(channel);
    p
}

/// Builds the renderer of `p` with `stands` for its plug-ins, in real time on the manual clock.
fn playing(p: &Project, stands: Vec<Timed>) -> Renderer {
    Renderer::build(
        p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins(p, stands)),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap()
}

/// The blocks chain `track`'s plug-ins missed.
fn missed_on(renderer: &mut Renderer, track: u32) -> u64 {
    renderer.graph.chains.iter_mut().find(|c| c.track == TrackId(track)).map_or(u64::MAX, |c| c.missed())
}

/// A return fed only by a track whose plug-in answers in time runs its own plug-in while
/// another track's plug-in is still out: a bus waits for the chains that play into it, not
/// for every chain (#1261).
#[test]
fn a_return_runs_once_the_chains_that_play_into_it_are_done() {
    let p = with_return(tracks(vec![vec![plug()], vec![plug()]]), &[2], vec![plug()]);
    let log = Arc::default();
    let stands = vec![
        Timed::new("hung", 0.5, HUNG, &log),
        Timed::new("quick", 0.5, QUICK, &log),
        Timed::new("ret", 0.5, QUICK, &log),
    ];
    let mut renderer = playing(&p, stands);
    let started = clock::now();
    play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    assert!(find(&log, "ret").sent < started + QUICK * 8, "the return waited for the hung track: {log:?}");
    assert_eq!(missed_on(&mut renderer, 3), 0, "the return's plug-in answered in time");
    assert!(missed_on(&mut renderer, 1) >= 1);
}

/// A return fed by a track whose plug-in hangs still has time for its own plug-in: the track's
/// plug-in is waited for only until a share of the deadline before it (#1261).
#[test]
fn a_bus_after_a_late_chain_keeps_part_of_the_deadline() {
    let p = with_return(tracks(vec![vec![plug()]]), &[1], vec![plug()]);
    let log = Arc::default();
    let stands = vec![Timed::new("hung", 0.5, HUNG, &log), Timed::new("ret", 0.5, QUICK, &log)];
    let mut renderer = playing(&p, stands);
    let deadline = Duration::from_secs_f64(FRAMES as f64 / f64::from(SR) * crate::plugin::DEADLINE_SHARE);
    let started = clock::now();
    let (_, longest) = play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    let ret = find(&log, "ret");
    assert!(ret.sent + QUICK * 4 < started + deadline, "the return had no time left: {log:?}");
    assert_eq!(missed_on(&mut renderer, 2), 0, "the return's plug-in answered in time");
    assert!(missed_on(&mut renderer, 1) >= 1, "the hung plug-in missed");
    assert!(longest <= deadline + QUICK, "{longest:?}");
}

/// A return whose only plug-in is switched off sends no block, so it takes no share of the
/// deadline from the track that feeds it: that track's plug-in, answering after the share a
/// return with a plug-in switched on would keep, is still in time.
#[test]
fn a_bus_whose_plug_ins_are_off_keeps_no_share_of_the_deadline() {
    let deadline = Duration::from_secs_f64(FRAMES as f64 / f64::from(SR) * crate::plugin::DEADLINE_SHARE);
    let mut off = plug();
    off.enabled = false;
    let p = with_return(tracks(vec![vec![plug()]]), &[1], vec![off]);
    let log = Arc::default();
    let stands = vec![Timed::new("track", 0.5, deadline * 9 / 10, &log), Timed::new("off", 0.5, QUICK, &log)];
    let mut renderer = playing(&p, stands);
    let levels = renderer.graph.chains.iter().find(|c| c.track == TrackId(1)).map(|c| c.turn.levels_after);
    assert_eq!(levels, Some(0), "no bus level with a plug-in switched on after the track");
    play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    assert!(log.iter().any(|hand| hand.name == "track"), "the track's plug-in was sent no block: {log:?}");
    assert!(log.iter().all(|hand| hand.name != "off"), "the switched-off plug-in was sent a block: {log:?}");
    assert_eq!(missed_on(&mut renderer, 1), 0, "the track's plug-in had the whole deadline");
}

/// Two returns, each fed by a track of its own: their plug-ins have their blocks out at the same
/// time, so neither waits for the other's (#1261).
#[test]
fn independent_returns_run_their_plug_ins_together() {
    let p = with_return(with_return(tracks(vec![vec![], vec![]]), &[1], vec![plug()]), &[2], vec![plug()]);
    let log = Arc::default();
    let stands = vec![Timed::new("r1", 0.5, SLOW, &log), Timed::new("r2", 0.5, SLOW, &log)];
    let mut renderer = playing(&p, stands);
    play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    assert!(find(&log, "r2").sent < find(&log, "r1").due, "the second return waited for the first: {log:?}");
    assert_eq!(missed_on(&mut renderer, 3) + missed_on(&mut renderer, 4), 0);
}

/// ADR 0038 › 4: the branches of a device group hand their plug-ins the block at the same time,
/// so the group waits for its slowest branch, not the sum of its branches.
#[test]
fn a_groups_branches_wait_for_their_plug_ins_together() {
    let branches = (0..3).map(|_| Branch { devices: vec![plug()], ..Branch::new("B") }).collect();
    let p = tracks(vec![vec![Device::group("G", DeviceGroup::with_branches(branches))]]);
    let log = Arc::default();
    let stands =
        vec![Timed::new("a", 0.5, SLOW, &log), Timed::new("b", 0.5, SLOW, &log), Timed::new("c", 0.5, SLOW, &log)];
    let mut renderer = playing(&p, stands);
    let (out, longest) = play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    assert_eq!(log.len(), 3, "every branch's plug-in had the block: {log:?}");
    let first = find(&log, "a").sent;
    assert!(log.iter().all(|hand| hand.sent == first), "a branch waited for another's plug-in: {log:?}");
    assert!(longest < SLOW * 2, "the group took {longest:?}, more than its slowest branch");
    assert_eq!(missed_on(&mut renderer, 1), 0);
    assert!(peak(&out) > 0.0);
}

/// A slow plug-in in one branch holds up only that branch: the other branch runs its two plug-ins
/// one after the other meanwhile, each as soon as the one before it answers.
#[test]
fn a_branch_goes_on_while_another_branchs_plug_in_is_out() {
    let branches = vec![
        Branch { devices: vec![plug()], ..Branch::new("slow") },
        Branch { devices: vec![plug(), plug()], ..Branch::new("quick") },
    ];
    let p = tracks(vec![vec![Device::group("G", DeviceGroup::with_branches(branches))]]);
    let log = Arc::default();
    let stands = vec![
        Timed::new("slow", 0.5, SLOW, &log),
        Timed::new("q1", 0.5, QUICK, &log),
        Timed::new("q2", 0.5, QUICK, &log),
    ];
    let mut renderer = playing(&p, stands);
    play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    assert!(find(&log, "q2").sent < find(&log, "slow").due, "q2 waited for the slow branch: {log:?}");
    assert_eq!(find(&log, "q2").sent, find(&log, "q1").due, "q2 went as soon as q1 answered: {log:?}");
}

fn group(branches: Vec<Vec<Device>>) -> Device {
    Device::group(
        "G",
        DeviceGroup::with_branches(
            branches.into_iter().map(|devices| Branch { devices, ..Branch::new("B") }).collect(),
        ),
    )
}

/// Every leaf can start before any answer is awaited, even when the first branch contains
/// another group. A plug-in after the group still waits for all its inputs.
#[test]
fn nested_groups_send_all_independent_branches_before_waiting() {
    let p = tracks(vec![vec![group(vec![vec![group(vec![vec![plug()], vec![plug()]])], vec![plug()]]), plug()]]);
    let log = Arc::default();
    let stands = vec![
        Timed::new("a", 0.5, SLOW, &log),
        Timed::new("b", 0.5, SLOW, &log),
        Timed::new("c", 0.5, SLOW, &log),
        Timed::new("after", 0.5, QUICK, &log),
    ];
    let mut renderer = playing(&p, stands);
    let (_, longest) = play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    let first = find(&log, "a");
    for name in ["b", "c"] {
        assert_eq!(find(&log, name).sent, first.sent, "a nested branch serialized its sibling: {log:?}");
    }
    assert_eq!(find(&log, "after").sent, first.due);
    assert_eq!(longest, SLOW + QUICK, "only the longest dependency path costs manual-clock time");
    assert_eq!(missed_on(&mut renderer, 1), 0);
}

/// Completion inside a group is a scheduling opportunity, not a wait for every branch of
/// that group. Check both sides of the nesting boundary, with two group levels below it.
#[test]
fn a_nested_branch_resumes_while_an_independent_branch_is_still_out() {
    for nested_slow in [true, false] {
        let slow = vec![plug()];
        let quick = vec![plug(), plug()];
        let nested = |devices| vec![group(vec![vec![group(vec![devices])]])];
        let branches = if nested_slow { vec![nested(slow), quick] } else { vec![slow, nested(quick)] };
        let p = tracks(vec![vec![group(branches)]]);
        let log = Arc::default();
        let stands = vec![
            Timed::new("slow", 0.5, SLOW, &log),
            Timed::new("q1", 0.5, QUICK, &log),
            Timed::new("q2", 0.5, QUICK, &log),
        ];
        let mut renderer = playing(&p, stands);
        play(&mut renderer, 1);
        let log = log.lock().unwrap().clone();
        assert_eq!(find(&log, "q1").sent, find(&log, "slow").sent);
        assert_eq!(find(&log, "q2").sent, find(&log, "q1").due);
        assert!(find(&log, "q2").sent < find(&log, "slow").due, "nested_slow={nested_slow}: {log:?}");
    }
}

/// A hung leaf must yield all the way to the chain scheduler: the other track can finish
/// before the shared deadline, and only the hung leaf is counted late.
#[test]
fn a_hung_nested_group_holds_up_no_independent_chain() {
    let p = tracks(vec![vec![group(vec![vec![group(vec![vec![plug()]])]])], vec![plug(), plug()]]);
    let log = Arc::default();
    let stands = vec![
        Timed::new("hung", 0.5, HUNG, &log),
        Timed::new("q1", 0.5, QUICK, &log),
        Timed::new("q2", 0.5, QUICK, &log),
    ];
    let mut renderer = playing(&p, stands);
    play(&mut renderer, 1);
    let log = log.lock().unwrap().clone();
    assert_eq!(find(&log, "q1").sent, find(&log, "hung").sent);
    assert_eq!(find(&log, "q2").sent, find(&log, "q1").due);
    assert_eq!(missed_on(&mut renderer, 1), 1);
    assert_eq!(missed_on(&mut renderer, 2), 0);
}

/// Resuming a group must not copy its input again, apply its dry delay twice or change the
/// order of its sum. Compare full renders to the same processors answering immediately.
#[test]
fn nested_groups_render_the_same_when_their_answers_arrive_in_another_order() {
    let nested = group(vec![vec![plug(), device("utility", &[("gain", -6.0)])], vec![plug()]]);
    let mut p = tracks(vec![vec![group(vec![vec![nested, plug()], vec![plug()]]), plug()]]);
    if let Some(channel) = p.channel_mut(ChannelId(1)) {
        channel.devices[0].params.push(DeviceParam::new("mix", 0.5));
    }
    let render = |delays: [Duration; 5]| {
        let log = Arc::default();
        let stands = ["a", "b", "after-nested", "c", "after"]
            .into_iter()
            .zip(delays)
            .enumerate()
            .map(|(index, (name, delay))| Timed::new(name, 0.5 + index as f32 * 0.1, delay, &log))
            .collect();
        let mut renderer = playing(&p, stands);
        renderer.set_offline(true);
        play(&mut renderer, 4).0.into_iter().map(f32::to_bits).collect::<Vec<_>>()
    };
    let immediate = render([Duration::ZERO; 5]);
    assert!(immediate.iter().any(|&sample| f32::from_bits(sample).abs() > 0.01));
    assert_eq!(render([SLOW, QUICK, QUICK, QUICK, QUICK]), immediate);
    assert_eq!(render([QUICK, SLOW, QUICK, SLOW, QUICK]), immediate);
}
