// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// The test setup writes several fields of a buffer list and reads them back as one step.
#![allow(clippy::multiple_unsafe_ops_per_block)]

use std::collections::HashMap;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use objc2::runtime::Bool;
use objc2_audio_toolbox::{AUHostTransportStateFlags, AUParameterAutomationEvent, AUParameterAutomationEventType};
use objc2_core_audio_types::AudioTimeStamp;
use objc2_foundation::NSInteger;

use crate::au::{AudioBuffers, RenderContext};
use crate::planar::Planar;

use super::{ParameterWatch, PullInfo, assign_parameter_ids, fill_musical_context, fill_transport_state, pull_input};

fn automation(value: f32) -> AUParameterAutomationEvent {
    automation_at(10, value, AUParameterAutomationEventType::Value)
}

fn automation_at(address: u64, value: f32, event_type: AUParameterAutomationEventType) -> AUParameterAutomationEvent {
    AUParameterAutomationEvent { hostTime: 0, address, value, eventType: event_type, reserved: 0 }
}

fn timestamp(sample_time: f64) -> AudioTimeStamp {
    AudioTimeStamp {
        mSampleTime: sample_time,
        mHostTime: 0,
        mRateScalar: 1.0,
        mWordClockTime: 0,
        mSMPTETime: objc2_core_audio_types::SMPTETime {
            mSubframes: 0,
            mSubframeDivisor: 0,
            mCounter: 0,
            mType: objc2_core_audio_types::SMPTETimeType(0),
            mFlags: objc2_core_audio_types::SMPTETimeFlags(0),
            mHours: 0,
            mMinutes: 0,
            mSeconds: 0,
            mFrames: 0,
        },
        mFlags: objc2_core_audio_types::AudioTimeStampFlags::SampleTimeValid,
        mReserved: 0,
    }
}

#[test]
fn a_wide_parameter_address_does_not_take_a_native_id() {
    let mut fallback = HashMap::new();
    let mut next = u32::MAX;
    let wide = 1u64 << 32;
    let ids = assign_parameter_ids(&[wide, 0], &[], &mut fallback, &mut next);
    assert_eq!(ids[&0], 0, "address 0 keeps its native ID");
    assert_ne!(ids[&wide], 0, "the wide address takes a fallback");
    // The same tree in another order keeps every ID on its address.
    let previous: Vec<(u32, u64)> = ids.iter().map(|(address, id)| (*id, *address)).collect();
    assert_eq!(assign_parameter_ids(&[0, wide], &previous, &mut fallback, &mut next), ids);
}

#[test]
fn an_input_pull_fills_a_null_buffer_from_the_planar_input() {
    let mut planar = Planar::new([2], 8);
    for (channel, samples) in planar.bus_mut(0).enumerate() {
        for (frame, sample) in samples.iter_mut().enumerate() {
            *sample = (channel * 10 + frame) as f32;
        }
    }
    let info = PullInfo { pointers: vec![planar.pointers(0)], channels: vec![2], frames: 8, start: 0.0 };
    let mut buffers = AudioBuffers::new(2);
    let list = buffers.as_mut();
    // SAFETY: the list has room for two buffers.
    unsafe { (*list.as_ptr()).mNumberBuffers = 2 };
    let mut flags = objc2_audio_toolbox::AudioUnitRenderActionFlags(0);
    let mut timestamp = timestamp(0.0);
    // SAFETY: the block gets a live info and buffer list, the list has room for its two
    // buffers, and the timestamp and flags are this test's own.
    let status = unsafe { pull_input(&info, NonNull::from(&mut flags), NonNull::from(&mut timestamp), 8, 0, list) };
    assert_eq!(status, 0);
    // SAFETY: the call wrote the first buffer's data pointer and size.
    let first = unsafe { &*(*list.as_ptr()).mBuffers.as_ptr() };
    assert!(!first.mData.is_null());
    assert_eq!(first.mDataByteSize, 32);
    let data = first.mData.cast::<f32>();
    for frame in 0..8 {
        // SAFETY: the pointer names this test's channel, eight samples long.
        assert_eq!(unsafe { *data.add(frame) }, frame as f32);
    }
}

#[test]
fn an_input_pull_starts_at_the_requested_sample_of_the_block() {
    let mut planar = Planar::new([2], 8);
    for (channel, samples) in planar.bus_mut(0).enumerate() {
        for (frame, sample) in samples.iter_mut().enumerate() {
            *sample = (channel * 10 + frame) as f32;
        }
    }
    // The block starts at sample 100; the unit asks for sample 102 and four frames.
    let info = PullInfo { pointers: vec![planar.pointers(0)], channels: vec![2], frames: 8, start: 100.0 };
    let mut buffers = AudioBuffers::new(2);
    let list = buffers.as_mut();
    // SAFETY: the list has room for two buffers.
    unsafe { (*list.as_ptr()).mNumberBuffers = 2 };
    let mut flags = objc2_audio_toolbox::AudioUnitRenderActionFlags(0);
    let mut timestamp = timestamp(102.0);
    // SAFETY: the block gets a live info and buffer list, and the timestamp and flags are this
    // test's own.
    let status = unsafe { pull_input(&info, NonNull::from(&mut flags), NonNull::from(&mut timestamp), 4, 0, list) };
    assert_eq!(status, 0);
    // SAFETY: the call wrote the first buffer's data pointer and size.
    let first = unsafe { &*(*list.as_ptr()).mBuffers.as_ptr() };
    assert_eq!(first.mDataByteSize, 16);
    let data = first.mData.cast::<f32>();
    for frame in 0..4 {
        // SAFETY: the pointer names this test's channel from sample 2, four samples long.
        assert_eq!(unsafe { *data.add(frame) }, (2 + frame) as f32);
    }
}

#[test]
fn a_parameter_moved_while_the_editor_is_idle_is_not_an_edit() {
    let watch = ParameterWatch::new(vec![1], vec![10], &[0.0], &[0.0]);
    watch.observe(10, 0.5);
    assert!(watch.take_changes().is_empty(), "the unit's own modulation is not an editor move");
    watch.set_editor_input(true);
    watch.observe(10, 0.7);
    assert_eq!(watch.take_changes(), [(1, f64::from(0.7f32))], "a move right after editor input is");
}

#[test]
fn a_move_while_the_engine_holds_the_parameter_is_still_an_edit() {
    let watch = ParameterWatch::new(vec![1], vec![10], &[0.0], &[0.0]);
    watch.set_editor_input(true);
    watch.set_engine_value(0, 0.5);
    watch.observe(10, 0.7);
    assert_eq!(watch.take_changes(), [(1, f64::from(0.7f32))], "the user's move is not the engine's echo");
    // The engine setting the value again is no edit, even right after the editor's input.
    watch.set_engine_value(0, 0.5);
    watch.observe(10, 0.5);
    assert!(watch.take_changes().is_empty());
}

#[test]
fn a_lane_scheduling_ignores_the_editors_old_value() {
    let watch = ParameterWatch::new(vec![1], vec![10], &[0.0], &[0.0]);
    assert!(watch.schedule_value(0, 0.5));
    assert!(!watch.schedule_value(0, 0.5), "the same value is not sent again");
    watch.observe_automation(&automation(-0.25));
    assert!(watch.take_changes().is_empty(), "the editor's old value is not a move while the lane schedules");
    // Once the engine stops feeding it and the hold is over, the editor counts again.
    watch.clear_scheduled();
    watch.clear_held();
    watch.observe_automation(&automation(0.7));
    assert_eq!(watch.take_changes(), [(1, f64::from(0.7f32))]);
    // A control set ends the lane's feed too.
    let watch = ParameterWatch::new(vec![1], vec![10], &[0.0], &[0.0]);
    assert!(watch.schedule_value(0, 0.5));
    watch.set_engine_value(0, 0.5);
    watch.clear_held();
    watch.observe_automation(&automation(0.8));
    assert_eq!(watch.take_changes(), [(1, f64::from(0.8f32))]);
}

#[test]
fn a_lane_on_one_parameter_does_not_keep_another_parameters_editor_out() {
    let watch = ParameterWatch::new(vec![1, 2], vec![10, 20], &[0.0, 0.0], &[0.0, 0.0]);
    let start = Instant::now();
    let mut last_fed = vec![start; 2];
    assert!(watch.schedule_value(0, 0.5));
    assert!(watch.schedule_value(1, 0.5));
    watch.expire_scheduled(start + Duration::from_secs(1), &mut last_fed);
    // Parameter 2 keeps playing; parameter 1 stops after that first feed.
    assert!(watch.schedule_value(1, 0.6));
    watch.expire_scheduled(start + Duration::from_secs(3), &mut last_fed);
    watch.set_editor_input(true);
    // Parameter 1's hold has expired while parameter 2 keeps the shared hold alive, so its
    // editor's move is reported.
    watch.observe_automation(&automation_at(10, 0.7, AUParameterAutomationEventType::Value));
    assert_eq!(watch.take_changes(), [(1, f64::from(0.7f32))]);
    // Parameter 2 is still fed, so a value unlike its engine value and history stays out.
    assert!(!watch.schedule_value(1, 0.6), "a repeated feed value is deduplicated");
    watch.observe_automation(&automation_at(20, 0.9, AUParameterAutomationEventType::Value));
    assert!(watch.take_changes().is_empty());
    // The lane's first value after it stopped is sent again, even at its old final value.
    assert!(watch.schedule_value(0, 0.5));
}

#[test]
fn an_explicit_touch_can_return_to_an_older_engine_value() {
    let watch = ParameterWatch::new(vec![1], vec![10], &[0.25], &[0.0]);
    watch.set_engine_value(0, 0.5);
    watch.clear_held();
    // An ungestured sync back to 0.25 is the unit's old echo and is not reported.
    watch.observe_automation(&automation(0.25));
    assert!(watch.take_changes().is_empty());
    // The user takes the control and turns it back to 0.25: that is an edit, history or not.
    watch.observe_automation(&automation_at(10, 0.25, AUParameterAutomationEventType::Touch));
    assert_eq!(watch.take_changes(), [(1, 0.25)]);
}

#[test]
fn a_stepped_units_rounded_echo_is_not_an_edit() {
    let watch = ParameterWatch::new(vec![1], vec![10], &[0.3], &[1.0]);
    watch.set_editor_input(true);
    watch.set_engine_value(0, 0.3);
    // The unit reports the step it rounded the engine's value to, within half a step.
    watch.observe(10, 0.7);
    assert!(watch.take_changes().is_empty());
    // A whole step away is the user turning it.
    watch.observe(10, 1.3);
    assert_eq!(watch.take_changes(), [(1, f64::from(1.3f32))]);
}

#[test]
fn a_held_parameter_does_not_hide_another_ones_change() {
    let watch = ParameterWatch::new(vec![1, 2], vec![10, 20], &[0.0, 0.0], &[0.0, 0.0]);
    watch.set_editor_input(true);
    watch.set_engine_value(0, 0.5);
    watch.observe(20, 0.75);
    assert_eq!(watch.take_changes(), [(2, 0.75)], "the held parameter stays the engine's");
    assert!(watch.take_changes().is_empty(), "reported once");

    watch.clear_held();
    watch.observe(10, 0.6);
    assert_eq!(watch.take_changes(), [(1, f64::from(0.6f32))], "once the hold ends the unit's move counts again");
}

#[test]
fn the_transport_blocks_read_the_clock() {
    let context = Box::new(RenderContext::new(2, 48_000.0));
    // SAFETY: this test owns the context and writes its clock before any callback reads it.
    let clock = unsafe { &mut *context.clock.get() };
    {
        clock.beat = 3.5;
        clock.bar_start = 3.0;
        clock.tempo = 128.0;
        clock.numerator = 3;
        clock.denominator = 8;
        clock.playing = true;
        clock.cycling = true;
        clock.cycle_start = 4.0;
        clock.cycle_end = 8.0;
        clock.changed = true;
        clock.position = 12_345.0;
    }
    let pointer = (&*context as *const RenderContext) as usize;
    let (mut tempo, mut numerator, mut beat, mut downbeat) = (0.0, 0.0, 0.0, 0.0);
    let (mut denominator, mut next): (NSInteger, NSInteger) = (0, 0);
    assert_eq!(
        fill_musical_context(
            pointer,
            &mut tempo,
            &mut numerator,
            &mut denominator,
            &mut beat,
            &mut next,
            &mut downbeat
        ),
        Bool::YES
    );
    assert_eq!((tempo, numerator, denominator), (128.0, 3.0, 8));
    assert_eq!((beat, downbeat), (3.5, 3.0));
    assert!(next > 0);

    let mut flags = AUHostTransportStateFlags(0);
    let (mut position, mut start, mut end) = (0.0, 0.0, 0.0);
    assert_eq!(fill_transport_state(pointer, &mut flags, &mut position, &mut start, &mut end), Bool::YES);
    assert_eq!(position, 12_345.0);
    assert_eq!((start, end), (4.0, 8.0));
    assert!(flags.contains(AUHostTransportStateFlags::Changed));
    assert!(flags.contains(AUHostTransportStateFlags::Moving));
    assert!(flags.contains(AUHostTransportStateFlags::Cycling));
    // The changed flag was taken by the callback, so the next one does not report it again.
    assert_eq!(fill_transport_state(pointer, &mut flags, &mut position, &mut start, &mut end), Bool::YES);
    assert!(!flags.contains(AUHostTransportStateFlags::Changed));
}
