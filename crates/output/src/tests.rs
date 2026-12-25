// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Two ring frames: main (0.5, -0.5) with cue (0.25, -0.25), then main (1, 0) with cue (0.1, 0.2).
const RINGED: [f32; 8] = [0.5, -0.5, 0.25, -0.25, 1.0, 0.0, 0.1, 0.2];

/// Rebuilding the renderer for a reopened output carries the controller's latest plug-in
/// parameter metadata, so a hosted plug-in mapping survives the output switch.
#[test]
fn reopening_an_output_keeps_the_plugin_parameter_maps() {
    use suhina_engine::{PluginParamInfo, PluginParams, PluginSlotInfo, Plugins, RenderInputs};
    use suhina_model::{
        Channel, ChannelId, Device, DeviceKind, DeviceParam, ModulationMapping, Project, Track, TrackId,
    };

    struct Handle {
        rate: u32,
        plugins: Plugins,
    }
    impl suhina_session::OutputHandle for Handle {
        fn close(self: Box<Self>) -> Option<(u32, Plugins)> {
            Some((self.rate, self.plugins))
        }
    }

    let mut project = Project {
        tracks: vec![Track { channel: Some(ChannelId(1)), ..Track::new(TrackId(1), "Track") }],
        channels: vec![Channel {
            devices: vec![
                Device {
                    params: vec![DeviceParam::new("7", 2.0)],
                    ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
                },
                Device {
                    params: vec![
                        DeviceParam::new("wave", 0.0),
                        DeviceParam::new("sync", 0.0),
                        DeviceParam::new("rate", 0.01),
                        DeviceParam::new("depth", 1.0),
                        DeviceParam::new("phase", 0.25),
                        DeviceParam::new("hold", 1.0),
                    ],
                    ..Device::new("LFO", DeviceKind::Builtin("lfo".into()))
                },
            ],
            ..Channel::new(ChannelId(1), "Channel")
        }],
        ..Project::default()
    };
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[1].id;
    let target = project.channels[0].devices[0].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.5,
        bipolar: false,
    });
    let params: PluginParams = [(
        suhina_engine::plugin_devices(&project)[0].key,
        std::sync::Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 2.0 }]),
    )]
    .into();
    let key = suhina_engine::plugin_devices(&project)[0].key;
    let mut stale = Plugins::new();
    stale.set_info(key, PluginSlotInfo::default());
    let audio = AudioPool::new();
    let mut renderer = Renderer::stopped(&project, &audio, 48_000, suhina_session::devices()).unwrap();
    let mut controller = renderer.controller();
    controller.set_plugin_params(params);
    let handle = Handle { rate: 48_000, plugins: stale };
    let player = Player::new(controller, Some(Box::new(handle)));
    let (rate, plugins) = close_previous(player).expect("the output returned its plug-ins");
    assert_eq!(rate, 48_000);
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&audio, suhina_session::devices()).with_plugins(plugins),
        48_000,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let live = monitor.modulation_value(TrackId(1), target, 7).expect("mapped plug-in feedback after reopen");
    assert!((live - 7.0).abs() < 1e-3, "base 2 + 0.5 * 10 = 7: {live}");
}

#[test]
fn exchange_preparation_keeps_the_current_cue_gain_and_applies_device_routing() {
    for separate in [false, true] {
        for gain in [0.0, 0.25] {
            let mut renderer =
                Renderer::stopped(&Project::default(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
            let mut controller = renderer.controller();
            renderer.handle(LaunchCommand::SetCue { gain: Some(gain), separate: Some(!separate) });
            prepare_project_renderer(&mut renderer, separate, 512);
            let data =
                Arc::new(suhina_engine::AudioData { sample_rate: 48_000, channels: 2, samples: vec![0.5; 4096] });
            controller.preview_sample(data, 0.0, 1.0).unwrap();
            let (mut main, mut cue) = ([0.0; 2048], [0.0; 2048]);
            renderer.process_with_cue(&mut main, &mut cue);
            assert_eq!(cue[1000], gain * 0.5);
            assert_eq!(main[1000], if separate { 0.0 } else { gain * 0.5 });
        }
    }
}

#[test]
fn project_exchange_fades_main_and_cue_across_render_blocks() {
    let mut fade = ProjectFade::new(1_000);
    let mut main = [1.0, -1.0];
    let mut cue = [0.5, -0.5];
    fade.apply(&mut main, &mut cue);
    assert_eq!(main, [1.0, -1.0], "ordinary rendering is unchanged");
    fade.begin();
    let mut main = [0.0; 12];
    let mut cue = [0.0; 12];
    fade.apply(&mut main[..4], &mut cue[..4]);
    fade.apply(&mut main[4..], &mut cue[4..]);
    for (frame, expected) in [1.0_f32, 0.8, 0.6, 0.4, 0.2, 0.0].into_iter().enumerate() {
        assert!((main[frame * 2] - expected).abs() < 1e-6);
        assert!((main[frame * 2 + 1] + expected).abs() < 1e-6);
        assert!((cue[frame * 2] - expected * 0.5).abs() < 1e-6);
        assert!((cue[frame * 2 + 1] + expected * 0.5).abs() < 1e-6);
    }
}

#[test]
fn renderer_exchange_returns_the_same_project_and_retains_device_input() {
    fn stopped() -> Box<Renderer> {
        Box::new(Renderer::stopped(&Project::default(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap())
    }
    let (mut owner, mut render) = renderer_exchange();
    let mut first = stopped();
    let first_address = std::ptr::from_ref(first.as_ref());
    let input_diagnostics = first.input_diagnostics();
    let second = stopped();
    let second_address = std::ptr::from_ref(second.as_ref());
    assert!(owner.next.push(second).is_ok());
    render.between_blocks(&mut first);
    assert_eq!(std::ptr::from_ref(first.as_ref()), second_address);
    assert!(Arc::ptr_eq(&input_diagnostics, &first.input_diagnostics()));

    // A queued third project cannot evict the uncollected first project.
    assert!(owner.next.push(stopped()).is_ok());
    render.between_blocks(&mut first);
    assert_eq!(std::ptr::from_ref(first.as_ref()), second_address);
    let original = owner.retired.pop().unwrap();
    assert_eq!(std::ptr::from_ref(original.as_ref()), first_address);
    render.between_blocks(&mut first);
    let second = owner.retired.pop().unwrap();
    assert_eq!(std::ptr::from_ref(second.as_ref()), second_address);

    // Resuming uses the retained renderer allocation, not a reconstructed graph.
    assert!(owner.next.push(original).is_ok());
    render.between_blocks(&mut first);
    assert_eq!(std::ptr::from_ref(first.as_ref()), first_address);
    assert!(Arc::ptr_eq(&input_diagnostics, &first.input_diagnostics()));
}

#[test]
fn exchanged_renderers_keep_distinct_plugin_instances_with_equal_device_ids() {
    use suhina_model::{Channel, ChannelId, Device, DeviceKind, Track, TrackId};
    struct Processor {
        calls: Arc<AtomicUsize>,
        drops: Arc<AtomicUsize>,
    }
    impl suhina_engine::PluginProcessor for Processor {
        fn process(&mut self, _: &mut [f32], _: &[(usize, suhina_engine::DeviceEvent)], _: Duration) -> bool {
            self.calls.fetch_add(1, Ordering::Relaxed);
            true
        }
    }
    impl Drop for Processor {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::Relaxed);
        }
    }
    fn project_renderer(calls: &Arc<AtomicUsize>, drops: &Arc<AtomicUsize>) -> Box<Renderer> {
        let project = Project {
            tracks: vec![Track { channel: Some(ChannelId(1)), ..Track::new(TrackId(1), "track") }],
            channels: vec![Channel {
                devices: vec![Device::new("effect", DeviceKind::Vst3 { id: "test".into() })],
                ..Channel::new(ChannelId(1), "channel")
            }],
            ..Project::default()
        };
        let key = suhina_engine::plugin_devices(&project)[0].key;
        let mut plugins = Plugins::new();
        plugins.insert(
            key,
            suhina_engine::PluginSlotInfo { instrument: false, note_instances: false, latency: 0 },
            Box::new(Processor { calls: Arc::clone(calls), drops: Arc::clone(drops) }),
        );
        Box::new(
            Renderer::build(
                &project,
                RenderInputs::from_audio(&AudioPool::new(), suhina_session::devices()).with_plugins(plugins),
                48_000,
                RenderOptions::STOPPED,
            )
            .unwrap(),
        )
    }
    let calls_a = Arc::new(AtomicUsize::new(0));
    let calls_b = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let mut active = project_renderer(&calls_a, &drops);
    let second = project_renderer(&calls_b, &drops);
    let (mut owner, mut render) = renderer_exchange();
    let mut block = [0.0; 128];
    active.process(&mut block);
    let calls_before = calls_a.load(Ordering::Relaxed);
    assert!(calls_before > 0);
    assert!(owner.next.push(second).is_ok());
    render.between_blocks(&mut active);
    let first = owner.retired.pop().unwrap();
    active.process(&mut block);
    assert_eq!(calls_a.load(Ordering::Relaxed), calls_before, "background processors do not run");
    assert!(calls_b.load(Ordering::Relaxed) > 0);
    assert_eq!(drops.load(Ordering::Relaxed), 0, "switching does not unload either instance");
    assert!(owner.next.push(first).is_ok());
    render.between_blocks(&mut active);
    let second = owner.retired.pop().unwrap();
    active.process(&mut block);
    assert!(calls_a.load(Ordering::Relaxed) > calls_before);
    assert_eq!(drops.load(Ordering::Relaxed), 0);
    drop((active, second));
    assert_eq!(drops.load(Ordering::Relaxed), 2, "closing releases both retained instances");
}

#[test]
fn control_panel_targets_the_current_owner_once_and_rejects_other_hosts() {
    let (owner, requests) = mpsc::channel();
    let mut live = Live {
        owner,
        panel_pending: Arc::new(AtomicBool::new(false)),
        progress: Arc::new(Progress::default()),
        host: "ASIO".into(),
        device: "Any installed driver".into(),
        sample_rate: 48_000,
        block: 2048,
        exclusive: true,
        fallback: false,
        channels: 2,
        cue_pair: None,
        input: None,
    };
    assert!(live.open_control_panel().is_ok());
    assert!(matches!(requests.try_recv(), Ok(OwnerRequest::ControlPanel)));
    assert!(live.open_control_panel().is_err());
    assert!(requests.try_recv().is_err());
    live.panel_pending.store(false, Ordering::Release);
    live.host = "WASAPI".into();
    assert!(live.open_control_panel().is_err());
    assert!(requests.try_recv().is_err());
    live.host = "ASIO".into();
    drop(requests);
    assert!(live.open_control_panel().is_err());
    assert!(!live.panel_pending.load(Ordering::Acquire));
}

#[test]
fn a_missing_callback_or_failed_device_does_not_wait_forever_for_the_close_fade() {
    let control = transition::Control::default();
    assert!(!control.finish(Duration::from_millis(10), || false));
    assert!(!control.finish(Duration::from_secs(60), || true));
}

#[test]
fn the_main_output_maps_onto_any_channel_count() {
    let mut mono = [0.0f32; 2];
    write_frames(&mut mono, 1, &RINGED, None);
    assert_eq!(mono, [0.0, 0.5]);

    let mut two = [0.0f32; 4];
    write_frames(&mut two, 2, &RINGED, None);
    assert_eq!(two, [0.5, -0.5, 1.0, 0.0]);

    // Without a cue pair, the cue is not written: the engine has put the preview in the main.
    let mut four = [9.0f32; 8];
    write_frames(&mut four, 4, &RINGED, None);
    assert_eq!(four, [0.5, -0.5, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);

    let mut ints = [0i16; 4];
    write_frames(&mut ints, 2, &RINGED, None);
    assert_eq!(ints[2], i16::MAX);

    let mut none: [f32; 0] = [];
    write_frames(&mut none, 0, &RINGED, None);
}

/// A fake eight-channel interface with the cue on pair 2 (channels 5 and 6): the main output
/// stays on 1/2, the cue goes to 5/6, everything else is silent.
#[test]
fn the_cue_goes_to_its_pair_on_a_multi_channel_device() {
    let cue = cue_channel(Some(2), 8);
    assert_eq!(cue, Some(4));
    let mut eight = [9.0f32; 16];
    write_frames(&mut eight, 8, &RINGED, cue);
    assert_eq!(eight[..8], [0.5, -0.5, 0.0, 0.0, 0.25, -0.25, 0.0, 0.0]);
    assert_eq!(eight[8..], [1.0, 0.0, 0.0, 0.0, 0.1, 0.2, 0.0, 0.0]);
    // The last pair of the device.
    let mut last = [9.0f32; 8];
    write_frames(&mut last, 4, &RINGED[..4], cue_channel(Some(1), 4));
    assert_eq!(last[..4], [0.5, -0.5, 0.25, -0.25]);
    assert_eq!(last[4..], [9.0; 4], "frames past the ring's are left alone");
}

#[test]
fn a_cue_pair_the_device_does_not_have_plays_with_the_main_output() {
    assert_eq!(cue_channel(None, 8), None);
    assert_eq!(cue_channel(Some(0), 8), None, "pair 0 is the main output");
    assert_eq!(cue_channel(Some(1), 2), None);
    assert_eq!(cue_channel(Some(1), 3), None, "half a pair is not a pair");
    assert_eq!(cue_channel(Some(3), 8), Some(6));
    assert_eq!(cue_channel(Some(4), 8), None);
    assert_eq!(cue_channel(Some(u16::MAX), u16::MAX), None);
    // Opening more channels than the default gives, when the device offers them.
    assert_eq!(channels_for_cue(1, 2, &[2, 8, 4]), Some(4));
    assert_eq!(channels_for_cue(1, 6, &[2]), Some(6), "the default is enough");
    assert_eq!(channels_for_cue(3, 2, &[2, 4, 6]), None);
    assert_eq!(channels_for_cue(u16::MAX, 2, &[u16::MAX]), None);
    assert!(cue_missing("Interface", 3, 4).contains("not 7/8"));
}

#[test]
fn the_engine_block_follows_the_chosen_buffer() {
    assert_eq!(block_for(None, None), ENGINE_BLOCK);
    assert_eq!(block_for(Some(256), None), 256);
    assert_eq!(block_for(Some(32), None), 64, "bounded below");
    assert_eq!(block_for(Some(10_000), None), 4096, "bounded above");
    // The test override wins when it makes sense, and is ignored when it does not.
    assert_eq!(block_for(Some(256), Some("512")), 512);
    assert_eq!(block_for(Some(256), Some("16")), 256);
    assert_eq!(block_for(None, Some("lots")), ENGINE_BLOCK);
}

#[test]
fn the_ring_keeps_four_blocks_or_a_device_buffer_and_a_block() {
    assert_eq!(ring_target(512, 0, false), 2048);
    assert_eq!(ring_target(512, 128, false), 2048);
    assert_eq!(ring_target(256, 1024, false), 1280);
    // A device asking for absurd amounts is capped.
    assert_eq!(ring_target(64, usize::MAX, false), MAX_DEVICE_FRAMES + 64);
    // The ring has room for its target and a block more, for every block size, live or not.
    for block in [64, 256, 1024, 4096] {
        let (producer, _consumer) = ring(block);
        for live in [false, true] {
            assert!(
                producer.buffer().capacity() >= (ring_target(block, MAX_DEVICE_FRAMES, live) + block) * RING_CHANNELS
            );
        }
    }
}

#[test]
fn while_a_track_is_armed_the_ring_keeps_one_block_or_a_device_buffer() {
    assert_eq!(ring_target(128, 0, true), 128, "before the first callback");
    assert_eq!(ring_target(128, 128, true), 128);
    assert_eq!(ring_target(128, 64, true), 128);
    assert_eq!(ring_target(128, 512, true), 512, "a device taking more at once gets it");
    assert_eq!(ring_target(64, usize::MAX, true), MAX_DEVICE_FRAMES);
    // Never more than without anyone playing.
    for block in [64, 128, 256, 1024, 4096] {
        for device in [0, 64, 128, 441, 1024, 8192] {
            assert!(ring_target(block, device, true) < ring_target(block, device, false), "{block} {device}");
        }
    }
}

#[test]
fn a_keys_latency_is_the_measured_latency_and_the_fixed_delay() {
    let progress = Progress::default();
    progress.set_latency(Duration::from_millis(5));
    progress.block.store(480, Ordering::Relaxed);
    // Two blocks: the longest wait between blocks, and the block the note lands in (#269).
    assert_eq!(progress.live_latency(48_000), Duration::from_millis(25));
    assert_eq!(progress.live_latency(0), Duration::from_millis(5) + Duration::from_secs(960), "a rate of 0");
    // A device that takes more than a block at once makes the wait longer.
    progress.set_callback_frames(960);
    assert_eq!(progress.live_latency(48_000), Duration::from_millis(35));
    assert!(!progress.live());
}

/// An input on the output's ASIO driver takes over waking the render thread, and gives it back:
/// the output's callback, which the driver calls first in each cycle, then leaves the render
/// thread asleep until the input's frames are in, and reading the ring still counts as before.
#[test]
fn an_input_on_the_asio_driver_takes_over_waking_the_render_thread() {
    let progress = Progress::default();
    assert!(!progress.input_wakes_render(), "the output wakes it by default");
    progress.set_input_wakes_render(true);
    assert!(progress.input_wakes_render());
    let (mut producer, mut consumer) = rtrb::RingBuffer::<f32>::new(8);
    for sample in [0.1, 0.2, 0.3, 0.4] {
        producer.push(sample).unwrap();
    }
    let mut out = [9.0f32; 8];
    read_ring(&mut consumer, &mut out, &progress);
    assert_eq!(out, [0.1, 0.2, 0.3, 0.4, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(progress.underruns(), 1);
    // The output took from the ring: the input's frames of this cycle are due, until written.
    assert!(progress.input_due());
    progress.input_written();
    assert!(!progress.input_due());
    read_ring(&mut consumer, &mut out, &progress);
    assert!(progress.input_due());
    // The input closed or failed: the output wakes it again, and nothing is waited for.
    progress.set_input_wakes_render(false);
    assert!(!progress.input_wakes_render());
    assert!(!progress.input_due());
    read_ring(&mut consumer, &mut out, &progress);
    assert!(!progress.input_due());
}

/// The device's take is kept to the nanosecond for the render thread's plug-in deadline, none
/// before the first, and each read of the ring marks one (#1494).
#[test]
fn reading_the_ring_marks_the_take_the_deadline_counts_from() {
    let take = LastTake::default();
    assert_eq!(take.get(), None, "no take before the first");
    let at = Instant::now() + Duration::from_millis(5);
    take.mark(at);
    assert_eq!(take.get(), Some(at));
    let progress = Progress::default();
    assert_eq!(progress.last_take.get(), None);
    let (_producer, mut consumer) = rtrb::RingBuffer::<f32>::new(8);
    let mut out = [0.0f32; 8];
    read_ring(&mut consumer, &mut out, &progress);
    assert!(progress.last_take.get().is_some(), "a read of the ring is a take");
}

/// The render thread waits a quarter of the device's buffer for an ASIO input's frames, and at
/// least half a millisecond.
#[test]
fn the_wait_for_the_input_is_a_quarter_of_the_buffer() {
    assert_eq!(input_grace(2048, 44_100), Duration::from_secs_f64(2048.0 / 44_100.0 / 4.0));
    assert_eq!(input_grace(128, 48_000), Duration::from_secs_f64(128.0 / 48_000.0 / 4.0));
    assert_eq!(input_grace(32, 48_000), Duration::from_micros(500));
    assert_eq!(input_grace(128, 0), Duration::from_secs_f64(128.0 / 4.0));
}

#[test]
fn reading_the_ring_counts_what_was_missing() {
    let (mut producer, mut consumer) = rtrb::RingBuffer::<f32>::new(16);
    let progress = Progress::default();
    for sample in [0.1, 0.2, 0.3, 0.4] {
        producer.push(sample).unwrap();
    }
    let mut out = [9.0f32; 4];
    read_ring(&mut consumer, &mut out, &progress);
    assert_eq!(out, [0.1, 0.2, 0.3, 0.4]);
    assert_eq!(progress.underruns(), 0);

    for sample in [0.5, 0.6, 0.7, 0.8, 0.9, 1.0] {
        producer.push(sample).unwrap();
    }
    let mut out = [9.0f32; 12];
    read_ring(&mut consumer, &mut out, &progress);
    // Whole frames only: the half frame waits for the rest of it.
    assert_eq!(out, [0.5, 0.6, 0.7, 0.8, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(progress.underruns(), 1);
    assert_eq!(consumer.slots(), 2);
}

#[test]
fn latency_is_the_ring_and_the_device() {
    let latency = measure_latency(441, Duration::from_millis(5), 44_100);
    assert_eq!(latency, Duration::from_millis(15));
    assert_eq!(measure_latency(100, Duration::ZERO, 0), Duration::from_secs(100), "a rate of 0 does not divide by 0");
    let progress = Progress::default();
    progress.set_latency(Duration::from_micros(23_456));
    assert_eq!(progress.latency(), Duration::from_micros(23_456));
}

/// A choice that names nothing on this system falls back to the default with notices, or
/// fails cleanly where there is no audio device at all (CI). A sound server's device (PipeWire's
/// ALSA `default` offers 1 to 384 000 Hz and 1 to 128 channels) converts what it is given, so it
/// plays the odd rate and the far cue pair; any other device refuses them and says so.
#[test]
fn a_choice_of_missing_things_falls_back_to_the_default() {
    let choice = OutputChoice {
        host: Some("No Such Host".into()),
        device: Some("No Such Device".into()),
        sample_rate: Some(12_345),
        buffer_frames: Some(300),
        exclusive: false,
        cue_pair: Some(31),
        cue_gain: 1.0,
        input: suhina_session::InputChoice::Off,
    };
    match Output::choose(&choice) {
        Ok(output) => {
            assert!(output.notices().iter().any(|n| n.contains("No Such Host")), "{:?}", output.notices());
            assert!(output.notices().iter().any(|n| n.contains("No Such Device")));
            assert!(output.sample_rate() > 0);
            if output.sample_rate() != 12_345 {
                assert!(output.notices().iter().any(|n| n.contains("12345 Hz")), "{:?}", output.notices());
            }
            assert!((64..=4096).contains(&output.block()));
            // A device without 64 channels plays the cue with the main output, and says so.
            match output.cue_pair() {
                Some(pair) => assert_eq!(pair, 31),
                None => {
                    assert!(output.notices().iter().any(|n| n.contains("63/64")), "{:?}", output.notices());
                }
            }
        }
        Err(e) => assert!(!e.is_empty()),
    }
}

#[test]
fn the_priority_notice_is_told_once() {
    let told = AtomicBool::new(false);
    assert_eq!(tell_once(&told, None), None, "nothing to tell leaves it untold");
    assert_eq!(tell_once(&told, Some("first".into())), Some("first".into()));
    assert_eq!(tell_once(&told, Some("again".into())), None);
}

/// The render thread says what priority it got before it renders anything, so the stream can
/// tell the user before the device starts; it plays on whatever it got.
#[test]
fn the_render_thread_says_its_priority_first() {
    let said = std::thread::spawn(|| {
        let renderer =
            Renderer::stopped(&suhina_model::Project::default(), &AudioPool::new(), 48_000, suhina_session::devices())
                .unwrap();
        let (producer, _consumer) = ring(256);
        let (stop, progress) = (AtomicBool::new(true), Progress::default());
        let (joined, said) = mpsc::sync_channel(1);
        let (_control, exchange) = renderer_exchange();
        let _renderer = render_ahead(renderer, producer, 256, &stop, &progress, &joined, exchange);
        said.try_recv().unwrap()
    })
    .join()
    .unwrap();
    let (priority, notice) = said;
    if priority.is_real_time() || priority == Priority::Off {
        assert_eq!(notice, None);
    }
    if let Some(notice) = notice {
        assert!(notice.contains(priority.describe()), "{notice}");
    }
}

#[test]
fn an_output_plays_in_place_of_a_chosen_device_that_is_not_there() {
    let choice = |host: Option<&str>, device: Option<&str>| OutputChoice {
        host: host.map(String::from),
        device: device.map(String::from),
        ..OutputChoice::default()
    };
    assert!(!in_place_of(&OutputChoice::default(), "ALSA", "default"), "nothing chosen");
    assert!(!in_place_of(&choice(Some("alsa "), Some("USB Audio")), "ALSA", "usb audio"), "names as compared");
    assert!(in_place_of(&choice(None, Some("USB Audio")), "ALSA", "default"), "another device");
    assert!(in_place_of(&choice(Some("ASIO"), None), "WASAPI", "Speakers"), "another host");
}

#[test]
fn the_chosen_device_is_looked_for_in_the_background() {
    let system = DeviceOutput::new();
    let gone = OutputChoice { host: Some("No such host".into()), ..OutputChoice::default() };
    // The first ask starts a look and does not wait for it.
    assert_eq!(system.chosen_present(&gone), None);
    let mut answer = None;
    for _ in 0..500 {
        std::thread::sleep(Duration::from_millis(10));
        answer = system.chosen_present(&gone);
        if answer.is_some() {
            break;
        }
    }
    assert_eq!(answer, Some(false));
    // An answer is for the choice it was asked for: another choice waits for its own look.
    let other = OutputChoice { device: Some("Elsewhere".into()), ..gone.clone() };
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(system.chosen_present(&other), None);
}

/// Waits up to a minute for `done`, looking every millisecond; only a hang gets that far.
fn eventually(mut done: impl FnMut() -> bool) -> bool {
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while std::time::Instant::now() < until {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    done()
}

#[test]
fn the_render_thread_keeps_less_ahead_while_a_track_is_armed() {
    use suhina_engine::{LaunchCommand, model};
    const BLOCK: usize = 128;
    let mut renderer =
        Renderer::stopped(&model::Project::default(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
    let mut controller = renderer.controller();
    let (producer, mut consumer) = ring(BLOCK);
    let progress = Arc::new(Progress::default());
    let stop = Arc::new(AtomicBool::new(false));
    let (stopping, watching) = (Arc::clone(&stop), Arc::clone(&progress));
    let (joined, _said) = mpsc::sync_channel(1);
    let (_control, exchange) = renderer_exchange();
    let render =
        std::thread::spawn(move || render_ahead(renderer, producer, BLOCK, &stopping, &watching, &joined, exchange));
    let queued = |c: &Ring| c.slots() / RING_CHANNELS;

    // Nobody plays: two blocks ahead.
    assert!(eventually(|| queued(&consumer) >= 2 * BLOCK));
    assert!(!progress.live());

    // Armed: the device drains the queue down to one block, which the thread keeps.
    controller
        .send(LaunchCommand::SetArmed { track: model::TrackId(1), armed: true, input: Default::default() })
        .unwrap();
    let mut device = vec![0.0f32; BLOCK * RING_CHANNELS];
    assert!(eventually(|| {
        read_ring(&mut consumer, &mut device, &progress);
        progress.live() && queued(&consumer) < 2 * BLOCK
    }));
    std::thread::sleep(Duration::from_millis(20));
    assert!(queued(&consumer) >= BLOCK && queued(&consumer) < 2 * BLOCK, "{}", queued(&consumer));

    // Disarmed: back to two blocks.
    controller
        .send(LaunchCommand::SetArmed { track: model::TrackId(1), armed: false, input: Default::default() })
        .unwrap();
    assert!(eventually(|| {
        if !progress.live() && queued(&consumer) >= 2 * BLOCK {
            return true;
        }
        read_ring(&mut consumer, &mut device, &progress);
        false
    }));
    stop.store(true, Ordering::Release);
    progress.wake_render();
    assert!(render.join().is_ok());
}

#[test]
fn the_first_device_callback_has_audio_before_the_render_thread_runs() {
    for (block, device, live) in
        [(1024, 2048, false), (2048, 444, false), (256, 2048, true), (64, MAX_DEVICE_FRAMES, true)]
    {
        let (mut producer, mut consumer) = ring(block);
        prime_ring(&mut producer, block, device, live);
        let progress = Progress::default();
        let mut output = vec![1.0; device * RING_CHANNELS];
        read_ring(&mut consumer, &mut output, &progress);
        assert_eq!(progress.underruns(), 0, "first callback: block {block}, device {device}");
        assert!(output.iter().all(|sample| *sample == 0.0));
        // ASIO may request both halves immediately before hardware streaming starts.
        read_ring(&mut consumer, &mut output, &progress);
        assert_eq!(progress.underruns(), 0, "second initial callback: block {block}, device {device}");
        assert_eq!(consumer.slots() / RING_CHANNELS, ring_target(block, device, live).max(2 * device) - 2 * device);
    }
}
#[cfg(all(windows, feature = "asio"))]
#[test]
#[ignore = "requires SUHINA_ASIO_TEST_DRIVER naming an installed connected driver; emits silence"]
fn installed_asio_driver_delivers_more_than_one_callback() {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let name = std::env::var("SUHINA_ASIO_TEST_DRIVER").expect("test driver required");
    let host = cpal::host_from_id(cpal::HostId::Asio).expect("ASIO host");
    let device = host.output_devices().expect("devices").find(|d| d.to_string() == name).expect("test device");
    let supported = device.default_output_config().expect("output config");
    let mut config = supported.config();
    config.channels = config.channels.min(2);
    let count = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let seen = std::sync::Arc::clone(&count);
    // CPAL zero-fills the output before invoking this callback. No generated audio.
    let stream = device
        .build_output_stream_raw(
            config,
            supported.sample_format(),
            move |_, _| {
                seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            },
            |_| {},
            None,
        )
        .expect("open stream");
    stream.play().expect("start stream");
    std::thread::sleep(std::time::Duration::from_secs(3));
    let callbacks = count.load(std::sync::atomic::Ordering::Relaxed);
    drop(stream);
    assert!(callbacks > 5, "stream stalled after {callbacks} callbacks");
}

#[test]
fn device_switch_fades_the_actual_ring_including_cue_before_acknowledging_close() {
    for rate in [8_000, 44_100, 48_000, 96_000] {
        for frames in [32, 480, 2048] {
            let (mut producer, mut ring) = rtrb::RingBuffer::new(frames * RING_CHANNELS);
            let progress = Progress::default();
            progress.set_callback_frames(frames);
            let mut envelope = transition::Envelope::new(rate);
            let delay = Duration::from_secs_f64(frames as f64 / f64::from(rate));
            let mut buffer = vec![0.0; frames * RING_CHANNELS];
            let mut previous = 0.0f32;
            let mut biggest_step = 0.0f32;
            // Startup silence must not consume the onset fade. Then open and close
            // through the very same ring reader both device backends use.
            for block in 0..240 {
                if block == 120 {
                    progress.transition.request_close();
                }
                for _ in 0..frames {
                    for sample in [0.5, -0.5, 0.25, -0.25] {
                        producer.push(if block < 60 { 0.0 } else { sample }).unwrap();
                    }
                }
                read_device_ring(&mut ring, &mut buffer, &progress, &mut envelope, delay);
                for frame in buffer.as_chunks::<RING_CHANNELS>().0 {
                    biggest_step = biggest_step.max((frame[0] - previous).abs());
                    previous = frame[0];
                    assert_eq!(frame[2], frame[0] * 0.5);
                    assert_eq!(frame[1], -frame[0]);
                }
                if block == 119 {
                    assert_eq!(previous, 0.5);
                }
                if block == 120 {
                    assert!(!progress.transition.drained());
                }
            }
            assert!(biggest_step < 0.02, "rate={rate}, frames={frames}, step={biggest_step}");
            assert_eq!(previous, 0.0);
            assert!(progress.transition.drained());
        }
    }
}

/// One look at the devices' names at a time, and the next only after a pause, however often the
/// window asks.
#[test]
fn the_next_look_for_the_names_waits_its_turn() {
    let start = std::time::Instant::now();
    let mut watch = NamesWatch::default();
    assert!(watch.due(start), "the first look is due at once");
    watch.started = Some(start);
    assert!(!watch.due(start));
    assert!(watch.due(start + NAMES_LOOK_EVERY));
    watch.looking = true;
    assert!(!watch.due(start + NAMES_LOOK_EVERY), "one at a time");
}

#[test]
fn render_diagnostics_count_catch_up_blocks_and_skip_cycle_zero() {
    let progress = Progress::default();
    let mut cycles = RenderCycles::default();
    cycles.started(&progress);
    assert_eq!(progress.max_cycle_blocks.load(Ordering::Relaxed), 0);
    progress.set_input_wakes_render(true);
    let (_producer, mut consumer) = rtrb::RingBuffer::<f32>::new(16);
    let mut out = [0.0; 8];
    read_ring(&mut consumer, &mut out, &progress);
    progress.input_written();
    cycles.started(&progress);
    cycles.started(&progress);
    assert_eq!(progress.max_cycle_blocks.load(Ordering::Relaxed), 2);
    assert_eq!(progress.extra_cycle_blocks.load(Ordering::Relaxed), 1);
    read_ring(&mut consumer, &mut out, &progress);
    progress.input_written();
    cycles.started(&progress);
    assert_eq!(progress.output_cycles.load(Ordering::Relaxed), 2);
    assert_eq!(progress.input_callbacks.load(Ordering::Relaxed), 2);
    assert_eq!(progress.rendered_blocks.load(Ordering::Relaxed), 4);
    assert_eq!(progress.extra_cycle_blocks.load(Ordering::Relaxed), 1);
    assert_eq!(progress.max_cycle_blocks.load(Ordering::Relaxed), 2);
}

#[test]
fn input_wait_expires_once_per_cycle_and_preserves_the_next_cycles_wait() {
    let progress = Progress::default();
    progress.set_callback_frames(2048);
    progress.set_input_wakes_render(true);
    let (_producer, mut consumer) = rtrb::RingBuffer::<f32>::new(16);
    let mut out = [0.0; 8];
    let mut wait = InputWait::default();
    let start = Instant::now();
    let grace = input_grace(2048, 44_100);
    read_ring(&mut consumer, &mut out, &progress);
    assert!(wait.waiting(&progress, start, 44_100));
    assert!(wait.waiting(&progress, start + grace / 2, 44_100));
    assert!(!wait.waiting(&progress, start + grace, 44_100));
    // More render blocks in this cycle do not restart the grace period.
    assert!(!wait.waiting(&progress, start + grace, 44_100));
    assert!(!wait.waiting(&progress, start + grace * 2, 44_100));
    assert_eq!(progress.input_timeouts.load(Ordering::Relaxed), 1);
    assert!(progress.input_due(), "expiry must not clear a callback-owned flag");
    // The next callback must get its own grace even though the old input never arrived.
    read_ring(&mut consumer, &mut out, &progress);
    assert!(wait.waiting(&progress, start + grace * 2, 44_100));
    progress.input_written();
    assert!(!wait.waiting(&progress, start + grace * 2, 44_100));
    assert_eq!(progress.input_timeouts.load(Ordering::Relaxed), 1);
    read_ring(&mut consumer, &mut out, &progress);
    assert!(wait.waiting(&progress, start + grace * 3, 44_100));
    progress.set_input_wakes_render(false);
    assert!(!wait.waiting(&progress, start + grace * 3, 44_100));
}

#[test]
fn dropping_an_owner_requests_close_even_when_live_output_keeps_a_sender() {
    let (close, requests) = mpsc::channel();
    let live_sender = close.clone();
    let (back_tx, back) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        back_tx.send(None).unwrap();
    });
    thread.join().unwrap();
    drop(Owner { close, back: Some(back), wait_without_timeout: true });
    assert!(matches!(requests.try_recv(), Ok(OwnerRequest::Close { keep_plugins: false })));
    drop(live_sender);
}

#[test]
fn owner_drop_waits_for_thread_exit_before_the_next_owner_can_start() {
    struct Tail {
        entered: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    }
    impl Drop for Tail {
        fn drop(&mut self) {
            let _ = self.entered.send(());
            let _ = self.release.recv();
        }
    }
    thread_local! {
        static TAIL: std::cell::RefCell<Option<Tail>> = const { std::cell::RefCell::new(None) };
    }
    let occupied = Arc::new(AtomicBool::new(false));
    let (entered, at_tail) = mpsc::channel();
    let (release, proceed) = mpsc::channel();
    let mut owner = Owner::start(Arc::clone(&occupied), move |_sender, requests| {
        TAIL.set(Some(Tail { entered, release: proceed }));
        let _ = requests.recv();
        None
    })
    .unwrap();
    owner.wait_without_timeout = true;
    let dropping = std::thread::spawn(move || drop(owner));
    // The worker body returned, but even its thread-local destructors must finish.
    at_tail.recv().unwrap();
    assert!(Owner::start(Arc::clone(&occupied), |_, _| None).is_err());
    release.send(()).unwrap();
    dropping.join().unwrap();
    assert!(!occupied.load(Ordering::Acquire));
    let mut next = Owner::start(occupied, |_, _| None).unwrap();
    next.wait_without_timeout = true;
    drop(next);
}

#[test]
fn a_close_timeout_never_allows_another_owner_over_unfinished_teardown() {
    let occupied = Arc::new(AtomicBool::new(false));
    let (entered, running) = mpsc::channel();
    let (release, proceed) = mpsc::channel();
    let mut owner = Owner::start(Arc::clone(&occupied), move |_, requests| {
        entered.send(()).unwrap();
        proceed.recv().unwrap();
        assert!(matches!(requests.recv(), Ok(OwnerRequest::Close { keep_plugins: true })));
        None
    })
    .unwrap();
    running.recv().unwrap();
    // The channel barrier guarantees no answer exists; zero exercises the timeout
    // branch without a sleep, scheduling assumption or measured deadline.
    assert!(owner.finish(true, Duration::ZERO).is_none());
    drop(owner);
    assert!(Owner::start(Arc::clone(&occupied), |_, _| None).is_err());
    release.send(()).unwrap();
}

#[test]
fn a_failed_start_releases_its_owner_before_retry() {
    let occupied = Arc::new(AtomicBool::new(false));
    let mut owner = Owner::start(Arc::clone(&occupied), |_, _| None).unwrap();
    owner.wait_without_timeout = true;
    drop(owner);
    assert!(!occupied.load(Ordering::Acquire));
}

#[test]
fn a_panicked_audio_owner_keeps_the_driver_slot_unavailable() {
    let occupied = Arc::new(AtomicBool::new(false));
    let mut owner = Owner::start(Arc::clone(&occupied), |_, _| panic!("simulated driver panic")).unwrap();
    owner.wait_without_timeout = true;
    drop(owner);
    assert!(Owner::start(occupied, |_, _| None).is_err());
}

#[test]
fn explicit_close_carries_plugins_after_the_audio_thread_has_ended() {
    let occupied = Arc::new(AtomicBool::new(false));
    let mut owner = Owner::start(Arc::clone(&occupied), |_, requests| {
        assert!(matches!(requests.recv(), Ok(OwnerRequest::Close { keep_plugins: true })));
        Some((48_000, Plugins::new()))
    })
    .unwrap();
    owner.wait_without_timeout = true;
    assert_eq!(owner.close().map(|(rate, _)| rate), Some(48_000));
    assert!(!occupied.load(Ordering::Acquire));
}

#[test]
fn project_switch_new_close_and_preview_retain_one_owner() {
    use suhina_session::{Projects, Session};

    struct TestOutput(Arc<AtomicBool>, Arc<AtomicUsize>);
    impl AudioSystem for TestOutput {
        fn hosts(&self) -> Vec<HostInfo> {
            Vec::new()
        }

        fn open(
            &self,
            project: &Project,
            _audio: &AudioPool,
            _assets: &suhina_engine::DeviceAssets,
            choice: &OutputChoice,
            previous: Option<Player>,
        ) -> Result<Opened, String> {
            drop(previous);
            let mut renderer = Renderer::new(project, choice.sample_rate.unwrap_or(48_000), suhina_session::devices())
                .map_err(|e| e.to_string())?;
            let controller = renderer.controller();
            self.1.fetch_add(1, Ordering::Relaxed);
            let mut owner = Owner::start(Arc::clone(&self.0), move |_, requests| {
                let mut renderer = Box::new(renderer);
                while let Ok(request) = requests.recv() {
                    match request {
                        OwnerRequest::Exchange { renderer: mut next, reply } => {
                            renderer.exchange_audio_input(&mut next);
                            let _ = reply.send(Ok(std::mem::replace(&mut renderer, next)));
                        }
                        OwnerRequest::Close { .. } => break,
                        _ => {}
                    }
                }
                None
            })?;
            owner.wait_without_timeout = true;
            Ok(Opened { player: Player::new(controller, Some(Box::new(owner))), notice: None, plugins_kept: false })
        }
    }

    let occupied = Arc::new(AtomicBool::new(false));
    let opens = Arc::new(AtomicUsize::new(0));
    let mut projects = Projects::new();
    projects.set_audio_system(Arc::new(TestOutput(Arc::clone(&occupied), Arc::clone(&opens))));
    projects.preview_session_mut().unwrap();
    assert!(occupied.load(Ordering::Acquire));
    let first = projects.add(Session::new(Project::default()), None).unwrap();
    assert!(occupied.load(Ordering::Acquire), "adding a project retains the preview owner");
    projects.open_output(None).unwrap();
    let first_meter = projects.get(first).unwrap().player().unwrap().meter_monitor_arc();
    projects.poll_plugins();
    assert!(projects.live_input().is_connected());
    let second = projects.add(Session::new(Project::default()), None).unwrap();
    assert!(occupied.load(Ordering::Acquire), "New Blank retains the old project owner");
    projects.open_output(None).unwrap();
    for id in [first, second, first] {
        projects.switch(id).unwrap();
        assert!(!projects.live_input().is_connected(), "background engines receive no MIDI");
        assert!(occupied.load(Ordering::Acquire), "switch retains the same owner");
        projects.open_output(None).unwrap();
        projects.poll_plugins();
        assert!(projects.live_input().is_connected(), "the retained MIDI endpoint reconnects");
        if id == first {
            assert!(Arc::ptr_eq(&first_meter, &projects.get(first).unwrap().player().unwrap().meter_monitor_arc()));
        }
    }
    // Several tab selections can happen before the frontend asks for audio.
    projects.switch(second).unwrap();
    projects.switch(first).unwrap();
    projects.switch(second).unwrap();
    projects.switch(first).unwrap();
    projects.open_output(None).unwrap();
    assert!(Arc::ptr_eq(&first_meter, &projects.get(first).unwrap().player().unwrap().meter_monitor_arc()));
    assert_eq!(opens.load(Ordering::Relaxed), 1, "all project changes used one device");
    let mut choice = projects.output_choice().clone();
    choice.sample_rate = Some(44_100);
    projects.set_output_choice(choice);
    projects.reopen_output().unwrap();
    assert_eq!(opens.load(Ordering::Relaxed), 2, "a sample-rate change explicitly reopens the device");
    projects.switch(second).unwrap();
    projects.open_output(None).unwrap();
    assert_eq!(projects.get(second).unwrap().player().unwrap().sample_rate(), 44_100);
    projects.switch(first).unwrap();
    projects.open_output(None).unwrap();
    // Retaining the returned Session must not retain the old driver's owner.
    let closed = projects.close(first).unwrap();
    assert!(occupied.load(Ordering::Acquire));
    assert!(closed.player().is_none());
    projects.open_output(None).unwrap();
    let closed_second = projects.close(second).unwrap();
    assert!(occupied.load(Ordering::Acquire));
    projects.preview_session_mut().unwrap();
    projects.close_preview_output();
    assert!(!occupied.load(Ordering::Acquire));
    assert_eq!(opens.load(Ordering::Relaxed), 2);
    drop((closed, closed_second));
}

#[test]
fn rejected_renderer_exchange_closes_the_owner_before_retry() {
    let occupied = Arc::new(AtomicBool::new(false));
    let mut owner = Owner::start(Arc::clone(&occupied), |_, requests| {
        let request = requests.recv().unwrap();
        match request {
            OwnerRequest::Exchange { reply, .. } => {
                reply.send(Err("simulated exchange failure".into())).unwrap();
            }
            _ => panic!("expected renderer exchange"),
        }
        assert!(matches!(requests.recv(), Ok(OwnerRequest::Close { keep_plugins: false })));
        None
    })
    .unwrap();
    owner.wait_without_timeout = true;
    let renderer =
        Box::new(Renderer::stopped(&Project::default(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap());
    let error = suhina_session::OutputHandle::exchange_renderer(&mut owner, renderer).err().unwrap();
    assert_eq!(error, "simulated exchange failure");
    drop(owner);
    assert!(!occupied.load(Ordering::Acquire));
}

#[test]
fn suspended_project_does_not_replay_a_queued_start() {
    let mut renderer =
        Renderer::stopped(&Project::default(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::Play).unwrap();
    renderer.suspend_project();
    renderer.process(&mut [0.0; 128]);
    assert!(!controller.monitor().running());
    controller.send(LaunchCommand::Play).unwrap();
    renderer.process(&mut [0.0; 128]);
    assert!(controller.monitor().running(), "the retained controller still starts playback");
}

#[test]
fn suspended_graph_edits_are_settled_without_rendering_audio() {
    let project = Project::default();
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
    let mut controller = renderer.controller();
    for _ in 0..8 {
        for _ in 0..8 {
            controller.update(&project).unwrap();
        }
        renderer.settle_suspended(&mut controller);
        assert!(!controller.monitor().running());
    }
    controller.send(LaunchCommand::Play).unwrap();
    renderer.process(&mut [0.0; 128]);
    assert!(controller.monitor().running());
}
