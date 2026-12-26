// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A render allocates and frees nothing on the render thread with the render workers on
//! (AGENTS.md rule 3, ADR 0038 › 2). `allocation-counter` counts what the measuring thread
//! allocates, reallocates and frees: on 4 threads that is the render thread's part (handing
//! chains out, taking them back, waiting); on 1 thread it is every chain's code, the code the
//! workers run.

#![allow(clippy::unwrap_used)] // a test's helper outside `#[test]` functions

use suhina_engine::{AudioPool, PluginProcessor, PluginSlotInfo, Plugins, RenderInputs, RenderOptions, Renderer, Sent};
use suhina_model::{
    Branch, ChannelId, ChannelRole, Clip, ContentId, Device, DeviceGroup, DeviceKind, Note, Project, Send,
};
use suhina_test_support::ProjectBuilder;

const SR: u32 = 48_000;
const BLOCK: usize = 512;

fn device(id: &str) -> Device {
    Device::new(id, DeviceKind::Builtin(id.into()))
}

/// A split send/answer with fixed storage, so measuring the scheduler also covers suspended
/// groups without attributing allocations in a test processor to the engine.
struct Pass([f32; BLOCK * 2]);

impl PluginProcessor for Pass {
    fn process(&mut self, _: &mut [f32], _: &[(usize, suhina_device_api::NoteEvent)], _: std::time::Duration) -> bool {
        true
    }

    fn send(&mut self, buffer: &[f32], _: &[(usize, suhina_device_api::NoteEvent)], _: std::time::Duration) -> Sent {
        self.0[..buffer.len()].copy_from_slice(buffer);
        Sent::Out
    }

    fn wait(&mut self, buffer: &mut [f32], _: std::time::Duration) -> bool {
        buffer.copy_from_slice(&self.0[..buffer.len()]);
        true
    }
}

/// Six instrument tracks with effects, two into a group and two sending to a return: enough
/// chains for the render workers to take some every block.
fn project() -> suhina_model::Project {
    let mut builder =
        ProjectBuilder::new().bus_track(7, "Group", ChannelRole::Submix).bus_track(8, "Return", ChannelRole::Effect);
    for n in 1u32..=6 {
        let key = 40 + 5 * n as u8;
        let notes = (0..16).map(|i| Note::new(f64::from(i) * 0.25, 0.2, key + (i % 4) as u8, 0.8)).collect();
        builder = builder
            .midi_track(n, &format!("T{n}"))
            .notes(n, &format!("c{n}"), 4.0, notes)
            .clip(n, Clip::new(ContentId(n), 0.0, 4.0))
            .with(move |p| {
                if let Some(channel) = p.channel_mut(ChannelId(n)) {
                    channel.devices = vec![device("fm-synth"), device("saturator"), device("delay")];
                }
            });
    }
    builder
        .output(5, 7)
        .parent(5, 7)
        .output(6, 7)
        .parent(6, 7)
        .with(|p| {
            for source in [1, 2] {
                if let Some(channel) = p.channel_mut(ChannelId(source)) {
                    channel.sends.push(Send { target: ChannelId(8), level: 0.5, pre_fader: false });
                }
            }
            if let Some(group) = p.channel_mut(ChannelId(7)) {
                group.devices = vec![device("eq"), device("compressor")];
            }
            if let Some(ret) = p.channel_mut(ChannelId(8)) {
                ret.devices = vec![device("reverb")];
            }
        })
        .build()
}

/// What the render thread allocates over two seconds of the project on `threads` threads,
/// after the first blocks, which start the voices.
fn allocations(threads: usize) -> u64 {
    let mut project = project();
    let plug = || Device::new("P", DeviceKind::Vst3 { id: "565354416263646566".into() });
    let group = |devices| Device::group("G", DeviceGroup::with_branches(vec![Branch { devices, ..Branch::new("B") }]));
    project.channel_mut(ChannelId(1)).unwrap().devices.push(group(vec![group(vec![plug()]), plug()]));
    let mut plugins = Plugins::new();
    for found in suhina_engine::plugin_devices(&project) {
        plugins.insert(
            found.key,
            PluginSlotInfo { instrument: false, note_instances: false, latency: 0 },
            Box::new(Pass([0.0; BLOCK * 2])),
        );
    }
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    renderer.set_offline(true);
    renderer.set_render_threads(threads);
    assert_eq!(renderer.render_threads(), threads);
    let mut block = vec![0.0f32; BLOCK * 2];
    for _ in 0..16 {
        renderer.process(&mut block);
    }
    let mut peak = 0.0f32;
    let counted = allocation_counter::measure(|| {
        for _ in 0..(2 * SR as usize / BLOCK) {
            renderer.process(&mut block);
            peak = block.iter().fold(peak, |p, s| p.max(s.abs()));
        }
    });
    assert!(peak > 0.01, "the project plays");
    counted.count_total
}

#[test]
fn a_render_allocates_nothing_on_one_thread_or_four() {
    assert_eq!(allocations(1), 0, "allocations rendering on 1 thread");
    assert_eq!(allocations(4), 0, "allocations on the render thread rendering on 4 threads");
}

/// A graph swap that changes which drum kit pads are active moves the active set and buffers
/// without allocating on the render thread.
#[test]
fn a_drum_kit_active_set_swap_allocates_nothing_on_the_render_thread() {
    let pool = {
        let mut pool = AudioPool::new();
        pool.files.insert(
            "noise.wav".into(),
            std::sync::Arc::new(suhina_engine::AudioData { sample_rate: SR, channels: 1, samples: vec![0.5; 1024] }),
        );
        pool
    };
    let project = |loaded: &[usize]| -> Project {
        let pads: Vec<Branch> = (0..128)
            .map(|i| {
                let mut pad = Branch::pad(format!("Pad {}", i + 1), i as u8);
                let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
                if loaded.contains(&i) {
                    sampler.set_sample_file("noise.wav");
                }
                pad.devices.push(sampler);
                pad
            })
            .collect();
        let mut builder = ProjectBuilder::new().midi_track(1, "Drums");
        builder = builder.with(|p| {
            if let Some(channel) = p.channel_mut(ChannelId(1)) {
                channel.devices = vec![Device::drum_kit("Drum Kit", pads)];
            }
        });
        builder.build()
    };
    let mut renderer = Renderer::build(
        &project(&[]),
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut block = vec![0.0f32; BLOCK * 2];
    for _ in 0..3 {
        renderer.process(&mut block);
    }
    // Load one pad, clear it, load sixteen: each graph swap is applied in the next process.
    let loaded_one = project(&[127]);
    controller.update(&loaded_one).unwrap();
    let counted = allocation_counter::measure(|| {
        renderer.process(&mut block);
    });
    assert_eq!(counted.count_total, 0, "activating a pad allocates nothing on the render thread");
    let cleared = project(&[]);
    controller.update(&cleared).unwrap();
    let counted = allocation_counter::measure(|| {
        renderer.process(&mut block);
    });
    assert_eq!(counted.count_total, 0, "clearing a pad allocates nothing on the render thread");
    let loaded_sixteen = project(&std::array::from_fn::<usize, 16, _>(|i| i));
    controller.update(&loaded_sixteen).unwrap();
    let counted = allocation_counter::measure(|| {
        renderer.process(&mut block);
    });
    assert_eq!(counted.count_total, 0, "activating sixteen pads allocates nothing on the render thread");
    // A pad move, undo and redo update which pads are active through the same swap.
    let mut moved = loaded_sixteen.clone();
    moved.channel_mut(ChannelId(1)).unwrap().devices[0].as_group_mut().unwrap().branches.swap(0, 127);
    controller.update(&moved).unwrap();
    let counted = allocation_counter::measure(|| {
        renderer.process(&mut block);
    });
    assert_eq!(counted.count_total, 0, "moving an active pad allocates nothing on the render thread");
    controller.update(&loaded_sixteen).unwrap();
    let counted = allocation_counter::measure(|| {
        renderer.process(&mut block);
    });
    assert_eq!(counted.count_total, 0, "undoing a pad move allocates nothing on the render thread");
    controller.update(&moved).unwrap();
    let counted = allocation_counter::measure(|| {
        renderer.process(&mut block);
    });
    assert_eq!(counted.count_total, 0, "redoing a pad move allocates nothing on the render thread");
}
