// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::audio::Block;
use objc2_audio_toolbox::AUParameterSet;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

#[test]
fn a_four_character_code_round_trips() {
    assert_eq!(fourcc("aufx").unwrap_or(0), 0x6175_6678);
    assert_eq!(fourcc("61756678").unwrap_or(0), 0x6175_6678);
    assert!(fourcc("au").is_err());
    assert!(fourcc("not-a-code").is_err());
}

#[test]
fn a_spec_names_a_component_description() {
    let (description, v3) = parse_spec("au:aufx/lpas/appl").unwrap_or_else(|e| panic!("{e}"));
    assert!(!v3);
    assert_eq!(description.componentType, 0x6175_6678);
    assert_eq!(description.componentSubType, 0x6C70_6173);
    assert_eq!(description.componentManufacturer, 0x6170_706C);
    assert!(parse_spec("au:aufx/lpas").is_err());
    assert!(parse_spec("au:aufx/lpas/appl/extra").is_err());
    let (description, v3) = parse_spec("au3:ausp/axsr/appl").unwrap_or_else(|e| panic!("{e}"));
    assert!(v3);
    assert_eq!(description.componentType, 0x6175_7370);
    assert_eq!(description.componentSubType, 0x6178_7372);
    assert_eq!(description.componentManufacturer, 0x6170_706C);
}

#[test]
fn an_audio_components_entry_that_is_not_a_dictionary_is_skipped() {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSArray, NSDictionary, NSString};
    let keys: Vec<Retained<NSString>> =
        ["type", "subtype", "manufacturer"].iter().map(|key| NSString::from_str(key)).collect();
    let values: Vec<Retained<NSString>> =
        ["aufx", "lpas", "appl"].iter().map(|value| NSString::from_str(value)).collect();
    let key_refs: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    let value_refs: Vec<&NSString> = values.iter().map(|value| &**value).collect();
    let dict = NSDictionary::from_slices(&key_refs, &value_refs);
    let bad = NSString::from_str("not a dictionary");
    // SAFETY: both objects are Foundation objects; the array only needs `AnyObject`.
    let bad: Retained<AnyObject> = unsafe { Retained::cast_unchecked(bad) };
    // SAFETY: as above; the dictionary is a dictionary at runtime.
    let dict: Retained<AnyObject> = unsafe { Retained::cast_unchecked(dict) };
    let components = NSArray::from_retained_slice(&[bad, dict]);
    assert_eq!(audio_component_triples(&components, ""), ["aufx/lpas/appl"]);
}

#[test]
fn a_system_audio_unit_renders_and_lists_its_parameters() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    assert_eq!(unit.output_channels.first().copied(), Some(2));
    assert!(unit.input_buses >= 1, "AULowpass has an input bus");
    assert_eq!(unit.output_buses, 1, "AULowpass has one output bus");
    assert!(!unit.parameter_ids.is_empty(), "AULowpass has parameters");
    let params = unit.params();
    assert!(!params.is_empty());
    assert!(params.iter().all(|param| param.max >= param.min));
    assert!(params.iter().all(|param| param.steps == 0 && !param.list), "AULowpass's parameters are continuous");

    let mut block = AuBlock::new(&unit, context_pointer, 2);
    let input = [0.25f32; 128];
    let mut output = [0.0f32; 128];
    block.process(&input, &[], &mut output);
    assert!(output.iter().any(|sample| sample.abs() > 0.0), "the low-pass passed the input");
}

#[test]
fn a_state_round_trips_through_class_info() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let mut unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let id = *unit.parameter_ids.first().unwrap_or_else(|| panic!("AULowpass has no parameters"));
    let before = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    let state = unit.state().unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.is_empty());
    let info = unit.parameter_info(id).unwrap_or_else(|e| panic!("{e}"));
    // Move to the endpoint farther from where the parameter started, so a state that changes
    // nothing cannot pass the restoration check below.
    let other =
        if (before - info.maxValue).abs() > (before - info.minValue).abs() { info.maxValue } else { info.minValue };
    unit.set_param(id, f64::from(other)).unwrap_or_else(|e| panic!("{e}"));
    let changed = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    assert!((changed - before).abs() > f32::EPSILON, "the parameter did not move: {before} -> {changed}");
    unit.set_state(&state).unwrap_or_else(|e| panic!("{e}"));
    let after = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    assert!((after - before).abs() < f32::EPSILON, "the parameter came back: {before} != {after}");
}

#[test]
fn a_mono_bus_is_tried_after_stereo_and_before_giving_up() {
    assert_eq!(format_candidates(None), [2, 1]);
    assert_eq!(format_candidates(Some(1)), [2, 1]);
    assert_eq!(format_candidates(Some(6)), [2, 6, 1]);
}

#[test]
fn a_system_audio_unit_publishes_its_cocoa_editor() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let (path, classes) = cocoa_view_info(unit.raw).unwrap_or_else(|e| panic!("{e}"));
    assert!(path.ends_with("CoreAudioAUUI.bundle"), "{path}");
    assert!(!classes.is_empty(), "its view factory has a name");
}

#[test]
fn a_parameter_event_reaches_the_audio_unit_at_its_frame() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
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

#[test]
fn the_host_clock_follows_a_blocks_transport() {
    let mut clock = HostClock { sample_rate: 48_000.0, ..HostClock::default() };
    let events = [
        Event::transport(true, 48_000),
        Event::tempo(90.0),
        Event::beat(8.5),
        Event::bar(2, 8.0, 4, 4),
        Event::cycle(true, 4.0, 12.0),
    ];
    clock.follow(&events, 512);
    assert!(clock.playing);
    assert_eq!(clock.position, 48_000.0);
    assert_eq!(clock.tempo, 90.0);
    assert_eq!(clock.beat, 8.5);
    assert_eq!(clock.bar_start, 8.0);
    assert_eq!((clock.numerator, clock.denominator), (4, 4));
    assert!(clock.cycling);
    assert_eq!((clock.cycle_start, clock.cycle_end), (4.0, 12.0));
    assert!(clock.changed, "the transport started");
    assert_eq!(clock.samples_to_next_beat(), 16_000);

    // The next block follows, so it is no change; a jump and a stop are.
    clock.changed = false;
    clock.follow(&[Event::transport(true, 48_512)], 512);
    assert!(!clock.changed);
    clock.follow(&[Event::transport(true, 96_000)], 512);
    assert!(clock.changed);
    clock.changed = false;
    clock.follow(&[Event::transport(false, 96_512)], 512);
    assert!(clock.changed);
    assert!(!clock.playing);
    clock.follow(&[Event::cycle(false, 0.0, 0.0)], 512);
    assert!(!clock.cycling, "the loop turned off");
    assert_eq!((clock.cycle_start, clock.cycle_end), (0.0, 0.0));
}

#[test]
fn the_host_clock_converts_the_next_beat_at_its_sample_rate() {
    let clock = HostClock { sample_rate: 48_000.0, tempo: 120.0, beat: 0.5, ..HostClock::default() };
    assert_eq!(clock.samples_to_next_beat(), 12_000);
    let clock = HostClock { sample_rate: 96_000.0, ..clock };
    assert_eq!(clock.samples_to_next_beat(), 24_000, "a new rate reaches the next beat's offset");
}

#[test]
fn the_host_callbacks_read_the_clock() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let clock = HostClock {
        sample_rate: 48_000.0,
        tempo: 90.0,
        beat: 8.5,
        bar_start: 8.0,
        numerator: 4,
        denominator: 4,
        playing: true,
        position: 48_000.0,
        cycling: true,
        cycle_start: 4.0,
        cycle_end: 12.0,
        changed: true,
        last_position: 48_000.0,
        last_frames: 512,
    };
    // SAFETY: the context is this test's own box, and no other thread reads its clock here.
    let clock_pointer = unsafe { (*context_pointer).clock.get() };
    // SAFETY: as above; the pointer names the clock inside this test's context.
    unsafe {
        *clock_pointer = clock;
    }
    let user = context_pointer.cast::<c_void>();

    let (mut beat, mut tempo) = (0.0, 0.0);
    // SAFETY: this test's context is the callback's user data, and the outputs are writable.
    let status = unsafe { host_beat_and_tempo(user, &mut beat, &mut tempo) };
    assert_eq!((status, beat, tempo), (0, 8.5, 90.0));

    let (mut delta, mut numerator, mut denominator, mut downbeat) = (0, 0.0, 0, 0.0);
    // SAFETY: as above, with the musical time outputs.
    let status =
        unsafe { host_musical_time_location(user, &mut delta, &mut numerator, &mut denominator, &mut downbeat) };
    assert_eq!((status, delta, numerator, denominator, downbeat), (0, 16_000, 4.0, 4, 8.0));

    let (mut playing, mut changed, mut sample, mut cycling, mut start, mut end) = (0, 0, 0.0, 0, 0.0, 0.0);
    // SAFETY: as above, with the transport outputs.
    let status = unsafe {
        host_transport_state(user, &mut playing, &mut changed, &mut sample, &mut cycling, &mut start, &mut end)
    };
    assert_eq!((status, playing, changed, sample, cycling, start, end), (0, 1, 1, 48_000.0, 1, 4.0, 12.0));
    // The change is told once.
    let mut again = 0;
    // SAFETY: as above, for the changed flag alone.
    let status = unsafe {
        host_transport_state(
            user,
            std::ptr::null_mut(),
            &mut again,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!((status, again), (0, 0));
}

#[test]
fn a_parameter_moved_as_an_editor_does_is_reported() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let mut unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let id = *unit.parameter_ids.first().unwrap_or_else(|| panic!("AULowpass has no parameters"));
    let info = unit.parameter_info(id).unwrap_or_else(|e| panic!("{e}"));
    let before = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    let target =
        if (before - info.maxValue).abs() > (before - info.minValue).abs() { info.minValue } else { info.maxValue };
    let parameter =
        AudioUnitParameter { mAudioUnit: unit.raw, mParameterID: id, mScope: kAudioUnitScope_Global, mElement: 0 };
    // SAFETY: a live unit and one of its parameters; this is how an AU's editor moves a value.
    let status = unsafe { AUParameterSet(null_mut(), null_mut(), NonNull::from(&parameter), target, 0) };
    assert_eq!(status, 0);
    let changes = unit.take_parameter_changes();
    assert!(
        changes.iter().any(|(changed, value)| *changed == id && (*value - f64::from(target)).abs() < 1e-6),
        "the listener reported {changes:?}, not parameter {id} at {target}"
    );
}

static EDITOR_CALLS: AtomicUsize = AtomicUsize::new(0);
static EDITOR_VALUE: AtomicU32 = AtomicU32::new(0);

/// What an open editor's own parameter listener sees, as its view would.
unsafe extern "C-unwind" fn editor_heard(
    _user_data: *mut c_void,
    _object: *mut c_void,
    _parameter: NonNull<AudioUnitParameter>,
    value: f32,
) {
    EDITOR_VALUE.store(value.to_bits(), Ordering::Relaxed);
    EDITOR_CALLS.fetch_add(1, Ordering::Relaxed);
}

/// A value the host sets must reach a listener the editor made, or an open AUv2 view shows the
/// old value while the sound follows.
#[test]
fn a_host_set_reaches_an_open_editors_listener() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let mut unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let id = *unit.parameter_ids.first().unwrap_or_else(|| panic!("AULowpass has no parameters"));
    let info = unit.parameter_info(id).unwrap_or_else(|e| panic!("{e}"));
    let before = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    let target =
        if (before - info.maxValue).abs() > (before - info.minValue).abs() { info.minValue } else { info.maxValue };
    let parameter =
        AudioUnitParameter { mAudioUnit: unit.raw, mParameterID: id, mScope: kAudioUnitScope_Global, mElement: 0 };
    let mut listener: AUParameterListenerRef = null_mut();
    // SAFETY: the callback is this test's, its data is the static above, and the output is this
    // function's own storage.
    let status = unsafe {
        AUListenerCreate(Some(editor_heard), NonNull::dangling(), None, None, 0.0, NonNull::from(&mut listener))
    };
    assert_eq!(status, 0);
    assert!(!listener.is_null());
    // SAFETY: a live listener this test owns and one parameter of the live unit.
    let status = unsafe { AUListenerAddParameter(listener, null_mut(), NonNull::from(&parameter)) };
    assert_eq!(status, 0);
    EDITOR_CALLS.store(0, Ordering::Relaxed);
    unit.set_parameter_value(id, target).unwrap_or_else(|e| panic!("{e}"));
    // SAFETY: the listener this test made, not yet disposed.
    let _ = unsafe { AUListenerDispose(listener) };
    assert_eq!(EDITOR_CALLS.load(Ordering::Relaxed), 1, "the editor's listener heard no set of parameter {id}");
    assert_eq!(f32::from_bits(EDITOR_VALUE.load(Ordering::Relaxed)), target);
}

/// An editor that calls `AudioUnitSetParameter` directly bypasses the listener; the poll finds
/// the value it set.
#[test]
fn a_parameter_moved_without_the_listener_is_found_by_the_editor_poll() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let mut unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let id = *unit.parameter_ids.first().unwrap_or_else(|| panic!("AULowpass has no parameters"));
    let info = unit.parameter_info(id).unwrap_or_else(|e| panic!("{e}"));
    let before = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    let target =
        if (before - info.maxValue).abs() > (before - info.minValue).abs() { info.minValue } else { info.maxValue };
    unit.set_parameter_value(id, target).unwrap_or_else(|e| panic!("{e}"));
    let after = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    assert!(unit.take_parameter_changes().is_empty(), "the host's own set is not reported back through its listener");
    let polled = unit.poll_parameter_changes();
    assert!(
        polled.iter().any(|(changed, value)| *changed == id && (*value - f64::from(target)).abs() < 1e-6),
        "the poll found {polled:?}; parameter {id} is {after}, wanted {target}"
    );
}

#[test]
fn a_latency_change_is_reported_once() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let mut unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    assert_eq!(unit.take_latency_change(), None);
    // Pretend the engine knew another latency, as a unit that changed it would leave it.
    unit.latency = 1;
    let watch = NonNull::from(&*unit.latency_watch).cast::<c_void>();
    // SAFETY: the unit's own watch, and the unit is live.
    unsafe {
        latency_changed(watch, unit.raw, kAudioUnitProperty_Latency, kAudioUnitScope_Global, 0);
    }
    assert_eq!(unit.take_latency_change(), Some(0), "AULowpass reports no latency");
    assert_eq!(unit.take_latency_change(), None, "told once");
}

#[test]
fn the_host_callbacks_are_installed_on_the_unit() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let callbacks =
        get_property::<HostCallbackInfo>(unit.raw, kAudioUnitProperty_HostCallbacks, kAudioUnitScope_Global, 0)
            .unwrap_or_else(|| panic!("AULowpass did not keep the host callbacks"));
    assert!(callbacks.beatAndTempoProc.is_some());
    assert!(callbacks.musicalTimeLocationProc.is_some());
    assert!(callbacks.transportStateProc.is_some());
    assert!(callbacks.transportStateProc2.is_some());
}

#[test]
fn a_block_sets_the_song_place_before_the_render() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let mut block = AuBlock::new(&unit, context_pointer, 2);
    let mut output = [0.0f32; 128];
    let events = [Event::transport(true, 48_000), Event::tempo(90.0), Event::beat(8.5), Event::bar(2, 8.0, 4, 4)];
    block.process(&[0.0f32; 128], &events, &mut output);
    let user = context_pointer.cast::<c_void>();
    let (mut beat, mut tempo) = (0.0, 0.0);
    // SAFETY: this test's own context, and writable outputs.
    let status = unsafe { host_beat_and_tempo(user, &mut beat, &mut tempo) };
    assert_eq!((status, beat, tempo), (0, 8.5, 90.0));
    let (mut playing, mut changed, mut sample, mut cycling, mut start, mut end) = (0, 0, 0.0, 0, 0.0, 0.0);
    // SAFETY: as above, with the transport outputs.
    let status = unsafe {
        host_transport_state(user, &mut playing, &mut changed, &mut sample, &mut cycling, &mut start, &mut end)
    };
    assert_eq!((status, playing, changed, sample, cycling), (0, 1, 1, 48_000.0, 0));
}

#[test]
fn an_automated_parameter_is_not_reported_back() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let mut unit = Unit::open("au:aufx/lpas/appl", 48_000.0, 64, context_pointer)
        .unwrap_or_else(|e| panic!("AULowpass did not open: {e}"));
    let id = *unit.parameter_ids.first().unwrap_or_else(|| panic!("AULowpass has no parameters"));
    let info = unit.parameter_info(id).unwrap_or_else(|e| panic!("{e}"));
    let before = unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}"));
    let target =
        if (before - info.maxValue).abs() > (before - info.minValue).abs() { info.minValue } else { info.maxValue };
    let mut block = AuBlock::new(&unit, context_pointer, 2);
    let mut output = [0.0f32; 128];
    let event = Event::param(0, id, target);
    block.process(&[0.25f32; 128], &[event], &mut output);
    assert!(unit.take_parameter_changes().is_empty(), "automation is the engine's own move");
    assert!(unit.poll_parameter_changes().is_empty(), "the poll does not echo automation");
    assert!((unit.parameter_value(id).unwrap_or_else(|e| panic!("{e}")) - target).abs() < 1e-6);
}

/// The view factory's `AudioComponentInstance` argument checks this type code.
#[test]
fn the_view_factory_instance_has_the_component_instance_record_type() {
    assert!(ComponentInstanceRecord::ENCODING_REF.equivalent_to_str("^{ComponentInstanceRecord=[1q]}"));
}

#[test]
fn a_parameter_value_is_clamped_without_trusting_its_bounds() {
    assert_eq!(clamped_value(0.0, 1.0, 2.0), Some(1.0));
    assert_eq!(clamped_value(1.0, 0.0, -1.0), Some(0.0), "reversed bounds still name a range");
    assert_eq!(clamped_value(f64::NAN, f64::NAN, 0.5), None, "NaN bounds never reach clamp");
    assert_eq!(clamped_value(0.0, f64::NAN, 0.5), None);
    assert_eq!(clamped_value(0.0, 1.0, f64::INFINITY), None, "a value must be a number");
}

#[test]
fn only_a_matching_value_name_list_steps_a_parameter() {
    assert_eq!(value_steps(2, 0.0, 1.0), (1, true), "a two-value 0..1 parameter is a switch");
    assert_eq!(value_steps(4, 0.0, 3.0), (3, true), "four values over 0..3");
    assert_eq!(value_steps(0, 0.0, 1.0), (0, false), "no names: a slider");
    assert_eq!(value_steps(100, 0.0, 1.0), (0, false), "display strings are not a list of choices");
    assert_eq!(value_steps(2, 0.0, 10.0), (0, false), "the names do not match the range");
}

#[test]
fn instruments_and_music_effects_hear_midi() {
    assert!(takes_midi(kAudioUnitType_MusicDevice));
    assert!(takes_midi(kAudioUnitType_MusicEffect));
    assert!(!takes_midi(kAudioUnitType_Effect));
}

#[test]
#[allow(clippy::multiple_unsafe_ops_per_block)] // the buffer list's fields are set as one setup
fn the_main_input_bus_hears_the_sound_and_a_sidechain_hears_the_key() {
    let context = Box::new(RenderContext::new(4, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let input: Vec<f32> = (0..8 * 4).map(|sample| sample as f32).collect();
    // SAFETY: this test's own context, and the input lives until the callbacks return.
    unsafe {
        *(*context_pointer).input.get() = input.as_ptr();
    }
    // SAFETY: as above, the frames the callback may copy.
    unsafe {
        *(*context_pointer).frames.get() = 8;
    }
    let mut left = vec![0.0f32; 8];
    let mut right = vec![0.0f32; 8];
    let mut buffers = AudioBuffers::new(2);
    let list = buffers.as_mut();
    // SAFETY: the list has room for two buffers, and both vectors outlive the calls.
    unsafe {
        (*list.as_ptr()).mNumberBuffers = 2;
        let first = (*list.as_ptr()).mBuffers.as_mut_ptr();
        (*first).mNumberChannels = 1;
        (*first).mDataByteSize = 8 * 4;
        (*first).mData = left.as_mut_ptr().cast();
        let second = first.add(1);
        (*second).mNumberChannels = 1;
        (*second).mDataByteSize = 8 * 4;
        (*second).mData = right.as_mut_ptr().cast();
    }
    let mut flags = AudioUnitRenderActionFlags(0);
    let mut timestamp = empty_timestamp();
    let user = NonNull::from(&*context).cast::<c_void>();
    let list_pointer = list.as_ptr();
    // SAFETY: this test's context and buffer list, and the callback writes only those buffers.
    unsafe {
        input_callback(user, NonNull::from(&mut flags), NonNull::from(&mut timestamp), 0, 8, list_pointer);
    }
    assert_eq!(left, [0.0, 4.0, 8.0, 12.0, 16.0, 20.0, 24.0, 28.0], "the main bus hears channels 1 and 2");
    assert_eq!(right, [1.0, 5.0, 9.0, 13.0, 17.0, 21.0, 25.0, 29.0]);

    left.fill(0.0);
    right.fill(0.0);
    // SAFETY: as above, now the first auxiliary bus.
    unsafe {
        input_callback(user, NonNull::from(&mut flags), NonNull::from(&mut timestamp), 1, 8, list_pointer);
    }
    assert_eq!(left, [2.0, 6.0, 10.0, 14.0, 18.0, 22.0, 26.0, 30.0], "the sidechain hears channels 3 and 4");
    assert_eq!(right, [3.0, 7.0, 11.0, 15.0, 19.0, 23.0, 27.0, 31.0]);

    // SAFETY: the first buffer still covers eight frames. Offer it as a mono main bus.
    unsafe {
        (*list_pointer).mNumberBuffers = 1;
        input_callback(user, NonNull::from(&mut flags), NonNull::from(&mut timestamp), 0, 8, list_pointer);
    }
    assert_eq!(left, [0.5, 4.5, 8.5, 12.5, 16.5, 20.5, 24.5, 28.5], "only the main pair is averaged");
}

#[test]
#[allow(clippy::multiple_unsafe_ops_per_block)] // the buffer list's fields are set as one setup
fn an_auxiliary_bus_is_silent_without_a_key() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    let context_pointer = (&*context as *const RenderContext).cast_mut();
    let input = [0.25f32; 16];
    // SAFETY: this test's own context, and the input lives until the callbacks return.
    unsafe {
        *(*context_pointer).input.get() = input.as_ptr();
    }
    // SAFETY: as above.
    unsafe {
        *(*context_pointer).frames.get() = 8;
    }
    let mut left = vec![1.0f32; 8];
    let mut right = vec![1.0f32; 8];
    let mut buffers = AudioBuffers::new(2);
    let list = buffers.as_mut();
    // SAFETY: the list has room for two buffers, and both vectors outlive the call.
    unsafe {
        (*list.as_ptr()).mNumberBuffers = 2;
        let first = (*list.as_ptr()).mBuffers.as_mut_ptr();
        (*first).mNumberChannels = 1;
        (*first).mDataByteSize = 8 * 4;
        (*first).mData = left.as_mut_ptr().cast();
        let second = first.add(1);
        (*second).mNumberChannels = 1;
        (*second).mDataByteSize = 8 * 4;
        (*second).mData = right.as_mut_ptr().cast();
    }
    let mut flags = AudioUnitRenderActionFlags(0);
    let mut timestamp = empty_timestamp();
    let user = NonNull::from(&*context).cast::<c_void>();
    // SAFETY: this test's context and buffer list, and the callback writes only those buffers.
    unsafe {
        input_callback(user, NonNull::from(&mut flags), NonNull::from(&mut timestamp), 1, 8, list.as_ptr());
    }
    assert_eq!(left, [0.0; 8]);
    assert_eq!(right, [0.0; 8]);
}

#[test]
fn an_au_v3_component_is_not_loaded_as_an_au_v2() {
    let (mut description, _) = parse_spec("au:aufx/lpas/appl").unwrap_or_else(|e| panic!("{e}"));
    assert!(!is_auv3(&description));
    description.componentFlags = AudioComponentFlags::IsV3AudioUnit.bits();
    assert!(is_auv3(&description));
    description.componentFlags = AudioComponentFlags::RequiresAsyncInstantiation.bits();
    assert!(is_auv3(&description));
}

#[test]
fn a_generator_is_an_instrument_and_a_music_device_is_too() {
    assert!(is_instrument_type(kAudioUnitType_MusicDevice));
    assert!(is_instrument_type(kAudioUnitType_Generator));
    assert!(!is_instrument_type(kAudioUnitType_Effect));
    assert!(!is_instrument_type(kAudioUnitType_MusicEffect));
}

#[test]
fn a_component_is_checked_against_the_processors_it_lists() {
    let current = current_arch().to_string();
    assert!(incompatible_reason(std::slice::from_ref(&current), "Thing").is_none());
    let other = if current == "arm64" { "x86_64" } else { "arm64" };
    let reason = incompatible_reason(&[other.to_string()], "Thing").unwrap_or_default();
    assert!(reason.contains("Thing") && reason.contains(other) && reason.contains(&current), "{reason}");
    assert!(incompatible_reason(&[], "Thing").is_some(), "an empty list names no supported processor");
}

/// The header of a one-architecture Mach-O file, as `suhina_plugins::arch` reads it.
fn macho(cputype: u32) -> Vec<u8> {
    let mut bytes = 0xCAFE_BABE_u32.to_be_bytes().to_vec();
    bytes.extend(1u32.to_be_bytes());
    bytes.extend(cputype.to_be_bytes());
    bytes.extend([0u8; 16]);
    bytes
}

#[test]
fn a_known_bundle_names_its_processors_without_the_registry() {
    let here = suhina_plugins::arch::Arch::this_program().unwrap_or(suhina_plugins::arch::Arch::Arm64);
    let (cputype, other) = match here {
        suhina_plugins::arch::Arch::Arm64 => (0x0100_000C, 0x0100_0007),
        _ => (0x0100_0007, 0x0100_000C),
    };
    let dir = std::env::temp_dir().join(format!("suhina-au-bundle-arch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bundle = dir.join("Thing.component");
    std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
    std::fs::write(bundle.join("Contents/MacOS/Thing"), macho(cputype)).unwrap();
    let architectures = bundle_architectures(&bundle).unwrap_or_default();
    assert_eq!(architectures, [here], "the bundle's own executable says what it runs on");
    assert!(incompatible_architectures(&architectures, "Thing").is_none());

    std::fs::write(bundle.join("Contents/MacOS/Thing"), macho(other)).unwrap();
    let foreign = bundle_architectures(&bundle).unwrap_or_default();
    let reason = incompatible_architectures(&foreign, "Thing").unwrap_or_default();
    assert!(reason.contains("Thing") && reason.contains("this Mac runs"), "{reason}");
    assert!(bundle_architectures(&dir.join("Missing.component")).is_none(), "the registry is asked instead");
    let _ = std::fs::remove_dir_all(&dir);
}
