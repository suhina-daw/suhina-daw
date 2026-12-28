// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Running an Audio Unit (AUv2), on the same boundary as CLAP, VST2 and VST3 (ADR 0006 and
//! [ADR 0041](../../../docs/decisions/0041-audio-unit-hosting.md)): the instance lives in this
//! process, its audio in [`crate::audio`]'s threads through the link, its main-thread calls
//! served from the process's main loop.
//!
//! A plug-in is named `au:<type>/<subtype>/<manufacturer>`. Each part is four printable ASCII
//! characters (`aufx`, `dely`, `appl`) or, when a part is not printable, its eight hexadecimal
//! digits. The component is found through `AudioComponentFindNext`; the path a scanner shows is
//! metadata, not what loads it.
//!
//! Only the public AudioToolbox API is used. The AUv2 path renders into the host's planar
//! buffers; an input render callback copies the link's interleaved input into the buffers the
//! Audio Unit asks for. Latency, parameters and state come from the Audio Unit's own properties.

use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::env;
use std::ffi::{c_char, c_void};
use std::fs;
use std::io::Read;
use std::mem::{MaybeUninit, size_of};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{NonNull, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{Encoding, RefEncode, sel};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView};
use objc2_audio_toolbox::{
    AUListenerAddParameter, AUListenerCreate, AUListenerDispose, AUParameterFormatValue, AUParameterListenerRef,
    AUParameterSet, AURenderCallbackStruct, AudioComponent, AudioComponentCopyConfigurationInfo,
    AudioComponentDescription, AudioComponentFindNext, AudioComponentFlags, AudioComponentInstance,
    AudioComponentInstanceDispose, AudioComponentInstanceNew, AudioUnit, AudioUnitAddPropertyListener,
    AudioUnitElement, AudioUnitGetParameter, AudioUnitGetProperty, AudioUnitGetPropertyInfo, AudioUnitInitialize,
    AudioUnitParameter, AudioUnitParameterID, AudioUnitParameterInfo, AudioUnitParameterOptions, AudioUnitPropertyID,
    AudioUnitRemovePropertyListenerWithUserData, AudioUnitRender, AudioUnitRenderActionFlags, AudioUnitReset,
    AudioUnitScope, AudioUnitSetProperty, AudioUnitUninitialize, HostCallbackInfo, MusicDeviceMIDIEvent,
    kAudioUnitConfigurationInfo_AvailableArchitectures, kAudioUnitConfigurationInfo_IconURL,
    kAudioUnitErr_CannotDoInCurrentContext, kAudioUnitManufacturer_Apple, kAudioUnitProperty_ClassInfo,
    kAudioUnitProperty_CocoaUI, kAudioUnitProperty_ElementCount, kAudioUnitProperty_HostCallbacks,
    kAudioUnitProperty_Latency, kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitProperty_ParameterInfo,
    kAudioUnitProperty_ParameterList, kAudioUnitProperty_ParameterValueStrings, kAudioUnitProperty_SetRenderCallback,
    kAudioUnitProperty_StreamFormat, kAudioUnitScope_Global, kAudioUnitScope_Input, kAudioUnitScope_Output,
    kAudioUnitType_Effect, kAudioUnitType_Generator, kAudioUnitType_MusicDevice, kAudioUnitType_MusicEffect,
};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp, AudioTimeStampFlags, SMPTETime,
    SMPTETimeFlags, SMPTETimeType, kAudioFormatFlagIsFloat, kAudioFormatFlagIsNonInterleaved, kAudioFormatFlagIsPacked,
    kAudioFormatLinearPCM,
};
use objc2_core_foundation::{
    CFArray, CFData, CFDictionary, CFPropertyList, CFPropertyListFormat, CFRetained, CFString,
    CFStringBuiltInEncodings, CFURL,
};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSPoint, NSRect, NSSize, NSString, NSURL};
use suhina_ipc::{Event, EventKind, Served};
use suhina_plugins::ParamInfo;
use suhina_plugins::scan::{PluginInfo, ScannedAu};

use crate::planar::Planar;

/// Most channels an Audio Unit may declare before it is refused. The link carries its first
/// ones; a unit that asks for more than this is not one this first version serves.
pub(crate) const MAX_CHANNELS: usize = 256;
/// Most parameters listed for one unit.
pub(crate) const MAX_PARAMS: usize = 4096;
/// Most input or output buses one unit may report.
pub(crate) const MAX_BUSES: usize = 32;
/// Most bytes one state may hold.
pub(crate) const MAX_STATE: usize = 256 * 1024 * 1024;
/// The name a unit gives, read through `AudioComponentCopyName`.
const MAX_NAME: usize = 256;
/// Most view classes one Audio Unit's Cocoa UI info may name. A unit that asks for more is not
/// trusted to size this host's allocation.
const MAX_VIEW_CLASSES: usize = 64;
/// How often an open editor's parameters are read for changes its listener did not report.
const PARAMETER_POLL: Duration = Duration::from_millis(50);

/// The Objective-C `ComponentInstanceRecord` behind the `AudioComponentInstance` typedef.
/// `objc2-audio-toolbox` names the same pointer `OpaqueAudioComponentInstance`, whose type code
/// differs; an Audio Unit's view factory checks the type code of the instance it is sent, so the
/// pointer takes this type for that call.
#[repr(C)]
struct ComponentInstanceRecord {
    _private: [u8; 0],
}

// SAFETY: a pointer to an opaque structure; it is only passed back to the view factory, never
// read or written through this type.
unsafe impl RefEncode for ComponentInstanceRecord {
    const ENCODING_REF: Encoding =
        Encoding::Pointer(&Encoding::Struct("ComponentInstanceRecord", &[Encoding::Array(1, &Encoding::LongLong)]));
}

/// The song's transport as an Audio Unit reads it (through `kAudioUnitProperty_HostCallbacks`
/// for AUv2, through the musical context and transport blocks for AUv3): filled from the block's
/// events on the audio thread and read by the unit during its render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HostClock {
    pub(crate) sample_rate: f64,
    pub(crate) tempo: f64,
    pub(crate) beat: f64,
    pub(crate) bar_start: f64,
    pub(crate) numerator: u32,
    pub(crate) denominator: u32,
    pub(crate) playing: bool,
    pub(crate) position: f64,
    pub(crate) cycling: bool,
    pub(crate) cycle_start: f64,
    pub(crate) cycle_end: f64,
    /// A start, stop or jump since the transport callback was last asked.
    pub(crate) changed: bool,
    last_position: f64,
    last_frames: usize,
}

impl Default for HostClock {
    fn default() -> Self {
        Self {
            sample_rate: 48_000.0,
            tempo: 120.0,
            beat: 0.0,
            bar_start: 0.0,
            numerator: 4,
            denominator: 4,
            playing: false,
            position: 0.0,
            cycling: false,
            cycle_start: 0.0,
            cycle_end: 0.0,
            changed: false,
            last_position: 0.0,
            last_frames: 0,
        }
    }
}

impl HostClock {
    /// Takes a block's transport, tempo, beat, bar and loop events and moves the clock over the
    /// block. An event's place is the block's first frame.
    pub(crate) fn follow(&mut self, events: &[Event], frames: usize) {
        let mut playing = self.playing;
        let mut position = self.position;
        let mut moved = false;
        for event in events {
            match event.kind {
                EventKind::Transport { playing: block_playing, position: block_position } if !moved => {
                    playing = block_playing;
                    position = block_position as f64;
                    moved = true;
                }
                EventKind::Tempo { bpm } if bpm.is_finite() && bpm > 0.0 => self.tempo = f64::from(bpm),
                EventKind::Beat { beat } if beat.is_finite() => self.beat = beat.max(0.0),
                EventKind::Bar { start, numerator, denominator, .. } => {
                    if start.is_finite() {
                        self.bar_start = start.max(0.0);
                    }
                    self.numerator = u32::from(numerator.max(1));
                    self.denominator = u32::from(denominator.max(1));
                }
                EventKind::Cycle { on, start, end } => {
                    self.cycling = on && start.is_finite() && end.is_finite() && end > start;
                    if self.cycling {
                        self.cycle_start = f64::from(start);
                        self.cycle_end = f64::from(end);
                    } else {
                        self.cycle_start = 0.0;
                        self.cycle_end = 0.0;
                    }
                }
                _ => {}
            }
        }
        if !moved && self.playing {
            position += frames as f64;
        }
        // A block that follows the last one is no change; a start, stop or jump is.
        let expected = if self.playing { self.last_position + self.last_frames as f64 } else { self.last_position };
        if playing != self.playing || position != expected {
            self.changed = true;
        }
        self.playing = playing;
        self.position = position;
        self.last_position = position;
        self.last_frames = frames;
    }

    /// The samples from the block's first frame to the next whole beat, at the block's tempo.
    pub(crate) fn samples_to_next_beat(&self) -> u32 {
        if !(self.tempo.is_finite() && self.tempo > 0.0 && self.sample_rate.is_finite() && self.sample_rate > 0.0) {
            return 0;
        }
        let next = self.beat.floor() + 1.0;
        let samples = (next - self.beat) * 60.0 / self.tempo * self.sample_rate;
        if samples.is_finite() { samples.round().clamp(0.0, f64::from(u32::MAX)) as u32 } else { 0 }
    }
}

/// The input an Audio Unit's render callback or AUv3 pull block copies from: the link's
/// interleaved block, and how many frames and channels it has. The audio thread writes these
/// before the render and the callback reads them during it, on the same thread.
pub(crate) struct RenderContext {
    pub(crate) input: UnsafeCell<*const f32>,
    pub(crate) frames: UnsafeCell<usize>,
    pub(crate) link_channels: usize,
    pub(crate) clock: UnsafeCell<HostClock>,
}

impl RenderContext {
    pub(crate) fn new(link_channels: usize, sample_rate: f64) -> Self {
        Self {
            input: UnsafeCell::new(std::ptr::null()),
            frames: UnsafeCell::new(0),
            link_channels,
            clock: UnsafeCell::new(HostClock { sample_rate, ..HostClock::default() }),
        }
    }
}

/// An `AudioBufferList` with room for `channels` buffers, allocated once on the control thread.
/// Its storage is a run of `u64`s so the list starts on an eight-byte boundary; the buffers
/// after the first are reached through the first `AudioBuffer`'s address.
pub(crate) struct AudioBuffers {
    storage: Vec<u64>,
}

impl AudioBuffers {
    pub(crate) fn new(channels: usize) -> Self {
        let extra = channels.saturating_sub(1).saturating_mul(size_of::<AudioBuffer>());
        let bytes = size_of::<AudioBufferList>().saturating_add(extra);
        Self { storage: vec![0; bytes.div_ceil(size_of::<u64>())] }
    }

    pub(crate) fn as_mut(&mut self) -> NonNull<AudioBufferList> {
        NonNull::new(self.storage.as_mut_ptr().cast()).unwrap_or(NonNull::dangling())
    }
}

/// The parameters an Audio Unit's listener watches: its ids, their latest values, and the values
/// the engine itself last set. Written by the unit's callback on whichever thread moved a
/// parameter and read by [`Unit::take_parameter_changes`].
struct ParameterWatch {
    ids: Vec<AudioUnitParameterID>,
    values: Vec<AtomicU32>,
    /// What the engine last set, so automation is not reported back as a move by the unit.
    engine_values: Vec<AtomicU32>,
    /// A generation for each parameter, odd while the engine writes it and even when the two
    /// values below agree. A reader that sees a change between two reads did not see one state.
    generation: Vec<AtomicU32>,
    changed: AtomicBool,
}

impl ParameterWatch {
    fn new(ids: Vec<AudioUnitParameterID>, values: &[f32]) -> Self {
        Self {
            ids,
            values: values.iter().map(|value| AtomicU32::new(value.to_bits())).collect(),
            engine_values: values.iter().map(|value| AtomicU32::new(value.to_bits())).collect(),
            generation: (0..values.len()).map(|_| AtomicU32::new(0)).collect(),
            changed: AtomicBool::new(false),
        }
    }
}

/// Whether a component hears MIDI: instruments and music effects do.
pub(crate) fn takes_midi(component_type: u32) -> bool {
    component_type == kAudioUnitType_MusicDevice || component_type == kAudioUnitType_MusicEffect
}

/// Whether the registry entry is an AUv3 (or otherwise needs asynchronous instantiation), which
/// loads through [`crate::au3`] rather than the AUv2 path.
pub(crate) fn is_auv3(description: &AudioComponentDescription) -> bool {
    AudioComponentFlags(description.componentFlags)
        .intersects(AudioComponentFlags::IsV3AudioUnit | AudioComponentFlags::RequiresAsyncInstantiation)
}

/// A loaded Audio Unit and what its host reads from it between blocks.
struct Unit {
    raw: AudioUnit,
    initialized: bool,
    sample_rate: f64,
    max_frames: usize,
    input_buses: usize,
    output_buses: usize,
    input_channels: Vec<usize>,
    output_channels: Vec<usize>,
    /// Its component takes notes and controllers: a music device or a music effect.
    receives_midi: bool,
    latency: u32,
    parameter_ids: Vec<AudioUnitParameterID>,
    parameter_watch: Box<ParameterWatch>,
    parameter_listener: AUParameterListenerRef,
    /// A unit that changed its latency, through the property's listener.
    latency_watch: Box<AtomicBool>,
    latency_listener: bool,
    name: String,
    context: *mut RenderContext,
}

impl Unit {
    /// Finds the component `spec` names, makes an instance, gives it the host's planar float
    /// format and starts it. The context is the input the render callback reads.
    fn open(spec: &str, sample_rate: f64, max_frames: usize, context: *mut RenderContext) -> Result<Self, String> {
        let (description, v3) = parse_spec(spec)?;
        if v3 {
            return Err(format!("the Audio Unit {spec} is an AUv3; it loads through the AUv3 path"));
        }
        // SAFETY: the description is this function's own and lives for the call; null asks
        // AudioComponentFindNext for the first match.
        let component = unsafe { AudioComponentFindNext(null_mut(), NonNull::from(&description)) };
        if component.is_null() {
            return Err(format!("no Audio Unit {spec} is installed"));
        }
        let mut found = AudioComponentDescription {
            componentType: 0,
            componentSubType: 0,
            componentManufacturer: 0,
            componentFlags: 0,
            componentFlagsMask: 0,
        };
        // SAFETY: the component came from AudioComponentFindNext, and the description is this
        // function's own.
        let described =
            unsafe { objc2_audio_toolbox::AudioComponentGetDescription(component, NonNull::from(&mut found)) };
        if described == 0 && is_auv3(&found) {
            return Err(format!("the Audio Unit {spec} is an AUv3; Suhina hosts AUv2 here"));
        }
        let mut instance: AudioComponentInstance = null_mut();
        // SAFETY: the component came from AudioComponentFindNext; the out-pointer is this
        // function's own and points at a pointer the call fills.
        let status = unsafe { AudioComponentInstanceNew(component, NonNull::from(&mut instance)) };
        if status != 0 || instance.is_null() {
            return Err(format!("the Audio Unit {spec} could not be made ({status})"));
        }
        let mut unit = Self {
            raw: instance,
            initialized: false,
            sample_rate,
            max_frames,
            input_buses: 0,
            output_buses: 0,
            input_channels: Vec::new(),
            output_channels: Vec::new(),
            receives_midi: takes_midi(description.componentType),
            latency: 0,
            parameter_ids: Vec::new(),
            parameter_watch: Box::new(ParameterWatch::new(Vec::new(), &[])),
            parameter_listener: null_mut(),
            latency_watch: Box::new(AtomicBool::new(false)),
            latency_listener: false,
            name: component_name(component).unwrap_or_else(|| spec.to_string()),
            context,
        };
        unit.input_buses = unit.bus_count(kAudioUnitScope_Input);
        unit.output_buses = unit.bus_count(kAudioUnitScope_Output);
        unit.set_formats()?;
        unit.initialize()?;
        if unit.output_channels.first().copied().unwrap_or(0) == 0 {
            return Err(format!("the Audio Unit {spec} declares no output channels"));
        }
        unit.parameter_ids = unit.read_parameter_ids();
        unit.latency = unit.read_latency();
        let values: Vec<f32> = unit.parameter_ids.iter().map(|&id| unit.parameter_value(id).unwrap_or(0.0)).collect();
        unit.parameter_watch = Box::new(ParameterWatch::new(unit.parameter_ids.clone(), &values));
        unit.capture_parameters();
        unit.watch_parameters();
        unit.watch_latency();
        Ok(unit)
    }

    /// Sets the host's format on every input and output bus. A unit without an input side (an
    /// instrument or generator) may refuse the input scope; the output side must take it.
    fn set_formats(&mut self) -> Result<(), String> {
        self.input_channels.clear();
        self.output_channels.clear();
        let mut output_ok = false;
        for bus in 0..self.output_buses {
            let element = u32::try_from(bus).unwrap_or(u32::MAX);
            let current = get_property::<AudioStreamBasicDescription>(
                self.raw,
                kAudioUnitProperty_StreamFormat,
                kAudioUnitScope_Output,
                element,
            )
            .map(|format| (format.mChannelsPerFrame as usize).min(MAX_CHANNELS))
            .filter(|channels| *channels > 0);
            let channels = self.take_format(kAudioUnitScope_Output, element, current);
            self.output_channels.push(channels.unwrap_or(0));
            if bus == 0 {
                output_ok = channels.is_some();
            }
        }
        if !output_ok {
            return Err(format!("the Audio Unit {} refused the host's audio format", self.name));
        }
        for bus in 0..self.input_buses {
            // An instrument or generator has no input side and may refuse it; an effect with an
            // input bus must take a planar float format, or the callback would fill buffers in a
            // layout it does not read.
            let element = u32::try_from(bus).unwrap_or(u32::MAX);
            let current = get_property::<AudioStreamBasicDescription>(
                self.raw,
                kAudioUnitProperty_StreamFormat,
                kAudioUnitScope_Input,
                element,
            )
            .map(|format| (format.mChannelsPerFrame as usize).min(MAX_CHANNELS))
            .filter(|channels| *channels > 0);
            match self.take_format(kAudioUnitScope_Input, element, current) {
                Some(channels) => self.input_channels.push(channels),
                None => {
                    if current.unwrap_or(0) > 0 {
                        return Err(format!(
                            "the Audio Unit {} refused the host's planar float input on bus {bus}",
                            self.name
                        ));
                    }
                    self.input_channels.push(0);
                }
            }
        }
        let maximum = u32::try_from(self.max_frames).unwrap_or(u32::MAX);
        // A unit that does not take a block size keeps its own; the host still renders no more
        // than the link's block.
        let _ = set_property(self.raw, kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitScope_Global, 0, &maximum);
        self.set_callback();
        Ok(())
    }

    /// Sets the planar float format on one bus, trying two channels, the channels it already
    /// has and one channel in turn; returns the channels it actually took.
    fn take_format(&self, scope: u32, element: u32, current: Option<usize>) -> Option<usize> {
        for channels in format_candidates(current) {
            let format = stream_format(self.sample_rate, channels);
            let _ = set_property(self.raw, kAudioUnitProperty_StreamFormat, scope, element, &format);
            let Some(actual) =
                get_property::<AudioStreamBasicDescription>(self.raw, kAudioUnitProperty_StreamFormat, scope, element)
            else {
                continue;
            };
            if planar_float(&actual, self.sample_rate) {
                let channels = (actual.mChannelsPerFrame as usize).min(MAX_CHANNELS);
                return (channels > 0).then_some(channels);
            }
        }
        None
    }

    /// How many input or output buses the unit reports; 1 when it does not say.
    fn bus_count(&self, scope: u32) -> usize {
        get_property::<u32>(self.raw, kAudioUnitProperty_ElementCount, scope, 0)
            .map(|count| usize::try_from(count).unwrap_or(0).min(MAX_BUSES))
            .unwrap_or(1)
    }

    /// Gives every input bus the callback that fills its buffers from the block being rendered.
    fn set_callback(&mut self) {
        if self.context.is_null() {
            return;
        }
        let callback = AURenderCallbackStruct { inputProc: Some(input_callback), inputProcRefCon: self.context.cast() };
        for bus in 0..self.input_buses {
            let _ = set_property(
                self.raw,
                kAudioUnitProperty_SetRenderCallback,
                kAudioUnitScope_Input,
                u32::try_from(bus).unwrap_or(u32::MAX),
                &callback,
            );
        }
    }

    /// Gives the unit the transport, tempo, beat, bar and loop callbacks it may ask during a
    /// render. A unit that does not take them still plays; it just reads no song position.
    fn set_host_callbacks(&mut self) {
        if self.context.is_null() {
            return;
        }
        let callbacks = HostCallbackInfo {
            hostUserData: self.context.cast(),
            beatAndTempoProc: Some(host_beat_and_tempo),
            musicalTimeLocationProc: Some(host_musical_time_location),
            transportStateProc: Some(host_transport_state),
            transportStateProc2: Some(host_transport_state2),
        };
        let _ = set_property(self.raw, kAudioUnitProperty_HostCallbacks, kAudioUnitScope_Global, 0, &callbacks);
    }

    fn initialize(&mut self) -> Result<(), String> {
        if self.initialized {
            return Ok(());
        }
        // SAFETY: a live component instance this `Unit` owns.
        let status = unsafe { AudioUnitInitialize(self.raw) };
        if status != 0 {
            return Err(format!("the Audio Unit {} did not initialize ({status})", self.name));
        }
        self.initialized = true;
        self.set_host_callbacks();
        Ok(())
    }

    fn uninitialize(&mut self) -> Result<(), String> {
        if !self.initialized {
            return Ok(());
        }
        // SAFETY: a live component instance this `Unit` owns and initialized.
        let status = unsafe { AudioUnitUninitialize(self.raw) };
        self.initialized = false;
        if status != 0 {
            return Err(format!("the Audio Unit {} did not uninitialize ({status})", self.name));
        }
        Ok(())
    }

    fn read_latency(&self) -> u32 {
        let seconds =
            get_property::<f64>(self.raw, kAudioUnitProperty_Latency, kAudioUnitScope_Global, 0).unwrap_or(0.0);
        if seconds.is_finite() && seconds > 0.0 {
            (seconds * self.sample_rate).round().clamp(0.0, f64::from(u32::MAX)) as u32
        } else {
            0
        }
    }

    fn read_parameter_ids(&self) -> Vec<AudioUnitParameterID> {
        let size = property_size(self.raw, kAudioUnitProperty_ParameterList, kAudioUnitScope_Global, 0).unwrap_or(0);
        if size == 0 || !size.is_multiple_of(size_of::<AudioUnitParameterID>() as u32) {
            return Vec::new();
        }
        let count = usize::try_from(size / size_of::<AudioUnitParameterID>() as u32).unwrap_or(0);
        // A unit with more parameters than this host keeps is not one to guess at; the getter
        // must never be told it may write past the allocation below.
        if count == 0 || count > MAX_PARAMS {
            return Vec::new();
        }
        let mut ids = vec![0 as AudioUnitParameterID; count];
        let mut writable = size;
        // SAFETY: a live unit; the buffer holds `count` ids and `writable` is exactly the
        // buffer's byte length, so the call cannot write past it.
        let status = unsafe {
            AudioUnitGetProperty(
                self.raw,
                kAudioUnitProperty_ParameterList,
                kAudioUnitScope_Global,
                0,
                NonNull::new(ids.as_mut_ptr().cast()).unwrap_or(NonNull::dangling()),
                NonNull::from(&mut writable),
            )
        };
        if status != 0 {
            return Vec::new();
        }
        let written = usize::try_from(writable / size_of::<AudioUnitParameterID>() as u32).unwrap_or(0).min(count);
        ids.truncate(written);
        ids
    }

    /// Reads every parameter now, so the first tick reports nothing and a state load does not
    /// look like a user moving every knob.
    fn capture_parameters(&mut self) {
        for index in 0..self.parameter_ids.len() {
            let Some(id) = self.parameter_ids.get(index).copied() else { continue };
            let Ok(value) = self.parameter_value(id) else { continue };
            if let Some(slot) = self.parameter_watch.values.get(index) {
                slot.store(value.to_bits(), Ordering::Relaxed);
            }
            if let Some(slot) = self.parameter_watch.engine_values.get(index) {
                slot.store(value.to_bits(), Ordering::Relaxed);
            }
        }
        self.parameter_watch.changed.store(false, Ordering::Release);
    }

    /// Asks the unit's listener for the parameters it moves itself, as its editor does. A unit
    /// that refuses the listener still plays; its editor's moves are just not reported.
    fn watch_parameters(&mut self) {
        let mut listener: AUParameterListenerRef = null_mut();
        let watch = NonNull::from(&*self.parameter_watch).cast::<c_void>();
        // SAFETY: the callback is this module's, the watch lives in this unit's box until the
        // listener is disposed, and the output is this function's own storage. An interval of
        // zero asks for the callback on the thread that moved the parameter, with no run loop.
        let status =
            unsafe { AUListenerCreate(Some(parameter_changed), watch, None, None, 0.0, NonNull::from(&mut listener)) };
        if status != 0 || listener.is_null() {
            return;
        }
        self.parameter_listener = listener;
        for id in &self.parameter_ids {
            let parameter = AudioUnitParameter {
                mAudioUnit: self.raw,
                mParameterID: *id,
                mScope: kAudioUnitScope_Global,
                mElement: 0,
            };
            // SAFETY: a live listener this unit owns, and a parameter of this live unit.
            let _ = unsafe { AUListenerAddParameter(listener, null_mut(), NonNull::from(&parameter)) };
        }
    }

    /// Asks for a property callback when the unit's latency changes. A unit that refuses the
    /// listener keeps its latency from when it was opened.
    fn watch_latency(&mut self) {
        let watch = NonNull::from(&*self.latency_watch).cast::<c_void>().as_ptr();
        // SAFETY: a live unit, this module's callback, and a watch this unit's box keeps
        // alive until the listener is removed.
        let status =
            unsafe { AudioUnitAddPropertyListener(self.raw, kAudioUnitProperty_Latency, Some(latency_changed), watch) };
        self.latency_listener = status == 0;
    }

    /// The parameters the unit moved itself since the last call, as the engine's values.
    fn take_parameter_changes(&mut self) -> Vec<(u32, f64)> {
        if !self.parameter_watch.changed.swap(false, Ordering::AcqRel) {
            return Vec::new();
        }
        let mut changes = Vec::new();
        for index in 0..self.parameter_ids.len() {
            let Some(id) = self.parameter_ids.get(index).copied() else { continue };
            // A meter or another read-only value is the unit's to move; it is not a user's edit.
            if self
                .parameter_info(id)
                .is_ok_and(|info| !info.flags.contains(AudioUnitParameterOptions::Flag_IsWritable))
            {
                continue;
            }
            let Some(slot) = self.parameter_watch.values.get(index) else { continue };
            let Some(engine_slot) = self.parameter_watch.engine_values.get(index) else { continue };
            let Some(generation) = self.parameter_watch.generation.get(index) else { continue };
            let before = generation.load(Ordering::Acquire);
            // Odd: the engine is halfway through setting this parameter. If it changed between
            // the two reads, the pair does not describe one state either.
            if before & 1 == 1 {
                continue;
            }
            let value = f32::from_bits(slot.load(Ordering::Relaxed));
            let known = f32::from_bits(engine_slot.load(Ordering::Relaxed));
            if generation.load(Ordering::Acquire) != before {
                continue;
            }
            if value.is_finite() && value != known {
                engine_slot.store(value.to_bits(), Ordering::Relaxed);
                changes.push((id, f64::from(value)));
            }
        }
        changes
    }

    /// Reads every parameter and returns the ones the engine has not set. An editor that calls
    /// `AudioUnitSetParameter` directly bypasses the listener, so an open editor gets this look
    /// as well. Values the engine set itself are in the watch, so automation is not reported
    /// back.
    fn poll_parameter_changes(&mut self) -> Vec<(u32, f64)> {
        let mut changes = Vec::new();
        for index in 0..self.parameter_ids.len() {
            let Some(id) = self.parameter_ids.get(index).copied() else { continue };
            // A meter or another read-only value is the unit's to move; it is not a user's edit.
            if self
                .parameter_info(id)
                .is_ok_and(|info| !info.flags.contains(AudioUnitParameterOptions::Flag_IsWritable))
            {
                continue;
            }
            let Some(slot) = self.parameter_watch.values.get(index) else { continue };
            let Some(engine_slot) = self.parameter_watch.engine_values.get(index) else { continue };
            let Some(generation) = self.parameter_watch.generation.get(index) else { continue };
            let before = generation.load(Ordering::Acquire);
            // The unit is read on one thread while the engine may be setting the parameter on
            // another; a read across that write is not a value anyone asked for.
            if before & 1 == 1 {
                continue;
            }
            let Ok(value) = self.parameter_value(id) else { continue };
            let known = f32::from_bits(engine_slot.load(Ordering::Relaxed));
            if generation.load(Ordering::Acquire) != before {
                continue;
            }
            let observed = f32::from_bits(slot.load(Ordering::Relaxed));
            if !value.is_finite() {
                continue;
            }
            if value != observed {
                slot.store(value.to_bits(), Ordering::Relaxed);
            }
            if value != known {
                engine_slot.store(value.to_bits(), Ordering::Relaxed);
                changes.push((id, f64::from(value)));
            }
        }
        changes
    }

    /// A latency the unit reported through its property, when it differs from the one known.
    fn take_latency_change(&mut self) -> Option<u32> {
        if !self.latency_watch.swap(false, Ordering::AcqRel) {
            return None;
        }
        let latency = self.read_latency();
        if latency == self.latency {
            return None;
        }
        self.latency = latency;
        Some(latency)
    }

    fn parameter_info(&self, id: AudioUnitParameterID) -> Result<AudioUnitParameterInfo, String> {
        get_property::<AudioUnitParameterInfo>(self.raw, kAudioUnitProperty_ParameterInfo, kAudioUnitScope_Global, id)
            .ok_or_else(|| format!("the Audio Unit {} has no parameter {id}", self.name))
    }

    /// The names of an indexed parameter's values, when the unit gives them. A continuous
    /// parameter may have display strings ([`AudioUnitParameterOptions::Flag_ValuesHaveStrings`])
    /// without being a list of choices.
    fn value_strings(&self, id: AudioUnitParameterID) -> Option<CFRetained<CFArray>> {
        let mut strings: *mut CFArray = null_mut();
        let mut size = u32::try_from(size_of::<*mut CFArray>()).ok()?;
        // SAFETY: a live unit; the out-pointer is this function's own and receives the array
        // the unit returns with a reference this function releases after counting it.
        let status = unsafe {
            AudioUnitGetProperty(
                self.raw,
                kAudioUnitProperty_ParameterValueStrings,
                kAudioUnitScope_Global,
                id,
                NonNull::from(&mut strings).cast(),
                NonNull::from(&mut size),
            )
        };
        if status != 0 {
            return None;
        }
        // SAFETY: a successful get gave a +1 reference to the array.
        Some(unsafe { CFRetained::from_raw(NonNull::new(strings)?) })
    }

    fn parameter_value(&self, id: AudioUnitParameterID) -> Result<f32, String> {
        let mut value = 0.0f32;
        // SAFETY: a live unit and this function's own output.
        let status =
            unsafe { AudioUnitGetParameter(self.raw, id, kAudioUnitScope_Global, 0, NonNull::from(&mut value)) };
        if status != 0 {
            return Err(format!("the Audio Unit {} did not give parameter {id} ({status})", self.name));
        }
        Ok(value)
    }

    fn set_parameter_value(&mut self, id: AudioUnitParameterID, value: f32) -> Result<(), String> {
        let parameter =
            AudioUnitParameter { mAudioUnit: self.raw, mParameterID: id, mScope: kAudioUnitScope_Global, mElement: 0 };
        // `AUParameterSet`, not `AudioUnitSetParameter`: only the former notifies the unit's
        // editor listeners. The host's own listener is the sender, so its callback is skipped;
        // the watch is updated by the caller.
        // SAFETY: a live unit and parameter; the listener is this unit's own, and the value is
        // finite and within the range the unit reported.
        let status =
            unsafe { AUParameterSet(self.parameter_listener, null_mut(), NonNull::from(&parameter), value, 0) };
        if status != 0 {
            return Err(format!("the Audio Unit {} did not set parameter {id} ({status})", self.name));
        }
        Ok(())
    }

    fn format_value(&self, id: AudioUnitParameterID, value: f32) -> String {
        let parameter =
            AudioUnitParameter { mAudioUnit: self.raw, mParameterID: id, mScope: kAudioUnitScope_Global, mElement: 0 };
        let mut buffer = [0 as c_char; 128];
        // SAFETY: the parameter describes this live unit and parameter; the buffer is this
        // function's own and is as long as the call is told.
        let _ = unsafe {
            AUParameterFormatValue(
                f64::from(value),
                NonNull::from(&parameter),
                NonNull::new(buffer.as_mut_ptr()).unwrap_or(NonNull::dangling()),
                3,
            )
        };
        c_text(&buffer)
    }

    fn param_info(&self, id: AudioUnitParameterID) -> Result<ParamInfo, String> {
        let info = self.parameter_info(id)?;
        let value = self.parameter_value(id)?;
        let flags = info.flags;
        let name = if info.name[0] == 0 && !info.cfNameString.is_null() {
            // SAFETY: the unit says the CF name is valid through its flag; the pointer is the
            // unit's own and lives as long as the parameter info.
            unsafe { cf_text(&*info.cfNameString) }
        } else {
            c_text(&info.name)
        };
        let name = if name.is_empty() { format!("Parameter {id}") } else { name };
        // Only the unit's own list of value names says an index parameter is discrete. A flag
        // that a parameter has display strings does not: a gain may show "-inf dB" at its
        // minimum and still be continuous. Without a list of choices the parameter is a slider.
        let choices = self.value_strings(id).map_or(0, |strings| usize::try_from(strings.count()).unwrap_or(0));
        let (steps, list) = value_steps(choices, info.minValue, info.maxValue);
        Ok(ParamInfo {
            id,
            name,
            group: String::new(),
            min: f64::from(info.minValue),
            max: f64::from(info.maxValue),
            default: f64::from(info.defaultValue),
            value: f64::from(value),
            text: self.format_value(id, value),
            steps,
            list,
            automatable: flags.contains(AudioUnitParameterOptions::Flag_IsWritable),
            read_only: !flags.contains(AudioUnitParameterOptions::Flag_IsWritable),
            hidden: false,
        })
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.parameter_ids.iter().filter_map(|&id| self.param_info(id).ok()).collect()
    }

    fn set_param(&mut self, id: AudioUnitParameterID, value: f64) -> Result<ParamInfo, String> {
        let info = self.parameter_info(id)?;
        let (min, max) = (f64::from(info.minValue), f64::from(info.maxValue));
        let value = clamped_value(min, max, value)
            .ok_or_else(|| format!("the Audio Unit {} parameter {id} has no usable range", self.name))?;
        self.set_parameter_value(id, value)?;
        if let Some(index) = self.parameter_ids.iter().position(|candidate| *candidate == id) {
            // Odd while the write is in progress, so a reader does not compare the engine value
            // with the previous value halfway through this update.
            let generation = self.parameter_watch.generation.get(index);
            if let Some(generation) = generation {
                generation.fetch_add(1, Ordering::Release);
            }
            if let Some(slot) = self.parameter_watch.engine_values.get(index) {
                slot.store(value.to_bits(), Ordering::Relaxed);
            }
            if let Some(slot) = self.parameter_watch.values.get(index) {
                slot.store(value.to_bits(), Ordering::Relaxed);
            }
            if let Some(generation) = generation {
                generation.fetch_add(1, Ordering::Release);
            }
        }
        self.param_info(id)
    }

    fn param_texts(&self, id: AudioUnitParameterID, values: &[f64]) -> Vec<String> {
        values
            .iter()
            .map(|value| if value.is_finite() { self.format_value(id, *value as f32) } else { String::new() })
            .collect()
    }

    fn state(&self) -> Result<Vec<u8>, String> {
        let mut class_info: *mut CFPropertyList = null_mut();
        let mut size = u32::try_from(size_of::<*mut CFPropertyList>()).unwrap_or(0);
        // SAFETY: a live unit; the out-pointer is this function's own and receives the
        // property list the unit returns with a reference this function releases below.
        let status = unsafe {
            AudioUnitGetProperty(
                self.raw,
                kAudioUnitProperty_ClassInfo,
                kAudioUnitScope_Global,
                0,
                NonNull::from(&mut class_info).cast(),
                NonNull::from(&mut size),
            )
        };
        if status != 0 || class_info.is_null() {
            return Err(format!("the Audio Unit {} gave no state ({status})", self.name));
        }
        // SAFETY: a successful get gave a +1 reference to the property list.
        let property = unsafe { CFRetained::from_raw(NonNull::new(class_info).ok_or("no state")?) };
        // SAFETY: a valid property list; null allocator, format and error are allowed by the
        // call, and the format asks for binary data.
        let data = unsafe {
            objc2_core_foundation::CFPropertyListCreateData(
                None,
                Some(&property),
                CFPropertyListFormat::BinaryFormat_v1_0,
                0,
                null_mut(),
            )
        }
        .ok_or_else(|| format!("the Audio Unit {} state could not be written", self.name))?;
        let length = usize::try_from(data.length()).unwrap_or(0);
        if length == 0 || length > MAX_STATE {
            return Err(format!("the Audio Unit {} gave {} bytes of state", self.name, length));
        }
        let pointer = data.byte_ptr();
        if pointer.is_null() {
            return Err(format!("the Audio Unit {} gave no readable state", self.name));
        }
        let mut bytes = vec![0u8; length];
        // SAFETY: the data holds `length` bytes at this pointer, and the destination has room
        // for the same count.
        unsafe {
            std::ptr::copy_nonoverlapping(pointer, bytes.as_mut_ptr(), length);
        }
        Ok(bytes)
    }

    fn set_state(&mut self, data: &[u8]) -> Result<(), String> {
        if data.is_empty() || data.len() > MAX_STATE {
            return Err(format!("the Audio Unit {} state is {} bytes", self.name, data.len()));
        }
        let length = isize::try_from(data.len()).map_err(|_| "the state is too long")?;
        // SAFETY: the bytes are this function's argument and live for the call; CFData copies
        // them.
        let bytes = unsafe { CFData::new(None, data.as_ptr(), length) }
            .ok_or_else(|| format!("the Audio Unit {} state could not be read", self.name))?;
        // SAFETY: a valid CFData; the null format and error are allowed, and options 0 reads
        // an immutable property list.
        let property = unsafe {
            objc2_core_foundation::CFPropertyListCreateWithData(
                None,
                Some(&bytes),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        }
        .ok_or_else(|| format!("the Audio Unit {} state is not a property list", self.name))?;
        let raw = CFRetained::as_ptr(&property).as_ptr();
        // SAFETY: a live unit and a valid property list reference; the property copies what
        // the pointer names.
        let status = unsafe {
            AudioUnitSetProperty(
                self.raw,
                kAudioUnitProperty_ClassInfo,
                kAudioUnitScope_Global,
                0,
                (&raw as *const *mut CFPropertyList).cast(),
                size_of::<*mut CFPropertyList>() as u32,
            )
        };
        if status != 0 {
            return Err(format!("the Audio Unit {} refused its state ({status})", self.name));
        }
        self.capture_parameters();
        // A full state may change the latency the unit reports. Ask the main loop to read it
        // again rather than keeping the delay the unit had before the state.
        self.latency_watch.store(true, Ordering::Release);
        Ok(())
    }

    fn reset(&mut self) -> Result<(), String> {
        // SAFETY: a live, initialized unit.
        let status = unsafe { AudioUnitReset(self.raw, kAudioUnitScope_Global, 0) };
        if status != 0 {
            return Err(format!("the Audio Unit {} did not reset ({status})", self.name));
        }
        Ok(())
    }

    fn reconfigure(&mut self, sample_rate: f64) -> Result<u32, String> {
        self.input_buses = self.bus_count(kAudioUnitScope_Input);
        self.output_buses = self.bus_count(kAudioUnitScope_Output);
        self.uninitialize()?;
        self.sample_rate = sample_rate;
        self.set_formats()?;
        self.initialize()?;
        if !self.context.is_null() {
            // SAFETY: the context belongs to the plugin that owns this unit, and its audio
            // thread is stopped while the unit is reconfigured.
            let clock = unsafe { (*self.context).clock.get() };
            // SAFETY: as above; no audio thread reads the clock now.
            unsafe {
                (*clock).sample_rate = sample_rate;
            }
        }
        if self.output_channels.first().copied().unwrap_or(0) == 0 {
            return Err(format!("the Audio Unit {} declares no output channels", self.name));
        }
        self.latency = self.read_latency();
        self.capture_parameters();
        Ok(self.latency)
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        if self.raw.is_null() {
            return;
        }
        if !self.parameter_listener.is_null() {
            // SAFETY: the listener this unit made, not yet disposed.
            let _ = unsafe { AUListenerDispose(self.parameter_listener) };
            self.parameter_listener = null_mut();
        }
        if self.latency_listener {
            let watch = NonNull::from(&*self.latency_watch).cast::<c_void>().as_ptr();
            // SAFETY: the listener this unit added, with the callback and watch it added them
            // with.
            let _ = unsafe {
                AudioUnitRemovePropertyListenerWithUserData(
                    self.raw,
                    kAudioUnitProperty_Latency,
                    Some(latency_changed),
                    watch,
                )
            };
            self.latency_listener = false;
        }
        if self.initialized {
            // SAFETY: a live component instance this `Unit` owns and initialized. The result is
            // not actionable in a drop.
            let _ = unsafe { AudioUnitUninitialize(self.raw) };
            self.initialized = false;
        }
        // SAFETY: the live instance this `Unit` owns; no audio thread runs by the time it is
        // dropped (the plugin stops and joins the thread first).
        let _ = unsafe { AudioComponentInstanceDispose(self.raw) };
    }
}

/// One Audio Unit's processing, run by any of the process's audio threads, one at a time.
pub(crate) struct AuBlock {
    unit: AudioUnit,
    context: *mut RenderContext,
    parameters: *mut ParameterWatch,
    /// The host's parameter listener, so an automation notification skips its own callback.
    parameter_listener: AUParameterListenerRef,
    receives_midi: bool,
    output_buses: usize,
    max_frames: usize,
    link_channels: usize,
    output: Planar,
    output_buffers: AudioBuffers,
    timestamp: AudioTimeStamp,
    sample_position: f64,
}

// SAFETY: an `AuBlock` is run by one audio thread at a time behind `crate::audio`'s lock, and
// its pointers name the unit, context and parameter watch of the `AuPlugin` that owns it; that
// plugin stops and joins the thread before any of them is dropped. Its planar output does not
// move with the block.
unsafe impl Send for AuBlock {}

impl AuBlock {
    fn new(unit: &Unit, context: *mut RenderContext, link_channels: usize) -> Self {
        let max_channels = unit.output_channels.iter().copied().max().unwrap_or(0);
        Self {
            unit: unit.raw,
            context,
            parameters: std::ptr::from_ref(&*unit.parameter_watch).cast_mut(),
            parameter_listener: unit.parameter_listener,
            receives_midi: unit.receives_midi,
            output_buses: unit.output_channels.len(),
            max_frames: unit.max_frames,
            link_channels,
            output: Planar::new(unit.output_channels.iter().copied(), unit.max_frames),
            output_buffers: AudioBuffers::new(max_channels),
            timestamp: empty_timestamp(),
            sample_position: 0.0,
        }
    }

    fn fill_output_list(&mut self, bus: usize, frames: usize) -> Option<NonNull<AudioBufferList>> {
        let channels = self.output.channels(bus);
        if channels == 0 {
            return None;
        }
        let pointers = self.output.pointers(bus);
        if pointers.is_null() {
            return None;
        }
        let list = self.output_buffers.as_mut();
        let list_pointer = list.as_ptr();
        let count = u32::try_from(channels).ok()?;
        // SAFETY: the list has room for `channels` buffers.
        unsafe {
            (*list_pointer).mNumberBuffers = count;
        }
        for channel in 0..channels {
            // SAFETY: the list's first buffer is the start of the array of its buffers.
            let buffers = unsafe { (*list_pointer).mBuffers.as_mut_ptr() };
            // SAFETY: `channel` is below the buffer count just written.
            let buffer = unsafe { buffers.add(channel) };
            // SAFETY: one field of the buffer just reached.
            unsafe {
                (*buffer).mNumberChannels = 1;
            }
            // SAFETY: as above, one more field.
            unsafe {
                (*buffer).mDataByteSize = u32::try_from(frames.saturating_mul(size_of::<f32>())).ok()?;
            }
            // SAFETY: the pointer array has one pointer per output channel.
            let slot = unsafe { pointers.add(channel) };
            // SAFETY: `slot` is one of the output channel pointers.
            let channel_pointer = unsafe { *slot };
            // SAFETY: as above, the buffer's data field.
            unsafe {
                (*buffer).mData = channel_pointer.cast();
            }
        }
        Some(list)
    }

    /// Sets the song's place for the host callbacks the Audio Unit asks during the render.
    fn follow_transport(&self, events: &[Event], frames: usize) {
        if self.context.is_null() {
            return;
        }
        // SAFETY: the context belongs to the plugin that owns this block, and the audio thread
        // is the only writer while the block runs.
        let clock = unsafe { (*self.context).clock.get() };
        // SAFETY: as above; no callback reads the clock until the render below.
        unsafe {
            (*clock).follow(events, frames);
        }
    }
}

impl crate::audio::Block for AuBlock {
    fn process(&mut self, input: &[f32], events: &[Event], output: &mut [f32]) {
        let frames = input.len().checked_div(self.link_channels).unwrap_or(0).min(self.max_frames);
        if frames == 0 || self.output_buses == 0 || self.context.is_null() {
            output.fill(0.0);
            return;
        }
        for event in events {
            let frame = event.frame.min(frames as u32);
            match event.kind {
                // Automation reaches the unit at its frame, before the block's audio.
                EventKind::Param { id, value } => {
                    if value.is_finite() {
                        let parameter = AudioUnitParameter {
                            mAudioUnit: self.unit,
                            mParameterID: id,
                            mScope: kAudioUnitScope_Global,
                            mElement: 0,
                        };
                        // `AUParameterSet` calls `AudioUnitSetParameter` and notifies the unit's
                        // editor listeners; `AudioUnitSetParameter` alone leaves its view behind.
                        // The host's own listener is the sender, so it is not told again.
                        // SAFETY: a live unit and parameter; the value is finite and the offset
                        // is inside this block; the listener is the unit's own.
                        let status = unsafe {
                            AUParameterSet(self.parameter_listener, null_mut(), NonNull::from(&parameter), value, frame)
                        };
                        if status == 0 && !self.parameters.is_null() {
                            // SAFETY: the watch belongs to the plugin that owns this block,
                            // and the audio thread is the only writer while the block runs.
                            let watch = unsafe { &*self.parameters };
                            if let Some(index) = watch.ids.iter().position(|candidate| *candidate == id) {
                                // Keep the two values consistent for a reader: make the
                                // generation odd, store the engine value before the latest
                                // value, then make it even.
                                let generation = watch.generation.get(index);
                                if let Some(generation) = generation {
                                    generation.fetch_add(1, Ordering::Release);
                                }
                                if let Some(known) = watch.engine_values.get(index) {
                                    known.store(value.to_bits(), Ordering::Relaxed);
                                }
                                if let Some(slot) = watch.values.get(index) {
                                    slot.store(value.to_bits(), Ordering::Relaxed);
                                }
                                if let Some(generation) = generation {
                                    generation.fetch_add(1, Ordering::Release);
                                }
                            }
                        }
                    }
                }
                EventKind::NoteOn { channel, key, velocity } if self.receives_midi => {
                    // SAFETY: a live music device; the status, data and offset are this
                    // block's own.
                    let _ = unsafe {
                        MusicDeviceMIDIEvent(
                            self.unit,
                            0x90 | u32::from(channel & 0x0f),
                            u32::from(key),
                            midi_byte(velocity),
                            frame,
                        )
                    };
                }
                EventKind::NoteOff { channel, key, velocity } if self.receives_midi => {
                    // SAFETY: as above.
                    let _ = unsafe {
                        MusicDeviceMIDIEvent(
                            self.unit,
                            0x80 | u32::from(channel & 0x0f),
                            u32::from(key),
                            midi_byte(velocity),
                            frame,
                        )
                    };
                }
                EventKind::Controller { channel, number, value } if self.receives_midi => {
                    // SAFETY: as above.
                    let _ = unsafe {
                        MusicDeviceMIDIEvent(
                            self.unit,
                            0xb0 | u32::from(channel & 0x0f),
                            u32::from(number),
                            midi_byte(value),
                            frame,
                        )
                    };
                }
                EventKind::PitchBend { channel, value } if self.receives_midi => {
                    let bend = (8192.0 + value.clamp(-1.0, 1.0) * 8191.0).round().clamp(0.0, 16383.0) as u32;
                    // SAFETY: as above, one MIDI message.
                    let _ = unsafe {
                        MusicDeviceMIDIEvent(
                            self.unit,
                            0xe0 | u32::from(channel & 0x0f),
                            bend & 0x7f,
                            (bend >> 7) & 0x7f,
                            frame,
                        )
                    };
                }
                EventKind::Pressure { channel, value } if self.receives_midi => {
                    // SAFETY: as above.
                    let _ = unsafe {
                        MusicDeviceMIDIEvent(self.unit, 0xd0 | u32::from(channel & 0x0f), midi_byte(value), 0, frame)
                    };
                }
                _ => {}
            }
        }
        self.follow_transport(events, frames);
        // SAFETY: the context belongs to the plugin that owns this block, and the audio thread
        // is the only writer while the block runs. The render callback reads these values on
        // this same thread during `AudioUnitRender`.
        let input_slot = unsafe { (*self.context).input.get() };
        // SAFETY: as above, the context's frames slot.
        let frames_slot = unsafe { (*self.context).frames.get() };
        // SAFETY: the input block is this block's argument and lives for the call.
        unsafe {
            *input_slot = input.as_ptr();
        }
        // SAFETY: the frames count is this block's own and the callback reads it on this thread.
        unsafe {
            *frames_slot = frames;
        }
        self.timestamp.mSampleTime = self.sample_position;
        self.timestamp.mFlags = AudioTimeStampFlags::SampleTimeValid;
        for bus in 0..self.output_buses {
            self.output.silence(bus, frames);
            let Some(list) = self.fill_output_list(bus, frames) else { continue };
            let mut flags = AudioUnitRenderActionFlags(0);
            // SAFETY: a live, initialized unit that this block's plugin owns; the timestamp and
            // buffer list are this block's own and describe `frames` frames of one output bus.
            let status = unsafe {
                AudioUnitRender(
                    self.unit,
                    &mut flags,
                    NonNull::from(&self.timestamp),
                    u32::try_from(bus).unwrap_or(u32::MAX),
                    frames as u32,
                    list,
                )
            };
            if status != 0 {
                // A secondary output bus that refuses loses only its own sound; the main bus
                // still reaches the link.
                if bus == 0 {
                    output.fill(0.0);
                    // The block is spent even though it is silent: the next one starts after it,
                    // not at the failed block's timestamp again.
                    self.sample_position += frames as f64;
                    return;
                }
                continue;
            }
        }
        self.sample_position += frames as f64;
        crate::audio::collect_main(self.output.bus(0), self.link_channels, frames, output);
    }
}

/// The input side of a block: copies the link's interleaved samples into the planar buffers
/// the Audio Unit asks its host to fill. The main bus hears the sound, every other input bus
/// (a sidechain) hears the link's key channels.
unsafe extern "C-unwind" fn input_callback(
    ref_con: NonNull<c_void>,
    _flags: NonNull<AudioUnitRenderActionFlags>,
    _timestamp: NonNull<AudioTimeStamp>,
    bus: u32,
    number_frames: u32,
    io_data: *mut AudioBufferList,
) -> i32 {
    let context = ref_con.as_ptr().cast::<RenderContext>();
    if context.is_null() || io_data.is_null() {
        return 0;
    }
    // SAFETY: the plugin that owns this callback keeps the context alive until its audio thread
    // has stopped; the block set these fields on this same thread before the render.
    let input_slot = unsafe { (*context).input.get() };
    // SAFETY: as above, the context's frames slot.
    let frames_slot = unsafe { (*context).frames.get() };
    // SAFETY: as above, the context's link width.
    let link_channels = unsafe { (*context).link_channels };
    // SAFETY: the block set this pointer before the render on this same thread.
    let input = unsafe { *input_slot };
    // SAFETY: as above, the frames the block set.
    let frames = usize::try_from(number_frames).unwrap_or(0).min(unsafe { *frames_slot });
    if frames == 0 {
        return 0;
    }
    let aux = usize::try_from(bus).unwrap_or(usize::MAX) > 0;
    let source_base = if aux { 2 } else { 0 };
    let has_source = !input.is_null() && link_channels > source_base;
    // SAFETY: Core Audio gives the callback a valid buffer list for this render; each buffer
    // is checked for room before it is written.
    let list = unsafe { &mut *io_data };
    let downmix = !aux && list.mNumberBuffers == 1 && link_channels >= 2;
    for channel in 0..usize::try_from(list.mNumberBuffers).unwrap_or(0) {
        // SAFETY: the list has `mNumberBuffers` buffers; `channel` is below that count.
        let buffer = unsafe { list.mBuffers.as_mut_ptr().add(channel) };
        // SAFETY: the pointer just reached names a buffer of the list.
        let buffer = unsafe { &mut *buffer };
        if buffer.mData.is_null() || usize::try_from(buffer.mDataByteSize).unwrap_or(0) < frames.saturating_mul(4) {
            continue;
        }
        let destination = buffer.mData.cast::<f32>();
        let source_channel = source_base.saturating_add(channel).min(link_channels.saturating_sub(1));
        for frame in 0..frames {
            let sample = if has_source {
                // SAFETY: the link's block has `frames` frames of `link_channels` samples.
                let source = unsafe { input.add(frame * link_channels + source_channel) };
                // SAFETY: the source pointer is inside the link's block.
                let sample = unsafe { *source };
                if downmix {
                    // SAFETY: this is channel zero of a frame with at least two channels.
                    let right = unsafe { *source.wrapping_add(1) };
                    sample.midpoint(right)
                } else {
                    sample
                }
            } else {
                0.0
            };
            // SAFETY: the destination buffer was checked to have room for `frames` samples.
            let destination = unsafe { destination.add(frame) };
            // SAFETY: the destination pointer is inside the checked buffer.
            unsafe {
                *destination = sample;
            }
        }
    }
    0
}

/// The clock of the context a host callback was given.
fn host_clock(user_data: *mut c_void) -> Option<*mut HostClock> {
    let context = user_data.cast::<RenderContext>();
    if context.is_null() {
        return None;
    }
    // SAFETY: the host set `hostUserData` to the plugin's `RenderContext`, which lives until the
    // Audio Unit is disposed, and callbacks run on the audio thread while the block is rendered.
    Some(unsafe { (*context).clock.get() })
}

/// `HostCallback_GetBeatAndTempo`: the beat and tempo at the block's first frame.
unsafe extern "C-unwind" fn host_beat_and_tempo(
    user_data: *mut c_void,
    out_beat: *mut f64,
    out_tempo: *mut f64,
) -> i32 {
    let Some(clock) = host_clock(user_data) else { return kAudioUnitErr_CannotDoInCurrentContext };
    // SAFETY: the clock lives in the plugin's context while the unit renders.
    let clock = unsafe { &*clock };
    if !out_beat.is_null() {
        // SAFETY: the unit passed a writable output for the beat.
        unsafe {
            *out_beat = clock.beat;
        }
    }
    if !out_tempo.is_null() {
        // SAFETY: the unit passed a writable output for the tempo.
        unsafe {
            *out_tempo = clock.tempo;
        }
    }
    0
}

/// `HostCallback_GetMusicalTimeLocation`: the next beat, the time signature and the bar's downbeat.
unsafe extern "C-unwind" fn host_musical_time_location(
    user_data: *mut c_void,
    out_delta_samples: *mut u32,
    out_numerator: *mut f32,
    out_denominator: *mut u32,
    out_downbeat: *mut f64,
) -> i32 {
    let Some(clock) = host_clock(user_data) else { return kAudioUnitErr_CannotDoInCurrentContext };
    // SAFETY: the clock lives in the plugin's context while the unit renders.
    let clock = unsafe { &*clock };
    if !out_delta_samples.is_null() {
        // SAFETY: the unit passed a writable output for the sample offset.
        unsafe {
            *out_delta_samples = clock.samples_to_next_beat();
        }
    }
    if !out_numerator.is_null() {
        // SAFETY: the unit passed a writable output for the numerator.
        unsafe {
            *out_numerator = clock.numerator as f32;
        }
    }
    if !out_denominator.is_null() {
        // SAFETY: the unit passed a writable output for the denominator.
        unsafe {
            *out_denominator = clock.denominator;
        }
    }
    if !out_downbeat.is_null() {
        // SAFETY: the unit passed a writable output for the downbeat.
        unsafe {
            *out_downbeat = clock.bar_start;
        }
    }
    0
}

/// `HostCallback_GetTransportState`: whether the song plays, its sample, and its loop.
unsafe extern "C-unwind" fn host_transport_state(
    user_data: *mut c_void,
    out_playing: *mut u8,
    out_changed: *mut u8,
    out_sample: *mut f64,
    out_cycling: *mut u8,
    out_cycle_start: *mut f64,
    out_cycle_end: *mut f64,
) -> i32 {
    let Some(clock) = host_clock(user_data) else { return kAudioUnitErr_CannotDoInCurrentContext };
    // SAFETY: the clock lives in the plugin's context while the unit renders, and the transport
    // callback is the only reader that clears the changed flag.
    let clock = unsafe { &mut *clock };
    let changed = std::mem::take(&mut clock.changed);
    if !out_playing.is_null() {
        // SAFETY: the unit passed a writable output for the playing flag.
        unsafe {
            *out_playing = u8::from(clock.playing);
        }
    }
    if !out_changed.is_null() {
        // SAFETY: the unit passed a writable output for the changed flag.
        unsafe {
            *out_changed = u8::from(changed);
        }
    }
    if !out_sample.is_null() {
        // SAFETY: the unit passed a writable output for the sample position.
        unsafe {
            *out_sample = clock.position;
        }
    }
    if !out_cycling.is_null() {
        // SAFETY: the unit passed a writable output for the cycling flag.
        unsafe {
            *out_cycling = u8::from(clock.cycling);
        }
    }
    if !out_cycle_start.is_null() {
        // SAFETY: the unit passed a writable output for the loop start.
        unsafe {
            *out_cycle_start = clock.cycle_start;
        }
    }
    if !out_cycle_end.is_null() {
        // SAFETY: the unit passed a writable output for the loop end.
        unsafe {
            *out_cycle_end = clock.cycle_end;
        }
    }
    0
}

/// [`host_transport_state`] with the recording flag the second callback asks for.
unsafe extern "C-unwind" fn host_transport_state2(
    user_data: *mut c_void,
    out_playing: *mut u8,
    out_recording: *mut u8,
    out_changed: *mut u8,
    out_sample: *mut f64,
    out_cycling: *mut u8,
    out_cycle_start: *mut f64,
    out_cycle_end: *mut f64,
) -> i32 {
    if !out_recording.is_null() {
        // SAFETY: the unit passed a writable output for the recording flag.
        unsafe {
            *out_recording = 0;
        }
    }
    // SAFETY: the same user data and outputs, one flag shorter.
    unsafe {
        host_transport_state(
            user_data,
            out_playing,
            out_changed,
            out_sample,
            out_cycling,
            out_cycle_start,
            out_cycle_end,
        )
    }
}

/// The unit moved a parameter itself, as its editor does: keep its latest value for the next
/// tick. Called on whichever thread changed the parameter, so it allocates and locks nothing.
unsafe extern "C-unwind" fn parameter_changed(
    user_data: *mut c_void,
    _object: *mut c_void,
    parameter: NonNull<AudioUnitParameter>,
    value: f32,
) {
    let watch = user_data.cast::<ParameterWatch>();
    if watch.is_null() {
        return;
    }
    // SAFETY: the listener's user data is the boxed watch this unit keeps until it disposes the
    // listener.
    let watch = unsafe { &*watch };
    // SAFETY: the unit gave a parameter valid for this callback.
    let id = unsafe { parameter.as_ref().mParameterID };
    if let Some(index) = watch.ids.iter().position(|candidate| *candidate == id)
        && let Some(slot) = watch.values.get(index)
    {
        let value = if value.is_finite() { value } else { 0.0 };
        slot.store(value.to_bits(), Ordering::Relaxed);
        watch.changed.store(true, Ordering::Release);
    }
}

/// The unit's latency property changed: let the next tick read and report it.
unsafe extern "C-unwind" fn latency_changed(
    user_data: NonNull<c_void>,
    _unit: AudioUnit,
    _id: AudioUnitPropertyID,
    _scope: AudioUnitScope,
    _element: AudioUnitElement,
) {
    let watch = user_data.cast::<AtomicBool>();
    // SAFETY: the listener's user data is the boxed watch this unit keeps until it removes the
    // listener.
    let watch = unsafe { watch.as_ref() };
    watch.store(true, Ordering::Release);
}

/// An Audio Unit's Cocoa editor: the view its bundle's factory made for this instance, in one
/// of the host's windows.
struct AuEditor {
    window: crate::window::Window,
    view: Retained<NSView>,
    size: crate::window::Size,
}

impl AuEditor {
    fn open(unit: &Unit, mode: crate::window::Mode, title: &str) -> Result<Self, String> {
        let (path, class_names) = cocoa_view_info(unit.raw)?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
        let bundle = NSBundle::bundleWithURL(&url).ok_or_else(|| format!("the editor's bundle {path} did not load"))?;
        let preferred = NSSize::new(720.0, 480.0);
        let selector = sel!(uiViewForAudioUnit:withSize:);
        let mut made: Option<Retained<NSView>> = None;
        for class_name in &class_names {
            let Some(class) = bundle.classNamed(&NSString::from_str(class_name)) else { continue };
            // SAFETY: a class the bundle just made; `alloc` returns a new object this function
            // releases after the factory call.
            let allocated: *mut AnyObject = unsafe { msg_send![class, alloc] };
            if allocated.is_null() {
                continue;
            }
            // The protocol's factory is an instance method, so the allocated object must be
            // initialized before it is asked for a view. A failed `init` has already let the
            // allocation go.
            // SAFETY: `allocated` is the live +1 object `alloc` returned; `init` consumes that
            // reference and returns this function's own +1 object or nil.
            let initialized: *mut AnyObject = unsafe { msg_send![allocated, init] };
            if initialized.is_null() {
                continue;
            }
            // SAFETY: `init` returned this +1 object; `Retained` releases it when the factory
            // has made the view.
            let Some(factory) = (unsafe { Retained::from_raw(initialized) }) else { continue };
            // Apple's factories take the binding's `OpaqueAudioComponentInstance`; some other
            // AUs (Arturia's, for one) take the C `ComponentInstanceRecord` the typedef names.
            let record = class.verify_sel::<(*mut ComponentInstanceRecord, NSSize), *mut NSView>(selector).is_ok();
            let view: *mut NSView = if record {
                // SAFETY: a live factory and unit; the method returns an autoreleased view,
                // retained here for as long as the window shows it.
                unsafe {
                    msg_send![
                        &*factory,
                        uiViewForAudioUnit: unit.raw.cast::<ComponentInstanceRecord>(),
                        withSize: preferred
                    ]
                }
            } else {
                // SAFETY: as above, for a factory that takes the binding's opaque instance type.
                unsafe { msg_send![&*factory, uiViewForAudioUnit: unit.raw, withSize: preferred] }
            };
            // SAFETY: the factory returned a view with a +0 autoreleased reference; `retain`
            // takes the +1 this editor holds.
            made = unsafe { Retained::retain(view) };
            drop(factory);
            if made.is_some() {
                break;
            }
        }
        let Some(view) = made else { return Err("the plug-in's editor made no view".into()) };
        let frame = view.frame();
        let size = crate::window::Size {
            width: frame.size.width.round().clamp(1.0, 16_384.0) as u32,
            height: frame.size.height.round().clamp(1.0, 16_384.0) as u32,
        };
        let resizable = matches!(mode, crate::window::Mode::Floating);
        let window = crate::window::Window::open_as(mode, title, size, resizable)?;
        let parent = window.handle().cast::<NSView>();
        if parent.is_null() {
            return Err("the editor's window has no view".into());
        }
        // SAFETY: the window's content view is alive for as long as the window (it is in the
        // window's state) and this runs on the main thread.
        let parent = unsafe { &*parent };
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        parent.addSubview(&view);
        view.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(f64::from(size.width), f64::from(size.height))));
        Ok(Self { window, view, size })
    }

    fn size(&self) -> crate::window::Size {
        self.size
    }

    fn resized(&mut self) -> Option<crate::window::Size> {
        let frame = self.view.frame();
        let size = crate::window::Size {
            width: frame.size.width.round().clamp(1.0, 16_384.0) as u32,
            height: frame.size.height.round().clamp(1.0, 16_384.0) as u32,
        };
        (size != self.size).then(|| {
            self.size = size;
            size
        })
    }

    fn fit(&mut self, size: crate::window::Size) {
        crate::window::resize(self.window.id(), size);
        self.view.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(f64::from(size.width), f64::from(size.height))));
        self.size = size;
    }

    fn close(&mut self) {
        self.view.removeFromSuperview();
    }
}

/// The bundle and classes an Audio Unit publishes for its Cocoa editor, from
/// `kAudioUnitProperty_CocoaUI`. The property is a `CFURL` and a variable number of class names;
/// it gives its CF references to the caller, all released here after their text is read.
fn cocoa_view_info(unit: AudioUnit) -> Result<(String, Vec<String>), String> {
    let size = property_size(unit, kAudioUnitProperty_CocoaUI, kAudioUnitScope_Global, 0)
        .ok_or_else(|| "the plug-in has no editor".to_string())?;
    let pointer = size_of::<*mut c_void>();
    if pointer == 0 || size < 2 * pointer as u32 || !size.is_multiple_of(pointer as u32) {
        return Err("the plug-in's editor has no view classes".into());
    }
    let count = usize::try_from(size / pointer as u32).unwrap_or(0);
    if !(2..=MAX_VIEW_CLASSES).contains(&count) {
        return Err("the plug-in's editor names too many view classes".into());
    }
    let mut info = vec![null_mut::<c_void>(); count];
    let mut written = size;
    // SAFETY: a live unit; the buffer holds `count` pointers and the size says how many bytes
    // the call may write.
    let status = unsafe {
        AudioUnitGetProperty(
            unit,
            kAudioUnitProperty_CocoaUI,
            kAudioUnitScope_Global,
            0,
            NonNull::new(info.as_mut_ptr().cast()).unwrap_or(NonNull::dangling()),
            NonNull::from(&mut written),
        )
    };
    if status != 0 {
        return Err("the plug-in has no editor".into());
    }
    let written = usize::try_from(written).unwrap_or(0);
    if written < 2 * pointer || written > size as usize || !written.is_multiple_of(pointer) {
        return Err("the plug-in's editor has no view classes".into());
    }
    let count = written / pointer;
    if !(2..=MAX_VIEW_CLASSES).contains(&count) {
        return Err("the plug-in's editor names too many view classes".into());
    }
    // SAFETY: the property gave +1 references to the URL and each class name.
    let url = unsafe { CFRetained::from_raw(NonNull::new(info[0].cast::<CFURL>()).ok_or("no editor bundle")?) };
    let mut classes = Vec::new();
    for class in info.iter().take(count).skip(1) {
        let Some(class) = NonNull::new(class.cast::<CFString>()) else { continue };
        // SAFETY: as above, a +1 reference to a class name.
        let class = unsafe { CFRetained::from_raw(class) };
        let name = cf_text(&class);
        if !name.is_empty() {
            classes.push(name);
        }
    }
    if classes.is_empty() {
        return Err("the plug-in's editor class names are empty".into());
    }
    let mut path = [0u8; 4096];
    // SAFETY: the buffer is this function's own and as long as the call is told.
    let read = unsafe { url.file_system_representation(true, path.as_mut_ptr(), path.len() as isize) };
    if !read {
        return Err("the editor's bundle path could not be read".into());
    }
    let end = path.iter().position(|byte| *byte == 0).unwrap_or(path.len());
    let path = String::from_utf8_lossy(&path[..end]).into_owned();
    Ok((path, classes))
}

/// A loaded, running Audio Unit and its audio thread.
pub(crate) struct AuPlugin {
    unit: Unit,
    context: Box<RenderContext>,
    audio: Option<thread::JoinHandle<Served>>,
    stop: Arc<AtomicBool>,
    wake_audio: Option<suhina_ipc::ServeWaker>,
    instance: u32,
    editor: Option<AuEditor>,
    /// When an open editor's parameters were last read for changes its listener missed.
    last_parameter_poll: Instant,
}

impl AuPlugin {
    /// Loads the Audio Unit `spec` names (`au:<type>/<subtype>/<manufacturer>`), opens it for
    /// the link's block size at `sample_rate`, and starts serving blocks from `served`.
    pub(crate) fn load(spec: &str, instance: u32, served: Served, sample_rate: f64) -> Result<Self, String> {
        if !spec.starts_with("au:") {
            return Err(format!("{spec:?} is not an Audio Unit"));
        }
        let context = Box::new(RenderContext::new(served.channels() as usize, sample_rate));
        let context_pointer = (&*context as *const RenderContext).cast_mut();
        let unit = Unit::open(spec, sample_rate, served.max_frames() as usize, context_pointer)?;
        let mut plugin = Self {
            unit,
            context,
            audio: None,
            stop: Arc::new(AtomicBool::new(false)),
            wake_audio: None,
            instance,
            editor: None,
            last_parameter_poll: Instant::now(),
        };
        plugin.start_audio(served)?;
        Ok(plugin)
    }

    fn start_audio(&mut self, served: Served) -> Result<(), String> {
        self.stop = Arc::new(AtomicBool::new(false));
        self.wake_audio = Some(served.waker().map_err(|e| e.to_string())?);
        let context = (&*self.context as *const RenderContext).cast_mut();
        let block = AuBlock::new(&self.unit, context, served.channels() as usize);
        let stop = self.stop.clone();
        let instance = self.instance;
        let audio = thread::Builder::new()
            .name("plug-in audio".into())
            .spawn(move || {
                let _realtime = crate::real_time_thread();
                serve(instance, block, served, &stop)
            })
            .map_err(|e| e.to_string())?;
        self.audio = Some(audio);
        Ok(())
    }

    /// Asks the audio thread to stop and waits up to `wait` for it; whether it stopped.
    fn stop_audio(&mut self, wait: Duration) -> bool {
        crate::audio_stopped(&self.stop, self.wake_audio.as_ref(), self.audio.as_ref(), wait)
    }

    pub(crate) fn open_editor(
        &mut self,
        mode: crate::window::Mode,
        title: Option<&str>,
    ) -> Result<crate::window::Size, String> {
        if let Some(editor) = &self.editor {
            return Ok(editor.size());
        }
        // A view of this process cannot attach to the engine's window on macOS. Say so before
        // making the plug-in's view, so the retry in a window of its own is the first one.
        if matches!(mode, crate::window::Mode::Embedded { .. }) {
            return Err("a plug-in's editor opens in a window of its own on this system".into());
        }
        let editor = AuEditor::open(&self.unit, mode, title.unwrap_or(self.unit.name()))?;
        let size = editor.size();
        self.editor = Some(editor);
        Ok(size)
    }

    pub(crate) fn set_editor_title(&self, title: &str) {
        if let Some(editor) = &self.editor {
            crate::window::set_title(editor.window.id(), title);
        }
    }

    pub(crate) fn place_editor(&self, _placement: crate::window::Placement) {}

    pub(crate) fn fit_editor(&mut self, size: crate::window::Size) {
        if let Some(editor) = &mut self.editor {
            editor.fit(size);
        }
    }

    pub(crate) fn editor_resized(&mut self) -> Option<crate::window::Size> {
        self.editor.as_mut().and_then(AuEditor::resized)
    }

    pub(crate) fn close_editor(&mut self) {
        if let Some(mut editor) = self.editor.take() {
            editor.close();
        }
    }

    pub(crate) fn editor_tick(&mut self) -> bool {
        let Some(editor) = &self.editor else { return false };
        if crate::window::take_close_request(editor.window.id()) {
            self.close_editor();
            true
        } else {
            false
        }
    }

    pub(crate) fn latency(&self) -> u32 {
        self.unit.latency()
    }

    pub(crate) fn latency_changed(&mut self) -> Option<u32> {
        let latency = self.unit.take_latency_change()?;
        // ADR 0041: a latency change restarts the unit for PDC, as the other formats do. Only a
        // restart that worked reports the new value; after a failed one the instance recovers
        // through its unanswered blocks, as the host has no failure message.
        match self.restart_audio() {
            Ok(()) => Some(latency),
            Err(why) => {
                eprintln!("Audio Unit {}: could not restart after a latency change: {why}", self.unit.name());
                None
            }
        }
    }

    /// Restarts the audio thread on the same link after the unit's state changed.
    fn restart_audio(&mut self) -> Result<(), String> {
        if !self.stop_audio(crate::UNLOAD_WAIT) {
            return Err("its audio thread does not stop".into());
        }
        let served =
            self.audio.take().ok_or("it has no audio thread")?.join().map_err(|_| "its audio thread failed")?;
        self.start_audio(served)
    }

    pub(crate) fn reset_audio(&mut self) -> Result<u32, String> {
        if !self.stop_audio(crate::UNLOAD_WAIT) {
            return Err(format!("{}: its audio thread does not stop", self.unit.name()));
        }
        let served =
            self.audio.take().ok_or("it has no audio thread")?.join().map_err(|_| "its audio thread failed")?;
        // Reset the unit, then restart its audio thread even when the reset failed: the thread
        // belongs to the instance, not to the reset.
        let reset = self.unit.reset();
        let started = self.start_audio(served);
        reset?;
        started?;
        Ok(self.unit.latency())
    }

    pub(crate) fn reconfigure(&mut self, sample_rate: f64) -> Result<u32, String> {
        if (sample_rate - self.unit.sample_rate).abs() < f64::EPSILON {
            return Ok(self.unit.latency());
        }
        if !self.stop_audio(crate::UNLOAD_WAIT) {
            return Err(format!("{}: its audio thread does not stop", self.unit.name()));
        }
        let served =
            self.audio.take().ok_or("it has no audio thread")?.join().map_err(|_| "its audio thread failed")?;
        let previous = self.unit.sample_rate;
        match self.unit.reconfigure(sample_rate) {
            Ok(latency) => {
                self.start_audio(served)?;
                Ok(latency)
            }
            Err(why) => {
                // The instance stays in the host, so give it back the rate it had and run it
                // again; a failed change must not leave it without an audio thread. If the
                // rollback itself fails, leave the thread stopped: it has no resources to run.
                if let Err(restore) = self.unit.reconfigure(previous) {
                    return Err(format!("{why}; returning to {previous} Hz also failed: {restore}"));
                }
                if let Err(start) = self.start_audio(served) {
                    eprintln!("Audio Unit {}: could not restart after a failed rate change: {start}", self.unit.name());
                }
                Err(why)
            }
        }
    }

    pub(crate) fn params(&mut self) -> Result<Vec<ParamInfo>, String> {
        Ok(self.unit.params())
    }

    pub(crate) fn set_param(&mut self, id: u32, value: f64) -> Result<ParamInfo, String> {
        self.unit.set_param(id, value)
    }

    pub(crate) fn param_texts(&mut self, id: u32, values: &[f64]) -> Vec<String> {
        self.unit.param_texts(id, values)
    }

    pub(crate) fn state(&mut self) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
        Ok((self.unit.state()?, None))
    }

    pub(crate) fn set_state(&mut self, data: &[u8], _controller: Option<&[u8]>) -> Result<(), String> {
        // Setting a full state changes values and properties the render thread reads. Stop it
        // first, as the AUv3 path does; a running unit must not see half a state.
        if !self.stop_audio(crate::UNLOAD_WAIT) {
            return Err(format!("{}: its audio thread does not stop", self.unit.name()));
        }
        let served =
            self.audio.take().ok_or("it has no audio thread")?.join().map_err(|_| "its audio thread failed")?;
        let loaded = self.unit.set_state(data);
        let started = self.start_audio(served);
        match loaded {
            Err(e) => Err(e),
            Ok(()) => started,
        }
    }

    pub(crate) fn tick(&mut self) -> Vec<(u32, f64)> {
        let mut changes = self.unit.take_parameter_changes();
        if self.editor.is_some() && self.last_parameter_poll.elapsed() >= PARAMETER_POLL {
            self.last_parameter_poll = Instant::now();
            changes.extend(self.unit.poll_parameter_changes());
        }
        changes
    }

    pub(crate) fn unload(mut self: Box<Self>) {
        if self.stop_audio(crate::UNLOAD_WAIT) {
            if let Some(audio) = self.audio.take() {
                let _ = audio.join();
            }
            self.close_editor();
            drop(self);
        } else {
            // Stuck in the plug-in: left as it is, never closed or freed under it.
            std::mem::forget(self);
        }
    }
}

/// Serves `served` on the calling thread, `instance`'s audio thread, until `stop` is set.
fn serve(instance: u32, block: AuBlock, mut served: Served, stop: &AtomicBool) -> Served {
    let _ = crate::audio::serve(instance, block, &mut served, stop);
    served
}

/// The timestamp a block is rendered for: sample time on, everything else zero.
pub(crate) fn empty_timestamp() -> AudioTimeStamp {
    AudioTimeStamp {
        mSampleTime: 0.0,
        mHostTime: 0,
        mRateScalar: 1.0,
        mWordClockTime: 0,
        mSMPTETime: SMPTETime {
            mSubframes: 0,
            mSubframeDivisor: 0,
            mCounter: 0,
            mType: SMPTETimeType(0),
            mFlags: SMPTETimeFlags(0),
            mHours: 0,
            mMinutes: 0,
            mSeconds: 0,
            mFrames: 0,
        },
        mFlags: AudioTimeStampFlags::NothingValid,
        mReserved: 0,
    }
}

/// `spec` as the component description it names, and whether it is the AUv3 form `au3:` rather
/// than AUv2's `au:`.
pub(crate) fn parse_spec(spec: &str) -> Result<(AudioComponentDescription, bool), String> {
    let (rest, v3) = if let Some(rest) = spec.strip_prefix("au3:") {
        (rest, true)
    } else if let Some(rest) = spec.strip_prefix("au:") {
        (rest, false)
    } else {
        return Err(format!("{spec:?} is not an Audio Unit"));
    };
    let mut parts = rest.split('/');
    let component_type = parts.next().ok_or_else(|| format!("{spec:?} names no type"))?;
    let component_sub_type = parts.next().ok_or_else(|| format!("{spec:?} names no subtype"))?;
    let component_manufacturer = parts.next().ok_or_else(|| format!("{spec:?} names no manufacturer"))?;
    if parts.next().is_some() {
        return Err(format!("{spec:?} has more than a type, subtype and manufacturer"));
    }
    Ok((
        AudioComponentDescription {
            componentType: fourcc(component_type)?,
            componentSubType: fourcc(component_sub_type)?,
            componentManufacturer: fourcc(component_manufacturer)?,
            componentFlags: 0,
            componentFlagsMask: 0,
        },
        v3,
    ))
}

/// A four-character code, or its eight hexadecimal digits when it is not printable.
pub(crate) fn fourcc(text: &str) -> Result<u32, String> {
    if text.len() == 4 {
        let bytes: Vec<u8> = text.bytes().collect();
        if bytes.iter().all(u8::is_ascii_graphic) {
            return Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
        }
    }
    if text.len() == 8 {
        return u32::from_str_radix(text, 16).map_err(|_| format!("{text:?} is not a four-character code"));
    }
    Err(format!("{text:?} is not a four-character code"))
}

/// The unit's name from `AudioComponentCopyName`, released after it is read.
pub(crate) fn component_name(component: AudioComponent) -> Option<String> {
    let mut name: *const CFString = std::ptr::null();
    // SAFETY: the component comes from AudioComponentFindNext, and the out-pointer is this
    // function's own; a successful call gives a reference this function releases below.
    let status = unsafe { objc2_audio_toolbox::AudioComponentCopyName(component, NonNull::from(&mut name)) };
    if status != 0 || name.is_null() {
        return None;
    }
    // SAFETY: the successful call gave a CFString this function owns; the reference is turned
    // into a `CFRetained` so it is released exactly once.
    let retained = unsafe { CFRetained::from_raw(NonNull::new(name.cast_mut())?) };
    Some(cf_text(&retained))
}

/// A `CFString` as UTF-8, empty when it cannot be read.
pub(crate) fn cf_text(text: &CFString) -> String {
    let mut buffer = [0 as c_char; MAX_NAME];
    // SAFETY: the buffer is this function's own, and the call writes at most its length.
    let written =
        unsafe { text.c_string(buffer.as_mut_ptr(), buffer.len() as isize, CFStringBuiltInEncodings::EncodingUTF8.0) };
    if written { c_text(&buffer) } else { String::new() }
}

/// A 0 to 1 value as a 7-bit MIDI byte; a value that is no number is 0.
pub(crate) fn midi_byte(value: f32) -> u32 {
    if value.is_finite() { (value.clamp(0.0, 1.0) * 127.0).round() as u32 } else { 0 }
}

/// A NUL-terminated C string as UTF-8, up to its first NUL.
pub(crate) fn c_text(text: &[c_char]) -> String {
    let bytes: Vec<u8> = text.iter().map(|byte| *byte as u8).take_while(|byte| *byte != 0).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The plug-in `spec` names, as a scan describes it: an effect or an instrument, by its
/// component triple, with no file to load in particular.
pub(crate) fn describe(spec: &str) -> Result<Vec<PluginInfo>, String> {
    let (description, wants_v3) = parse_spec(spec)?;
    // SAFETY: the description is this function's own; null asks for the first match.
    let component = unsafe { AudioComponentFindNext(null_mut(), NonNull::from(&description)) };
    if component.is_null() {
        return Err(format!("no Audio Unit {spec} is installed"));
    }
    let mut found = AudioComponentDescription {
        componentType: 0,
        componentSubType: 0,
        componentManufacturer: 0,
        componentFlags: 0,
        componentFlagsMask: 0,
    };
    // SAFETY: the component came from AudioComponentFindNext; the description is this
    // function's own.
    let status = unsafe { objc2_audio_toolbox::AudioComponentGetDescription(component, NonNull::from(&mut found)) };
    if status == 0 && is_auv3(&found) != wants_v3 {
        let kind = if wants_v3 { "an AUv2, not an AUv3" } else { "an AUv3, not an AUv2" };
        return Err(format!("the Audio Unit {spec} is {kind}"));
    }
    let found = plugin_info(component, Some(spec), &HashMap::new())
        .ok_or_else(|| format!("the Audio Unit {spec} is not an effect or an instrument"))?;
    if let Some(reason) = found.incompatible {
        return Err(reason);
    }
    Ok(vec![found.plugin])
}

/// Every Audio Unit registered with the system that is an effect or an instrument, AUv2 and
/// AUv3 alike. An AUv3 is listed under its `au3:<type>/<subtype>/<manufacturer>` entry.
pub(crate) fn scan_all() -> Vec<ScannedAu> {
    let wildcard = AudioComponentDescription {
        componentType: 0,
        componentSubType: 0,
        componentManufacturer: 0,
        componentFlags: 0,
        componentFlagsMask: 0,
    };
    let mut bundles = component_bundles();
    bundles.extend(au3_bundles());
    let mut previous: AudioComponent = null_mut();
    let mut found = Vec::new();
    loop {
        // SAFETY: `previous` is either null or a component AudioComponentFindNext returned
        // before; the wildcard description is this function's own and lives for the call.
        let component = unsafe { AudioComponentFindNext(previous, NonNull::from(&wildcard)) };
        if component.is_null() {
            break;
        }
        previous = component;
        if let Some(au) = plugin_info(component, None, &bundles) {
            found.push(au);
        }
    }
    found.sort_by(|a, b| a.plugin.name.cmp(&b.plugin.name).then_with(|| a.plugin.id.cmp(&b.plugin.id)));
    found.dedup_by(|a, b| a.plugin.id == b.plugin.id);
    found
}

/// Whether the component type is an instrument: a music device, or an audio generator.
pub(crate) fn is_instrument_type(component_type: u32) -> bool {
    component_type == kAudioUnitType_MusicDevice || component_type == kAudioUnitType_Generator
}

/// What the registry says about a component's architectures and bundle.
#[derive(Default)]
struct Configuration {
    architectures: Option<Vec<String>>,
    bundle: Option<PathBuf>,
}

/// Reads the component's `AudioComponentCopyConfigurationInfo` dictionary.
fn configuration(component: AudioComponent) -> Configuration {
    let mut info: *const CFDictionary = null_mut();
    // SAFETY: the component comes from AudioComponentFindNext; the out-pointer is this
    // function's own and points at a dictionary the successful call gives this call.
    let status = unsafe { AudioComponentCopyConfigurationInfo(component, NonNull::from(&mut info)) };
    if status != 0 {
        return Configuration::default();
    }
    let Some(info) = NonNull::<CFDictionary>::new(info.cast_mut()) else { return Configuration::default() };
    // SAFETY: the successful call gave a dictionary this function owns, released once here.
    let dictionary = unsafe { CFRetained::from_raw(info) };
    // SAFETY: an Audio Unit configuration dictionary has string keys and values; a value read
    // as a string is then cast to the type its key promises.
    let dictionary: &CFDictionary<CFString, CFString> = unsafe { dictionary.cast_unchecked() };
    let value = |key: &str| dictionary.get(&CFString::from_str(key));
    let architectures = value(kAudioUnitConfigurationInfo_AvailableArchitectures.to_str().unwrap_or_default())
        .and_then(|value| {
            // SAFETY: `AvailableArchitectures` is an array of strings.
            let array: CFRetained<CFArray<CFString>> = unsafe { CFRetained::cast_unchecked(value) };
            let architectures: Vec<String> = array.iter().map(|architecture| architecture.to_string()).collect();
            (!architectures.is_empty()).then_some(architectures)
        });
    let bundle = value(kAudioUnitConfigurationInfo_IconURL.to_str().unwrap_or_default()).and_then(|value| {
        // SAFETY: `IconURL` is a string URL, as `NSURL` takes it.
        let icon: CFRetained<CFString> = unsafe { CFRetained::cast_unchecked(value) };
        let url = NSURL::URLWithString(&NSString::from_str(&icon.to_string()))?;
        let path = url.path()?;
        bundle_containing(Path::new(&path.to_string()))
    });
    Configuration { architectures, bundle }
}

/// The processor this host runs on, in the words `AvailableArchitectures` uses.
fn current_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        other => other,
    }
}

/// The processors the executable inside `bundle` is built for, read from its own header. The
/// registry's configuration info gives the same answer, but asking it for every Audio Unit can
/// take seconds each; a bundle that is already found answers from its file. `None` when the
/// bundle's executable cannot be read, so the caller asks the registry instead.
fn bundle_architectures(bundle: &Path) -> Option<Vec<suhina_plugins::arch::Arch>> {
    let executable = suhina_plugins::arch::executable(bundle)?;
    let mut header = Vec::new();
    fs::File::open(executable).ok()?.take(4096).read_to_end(&mut header).ok()?;
    suhina_plugins::arch::read(&header)
}

/// Why the code built for `architectures` cannot load here, when it is built only for others.
fn incompatible_architectures(architectures: &[suhina_plugins::arch::Arch], name: &str) -> Option<String> {
    let here = suhina_plugins::arch::Arch::this_program()?;
    if architectures.contains(&here) {
        return None;
    }
    let built: Vec<&str> = architectures.iter().map(|architecture| architecture.name()).collect();
    Some(format!("{name} is built for {}; this Mac runs {}", built.join(", "), here.name()))
}

/// Why a component can't load here, when it is built only for other processors.
fn incompatible_reason(architectures: &[String], name: &str) -> Option<String> {
    let current = current_arch();
    if architectures.iter().any(|architecture| architecture.starts_with(current)) {
        return None;
    }
    Some(format!("{name} is built for {}; this Mac runs {current}", architectures.join(", ")))
}

/// The `.component`, `.app` or `.appex` bundle a file belongs to.
fn bundle_containing(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|ancestor| {
            ancestor
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| matches!(extension, "component" | "app" | "appex"))
        })
        .map(Path::to_path_buf)
}

/// The AUv2 component bundles installed on this Mac, by component triple: the folders' own
/// `Info.plist` files name the components they publish.
fn component_bundles() -> HashMap<String, PathBuf> {
    let mut bundles = HashMap::new();
    let mut folders = Vec::new();
    if let Some(home) = env::var_os("HOME") {
        folders.push(PathBuf::from(home).join("Library/Audio/Plug-Ins/Components"));
    }
    folders.push(PathBuf::from("/Library/Audio/Plug-Ins/Components"));
    folders.push(PathBuf::from("/System/Library/Components"));
    for folder in folders {
        let Ok(entries) = fs::read_dir(folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "component") {
                continue;
            }
            for triple in component_triples(&path) {
                bundles.entry(triple).or_insert_with(|| path.clone());
            }
        }
    }
    bundles
}

/// The component triples a `.component` bundle publishes.
fn component_triples(path: &Path) -> Vec<String> {
    let Some(bundle) = NSBundle::bundleWithPath(&NSString::from_str(&path.display().to_string())) else {
        return Vec::new();
    };
    let Some(info) = bundle.infoDictionary() else { return Vec::new() };
    let Some(components) = info.objectForKey(&NSString::from_str("AudioComponents")) else { return Vec::new() };
    let Ok(components) = components.downcast::<NSArray>() else { return Vec::new() };
    audio_component_triples(&components, "")
}

/// The component triples in one `AudioComponents` array. An entry of another type is skipped:
/// an `Info.plist` is not this host's, so it may hold anything.
fn audio_component_triples(components: &NSArray, prefix: &str) -> Vec<String> {
    components
        .iter()
        .filter_map(|component| {
            let component = component.downcast::<NSDictionary>().ok()?;
            // SAFETY: `AudioComponents` entries are dictionaries with string keys; an entry of
            // another type was skipped above.
            let component = unsafe { Retained::cast_unchecked::<NSDictionary<NSString, AnyObject>>(component) };
            let field = |key: &str| {
                component
                    .objectForKey(&NSString::from_str(key))
                    .and_then(|value| value.downcast::<NSString>().ok())
                    .map(|value| value.to_string())
            };
            Some(format!("{prefix}{}/{}/{}", field("type")?, field("subtype")?, field("manufacturer")?))
        })
        .collect()
}

/// The AUv3 app extensions installed on this Mac, by `au3:` entry: `pluginkit` lists them, and
/// each extension's `Info.plist` names the components it publishes.
fn au3_bundles() -> HashMap<String, PathBuf> {
    let mut bundles = HashMap::new();
    let Ok(output) = Command::new("/usr/bin/pluginkit").args(["-m", "-v"]).output() else { return bundles };
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let Some((_, path)) = line.rsplit_once('\t') else { continue };
        let path = PathBuf::from(path.trim());
        if path.extension().is_none_or(|extension| extension != "appex") {
            continue;
        }
        for triple in appex_triples(&path) {
            bundles.entry(triple).or_insert_with(|| path.clone());
        }
    }
    bundles
}

/// The `au3:` entries the Audio Components an app extension publishes name.
fn appex_triples(path: &Path) -> Vec<String> {
    let Some(bundle) = NSBundle::bundleWithPath(&NSString::from_str(&path.display().to_string())) else {
        return Vec::new();
    };
    let Some(info) = bundle.infoDictionary() else { return Vec::new() };
    let Some(extension) = info.objectForKey(&NSString::from_str("NSExtension")) else { return Vec::new() };
    let Ok(extension) = extension.downcast::<NSDictionary>() else { return Vec::new() };
    // SAFETY: `NSExtension` is a dictionary with string keys.
    let extension = unsafe { Retained::cast_unchecked::<NSDictionary<NSString, AnyObject>>(extension) };
    let Some(attributes) = extension.objectForKey(&NSString::from_str("NSExtensionAttributes")) else {
        return Vec::new();
    };
    let Ok(attributes) = attributes.downcast::<NSDictionary>() else { return Vec::new() };
    // SAFETY: `NSExtensionAttributes` is a dictionary with string keys.
    let attributes = unsafe { Retained::cast_unchecked::<NSDictionary<NSString, AnyObject>>(attributes) };
    let Some(components) = attributes.objectForKey(&NSString::from_str("AudioComponents")) else {
        return Vec::new();
    };
    let Ok(components) = components.downcast::<NSArray>() else { return Vec::new() };
    audio_component_triples(&components, "au3:")
}

/// One registered component as the catalog describes it; `None` for a component this host
/// does not offer (a mixer, a format converter, a panner, an output unit) or one whose AUv2 or
/// AUv3 form `spec` does not name.
fn plugin_info(component: AudioComponent, spec: Option<&str>, bundles: &HashMap<String, PathBuf>) -> Option<ScannedAu> {
    let mut description = AudioComponentDescription {
        componentType: 0,
        componentSubType: 0,
        componentManufacturer: 0,
        componentFlags: 0,
        componentFlagsMask: 0,
    };
    // SAFETY: `component` comes from the registry; the description is this function's own.
    let status =
        unsafe { objc2_audio_toolbox::AudioComponentGetDescription(component, NonNull::from(&mut description)) };
    if status != 0 {
        return None;
    }
    let v3 = is_auv3(&description);
    if let Some(spec) = spec
        && spec.starts_with("au3:") != v3
    {
        return None;
    }
    let instrument = is_instrument_type(description.componentType);
    if !instrument
        && description.componentType != kAudioUnitType_Effect
        && description.componentType != kAudioUnitType_MusicEffect
    {
        return None;
    }
    let triple = triple(&description);
    let full = component_name(component).unwrap_or_default();
    let (vendor, name) = match full.split_once(": ") {
        Some((vendor, name)) if !name.is_empty() => (vendor.to_string(), name.to_string()),
        _ => (manufacturer_name(description.componentManufacturer), full),
    };
    let name = if name.is_empty() { triple.clone() } else { name };
    let id = if v3 { format!("au3:{triple}") } else { triple };
    let path = spec.map_or_else(|| PathBuf::from(&id), PathBuf::from);
    let known = bundles.get(&id).cloned();
    let (bundle, incompatible) = match &known {
        // The registry's configuration info can take a moment for each unit. A component whose
        // bundle the standard folders (or pluginkit for an AUv3) already named is read from the
        // bundle's own executable instead, and only an unreadable one asks the registry.
        Some(bundle) => match bundle_architectures(bundle) {
            Some(architectures) => (known, incompatible_architectures(&architectures, &name)),
            None => {
                let configuration = configuration(component);
                let incompatible = configuration.architectures.as_deref().and_then(|a| incompatible_reason(a, &name));
                (known, incompatible)
            }
        },
        None => {
            let configuration = configuration(component);
            let incompatible = configuration.architectures.as_deref().and_then(|a| incompatible_reason(a, &name));
            (configuration.bundle, incompatible)
        }
    };
    Some(ScannedAu {
        plugin: PluginInfo {
            path,
            id,
            name,
            vendor,
            version: component_version(component),
            features: vec![if instrument { "instrument" } else { "audio-effect" }.to_string()],
            replaces: Vec::new(),
            ara: false,
        },
        bundle,
        incompatible,
    })
}

/// The component `description` in the form a plug-in spec and a catalog id use: each part as
/// four printable characters, or its eight hexadecimal digits.
pub(crate) fn triple(description: &AudioComponentDescription) -> String {
    format!(
        "{}/{}/{}",
        fourcc_name(description.componentType),
        fourcc_name(description.componentSubType),
        fourcc_name(description.componentManufacturer)
    )
}

/// A four-character code as text when it is printable, else as eight hexadecimal digits. The
/// inverse of [`fourcc`].
pub(crate) fn fourcc_name(value: u32) -> String {
    let bytes = value.to_be_bytes();
    if bytes.iter().all(u8::is_ascii_graphic) {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        format!("{value:08X}")
    }
}

pub(crate) fn manufacturer_name(manufacturer: u32) -> String {
    if manufacturer == kAudioUnitManufacturer_Apple { "Apple".to_string() } else { fourcc_name(manufacturer) }
}

/// A component's version as `major.minor.dot`, the form `AudioComponentGetVersion` packs.
pub(crate) fn component_version(component: AudioComponent) -> String {
    let mut version = 0u32;
    // SAFETY: `component` comes from the registry; the out-pointer is this function's own.
    let status = unsafe { objc2_audio_toolbox::AudioComponentGetVersion(component, NonNull::from(&mut version)) };
    if status != 0 {
        return String::new();
    }
    format!("{}.{}.{}", (version >> 16) & 0xFFFF, (version >> 8) & 0xFF, version & 0xFF)
}

/// A parameter value within `min`..`max`, or `None` when the value is not a number or the range
/// itself is not one. A unit that reports a NaN bound is refused rather than panicking in
/// `clamp`, since bounds are the unit's input.
pub(crate) fn clamped_value(min: f64, max: f64, value: f64) -> Option<f32> {
    if !value.is_finite() || min.is_nan() || max.is_nan() {
        return None;
    }
    let value = value.clamp(min.min(max), min.max(max));
    value.is_finite().then_some(value as f32)
}

/// The steps and list flag of a parameter whose unit gave `choices` value names: a list only
/// when the count matches the parameter's whole-number range (a 0..1 switch has 2 names).
pub(crate) fn value_steps(choices: usize, min: f32, max: f32) -> (u32, bool) {
    let span = f64::from(max) - f64::from(min);
    let listed = choices > 1 && span.is_finite() && (choices as f64 - (span.round() + 1.0)).abs() <= 0.5;
    if listed { (u32::try_from(choices - 1).unwrap_or(u32::MAX), true) } else { (0, false) }
}

/// The channel counts a bus is offered, in order: two for the stereo link, the channels it
/// already has, then one for a mono bus.
fn format_candidates(current: Option<usize>) -> Vec<usize> {
    let mut candidates = Vec::new();
    for channels in [2usize, current.unwrap_or(0), 1] {
        if channels > 0 && channels <= MAX_CHANNELS && !candidates.contains(&channels) {
            candidates.push(channels);
        }
    }
    candidates
}

/// The planar float stream format the host gives a bus with `channels` channels.
fn stream_format(sample_rate: f64, channels: usize) -> AudioStreamBasicDescription {
    AudioStreamBasicDescription {
        mSampleRate: sample_rate,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked | kAudioFormatFlagIsNonInterleaved,
        mBytesPerPacket: size_of::<f32>() as u32,
        mFramesPerPacket: 1,
        mBytesPerFrame: size_of::<f32>() as u32,
        mChannelsPerFrame: u32::try_from(channels).unwrap_or(1),
        mBitsPerChannel: 32,
        mReserved: 0,
    }
}

/// Whether the unit's stream format is the planar float layout the host's callback fills.
fn planar_float(format: &AudioStreamBasicDescription, sample_rate: f64) -> bool {
    format.mFormatID == kAudioFormatLinearPCM
        && format.mFormatFlags & kAudioFormatFlagIsFloat != 0
        && format.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0
        && (format.mSampleRate - sample_rate).abs() < 0.5
}

fn set_property<T>(unit: AudioUnit, id: u32, scope: u32, element: u32, value: &T) -> bool {
    let size = u32::try_from(size_of::<T>()).unwrap_or(0);
    // SAFETY: a live unit; the value is this function's argument and lives for the call.
    let status = unsafe { AudioUnitSetProperty(unit, id, scope, element, (value as *const T).cast(), size) };
    status == 0
}

fn get_property<T>(unit: AudioUnit, id: u32, scope: u32, element: u32) -> Option<T> {
    let mut value = MaybeUninit::<T>::uninit();
    let expected = u32::try_from(size_of::<T>()).unwrap_or(0);
    let mut size = expected;
    // SAFETY: a live unit; the output points at this function's own uninitialized storage, and
    // the size says how much the call may write. A successful call initialized `value`.
    let status = unsafe {
        AudioUnitGetProperty(
            unit,
            id,
            scope,
            element,
            NonNull::new(value.as_mut_ptr().cast()).unwrap_or(NonNull::dangling()),
            NonNull::from(&mut size),
        )
    };
    // A property that writes fewer bytes than `T` leaves the rest of `value` uninitialized.
    if status != 0 || size != expected {
        return None;
    }
    // SAFETY: the call succeeded and wrote every byte of `value`.
    Some(unsafe { value.assume_init() })
}

fn property_size(unit: AudioUnit, id: u32, scope: u32, element: u32) -> Option<u32> {
    let mut size = 0u32;
    // SAFETY: a live unit; the size is this function's own output and the writable flag is not
    // asked for.
    let status = unsafe { AudioUnitGetPropertyInfo(unit, id, scope, element, &mut size, std::ptr::null_mut()) };
    (status == 0).then_some(size)
}

#[cfg(test)]
#[path = "au_tests.rs"]
mod tests;
