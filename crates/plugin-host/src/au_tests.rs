// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::audio::Block;

#[test]
fn a_four_character_code_round_trips() {
    assert_eq!(fourcc("aufx").unwrap_or(0), 0x6175_6678);
    assert_eq!(fourcc("61756678").unwrap_or(0), 0x6175_6678);
    assert!(fourcc("au").is_err());
    assert!(fourcc("not-a-code").is_err());
}

#[test]
fn a_spec_names_a_component_description() {
    let description = parse_spec("au:aufx/lpas/appl").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(description.componentType, 0x6175_6678);
    assert_eq!(description.componentSubType, 0x6C70_6173);
    assert_eq!(description.componentManufacturer, 0x6170_706C);
    assert!(parse_spec("au:aufx/lpas").is_err());
    assert!(parse_spec("au:aufx/lpas/appl/extra").is_err());
}

#[test]
fn a_system_audio_unit_renders_and_lists_its_parameters() {
    let context = Box::new(RenderContext::new(2));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    assert_eq!(unit.output_channels, 2);
    assert!(!unit.parameter_ids.is_empty(), "AULowpass has parameters");
    let params = unit.params();
    assert!(!params.is_empty());
    assert!(params.iter().all(|param| param.max >= param.min));

    let mut block = AuBlock::new(&unit, context_pointer, 2);
    let input = [0.25f32; 128];
    let mut output = [0.0f32; 128];
    block.process(&input, &[], &mut output);
    assert!(output.iter().any(|sample| sample.abs() > 0.0), "the low-pass passed the input");
}

#[test]
fn a_state_round_trips_through_class_info() {
    let context = Box::new(RenderContext::new(2));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let mut unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let id = *unit.parameter_ids.first().unwrap_or_else(|| panic!("AULowpass has no parameters"));
    let before = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    let state = unit.state().unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.is_empty());
    let info = unit.parameter_info(id).unwrap_or_else(|e| panic!("{e}"));
    let other =
        if (before - info.maxValue).abs() > (before - info.minValue).abs() { info.minValue } else { info.maxValue };
    unit.set_param(id, f64::from(other)).unwrap_or_else(|e| panic!("{e}"));
    unit.set_state(&state).unwrap_or_else(|e| panic!("{e}"));
    let after = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    assert!((after - before).abs() < f32::EPSILON, "the parameter came back: {before} != {after}");
}

#[test]
fn a_system_audio_unit_publishes_its_cocoa_editor() {
    let context = Box::new(RenderContext::new(2));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let (path, class) = cocoa_view_info(unit.raw).unwrap_or_else(|e| panic!("{e}"));
    assert!(path.ends_with("CoreAudioAUUI.bundle"), "{path}");
    assert!(!class.is_empty(), "its view factory has a name");
}

#[test]
fn a_parameter_event_reaches_the_audio_unit_at_its_frame() {
    let context = Box::new(RenderContext::new(2));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let id = *unit.parameter_ids.first().unwrap_or_else(|| panic!("AULowpass has no parameters"));
    let info = unit.parameter_info(id).unwrap_or_else(|e| panic!("{e}"));
    let target = f64::from(info.maxValue);
    let mut block = AuBlock::new(&unit, context_pointer, 2);
    let input = [0.25f32; 128];
    let mut output = [0.0f32; 128];
    let event = Event { frame: 0, note: -1, kind: EventKind::Param { id, value: target as f32 } };
    block.process(&input, &[event], &mut output);
    let after = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    assert!((f64::from(after) - target).abs() < 1e-6, "the parameter moved to {after}, not {target}");
}
