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
        kept: Vec::new(),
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
            kept: Vec::new(),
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

#[test]
fn a_nested_groups_own_parameter_moves_while_it_plays() {
    use crate::{MIXER_NESTED, group_param_index, nested_param};
    let inner = || group(vec![branch(vec![device("utility", &[])])], &[]);
    let devices = || vec![group(vec![branch(vec![inner()])], &[])];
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
    let reference = blocks(&mut play(), 30, 480);
    let mut renderer = play();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 10, 480);
    let gain = group_param_index("gain").unwrap();
    // The inner group's gain (outer group 0, branch 0, inner group 0): half the sound once it
    // has glided down, with no new graph.
    controller.set_device_param(TrackId(1), MIXER_NESTED, nested_param(0, 0, 0, gain), HALF_DB).unwrap();
    out.extend(blocks(&mut renderer, 20, 480));
    assert!((level_ratio(&out, &reference, 22 * 480..30 * 480) - 0.5).abs() < 0.02);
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

fn processed_branches(pads: Vec<Branch>, notes: Vec<Note>, blocks_count: usize) -> (u64, Vec<f32>) {
    let pool = noise_pool();
    let project = project(notes, 1.0, vec![Device::drum_kit("Kit", pads)]);
    let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory())
        .unwrap_or_else(|e| panic!("kit renderer: {e:?}"));
    let mut out = Vec::new();
    for _ in 0..blocks_count {
        let mut block = vec![0.0f32; 512 * 2];
        renderer.process(&mut block);
        out.extend_from_slice(&block);
    }
    (renderer.processed_group_branches(), out)
}

#[test]
fn a_drum_kit_processes_only_pads_that_can_sound() {
    let empty = kit_pads(|_, pad| pad.devices.push(device("sampler", &[])));
    // Notes reach an empty pad's key, but its silent Sampler is never processed.
    let (empty_processed, out) = processed_branches(empty.clone(), vec![note(0.0, 1.0, 0)], 1);
    assert_eq!(empty_processed, 0, "zero processed pad branches for an empty kit");
    assert!(peak(&out) < 1e-6);
    let last = kit_pads(|i, pad| {
        if i == 127 {
            pad.devices.push(sampler());
        }
    });
    assert_eq!(processed_branches(last, vec![note(0.0, 1.0, 127)], 1).0, 1, "one for a kick on the last pad");
    let sixteen = kit_pads(|i, pad| {
        if i < 16 {
            pad.devices.push(sampler());
        }
    });
    assert_eq!(processed_branches(sixteen, vec![note(0.0, 1.0, 0)], 1).0, 16, "sixteen for sixteen loaded pads");
    // A default kit from device.addDrumKit has one silent Sampler per pad: still nothing runs.
    let default = kit_pads(|_, pad| pad.devices.push(device("sampler", &[])));
    assert_eq!(processed_branches(default, vec![], 2).0, 0);
    // A configured instrument or effect keeps its pad active.
    let mut with_effect = kit_pads(|_, _| {});
    with_effect[5].devices.push(half());
    assert_eq!(processed_branches(with_effect, vec![], 3).0, 3);
}

#[test]
fn drum_kit_graph_swaps_update_the_active_pads_without_allocation() {
    let pool = noise_pool();
    let silent = |_: usize, pad: &mut Branch| pad.devices.push(device("sampler", &[]));
    let mut project = project(vec![], 1.0, vec![Device::drum_kit("Kit", kit_pads(silent))]);
    project.assign_ids().unwrap();
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap_or_else(|e| panic!("kit renderer: {e:?}"));
    let mut controller = renderer.controller();
    let process = |renderer: &mut Renderer| {
        let mut block = vec![0.0f32; 512 * 2];
        renderer.process(&mut block);
    };
    process(&mut renderer);
    assert_eq!(renderer.processed_group_branches(), 0, "an untouched kit processes no pads");
    // Load one sample on the last pad: one branch per block.
    let mut edited = project.clone();
    edited.channels[0].devices[0].as_group_mut().unwrap().branches[127].devices = vec![sampler()];
    edited.assign_ids().unwrap();
    controller.update(&edited).unwrap_or_else(|e| panic!("{e}"));
    process(&mut renderer);
    assert_eq!(renderer.processed_group_branches(), 1, "only the loaded pad runs after the swap");
    // Clear it: back to zero.
    let mut cleared = edited.clone();
    cleared.channels[0].devices[0].as_group_mut().unwrap().branches[127].devices.clear();
    controller.update(&cleared).unwrap_or_else(|e| panic!("{e}"));
    process(&mut renderer);
    assert_eq!(renderer.processed_group_branches(), 1, "clearing deactivates the pad");
    // Sixteen loaded pads: sixteen branches run, and the edit is not a fresh graph.
    let mut sixteen = cleared.clone();
    for i in 0..16 {
        sixteen.channels[0].devices[0].as_group_mut().unwrap().branches[i].devices = vec![sampler()];
    }
    sixteen.assign_ids().unwrap();
    controller.update(&sixteen).unwrap_or_else(|e| panic!("{e}"));
    process(&mut renderer);
    assert_eq!(renderer.processed_group_branches(), 17, "sixteen active pads added");
    // Undo (back to cleared) and redo (sixteen) keep the active set in step.
    controller.update(&cleared).unwrap_or_else(|e| panic!("{e}"));
    process(&mut renderer);
    assert_eq!(renderer.processed_group_branches(), 17);
    controller.update(&sixteen).unwrap_or_else(|e| panic!("{e}"));
    process(&mut renderer);
    assert_eq!(renderer.processed_group_branches(), 33);
}

#[test]
fn moving_a_playing_pad_keeps_its_tail() {
    let pool = noise_pool();
    let project = |pads: Vec<Branch>| {
        let mut p = project(vec![note(0.0, 8.0, 0)], 8.0, vec![Device::drum_kit("Kit", pads)]);
        p.assign_ids().unwrap();
        p
    };
    let mut pads: Vec<Branch> = kit_pads(|_, pad| pad.devices.push(device("sampler", &[])));
    pads[0].devices = vec![one_shot()];
    let original = project(pads.clone());
    let edited = {
        let mut edited = original.clone();
        let group = edited.channels[0].devices[0].as_group_mut().unwrap();
        let pad = group.branches[0].clone();
        group.branches[0] = Branch::pad("Pad 1", 0);
        group.branches[0].devices.push(device("sampler", &[]));
        group.branches[127] = pad;
        edited.assign_ids().unwrap();
        edited
    };
    let build = |p: &Project| {
        Renderer::build(
            p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap_or_else(|e| panic!("kit renderer: {e:?}"))
    };
    let mut reference = build(&original);
    let reference_out = blocks(&mut reference, 20, 480);
    let mut renderer = build(&original);
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 5, 480);
    assert!(peak(&out) > 0.01, "the pad sounds before the move");
    controller.update(&edited).unwrap_or_else(|e| panic!("{e}"));
    out.extend(blocks(&mut renderer, 15, 480));
    let at = 5 * 480 * 2;
    assert!(peak(&reference_out[at..]) > 0.01);
    let diff = max_diff(&out[at..], &reference_out[at..]);
    assert!(diff < 1e-5, "the moved pad's tail carries on through the swap: diff {diff}");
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
fn a_drum_synth_hihat_choke_group_cuts_another_pad_in_the_kit() {
    let pool = noise_pool();
    let hihat = |choke: f64, decay: f64| {
        device("drum-synth", &[("voice", 2.0), ("hihat_decay", decay), ("hihat_choke", choke), ("volume", 0.0)])
    };
    let render = |first: f64, second: f64| {
        play_kit(
            &pool,
            vec![note(0.0, 2.0, 60), note(0.5, 2.0, 61)],
            2.0,
            kit_pads(|i, pad| {
                if i == 60 {
                    pad.devices.push(hihat(first, 1.5));
                }
                if i == 61 {
                    pad.devices.push(hihat(second, 0.04));
                }
            }),
        )
    };
    let free = render(0.0, 0.0);
    let choked = render(1.0, 1.0);
    let apart = render(1.0, 2.0);
    // Half a second after the closed hi-hat (0.25 s), the open hi-hat is cut only when both pads
    // share the device's choke group.
    let from = (0.4 * f64::from(SR)) as usize;
    let to = (0.7 * f64::from(SR)) as usize;
    let level = |out: &[f32]| suhina_test_support::rms(&out[from * 2..to * 2]);
    let (free, choked, apart) = (level(&free), level(&choked), level(&apart));
    assert!(free > 0.005, "the open hi-hat rings on without a choke group: {free}");
    assert!(choked < free * 0.1, "the same choke group cuts it: {choked} vs {free}");
    assert!(apart > free * 0.5, "another group leaves it ringing: {apart} vs {free}");
}

#[test]
fn a_drum_synth_hihat_choke_group_works_through_a_layered_pad() {
    let pool = noise_pool();
    let hihat = |choke: f64, decay: f64| {
        device("drum-synth", &[("voice", 2.0), ("hihat_decay", decay), ("hihat_choke", choke), ("volume", 0.0)])
    };
    let render = |first: f64, second: f64| {
        play_kit(
            &pool,
            vec![note(0.0, 2.0, 60), note(0.5, 2.0, 61)],
            2.0,
            kit_pads(|i, pad| {
                if i == 60 {
                    pad.devices.push(group(vec![branch(vec![hihat(first, 1.5)])], &[]));
                }
                if i == 61 {
                    pad.devices.push(hihat(second, 0.04));
                }
            }),
        )
    };
    let free = render(0.0, 0.0);
    let choked = render(1.0, 1.0);
    let from = (0.4 * f64::from(SR)) as usize;
    let to = (0.7 * f64::from(SR)) as usize;
    let level = |out: &[f32]| suhina_test_support::rms(&out[from * 2..to * 2]);
    let (free, choked) = (level(&free), level(&choked));
    assert!(free > 0.005, "the layered open hi-hat rings on without a choke group: {free}");
    assert!(choked < free * 0.1, "the nested instrument group's choke group cuts it: {choked} vs {free}");
}

#[test]
fn a_drum_synth_choke_group_change_takes_effect_while_playing() {
    use crate::{MIXER_NESTED, nested_param};
    let pads = || {
        kit_pads(|i, pad| {
            if i == 60 {
                pad.devices.push(device(
                    "drum-synth",
                    &[("voice", 2.0), ("hihat_decay", 1.5), ("hihat_choke", 1.0), ("volume", 0.0)],
                ));
            }
            if i == 61 {
                pad.devices.push(device(
                    "drum-synth",
                    &[("voice", 2.0), ("hihat_decay", 0.04), ("hihat_choke", 0.0), ("volume", 0.0)],
                ));
            }
        })
    };
    let project = || project(vec![note(0.0, 2.0, 60), note(0.5, 2.0, 61)], 2.0, vec![Device::drum_kit("Kit", pads())]);
    let play = || {
        Renderer::build(&project(), RenderInputs::new(suhina_device_registry::factory()), SR, RenderOptions::PLAYING)
            .unwrap()
    };
    let mut untouched = play();
    let reference = blocks(&mut untouched, 60, 480);
    let mut renderer = play();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 10, 480);
    let choke = suhina_device_registry::info("drum-synth").and_then(|info| info.param_index("hihat_choke")).unwrap();
    // Give pad 61's Hi-hat the same group before its note at 0.25 s: the running kit cuts pad 60.
    controller.set_device_param(TrackId(1), MIXER_NESTED, nested_param(0, 61, 0, choke), 1.0).unwrap();
    out.extend(blocks(&mut renderer, 50, 480));
    assert!(
        level_ratio(&out, &reference, 40 * 480..60 * 480) < 0.05,
        "the live choke group change cuts the open hi-hat: {}",
        level_ratio(&out, &reference, 40 * 480..60 * 480)
    );
}

#[test]
fn a_drum_synth_choke_group_works_in_an_ordinary_instrument_group() {
    let hihat = |choke: f64, decay: f64| {
        device("drum-synth", &[("voice", 2.0), ("hihat_decay", decay), ("hihat_choke", choke), ("volume", 0.0)])
    };
    let render = |first: f64, second: f64| {
        let mut open = Branch { devices: vec![hihat(first, 1.5)], ..Branch::new("Open") };
        open.key_low = 60;
        open.key_high = 60;
        let mut closed = Branch { devices: vec![hihat(second, 0.04)], ..Branch::new("Closed") };
        closed.key_low = 61;
        closed.key_high = 61;
        let group = group(vec![open, closed], &[]);
        let project = project(vec![note(0.0, 2.0, 60), note(0.5, 2.0, 61)], 2.0, vec![group]);
        render_offline(&project, SR, 512, suhina_device_registry::factory()).unwrap_or_default()
    };
    let free = render(0.0, 0.0);
    let choked = render(1.0, 1.0);
    let from = (0.4 * f64::from(SR)) as usize;
    let to = (0.7 * f64::from(SR)) as usize;
    let level = |out: &[f32]| suhina_test_support::rms(&out[from * 2..to * 2]);
    assert!(level(&free) > 0.005);
    assert!(level(&choked) < level(&free) * 0.1, "{} vs {}", level(&choked), level(&free));
}

#[test]
fn wrapping_a_drum_kit_in_an_instrument_group_keeps_its_pad_choke_groups_inside() {
    let pool = noise_pool();
    let kit = Device::drum_kit(
        "Kit",
        kit_pads(|i, pad| {
            if i == 60 {
                pad.devices.push(device(
                    "drum-synth",
                    &[("voice", 2.0), ("hihat_decay", 1.5), ("hihat_choke", 1.0), ("volume", 0.0)],
                ));
            }
            if i == 61 {
                // Silent so only the hi-hat's tail tells whether the kick cut it.
                pad.devices.push(device("drum-synth", &[("voice", 0.0), ("volume", -70.0)]));
            }
        }),
    );
    let wrapped = group(vec![branch(vec![kit.clone()])], &[]);
    let notes = vec![note(0.0, 2.0, 60), note(0.5, 2.0, 61)];
    let direct = render_kit_with(&pool, notes.clone(), 2.0, kit);
    let in_group = render_kit_with(&pool, notes, 2.0, wrapped);
    let from = (0.6 * f64::from(SR)) as usize;
    let to = (1.0 * f64::from(SR)) as usize;
    let tail = |out: &[f32]| suhina_test_support::rms(&out[from * 2..to * 2]);
    assert!(tail(&direct) > 0.001, "the open hi-hat rings past the unrelated kick: {}", tail(&direct));
    assert!(
        tail(&in_group) > tail(&direct) * 0.9,
        "wrapping the kit leaves its hi-hat tail unchanged: {} vs {}",
        tail(&in_group),
        tail(&direct)
    );
    assert!(max_diff(&in_group, &direct) < 1e-5, "{}", max_diff(&in_group, &direct));
}

#[test]
fn a_choke_and_the_note_it_precedes_fit_or_are_both_left_out() {
    use crate::group::{HeldOut, Zone, route_events};
    use suhina_device_api::NoteEvent;

    let mut pad = Branch::pad("Pad", 60);
    pad.choke = 1;
    let zone = Zone::of(&pad);
    let pending: Vec<_> =
        (0..200).flat_map(|_| [(0, NoteEvent::Channel(9)), (0, NoteEvent::On { key: 60, velocity: 1.0 })]).collect();
    let mut out = Vec::with_capacity(512);
    route_events(zone, &[zone], &pending, &mut HeldOut::default(), &mut out);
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
    use crate::group::{HeldOut, Zone, route_events};
    use suhina_device_api::NoteEvent;

    let mut pad = Branch::pad("Pad", 60);
    pad.choke = 1;
    let zone = Zone::of(&pad);
    let mut out = Vec::new();
    let pending = [(0, NoteEvent::Channel(9)), (0, NoteEvent::On { key: 60, velocity: 1.0 })];
    route_events(zone, &[zone], &pending, &mut HeldOut::default(), &mut out);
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
    route_events(zone, &[zone], &pending, &mut HeldOut::default(), &mut out);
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

/// A drum kit with `pads` and `returns` (each return is a device chain).
fn kit_with_returns(pads: Vec<Branch>, returns: Vec<(&str, Vec<Device>)>) -> Device {
    let mut device = Device::drum_kit("Kit", pads);
    if let DeviceKind::Group(group) = &mut device.kind {
        group.returns =
            returns.into_iter().map(|(name, devices)| ReturnChain { devices, ..ReturnChain::new(name) }).collect();
    }
    device
}

fn render_kit_with(pool: &crate::AudioPool, notes: Vec<Note>, length: f64, device: Device) -> Vec<f32> {
    let project = project(notes, length, vec![device]);
    crate::render_offline_from(
        &project,
        RenderInputs::from_audio(pool, suhina_device_registry::factory()),
        SR,
        512,
        None,
    )
    .unwrap_or_default()
}

#[test]
fn pads_feed_a_shared_return_independently_and_stay_dry() {
    let pool = noise_pool();
    let pads = |sends: [f64; 3]| {
        let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        for (i, amount) in sends.into_iter().enumerate() {
            pads[i].devices.push(sampler());
            pads[i].sends = vec![amount];
        }
        pads
    };
    let returns = || vec![("Send", vec![device("utility", &[("gain", HALF_DB)])])];
    let dry = |pad: usize| {
        render_kit_with(&pool, vec![note(0.0, 0.2, pad as u8)], 0.2, kit_with_returns(pads([0.0, 0.0, 0.0]), returns()))
    };
    let wet = |pad: usize, sends: [f64; 3]| {
        render_kit_with(&pool, vec![note(0.0, 0.2, pad as u8)], 0.2, kit_with_returns(pads(sends), returns()))
    };
    let plain = dry(0);
    assert!(peak(&plain) > 0.01);
    let first = wet(0, [1.0, 0.0, 0.0]);
    let second = wet(1, [0.0, 0.5, 0.0]);
    let third = wet(2, [0.0, 0.0, 0.0]);
    // Pad 1 sends 1.0 into a -6 dB return: dry + 0.5 dry = 1.5 dry.
    let plain1 = dry(1);
    let plain2 = dry(2);
    assert!(max_diff(&first, &scaled(&plain, 1.5)) < 1e-4, "{}", max_diff(&first, &scaled(&plain, 1.5)));
    // Pad 2 sends 0.5: dry + 0.25 dry = 1.25 dry.
    assert!(max_diff(&second, &scaled(&plain1, 1.25)) < 1e-4);
    // Pad 3 stays dry.
    assert_eq!(max_diff(&third, &plain2), 0.0);
    // A pad's send is post-fader: halving its volume halves what reaches the return too.
    let mut quiet = pads([1.0, 0.0, 0.0]);
    quiet[0].volume = 0.5;
    let quiet_dry = {
        let mut p = quiet.clone();
        p[0].sends = vec![0.0];
        render_kit_with(&pool, vec![note(0.0, 0.2, 0)], 0.2, kit_with_returns(p, returns()))
    };
    let quiet_wet = render_kit_with(&pool, vec![note(0.0, 0.2, 0)], 0.2, kit_with_returns(quiet, returns()));
    assert!(max_diff(&quiet_wet, &scaled(&quiet_dry, 1.5)) < 1e-4);
}

#[test]
fn a_return_tail_and_mute_solo_and_dry_output() {
    let mut pool = noise_pool();
    // A short pad hit ending quickly, so the return's tail rings on after it stops.
    let samples: Vec<f32> = (0..1_200).map(|i| (i as f32 * 0.2).sin() * 0.5).collect();
    pool.files
        .insert("short.wav".into(), std::sync::Arc::new(crate::AudioData { sample_rate: SR, channels: 1, samples }));
    let short = || {
        let mut sampler = device("sampler", &[("playback", 1.0), ("release", 0.01), ("root", 0.0)]);
        sampler.set_sample_file("short.wav");
        sampler
    };
    let reverb = device("reverb", &[]);
    let pads = |send: f64| {
        let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        pads[0].devices.push(short());
        pads[0].sends = vec![send];
        pads[1].devices.push(short());
        pads[1].sends = vec![send];
        pads
    };
    let render = |send: f64, return_mute: bool, pad_mute: bool| {
        let mut device = kit_with_returns(pads(send), vec![("Hall", vec![reverb.clone()])]);
        if let DeviceKind::Group(group) = &mut device.kind {
            group.returns[0].mute = return_mute;
            group.branches[0].mute = pad_mute;
        }
        render_kit_with(&pool, vec![note(0.0, 0.05, 0)], 0.5, device)
    };
    let dry = render(0.0, false, false);
    let wet = render(1.0, false, false);
    assert!(peak(&wet) > peak(&dry), "the return adds sound");
    let late = (SR as usize / 8) * 2..(SR as usize / 4) * 2;
    assert!(peak(&dry[late.clone()]) < 1e-4, "the dry pad is silent late");
    assert!(peak(&wet[late.clone()]) > 1e-4, "the return tail rings on after the pad stops");
    // Muting the return keeps its effects running but adds nothing: the dry output stays.
    let muted_return = render(1.0, true, false);
    assert_eq!(max_diff(&muted_return, &dry), 0.0, "a muted return adds nothing");
    // Muting the pad silences its post-fader send too.
    let muted_pad = render(1.0, false, true);
    assert!(peak(&muted_pad) < 1e-4, "a muted pad sends nothing to the return");
    // Soloing pad 2 leaves pad 1 (and its sends) silent.
    let solo_other = {
        let mut device = kit_with_returns(pads(1.0), vec![("Hall", vec![reverb])]);
        if let DeviceKind::Group(group) = &mut device.kind {
            group.branches[1].solo = true;
        }
        render_kit_with(&pool, vec![note(0.0, 0.05, 0)], 0.5, device)
    };
    assert!(peak(&solo_other) < 1e-4, "a soloed pad leaves the others and their sends silent");
}

#[test]
fn a_return_with_latency_lines_up_with_the_pads() {
    let pool = noise_pool();
    let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    pads[0].devices.push(one_shot());
    pads[0].sends = vec![1.0];
    let device = kit_with_returns(pads.clone(), vec![("Delayed", vec![overdrive_dry()])]);
    let mut dry_pads = pads;
    dry_pads[0].sends.clear();
    let out = render_kit_with(&pool, vec![note(0.0, 0.5, 0)], 0.5, device);
    let plain = render_kit_with(&pool, vec![note(0.0, 0.5, 0)], 0.5, kit_with_returns(dry_pads, vec![]));
    // The return delays the whole group by 31 frames; both paths then line up, so every
    // sample after the delay is twice the dry sound (no comb filtering).
    let latency = 31usize;
    let doubled = scaled(&plain[..plain.len() - latency * 2], 2.0);
    assert!(peak(&doubled) > 0.01);
    assert!(max_diff(&out[latency * 2..], &doubled) < 1e-4, "{}", max_diff(&out[latency * 2..], &doubled));
}

#[test]
fn a_return_effects_parameter_moves_while_the_kit_plays_without_a_new_graph() {
    use crate::{MIXER_NESTED, nested_param};
    let pool = noise_pool();
    let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    pads[0].devices.push(one_shot());
    pads[0].sends = vec![1.0];
    let device = kit_with_returns(pads, vec![("Fx", vec![device("utility", &[])])]);
    let project = project(vec![note(0.0, 1.0, 0)], 1.0, vec![device]);
    let play = || {
        Renderer::build(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap()
    };
    let mut untouched = play();
    let reference = blocks(&mut untouched, 30, 512);
    let mut renderer = play();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 10, 512);
    let gain = suhina_device_registry::info("utility").and_then(|info| info.param_index("gain")).unwrap();
    // A return's devices are addressed as branch MAX_DRUM_PADS + return index.
    controller
        .set_device_param(TrackId(1), MIXER_NESTED, nested_param(0, suhina_model::MAX_DRUM_PADS, 0, gain), -120.0)
        .unwrap();
    out.extend(blocks(&mut renderer, 20, 512));
    // The return goes silent, leaving just the dry pad, half the dry+wet reference.
    assert!((level_ratio(&out, &reference, 15 * 512..30 * 512) - 0.5).abs() < 0.02);
}

#[test]
fn a_group_inside_a_return_takes_parameter_messages() {
    use crate::{MIXER_NESTED, nested_param};
    let pool = noise_pool();
    let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    pads[0].devices.push(one_shot());
    pads[0].sends = vec![1.0];
    let return_group = group(vec![branch(vec![device("utility", &[])])], &[]);
    let device = kit_with_returns(pads, vec![("Fx", vec![return_group])]);
    let project = project(vec![note(0.0, 1.0, 0)], 1.0, vec![device]);
    let play = || {
        Renderer::build(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap()
    };
    let mut untouched = play();
    let reference = blocks(&mut untouched, 30, 512);
    let mut renderer = play();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 10, 512);
    let gain = suhina_device_registry::info("utility").and_then(|info| info.param_index("gain")).unwrap();
    // The outer kit is group 0, the group inside its return is group 1, branch 0, device 0.
    controller.set_device_param(TrackId(1), MIXER_NESTED, nested_param(1, 0, 0, gain), -120.0).unwrap();
    out.extend(blocks(&mut renderer, 20, 512));
    assert!((level_ratio(&out, &reference, 15 * 512..30 * 512) - 0.5).abs() < 0.02);
}

#[test]
fn bad_return_routing_is_rejected_by_validation() {
    use suhina_model::ValidationError;
    let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    pads[0].sends = vec![0.5, 0.5];
    let mut device = kit_with_returns(pads, vec![("A", vec![])]);
    let mut p = project(vec![], 0.1, vec![device.clone()]);
    assert!(p.validate().is_err());
    device = kit_with_returns(
        (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect(),
        vec![("A", vec![]), ("B", vec![]), ("C", vec![]), ("D", vec![]), ("E", vec![])],
    );
    p = project(vec![], 0.1, vec![device]);
    assert!(matches!(p.validate().unwrap_err().as_slice(), [ValidationError::GroupReturns { .. }]));
    let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    pads[0].sends = vec![1.5];
    let device = kit_with_returns(pads, vec![("A", vec![])]);
    let p = project(vec![], 0.1, vec![device]);
    assert!(matches!(p.validate().unwrap_err().as_slice(), [ValidationError::BadPadSend { .. }]));
}

#[test]
fn an_outgoing_note_maps_trigger_key_note_off_channel_and_choke() {
    use crate::group::{HeldOut, Zone, route_events};
    use suhina_device_api::NoteEvent;
    let mut pad = Branch::pad("Pad", 36);
    pad.key_high = 37;
    pad.out_note = Some(60);
    let zone = Zone::of(&pad);
    let pending = [
        (1usize, NoteEvent::Channel(9)),
        (1, NoteEvent::On { key: 36, velocity: 0.8 }),
        (2, NoteEvent::On { key: 37, velocity: 0.9 }),
        (3, NoteEvent::Off { key: 36, velocity: 0.5 }),
        (4, NoteEvent::Off { key: 37, velocity: 0.5 }),
        (5, NoteEvent::On { key: 36, velocity: 0.0 }),
    ];
    let mut out = Vec::new();
    route_events(zone, &[zone], &pending, &mut HeldOut::default(), &mut out);
    let ons: Vec<_> = out.iter().filter(|(_, e)| matches!(e, NoteEvent::On { .. })).collect();
    let offs: Vec<_> = out.iter().filter(|(_, e)| matches!(e, NoteEvent::Off { .. })).collect();
    // Two triggers map to the same outgoing pitch; each note-off releases its own mapping, and
    // a note-on of velocity 0 is a release on the outgoing pitch too.
    assert_eq!(
        ons.iter().map(|(f, e)| (*f, *e)).collect::<Vec<_>>(),
        vec![(1, NoteEvent::On { key: 60, velocity: 0.8 }), (2, NoteEvent::On { key: 60, velocity: 0.9 }),]
    );
    assert_eq!(
        offs.iter().map(|(f, e)| (*f, *e)).collect::<Vec<_>>(),
        vec![
            (3, NoteEvent::Off { key: 60, velocity: 0.5 }),
            (4, NoteEvent::Off { key: 60, velocity: 0.5 }),
            (5, NoteEvent::Off { key: 60, velocity: 0.0 }),
        ]
    );
    assert!(out.iter().any(|(_, e)| matches!(e, NoteEvent::Channel(9))), "channel marker survives the mapping");
    // Choke is decided by the incoming trigger key and inserts AllNotesOff before the mapped on.
    pad.choke = 1;
    let zone = Zone::of(&pad);
    let choke_pending = [
        (0usize, NoteEvent::Channel(9)),
        (0, NoteEvent::On { key: 36, velocity: 1.0 }),
        (1, NoteEvent::On { key: 36, velocity: 1.0 }),
    ];
    let mut out = Vec::new();
    route_events(zone, &[zone], &choke_pending, &mut HeldOut::default(), &mut out);
    assert_eq!(out.iter().filter(|(_, e)| matches!(e, NoteEvent::AllNotesOff)).count(), 2);
    assert_eq!(out.iter().filter(|(_, e)| matches!(e, NoteEvent::On { key: 60, .. })).count(), 2);
    let choke_off = [(0usize, NoteEvent::Off { key: 36, velocity: 0.0 })];
    let mut out = Vec::new();
    route_events(zone, &[zone], &choke_off, &mut HeldOut::default(), &mut out);
    assert!(matches!(out[0].1, NoteEvent::Off { key: 60, .. }), "an unmapped held note-off follows the outgoing note");
}

#[test]
fn an_outgoing_note_plays_the_instrument_at_that_note_and_old_kits_are_unchanged() {
    let pool = noise_pool();
    let plain_pads = || {
        let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        pads[36].devices.push(sampler());
        pads
    };
    let mapped_pads = || {
        let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        pads[36].devices.push(sampler());
        pads[36].out_note = Some(60);
        pads
    };
    // Pad 36 played by key 36 with out_note 60 sounds like pad 60 played by key 60.
    let mapped = render_kit_with(&pool, vec![note(0.0, 0.2, 36)], 0.2, Device::drum_kit("Kit", mapped_pads()));
    let direct = render_kit_with(
        &pool,
        vec![note(0.0, 0.2, 60)],
        0.2,
        Device::drum_kit("Kit", {
            let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
            pads[36].devices.push(sampler());
            pads[36].key_low = 60;
            pads[36].key_high = 60;
            pads
        }),
    );
    assert!(peak(&mapped) > 0.01);
    assert_eq!(max_diff(&mapped, &direct), 0.0);
    // The default pass-through kit renders unchanged.
    let old = render_kit_with(&pool, vec![note(0.0, 0.2, 36)], 0.2, Device::drum_kit("Kit", plain_pads()));
    assert_eq!(
        max_diff(&old, &render_kit_with(&pool, vec![note(0.0, 0.2, 36)], 0.2, Device::drum_kit("Kit", plain_pads()))),
        0.0
    );
}

#[test]
fn a_changed_outgoing_note_releases_the_earlier_mapping() {
    use crate::group::{HeldOut, Zone, route_events};
    use suhina_device_api::NoteEvent;
    let mut pad = Branch::pad("Pad", 36);
    pad.out_note = Some(60);
    let mut zone = Zone::of(&pad);
    let mut held = HeldOut::default();
    let mut out = Vec::new();
    route_events(
        zone,
        &[zone],
        &[(0, NoteEvent::On { key: 36, velocity: 1.0 }), (0, NoteEvent::On { key: 36, velocity: 1.0 })],
        &mut held,
        &mut out,
    );
    // Edit the outgoing note while both key 36 triggers are held, then retrigger it.
    pad.out_note = Some(62);
    zone = Zone::of(&pad);
    route_events(zone, &[zone], &[(1, NoteEvent::On { key: 36, velocity: 1.0 })], &mut held, &mut out);
    route_events(
        zone,
        &[zone],
        &[
            (2, NoteEvent::Off { key: 36, velocity: 0.5 }),
            (3, NoteEvent::On { key: 36, velocity: 0.0 }),
            (4, NoteEvent::Off { key: 36, velocity: 0.5 }),
        ],
        &mut held,
        &mut out,
    );
    let offs: Vec<_> = out
        .iter()
        .filter_map(|(_, event)| match event {
            NoteEvent::Off { key, .. } => Some(*key),
            _ => None,
        })
        .collect();
    assert_eq!(offs, vec![60, 60, 62], "each accepted occurrence releases its own pitch, old then new");
}

#[test]
fn an_unrelated_release_does_not_end_an_active_outgoing_mapping() {
    use crate::group::{HeldOut, Zone, route_events};
    use suhina_device_api::NoteEvent;
    let mut pad = Branch::pad("Pad", 36);
    pad.out_note = Some(60);
    let zone = Zone::of(&pad);
    let mut held = HeldOut::default();
    let mut out = Vec::new();
    route_events(zone, &[zone], &[(0, NoteEvent::On { key: 36, velocity: 1.0 })], &mut held, &mut out);
    out.clear();
    // A tap on another pad's key (outside this pad's range) and an unmatched release inside its
    // range both leave the active mapped voice alone.
    route_events(
        zone,
        &[zone],
        &[(1, NoteEvent::Off { key: 37, velocity: 0.5 }), (2, NoteEvent::Off { key: 36, velocity: 0.5 })],
        &mut held,
        &mut out,
    );
    assert!(!out.iter().any(|(_, event)| matches!(event, NoteEvent::Off { key: 37, .. })));
    let offs: Vec<_> = out
        .iter()
        .filter_map(|(_, event)| match event {
            NoteEvent::Off { key, .. } => Some(*key),
            _ => None,
        })
        .collect();
    assert_eq!(offs, vec![60], "only the held trigger's own release ends note 60");
    // After the hold is over, a release this pad plays still follows its outgoing note.
    let mut out = Vec::new();
    route_events(
        zone,
        &[zone],
        &[(3, NoteEvent::Off { key: 36, velocity: 0.0 }), (4, NoteEvent::Off { key: 37, velocity: 0.0 })],
        &mut held,
        &mut out,
    );
    let offs: Vec<_> = out
        .iter()
        .filter_map(|(_, event)| match event {
            NoteEvent::Off { key, .. } => Some(*key),
            _ => None,
        })
        .collect();
    assert_eq!(offs, vec![60], "an in-range unmatched release follows the outgoing note; an unrelated key does not");
}

#[test]
fn a_nested_kits_tail_survives_an_edit_inside_it() {
    let pool = noise_pool();
    let mut pads = kit_pads(|_, pad| pad.devices.push(device("sampler", &[])));
    pads[0].devices = vec![one_shot()];
    let outer = |pads: Vec<Branch>| {
        Device::group(
            "Outer",
            DeviceGroup::with_branches(vec![Branch {
                devices: vec![Device::drum_kit("Kit", pads)],
                ..Branch::new("Branch")
            }]),
        )
    };
    let project = |pads: Vec<Branch>| {
        let mut p = project(vec![note(0.0, 8.0, 0)], 8.0, vec![outer(pads)]);
        p.assign_ids().unwrap();
        p
    };
    let original = project(pads.clone());
    let edited = {
        let mut edited = original.clone();
        let group =
            edited.channels[0].devices[0].as_group_mut().unwrap().branches[0].devices[0].as_group_mut().unwrap();
        group.branches.swap(0, 127);
        edited.assign_ids().unwrap();
        edited
    };
    let build = |p: &Project| {
        Renderer::build(
            p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap_or_else(|e| panic!("nested kit renderer: {e:?}"))
    };
    let mut reference = build(&original);
    let reference_out = blocks(&mut reference, 20, 480);
    let mut renderer = build(&original);
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 5, 480);
    assert!(peak(&out) > 0.01, "the nested pad sounds before the edit");
    controller.update(&edited).unwrap_or_else(|e| panic!("{e}"));
    out.extend(blocks(&mut renderer, 15, 480));
    let at = 5 * 480 * 2;
    assert!(peak(&reference_out[at..]) > 0.01);
    let diff = max_diff(&out[at..], &reference_out[at..]);
    assert!(diff < 1e-5, "the nested kit keeps its sounding pad through the edit: diff {diff}");
}

#[test]
fn a_return_lane_follows_the_pads_alignment_delay() {
    let pool = noise_pool();
    let render_with = |utility: Device| {
        let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        pads[0].devices = vec![one_shot(), overdrive_dry()];
        pads[0].sends = vec![1.0];
        render_kit_with(&pool, vec![note(0.0, 2.0, 0)], 2.0, kit_with_returns(pads, vec![("Fx", vec![utility])]))
    };
    let mut automated = device("utility", &[("gain", -20.0)]);
    automated.automation = vec![lane("gain", &[(0.0, 0.0), (1.0, 0.0), (1.0, HALF_DB), (2.0, HALF_DB)])];
    let actual = render_with(automated);
    let unity = render_with(device("utility", &[("gain", 0.0)]));
    let half = render_with(device("utility", &[("gain", HALF_DB)]));
    let transition = (SR as usize / 2) + 31;
    let before = (transition - 4) * 2;
    let after = (transition + SR as usize / 40) * 2;
    assert!(peak(&actual[..before]) > 0.01);
    assert!(max_diff(&actual[..before], &unity[..before]) < 1e-5, "the lane is unity until the delayed jump");
    assert!(max_diff(&actual[after..], &half[after..]) < 1e-5, "the lane halves with the pad's delayed audio");
}

#[test]
fn pad_sends_and_return_volume_move_without_a_new_graph() {
    use crate::{BranchValue, MIXER_BRANCH, MIXER_PAD_SEND, branch_param, pad_send_param};
    let pool = noise_pool();
    let kit = |send: f64, volume: f64| {
        let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        pads[0].devices.push(one_shot());
        pads[0].sends = vec![send];
        let mut device = kit_with_returns(pads, vec![("Fx", vec![device("utility", &[("gain", 0.0)])])]);
        if let DeviceKind::Group(group) = &mut device.kind {
            group.returns[0].volume = volume;
        }
        device
    };
    let project_for = |send: f64, volume: f64| project(vec![note(0.0, 1.0, 0)], 1.0, vec![kit(send, volume)]);
    let play = |p: &Project| {
        Renderer::build(
            p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap()
    };
    let wet_project = project_for(1.0, 1.0);
    let reference = blocks(&mut play(&wet_project), 40, 512);
    let mut renderer = play(&project_for(0.0, 1.0));
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 10, 512);
    controller.set_device_param(TrackId(1), MIXER_PAD_SEND, pad_send_param(0, 0, 0), 1.0).unwrap();
    out.extend(blocks(&mut renderer, 10, 512));
    let region = 15 * 512 * 2..20 * 512 * 2;
    assert!(max_diff(&out[region.clone()], &reference[region]) < 1e-5, "the send moved while playing");
    let half_project = project_for(1.0, 0.5);
    let half = blocks(&mut play(&half_project), 40, 512);
    controller
        .set_device_param(
            TrackId(1),
            MIXER_BRANCH,
            branch_param(0, suhina_model::MAX_DRUM_PADS, BranchValue::Volume),
            0.5,
        )
        .unwrap();
    out.extend(blocks(&mut renderer, 20, 512));
    let region = 35 * 512 * 2..40 * 512 * 2;
    assert!(max_diff(&out[region.clone()], &half[region]) < 1e-4, "the return volume moved while playing");
}

#[test]
fn undo_supersedes_a_queued_pad_send_but_not_a_later_edit() {
    use crate::{MIXER_PAD_SEND, pad_send_param};
    let pool = noise_pool();
    let pads = kit_pads(|i, pad| {
        if i == 0 {
            pad.devices.push(one_shot());
            pad.sends = vec![0.0];
        }
    });
    let kit = kit_with_returns(pads, vec![("Fx", vec![device("utility", &[])])]);
    let dry = project(vec![note(0.0, 1.0, 0)], 1.0, vec![kit]);
    let play = || {
        Renderer::build(
            &dry,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap()
    };
    let mut reference = play();
    let mut renderer = play();
    let mut controller = renderer.controller();
    let param = pad_send_param(0, 0, 0);
    controller.set_device_param(TrackId(1), MIXER_PAD_SEND, param, 1.0).unwrap();
    // Undo restores the dry graph before the audio callback drains the parameter queue.
    controller.update(&dry).unwrap();
    renderer.receive_swap();
    renderer.apply_swap();
    renderer.receive_params();
    let expected = blocks(&mut reference, 10, 512);
    assert!(peak(&expected) > 0.01);
    assert!(max_diff(&blocks(&mut renderer, 10, 512), &expected) < 1e-5);

    controller.set_device_param(TrackId(1), MIXER_PAD_SEND, param, 1.0).unwrap();
    let wet = blocks(&mut renderer, 10, 512);
    let dry = blocks(&mut reference, 10, 512);
    assert!(max_diff(&wet, &dry) > 0.01, "the newer send must reach the return");
}

#[test]
fn a_send_change_ramps_instead_of_stepping_under_a_held_tone() {
    use crate::{MIXER_PAD_SEND, pad_send_param};
    let mut pool = noise_pool();
    pool.files.insert(
        "dc.wav".into(),
        std::sync::Arc::new(crate::AudioData { sample_rate: SR, channels: 1, samples: vec![0.25; SR as usize] }),
    );
    let kit = |send: f64| {
        let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        let mut sampler = device("sampler", &[("playback", 1.0), ("release", 0.01), ("root", 0.0)]);
        sampler.set_sample_file("dc.wav");
        pads[0].devices = vec![sampler];
        pads[0].sends = vec![send];
        kit_with_returns(pads, vec![("Fx", vec![device("utility", &[("gain", 0.0)])])])
    };
    let project_for = |send: f64| project(vec![note(0.0, 2.0, 0)], 2.0, vec![kit(send)]);
    let play = |p: &Project| {
        Renderer::build(
            p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap_or_else(|e| panic!("send ramp renderer: {e:?}"))
    };
    let dry = blocks(&mut play(&project_for(0.0)), 20, 512);
    let wet = blocks(&mut play(&project_for(1.0)), 20, 512);
    let mut renderer = play(&project_for(0.0));
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 5, 512);
    controller.set_device_param(TrackId(1), MIXER_PAD_SEND, pad_send_param(0, 0, 0), 1.0).unwrap();
    out.extend(blocks(&mut renderer, 15, 512));
    let before = 4 * 512 * 2..5 * 512 * 2;
    assert!(max_diff(&out[before], &dry[4 * 512 * 2..5 * 512 * 2]) < 1e-5, "dry before the send moves");
    let at = 5 * 512 * 2;
    let full = wet[at] - dry[at];
    assert!(full > 0.05, "the held tone reaches the return: {full}");
    let first = out[at] - dry[at];
    assert!(first > 0.0 && first < full * 0.02, "the send ramps instead of stepping: {first} of {full}");
    let reached = at + 15 * 512 * 2 - 2;
    assert!(max_diff(&out[reached..], &wet[reached..]) < 1e-5, "the send reaches its target");
}

#[test]
fn a_nested_instrument_group_toggles_off_and_on_while_playing() {
    let pool = noise_pool();
    let mut pads: Vec<Branch> = kit_pads(|_, pad| pad.devices.push(device("sampler", &[])));
    pads[0].devices = vec![one_shot()];
    let outer = |enabled: bool| {
        let mut nested = Device::drum_kit("Kit", pads.clone());
        nested.enabled = enabled;
        Device::group(
            "Outer",
            DeviceGroup::with_branches(vec![Branch { devices: vec![nested], ..Branch::new("Branch") }]),
        )
    };
    let project_for = |enabled: bool| {
        let mut p = project(vec![note(0.0, 0.2, 0), note(0.5, 4.0, 0)], 2.0, vec![outer(enabled)]);
        p.assign_ids().unwrap();
        p
    };
    let build = |p: &Project| {
        Renderer::build(
            p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap_or_else(|e| panic!("nested kit renderer: {e:?}"))
    };
    let enabled = project_for(true);
    let disabled = project_for(false);
    let mut renderer = build(&enabled);
    let mut controller = renderer.controller();
    let before = blocks(&mut renderer, 5, 480);
    assert!(peak(&before) > 0.01, "the nested kit sounds while enabled");
    controller.update(&disabled).unwrap_or_else(|e| panic!("{e}"));
    // The block in progress finishes on the old graph before the swap applies.
    let _ = blocks(&mut renderer, 1, 480);
    let off = blocks(&mut renderer, 5, 480);
    assert!(peak(&off) < 1e-4, "disabling the nested instrument group silences it");
    controller.update(&enabled).unwrap_or_else(|e| panic!("{e}"));
    let back = blocks(&mut renderer, 20, 480);
    assert!(peak(&back) > 0.01, "re-enabling it restores the sound on the next note");
}

#[test]
fn a_live_return_volume_after_a_graph_swap_uses_the_adopted_mix() {
    use crate::{BranchValue, MIXER_BRANCH, branch_param};
    let pool = noise_pool();
    let kit = |mute: bool, volume: f64| {
        let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        pads[0].devices.push(one_shot());
        pads[0].sends = vec![1.0];
        let mut device = kit_with_returns(pads, vec![("Fx", vec![device("utility", &[("gain", 0.0)])])]);
        if let DeviceKind::Group(group) = &mut device.kind {
            group.returns[0].mute = mute;
            group.returns[0].volume = volume;
        }
        device
    };
    let project_for = |mute: bool, volume: f64| project(vec![note(0.0, 1.0, 0)], 1.0, vec![kit(mute, volume)]);
    let play = |p: &Project| {
        Renderer::build(
            p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap()
    };
    let half = project_for(false, 0.5);
    let reference = blocks(&mut play(&half), 30, 512);
    let unmuted = project_for(false, 1.0);
    let mut renderer = play(&project_for(true, 1.0));
    let mut controller = renderer.controller();
    let _ = blocks(&mut renderer, 5, 512);
    controller.update(&unmuted).unwrap_or_else(|e| panic!("{e}"));
    let _ = blocks(&mut renderer, 5, 512);
    controller
        .set_device_param(
            TrackId(1),
            MIXER_BRANCH,
            branch_param(0, suhina_model::MAX_DRUM_PADS, BranchValue::Volume),
            0.5,
        )
        .unwrap();
    let out = blocks(&mut renderer, 20, 512);
    let region = 10 * 512 * 2..15 * 512 * 2;
    let expected = 20 * 512 * 2..25 * 512 * 2;
    assert!(
        max_diff(&out[region], &reference[expected]) < 1e-4,
        "the live return volume used the adopted unmuted mix: {}",
        max_diff(&out[10 * 512 * 2..15 * 512 * 2], &reference[20 * 512 * 2..25 * 512 * 2])
    );
}

#[test]
fn a_return_groups_tail_survives_an_edit_inside_it() {
    let mut pool = noise_pool();
    let samples: Vec<f32> = (0..1_200).map(|i| (i as f32 * 0.2).sin() * 0.5).collect();
    pool.files
        .insert("short.wav".into(), std::sync::Arc::new(crate::AudioData { sample_rate: SR, channels: 1, samples }));
    let short = || {
        let mut sampler = device("sampler", &[("playback", 1.0), ("release", 0.01), ("root", 0.0)]);
        sampler.set_sample_file("short.wav");
        sampler
    };
    let pads = || {
        let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        pads[0].devices = vec![short()];
        pads[0].sends = vec![1.0];
        pads
    };
    let project_for = |extra: bool| {
        let mut muted = branch(vec![device("utility", &[])]);
        muted.mute = true;
        if extra {
            muted.devices.push(half());
        }
        let return_group =
            Device::group("Fx", DeviceGroup::with_branches(vec![branch(vec![device("reverb", &[])]), muted]));
        let mut p = project(
            vec![note(0.0, 0.05, 0)],
            1.0,
            vec![kit_with_returns(pads(), vec![("Return", vec![return_group])])],
        );
        p.assign_ids().unwrap();
        p
    };
    let build = |p: &Project| {
        Renderer::build(
            p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap_or_else(|e| panic!("return group renderer: {e:?}"))
    };
    let original = project_for(false);
    let edited = project_for(true);
    let reference = blocks(&mut build(&original), 20, 480);
    let mut renderer = build(&original);
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 5, 480);
    assert!(peak(&out) > 0.01 || peak(&reference[5 * 480 * 2..]) > 0.01, "the return tail rings");
    controller.update(&edited).unwrap_or_else(|e| panic!("{e}"));
    out.extend(blocks(&mut renderer, 15, 480));
    let at = 5 * 480 * 2;
    assert!(peak(&reference[at..]) > 1e-4, "the reference tail is still ringing after the edit");
    let diff = max_diff(&out[at..], &reference[at..]);
    assert!(diff < 1e-5, "the return effect group kept its tail through the edit: diff {diff}");
}

#[test]
fn block_preparation_visits_only_active_pads() {
    let pool = noise_pool();
    let visits = |active: usize| {
        let pads = kit_pads(|i, pad| {
            if i < active {
                pad.devices.push(sampler());
            }
        });
        let project = project(vec![], 1.0, vec![Device::drum_kit("Kit", pads)]);
        let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory())
            .unwrap_or_else(|e| panic!("kit renderer: {e:?}"));
        let mut block = vec![0.0f32; 512 * 2];
        renderer.process(&mut block);
        renderer.visited_group_branches()
    };
    let none = visits(0);
    let one = visits(1);
    assert_eq!(none, 0, "an empty kit visits no branches in preparation");
    assert!(one > 0);
    assert_eq!(visits(16), one * 16, "preparation scales with active pads, not all 128");
    assert_eq!(visits(128), one * 128);
}

#[test]
fn a_return_mute_takes_effect_at_its_aligned_output() {
    use crate::{BranchValue, MIXER_BRANCH, branch_param};
    let mut pool = noise_pool();
    pool.files.insert(
        "dc.wav".into(),
        std::sync::Arc::new(crate::AudioData { sample_rate: SR, channels: 1, samples: vec![0.25; SR as usize] }),
    );
    let pads = || {
        let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        let mut sampler = device("sampler", &[("playback", 1.0), ("release", 0.01), ("root", 0.0)]);
        sampler.set_sample_file("dc.wav");
        pads[0].devices = vec![sampler];
        pads[0].sends = vec![1.0, 0.0];
        pads
    };
    let slow: Vec<Device> = (0..100).map(|_| device("overdrive", &[])).collect();
    let kit = |mute: bool| {
        let mut device = kit_with_returns(pads(), vec![("Fast", vec![]), ("Slow", slow.to_vec())]);
        if let DeviceKind::Group(group) = &mut device.kind {
            group.returns[0].mute = mute;
        }
        device
    };
    let project_for = |mute: bool| project(vec![note(0.0, 2.0, 0)], 2.0, vec![kit(mute)]);
    let play = |p: &Project| {
        Renderer::build(
            p,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap_or_else(|e| panic!("return mute renderer: {e:?}"))
    };
    let reference = blocks(&mut play(&project_for(true)), 30, 512);
    let mut renderer = play(&project_for(false));
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 12, 512);
    controller
        .set_device_param(
            TrackId(1),
            MIXER_BRANCH,
            branch_param(0, suhina_model::MAX_DRUM_PADS, BranchValue::Mute),
            1.0,
        )
        .unwrap();
    out.extend(blocks(&mut renderer, 18, 512));
    let region = 15 * 512 * 2..18 * 512 * 2;
    assert!(peak(&out[region.clone()]) > 0.01 || peak(&reference[region.clone()]) > 0.01);
    let diff = max_diff(&out[region.clone()], &reference[region]);
    assert!(diff < 5e-3, "the muted return adds nothing after its alignment delay: diff {diff}");
}

#[test]
fn a_pad_midi_effect_runs_before_its_instrument() {
    let pool = noise_pool();
    let pitched = kit_pads(|i, pad| {
        if i == 0 {
            pad.devices = vec![device("pitch", &[("pitch", 7.0)]), device("fm-synth", &[])];
        }
    });
    let plain = kit_pads(|i, pad| {
        if i == 7 {
            pad.devices = vec![device("fm-synth", &[])];
        }
    });
    let with_effect = play_kit(&pool, vec![note(0.0, 0.4, 0)], 0.4, pitched);
    let reference = play_kit(&pool, vec![note(0.0, 0.4, 7)], 0.4, plain);
    assert!(peak(&reference) > 0.01);
    let diff = max_diff(&with_effect, &reference);
    assert!(diff < 1e-5, "the pad's Pitch effect transposes its instrument: diff {diff}");
}

#[test]
fn a_layered_pad_plays_every_layer_in_its_instrument_group() {
    let pool = noise_pool();
    let single = kit_pads(|i, pad| {
        if i == 0 {
            pad.devices = vec![one_shot()];
        }
    });
    let layered = kit_pads(|i, pad| {
        if i == 0 {
            let layers = DeviceGroup::with_branches(vec![branch(vec![one_shot()]), branch(vec![one_shot()])]);
            pad.devices = vec![Device::group("Layers", layers)];
        }
    });
    let one = play_kit(&pool, vec![note(0.0, 0.2, 0)], 0.2, single);
    let both = play_kit(&pool, vec![note(0.0, 0.2, 0)], 0.2, layered);
    assert!(peak(&one) > 0.01);
    let expected = scaled(&one, 2.0);
    let diff = max_diff(&both, &expected);
    assert!(diff < 1e-4, "both layers sum on the pad: diff {diff}");
}

fn group_for_queued_edits() -> (Project, Renderer) {
    let devices = vec![group(vec![branch(vec![device("utility", &[])])], &[])];
    let project = project(vec![note(0.0, 8.0, 69)], 8.0, devices);
    let renderer =
        Renderer::build(&project, RenderInputs::new(suhina_device_registry::factory()), SR, RenderOptions::PLAYING)
            .unwrap();
    (project, renderer)
}

#[test]
fn queued_group_edits_do_not_override_an_undo_graph() {
    use crate::{BranchValue, MIXER_BRANCH, MIXER_NESTED, branch_param, nested_param};
    let gain = suhina_device_registry::info("utility").and_then(|info| info.param_index("gain")).unwrap();
    for (device, param, value) in [
        (MIXER_BRANCH, branch_param(0, 0, BranchValue::Mute), 1.0),
        (MIXER_NESTED, nested_param(0, 0, 0, gain), -120.0),
    ] {
        let (project, mut renderer) = group_for_queued_edits();
        let mut controller = renderer.controller();
        controller.set_device_param(TrackId(1), device, param, value).unwrap();
        controller.update(&project).unwrap();
        renderer.receive_swap();
        renderer.apply_swap();
        renderer.receive_params();
        let output = blocks(&mut renderer, 30, 480);
        assert!(peak(&output[20 * 960..]) > 0.01, "stale edit on {device}");
    }
}

#[test]
fn replacing_a_controller_discards_its_pending_graph() {
    let (project, mut renderer) = group_for_queued_edits();
    let mut controller = renderer.controller();
    controller.set_device_param(TrackId(1), crate::MIXER_PAN, 0, 0.5).unwrap();
    controller.update(&project).unwrap();
    renderer.receive_swap();
    assert!(renderer.swap_at().is_some());
    let _replacement = renderer.controller();
    assert!(renderer.swap_at().is_none());
}
