// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_model::AutomationPoint;
use suhina_model::automation::volume_db;

fn lane(param: &str, points: &[(f64, f64)]) -> AutomationLane {
    AutomationLane {
        param: param.into(),
        points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
        enabled: true,
    }
}

#[test]
fn an_envelope_is_built_from_an_enabled_lane_with_finite_points() {
    let mut l = lane("gain", &[(1.0, 2.0), (f64::NAN, 1.0), (0.5, f64::INFINITY), (2.0, 4.0)]);
    let envelope = Envelope::new(&l, 100.0, false, Position::Value).unwrap();
    assert_eq!(envelope.value_at(0), 2.0);
    assert_eq!(envelope.value_at(150), 3.0);
    assert_eq!(envelope.value_at(u64::MAX), 4.0);
    let stepped = Envelope::new(&l, 100.0, true, Position::Value).unwrap();
    assert_eq!(stepped.value_at(199), 2.0);
    l.enabled = false;
    assert!(Envelope::new(&l, 100.0, false, Position::Value).is_none());
    assert!(Envelope::new(&lane("gain", &[(f64::NAN, 1.0)]), 100.0, false, Position::Value).is_none());
}

#[test]
fn device_changes_fall_on_the_arrangements_grid_and_at_points() {
    let device = suhina_device_registry::create("utility", 48_000.0).unwrap();
    let mut lanes = DeviceLanes::none();
    // 1 beat = 100 frames; a ramp from frame 100 to 200 and a jump at 300.
    lanes.add(0, device.as_ref(), &[lane("gain", &[(1.0, 0.0), (2.0, -10.0), (3.0, -10.0), (3.0, -20.0)])], 100.0);
    lanes.add(0, device.as_ref(), &[lane("no-such-param", &[(0.0, 1.0)])], 100.0);
    assert!(lanes.covers(0, 0) && !lanes.covers(1, 0));
    lanes.plan(None, 512);
    assert_eq!(lanes.changes(0, 0, 512).count(), 0, "stopped: nothing");
    // From frame 40: the first frame, then the grid of the arrangement (64, 128, ...) where
    // the value moves, and the points.
    lanes.plan(Some(40), 512);
    let frames: Vec<usize> = lanes.changes(0, 0, 512).map(|c| c.frame).collect();
    assert_eq!(frames, [0, 88, 152, 160, 260]);
    let last = lanes.changes(0, 0, 512).last().map(|c| c.value);
    assert_eq!(last, Some(-20.0));
    // The same block again: only what changed (nothing, the value holds after the jump).
    lanes.plan(Some(552), 512);
    assert_eq!(lanes.changes(0, 0, 512).count(), 0);
    assert_eq!(lanes.changes(0, 0, 100).count(), 0);
}

#[test]
fn parameters_that_cannot_be_automated_do_not_play_from_lanes() {
    for (id, param, normal) in
        [("bus-compressor", "oversample", "threshold"), ("eq", "spectralWay", "output"), ("eq", "audition", "output")]
    {
        let device = suhina_device_registry::create(id, 48_000.0).unwrap();
        let info = device.info();
        let refused = info.param_index(param).unwrap();
        let allowed = info.param_index(normal).unwrap();
        assert!(!info.params[refused].automatable, "{id} {param}");
        let mut lanes = DeviceLanes::none();
        lanes.add(0, device.as_ref(), &[lane(param, &[(0.0, 1.0), (4.0, 0.0)])], 100.0);
        assert_eq!(lanes.lanes.len(), 0, "{id} {param} was added");
        assert!(!lanes.covers(0, refused), "{id} {param} is covered");
        lanes.add(0, device.as_ref(), &[lane(normal, &[(0.0, 0.5)])], 100.0);
        assert_eq!(lanes.lanes.len(), 1, "{id} {normal} was not added");
        assert!(lanes.covers(0, allowed), "{id} {normal} is not covered");
    }
}

#[test]
fn a_device_lane_moves_evenly_along_its_parameters_knob() {
    let device = suhina_device_registry::create("utility", 48_000.0).unwrap();
    let info = device.info();
    let at_middle = |param: &str, from: f64, to: f64| {
        let mut lanes = DeviceLanes::none();
        lanes.add(0, device.as_ref(), &[lane(param, &[(0.0, from), (2.0, to)])], 100.0);
        lanes.plan(Some(100), 1);
        lanes.changes(0, 0, 1).next().map(|c| c.value).unwrap_or(f64::NAN)
    };
    // A logarithmic knob: half-way from 50 Hz to 500 Hz is the middle of the knob, 158 Hz.
    let middle = at_middle("bassMonoFrequency", 50.0, 500.0);
    assert!((middle - (50.0f64 * 500.0).sqrt()).abs() < 0.01, "{middle}");
    // The gain knob: half-way between two settings is the middle of the knob, not of the dB.
    let gain = info.params.iter().find(|p| p.id == "gain").cloned().unwrap();
    let want = gain.from_normalized((gain.to_normalized(-60.0) + gain.to_normalized(0.0)) / 2.0);
    let middle = at_middle("gain", -60.0, 0.0);
    assert!((middle - want).abs() < 1e-9 && middle > -20.0, "{middle} against {want}");
}

/// A whole-number parameter takes the lane's value with its fraction cut off toward zero
/// (`docs/spec/automation.md` › Lanes and points): not rounded, not floored.
#[test]
fn a_whole_number_lane_cuts_its_fraction_toward_zero() {
    // Eight frames a beat: one frame is the measurement's 0.125-beat step.
    let transpose = suhina_device_api::ParamInfo::integer("t", "T", (-48, 48), 0, suhina_device_api::Unit::Semitones);
    let read = |points: &[(f64, f64)], beat: f64| {
        let envelope = Envelope::new(&lane("t", points), 8.0, false, Position::Param(transpose.shape())).unwrap();
        envelope.value_at((beat * 8.0) as u64)
    };
    let through_zero = [(0.0, 3.0), (12.0, -3.0)];
    // 2.94 at the first step plays 2; 0.94 at beat 4.125 plays 0, until -1.0 at beat 8.
    let plays: Vec<f64> =
        [0.0, 0.125, 4.0, 4.125, 6.0, 7.875, 8.0, 11.875, 12.0].iter().map(|&b| read(&through_zero, b)).collect();
    assert_eq!(plays, [3.0, 2.0, 1.0, 0.0, 0.0, 0.0, -1.0, -2.0, -3.0]);
    // Twice as long on 0 as on any other number less one step: 0.94 to -0.94 against 1.94 to 1.
    let steps_on = |n: f64| (0..=96).filter(|&s| read(&through_zero, f64::from(s) / 8.0) == n).count();
    assert_eq!((steps_on(0.0), steps_on(1.0), steps_on(-1.0)), (31, 16, 16));
    // Nothing is rounded to the nearest: 40 to 41 stays at 40 until the last point, 41 to 40
    // plays 40 from the first step, and 40.5 held plays 40.
    assert_eq!(read(&[(0.0, 40.0), (8.0, 41.0)], 7.875), 40.0);
    assert_eq!(read(&[(0.0, 40.0), (8.0, 41.0)], 8.0), 41.0);
    assert_eq!(read(&[(0.0, 41.0), (8.0, 40.0)], 0.125), 40.0);
    assert_eq!(read(&[(0.0, 40.0), (8.0, 40.5)], 8.0), 40.0);
    assert_eq!(read(&[(0.0, 40.5)], 3.0), 40.0);

    // What a device gets: the pitch MIDI effect's semitones, cut toward zero.
    let device = suhina_device_registry::create("pitch", 48_000.0).unwrap();
    let mut lanes = DeviceLanes::none();
    lanes.add(0, device.as_ref(), &[lane("pitch", &[(0.0, 3.0), (12.0, -3.0)])], 8.0);
    let index = device.info().param_index("pitch").unwrap();
    let mut got = |frame: u64| {
        lanes.plan(Some(frame), 1);
        lanes.changes(0, 0, 1).find(|c| c.param == index).map(|c| c.value)
    };
    assert_eq!(got(33), Some(0.0), "0.94 at beat 4.125 plays 0");
    assert_eq!(got(79), Some(-1.0), "-1.94 at beat 9.875 plays -1, not -2");
}

#[test]
fn hostile_device_lanes_stay_within_bounds() {
    let device = suhina_device_registry::create("utility", 48_000.0).unwrap();
    let mut lanes = DeviceLanes::none();
    let many: Vec<(f64, f64)> = (0..5_000).map(|i| (f64::from(i) * 0.001, f64::from(i % 2) * -10.0)).collect();
    for slot in 0..100 {
        lanes.add(slot, device.as_ref(), &[lane("gain", &many), lane("width", &[(1e300, 0.5), (-5.0, 1.0)])], 22_050.0);
    }
    for time in [0, 1, u64::MAX / 2, u64::MAX - 10] {
        lanes.plan(Some(time), 1024);
        assert!(lanes.block.len() <= MAX_EVENTS);
        assert!(lanes.block.windows(2).all(|w| w[0].frame <= w[1].frame));
        assert!(lanes.block.iter().all(|c| c.frame < 1024 && c.value.is_finite()));
    }
}

fn channel(lanes: Vec<AutomationLane>) -> Channel {
    Channel { automation: lanes, ..Channel::new(suhina_model::ChannelId(1), "C") }
}

#[test]
fn the_mute_lane_ramps_over_the_same_grid_as_the_other_lanes() {
    let c = channel(vec![lane("mute", &[(0.0, 1.0), (2.0, 0.0)])]);
    let mut mix = MixLanes::new(&c, 8.0, true, 0.0).unwrap();
    mix.plan_at(0, 64, true);
    assert_eq!(mix.mute_gains(0), 0.0);
    assert_eq!(mix.mute_gains(16), 1.0);
    assert!(mix.mute_gains(8) > 0.0 && mix.mute_gains(8) < 1.0, "the mute moves through the ramp");
}

#[test]
fn mixer_gains_are_a_line_between_grid_values_in_any_block() {
    // The volume moves evenly along the fader, from its bottom (silence) to 0 dB (0.85).
    let c = channel(vec![lane("volume", &[(0.0, 0.0), (10.0, 1.0)]), lane("pan", &[(0.0, 0.0)])]);
    // No smoothing (a sample rate of 0): the gains are the lane's own.
    let mut mix = MixLanes::new(&c, 100.0, true, 0.0).unwrap();
    let at = |frame: f64| VolumeTaper.value(0.85 * (frame / 1000.0).min(1.0)) as f32;
    mix.plan_at(0, 1024, true);
    let whole: Vec<(f32, f32)> = (0..1024).map(|f| mix.gains(f)).collect();
    // At each step of the grid the lane's value, in a straight line between, centered.
    for (f, g) in whole.iter().enumerate().take(960) {
        let grid = (f - f % MIX_STEP) as f64;
        let x = (f % MIX_STEP) as f32 / MIX_STEP as f32;
        let want = at(grid) + (at(grid + MIX_STEP as f64) - at(grid)) * x;
        assert!((g.0 - want).abs() < 1e-6 && (g.0 - g.1).abs() < 1e-6, "frame {f}: {g:?} against {want}");
    }
    // In pieces of 333 frames: the same.
    for start in (0..1024).step_by(333) {
        mix.plan_at(start as u64, 333, true);
        for f in 0..333.min(1024 - start) {
            assert_eq!(mix.gains(f), whole[start + f], "frame {}", start + f);
        }
    }
    // Stopped: the value at the play start marker throughout.
    mix.plan_at(500, 64, false);
    assert!((0..64).all(|f| mix.gains(f) == whole[500]));
}

/// Mixer gains are read at the time of the audio they scale, from the blocks played: a delayed
/// loop wrap, a stop, a start and the pre-roll before arrangement zero keep their places in the block,
/// and the fader (before the compensation delay) and the output (after it) each get their own
/// time (#1703).
#[test]
fn mixer_gains_follow_the_delayed_audio_across_a_wrap_a_stop_and_the_pre_roll() {
    use crate::plugin::SongHistory;
    let c = channel(vec![lane("volume", &[(0.0, 0.0), (10.0, 1.0)])]);
    // The reference: the lanes' gains at one arrangement frame, which depend on it alone.
    let at = |time: u64, running: bool| {
        let mut mix = MixLanes::new(&c, 100.0, true, 0.0).unwrap();
        mix.plan_at(time, 1, running);
        mix.gains(0)
    };
    let playing = |position| crate::SongPosition { position, playing: true, ..Default::default() };
    let mut mix = MixLanes::new(&c, 100.0, true, 0.0).unwrap();

    // The first block: the 50 frames before it are the pre-roll, which holds the value at zero.
    let mut songs = SongHistory::new(8_000);
    songs.record(playing(0), 100);
    mix.plan(&songs, 50, 50, 100);
    for f in 0..100 {
        let want = if f < 50 { at(0, false) } else { at(f as u64 - 50, true) };
        assert_eq!((mix.gains(f), mix.fader_gains(f)), (want, want), "pre-roll, frame {f}");
    }

    // A loop's wrap 70 frames into the delayed block: the end of the pass, then the loop's start.
    let mut songs = SongHistory::new(8_000);
    songs.record(playing(900), 100);
    songs.record(playing(200), 100);
    mix.plan(&songs, 70, 70, 100);
    for f in 0..100u64 {
        let want = if f < 70 { at(930 + f, true) } else { at(200 + f - 70, true) };
        assert_eq!(mix.gains(f as usize), want, "wrap, frame {f}");
    }

    // A stop 80 frames into the output's delayed block, 10 into the fader's: the stopped span
    // holds the value where the transport stands, whatever the lanes did before.
    let mut songs = SongHistory::new(8_000);
    songs.record(playing(400), 100);
    songs.record(crate::SongPosition { position: 600, ..Default::default() }, 100);
    mix.plan(&songs, 10, 80, 100);
    for f in 0..100u64 {
        let output = if f < 80 { at(420 + f, true) } else { at(600, false) };
        let fader = if f < 10 { at(490 + f, true) } else { at(600, false) };
        assert_eq!(mix.gains(f as usize), output, "stop, output frame {f}");
        assert_eq!(mix.fader_gains(f as usize), fader, "stop, fader frame {f}");
    }

    // A start from the play start marker 30 frames into the delayed block: the stopped value,
    // then the lanes from the marker on.
    let mut songs = SongHistory::new(8_000);
    songs.record(crate::SongPosition { position: 600, ..Default::default() }, 100);
    songs.record(playing(600), 100);
    mix.plan(&songs, 70, 70, 100);
    for f in 0..100u64 {
        let want = if f < 70 { at(600, false) } else { at(600 + f - 70, true) };
        assert_eq!(mix.gains(f as usize), want, "start, frame {f}");
    }
}

#[test]
fn a_volume_jump_is_an_s_shaped_ramp_centered_on_it_and_a_straight_segment_is_left_alone() {
    // 0 dB, a jump to -18 dB at frame 10,000 (beat 100), then a straight segment to -6 dB.
    let db = |d: f64| 10f64.powf(d / 20.0);
    let c = channel(vec![lane("volume", &[(0.0, 1.0), (100.0, 1.0), (100.0, db(-18.0)), (200.0, db(-6.0))])]);
    let mut mix = MixLanes::new(&c, 100.0, true, 48_000.0).unwrap();
    let length = (VOLUME_SMOOTHING * 48_000.0).round();
    let level = |mix: &mut MixLanes, frame: u64| {
        mix.plan_at(frame, 1, true);
        20.0 * f64::from(mix.gains(0).0).log10()
    };
    // Untouched outside the ramp; half-way in the fader's position at the jump.
    assert!(level(&mut mix, 10_000 - length as u64).abs() < 1e-6);
    let middle = volume_db((model::volume_position(0.0) + model::volume_position(-18.0)) / 2.0);
    assert!((level(&mut mix, 10_000) - middle).abs() < 0.05, "{}", level(&mut mix, 10_000));
    // An S: a quarter of the ramp in, much less than a quarter of the way down.
    let quarter = level(&mut mix, 10_000 - (length / 4.0) as u64);
    assert!(quarter > -18.0 * 0.15 && quarter < 0.0, "{quarter}");
    // Past the ramp, on the straight segment, the lane's own value.
    let frame = 15_000u64;
    let want = 20.0
        * VolumeTaper
            .value(model::volume_position(-18.0) + (model::volume_position(-6.0) - model::volume_position(-18.0)) * 0.5)
            .log10();
    assert!((level(&mut mix, frame) - want).abs() < 1e-3, "{} against {want}", level(&mut mix, frame));
}

#[test]
fn a_mute_lane_silences_and_pan_follows_only_where_it_applies() {
    let c = channel(vec![lane("mute", &[(0.0, 1.0), (1.0, 0.0)]), lane("pan", &[(0.0, 1.0)])]);
    let mut mix = MixLanes::new(&c, 64.0, true, 48_000.0).unwrap();
    mix.plan_at(0, 256, true);
    assert_eq!(mix.gains(0), (0.0, 0.0));
    let (l, r) = mix.gains(200);
    assert!(l.abs() < 1e-6 && (r - std::f32::consts::SQRT_2).abs() < 1e-5);
    // On a group's bus the pan does not apply.
    let mut bus = MixLanes::new(&c, 64.0, false, 48_000.0).unwrap();
    bus.plan_at(0, 256, true);
    assert_eq!(bus.gains(200), (1.0, 1.0));
    // No lane that plays: none.
    assert!(MixLanes::new(&channel(vec![]), 64.0, true, 48_000.0).is_none());
    let mut off = lane("volume", &[(0.0, 0.5)]);
    off.enabled = false;
    assert!(MixLanes::new(&channel(vec![off]), 64.0, true, 48_000.0).is_none());
}

#[test]
fn a_neutral_project_has_the_automated_mixer_parameters_at_rest() {
    let mut project = Project::default();
    assert!(neutral(&project).is_none());
    let mut c = channel(vec![lane("volume", &[(0.0, 0.5)]), lane("mute", &[(0.0, 0.0)])]);
    c.volume = 0.2;
    c.pan = 0.5;
    c.mute = true;
    project.channels.push(c);
    let n = neutral(&project).unwrap();
    let c = &n.channels[0];
    assert_eq!((c.volume, c.pan, c.mute), (1.0, 0.5, false));
}

/// An S whose points run back, split so its halves lie outside the unit square, plays as the
/// whole did, frame by frame; a curve whose time runs back (a hostile file) plays finite values
/// between its points.
#[test]
fn a_split_s_curve_plays_as_the_whole_did() {
    use suhina_model::automation::Curve;
    for [x1, y1, x2, y2] in [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 1.0, 0.0]] {
        let c = Curve { x1, y1, x2, y2 };
        let mut whole = lane("gain", &[(0.0, -1.0), (8.0, 1.0)]);
        whole.points[0].curve = c;
        let mut split = whole.clone();
        // Cut at 0.75, then the first half again at a third of it (beat 2).
        let cut = c.split(0.75).unwrap();
        assert!(cut.before.to_array().iter().any(|v| !(0.0..=1.0).contains(v)), "{cut:?}");
        let again = cut.before.split(1.0 / 3.0).unwrap();
        split.points[0].curve = again.before;
        split
            .points
            .insert(1, AutomationPoint { beat: 2.0, value: -1.0 + 2.0 * cut.share * again.share, curve: again.after });
        split.points.insert(2, AutomationPoint { beat: 6.0, value: -1.0 + 2.0 * cut.share, curve: cut.after });
        let (old, new) = (
            Envelope::new(&whole, 1000.0, false, Position::Value).unwrap(),
            Envelope::new(&split, 1000.0, false, Position::Value).unwrap(),
        );
        for frame in 0..=8000 {
            // Frame 4000 is the S's upright middle, where rounding alone moves the value by 1e-5.
            let tolerance = if frame == 4000 { 1e-4 } else { 1e-9 };
            let (a, b) = (old.value_at(frame), new.value_at(frame));
            assert!((a - b).abs() < tolerance, "{c:?} at frame {frame}: {a} against {b}");
        }
    }
    let mut hostile = lane("gain", &[(0.0, -1.0), (8.0, 1.0)]);
    hostile.points[0].curve = Curve { x1: 1.5, y1: -0.5, x2: -0.5, y2: 1.5 };
    let envelope = Envelope::new(&hostile, 1000.0, false, Position::Value).unwrap();
    assert!((0..=8000).all(|f| (-1.0..=1.0).contains(&envelope.value_at(f))));
}

/// An EQ whose band is Static now and has a Mode lane that makes it Spectral is built with the
/// spectral transform, so the chain is compensated for its delay from the start and the lane is
/// heard when it reaches Spectral (#1747); a lane turned off does not count.
#[test]
fn a_mode_lane_that_reaches_spectral_builds_the_eqs_delay() {
    let latency = |lanes: Vec<AutomationLane>| {
        let mut eq = suhina_model::Device::new("EQ", suhina_model::DeviceKind::Builtin("eq".into()));
        eq.params = vec![suhina_model::DeviceParam::new("a3InUse", 1.0), suhina_model::DeviceParam::new("a3Mode", 0.0)];
        eq.automation = lanes;
        let project = crate::chain_tests::project(Vec::new(), 4.0, vec![eq]);
        crate::Renderer::new(&project, 48_000, suhina_device_registry::factory())
            .map(|r| r.latency())
            .unwrap_or(u32::MAX)
    };
    assert_eq!(latency(Vec::new()), 0, "Static, no lane");
    let frame = suhina_dsp::spectral_dynamics::FRAME as u32;
    assert_eq!(latency(vec![lane("a3Mode", &[(0.0, 0.0), (2.0, 2.0)])]), frame, "a lane to Spectral");
    let mut off = lane("a3Mode", &[(0.0, 0.0), (2.0, 2.0)]);
    off.enabled = false;
    assert_eq!(latency(vec![off]), 0, "a lane turned off plays nothing");
}

/// Sixty-four moving mappings resolve in frame order without allocating on the audio thread.
#[test]
fn resolving_sixty_four_moving_mappings_sorts_without_allocating() {
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    let mut lanes = DeviceLanes::none();
    for mapping in 0..64usize {
        lanes.add_modulated(mapping, 0, DeviceId(mapping as u32 + 1), shape, 0.5);
    }
    lanes.reserve_modulation(64 * 32);
    for mapping in 0..64usize {
        for step in 0..32usize {
            assert!(lanes.push_modulation(step * 32, mapping, 0, 0.01 + step as f64 * 1e-3));
        }
    }
    let allocation = allocation_counter::measure(|| lanes.resolve_modulation());
    assert_eq!(allocation.count_total, 0, "{allocation:?}");
    assert!(
        lanes.modulation.windows(2).all(|pair| pair[0].frame <= pair[1].frame),
        "resolved modulation changes are in frame order"
    );
}

/// A graph swap whose project base changed queues the effective value for a running native
/// target while keeping its applied delta.
#[test]
fn adopting_modulation_queues_an_effective_value_when_the_native_base_changes() {
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    let device = suhina_device_registry::create("utility", 48_000.0).unwrap();
    let gain = device.info().param_index("gain").unwrap();
    let mut old_lanes = DeviceLanes::none();
    old_lanes.add_modulated(0, gain, DeviceId(1), shape, 0.5);
    old_lanes.reserve_modulation(4);
    assert!(old_lanes.push_modulation(0, 0, gain, 0.0));
    old_lanes.resolve_modulation();
    let mut new_lanes = DeviceLanes::none();
    new_lanes.add_modulated(0, gain, DeviceId(1), shape, 0.0);
    let mut slots = vec![crate::chain::DeviceSlot::Device(device)];
    new_lanes.adopt_modulation(&old_lanes, &mut slots, &[DeviceId(1)]);
    new_lanes.reserve_modulation(4);
    new_lanes.resolve_modulation();
    let changes: Vec<_> = new_lanes.changes(0, 0, 1).collect();
    assert!(
        changes.iter().any(|change| change.param == gain && (change.value - 0.0).abs() < 1e-9),
        "the restored base is sent as an effective value: {changes:?}"
    );
}

/// A graph swap carries the applied delta of an unchanged modulated target, so a stopped
/// target keeps its effective value rather than stepping back to its base.
#[test]
fn adopting_modulation_keeps_the_applied_delta() {
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    let device = suhina_device_registry::create("utility", 48_000.0).unwrap();
    let gain = device.info().param_index("gain").unwrap();
    let mut old_lanes = DeviceLanes::none();
    old_lanes.add_modulated(0, gain, DeviceId(1), shape, 0.5);
    old_lanes.reserve_modulation(4);
    assert!(old_lanes.push_modulation(0, 0, gain, 0.5));
    old_lanes.resolve_modulation();
    let mut new_lanes = DeviceLanes::none();
    new_lanes.add_modulated(0, gain, DeviceId(1), shape, 0.5);
    let mut slots = vec![crate::chain::DeviceSlot::Device(device)];
    new_lanes.adopt_modulation(&old_lanes, &mut slots, &[DeviceId(1)]);
    new_lanes.reserve_modulation(4);
    new_lanes.resolve_modulation();
    let mut values = Vec::new();
    new_lanes.modulation_values(&mut |_, param, value, delta, _, _| {
        if param == gain {
            values.push((value, delta));
        }
    });
    assert_eq!(values.len(), 1);
    assert!((values[0].0 - 1.0).abs() < 1e-6 && (values[0].1 - 0.5).abs() < 1e-6, "kept delta: {values:?}");
}

/// A graph swap carries a held automated modulation base and restores the base of a target
/// whose mapping was removed while its lane remained.
#[test]
fn adopting_modulation_keeps_the_held_base_and_restores_an_unmapped_target() {
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    let device = suhina_device_registry::create("utility", 48_000.0).unwrap();
    let gain = device.info().param_index("gain").unwrap();
    let gain_shape = device.info().params[gain].shape();
    let mut old_lanes = DeviceLanes::none();
    old_lanes.add_modulated(0, gain, DeviceId(1), shape, 0.5);
    let mut new_lanes = DeviceLanes::none();
    new_lanes.add(0, device.as_ref(), &[lane("gain", &[(0.0, 0.0), (4.0, 1.0)])], 100.0);
    new_lanes.add_modulated(0, gain, DeviceId(1), shape, 0.25);
    let mut slots = vec![crate::chain::DeviceSlot::Device(device)];
    new_lanes.adopt_modulation(&old_lanes, &mut slots, &[DeviceId(1)]);
    new_lanes.reserve_modulation(1);
    assert!(new_lanes.push_modulation(0, 0, gain, 0.1));
    new_lanes.resolve_modulation();
    let effective = new_lanes.changes(0, 0, 1).next().map(|change| change.value);
    assert!((effective.unwrap_or(f64::NAN) - 0.6).abs() < 1e-9, "held base 0.5 + delta 0.1: {effective:?}");

    // Removing the mapping while the lane stays leaves the running device at its base, not at
    // the old modulated effective value.
    let mut old_gain = DeviceLanes::none();
    old_gain.add_modulated(0, gain, DeviceId(1), gain_shape, -6.0);
    if let crate::chain::DeviceSlot::Device(device) = &slots[0] {
        new_lanes.add(0, device.as_ref(), &[lane("gain", &[(0.0, 0.0), (4.0, 1.0)])], 100.0);
    }
    if let crate::chain::DeviceSlot::Device(device) = &mut slots[0] {
        device.set_param(gain, 1.0);
    }
    let mut unmapped = DeviceLanes::none();
    if let crate::chain::DeviceSlot::Device(device) = &slots[0] {
        unmapped.add(0, device.as_ref(), &[lane("gain", &[(0.0, 0.0), (4.0, 1.0)])], 100.0);
    }
    unmapped.adopt_modulation(&old_gain, &mut slots, &[DeviceId(1)]);
    let held = match &slots[0] {
        crate::chain::DeviceSlot::Device(device) => device.param(gain),
        _ => None,
    };
    assert_eq!(held, Some(-6.0));
}

/// Three EQs saved with two curves whose mode was automated: each mode lane becomes 24 lanes of
/// placements and In Use flags (docs/spec/eq.md › Projects saved with two curves), and the chain
/// plays all 72, so every EQ's routing still changes on time.
#[test]
fn a_chain_plays_every_lane_of_three_migrated_eqs() {
    let device = suhina_device_registry::create("eq", 48_000.0).unwrap();
    let info = device.info();
    let mut lanes = DeviceLanes::none();
    for slot in 0..3 {
        let mut eq = suhina_model::Device::new("EQ", suhina_model::DeviceKind::Builtin("eq".into()));
        eq.params = vec![suhina_model::DeviceParam::new("mode", 0.0)];
        eq.automation = vec![lane("mode", &[(0.0, 0.0), (4.0, 1.0), (8.0, 2.0)])];
        suhina_model::eq_device_to_slots(&mut eq);
        assert_eq!(eq.automation.len(), 24);
        lanes.add(slot, device.as_ref(), &eq.automation, 100.0);
    }
    for slot in 0..3 {
        for id in ["a1Place", "a8Place", "a16Place", "a9InUse", "a16InUse"] {
            let param = info.param_index(id).unwrap();
            assert!(lanes.covers(slot, param), "EQ {slot}'s {id} lane plays");
        }
    }
}

/// A display-only feedback delta moves the published live value without sending a change to the
/// device, while the target keeps its actual modulation delta.
#[test]
fn display_feedback_moves_without_sending_a_device_change() {
    let device = suhina_device_registry::create("utility", 48_000.0).unwrap();
    let info = device.info();
    let param = info.param_index("balance").unwrap();
    let shape = info.params[param].shape();
    let mut lanes = DeviceLanes::none();
    lanes.add_modulated(0, param, DeviceId(1), shape, 0.0);
    lanes.reserve_modulation(4);
    lanes.clear_modulation();
    assert!(lanes.push_modulation(0, 0, param, 0.1));
    lanes.resolve_modulation();
    let sent = lanes.changes(0, 0, 512).filter(|c| c.param == param).count();
    assert_eq!(sent, 1, "the actual delta reached the device");
    lanes.clear_modulation();
    assert!(lanes.set_modulation_feedback(0, param, 0.2));
    lanes.resolve_modulation();
    assert_eq!(
        lanes.changes(0, 0, 512).filter(|c| c.param == param).count(),
        0,
        "a display-only delta sends no device change"
    );
    let mut feedback = None;
    lanes.modulation_values(&mut |_, p, value, delta, clamped, _sent| {
        if p == param {
            feedback = Some((value, delta, clamped));
        }
    });
    let (value, delta, clamped) = feedback.expect("feedback");
    assert!((delta - 0.2).abs() < 1e-5, "the display delta is published: {delta}");
    assert_eq!(clamped, 0);
    assert!(value.is_finite());
}
