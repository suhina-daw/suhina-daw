// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Device groups in the chain (`docs/spec/device-groups.md`): branches summed at their volume
//! and pan, mute and solo, the mix and the gain, instruments layered, nesting, block sizes.

use crate::{RenderInputs, RenderOptions};
use suhina_model::*;

use crate::chain_tests::{SR, blocks, device, max_diff, note, peak, project};
use crate::{Renderer, render_offline};

/// -6.0206 dB: half the amplitude.
const HALF_DB: f64 = -6.0206;

fn branch(devices: Vec<Device>) -> Branch {
    Branch { devices, ..Branch::new("B") }
}

fn group(branches: Vec<Branch>, params: &[(&str, f64)]) -> Device {
    Device {
        params: params.iter().map(|(p, v)| DeviceParam::new(*p, *v)).collect(),
        ..Device::group("G", DeviceGroup::with_branches(branches))
    }
}

fn half() -> Device {
    device("utility", &[("gain", HALF_DB)])
}

fn render(devices: Vec<Device>) -> Vec<f32> {
    render_offline(&project(vec![note(0.0, 2.0, 69)], 2.0, devices), SR, 512, suhina_device_registry::factory())
        .unwrap_or_default()
}

fn scaled(signal: &[f32], by: f32) -> Vec<f32> {
    signal.iter().map(|s| s * by).collect()
}

/// The sound of the notes through a neutral chain, to compare against.
fn reference() -> Vec<f32> {
    render(vec![device("utility", &[])])
}

#[test]
fn a_group_of_one_branch_sounds_exactly_like_its_devices() {
    let plain = render(vec![half()]);
    let grouped = render(vec![group(vec![branch(vec![half()])], &[])]);
    assert_eq!(plain, grouped, "bit for bit");
    let empty = render(vec![device("utility", &[]), group(vec![branch(vec![])], &[])]);
    assert_eq!(empty, reference(), "an empty branch is a clean passthrough");
}

#[test]
fn branches_add_up() {
    let two_halves = render(vec![group(vec![branch(vec![half()]), branch(vec![half()])], &[])]);
    let whole = reference();
    assert!(max_diff(&two_halves, &whole) < 1e-4, "{}", max_diff(&two_halves, &whole));
    assert!(peak(&whole) > 0.1);
}

#[test]
fn a_muted_branch_adds_nothing_and_a_soloed_one_is_all_that_sounds() {
    let whole = reference();
    let mut muted = branch(vec![device("utility", &[])]);
    muted.mute = true;
    let with_mute = render(vec![group(vec![branch(vec![half()]), muted], &[])]);
    assert!(max_diff(&with_mute, &scaled(&whole, 0.5)) < 1e-4);

    let mut soloed = branch(vec![half()]);
    soloed.solo = true;
    let with_solo = render(vec![group(vec![soloed, branch(vec![device("utility", &[])])], &[])]);
    assert!(max_diff(&with_solo, &scaled(&whole, 0.5)) < 1e-4);

    // Mute wins over solo; every branch muted leaves the dry part of the mix only.
    let mut both = branch(vec![device("utility", &[])]);
    both.solo = true;
    both.mute = true;
    let silent = render(vec![device("utility", &[]), group(vec![both], &[])]);
    assert!(peak(&silent) < 1e-6);
    let mut all_muted = branch(vec![device("utility", &[])]);
    all_muted.mute = true;
    let dry_half = render(vec![device("utility", &[]), group(vec![all_muted], &[("mix", 0.5)])]);
    assert!(max_diff(&dry_half, &scaled(&whole, 0.5)) < 1e-4);
}

#[test]
fn the_mix_crossfades_the_dry_signal_and_the_branches_linearly() {
    let whole = reference();
    for (mix, expected) in [(0.0, 1.0), (0.5, 0.75), (1.0, 0.5)] {
        let out = render(vec![device("utility", &[]), group(vec![branch(vec![half()])], &[("mix", mix)])]);
        assert!(
            max_diff(&out, &scaled(&whole, expected)) < 1e-4,
            "mix {mix}: {}",
            max_diff(&out, &scaled(&whole, expected))
        );
    }
}

#[test]
fn the_output_gain_scales_the_group() {
    let whole = reference();
    let out = render(vec![device("utility", &[]), group(vec![branch(vec![])], &[("gain", HALF_DB)])]);
    assert!(max_diff(&out, &scaled(&whole, 0.5)) < 1e-4);
    let silent = render(vec![device("utility", &[]), group(vec![branch(vec![])], &[("gain", SILENT_DB_FOR_TESTS)])]);
    assert!(peak(&silent) < 1e-9);
}

const SILENT_DB_FOR_TESTS: f64 = crate::SILENT_DB;

#[test]
fn a_branch_pans_with_the_channel_law() {
    let mut right = branch(vec![]);
    right.pan = 1.0;
    let out = render(vec![device("utility", &[]), group(vec![right], &[])]);
    let (l, r): (Vec<f32>, Vec<f32>) = out.as_chunks::<2>().0.iter().map(|[l, r]| (*l, *r)).unzip();
    assert!(peak(&l) < 1e-6 && peak(&r) > 0.1);
    let whole = reference();
    let whole_right: Vec<f32> = whole.as_chunks::<2>().0.iter().map(|[_, r]| *r).collect();
    // Hard right is √2 louder on the right than centered, as a channel's pan.
    assert!(max_diff(&r, &scaled(&whole_right, std::f32::consts::SQRT_2)) < 1e-4);
}

#[test]
fn a_nested_group_runs_inside_a_branch() {
    let inner = group(vec![branch(vec![half()]), branch(vec![half()])], &[]);
    let outer = group(vec![branch(vec![inner]), branch(vec![])], &[("gain", HALF_DB)]);
    let out = render(vec![device("utility", &[]), outer]);
    // (x + x) × ½ = x.
    let whole = reference();
    assert!(max_diff(&out, &whole) < 1e-4, "{}", max_diff(&out, &whole));
}

#[test]
fn a_switched_off_group_passes_its_input() {
    let mut off = group(vec![branch(vec![half()])], &[("gain", HALF_DB)]);
    off.enabled = false;
    assert_eq!(render(vec![device("utility", &[]), off]), reference());
}

#[test]
fn the_sound_does_not_depend_on_the_block_size() {
    let mut muted = branch(vec![half()]);
    muted.mute = true;
    let devices = vec![
        device("utility", &[]),
        group(vec![branch(vec![device("overdrive", &[("drive", 0.7)])]), muted, branch(vec![])], &[("mix", 0.6)]),
    ];
    let p = project(vec![note(0.0, 2.0, 69), note(0.5, 1.0, 76)], 2.0, devices);
    let big = render_offline(&p, SR, 512, suhina_device_registry::factory()).unwrap_or_default();
    for frames in [64, 100, 1024] {
        let small = render_offline(&p, SR, frames, suhina_device_registry::factory()).unwrap_or_default();
        assert!(max_diff(&small, &big) < 1e-5, "{frames}: {}", max_diff(&small, &big));
    }
}

#[test]
fn instruments_in_a_group_are_layered_and_hear_every_note() {
    let notes = vec![note(0.0, 1.0, 60), note(0.5, 1.0, 67)];
    let one = render_offline(
        &project(notes.clone(), 2.0, vec![device("fm-synth", &[])]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap_or_default();
    // The mix is fixed at 1 in an instrument group: the 0 here changes nothing.
    let layered =
        group(vec![branch(vec![device("fm-synth", &[])]), branch(vec![device("fm-synth", &[])])], &[("mix", 0.0)]);
    let two = render_offline(&project(notes, 2.0, vec![layered]), SR, 512, suhina_device_registry::factory())
        .unwrap_or_default();
    assert!(peak(&one) > 0.01);
    let len = one.len().min(two.len());
    let doubled = scaled(&one[..len], 2.0);
    assert!(max_diff(&two[..len], &doubled) < 1e-4, "{}", max_diff(&two[..len], &doubled));
}

#[test]
fn group_parameters_are_read_in_their_ranges() {
    let values = crate::group_param_values(&[DeviceParam::new("mix", 3.0), DeviceParam::new("gain", f64::NAN)]);
    assert_eq!(values.first(), Some(&1.0));
    assert_eq!(values.get(1), Some(&0.0));
    assert_eq!(values.len(), crate::GROUP_PARAMS.len());
    assert_eq!(crate::group_param_index("macro.8"), Some(9));
    assert_eq!(crate::group_param_index("width"), None);
}

#[test]
fn an_edit_to_a_branch_keeps_the_group_playing() {
    let layered = group(vec![branch(vec![device("fm-synth", &[])])], &[]);
    let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![layered]);
    let mut edited = p.clone();
    if let Some(g) = edited.channels[0].devices[0].as_group_mut() {
        g.branches[0].volume = 0.5;
    }
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 50, 480);
    controller.update(&edited).unwrap_or_else(|e| panic!("{e}"));
    out.extend(blocks(&mut renderer, 100, 480));
    let mut untouched = Renderer::build(
        &p,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    let reference = blocks(&mut untouched, 150, 480);
    // The note carries on through the swap (no new attack), and after the 20 ms ramp the branch
    // plays at half its level.
    let at = 50 * 480;
    assert_eq!(max_diff(&out[..at * 2], &reference[..at * 2]), 0.0);
    let settled = (at + 2_400) * 2;
    let half = scaled(&reference[settled..], 0.5);
    assert!(peak(&reference[settled..]) > 0.05);
    assert!(max_diff(&out[settled..], &half) < 1e-4, "{}", max_diff(&out[settled..], &half));
}

fn overdrive_dry() -> Device {
    // At mix 0 the overdrive passes its input, delayed by its latency (31 frames).
    device("overdrive", &[("mix", 0.0)])
}

#[test]
fn a_branch_with_latency_lines_up_with_a_dry_branch() {
    let single = render(vec![device("utility", &[]), overdrive_dry()]);
    let doubled = scaled(&single, 2.0);
    let grouped = render(vec![device("utility", &[]), group(vec![branch(vec![overdrive_dry()]), branch(vec![])], &[])]);
    let len = single.len().min(grouped.len());
    assert!(peak(&single) > 0.1);
    // Without compensation the dry branch would come 31 frames early and comb-filter the sum.
    assert!(max_diff(&grouped[..len], &doubled[..len]) < 1e-4, "{}", max_diff(&grouped[..len], &doubled[..len]));
    // The dry signal of the mix waits as long.
    let half_dry = render(vec![device("utility", &[]), group(vec![branch(vec![overdrive_dry()])], &[("mix", 0.5)])]);
    let len = single.len().min(half_dry.len());
    assert!(max_diff(&half_dry[..len], &single[..len]) < 1e-4, "{}", max_diff(&half_dry[..len], &single[..len]));
}

#[test]
fn a_nested_group_reports_its_latency_to_the_outer_one() {
    let single = render(vec![device("utility", &[]), overdrive_dry()]);
    let inner = group(vec![branch(vec![overdrive_dry()])], &[]);
    let outer = group(vec![branch(vec![inner]), branch(vec![])], &[]);
    let out = render(vec![device("utility", &[]), outer]);
    let len = single.len().min(out.len());
    let doubled = scaled(&single, 2.0);
    assert!(max_diff(&out[..len], &doubled[..len]) < 1e-4, "{}", max_diff(&out[..len], &doubled[..len]));

    let assets = crate::DeviceAssets::new();
    let mut plugins = crate::Plugins::new();
    let audio = crate::AudioPool::new();
    let mut builder = crate::slot_factory::SlotFactory {
        sample_rate: SR,
        audio: &audio,
        assets: &assets,
        devices: &*suhina_device_registry::factory(),
        plugins: &mut plugins,
        keys: &[],
        channel: ChannelId(1),
        frames_per_beat: 24_000.0,
    };
    let nested = group(vec![branch(vec![group(vec![branch(vec![overdrive_dry(), overdrive_dry()])], &[])])], &[]);
    let built = nested.as_group().and_then(|g| builder.group(&nested, g, 0, &[0]));
    assert_eq!(built.map(|b| b.latency), Some(62));
}

#[test]
fn compensation_preserves_reported_latency_but_bounds_delay_storage() {
    use crate::group::compensation;
    assert_eq!(compensation([31, 0, 10].into_iter(), 96_000), (31, vec![0, 31, 21]));
    assert_eq!(compensation([200_000, 0].into_iter(), 96_000), (200_000, vec![0, 96_000]));
    assert_eq!(compensation([u32::MAX, u32::MAX - 1, 0].into_iter(), 96_000), (u32::MAX, vec![0, 1, 96_000]));
    assert_eq!(compensation(std::iter::empty(), 96_000), (0, vec![]));
}

// A device in a group is built as the chain builds it (#766).

/// A second of noise as the sample "noise.wav".
fn noise_pool() -> crate::AudioPool {
    let mut pool = crate::AudioPool::new();
    let mut seed = 12_345u32;
    let samples = (0..SR as usize)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / 8_388_608.0 - 1.0
        })
        .collect();
    pool.files
        .insert("noise.wav".into(), std::sync::Arc::new(crate::AudioData { sample_rate: SR, channels: 1, samples }));
    pool
}

fn sampler() -> Device {
    let mut sampler = device("sampler", &[]);
    sampler.set_sample_file("noise.wav");
    sampler
}

#[test]
fn a_sampler_in_a_group_plays_its_sample() {
    let pool = noise_pool();
    let play = |devices: Vec<Device>| {
        let project = project(vec![note(0.0, 1.0, 60)], 1.0, devices);
        crate::render_offline_from(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap_or_default()
    };
    let plain = play(vec![sampler()]);
    assert!(peak(&plain) > 0.01, "the sampler sounds at all");
    let grouped = play(vec![group(vec![branch(vec![sampler()])], &[])]);
    assert_eq!(plain, grouped, "bit for bit, as in the chain");
    let nested = play(vec![group(vec![branch(vec![group(vec![branch(vec![sampler()])], &[])])], &[])]);
    assert_eq!(plain, nested);
}

/// The sampler playing slices set by hand: the key above the root key plays the second slice.
fn sliced_sampler(slices: &[f64]) -> Device {
    let mut sampler = device("sampler", &[("playback", 3.0), ("slice_by", 3.0)]);
    sampler.set_sample_file("noise.wav");
    if !slices.is_empty() {
        let _ = sampler.set_sample_slices(slices);
    }
    sampler
}

#[test]
fn a_sampler_in_a_group_plays_its_manual_slices() {
    let pool = noise_pool();
    let play = |devices: Vec<Device>| {
        let project = project(vec![note(0.0, 1.0, 61)], 1.0, devices);
        crate::render_offline_from(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap_or_default()
    };
    let slices = [0.25, 0.5, 0.75];
    let plain = play(vec![sliced_sampler(&slices)]);
    assert!(peak(&plain) > 0.01, "the slice sounds at all");
    assert_ne!(plain, play(vec![sliced_sampler(&[])]), "the stored slices decide what is heard");
    let grouped = play(vec![group(vec![branch(vec![sliced_sampler(&slices)])], &[])]);
    assert_eq!(plain, grouped, "bit for bit, as in the chain");
    let nested = play(vec![group(vec![branch(vec![group(vec![branch(vec![sliced_sampler(&slices)])], &[])])], &[])]);
    assert_eq!(plain, nested);
}

fn lane(param: &str, points: &[(f64, f64)]) -> AutomationLane {
    AutomationLane {
        param: param.into(),
        points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
        enabled: true,
    }
}

#[test]
fn a_parameter_of_a_device_in_a_group_follows_its_lane() {
    // The utility's gain: unity, then a jump to half at beat 2.
    let mut utility = device("utility", &[("gain", -20.0)]);
    utility.automation = vec![lane("gain", &[(0.0, 0.0), (2.0, 0.0), (2.0, -6.0206), (3.0, -6.0206)])];
    let alone = render(vec![utility.clone()]);
    let grouped = render(vec![group(vec![branch(vec![utility.clone()])], &[])]);
    let nested =
        render(vec![group(vec![branch(vec![device("utility", &[]), group(vec![branch(vec![utility])], &[])])], &[])]);
    let plain = reference();
    let beat = SR as usize / 2;
    // Before the jump the lane's unity, not the set value (-20 dB), is heard; after it, half.
    assert!(max_diff(&alone[..beat * 4], &plain[..beat * 4]) < 1e-4, "the chain follows the lane");
    for (name, out) in [("a group", &grouped), ("a group in a group", &nested)] {
        assert_eq!(&alone, out, "{name} plays the lane like the chain");
    }
    let settle = SR as usize / 40;
    let tail = beat * 2 + settle..beat * 3;
    let half: Vec<f32> = plain[tail.start * 2..tail.end * 2].iter().map(|s| s * 0.5).collect();
    assert!(max_diff(&grouped[tail.start * 2..tail.end * 2], &half) < 1e-4);
}

#[test]
fn a_lane_in_a_group_keeps_playing_through_a_graph_swap() {
    let mut utility = device("utility", &[("gain", -20.0)]);
    utility.automation = vec![lane("gain", &[(0.0, 0.0), (2.0, 0.0), (2.0, -6.0206), (3.0, -6.0206)])];
    let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![group(vec![branch(vec![utility.clone()])], &[])]);
    // The edit moves the set value, which the lane overrides, and the jump at beat 2 to a quarter:
    // the swap adopts the running group and takes the edited lane.
    let mut edited = p.clone();
    if let Some(g) = edited.channels[0].devices[0].as_group_mut() {
        let device = &mut g.branches[0].devices[0];
        device.params = vec![DeviceParam::new("gain", -40.0)];
        device.automation = vec![lane("gain", &[(0.0, 0.0), (2.0, 0.0), (2.0, -12.0412), (3.0, -12.0412)])];
    }
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 50, 480);
    controller.update(&edited).unwrap_or_else(|e| panic!("{e}"));
    out.extend(blocks(&mut renderer, 100, 480));
    let mut untouched = Renderer::build(
        &p,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    let reference = blocks(&mut untouched, 150, 480);
    // The swap comes before the jump at beat 2 (frame 48 000): until then the lane's unity is
    // heard, not the edited value; after it, a quarter of the untouched project's half.
    let beat = SR as usize / 2;
    let jump = beat * 2 * 2;
    assert!(peak(&reference[..jump]) > 0.05);
    assert!(max_diff(&out[..jump], &reference[..jump]) < 1e-4, "{}", max_diff(&out[..jump], &reference[..jump]));
    let settled = (beat * 2 + SR as usize / 40) * 2;
    let half = scaled(&reference[settled..], 0.5);
    assert!(max_diff(&out[settled..], &half) < 1e-4, "{}", max_diff(&out[settled..], &half));
}

#[test]
fn a_file_device_in_a_group_is_known_by_its_file() {
    let assets = crate::DeviceAssets::new();
    let audio = noise_pool();
    let mut plugins = crate::Plugins::new();
    let mut identity = |state: &[u8]| {
        let mut cab = device("nam-cab-loader", &[]);
        cab.state = Some(state.to_vec().into());
        let outer = group(vec![branch(vec![cab.clone()])], &[]);
        let mut builder = crate::slot_factory::SlotFactory {
            sample_rate: SR,
            audio: &audio,
            assets: &assets,
            devices: &*suhina_device_registry::factory(),
            plugins: &mut plugins,
            keys: &[],
            channel: ChannelId(1),
            frames_per_beat: 24_000.0,
        };
        let built = outer.as_group().and_then(|g| builder.group(&outer, g, 0, &[0])).map(|b| b.id);
        (
            built,
            crate::chain::device_identity("nam-cab-loader", &cab, &audio, &*suhina_device_registry::factory(), None),
        )
    };
    let (first, chain_first) = identity(b"one.wav");
    let (again, _) = identity(b"one.wav");
    let (other, chain_other) = identity(b"two.wav");
    assert_eq!(first, again);
    assert_ne!(first, other, "a new file is a new device: a swap rebuilds it");
    assert_ne!(chain_first, chain_other);
    assert!(first.is_some_and(|id| id.contains(&chain_first)), "the same identity as in a chain");
}

/// The ratio of `out`'s level to `reference`'s over `frames`.
fn level_ratio(out: &[f32], reference: &[f32], frames: std::ops::Range<usize>) -> f32 {
    let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt();
    let span = frames.start * 2..frames.end * 2;
    rms(&out[span.clone()]) / rms(&reference[span]).max(1e-9)
}

/// A branch's volume, pan, mute and solo reach a playing group as messages, from the next block
/// and smoothed, without a new graph (#763 › 4).
#[test]
fn a_branch_moves_while_the_group_plays_without_a_new_graph() {
    use crate::{BranchValue, MIXER_BRANCH, branch_param};
    let devices = || vec![group(vec![branch(vec![device("utility", &[])]), branch(vec![device("utility", &[])])], &[])];
    let project = project(vec![note(0.0, 8.0, 69)], 8.0, devices());
    let play = || {
        crate::Renderer::build(
            &project,
            RenderInputs::new(suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap()
    };
    let mut untouched = play();
    let reference = blocks(&mut untouched, 40, 480);
    let mut renderer = play();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 10, 480);
    let send = |controller: &mut crate::Controller, b: usize, what: BranchValue, value: f64| {
        controller.set_device_param(TrackId(1), MIXER_BRANCH, branch_param(0, b, what), value).unwrap();
    };
    // Branch 2 muted: half the sound, after the 20 ms ramp.
    send(&mut controller, 1, BranchValue::Mute, 1.0);
    out.extend(blocks(&mut renderer, 10, 480));
    assert!((level_ratio(&out, &reference, 12 * 480..20 * 480) - 0.5).abs() < 0.01);
    // Unmuted and branch 1 soloed: still half. Then branch 1's volume halved: a quarter.
    send(&mut controller, 1, BranchValue::Mute, 0.0);
    send(&mut controller, 0, BranchValue::Solo, 1.0);
    out.extend(blocks(&mut renderer, 10, 480));
    assert!((level_ratio(&out, &reference, 22 * 480..30 * 480) - 0.5).abs() < 0.01);
    send(&mut controller, 0, BranchValue::Volume, 0.5);
    out.extend(blocks(&mut renderer, 10, 480));
    assert!((level_ratio(&out, &reference, 32 * 480..40 * 480) - 0.25).abs() < 0.01);
}

/// A parameter of a device inside a group reaches the playing group as a message, from the next
/// block, without a new graph (an EQ's Audition on a grouped EQ): here a Utility's gain in the
/// second branch, which takes that branch's half of the sound down.
#[test]
fn a_grouped_devices_parameter_moves_while_the_group_plays_without_a_new_graph() {
    use crate::{MIXER_NESTED, nested_param};
    let devices = || vec![group(vec![branch(vec![device("utility", &[])]), branch(vec![device("utility", &[])])], &[])];
    let project = project(vec![note(0.0, 8.0, 69)], 8.0, devices());
    let play = || {
        crate::Renderer::build(
            &project,
            RenderInputs::new(suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap()
    };
    let mut untouched = play();
    let reference = blocks(&mut untouched, 30, 480);
    let mut renderer = play();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 10, 480);
    let gain = suhina_device_registry::info("utility").and_then(|info| info.param_index("gain")).unwrap();
    // The second branch's Utility at silence: half the sound once its gain has glided down.
    controller.set_device_param(TrackId(1), MIXER_NESTED, nested_param(0, 1, 0, gain), -120.0).unwrap();
    out.extend(blocks(&mut renderer, 20, 480));
    assert!((level_ratio(&out, &reference, 22 * 480..30 * 480) - 0.5).abs() < 0.02);
    // A message naming a branch, a device or a group the graph has not is let go.
    controller.set_device_param(TrackId(1), MIXER_NESTED, nested_param(7, 9, 9, gain), -120.0).unwrap();
    blocks(&mut renderer, 2, 480);
}

#[test]
fn a_nested_parameter_names_its_group_branch_device_and_parameter() {
    use crate::{nested_of_param, nested_param};
    for parts in [(0, 0, 0, 0), (3, 15, 2, 339), ((1 << 20) - 1, 4095, 4095, 65_535)] {
        assert_eq!(nested_of_param(nested_param(parts.0, parts.1, parts.2, parts.3)), parts);
    }
}

#[test]
fn a_branch_parameter_names_its_group_branch_and_value() {
    use crate::{BranchValue, branch_of_param, branch_param};
    for (group, branch, value) in [(0, 0, BranchValue::Volume), (3, 15, BranchValue::Solo), (63, 7, BranchValue::Pan)] {
        assert_eq!(branch_of_param(branch_param(group, branch, value)), Some((group, branch, value)));
    }
    assert_eq!(branch_of_param(usize::MAX), None);
}

#[test]
fn a_pan_message_moves_a_branch_by_the_channel_law() {
    use crate::{BranchValue, MIXER_BRANCH, branch_param};
    let project = project(vec![note(0.0, 8.0, 69)], 8.0, vec![group(vec![branch(vec![device("utility", &[])])], &[])]);
    let mut renderer = crate::Renderer::build(
        &project,
        RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    blocks(&mut renderer, 2, 480);
    controller.set_device_param(TrackId(1), MIXER_BRANCH, branch_param(0, 0, BranchValue::Pan), -1.0).unwrap();
    let out = blocks(&mut renderer, 20, 480);
    let right: f32 = out[10 * 960..].iter().skip(1).step_by(2).map(|s| s.abs()).fold(0.0, f32::max);
    let left: f32 = out[10 * 960..].iter().step_by(2).map(|s| s.abs()).fold(0.0, f32::max);
    assert!(right < 1e-4 && left > 0.1, "left {left}, right {right}");
}

/// A branch of a group inside another group takes the message path too, named by the inner
/// group's number (#763 › 4).
#[test]
fn a_branch_of_a_nested_group_moves_while_it_plays() {
    use crate::{BranchValue, MIXER_BRANCH, branch_param, group_number};
    let inner = || group(vec![branch(vec![device("utility", &[])]), branch(vec![device("utility", &[])])], &[]);
    let devices = vec![device("utility", &[]), group(vec![branch(vec![inner()])], &[])];
    assert_eq!(group_number(&devices, &[1]), Some(0));
    assert_eq!(group_number(&devices, &[1, 0, 0]), Some(1));
    assert_eq!(group_number(&devices, &[0]), None);
    let project = project(vec![note(0.0, 8.0, 69)], 8.0, devices);
    let play = || {
        crate::Renderer::build(
            &project,
            RenderInputs::new(suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap()
    };
    let reference = blocks(&mut play(), 20, 480);
    let mut renderer = play();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 10, 480);
    controller.set_device_param(TrackId(1), MIXER_BRANCH, branch_param(1, 1, BranchValue::Mute), 1.0).unwrap();
    out.extend(blocks(&mut renderer, 10, 480));
    assert!((level_ratio(&out, &reference, 12 * 480..20 * 480) - 0.5).abs() < 0.01);
}

#[test]
fn groups_are_numbered_depth_first_whether_they_run_or_not() {
    use crate::group_number;
    let mut off = group(vec![branch(vec![group(vec![branch(vec![])], &[])])], &[]);
    off.enabled = false;
    let devices = vec![off, group(vec![branch(vec![]), branch(vec![group(vec![branch(vec![])], &[])])], &[])];
    assert_eq!(group_number(&devices, &[0]), Some(0));
    assert_eq!(group_number(&devices, &[0, 0, 0]), Some(1));
    assert_eq!(group_number(&devices, &[1]), Some(2));
    assert_eq!(group_number(&devices, &[1, 1, 0]), Some(3));
    assert_eq!(group_number(&devices, &[1, 0, 0]), None);
}

/// A group that keeps running through an edit takes its new number, so a branch message built
/// from the new project reaches it (#1149 review).
#[test]
fn a_group_keeps_its_message_address_when_an_edit_renumbers_it() {
    use crate::{BranchValue, MIXER_BRANCH, branch_param, group_number};
    let a = group(vec![branch(vec![device("utility", &[])])], &[]);
    let b = group(vec![branch(vec![device("utility", &[])])], &[]);
    let mut project = project(vec![note(0.0, 8.0, 69)], 8.0, vec![a, b]);
    // The devices keep their ids across the edit, as the session's edits do.
    project.assign_ids().unwrap();
    let kept = project.channels[0].devices[1].id;
    assert!(kept.is_some());
    let mut edited = project.clone();
    edited.channels[0].devices.remove(0);
    // After deleting A, B is group 0 of the project, though it runs as group 1.
    assert_eq!(edited.channels[0].devices[0].id, kept);
    assert_eq!(group_number(&edited.channels[0].devices, &[0]), Some(0));
    let mut renderer = crate::Renderer::build(
        &project,
        RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let before = blocks(&mut renderer, 10, 480);
    assert!(peak(&before[5 * 960..]) > 0.05);
    controller.update(&edited).unwrap_or_else(|e| panic!("{e}"));
    controller.set_device_param(TrackId(1), MIXER_BRANCH, branch_param(0, 0, BranchValue::Mute), 1.0).unwrap();
    blocks(&mut renderer, 10, 480);
    // B's only branch is muted, so nothing is left after the ramp.
    let after = blocks(&mut renderer, 10, 480);
    assert!(peak(&after) < 1e-4, "{}", peak(&after));
}

/// Sixteen pads, each on its own note from 60, with `set` filling the pads it names.
fn kit_pads(set: impl Fn(usize, &mut Branch)) -> Vec<Branch> {
    (0..128)
        .map(|i| {
            let mut pad = Branch::pad(format!("Pad {}", i + 1), i as u8);
            set(i, &mut pad);
            pad
        })
        .collect()
}

fn play_kit(pool: &crate::AudioPool, notes: Vec<Note>, length: f64, pads: Vec<Branch>) -> Vec<f32> {
    let project = project(notes, length, vec![Device::drum_kit("Kit", pads)]);
    crate::render_offline_from(
        &project,
        RenderInputs::from_audio(pool, suhina_device_registry::factory()),
        SR,
        512,
        None,
    )
    .unwrap_or_else(|e| panic!("kit render: {e:?}"))
}

fn one_shot() -> Device {
    let mut sampler = device("sampler", &[("playback", 1.0), ("release", 0.01)]);
    sampler.set_sample_file("noise.wav");
    sampler
}

#[test]
fn a_drum_kit_routes_a_note_to_the_pad_that_plays_it() {
    let pool = noise_pool();
    let plain = |key: u8| {
        let p = project(vec![note(0.0, 1.0, key)], 1.0, vec![sampler()]);
        crate::render_offline_from(
            &p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap_or_default()
    };
    let pads = kit_pads(|i, pad| {
        if i == 60 || i == 61 {
            pad.devices.push(sampler());
        }
    });
    let first = play_kit(&pool, vec![note(0.0, 1.0, 60)], 1.0, pads.clone());
    assert!(max_diff(&first, &plain(60)) < 1e-6, "{}", max_diff(&first, &plain(60)));
    let second = play_kit(&pool, vec![note(0.0, 1.0, 61)], 1.0, pads.clone());
    assert!(max_diff(&second, &plain(61)) < 1e-6, "{}", max_diff(&second, &plain(61)));
    let outside = play_kit(&pool, vec![note(0.0, 1.0, 62)], 1.0, pads);
    assert!(peak(&outside) < 1e-6, "a note no pad plays is silent");
}

#[test]
fn a_pad_plays_only_the_velocities_it_is_given() {
    let pool = noise_pool();
    let pads = kit_pads(|i, pad| {
        if i == 60 {
            pad.devices.push(sampler());
            pad.velocity_low = 100;
        }
    });
    let loud = play_kit(&pool, vec![Note::new(0.0, 1.0, 60, 1.0)], 1.0, pads.clone());
    assert!(peak(&loud) > 0.01);
    let soft = play_kit(&pool, vec![Note::new(0.0, 1.0, 60, 0.5)], 1.0, pads);
    assert!(peak(&soft) < 1e-6, "below the pad's lowest velocity");
}

#[test]
fn two_pads_on_one_note_layer() {
    let pool = noise_pool();
    let single = play_kit(
        &pool,
        vec![note(0.0, 1.0, 60)],
        1.0,
        kit_pads(|i, pad| {
            if i == 60 {
                pad.devices.push(sampler());
            }
        }),
    );
    let both = play_kit(
        &pool,
        vec![note(0.0, 1.0, 60)],
        1.0,
        kit_pads(|i, pad| {
            if i == 60 || i == 61 {
                pad.devices.push(sampler());
                pad.key_low = 60;
                pad.key_high = 60;
            }
        }),
    );
    let len = single.len().min(both.len());
    assert!(max_diff(&both[..len], &scaled(&single[..len], 2.0)) < 1e-5);
}

#[test]
fn a_choke_group_cuts_the_other_pads_and_keeps_its_own() {
    let pool = noise_pool();
    let choke = |choke: u8| {
        play_kit(
            &pool,
            vec![note(0.0, 2.0, 60), note(0.5, 2.0, 61)],
            2.0,
            kit_pads(|i, pad| {
                if i == 60 || i == 61 {
                    pad.devices.push(one_shot());
                    pad.choke = choke;
                }
            }),
        )
    };
    let open = choke(0);
    let closed = choke(1);
    // Both pads play after the second hit without a choke; the choke leaves the closed pad
    // alone. Half a second in, the first pad's tail has been cut.
    let from = SR as usize / 2;
    let to = SR as usize;
    let open_level = suhina_test_support::rms(&open[from * 2..to * 2]);
    let closed_level = suhina_test_support::rms(&closed[from * 2..to * 2]);
    assert!(open_level > 0.01);
    assert!(closed_level > 0.01, "the pad that chokes still sounds");
    assert!(closed_level < open_level * 0.9, "{closed_level} vs {open_level}");
}

#[test]
fn a_choke_and_the_note_it_precedes_fit_or_are_both_left_out() {
    use crate::group::{Zone, route_events};
    use suhina_device_api::NoteEvent;

    let mut pad = Branch::pad("Pad", 60);
    pad.choke = 1;
    let zone = Zone::of(&pad);
    let pending: Vec<_> =
        (0..200).flat_map(|_| [(0, NoteEvent::Channel(9)), (0, NoteEvent::On { key: 60, velocity: 1.0 })]).collect();
    let mut out = Vec::with_capacity(512);
    route_events(zone, &[zone], &pending, &mut out);
    let all_notes_off = out.iter().filter(|(_, event)| matches!(event, NoteEvent::AllNotesOff)).count();
    let notes = out.iter().filter(|(_, event)| matches!(event, NoteEvent::On { .. })).count();
    assert_eq!(all_notes_off, notes, "a choke is never kept without its note");
    assert_eq!(out.len(), notes * 4, "each hit keeps its channel markers");
    assert!(out.len() <= 512);
}

#[test]
fn a_quiet_positive_note_still_plays_an_ordinary_branch() {
    use crate::group::Zone;

    let zone = Zone::of(&Branch::new("B"));
    assert!(zone.plays(60, 0.001), "a positive velocity is at least one step");
    assert!(!zone.plays(60, 0.0), "zero is a release, not a note");
    let mut narrow = Branch::new("B");
    narrow.velocity_low = 2;
    assert!(!Zone::of(&narrow).plays(60, 0.001), "a branch above step 1 still filters it");
}

#[test]
fn a_choked_note_keeps_its_channel_through_the_inserted_all_notes_off() {
    use crate::group::{Zone, route_events};
    use suhina_device_api::NoteEvent;

    let mut pad = Branch::pad("Pad", 60);
    pad.choke = 1;
    let zone = Zone::of(&pad);
    let mut out = Vec::new();
    let pending = [(0, NoteEvent::Channel(9)), (0, NoteEvent::On { key: 60, velocity: 1.0 })];
    route_events(zone, &[zone], &pending, &mut out);
    assert_eq!(
        out,
        [
            (0, NoteEvent::Channel(9)),
            (0, NoteEvent::AllNotesOff),
            (0, NoteEvent::Channel(9)),
            (0, NoteEvent::On { key: 60, velocity: 1.0 }),
        ]
    );

    // The marker of a note this branch filters out goes with it; a later event at the same
    // frame is not put on the filtered note's channel.
    out.clear();
    let pending = [
        (0, NoteEvent::Channel(9)),
        (0, NoteEvent::On { key: 61, velocity: 1.0 }),
        (0, NoteEvent::Controller { number: 1, value: 1.0 }),
    ];
    route_events(zone, &[zone], &pending, &mut out);
    assert_eq!(out, [(0, NoteEvent::Controller { number: 1, value: 1.0 })]);
}

#[test]
fn an_empty_drum_kit_is_silent_and_not_a_passthrough() {
    let out = render(vec![device("utility", &[]), Device::drum_kit("Kit", kit_pads(|_, _| {}))]);
    assert!(peak(&out) < 1e-6, "an instrument group has no dry signal, even with no sound in it");
}

#[test]
fn a_note_in_a_later_bank_reaches_its_pad() {
    let pool = noise_pool();
    let plain = {
        let p = project(vec![note(0.0, 1.0, 100)], 1.0, vec![sampler()]);
        crate::render_offline_from(
            &p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap_or_else(|e| panic!("plain render: {e:?}"))
    };
    let pads = kit_pads(|i, pad| {
        if i == 100 {
            pad.devices.push(sampler());
        }
    });
    let later = play_kit(&pool, vec![note(0.0, 1.0, 100)], 1.0, pads);
    assert!(max_diff(&later, &plain) < 1e-6, "{}", max_diff(&later, &plain));
}

#[test]
fn a_pad_on_the_first_drum_key_plays_that_note() {
    let pool = noise_pool();
    let plain = {
        let p = project(vec![note(0.0, 1.0, 36)], 1.0, vec![sampler()]);
        crate::render_offline_from(
            &p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap_or_else(|e| panic!("plain render: {e:?}"))
    };
    let pads = kit_pads(|i, pad| {
        if i == 36 {
            pad.devices.push(sampler());
        }
    });
    let first = play_kit(&pool, vec![note(0.0, 1.0, 36)], 1.0, pads);
    assert!(max_diff(&first, &plain) < 1e-6, "{}", max_diff(&first, &plain));
}
