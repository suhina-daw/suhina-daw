// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Golden render: a fixed MIDI phrase through the Double Bass on the Waveguide engine at 48 kHz.

use std::path::PathBuf;

use super::*;
use suhina_device_api::{Device, NoteEvent, ProcessContext, controller};

const SR: f64 = 48_000.0;
const FRAMES: usize = 48_000;
const KEEP_EVERY: usize = 16;
const TOLERANCE: f32 = 1e-5;

fn render_phrase() -> Vec<f32> {
    let mut device = DoubleBass::with_rate(SR).expect("48 kHz is a supported rate");
    let engine = INFO.param_index("engine").expect("engine parameter");
    device.set_param(engine, 0.0);
    let events: [(usize, NoteEvent); 8] = [
        (0, NoteEvent::On { key: 43, velocity: 0.85 }),
        (8_000, NoteEvent::On { key: 38, velocity: 0.75 }),
        (16_000, NoteEvent::Controller { number: controller::MODULATION, value: 0.45 }),
        (20_000, NoteEvent::Off { key: 38, velocity: 0.4 }),
        (28_000, NoteEvent::Off { key: 43, velocity: 0.5 }),
        (30_000, NoteEvent::On { key: 28, velocity: 0.8 }),
        (38_000, NoteEvent::Off { key: 28, velocity: 0.4 }),
        (40_000, NoteEvent::AllNotesOff),
    ];
    let mut full = vec![0.0f32; FRAMES * 2];
    let mut next_event = 0;
    let mut frame = 0usize;
    while frame < FRAMES {
        while let Some((at, event)) = events.get(next_event)
            && *at <= frame
        {
            Device::event(&mut device, *event);
            next_event += 1;
        }
        let until = events.get(next_event).map_or(FRAMES, |(at, _)| (*at).min(FRAMES));
        let end = until.min(FRAMES);
        let mut cursor = frame;
        while cursor < end {
            let size = (end - cursor).min(256);
            let block = &mut full[cursor * 2..(cursor + size) * 2];
            device.process(&ProcessContext { tempo: 120.0, beat: cursor as f64 / SR * 2.0, playing: true }, block);
            cursor += size;
        }
        frame = end;
    }
    let mut kept = Vec::with_capacity((FRAMES / KEEP_EVERY + 1) * 2);
    for i in (0..FRAMES).step_by(KEEP_EVERY) {
        kept.push(full[i * 2]);
        kept.push(full[i * 2 + 1]);
    }
    kept
}

#[test]
fn the_default_patch_render_matches_its_golden_file() {
    let rendered = render_phrase();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/default.f32");
    if std::env::var_os("SUHINA_DOUBLE_BASS_BLESS").is_some() {
        let mut bytes = Vec::with_capacity(rendered.len() * 4);
        for sample in &rendered {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        std::fs::write(&path, bytes).expect("write golden");
        return;
    }
    let bytes = std::fs::read(&path).expect("golden file exists");
    assert_eq!(bytes.len(), rendered.len() * 4, "golden file length");
    let mut worst = 0.0f32;
    for (index, sample) in rendered.iter().enumerate() {
        let expected =
            f32::from_le_bytes([bytes[index * 4], bytes[index * 4 + 1], bytes[index * 4 + 2], bytes[index * 4 + 3]]);
        worst = worst.max((*sample - expected).abs());
    }
    assert!(worst <= TOLERANCE, "golden render differs by {worst}");
}
