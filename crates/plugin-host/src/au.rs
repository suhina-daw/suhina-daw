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
use std::ffi::{c_char, c_void};
use std::mem::{MaybeUninit, size_of};
use std::path::PathBuf;
use std::ptr::{NonNull, null_mut};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSView;
use objc2_audio_toolbox::{
    AUParameterFormatValue, AURenderCallbackStruct, AudioComponent, AudioComponentDescription, AudioComponentFindNext,
    AudioComponentInstance, AudioComponentInstanceDispose, AudioComponentInstanceNew, AudioUnit,
    AudioUnitCocoaViewInfo, AudioUnitGetParameter, AudioUnitGetProperty, AudioUnitGetPropertyInfo, AudioUnitInitialize,
    AudioUnitParameter, AudioUnitParameterID, AudioUnitParameterInfo, AudioUnitParameterOptions, AudioUnitRender,
    AudioUnitRenderActionFlags, AudioUnitReset, AudioUnitSetParameter, AudioUnitSetProperty, AudioUnitUninitialize,
    MusicDeviceMIDIEvent, kAudioUnitManufacturer_Apple, kAudioUnitProperty_ClassInfo, kAudioUnitProperty_CocoaUI,
    kAudioUnitProperty_Latency, kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitProperty_ParameterInfo,
    kAudioUnitProperty_ParameterList, kAudioUnitProperty_SetRenderCallback, kAudioUnitProperty_StreamFormat,
    kAudioUnitScope_Global, kAudioUnitScope_Input, kAudioUnitScope_Output, kAudioUnitType_Effect,
    kAudioUnitType_MusicDevice, kAudioUnitType_MusicEffect,
};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp, AudioTimeStampFlags, SMPTETime,
    SMPTETimeFlags, SMPTETimeType, kAudioFormatFlagIsFloat, kAudioFormatFlagIsNonInterleaved, kAudioFormatFlagIsPacked,
    kAudioFormatLinearPCM,
};
use objc2_core_foundation::{
    CFData, CFPropertyList, CFPropertyListFormat, CFRetained, CFString, CFStringBuiltInEncodings,
};
use objc2_foundation::{NSBundle, NSPoint, NSRect, NSSize, NSString, NSURL};
use suhina_ipc::{Event, EventKind, Served};
use suhina_plugins::ParamInfo;
use suhina_plugins::scan::PluginInfo;

use crate::planar::Planar;

/// Most channels an Audio Unit may declare before it is refused. The link carries its first
/// ones; a unit that asks for more than this is not one this first version serves.
const MAX_CHANNELS: usize = 256;
/// Most parameters listed for one unit.
const MAX_PARAMS: usize = 4096;
/// Most bytes one state may hold.
const MAX_STATE: usize = 256 * 1024 * 1024;
/// The name a unit gives, read through `AudioComponentCopyName`.
const MAX_NAME: usize = 256;

/// The input the Audio Unit's render callback copies from: the link's interleaved block, and
/// how many frames and channels it has. The audio thread writes these before `AudioUnitRender`
/// and the callback reads them during it, on the same thread.
struct RenderContext {
    input: UnsafeCell<*const f32>,
    frames: UnsafeCell<usize>,
    link_channels: usize,
}

impl RenderContext {
    fn new(link_channels: usize) -> Self {
        Self { input: UnsafeCell::new(std::ptr::null()), frames: UnsafeCell::new(0), link_channels }
    }
}

/// An `AudioBufferList` with room for `channels` buffers, allocated once on the control thread.
/// Its storage is a run of `u64`s so the list starts on an eight-byte boundary; the buffers
/// after the first are reached through the first `AudioBuffer`'s address.
struct AudioBuffers {
    storage: Vec<u64>,
}

impl AudioBuffers {
    fn new(channels: usize) -> Self {
        let extra = channels.saturating_sub(1).saturating_mul(size_of::<AudioBuffer>());
        let bytes = size_of::<AudioBufferList>().saturating_add(extra);
        Self { storage: vec![0; bytes.div_ceil(size_of::<u64>())] }
    }

    fn as_mut(&mut self) -> NonNull<AudioBufferList> {
        NonNull::new(self.storage.as_mut_ptr().cast()).unwrap_or(NonNull::dangling())
    }
}

/// A loaded Audio Unit and what its host reads from it between blocks.
struct Unit {
    raw: AudioUnit,
    initialized: bool,
    sample_rate: f64,
    max_frames: usize,
    input_channels: usize,
    output_channels: usize,
    /// Its component is a music device: notes and controllers go to it.
    instrument: bool,
    latency: u32,
    parameter_ids: Vec<AudioUnitParameterID>,
    name: String,
    context: *mut RenderContext,
}

impl Unit {
    /// Finds the component `spec` names, makes an instance, gives it the host's planar float
    /// format and starts it. The context is the input the render callback reads.
    fn open(spec: &str, sample_rate: f64, max_frames: usize, context: *mut RenderContext) -> Result<Self, String> {
        let description = parse_spec(spec)?;
        // SAFETY: the description is this function's own and lives for the call; null asks
        // AudioComponentFindNext for the first match.
        let component = unsafe { AudioComponentFindNext(null_mut(), NonNull::from(&description)) };
        if component.is_null() {
            return Err(format!("no Audio Unit {spec} is installed"));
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
            input_channels: 0,
            output_channels: 0,
            instrument: description.componentType == kAudioUnitType_MusicDevice,
            latency: 0,
            parameter_ids: Vec::new(),
            name: component_name(component).unwrap_or_else(|| spec.to_string()),
            context,
        };
        unit.set_formats()?;
        unit.initialize()?;
        unit.input_channels = unit.channels(kAudioUnitScope_Input);
        unit.output_channels = unit.channels(kAudioUnitScope_Output);
        if unit.output_channels == 0 {
            return Err(format!("the Audio Unit {spec} declares no output channels"));
        }
        unit.parameter_ids = unit.read_parameter_ids();
        unit.latency = unit.read_latency();
        Ok(unit)
    }

    /// Sets the host's format on the input and output sides. A unit without an input side (an
    /// instrument or generator) may refuse the input scope; the output side must take it.
    fn set_formats(&mut self) -> Result<(), String> {
        let format = AudioStreamBasicDescription {
            mSampleRate: self.sample_rate,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked | kAudioFormatFlagIsNonInterleaved,
            mBytesPerPacket: size_of::<f32>() as u32,
            mFramesPerPacket: 1,
            mBytesPerFrame: size_of::<f32>() as u32,
            mChannelsPerFrame: 2,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        let output = set_property(self.raw, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Output, 0, &format);
        let input = set_property(self.raw, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Input, 0, &format);
        if !output && !input {
            return Err(format!("the Audio Unit {} refused the host's audio format", self.name));
        }
        let maximum = u32::try_from(self.max_frames).unwrap_or(u32::MAX);
        // A unit that does not take a block size keeps its own; the host still renders no more
        // than the link's block.
        let _ = set_property(self.raw, kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitScope_Global, 0, &maximum);
        self.set_callback();
        Ok(())
    }

    /// Gives the unit the callback that fills its input buffers from the block being rendered.
    fn set_callback(&mut self) {
        if self.context.is_null() {
            return;
        }
        let callback = AURenderCallbackStruct { inputProc: Some(input_callback), inputProcRefCon: self.context.cast() };
        let _ = set_property(self.raw, kAudioUnitProperty_SetRenderCallback, kAudioUnitScope_Input, 0, &callback);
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

    fn channels(&self, scope: u32) -> usize {
        get_property::<AudioStreamBasicDescription>(self.raw, kAudioUnitProperty_StreamFormat, scope, 0)
            .map(|format| (format.mChannelsPerFrame as usize).min(MAX_CHANNELS))
            .unwrap_or(0)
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
        let count = usize::try_from(size / size_of::<AudioUnitParameterID>() as u32).unwrap_or(0).min(MAX_PARAMS);
        let mut ids = vec![0 as AudioUnitParameterID; count];
        let mut size = size;
        // SAFETY: a live unit; the buffer holds `count` ids and the size says how many bytes
        // the call may write.
        let status = unsafe {
            AudioUnitGetProperty(
                self.raw,
                kAudioUnitProperty_ParameterList,
                kAudioUnitScope_Global,
                0,
                NonNull::new(ids.as_mut_ptr().cast()).unwrap_or(NonNull::dangling()),
                NonNull::from(&mut size),
            )
        };
        if status != 0 {
            return Vec::new();
        }
        let written = usize::try_from(size / size_of::<AudioUnitParameterID>() as u32).unwrap_or(0).min(count);
        ids.truncate(written);
        ids
    }

    fn parameter_info(&self, id: AudioUnitParameterID) -> Result<AudioUnitParameterInfo, String> {
        get_property::<AudioUnitParameterInfo>(self.raw, kAudioUnitProperty_ParameterInfo, kAudioUnitScope_Global, id)
            .ok_or_else(|| format!("the Audio Unit {} has no parameter {id}", self.name))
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
        // SAFETY: a live unit; the value is finite and within the range the unit reported.
        let status = unsafe { AudioUnitSetParameter(self.raw, id, kAudioUnitScope_Global, 0, value, 0) };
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
        Ok(ParamInfo {
            id,
            name,
            group: String::new(),
            min: f64::from(info.minValue),
            max: f64::from(info.maxValue),
            default: f64::from(info.defaultValue),
            value: f64::from(value),
            text: self.format_value(id, value),
            steps: if flags.contains(AudioUnitParameterOptions::Flag_ValuesHaveStrings) { 1 } else { 0 },
            list: flags.contains(AudioUnitParameterOptions::Flag_ValuesHaveStrings),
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
        if !value.is_finite() {
            return Err(format!("parameter {id} needs a finite value"));
        }
        let value = value.clamp(min.min(max), min.max(max)) as f32;
        self.set_parameter_value(id, value)?;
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
        self.uninitialize()?;
        self.sample_rate = sample_rate;
        self.set_formats()?;
        self.initialize()?;
        self.input_channels = self.channels(kAudioUnitScope_Input);
        let output = self.channels(kAudioUnitScope_Output);
        if output == 0 {
            return Err(format!("the Audio Unit {} declares no output channels", self.name));
        }
        self.output_channels = output;
        self.latency = self.read_latency();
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
    instrument: bool,
    output_channels: usize,
    max_frames: usize,
    link_channels: usize,
    output: Planar,
    output_buffers: AudioBuffers,
    timestamp: AudioTimeStamp,
    sample_position: f64,
}

// SAFETY: an `AuBlock` is run by one audio thread at a time behind `crate::audio`'s lock, and
// its pointers name the unit and context of the `AuPlugin` that owns it; that plugin stops and
// joins the thread before either is dropped. Its planar output does not move with the block.
unsafe impl Send for AuBlock {}

impl AuBlock {
    fn new(unit: &Unit, context: *mut RenderContext, link_channels: usize) -> Self {
        Self {
            unit: unit.raw,
            context,
            instrument: unit.instrument,
            output_channels: unit.output_channels,
            max_frames: unit.max_frames,
            link_channels,
            output: Planar::new([unit.output_channels], unit.max_frames),
            output_buffers: AudioBuffers::new(unit.output_channels),
            timestamp: empty_timestamp(),
            sample_position: 0.0,
        }
    }

    fn fill_output_list(&mut self, frames: usize) -> Option<NonNull<AudioBufferList>> {
        let pointers = self.output.pointers(0);
        if pointers.is_null() {
            return None;
        }
        let list = self.output_buffers.as_mut();
        let list_pointer = list.as_ptr();
        let count = u32::try_from(self.output_channels).ok()?;
        // SAFETY: the list has room for `output_channels` buffers.
        unsafe {
            (*list_pointer).mNumberBuffers = count;
        }
        for channel in 0..self.output_channels {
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
}

impl crate::audio::Block for AuBlock {
    fn process(&mut self, input: &[f32], events: &[Event], output: &mut [f32]) {
        let frames = input.len().checked_div(self.link_channels).unwrap_or(0).min(self.max_frames);
        if frames == 0 || self.output_channels == 0 || self.context.is_null() {
            output.fill(0.0);
            return;
        }
        for event in events {
            let frame = event.frame.min(frames as u32);
            match event.kind {
                // Automation reaches the unit at its frame, before the block's audio.
                EventKind::Param { id, value } => {
                    if value.is_finite() {
                        // SAFETY: a live unit; the value is finite and the offset is inside
                        // this block.
                        let _ =
                            unsafe { AudioUnitSetParameter(self.unit, id, kAudioUnitScope_Global, 0, value, frame) };
                    }
                }
                EventKind::NoteOn { channel, key, velocity } if self.instrument => {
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
                EventKind::NoteOff { channel, key, velocity } if self.instrument => {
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
                EventKind::Controller { channel, number, value } if self.instrument => {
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
                EventKind::PitchBend { channel, value } if self.instrument => {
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
                EventKind::Pressure { channel, value } if self.instrument => {
                    // SAFETY: as above.
                    let _ = unsafe {
                        MusicDeviceMIDIEvent(self.unit, 0xd0 | u32::from(channel & 0x0f), midi_byte(value), 0, frame)
                    };
                }
                _ => {}
            }
        }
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
        self.output.silence(0, frames);
        let Some(list) = self.fill_output_list(frames) else {
            output.fill(0.0);
            return;
        };
        self.timestamp.mSampleTime = self.sample_position;
        self.timestamp.mFlags = AudioTimeStampFlags::SampleTimeValid;
        let mut flags = AudioUnitRenderActionFlags(0);
        // SAFETY: a live, initialized unit that this block's plugin owns; the timestamp and
        // buffer list are this block's own and describe `frames` frames of its output.
        let status =
            unsafe { AudioUnitRender(self.unit, &mut flags, NonNull::from(&self.timestamp), 0, frames as u32, list) };
        self.sample_position += frames as f64;
        if status != 0 {
            output.fill(0.0);
            return;
        }
        crate::audio::collect_main(self.output.bus(0), self.link_channels, frames, output);
    }
}

/// The input side of a block: copies the link's interleaved samples into the planar buffers
/// the Audio Unit asks its host to fill.
unsafe extern "C-unwind" fn input_callback(
    ref_con: NonNull<c_void>,
    _flags: NonNull<AudioUnitRenderActionFlags>,
    _timestamp: NonNull<AudioTimeStamp>,
    _bus: u32,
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
    if input.is_null() || frames == 0 || link_channels == 0 {
        return 0;
    }
    // SAFETY: Core Audio gives the callback a valid buffer list for this render; each buffer
    // is checked for room before it is written.
    let list = unsafe { &mut *io_data };
    for channel in 0..usize::try_from(list.mNumberBuffers).unwrap_or(0) {
        // SAFETY: the list has `mNumberBuffers` buffers; `channel` is below that count.
        let buffer = unsafe { list.mBuffers.as_mut_ptr().add(channel) };
        // SAFETY: the pointer just reached names a buffer of the list.
        let buffer = unsafe { &mut *buffer };
        if buffer.mData.is_null() || usize::try_from(buffer.mDataByteSize).unwrap_or(0) < frames.saturating_mul(4) {
            continue;
        }
        let destination = buffer.mData.cast::<f32>();
        let source_channel = channel.min(link_channels - 1);
        for frame in 0..frames {
            // SAFETY: the link's block has `frames` frames of `link_channels` samples.
            let source = unsafe { input.add(frame * link_channels + source_channel) };
            // SAFETY: the source pointer is inside the link's block.
            let sample = unsafe { *source };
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

/// An Audio Unit's Cocoa editor: the view its bundle's factory made for this instance, in one
/// of the host's windows.
struct AuEditor {
    window: crate::window::Window,
    view: Retained<NSView>,
    size: crate::window::Size,
}

impl AuEditor {
    fn open(unit: &Unit, mode: crate::window::Mode, title: &str) -> Result<Self, String> {
        let (path, class_name) = cocoa_view_info(unit.raw)?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
        let bundle = NSBundle::bundleWithURL(&url).ok_or_else(|| format!("the editor's bundle {path} did not load"))?;
        let class = bundle
            .classNamed(&NSString::from_str(&class_name))
            .ok_or_else(|| format!("the editor's class {class_name} is not in its bundle"))?;
        // SAFETY: a class the bundle just made; `alloc` returns a new object this function
        // releases after the factory call.
        let allocated = unsafe { msg_send![class, alloc] };
        // SAFETY: the `alloc` reference is this function's to own; `Retained` releases it when
        // the factory has made the view.
        let factory: Retained<AnyObject> =
            unsafe { Retained::from_raw(allocated) }.ok_or("the editor's factory did not allocate")?;
        let preferred = NSSize::new(720.0, 480.0);
        // SAFETY: a live factory and unit; the method returns an autoreleased view, retained
        // here for as long as the window shows it.
        let view: *mut NSView = unsafe { msg_send![&*factory, uiViewForAudioUnit: unit.raw, withSize: preferred] };
        // SAFETY: the factory returned a view with a +0 autoreleased reference; `retain` takes
        // the +1 this editor holds.
        let view = unsafe { Retained::retain(view) }.ok_or("the plug-in's editor made no view")?;
        drop(factory);
        let frame = view.frame();
        let size = crate::window::Size {
            width: frame.size.width.round().clamp(1.0, 16_384.0) as u32,
            height: frame.size.height.round().clamp(1.0, 16_384.0) as u32,
        };
        let window = crate::window::Window::open_as(mode, title, size, false)?;
        let parent = window.handle().cast::<NSView>();
        if parent.is_null() {
            return Err("the editor's window has no view".into());
        }
        // SAFETY: the window's content view is alive for as long as the window (it is in the
        // window's state) and this runs on the main thread.
        let parent = unsafe { &*parent };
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

/// The bundle and class an Audio Unit publishes for its Cocoa editor, from
/// `kAudioUnitProperty_CocoaUI`. The property gives its CF references to the caller; both are
/// released here after their text is read.
fn cocoa_view_info(unit: AudioUnit) -> Result<(String, String), String> {
    let mut info = MaybeUninit::<AudioUnitCocoaViewInfo>::uninit();
    let mut size = u32::try_from(size_of::<AudioUnitCocoaViewInfo>()).unwrap_or(0);
    // SAFETY: a live unit; the output is this function's own storage and the size says how
    // much the call may write.
    let status = unsafe {
        AudioUnitGetProperty(
            unit,
            kAudioUnitProperty_CocoaUI,
            kAudioUnitScope_Global,
            0,
            NonNull::new(info.as_mut_ptr().cast()).unwrap_or(NonNull::dangling()),
            NonNull::from(&mut size),
        )
    };
    if status != 0 {
        return Err("the plug-in has no editor".into());
    }
    // SAFETY: a successful call initialized the struct with references this function owns.
    let info = unsafe { info.assume_init() };
    // SAFETY: the property gave +1 references to this URL and class name.
    let url = unsafe { CFRetained::from_raw(info.mCocoaAUViewBundleLocation) };
    // SAFETY: as above, the first class name.
    let class = unsafe { CFRetained::from_raw(info.mCocoaAUViewClass[0]) };
    let mut path = [0u8; 4096];
    // SAFETY: the buffer is this function's own and as long as the call is told.
    let read = unsafe { url.file_system_representation(true, path.as_mut_ptr(), path.len() as isize) };
    if !read {
        return Err("the editor's bundle path could not be read".into());
    }
    let end = path.iter().position(|byte| *byte == 0).unwrap_or(path.len());
    let path = String::from_utf8_lossy(&path[..end]).into_owned();
    let class = cf_text(&class);
    if class.is_empty() {
        return Err("the editor's class name is empty".into());
    }
    Ok((path, class))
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
}

impl AuPlugin {
    /// Loads the Audio Unit `spec` names (`au:<type>/<subtype>/<manufacturer>`), opens it for
    /// the link's block size at `sample_rate`, and starts serving blocks from `served`.
    pub(crate) fn load(spec: &str, instance: u32, served: Served, sample_rate: f64) -> Result<Self, String> {
        if !spec.starts_with("au:") {
            return Err(format!("{spec:?} is not an Audio Unit"));
        }
        let context = Box::new(RenderContext::new(served.channels() as usize));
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
        None
    }

    pub(crate) fn reset_audio(&mut self) -> Result<u32, String> {
        if !self.stop_audio(crate::UNLOAD_WAIT) {
            return Err(format!("{}: its audio thread does not stop", self.unit.name()));
        }
        let served =
            self.audio.take().ok_or("it has no audio thread")?.join().map_err(|_| "its audio thread failed")?;
        self.unit.reset()?;
        self.start_audio(served)?;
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
        let latency = self.unit.reconfigure(sample_rate)?;
        self.start_audio(served)?;
        Ok(latency)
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
        self.unit.set_state(data)
    }

    pub(crate) fn tick(&mut self) -> Vec<(u32, f64)> {
        Vec::new()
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
fn empty_timestamp() -> AudioTimeStamp {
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

/// `spec` as the component description it names.
fn parse_spec(spec: &str) -> Result<AudioComponentDescription, String> {
    let rest = spec.strip_prefix("au:").ok_or_else(|| format!("{spec:?} is not an Audio Unit"))?;
    let mut parts = rest.split('/');
    let component_type = parts.next().ok_or_else(|| format!("{spec:?} names no type"))?;
    let component_sub_type = parts.next().ok_or_else(|| format!("{spec:?} names no subtype"))?;
    let component_manufacturer = parts.next().ok_or_else(|| format!("{spec:?} names no manufacturer"))?;
    if parts.next().is_some() {
        return Err(format!("{spec:?} has more than a type, subtype and manufacturer"));
    }
    Ok(AudioComponentDescription {
        componentType: fourcc(component_type)?,
        componentSubType: fourcc(component_sub_type)?,
        componentManufacturer: fourcc(component_manufacturer)?,
        componentFlags: 0,
        componentFlagsMask: 0,
    })
}

/// A four-character code, or its eight hexadecimal digits when it is not printable.
fn fourcc(text: &str) -> Result<u32, String> {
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
fn component_name(component: AudioComponent) -> Option<String> {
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
fn cf_text(text: &CFString) -> String {
    let mut buffer = [0 as c_char; MAX_NAME];
    // SAFETY: the buffer is this function's own, and the call writes at most its length.
    let written =
        unsafe { text.c_string(buffer.as_mut_ptr(), buffer.len() as isize, CFStringBuiltInEncodings::EncodingUTF8.0) };
    if written { c_text(&buffer) } else { String::new() }
}

/// A 0 to 1 value as a 7-bit MIDI byte; a value that is no number is 0.
fn midi_byte(value: f32) -> u32 {
    if value.is_finite() { (value.clamp(0.0, 1.0) * 127.0).round() as u32 } else { 0 }
}

/// A NUL-terminated C string as UTF-8, up to its first NUL.
fn c_text(text: &[c_char]) -> String {
    let bytes: Vec<u8> = text.iter().map(|byte| *byte as u8).take_while(|byte| *byte != 0).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The plug-in `spec` names, as a scan describes it: an effect or an instrument, by its
/// component triple, with no file to load in particular.
pub(crate) fn describe(spec: &str) -> Result<Vec<PluginInfo>, String> {
    let description = parse_spec(spec)?;
    // SAFETY: the description is this function's own; null asks for the first match.
    let component = unsafe { AudioComponentFindNext(null_mut(), NonNull::from(&description)) };
    if component.is_null() {
        return Err(format!("no Audio Unit {spec} is installed"));
    }
    plugin_info(component, Some(spec))
        .map(|plugin| vec![plugin])
        .ok_or_else(|| format!("the Audio Unit {spec} is not an effect or an instrument"))
}

/// Every Audio Unit registered with the system that is an effect or an instrument. The
/// registry is how AUv3 extensions inside app bundles are seen; the standard folders are not
/// walked for them.
pub(crate) fn scan_all() -> Vec<PluginInfo> {
    let wildcard = AudioComponentDescription {
        componentType: 0,
        componentSubType: 0,
        componentManufacturer: 0,
        componentFlags: 0,
        componentFlagsMask: 0,
    };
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
        if let Some(plugin) = plugin_info(component, None) {
            found.push(plugin);
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    found.dedup_by(|a, b| a.id == b.id);
    found
}

/// One registered component as the catalog describes it; `None` for a component this host
/// does not offer (a mixer, a format converter, a panner, an output unit).
fn plugin_info(component: AudioComponent, spec: Option<&str>) -> Option<PluginInfo> {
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
    let instrument = description.componentType == kAudioUnitType_MusicDevice;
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
    let path = spec.map_or_else(|| PathBuf::from(format!("au:{triple}")), PathBuf::from);
    Some(PluginInfo {
        path,
        id: triple,
        name,
        vendor,
        version: component_version(component),
        features: vec![if instrument { "instrument" } else { "audio-effect" }.to_string()],
        replaces: Vec::new(),
        ara: false,
    })
}

/// The component `description` in the form a plug-in spec and a catalog id use: each part as
/// four printable characters, or its eight hexadecimal digits.
fn triple(description: &AudioComponentDescription) -> String {
    format!(
        "{}/{}/{}",
        fourcc_name(description.componentType),
        fourcc_name(description.componentSubType),
        fourcc_name(description.componentManufacturer)
    )
}

/// A four-character code as text when it is printable, else as eight hexadecimal digits. The
/// inverse of [`fourcc`].
fn fourcc_name(value: u32) -> String {
    let bytes = value.to_be_bytes();
    if bytes.iter().all(u8::is_ascii_graphic) {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        format!("{value:08X}")
    }
}

fn manufacturer_name(manufacturer: u32) -> String {
    if manufacturer == kAudioUnitManufacturer_Apple { "Apple".to_string() } else { fourcc_name(manufacturer) }
}

/// A component's version as `major.minor.dot`, the form `AudioComponentGetVersion` packs.
fn component_version(component: AudioComponent) -> String {
    let mut version = 0u32;
    // SAFETY: `component` comes from the registry; the out-pointer is this function's own.
    let status = unsafe { objc2_audio_toolbox::AudioComponentGetVersion(component, NonNull::from(&mut version)) };
    if status != 0 {
        return String::new();
    }
    format!("{}.{}.{}", (version >> 16) & 0xFFFF, (version >> 8) & 0xFF, version & 0xFF)
}

fn set_property<T>(unit: AudioUnit, id: u32, scope: u32, element: u32, value: &T) -> bool {
    let size = u32::try_from(size_of::<T>()).unwrap_or(0);
    // SAFETY: a live unit; the value is this function's argument and lives for the call.
    let status = unsafe { AudioUnitSetProperty(unit, id, scope, element, (value as *const T).cast(), size) };
    status == 0
}

fn get_property<T>(unit: AudioUnit, id: u32, scope: u32, element: u32) -> Option<T> {
    let mut value = MaybeUninit::<T>::uninit();
    let mut size = u32::try_from(size_of::<T>()).unwrap_or(0);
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
    if status != 0 {
        return None;
    }
    // SAFETY: the call succeeded, so it initialized `value`.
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
