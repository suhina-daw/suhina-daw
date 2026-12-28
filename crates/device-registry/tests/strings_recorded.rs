// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Exercise the public device menu and note path, including the original defaults.

use suhina_device_api::{Device, NoteEvent, ProcessContext};
use suhina_device_registry::create;

fn render(device: &mut dyn Device, key: u8) -> Vec<f32> {
    device.reset();
    device.event(NoteEvent::On { key, velocity: 0.8 });
    let mut output = vec![0.0; 48_000];
    for block in output.chunks_mut(512) {
        device.process(&ProcessContext::default(), block);
    }
    output
}

#[test]
fn recorded_is_opt_in_and_keeps_the_synthesis_controls_out_of_the_take() {
    for (id, key) in [("violin", 69), ("viola", 62), ("cello", 50), ("double-bass", 40)] {
        let mut device = create(id, 48_000.0).unwrap();
        let d = device.as_mut();
        let articulation = d.info().param_index("articulation").unwrap();
        assert_eq!(d.param(articulation), Some(0.0));
        assert_eq!(d.info().params[articulation].max, 7.0);
        let original = render(d, key);
        d.set_param(articulation, 6.0);
        let recorded = render(d, key);
        assert!(recorded != original);
        d.set_param(articulation, 7.0);
        let short = render(d, key);
        assert!(short != recorded && short != original);
        assert!(short.iter().any(|x| x.abs() > 0.01));
        assert!(recorded.iter().any(|x| x.abs() > 0.01));
        d.set_param(articulation, 0.0);
        assert!(render(d, key) == original, "{id} did not return to Auto");
        d.set_param(articulation, 6.0);
        for name in ["bow_noise", "bridge_distance", "vibrato_depth"] {
            let param = d.info().param_index(name).unwrap();
            d.set_param(param, d.info().params[param].max);
        }
        assert!(render(d, key) == recorded, "{id} added synthetic motion");
    }
}
