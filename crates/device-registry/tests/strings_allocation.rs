// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bowed-string devices prepare their engine state at construction and `prepare`; events,
//! parameter changes, `process` and `reset` allocate and free nothing on the audio thread.

use suhina_device_api::{NoteEvent, ProcessContext, controller};
use suhina_device_registry::create;

const KEYS: [(&str, [u8; 4]); 4] = [
    ("violin", [55, 62, 69, 76]),
    ("viola", [48, 55, 62, 69]),
    ("cello", [36, 43, 50, 57]),
    ("double-bass", [24, 31, 38, 45]),
];

#[test]
fn bowed_string_render_events_and_reset_allocate_and_free_nothing() {
    for (id, keys) in KEYS {
        for rate in [48_000.0, 44_100.0] {
            let mut device = create(id, rate).unwrap_or_else(|| panic!("{id} is not made at {rate} Hz"));
            let params = device.info().params.clone();
            let mut buffer = [0.0f32; 256];
            let context = ProcessContext::default();
            let counted = allocation_counter::measure(|| {
                device.reset();
                for (index, parameter) in params.iter().enumerate() {
                    device.set_param(index, parameter.min);
                }
                for &key in &keys {
                    device.event(NoteEvent::On { key, velocity: 0.8 });
                }
                device.event(NoteEvent::Controller { number: controller::MODULATION, value: 0.5 });
                device.event(NoteEvent::Controller { number: 11, value: 0.6 });
                device.event(NoteEvent::PitchBend(0.5));
                device.event(NoteEvent::Pressure(0.4));
                device.process(&context, &mut buffer);

                for (index, parameter) in params.iter().enumerate() {
                    device.set_param(index, parameter.max);
                }
                device.event(NoteEvent::Controller { number: 120, value: 1.0 });
                for &key in &keys {
                    device.event(NoteEvent::On { key, velocity: 0.8 });
                }
                device.process(&context, &mut buffer);
                device.event(NoteEvent::Controller { number: 120, value: 1.0 });
                device.process(&context, &mut buffer);
                device.event(NoteEvent::Instance {
                    id: suhina_device_api::NoteInstanceId::from_parts(1, 1).expect("note id"),
                    event: suhina_device_api::NoteInstanceEvent::Off { key: keys[0], velocity: 0.0 },
                });
                device.process(&context, &mut buffer);
                let pizzicato = params.iter().position(|p| p.id == "pizzicato").expect("pizzicato parameter");
                let articulation = params.iter().position(|p| p.id == "articulation").expect("articulation parameter");
                let harmonic = params.iter().position(|p| p.id == "harmonic").expect("harmonic parameter");
                device.set_param(pizzicato, 0.0);
                device.set_param(harmonic, 0.0);
                for choice in 0..=7 {
                    device.set_param(articulation, f64::from(choice));
                    for &key in &keys {
                        device.event(NoteEvent::On { key, velocity: 0.8 });
                    }
                    // Cross the baked loop boundary on a held recorded note.
                    let blocks = if choice == 6 { 1_100 } else { 2 };
                    for _ in 0..blocks {
                        device.process(&context, &mut buffer);
                    }
                    for &key in &keys {
                        device.event(NoteEvent::Off { key, velocity: 0.0 });
                    }
                    device.process(&context, &mut buffer);
                }
                device.reset();
                device.process(&context, &mut buffer);
            });
            assert_eq!(counted.count_total, 0, "{id} at {rate} Hz allocated: {counted:?}");
            assert_eq!(counted.count_current, 0, "{id} at {rate} Hz freed state: {counted:?}");
        }
    }
}
