// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::chain_tests::{BEAT, SR, blocks, device, max_diff, note, peak, project};
use crate::{ExportMode, FrozenAudio, FrozenTracks, RenderError, RenderInputs, RenderOptions, Renderer};
use suhina_model::*;
use suhina_test_support::ProjectBuilder;

fn inputs() -> RenderInputs {
    RenderInputs::new(suhina_device_registry::factory())
}

/// Three identical sources. The first pair feeds a group at half level, then a
/// hidden bus at quarter level alongside the third. Tracks 1 and 3 share a return.
fn mixer() -> Project {
    ProjectBuilder::new()
        .midi_track(1, "Left")
        .midi_track(2, "Right")
        .midi_track(3, "Outside")
        .bus_track(4, "Group", ChannelRole::Submix)
        .bus_track(5, "Bus", ChannelRole::Submix)
        .bus_track(6, "Room", ChannelRole::Effect)
        .channel(Channel { role: ChannelRole::Master, volume: 0.5, ..Channel::new(ChannelId(7), "Main") })
        .parent(1, 4)
        .parent(2, 4)
        .output(1, 4)
        .output(2, 4)
        .output(4, 5)
        .output(3, 5)
        .notes(1, "A4", 1.0, vec![note(0.0, 1.0, 69)])
        .clip(1, Clip::new(ContentId(1), 0.0, 1.0))
        .clip(2, Clip::new(ContentId(1), 0.0, 1.0))
        .clip(3, Clip::new(ContentId(1), 0.0, 1.0))
        .with(|p| {
            p.tracks[4].bus = true;
            p.channels[3].volume = 0.5;
            p.channels[4].volume = 0.25;
            p.channels[5].volume = 0.5;
            for i in [0, 2] {
                p.channels[i].sends.push(Send { target: ChannelId(6), level: 0.5, pre_fader: false });
            }
        })
        .build()
}

fn stem(p: &Project, ids: &[u32], routed: bool, returns: bool, main_fx: bool) -> Vec<f32> {
    let tracks: Vec<_> = ids.iter().copied().map(TrackId).collect();
    let mode = ExportMode::Mix { tracks: &tracks, routed, returns, main_fx };
    let mut renderer = Renderer::for_export(p, inputs(), SR, mode).unwrap();
    blocks(&mut renderer, 40, 257)
}

fn scaled(actual: &[f32], source: &[f32], gain: f32) {
    assert_eq!(actual.len(), source.len());
    let expected: Vec<_> = source.iter().map(|sample| sample * gain).collect();
    let difference = max_diff(actual, &expected);
    assert!(difference < 1e-5, "gain {gain} difference {difference}");
}

#[test]
fn shared_taps_leave_main_intact_and_recombine_across_worker_counts() {
    let p = mixer();
    let ids = [1, 2, 3, 4, 5, 6].map(TrackId);
    let render = |threads| {
        let mut renderer = Renderer::for_export(&p, inputs(), SR, ExportMode::Shared(&ids)).unwrap();
        renderer.set_render_threads(threads);
        let mut main = vec![0.0; 257 * 2 * 11 + 2];
        let mut stems = ids.map(|_| Vec::new());
        for block in main.chunks_mut(257 * 2) {
            renderer.process(block);
            for (id, stem) in ids.into_iter().zip(&mut stems) {
                let samples = renderer.export_tap(id).unwrap();
                assert_eq!(samples.len(), block.len());
                stem.extend_from_slice(samples);
            }
        }
        assert!(renderer.export_tap(TrackId(7)).is_none());
        (main, stems)
    };
    let single = render(1);
    assert_eq!(single, render(3));
    let (main, [a, b, c, group, bus, wet]) = single;
    assert!(peak(&a) > 0.05);
    for (((((a, b), c), group), bus), (wet, main)) in
        a.iter().zip(b).zip(c).zip(group).zip(bus).zip(wet.into_iter().zip(&main))
    {
        assert_eq!(group, (a + b) * 0.5);
        assert_eq!(bus, (group + c) * 0.25);
        assert_eq!(wet, (a + c) * 0.25);
        assert_eq!(*main, (bus + wet) * 0.5);
    }
    let mut plain = Renderer::new(&p, SR, suhina_device_registry::factory()).unwrap();
    let mut reference = vec![0.0; main.len()];
    plain.process(&mut reference);
    assert!(max_diff(&main, &reference) < 1e-6);
}

#[test]
fn isolate_only_the_chosen_audio_through_shared_buses_returns_and_main() {
    let mut p = mixer();
    p.channels[6].devices = vec![device("utility", &[("gain", -6.0206)])];
    let single = stem(&p, &[1], false, false, false);
    assert!(peak(&single) > 0.05);
    scaled(&stem(&p, &[1, 2], false, false, false), &single, 2.0);
    scaled(&stem(&p, &[1, 2], true, false, false), &single, 0.25);
    scaled(&stem(&p, &[1, 2], true, true, false), &single, 0.5);
    scaled(&stem(&p, &[1], false, true, false), &single, 1.25);
    scaled(&stem(&p, &[1], false, false, true), &single, 0.25);
    scaled(&stem(&p, &[4], true, true, true), &single, 0.125);
    // A selected return includes all its senders without admitting their dry output.
    scaled(&stem(&p, &[6], true, false, false), &single, 0.5);
    // Reaching the same bus directly and through a child never doubles that child.
    scaled(&stem(&p, &[1, 4], true, false, false), &single, 0.25);
}

#[test]
fn a_direct_tap_keeps_its_pan_and_automation_and_waits_for_main_latency() {
    let mut p = mixer();
    p.channels[0].pan = -0.5;
    p.channels[0].automation.push(AutomationLane {
        param: "volume".into(),
        points: vec![AutomationPoint::new(0.0, 1.0), AutomationPoint::new(0.5, 0.05)].into(),
        enabled: true,
    });
    p.channels[3].devices = vec![device("overdrive", &[])];
    p.channels[6].devices = vec![device("overdrive", &[])];
    let id = TrackId(1);
    let mut renderer = Renderer::for_export(&p, inputs(), SR, ExportMode::Shared(&[id])).unwrap();
    let mut node =
        Renderer::build(&p, inputs(), SR, RenderOptions { source: Some(id), ..RenderOptions::PLAYING }).unwrap();
    node.set_offline(true);
    assert!(renderer.latency() > node.latency() && node.latency() > 0);
    let mut stem = Vec::new();
    for _ in 0..50 {
        renderer.process(&mut [0.0; 257 * 2]);
        stem.extend_from_slice(renderer.export_tap(id).unwrap());
    }
    let reference = blocks(&mut node, 50, 257);
    let offset = renderer.latency() as usize * 2;
    assert_eq!(peak(&stem[..offset]), 0.0);
    assert!(peak(&stem[offset..]) > 0.05);
    assert!(max_diff(&stem[offset..], &reference[node.latency() as usize * 2..]) < 1e-6);
}

#[test]
fn a_muted_parent_is_silent_while_the_child_tap_is_live() {
    let mut p = mixer();
    p.channels[3].mute = true;
    p.channels[6].mute = true;
    let ids = [TrackId(1), TrackId(4), TrackId(6)];
    let mut renderer = Renderer::for_export(&p, inputs(), SR, ExportMode::Shared(&ids)).unwrap();
    let mut main = [0.0; 1024];
    renderer.process(&mut main);
    assert!(peak(renderer.export_tap(ids[0]).unwrap()) > 0.1);
    assert_eq!(peak(renderer.export_tap(ids[1]).unwrap()), 0.0);
    // Track 3 still sends to the return before the muted main fader.
    assert!(peak(renderer.export_tap(ids[2]).unwrap()) > 0.01);
    assert_eq!(peak(&main), 0.0);
}

#[test]
fn a_return_routed_into_the_selected_bus_is_only_included_once_when_enabled() {
    let mut p = mixer();
    p.channels[5].output = Some(ChannelId(5));
    let single = stem(&p, &[1], false, false, false);
    scaled(&stem(&p, &[5], false, false, false), &single, 0.5);
    scaled(&stem(&p, &[5], false, true, false), &single, 0.625);
}

#[test]
fn an_unselected_key_in_the_same_group_still_ducks_the_selected_track() {
    let mut p = mixer();
    let mut compressor = device("compressor", &[("threshold", -30.0), ("ratio", 20.0), ("knee", 0.0), ("attack", 0.1)]);
    compressor.inputs = vec![DeviceInput::key(ChannelId(2), TapPoint::PostFx)];
    p.channels[0].devices = vec![device("utility", &[("gain", -26.0)]), compressor];
    let keyed = stem(&p, &[1], true, false, false);
    p.channels[1].mute = true;
    let muted = stem(&p, &[1], true, false, false);
    assert!(max_diff(&keyed, &muted) < 1e-6);
    p.channels[0].devices[1].inputs.clear();
    let plain = stem(&p, &[1], true, false, false);
    assert!(peak(&keyed[12000..]) > 0.0 && peak(&keyed[12000..]) < peak(&plain[12000..]) * 0.5);
}

#[test]
fn an_exact_decay_cutoff_releases_a_held_note_and_skips_new_notes() {
    let at = BEAT / 2;
    let p = project(vec![note(0.0, 2.0, 69), note(0.5, 1.0, 60), note(0.5 + 1.0 / BEAT as f64, 1.0, 67)], 2.0, vec![]);
    let mut renderer = Renderer::for_export(&p, inputs(), SR, ExportMode::Shared(&[])).unwrap();
    renderer.set_export_end(at as u64);
    let actual = blocks(&mut renderer, 70, 257);
    assert!(peak(&actual[at * 2..]) > 0.01);
    assert_eq!(peak(&actual[(at + SR as usize / 20) * 2..]), 0.0);
    let expected = project(vec![note(0.0, 0.5, 69)], 2.0, vec![]);
    let mut renderer = Renderer::new(&expected, SR, suhina_device_registry::factory()).unwrap();
    assert_eq!(actual, blocks(&mut renderer, 70, 257));
}

fn flat_clip() -> (Project, RenderInputs) {
    let region = AudioRegion {
        file: "flat.wav".into(),
        absolute_file: None,
        sample_rate: Some(SR),
        channels: Some(1),
        duration_seconds: Some(1.0),
        stream: None,
    };
    let p = ProjectBuilder::new()
        .audio_track(1, "Flat")
        .audio(1, "Flat", 1.0, region)
        .clip(1, Clip::new(ContentId(1), 0.0, 1.0))
        .build();
    let mut inputs = inputs();
    inputs
        .audio
        .files
        .insert("flat.wav".into(), AudioData { sample_rate: SR, channels: 1, samples: vec![0.25; SR as usize] }.into());
    (p, inputs)
}

#[test]
fn a_cut_inside_one_block_keeps_the_prefix_and_stops_audio_sample_exactly() {
    let (p, inputs) = flat_clip();
    let mut renderer = Renderer::for_export(&p, inputs, SR, ExportMode::Shared(&[TrackId(1)])).unwrap();
    renderer.set_export_end(113);
    let mut block = [0.0; 514];
    let allocation = allocation_counter::measure(|| renderer.process(&mut block));
    assert_eq!(allocation.count_total, 0);
    assert_eq!(renderer.export_tap(TrackId(1)), Some(block.as_slice()));
    assert_eq!(block[112 * 2], 0.25);
    assert_eq!(peak(&block[113 * 2..]), 0.0);
}

#[test]
fn a_long_clip_stops_but_its_existing_effect_continues_to_ring() {
    use crate::{DeviceEvent, PluginProcessor, PluginSlotInfo, plugin_devices};

    struct Echo([f32; 2]);
    impl PluginProcessor for Echo {
        fn process(&mut self, audio: &mut [f32], _: &[(usize, DeviceEvent)], _: std::time::Duration) -> bool {
            for frame in audio.as_chunks_mut::<2>().0 {
                for (sample, previous) in frame.iter_mut().zip(&mut self.0) {
                    *sample += *previous * 0.5;
                    *previous = *sample;
                }
            }
            true
        }
    }

    let (mut p, mut inputs) = flat_clip();
    p.channels[0].devices.push(Device::new("Echo", DeviceKind::Clap { id: "test:echo".into() }));
    let info = PluginSlotInfo { instrument: false, note_instances: false, latency: 0 };
    inputs.plugins.insert(plugin_devices(&p)[0].key, info, Box::new(Echo([0.0; 2])));
    let mut renderer = Renderer::for_export(&p, inputs, SR, ExportMode::Shared(&[TrackId(1)])).unwrap();
    renderer.set_export_end(113);
    let mut block = [0.0; 514];
    renderer.process(&mut block);
    assert_eq!(renderer.export_tap(TrackId(1)), Some(block.as_slice()));
    assert!(block[112 * 2] > 0.4);
    for frame in 113..130 {
        assert_eq!(block[frame * 2], block[(frame - 1) * 2] * 0.5);
    }
}

#[test]
fn valid_frozen_audio_is_tapped_and_invalid_sources_fail_before_rendering() {
    let mut p = mixer();
    p.tracks[0].frozen = true;
    let mut frozen = FrozenTracks::default();
    let mut audio = FrozenAudio::new(SR);
    audio.push(&[0.125; 514]);
    frozen.insert(&p, TrackId(1), audio.into());
    let mut renderer =
        Renderer::for_export(&p, inputs().with_frozen(frozen), SR, ExportMode::Shared(&[TrackId(1)])).unwrap();
    renderer.process(&mut [0.0; 514]);
    assert_eq!(renderer.export_tap(TrackId(1)).unwrap(), &[0.125; 514]);
    assert!(matches!(
        Renderer::for_export(&p, inputs(), SR, ExportMode::Shared(&[TrackId(99)])),
        Err(RenderError::UnknownSource(TrackId(99)))
    ));
}

#[test]
fn shared_processing_runs_each_effect_once_and_bypass_skips_main() {
    use crate::{DeviceEvent, PluginProcessor, PluginSlotInfo, plugin_devices};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Count(Arc<AtomicUsize>);
    impl PluginProcessor for Count {
        fn process(&mut self, audio: &mut [f32], _: &[(usize, DeviceEvent)], _: std::time::Duration) -> bool {
            self.0.fetch_add(audio.len() / 2, Ordering::Relaxed);
            true
        }
    }

    let mut p = mixer();
    for index in [4, 6] {
        p.channels[index].devices = vec![Device::new("Count", DeviceKind::Clap { id: "test:count".into() })];
    }
    let ids = [1, 2, 4, 5, 6].map(TrackId);
    for mode in
        [ExportMode::Shared(&ids), ExportMode::Mix { tracks: &ids[..2], routed: true, returns: true, main_fx: false }]
    {
        let mut inputs = inputs();
        let bus = Arc::new(AtomicUsize::new(0));
        let main = Arc::new(AtomicUsize::new(0));
        for device in plugin_devices(&p) {
            let count = if device.track == Some(TrackId::MAIN) { &main } else { &bus };
            let info = PluginSlotInfo { instrument: false, note_instances: false, latency: 0 };
            inputs.plugins.insert(device.key, info, Box::new(Count(Arc::clone(count))));
        }
        let mut renderer = Renderer::for_export(&p, inputs, SR, mode).unwrap();
        let samples = blocks(&mut renderer, 7, 257);
        assert!(peak(&samples) > 0.01);
        assert_eq!(bus.load(Ordering::Relaxed), 7 * 257);
        assert_eq!(main.load(Ordering::Relaxed), if matches!(mode, ExportMode::Shared(_)) { 7 * 257 } else { 0 });
    }
}
