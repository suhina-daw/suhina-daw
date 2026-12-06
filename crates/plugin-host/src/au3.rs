// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Running an Audio Unit v3 app extension, on the same boundary as the other formats (ADR 0006
//! and [ADR 0041](../../../docs/decisions/0041-audio-unit-hosting.md)). AUv3 is named
//! `au3:<type>/<subtype>/<manufacturer>`; the instance is made with `AUAudioUnit`'s asynchronous
//! instantiation, rendered through its render block and controlled through its parameter tree
//! and `fullState`. The audio still runs in this host process, out of the engine's, and the
//! extension itself is asked to load out of process where macOS allows it.

use std::collections::HashMap;
use std::ffi::c_double;
use std::mem::size_of;
use std::ptr::{NonNull, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{AnyThread, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSViewController};
use objc2_audio_toolbox::{
    AUAudioUnit, AUAudioUnitBus, AUAudioUnitStatus, AUHostTransportStateFlags, AUParameter, AUParameterAddress,
    AUParameterAutomationEvent, AUParameterAutomationEventType, AUParameterObserverToken, AUParameterTree,
    AURenderBlock, AUScheduleMIDIEventBlock, AUScheduleParameterBlock, AUValue, AudioComponentDescription,
    AudioComponentFindNext, AudioComponentInstantiationOptions, AudioUnitParameterOptions, AudioUnitParameterUnit,
    AudioUnitRenderActionFlags, kAudioUnitErr_InvalidParameter,
};
use objc2_avf_audio::AVAudioFormat;
use objc2_core_audio_kit::AUAudioUnit_ViewController;
use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp, AudioTimeStampFlags};
use objc2_foundation::{
    NSData, NSDictionary, NSError, NSInteger, NSPropertyListFormat, NSPropertyListMutabilityOptions,
    NSPropertyListSerialization, NSString,
};
use suhina_ipc::{Event, EventKind, Served};
use suhina_plugins::ParamInfo;

use crate::au::{
    self, AudioBuffers, HostClock, MAX_BUSES, MAX_CHANNELS, MAX_PARAMS, MAX_STATE, RenderContext, clamped_value,
};
use crate::planar::Planar;

/// How long an AUv3 may take to instantiate before loading gives up.
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an AUv3 may take to give its view controller.
const EDITOR_TIMEOUT: Duration = Duration::from_secs(30);
/// How long after a mouse, wheel or key event in an AUv3's editor its parameter changes still
/// count as the user's, rather than the unit's own modulation.
const EDITOR_INPUT_RECENT: Duration = Duration::from_millis(500);
/// How long an instrument may take to finish the preset it starts with. A unit that publishes
/// that preset while its first blocks render resets the host's parameter values; until this is
/// over, a value the engine set is put back rather than reported as a move the unit made.
const INSTRUMENT_STARTUP: Duration = Duration::from_secs(3);
/// How long one parameter stays the engine's after its own lane stops feeding it.
const SCHEDULED_HOLD: Duration = Duration::from_secs(2);
/// How many of the engine's recent values one parameter keeps: a unit whose editor syncs late
/// may report one of them back after the engine has moved on, and it is an echo, not a move.
const ENGINE_HISTORY: usize = 64;

type ParameterObserver = RcBlock<dyn Fn(AUParameterAddress, AUValue)>;
type ParameterAutomationObserver = RcBlock<dyn Fn(NSInteger, NonNull<AUParameterAutomationEvent>)>;
type MusicalContext =
    RcBlock<dyn Fn(*mut c_double, *mut c_double, *mut NSInteger, *mut c_double, *mut NSInteger, *mut c_double) -> Bool>;
type TransportState =
    RcBlock<dyn Fn(*mut AUHostTransportStateFlags, *mut c_double, *mut c_double, *mut c_double) -> Bool>;
type PullInput = RcBlock<
    dyn Fn(
        NonNull<AudioUnitRenderActionFlags>,
        NonNull<AudioTimeStamp>,
        u32,
        NSInteger,
        NonNull<AudioBufferList>,
    ) -> AUAudioUnitStatus,
>;

/// One parameter of an AUv3, with the address the audio thread schedules it by.
struct ParameterMeta {
    id: u32,
    address: AUParameterAddress,
    parameter: Retained<AUParameter>,
    name: String,
    min: f64,
    max: f64,
    default: f64,
    has_strings: bool,
    steps: u32,
    list: bool,
    automatable: bool,
    read_only: bool,
}

/// Gives each AU address its stable host ID: a previous address keeps its ID, then native IDs
/// are reserved for the addresses that fit, and only then do wide addresses take fallbacks from
/// the top of the range. A wide address therefore never takes address 0's ID, and a reordered
/// tree keeps every saved lane on its control.
fn assign_parameter_ids(
    addresses: &[AUParameterAddress],
    previous: &[(u32, AUParameterAddress)],
    fallback_ids: &mut HashMap<AUParameterAddress, u32>,
    next_fallback: &mut u32,
) -> HashMap<AUParameterAddress, u32> {
    let mut assigned = HashMap::with_capacity(addresses.len());
    let mut used = std::collections::HashSet::new();
    for (id, address) in previous {
        assigned.entry(*address).or_insert(*id);
        used.insert(*id);
    }
    for address in addresses {
        if assigned.contains_key(address) {
            continue;
        }
        if let Ok(id) = u32::try_from(*address)
            && used.insert(id)
        {
            assigned.insert(*address, id);
        }
    }
    for address in addresses {
        if assigned.contains_key(address) {
            continue;
        }
        let known = fallback_ids.get(address).copied().filter(|id| !used.contains(id));
        let id = if let Some(id) = known {
            id
        } else {
            let mut candidate = *next_fallback;
            while used.contains(&candidate) {
                candidate = candidate.wrapping_sub(1);
            }
            *next_fallback = candidate.wrapping_sub(1);
            candidate
        };
        fallback_ids.insert(*address, id);
        used.insert(id);
        assigned.insert(*address, id);
    }
    assigned
}

/// The parameters an AUv3's parameter tree reports, kept for the main thread and for parameter
/// moves the unit makes itself (its editor, for one). The callback runs on whichever thread
/// changed the parameter, so this allocates and locks nothing.
struct ParameterWatch {
    ids: Vec<u32>,
    addresses: Vec<AUParameterAddress>,
    values: Vec<AtomicU32>,
    /// What the engine last set, so automation is not reported back as a move by the unit.
    engine_values: Vec<AtomicU32>,
    /// The engine's recent values for each parameter, [`ENGINE_HISTORY`] each in a ring: an
    /// editor that syncs late can report one of them back after the engine has moved on.
    engine_history: Vec<AtomicU32>,
    engine_history_at: Vec<AtomicUsize>,
    /// The parameters the engine has set since the hold began, which are put back if the
    /// unit's own echo or starting preset resets them while the hold lasts.
    held: Vec<AtomicBool>,
    /// A held parameter that has already been put back once for the engine's latest value: a
    /// unit editor that resets it again is left alone rather than fought every tick.
    reapplied: Vec<AtomicBool>,
    /// A parameter moved to a value the engine did not set while the editor received input:
    /// the user turned it, so its hold does not hide the move from the session.
    moved: Vec<AtomicBool>,
    /// The parameters the engine plays through the schedule block (a lane, a ramped value): the
    /// engine feeds them, so the hold must not force its target back into the unit between
    /// events, which would fight the unit's own editor as it settles.
    scheduled: Vec<AtomicBool>,
    /// A scheduled value came for this parameter since the main loop last looked. Each parameter
    /// expires on its own feed, so a lane on another parameter cannot keep this one held.
    fed: Vec<AtomicBool>,
    /// An AUv3 editor reported a touch for this parameter and no release yet: its value events
    /// are the user's, even when they match an older engine value.
    touching: Vec<AtomicBool>,
    /// The last value handed to the unit's schedule block: the same value again is no event,
    /// and sending it would restart the unit editor's move to it.
    scheduled_values: Vec<AtomicU32>,
    /// The width of one step of each parameter that moves in steps, 0 for a continuous one: a
    /// unit that reports the step it rounded the engine's value to is echoing, not moved.
    steps: Vec<f32>,
    /// A value came from the engine (the device panel, automation or a state) since the main
    /// loop last looked; it starts a short hold against a reset the unit reports back.
    engine_set: AtomicBool,
    changed: AtomicBool,
    /// Whether the unit's editor window received a mouse, wheel or key event just now; a
    /// parameter change while it did not is the unit's own modulation.
    editor_input: Arc<AtomicBool>,
}

impl ParameterWatch {
    fn new(ids: Vec<u32>, addresses: Vec<AUParameterAddress>, values: &[f32], steps: &[f32]) -> Self {
        Self {
            ids,
            addresses,
            values: values.iter().map(|value| AtomicU32::new(value.to_bits())).collect(),
            engine_values: values.iter().map(|value| AtomicU32::new(value.to_bits())).collect(),
            engine_history: values
                .iter()
                .flat_map(|value| (0..ENGINE_HISTORY).map(move |_| AtomicU32::new(value.to_bits())))
                .collect(),
            engine_history_at: (0..values.len()).map(|_| AtomicUsize::new(0)).collect(),
            held: (0..values.len()).map(|_| AtomicBool::new(false)).collect(),
            reapplied: (0..values.len()).map(|_| AtomicBool::new(false)).collect(),
            moved: (0..values.len()).map(|_| AtomicBool::new(false)).collect(),
            scheduled: (0..values.len()).map(|_| AtomicBool::new(false)).collect(),
            fed: (0..values.len()).map(|_| AtomicBool::new(false)).collect(),
            touching: (0..values.len()).map(|_| AtomicBool::new(false)).collect(),
            scheduled_values: values.iter().map(|value| AtomicU32::new(value.to_bits())).collect(),
            steps: steps.iter().copied().map(|step| if step.is_finite() && step > 0.0 { step } else { 0.0 }).collect(),
            engine_set: AtomicBool::new(false),
            changed: AtomicBool::new(false),
            editor_input: Arc::new(AtomicBool::new(false)),
        }
    }

    fn index(&self, address: AUParameterAddress) -> Option<usize> {
        self.addresses.iter().position(|candidate| *candidate == address)
    }

    fn observe(&self, address: AUParameterAddress, value: AUValue) {
        // A unit moving a parameter while its editor is idle is its own modulation (an LFO on
        // pitch, say), not a control the user turned. Reporting it makes every open knob and
        // lane twitch; only changes right after the editor received input are edits.
        if !self.editor_input.load(Ordering::Relaxed) {
            return;
        }
        let Some(index) = self.index(address) else { return };
        if self.scheduled.get(index).is_some_and(|scheduled| scheduled.load(Ordering::Acquire)) {
            return;
        }
        let Some(slot) = self.values.get(index) else { return };
        let value = if value.is_finite() { value } else { 0.0 };
        // The value the engine last set may still be held against an older echo. A different
        // value right after editor input is the user's, so the hold must not hide it; a stepped
        // unit reporting the step it rounded the engine's value to is still an echo.
        if let Some(engine_slot) = self.engine_values.get(index) {
            let engine_value = f32::from_bits(engine_slot.load(Ordering::Relaxed));
            let step = self.steps.get(index).copied().unwrap_or(0.0);
            let differs = if step > 0.0 {
                (value - engine_value).abs() > step * 0.5
            } else {
                value.to_bits() != engine_value.to_bits()
            };
            if differs && let Some(moved) = self.moved.get(index) {
                moved.store(true, Ordering::Release);
            }
        }
        slot.store(value.to_bits(), Ordering::Relaxed);
        self.changed.store(true, Ordering::Release);
    }

    /// An editor's automation event: the unit sends these for a control the user turns, with
    /// `touch` and `release` around a gesture where it gives them ([`AUParameterAutomationEvent`]).
    /// They are the host's signal for a move in an out-of-process AUv3 editor, whose mouse events
    /// never reach this host's windows; its own modulation does not send them.
    fn observe_automation(&self, event: &AUParameterAutomationEvent) {
        let Some(index) = self.index(event.address) else { return };
        let Some(slot) = self.values.get(index) else { return };
        let Some(engine_slot) = self.engine_values.get(index) else { return };
        let value = if event.value.is_finite() { event.value } else { 0.0 };
        let step = self.steps.get(index).copied().unwrap_or(0.0);
        let same = |candidate: f32| {
            if step > 0.0 { (value - candidate).abs() <= step * 0.5 } else { value.to_bits() == candidate.to_bits() }
        };
        let touching = self.touching.get(index);
        let release = event.eventType == AUParameterAutomationEventType::Release;
        if event.eventType == AUParameterAutomationEventType::Touch
            && let Some(touching) = touching
        {
            touching.store(true, Ordering::Release);
        }
        // A unit that gives touch and release says which values are the user's. A gesture may
        // return to a value the engine used before, so the echo history must not eat it.
        let gesture = touching.is_some_and(|touching| touching.load(Ordering::Acquire));
        // A value the engine set is an echo, even when the unit's editor reports it a little
        // later: dragging Suhina's own slider must not be pulled back by its editor's sync.
        if !gesture && same(f32::from_bits(engine_slot.load(Ordering::Relaxed))) {
            if release && let Some(touching) = touching {
                touching.store(false, Ordering::Release);
            }
            return;
        }
        if !gesture && let Some(base) = index.checked_mul(ENGINE_HISTORY) {
            for offset in 0..ENGINE_HISTORY {
                if let Some(entry) = self.engine_history.get(base + offset)
                    && same(f32::from_bits(entry.load(Ordering::Relaxed)))
                {
                    if release && let Some(touching) = touching {
                        touching.store(false, Ordering::Release);
                    }
                    return;
                }
            }
        }
        // The engine is holding this parameter after setting it, or playing it through the
        // schedule (a lane). The unit's editor syncs its own old value or ramps toward the
        // target while that lasts; neither is the user turning the control, and reporting the
        // old value back would send it to the engine and pull the unit's editor there.
        if self.held.get(index).is_some_and(|held| held.load(Ordering::Acquire))
            || self.scheduled.get(index).is_some_and(|scheduled| scheduled.load(Ordering::Acquire))
        {
            if release && let Some(touching) = touching {
                touching.store(false, Ordering::Release);
            }
            return;
        }
        slot.store(value.to_bits(), Ordering::Relaxed);
        self.changed.store(true, Ordering::Release);
        if release && let Some(touching) = touching {
            touching.store(false, Ordering::Release);
        }
    }

    /// Whether the editor window just received input, as the main loop last saw it.
    fn set_editor_input(&self, input: bool) {
        self.editor_input.store(input, Ordering::Relaxed);
    }

    /// The flag the editor window's events set while they are handled: a change made then is
    /// known to be the user's before the main loop next looks.
    fn editor_input_watch(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.editor_input)
    }

    fn set_engine_value(&self, index: usize, value: f32) {
        if let Some(scheduled) = self.scheduled.get(index) {
            scheduled.store(false, Ordering::Release);
        }
        if let Some(reapplied) = self.reapplied.get(index) {
            reapplied.store(false, Ordering::Release);
        }
        if let Some(scheduled) = self.scheduled_values.get(index) {
            scheduled.store(value.to_bits(), Ordering::Relaxed);
        }
        if let Some(slot) = self.values.get(index) {
            slot.store(value.to_bits(), Ordering::Relaxed);
        }
        if let Some(slot) = self.engine_values.get(index) {
            let old = slot.load(Ordering::Relaxed);
            if old != value.to_bits()
                && let Some(at) = self.engine_history_at.get(index)
                && let Some(base) = index.checked_mul(ENGINE_HISTORY)
            {
                let at = at.fetch_add(1, Ordering::Relaxed) % ENGINE_HISTORY;
                if let Some(entry) = self.engine_history.get(base + at) {
                    entry.store(old, Ordering::Relaxed);
                }
            }
            slot.store(value.to_bits(), Ordering::Relaxed);
        }
        if let Some(held) = self.held.get(index) {
            held.store(true, Ordering::Release);
        }
        // The engine owns the parameter again; a gesture that was in flight is over, and this
        // set starts a fresh hold even when it came through the schedule path.
        if let Some(touching) = self.touching.get(index) {
            touching.store(false, Ordering::Release);
        }
        if let Some(fed) = self.fed.get(index) {
            fed.store(true, Ordering::Release);
        }
        self.engine_set.store(true, Ordering::Release);
    }

    /// Forgets every parameter the engine last held: the unit's own moves count again.
    fn clear_held(&self) {
        for held in &self.held {
            held.store(false, Ordering::Release);
        }
    }

    /// A value the engine schedules for the unit to play (a lane's value). It holds against
    /// echoes like [`ParameterWatch::set_engine_value`], but the hold does not force it back
    /// between events: the schedule is already feeding the unit. A value it is already on is
    /// not sent again, which would restart the unit editor's move to it.
    fn schedule_value(&self, index: usize, value: f32) -> bool {
        if let Some(fed) = self.fed.get(index) {
            fed.store(true, Ordering::Release);
        }
        let Some(last) = self.scheduled_values.get(index) else { return false };
        if last.swap(value.to_bits(), Ordering::AcqRel) == value.to_bits() {
            // No event, but the engine still owns the parameter: the editor's sync stays out.
            if let Some(scheduled) = self.scheduled.get(index) {
                scheduled.store(true, Ordering::Release);
            }
            return false;
        }
        self.set_engine_value(index, value);
        if let Some(scheduled) = self.scheduled.get(index) {
            scheduled.store(true, Ordering::Release);
        }
        true
    }

    /// The engine has not fed a scheduled value for a while: the unit's editor owns the
    /// parameter again, and a move it reports can take over.
    #[cfg(test)]
    fn clear_scheduled(&self) {
        for (index, scheduled) in self.scheduled.iter().enumerate() {
            scheduled.store(false, Ordering::Release);
            // The next feed must be sent even when it repeats the value the lane last sent.
            if let Some(value) = self.scheduled_values.get(index) {
                value.store(f32::NAN.to_bits(), Ordering::Release);
            }
            if let Some(fed) = self.fed.get(index) {
                fed.store(false, Ordering::Release);
            }
        }
    }

    /// Expires each parameter's scheduled ownership on its own last feed. A lane on another
    /// parameter keeps refreshing only its own deadline, so the first parameter's editor can
    /// take it back while the other lane plays.
    fn expire_scheduled(&self, now: Instant, last_fed: &mut [Instant]) {
        for (index, scheduled) in self.scheduled.iter().enumerate() {
            if !scheduled.load(Ordering::Acquire) {
                continue;
            }
            let Some(fed) = self.fed.get(index) else { continue };
            if fed.swap(false, Ordering::AcqRel) {
                if let Some(last) = last_fed.get_mut(index) {
                    *last = now;
                }
                continue;
            }
            let Some(last) = last_fed.get(index) else { continue };
            if now.checked_duration_since(*last).is_some_and(|elapsed| elapsed >= SCHEDULED_HOLD) {
                // A feed that arrived after the first swap owns the parameter again, so this
                // expiry must not clear its hold.
                if fed.swap(false, Ordering::AcqRel) {
                    if let Some(last) = last_fed.get_mut(index) {
                        *last = now;
                    }
                    continue;
                }
                scheduled.store(false, Ordering::Release);
                // A feed can still arrive between the decision and the store above; if one
                // did, put the hold back rather than lose the fresh value.
                if fed.swap(false, Ordering::AcqRel) {
                    scheduled.store(true, Ordering::Release);
                    if let Some(last) = last_fed.get_mut(index) {
                        *last = now;
                    }
                    continue;
                }
                // The lane's hold ends for this parameter too, even while another lane keeps
                // the shared engine-set hold alive.
                if let Some(held) = self.held.get(index) {
                    held.store(false, Ordering::Release);
                }
                if let Some(value) = self.scheduled_values.get(index) {
                    value.store(f32::NAN.to_bits(), Ordering::Release);
                }
            }
        }
    }

    fn set_observed_value(&self, index: usize, value: f32) {
        if let Some(slot) = self.values.get(index) {
            slot.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    /// The parameters the unit moved itself since the last call, as the engine's values. A
    /// parameter the engine last set is held, so its older echo is not reported.
    fn take_changes(&self) -> Vec<(u32, f64)> {
        if !self.changed.swap(false, Ordering::AcqRel) {
            return Vec::new();
        }
        let mut changes = Vec::new();
        for index in 0..self.ids.len() {
            let moved = self.moved.get(index).is_some_and(|moved| moved.swap(false, Ordering::AcqRel));
            if !moved && self.held.get(index).is_some_and(|held| held.load(Ordering::Acquire)) {
                continue;
            }
            let Some(id) = self.ids.get(index).copied() else { continue };
            let Some(slot) = self.values.get(index) else { continue };
            let Some(engine_slot) = self.engine_values.get(index) else { continue };
            let value = f32::from_bits(slot.load(Ordering::Relaxed));
            let known = f32::from_bits(engine_slot.load(Ordering::Relaxed));
            if value.is_finite() && value != known {
                engine_slot.store(value.to_bits(), Ordering::Relaxed);
                changes.push((id, f64::from(value)));
            }
        }
        changes
    }
}

/// The input state shared with a render block: the buses it pulls and how many frames were
/// filled this block. The pointers point into [`Au3Block::input`]'s heap storage, which does
/// not move when the block moves to its audio thread.
struct PullInfo {
    pointers: Vec<*mut *mut f32>,
    channels: Vec<usize>,
    frames: usize,
    /// The block's first sample time, which a pull's timestamp is relative to.
    start: f64,
}

/// A loaded AUv3 and what its host reads from it between blocks.
struct Unit3 {
    unit: Retained<AUAudioUnit>,
    sample_rate: f64,
    max_frames: usize,
    input_buses: usize,
    output_buses: usize,
    input_channels: Vec<usize>,
    output_channels: Vec<usize>,
    receives_midi: bool,
    instrument: bool,
    latency: u32,
    name: String,
    parameters: Vec<ParameterMeta>,
    /// IDs for addresses too wide for a `u32`, kept across refreshes so a reordered tree does
    /// not move a saved automation lane to another control.
    fallback_ids: HashMap<AUParameterAddress, u32>,
    next_fallback: u32,
    watch: Arc<ParameterWatch>,
    tree: Option<Retained<AUParameterTree>>,
    observer: Option<ParameterObserver>,
    observer_token: Option<AUParameterObserverToken>,
    automation_observer: Option<ParameterAutomationObserver>,
    automation_observer_token: Option<AUParameterObserverToken>,
    render_resources: bool,
    render: AURenderBlock,
    schedule_param: AUScheduleParameterBlock,
    schedule_midi: AUScheduleMIDIEventBlock,
    musical: Option<MusicalContext>,
    transport: Option<TransportState>,
}

impl Unit3 {
    /// Finds and instantiates the AUv3 `spec` names, gives it the host's sample rate and block
    /// size, allocates its render resources and reads its parameters and latency.
    fn open(spec: &str, sample_rate: f64, max_frames: usize, context: *mut RenderContext) -> Result<Self, String> {
        let (description, v3) = au::parse_spec(spec)?;
        if !v3 {
            return Err(format!("the Audio Unit {spec} is an AUv2; it loads through the AUv2 path"));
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
        // SAFETY: the component came from AudioComponentFindNext; the description is this
        // function's own.
        let status = unsafe { objc2_audio_toolbox::AudioComponentGetDescription(component, NonNull::from(&mut found)) };
        if status != 0 || !au::is_auv3(&found) {
            return Err(format!("the Audio Unit {spec} is an AUv2; it loads through the AUv2 path"));
        }
        let unit = instantiate(description)?;
        // SAFETY: a live unit; its name is a read-only property.
        let name = unsafe { unit.audioUnitName() }
            .map(|name| name.to_string())
            .filter(|name| !name.is_empty())
            .or_else(|| au::component_name(component))
            .unwrap_or_else(|| spec.to_string());
        let mut unit = Self {
            unit,
            sample_rate,
            max_frames: max_frames.clamp(1, 65_536),
            input_buses: 0,
            output_buses: 0,
            input_channels: Vec::new(),
            output_channels: Vec::new(),
            receives_midi: au::takes_midi(description.componentType),
            instrument: au::is_instrument_type(description.componentType),
            latency: 0,
            name,
            parameters: Vec::new(),
            fallback_ids: HashMap::new(),
            next_fallback: u32::MAX,
            watch: Arc::new(ParameterWatch::new(Vec::new(), Vec::new(), &[], &[])),
            tree: None,
            observer: None,
            observer_token: None,
            automation_observer: None,
            automation_observer_token: None,
            render_resources: false,
            render: null_mut(),
            schedule_param: null_mut(),
            schedule_midi: null_mut(),
            musical: None,
            transport: None,
        };
        unit.configure_formats(sample_rate)?;
        unit.install_host_callbacks(context);
        // SAFETY: a live unit; the block size is a positive number the host caps. The runtime
        // encodes this property's setter as an `NSUInteger`, wider than the header's
        // `AUAudioFrameCount`, so the wider value is sent directly.
        unsafe {
            let _: () = msg_send![&*unit.unit, setMaximumFramesToRender: unit.max_frames];
        }
        // SAFETY: a live unit; the render and scheduling blocks are cached before rendering
        // starts, as Apple's hosting guide asks.
        unit.render = unsafe { unit.unit.renderBlock() };
        if unit.render.is_null() {
            return Err(format!("the Audio Unit {} has no render block", unit.name));
        }
        // SAFETY: a live unit; the scheduling blocks are cached before render resources are
        // allocated.
        unit.schedule_param = unsafe { unit.unit.scheduleParameterBlock() };
        // SAFETY: as above.
        unit.schedule_midi = unsafe { unit.unit.scheduleMIDIEventBlock() };
        unit.receives_midi = unit.receives_midi && !unit.schedule_midi.is_null();
        unit.allocate()?;
        unit.refresh_parameters()?;
        unit.latency = unit.read_latency();
        Ok(unit)
    }

    /// Sets the host's sample rate on every bus, keeping the channel count the unit reported.
    fn configure_formats(&mut self, sample_rate: f64) -> Result<(), String> {
        // SAFETY: a live unit; its bus arrays stay valid while it lives.
        let inputs = unsafe { self.unit.inputBusses() };
        // SAFETY: as above.
        let outputs = unsafe { self.unit.outputBusses() };
        // SAFETY: live bus arrays of this unit.
        self.input_buses = unsafe { inputs.count() }.min(MAX_BUSES);
        // SAFETY: as above.
        self.output_buses = unsafe { outputs.count() }.min(MAX_BUSES);
        if self.output_buses == 0 {
            return Err(format!("the Audio Unit {} declares no output buses", self.name));
        }
        self.input_channels.clear();
        self.output_channels.clear();
        for bus in 0..self.input_buses {
            // SAFETY: `bus` is below the count just read.
            let bus = unsafe { inputs.objectAtIndexedSubscript(bus) };
            let channels = set_bus_format(&bus, sample_rate, &self.name)?;
            // SAFETY: a live bus of this unit; the host fills it through the pull block.
            unsafe { bus.setShouldAllocateBuffer(false) };
            // SAFETY: a live bus of this unit; the host fills it through the pull block.
            unsafe { bus.setEnabled(true) };
            self.input_channels.push(channels);
        }
        for bus in 0..self.output_buses {
            // SAFETY: `bus` is below the count just read.
            let bus = unsafe { outputs.objectAtIndexedSubscript(bus) };
            let channels = set_bus_format(&bus, sample_rate, &self.name)?;
            // SAFETY: a live bus of this unit; the host gives it the output buffers.
            unsafe { bus.setShouldAllocateBuffer(false) };
            // SAFETY: a live output bus of this unit.
            unsafe { bus.setEnabled(true) };
            self.output_channels.push(channels);
        }
        if self.output_channels.first().copied().unwrap_or(0) == 0 {
            return Err(format!("the Audio Unit {} declares no output channels", self.name));
        }
        Ok(())
    }

    /// Gives the unit the transport and musical context blocks it may ask during a render.
    fn install_host_callbacks(&mut self, context: *mut RenderContext) {
        if context.is_null() {
            return;
        }
        let pointer = context as usize;
        let musical = RcBlock::new(
            move |tempo: *mut c_double,
                  numerator: *mut c_double,
                  denominator: *mut NSInteger,
                  beat: *mut c_double,
                  next_beat: *mut NSInteger,
                  downbeat: *mut c_double|
                  -> Bool {
                fill_musical_context(pointer, tempo, numerator, denominator, beat, next_beat, downbeat)
            },
        );
        let transport = RcBlock::new(
            move |flags: *mut AUHostTransportStateFlags,
                  position: *mut c_double,
                  cycle_start: *mut c_double,
                  cycle_end: *mut c_double|
                  -> Bool { fill_transport_state(pointer, flags, position, cycle_start, cycle_end) },
        );
        // SAFETY: a live unit; the blocks are kept in this `Unit3` until it clears them.
        unsafe { self.unit.setMusicalContextBlock(RcBlock::as_ptr(&musical).cast()) };
        // SAFETY: as above.
        unsafe { self.unit.setTransportStateBlock(RcBlock::as_ptr(&transport).cast()) };
        self.musical = Some(musical);
        self.transport = Some(transport);
    }

    fn allocate(&mut self) -> Result<(), String> {
        if self.render_resources {
            return Ok(());
        }
        // SAFETY: a live unit with no render resources allocated.
        unsafe { self.unit.allocateRenderResourcesAndReturnError() }.map_err(|error| {
            format!(
                "the Audio Unit {} could not allocate its render resources: {}",
                self.name,
                error.localizedDescription()
            )
        })?;
        self.render_resources = true;
        Ok(())
    }

    fn deallocate(&mut self) {
        if self.render_resources {
            // SAFETY: a live unit whose render resources this host allocated.
            unsafe { self.unit.deallocateRenderResources() };
            self.render_resources = false;
        }
    }

    /// Reads the unit's parameter tree again: after instantiation and after a state that may
    /// have replaced it. The previous observer is removed first. The caller must have stopped
    /// the audio thread: a running block points at the watch this replaces.
    fn refresh_parameters(&mut self) -> Result<(), String> {
        if let Some(tree) = self.tree.take() {
            if let Some(token) = self.observer_token.take() {
                // SAFETY: the token came from this tree and is removed once.
                unsafe { tree.removeParameterObserver(token) };
            }
            if let Some(token) = self.automation_observer_token.take() {
                // SAFETY: as above.
                unsafe { tree.removeParameterObserver(token) };
            }
        }
        self.observer = None;
        self.automation_observer = None;
        let previous: Vec<(u32, AUParameterAddress, f64)> =
            self.parameters.iter().map(|p| (p.id, p.address, p.default)).collect();
        // SAFETY: a live unit; the tree is retained until `self.tree` gives it up.
        let tree = unsafe { self.unit.parameterTree() };
        let Some(tree) = tree else {
            self.parameters.clear();
            self.watch = Arc::new(ParameterWatch::new(Vec::new(), Vec::new(), &[], &[]));
            return Ok(());
        };
        // SAFETY: the tree is live; its parameters stay valid while it is retained.
        let all = unsafe { tree.allParameters() };
        let count = all.count().min(MAX_PARAMS);
        let mut parameters = Vec::with_capacity(count);
        let mut ids = Vec::with_capacity(count);
        let mut addresses = Vec::with_capacity(count);
        let mut values = Vec::with_capacity(count);
        let mut step_sizes = Vec::with_capacity(count);
        let mut tree_addresses = Vec::with_capacity(count);
        for index in 0..count {
            let parameter = all.objectAtIndex(index);
            // SAFETY: a live parameter of the tree.
            tree_addresses.push(unsafe { parameter.address() });
        }
        let previous_ids: Vec<(u32, AUParameterAddress)> =
            previous.iter().map(|(id, address, _)| (*id, *address)).collect();
        let assigned =
            assign_parameter_ids(&tree_addresses, &previous_ids, &mut self.fallback_ids, &mut self.next_fallback);
        for index in 0..count {
            let parameter = all.objectAtIndex(index);
            // SAFETY: a live parameter of the tree.
            let address = unsafe { parameter.address() };
            let Some(id) = assigned.get(&address).copied() else { continue };
            // SAFETY: a live parameter; its name and range are read, not changed.
            let name = unsafe { parameter.displayName() }.to_string();
            // SAFETY: as above.
            let min = f64::from(unsafe { parameter.minValue() });
            // SAFETY: as above.
            let max = f64::from(unsafe { parameter.maxValue() });
            // SAFETY: as above.
            let value = unsafe { parameter.value() };
            // SAFETY: as above.
            let flags = unsafe { parameter.flags() };
            // SAFETY: as above.
            let unit = unsafe { parameter.unit() };
            // SAFETY: as above; the array, when given, is retained for this call.
            let value_strings = unsafe { parameter.valueStrings() };
            let choices = value_strings.as_ref().map_or(0, |strings| strings.count());
            let (steps, list) = if unit == AudioUnitParameterUnit::Boolean {
                (1, false)
            } else {
                au::value_steps(choices, min as f32, max as f32)
            };
            let has_strings = flags.contains(AudioUnitParameterOptions::Flag_ValuesHaveStrings) && choices > 0;
            let writable = flags.contains(AudioUnitParameterOptions::Flag_IsWritable);
            let name = if name.is_empty() {
                // SAFETY: a live parameter; its identifier is read, not changed.
                unsafe { parameter.identifier() }.to_string()
            } else {
                name
            };
            parameters.push(ParameterMeta {
                id,
                address,
                parameter,
                name: if name.is_empty() { format!("Parameter {id}") } else { name },
                min,
                max,
                default: previous
                    .iter()
                    .find_map(|(_, known, value)| (*known == address).then_some(*value))
                    .unwrap_or(f64::from(value)),
                has_strings,
                steps,
                list,
                automatable: writable,
                read_only: !writable || flags.contains(AudioUnitParameterOptions::Flag_MeterReadOnly),
            });
            ids.push(id);
            addresses.push(address);
            values.push(value);
            step_sizes.push(if steps > 1 { ((max - min).abs() / f64::from(steps)) as f32 } else { 0.0 });
        }
        let watch = Arc::new(ParameterWatch::new(ids, addresses, &values, &step_sizes));
        let watched = watch.clone();
        let observer = RcBlock::new(move |address: AUParameterAddress, value: AUValue| {
            watched.observe(address, value);
        });
        // SAFETY: a live tree; the observer is removed before the tree is dropped.
        let token = unsafe { tree.tokenByAddingParameterObserver(RcBlock::as_ptr(&observer).cast()) };
        let watched = watch.clone();
        let automation_observer = RcBlock::new(move |count: NSInteger, events: NonNull<AUParameterAutomationEvent>| {
            let count = usize::try_from(count).unwrap_or(0);
            // SAFETY: the unit gives `count` events for the length of this call.
            let events = unsafe { std::slice::from_raw_parts(events.as_ptr(), count) };
            for event in events {
                watched.observe_automation(event);
            }
        });
        // SAFETY: a live tree; the observer is removed before the tree is dropped.
        let automation_token =
            unsafe { tree.tokenByAddingParameterAutomationObserver(RcBlock::as_ptr(&automation_observer).cast()) };
        self.parameters = parameters;
        self.watch = watch;
        self.observer = Some(observer);
        self.observer_token = Some(token);
        self.automation_observer = Some(automation_observer);
        self.automation_observer_token = Some(automation_token);
        self.tree = Some(tree);
        Ok(())
    }

    /// Puts back each value the engine set that an instrument's starting preset or the unit's
    /// own older echo has reset. The main loop calls this only while the hold lasts; the held
    /// parameters are not reported then, while every other parameter the unit moves still is.
    fn reapply_engine_values(&mut self) {
        for (index, parameter) in self.parameters.iter().enumerate() {
            if !self.watch.held.get(index).is_some_and(|held| held.load(Ordering::Acquire))
                || self.watch.scheduled.get(index).is_some_and(|scheduled| scheduled.load(Ordering::Acquire))
                || self.watch.reapplied.get(index).is_some_and(|reapplied| reapplied.load(Ordering::Acquire))
            {
                continue;
            }
            let Some(target) = self.watch.engine_values.get(index) else { continue };
            let target = f32::from_bits(target.load(Ordering::Relaxed));
            // SAFETY: a live parameter; its value is read, not changed.
            let current = unsafe { parameter.parameter.value() };
            if current.to_bits() == target.to_bits() {
                continue;
            }
            if let Some(reapplied) = self.watch.reapplied.get(index) {
                reapplied.store(true, Ordering::Release);
            }
            let originator = self.automation_observer_token.or(self.observer_token).unwrap_or(null_mut());
            // SAFETY: a live parameter; the target is the finite value the engine set.
            unsafe { parameter.parameter.setValue_originator(target, originator) };
            self.watch.set_observed_value(index, target);
        }
    }

    fn read_latency(&self) -> u32 {
        // SAFETY: a live unit; latency is a read-only property.
        let seconds = unsafe { self.unit.latency() };
        if !(seconds.is_finite() && seconds > 0.0 && self.sample_rate.is_finite() && self.sample_rate > 0.0) {
            return 0;
        }
        (seconds * self.sample_rate).round().clamp(0.0, f64::from(u32::MAX)) as u32
    }

    fn latency(&self) -> u32 {
        self.read_latency()
    }

    fn name(&self) -> &str {
        &self.name
    }

    /// Tells the watch whether the editor window just received input.
    fn set_editor_input(&self, input: bool) {
        self.watch.set_editor_input(input);
    }

    /// Gives the editor window `id` the watch its events set while they are handled.
    fn watch_editor_input(&self, id: crate::window::WindowId) {
        crate::window::watch_input(id, self.watch.editor_input_watch());
    }

    fn param_info(&self, index: usize) -> Option<ParamInfo> {
        let parameter = self.parameters.get(index)?;
        // SAFETY: a live parameter; its value is read, not changed.
        let value = unsafe { parameter.parameter.value() };
        Some(ParamInfo {
            id: parameter.id,
            name: parameter.name.clone(),
            group: String::new(),
            min: parameter.min,
            max: parameter.max,
            default: parameter.default,
            value: f64::from(value),
            text: self.text(index, value),
            steps: parameter.steps,
            list: parameter.list,
            automatable: parameter.automatable,
            read_only: parameter.read_only,
            hidden: false,
        })
    }

    fn text(&self, index: usize, value: f32) -> String {
        let Some(parameter) = self.parameters.get(index) else { return String::new() };
        if !parameter.has_strings {
            return String::new();
        }
        // SAFETY: a live parameter; the value is this call's own and the returned string is
        // retained by this call.
        unsafe { parameter.parameter.stringFromValue(&value) }.to_string()
    }

    fn params(&self) -> Vec<ParamInfo> {
        (0..self.parameters.len()).filter_map(|index| self.param_info(index)).collect()
    }

    fn set_param(&mut self, id: u32, value: f64) -> Result<ParamInfo, String> {
        let index = self
            .parameters
            .iter()
            .position(|parameter| parameter.id == id)
            .ok_or_else(|| format!("the Audio Unit {} has no parameter {id}", self.name))?;
        let parameter = &self.parameters[index];
        let value = clamped_value(parameter.min, parameter.max, value)
            .ok_or_else(|| format!("the Audio Unit {} parameter {id} has no usable range", self.name))?;
        // The engine's value is known before the unit sees it, so an automation observer that
        // runs during the set does not mistake it for a move by the user.
        self.watch.set_engine_value(index, value);
        let originator = self.automation_observer_token.or(self.observer_token).unwrap_or(null_mut());
        // SAFETY: a live parameter; the value is finite and within its range, and the
        // originator is this unit's own observer token or null.
        unsafe { parameter.parameter.setValue_originator(value, originator) };
        self.param_info(index).ok_or_else(|| format!("the Audio Unit {} has no parameter {id}", self.name))
    }

    fn param_texts(&self, id: u32, values: &[f64]) -> Vec<String> {
        let Some(index) = self.parameters.iter().position(|parameter| parameter.id == id) else {
            return vec![String::new(); values.len()];
        };
        values
            .iter()
            .map(|value| if value.is_finite() { self.text(index, *value as f32) } else { String::new() })
            .collect()
    }

    fn state(&self) -> Result<Vec<u8>, String> {
        // SAFETY: a live unit; `fullState` is a read-only property.
        let Some(full) = (unsafe { self.unit.fullState() }) else { return Ok(Vec::new()) };
        // SAFETY: a live property-list dictionary; the data is this call's own.
        let data = unsafe {
            NSPropertyListSerialization::dataWithPropertyList_format_options_error(
                &full,
                NSPropertyListFormat::BinaryFormat_v1_0,
                0,
            )
        }
        .map_err(|error| {
            format!("the Audio Unit {} did not save its state: {}", self.name, error.localizedDescription())
        })?;
        if data.len() > MAX_STATE {
            return Err(format!("the Audio Unit {} gave a state larger than {} bytes", self.name, MAX_STATE));
        }
        Ok(data.to_vec())
    }

    fn set_state(&mut self, data: &[u8]) -> Result<(), String> {
        if data.is_empty() {
            return Ok(());
        }
        if data.len() > MAX_STATE {
            return Err(format!("the Audio Unit {} takes a state at most {} bytes", self.name, MAX_STATE));
        }
        let data = NSData::with_bytes(data);
        // SAFETY: a live data object; the property list is read into a dictionary this call
        // retains.
        let plist = unsafe {
            NSPropertyListSerialization::propertyListWithData_options_format_error(
                &data,
                NSPropertyListMutabilityOptions::Immutable,
                null_mut(),
            )
        }
        .map_err(|error| {
            format!("the Audio Unit {} did not read its state: {}", self.name, error.localizedDescription())
        })?;
        let dictionary: Retained<NSDictionary> = plist
            .downcast()
            .map_err(|_| format!("the Audio Unit {} did not read its state: it is not a dictionary", self.name))?;
        // SAFETY: a property-list dictionary has string keys; `setFullState` accepts the
        // dictionary `fullState` gave, which this came from.
        let dictionary: Retained<NSDictionary<NSString, AnyObject>> = unsafe { Retained::cast_unchecked(dictionary) };
        // SAFETY: a live unit and a property-list dictionary of its own state.
        unsafe { self.unit.setFullState(Some(&dictionary)) };
        // A state may replace the parameter tree (Apple documents units that produce variants
        // of it), so read the tree and its values again, as the unit now gives them.
        self.refresh_parameters()?;
        self.latency = self.read_latency();
        Ok(())
    }

    fn reconfigure(&mut self, sample_rate: f64) -> Result<u32, String> {
        self.deallocate();
        self.sample_rate = sample_rate;
        self.configure_formats(sample_rate)?;
        // SAFETY: a live unit; the render block is cached again before resources are allocated.
        self.render = unsafe { self.unit.renderBlock() };
        if self.render.is_null() {
            return Err(format!("the Audio Unit {} has no render block", self.name));
        }
        self.allocate()?;
        self.latency = self.read_latency();
        Ok(self.latency)
    }

    fn reset(&mut self) {
        // SAFETY: a live unit; resetting its transitory state is allowed while it renders.
        unsafe { self.unit.reset() };
    }
}

impl Drop for Unit3 {
    fn drop(&mut self) {
        if let Some(tree) = self.tree.take() {
            if let Some(token) = self.observer_token.take() {
                // SAFETY: the token came from this tree and is removed once.
                unsafe { tree.removeParameterObserver(token) };
            }
            if let Some(token) = self.automation_observer_token.take() {
                // SAFETY: as above.
                unsafe { tree.removeParameterObserver(token) };
            }
        }
        self.observer = None;
        self.automation_observer = None;
        // SAFETY: a live unit; the host's blocks are cleared before it goes.
        unsafe { self.unit.setMusicalContextBlock(null_mut()) };
        // SAFETY: as above.
        unsafe { self.unit.setTransportStateBlock(null_mut()) };
        self.deallocate();
    }
}

/// Instantiates `description` asynchronously, out of process where macOS allows it, and waits
/// while the main loop runs the callbacks the extension needs.
fn instantiate(description: AudioComponentDescription) -> Result<Retained<AUAudioUnit>, String> {
    let (sender, receiver) = mpsc::channel::<Result<usize, String>>();
    let completion = RcBlock::new(move |unit: *mut AUAudioUnit, error: *mut NSError| {
        // SAFETY: the completion handler gives this block a +0 unit; retaining it takes the
        // reference this host owns.
        let unit = unsafe { Retained::retain(unit) };
        // SAFETY: the error, when present, is a valid object for this callback.
        let error = unsafe { error.as_ref() };
        let result = if let Some(unit) = unit {
            Ok(Retained::into_raw(unit) as usize)
        } else if let Some(error) = error {
            Err(format!("AUv3 instantiation failed: {}", error.localizedDescription()))
        } else {
            Err("AUv3 instantiation gave no unit".to_string())
        };
        let _ = sender.send(result);
    });
    // SAFETY: the description is this function's own; the completion block is copied by the
    // call and kept until it has run.
    unsafe {
        AUAudioUnit::instantiateWithComponentDescription_options_completionHandler(
            description,
            AudioComponentInstantiationOptions::LoadOutOfProcess,
            &completion,
        )
    };
    let pointer = wait_for(&receiver, LOAD_TIMEOUT)??;
    // SAFETY: the completion handler gave this call one retained reference.
    unsafe { Retained::from_raw(pointer as *mut AUAudioUnit) }
        .ok_or_else(|| "AUv3 instantiation gave no unit".to_string())
}

/// Waits for `receiver` while the main loop serves the run loop, so an extension's callbacks
/// can arrive. It never blocks the main thread without running it.
fn wait_for<T>(receiver: &Receiver<T>, timeout: Duration) -> Result<T, String> {
    let deadline = Instant::now() + timeout;
    loop {
        match receiver.recv_timeout(Duration::from_millis(2)) {
            Ok(value) => return Ok(value),
            Err(RecvTimeoutError::Timeout) if Instant::now() >= deadline => {
                return Err(format!("no answer within {} s", timeout.as_secs_f32()));
            }
            Err(RecvTimeoutError::Timeout) => {
                crate::window::pump();
                crate::run_loop::pump_main();
            }
            Err(RecvTimeoutError::Disconnected) => return Err("the Audio Unit went away".into()),
        }
    }
}

/// Sets `bus`'s format to the host's sample rate and the channel count it already has; how many
/// channels that is.
fn set_bus_format(bus: &AUAudioUnitBus, sample_rate: f64, name: &str) -> Result<usize, String> {
    // SAFETY: a live bus; its `format` property is a read-only `AVAudioFormat`.
    let current: Retained<AVAudioFormat> = unsafe { msg_send![bus, format] };
    // SAFETY: a live format; its channel count is a read-only property.
    let channels = usize::try_from(unsafe { current.channelCount() }).unwrap_or(0).clamp(1, MAX_CHANNELS);
    // A bus with more than two channels needs its own layout, which the unit publishes.
    let format = if channels > 2 {
        // SAFETY: a live format; its channel layout, when present, is a read-only object.
        let layout = unsafe { current.channelLayout() };
        let Some(layout) = layout else {
            return Err(format!("the Audio Unit {name} gave a {channels}-channel bus with no channel layout"));
        };
        // SAFETY: a new format this call owns; the initializer takes its allocated object and
        // the layout is retained for the call.
        unsafe {
            AVAudioFormat::initStandardFormatWithSampleRate_channelLayout(AVAudioFormat::alloc(), sample_rate, &layout)
        }
    } else {
        // SAFETY: a new format this call owns; the initializer takes its allocated object.
        unsafe {
            AVAudioFormat::initStandardFormatWithSampleRate_channels(
                AVAudioFormat::alloc(),
                sample_rate,
                u32::try_from(channels).unwrap_or(1),
            )
        }
        .ok_or_else(|| format!("the Audio Unit {name} refused a {channels}-channel format"))?
    };
    let mut error: *mut NSError = null_mut();
    // SAFETY: a live bus and format; `error` is this call's own output and the bus returns
    // whether it took the format.
    let accepted: Bool = unsafe { msg_send![bus, setFormat: &*format, error: &mut error] };
    if !accepted.as_bool() {
        // SAFETY: the setter writes a valid error object when it refuses.
        let error = unsafe { error.as_ref() };
        let why = if let Some(error) = error {
            error.localizedDescription().to_string()
        } else {
            "it gave no reason".to_string()
        };
        return Err(format!("the Audio Unit {name} refused a {channels}-channel format: {why}"));
    }
    Ok(channels)
}

fn fill_musical_context(
    context: usize,
    tempo: *mut c_double,
    numerator: *mut c_double,
    denominator: *mut NSInteger,
    beat: *mut c_double,
    next_beat: *mut NSInteger,
    downbeat: *mut c_double,
) -> Bool {
    let context = context as *mut RenderContext;
    if context.is_null() {
        return Bool::NO;
    }
    // SAFETY: the plugin that owns this block keeps the context alive until the unit is
    // dropped; the block is called during its render on the audio thread.
    let clock = unsafe { (*context).clock.get() };
    // SAFETY: as above; the clock is only read here.
    let clock = unsafe { &*clock };
    if !tempo.is_null() {
        // SAFETY: the unit passed a writable output for the tempo.
        unsafe { *tempo = clock.tempo };
    }
    if !numerator.is_null() {
        // SAFETY: the unit passed a writable output for the numerator.
        unsafe { *numerator = f64::from(clock.numerator) };
    }
    if !denominator.is_null() {
        // SAFETY: the unit passed a writable output for the denominator.
        unsafe { *denominator = NSInteger::try_from(clock.denominator).unwrap_or(4) };
    }
    if !beat.is_null() {
        // SAFETY: the unit passed a writable output for the beat.
        unsafe { *beat = clock.beat };
    }
    if !next_beat.is_null() {
        // SAFETY: the unit passed a writable output for the next beat's sample offset.
        unsafe { *next_beat = NSInteger::try_from(clock.samples_to_next_beat()).unwrap_or(0) };
    }
    if !downbeat.is_null() {
        // SAFETY: the unit passed a writable output for the bar's downbeat.
        unsafe { *downbeat = clock.bar_start };
    }
    Bool::YES
}

fn fill_transport_state(
    context: usize,
    flags: *mut AUHostTransportStateFlags,
    position: *mut c_double,
    cycle_start: *mut c_double,
    cycle_end: *mut c_double,
) -> Bool {
    let context = context as *mut RenderContext;
    if context.is_null() {
        return Bool::NO;
    }
    // SAFETY: the plugin that owns this block keeps the context alive until the unit is
    // dropped; the block is called during its render on the audio thread.
    let clock = unsafe { (*context).clock.get() };
    // SAFETY: as above; this callback is the only writer of the changed flag.
    let clock: &mut HostClock = unsafe { &mut *clock };
    let changed = std::mem::take(&mut clock.changed);
    let mut state = AUHostTransportStateFlags(0);
    if changed {
        state |= AUHostTransportStateFlags::Changed;
    }
    if clock.playing {
        state |= AUHostTransportStateFlags::Moving;
    }
    if clock.cycling {
        state |= AUHostTransportStateFlags::Cycling;
    }
    if !flags.is_null() {
        // SAFETY: the unit passed a writable output for the flags.
        unsafe { *flags = state };
    }
    if !position.is_null() {
        // SAFETY: the unit passed a writable output for the sample position.
        unsafe { *position = clock.position };
    }
    if !cycle_start.is_null() {
        // SAFETY: the unit passed a writable output for the loop start.
        unsafe { *cycle_start = clock.cycle_start };
    }
    if !cycle_end.is_null() {
        // SAFETY: the unit passed a writable output for the loop end.
        unsafe { *cycle_end = clock.cycle_end };
    }
    Bool::YES
}

/// The input pull block an AUv3 calls while it renders: each input bus gets the frames the
/// host filled for it, the main bus the sound and an auxiliary bus the sidechain key.
unsafe extern "C-unwind" fn pull_input(
    info: *const PullInfo,
    _flags: NonNull<AudioUnitRenderActionFlags>,
    timestamp: NonNull<AudioTimeStamp>,
    frames: u32,
    bus: NSInteger,
    mut data: NonNull<AudioBufferList>,
) -> AUAudioUnitStatus {
    if info.is_null() {
        return 0;
    }
    // SAFETY: the block belongs to the plugin that owns this render; the info lives as long as
    // it does.
    let info = unsafe { &*info };
    let bus = usize::try_from(bus).unwrap_or(usize::MAX);
    let Some(pointers) = info.pointers.get(bus) else { return 0 };
    let Some(channels) = info.channels.get(bus) else { return 0 };
    // The timestamp is the first sample the unit asks for; a pull may start inside this block,
    // as Apple defines it. A pull outside the block (or one with no time) gets no samples.
    // SAFETY: Core Audio gives the callback a valid timestamp for this render.
    let timestamp = unsafe { timestamp.as_ref() };
    let offset = if timestamp.mFlags.contains(AudioTimeStampFlags::SampleTimeValid) && timestamp.mSampleTime.is_finite()
    {
        let delta = timestamp.mSampleTime - info.start;
        (delta >= 0.0 && delta < info.frames as f64).then_some(delta as usize)
    } else {
        // A unit that gives no sample time takes the block from its start, as before.
        Some(0)
    };
    let (start, available) = offset.map_or((0, 0), |offset| (offset, info.frames - offset));
    let requested = usize::try_from(frames).unwrap_or(0);
    // SAFETY: Core Audio gives the callback a valid, writable buffer list for this render.
    let list = unsafe { data.as_mut() };
    let buffers = usize::try_from(list.mNumberBuffers).unwrap_or(0).min(*channels);
    for index in 0..buffers {
        // SAFETY: the list has `mNumberBuffers` buffers; `index` is below that count.
        let buffer = unsafe { list.mBuffers.as_mut_ptr().add(index) };
        // SAFETY: the pointer just reached names a buffer of the list.
        let buffer = unsafe { &mut *buffer };
        // SAFETY: the pointer array has one pointer per channel of this bus.
        let slot = unsafe { pointers.add(index) };
        // SAFETY: `slot` is inside that pointer array.
        let source = unsafe { *slot };
        if source.is_null() {
            continue;
        }
        if buffer.mData.is_null() {
            // The buffer is ours to point at the planar input this host filled. A successful
            // pull must give the full frame count; a range past this block cannot, so say so.
            if available < requested {
                return kAudioUnitErr_InvalidParameter;
            }
            // SAFETY: `start + requested` is inside the `info.frames` samples the host filled.
            buffer.mData = unsafe { source.add(start) }.cast();
            buffer.mDataByteSize = u32::try_from(requested.saturating_mul(size_of::<f32>())).unwrap_or(0);
            continue;
        }
        let capacity = usize::try_from(buffer.mDataByteSize).unwrap_or(0) / size_of::<f32>();
        let block_frames = requested.min(capacity);
        let destination = buffer.mData.cast::<f32>();
        for frame in 0..block_frames {
            let sample = if frame < available {
                // SAFETY: `start + frame` is inside the `info.frames` samples the host filled.
                let source = unsafe { source.add(start + frame) };
                // SAFETY: `source` is inside that channel's samples.
                unsafe { *source }
            } else {
                0.0
            };
            // SAFETY: the destination buffer is the unit's, with room for `block_frames`.
            let destination = unsafe { destination.add(frame) };
            // SAFETY: `destination` is inside the unit's buffer for this block.
            unsafe { *destination = sample };
        }
        // The buffer's data now has `block_frames` samples.
        buffer.mDataByteSize = u32::try_from(block_frames.saturating_mul(size_of::<f32>())).unwrap_or(0);
    }
    0
}

/// One AUv3's processing, run by any of the process's audio threads, one at a time.
pub(crate) struct Au3Block {
    render: AURenderBlock,
    schedule_param: AUScheduleParameterBlock,
    schedule_midi: AUScheduleMIDIEventBlock,
    parameters: *const ParameterWatch,
    parameter_ids: Vec<u32>,
    parameter_addresses: Vec<AUParameterAddress>,
    receives_midi: bool,
    output_buses: usize,
    input_buses: usize,
    max_frames: usize,
    link_channels: usize,
    output: Planar,
    input: Box<Planar>,
    pull_info: Box<PullInfo>,
    pull_block: PullInput,
    output_buffers: AudioBuffers,
    timestamp: AudioTimeStamp,
    sample_position: f64,
    context: *mut RenderContext,
}

// SAFETY: an `Au3Block` is run by one audio thread at a time behind `crate::audio`'s lock, and
// its pointers name the unit, context and parameter watch of the `Au3Plugin` that owns it; that
// plugin stops and joins the thread before any of them is dropped. Its planar buffers do not
// move with the block.
unsafe impl Send for Au3Block {}

impl Au3Block {
    fn new(unit: &Unit3, context: *mut RenderContext, link_channels: usize) -> Self {
        let mut input = Box::new(Planar::new(unit.input_channels.iter().copied(), unit.max_frames));
        let pointers: Vec<*mut *mut f32> = (0..unit.input_buses).map(|bus| input.pointers(bus)).collect();
        let pull_info = Box::new(PullInfo { pointers, channels: unit.input_channels.clone(), frames: 0, start: 0.0 });
        let pull_pointer = (&*pull_info as *const PullInfo) as usize;
        let pull_block = RcBlock::new(
            move |flags: NonNull<AudioUnitRenderActionFlags>,
                  timestamp: NonNull<AudioTimeStamp>,
                  frames: u32,
                  bus: NSInteger,
                  data: NonNull<AudioBufferList>|
                  -> AUAudioUnitStatus {
                // SAFETY: the block is kept in the same `Au3Block` as the info it points at,
                // and the info outlives every call.
                unsafe { pull_input(pull_pointer as *const PullInfo, flags, timestamp, frames, bus, data) }
            },
        );
        let parameters = std::ptr::from_ref(&*unit.watch);
        Self {
            render: unit.render,
            schedule_param: unit.schedule_param,
            schedule_midi: unit.schedule_midi,
            parameters,
            parameter_ids: unit.parameters.iter().map(|parameter| parameter.id).collect(),
            parameter_addresses: unit.parameters.iter().map(|parameter| parameter.address).collect(),
            receives_midi: unit.receives_midi,
            output_buses: unit.output_channels.len(),
            input_buses: unit.input_buses,
            max_frames: unit.max_frames,
            link_channels,
            output: Planar::new(unit.output_channels.iter().copied(), unit.max_frames),
            input,
            pull_info,
            pull_block,
            output_buffers: AudioBuffers::new(unit.output_channels.iter().copied().max().unwrap_or(0)),
            timestamp: au::empty_timestamp(),
            sample_position: 0.0,
            context,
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
        unsafe { (*list_pointer).mNumberBuffers = count };
        for channel in 0..channels {
            // SAFETY: the list's first buffer is the start of the array of its buffers.
            let buffers = unsafe { (*list_pointer).mBuffers.as_mut_ptr() };
            // SAFETY: `channel` is below the buffer count just written.
            let buffer = unsafe { buffers.add(channel) };
            // SAFETY: one field of the buffer just reached.
            unsafe { (*buffer).mNumberChannels = 1 };
            // SAFETY: as above, one more field.
            unsafe { (*buffer).mDataByteSize = u32::try_from(frames.saturating_mul(size_of::<f32>())).ok()? };
            // SAFETY: the pointer array has one pointer per output channel.
            let slot = unsafe { pointers.add(channel) };
            // SAFETY: `slot` is one of the output channel pointers.
            let channel_pointer = unsafe { *slot };
            // SAFETY: as above, the buffer's data field.
            unsafe { (*buffer).mData = channel_pointer.cast() };
        }
        Some(list)
    }

    fn fill_inputs(&mut self, input: &[f32], frames: usize) {
        for bus in 0..self.input_buses {
            if bus == 0 {
                crate::audio::feed_main(input, self.link_channels, frames, self.input.bus_mut(bus));
            } else {
                self.input.silence(bus, frames);
                crate::audio::feed_aux(input, self.link_channels, frames, self.input.bus_mut(bus));
            }
        }
        self.pull_info.frames = frames;
        self.pull_info.start = self.sample_position;
    }

    fn follow_transport(&self, events: &[Event], frames: usize) {
        if self.context.is_null() {
            return;
        }
        // SAFETY: the context belongs to the plugin that owns this block, and the audio thread
        // is the only writer while the block runs.
        let clock = unsafe { (*self.context).clock.get() };
        // SAFETY: as above; no callback reads the clock until the render below.
        unsafe { (*clock).follow(events, frames) };
    }

    fn schedule_parameter(&self, id: u32, value: f32, frame: u32) {
        let Some(index) = self.parameter_ids.iter().position(|candidate| *candidate == id) else { return };
        let Some(address) = self.parameter_addresses.get(index).copied() else { return };
        if self.schedule_param.is_null() {
            return;
        }
        // The host is outside the render block here, so the event carries an absolute sample
        // time. `AUEventSampleTimeImmediate` is only for calls made during a render.
        let time = (self.sample_position + f64::from(frame)) as i64;
        // SAFETY: the watch belongs to the plugin that owns this block, and the audio thread is
        // the only writer while the block runs.
        let watch = unsafe { &*self.parameters };
        // The engine's value is known before the unit sees it, so an automation observer that
        // runs during the schedule does not mistake the lane's own value for a move by the user.
        if !watch.schedule_value(index, value) {
            return;
        }
        // SAFETY: a live scheduling block; the time is inside this block and the address came
        // from the unit's own tree.
        unsafe { (*self.schedule_param).call((time, 0, address, value)) };
    }

    fn schedule_midi(&self, bytes: &[u8], frame: u32) {
        if self.schedule_midi.is_null() || bytes.is_empty() {
            return;
        }
        let time = (self.sample_position + f64::from(frame)) as i64;
        let data = NonNull::from(&bytes[0]);
        // SAFETY: a live scheduling block; the bytes are this block's own and the length is
        // three or fewer.
        unsafe { (*self.schedule_midi).call((time, 0, NSInteger::try_from(bytes.len()).unwrap_or(0), data)) };
    }

    fn midi(&self, status: u8, data1: u8, data2: u8, frame: u32) {
        self.schedule_midi(&[status, data1, data2], frame);
    }
}

impl crate::audio::Block for Au3Block {
    fn process(&mut self, input: &[f32], events: &[Event], output: &mut [f32]) {
        let frames = input.len().checked_div(self.link_channels).unwrap_or(0).min(self.max_frames);
        if frames == 0 || self.output_buses == 0 {
            output.fill(0.0);
            return;
        }
        for event in events {
            let frame = event.frame.min(frames as u32);
            match event.kind {
                EventKind::Param { id, value } => {
                    if value.is_finite() {
                        self.schedule_parameter(id, value, frame);
                    }
                }
                EventKind::NoteOn { channel, key, velocity } if self.receives_midi => {
                    self.midi(0x90 | (channel & 0x0f), key & 0x7f, au::midi_byte(velocity) as u8, frame);
                }
                EventKind::NoteOff { channel, key, velocity } if self.receives_midi => {
                    self.midi(0x80 | (channel & 0x0f), key & 0x7f, au::midi_byte(velocity) as u8, frame);
                }
                EventKind::Controller { channel, number, value } if self.receives_midi => {
                    self.midi(0xb0 | (channel & 0x0f), number & 0x7f, au::midi_byte(value) as u8, frame);
                }
                EventKind::PitchBend { channel, value } if self.receives_midi => {
                    let bend = (8192.0 + value.clamp(-1.0, 1.0) * 8191.0).round().clamp(0.0, 16383.0) as u32;
                    self.midi(0xe0 | (channel & 0x0f), (bend & 0x7f) as u8, ((bend >> 7) & 0x7f) as u8, frame);
                }
                EventKind::Pressure { channel, value } if self.receives_midi => {
                    self.midi(0xd0 | (channel & 0x0f), au::midi_byte(value) as u8, 0, frame);
                }
                _ => {}
            }
        }
        self.follow_transport(events, frames);
        self.fill_inputs(input, frames);
        self.timestamp.mSampleTime = self.sample_position;
        self.timestamp.mFlags = AudioTimeStampFlags::SampleTimeValid;
        for bus in 0..self.output_buses {
            self.output.silence(bus, frames);
            let Some(list) = self.fill_output_list(bus, frames) else { continue };
            let mut flags = AudioUnitRenderActionFlags(0);
            let render = self.render;
            let pull = RcBlock::as_ptr(&self.pull_block);
            let timestamp = NonNull::from(&mut self.timestamp);
            // SAFETY: a live, initialized unit that this block's plugin owns; the render block's
            // arguments are this block's own and describe one output bus of `frames` frames.
            let status = unsafe {
                (*render).call((NonNull::from(&mut flags), timestamp, frames as u32, bus as NSInteger, list, pull))
            };
            if status != 0 {
                // A secondary output bus that refuses loses only its own sound; the main bus
                // still reaches the link.
                if bus == 0 {
                    output.fill(0.0);
                    // The block is spent even though it is silent: the next one starts after
                    // it, not at the failed block's timestamp again.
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

/// A loaded, running AUv3 and its audio thread.
pub(crate) struct Au3Plugin {
    unit: Unit3,
    context: Box<RenderContext>,
    audio: Option<thread::JoinHandle<Served>>,
    stop: Arc<AtomicBool>,
    wake_audio: Option<suhina_ipc::ServeWaker>,
    instance: u32,
    editor: Option<Au3Editor>,
    reported_latency: u32,
    /// An instrument's starting preset may finish after its first blocks; until then its
    /// parameter resets are undone rather than reported.
    settle_until: Instant,
    /// A value set from the device panel is kept for a moment: an open AUv3 editor can send
    /// its own, older values back when it loses focus or syncs, which would pull the slider back.
    set_hold_until: Instant,
    /// When the engine last fed each parameter's scheduled value: past this plus the hold, the
    /// unit's editor owns that parameter again.
    scheduled_last_fed: Vec<Instant>,
}

impl Au3Plugin {
    /// Loads the AUv3 `spec` names (`au3:<type>/<subtype>/<manufacturer>`), opens it for the
    /// link's block size at `sample_rate`, and starts serving blocks from `served`.
    pub(crate) fn load(spec: &str, instance: u32, served: Served, sample_rate: f64) -> Result<Self, String> {
        if !spec.starts_with("au3:") {
            return Err(format!("{spec:?} is not an AUv3"));
        }
        let context = Box::new(RenderContext::new(served.channels() as usize, sample_rate));
        let context_pointer = (&*context as *const RenderContext).cast_mut();
        let unit = Unit3::open(spec, sample_rate, served.max_frames() as usize, context_pointer)?;
        let reported_latency = unit.latency;
        let scheduled_last_fed = (0..unit.parameters.len()).map(|_| Instant::now()).collect();
        let mut plugin = Self {
            unit,
            context,
            audio: None,
            stop: Arc::new(AtomicBool::new(false)),
            wake_audio: None,
            instance,
            editor: None,
            reported_latency,
            settle_until: Instant::now(),
            set_hold_until: Instant::now(),
            scheduled_last_fed,
        };
        plugin.start_audio(served)?;
        if plugin.unit.instrument {
            plugin.settle_until = Instant::now() + INSTRUMENT_STARTUP;
            plugin.reported_latency = plugin.unit.latency();
        }
        Ok(plugin)
    }

    fn start_audio(&mut self, mut served: Served) -> Result<(), String> {
        self.stop = Arc::new(AtomicBool::new(false));
        self.wake_audio = Some(served.waker().map_err(|e| e.to_string())?);
        let context = (&*self.context as *const RenderContext).cast_mut();
        let block = Au3Block::new(&self.unit, context, served.channels() as usize);
        let stop = self.stop.clone();
        let instance = self.instance;
        let audio = thread::Builder::new()
            .name("plug-in audio".into())
            .spawn(move || {
                let _realtime = crate::real_time_thread();
                let _ = crate::audio::serve(instance, block, &mut served, &stop);
                served
            })
            .map_err(|e| e.to_string())?;
        self.audio = Some(audio);
        Ok(())
    }

    /// Asks the audio thread to stop and waits up to `wait` for it; whether it stopped.
    fn stop_audio(&mut self, wait: Duration) -> bool {
        crate::audio_stopped(&self.stop, self.wake_audio.as_ref(), self.audio.as_ref(), wait)
    }

    pub(crate) fn latency(&self) -> u32 {
        self.reported_latency
    }

    pub(crate) fn latency_changed(&mut self) -> Option<u32> {
        let now = self.unit.latency();
        if now != self.reported_latency {
            // ADR 0041: a latency change restarts the unit for PDC, as the other formats do.
            // Only a restart that worked reports the new value; updating the baseline on a
            // failure keeps the next tick from waiting on the same stuck worker again.
            let restarted = self.restart_audio();
            self.reported_latency = now;
            match restarted {
                Ok(()) => Some(now),
                Err(why) => {
                    eprintln!("Audio Unit {}: could not restart after a latency change: {why}", self.unit.name());
                    None
                }
            }
        } else {
            None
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
            return Err(format!("{}: its audio thread does not stop", self.unit.name));
        }
        let served =
            self.audio.take().ok_or("it has no audio thread")?.join().map_err(|_| "its audio thread failed")?;
        self.unit.reset();
        self.start_audio(served)?;
        self.reported_latency = self.unit.latency();
        Ok(self.reported_latency)
    }

    pub(crate) fn reconfigure(&mut self, sample_rate: f64) -> Result<u32, String> {
        if (sample_rate - self.unit.sample_rate).abs() < f64::EPSILON {
            return Ok(self.reported_latency);
        }
        if !self.stop_audio(crate::UNLOAD_WAIT) {
            return Err(format!("{}: its audio thread does not stop", self.unit.name));
        }
        let served =
            self.audio.take().ok_or("it has no audio thread")?.join().map_err(|_| "its audio thread failed")?;
        let previous = self.unit.sample_rate;
        match self.unit.reconfigure(sample_rate) {
            Ok(latency) => {
                self.reported_latency = latency;
                // The host callbacks turn the beat into samples with this rate; the audio
                // thread is stopped, so the change is safe here.
                let context = (&*self.context as *const RenderContext).cast_mut();
                // SAFETY: the context belongs to this plugin, and its audio thread has stopped.
                let clock = unsafe { (*context).clock.get() };
                // SAFETY: as above; no callback reads the clock until the audio thread starts
                // again.
                unsafe {
                    (*clock).sample_rate = sample_rate;
                }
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

    pub(crate) fn open_editor(
        &mut self,
        mode: crate::window::Mode,
        title: Option<&str>,
    ) -> Result<crate::window::Size, String> {
        if let Some(editor) = &self.editor {
            return Ok(editor.size());
        }
        // A view of this process cannot attach to the engine's window on macOS. Say so before
        // asking the AUv3 for its view controller: asking and then failing would make the UI
        // extension build and drop a view controller once, and the retry in a window of its own
        // can come back blank.
        if matches!(mode, crate::window::Mode::Embedded { .. }) {
            return Err("a plug-in's editor opens in a window of its own on this system".into());
        }
        let editor = Au3Editor::open(&self.unit, mode, title.unwrap_or(&self.unit.name))?;
        let size = editor.size();
        let id = editor.window.id();
        self.editor = Some(editor);
        self.unit.watch_editor_input(id);
        self.unit.set_editor_input(false);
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
        self.editor.as_mut().and_then(Au3Editor::resized)
    }

    pub(crate) fn close_editor(&mut self) {
        if let Some(mut editor) = self.editor.take() {
            editor.close();
        }
        self.unit.set_editor_input(false);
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

    pub(crate) fn params(&mut self) -> Result<Vec<ParamInfo>, String> {
        Ok(self.unit.params())
    }

    pub(crate) fn set_param(&mut self, id: u32, value: f64) -> Result<ParamInfo, String> {
        let info = self.unit.set_param(id, value)?;
        self.set_hold_until = Instant::now() + Duration::from_secs(2);
        Ok(info)
    }

    pub(crate) fn param_texts(&mut self, id: u32, values: &[f64]) -> Vec<String> {
        self.unit.param_texts(id, values)
    }

    pub(crate) fn state(&mut self) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
        Ok((self.unit.state()?, None))
    }

    pub(crate) fn set_state(&mut self, data: &[u8], _controller: Option<&[u8]>) -> Result<(), String> {
        if data.is_empty() {
            return Ok(());
        }
        // A state may replace the parameter tree, which means a new watch for the audio block.
        // Stop that block first, as for a reset: the old watch must not be dropped under it.
        if !self.stop_audio(crate::UNLOAD_WAIT) {
            return Err(format!("{}: its audio thread does not stop", self.unit.name));
        }
        let served =
            self.audio.take().ok_or("it has no audio thread")?.join().map_err(|_| "its audio thread failed")?;
        let loaded = self.unit.set_state(data);
        // The state may replace the parameter tree and with it the watch the editor's input
        // flag pointed at; the open window must watch the new one before its next edit.
        if let Some(editor) = &self.editor {
            self.unit.watch_editor_input(editor.window.id());
        }
        // The state may replace the parameter tree and with it the watch the schedule fed.
        self.scheduled_last_fed = (0..self.unit.parameters.len()).map(|_| Instant::now()).collect();
        // Leave `reported_latency` at the value the engine has; the next poll reports a state
        // load that changed the unit's latency, rather than swallowing it here.
        let started = self.start_audio(served);
        match loaded {
            Err(e) => Err(e),
            Ok(()) => started,
        }
    }

    pub(crate) fn tick(&mut self) -> Vec<(u32, f64)> {
        let now = Instant::now();
        // Only a change right after the unit's editor received input is a user's move; a unit
        // that is idle or playing on its own may modulate its own parameters.
        let input = self
            .editor
            .as_ref()
            .is_some_and(|editor| crate::window::input_recent(editor.window.id(), EDITOR_INPUT_RECENT));
        self.unit.set_editor_input(input);
        // A value from the engine (the device panel, automation or a state) also holds against
        // an older value the unit reports back, wherever in its startup it is.
        if self.unit.watch.engine_set.swap(false, Ordering::AcqRel) {
            self.set_hold_until = now + Duration::from_secs(2);
        }
        self.unit.watch.expire_scheduled(now, &mut self.scheduled_last_fed);
        if now < self.settle_until {
            // The unit's own starting preset may reset parameters the engine set; put them back
            // while it finishes. After that, a panel set or a lane's schedule reaches the unit
            // once: writing it again every tick fights the unit's editor as it moves there.
            self.unit.reapply_engine_values();
        } else if now >= self.set_hold_until {
            // The hold is over: a parameter the unit moves from now on is its own again.
            self.unit.watch.clear_held();
        }
        // Parameters still held are skipped; a move of any other parameter goes on to the
        // session, even when another parameter on the same unit is being automated.
        self.unit.watch.take_changes()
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

/// An AUv3's view controller in one of the host's windows. The controller is retained for as
/// long as the window shows its view.
struct Au3Editor {
    window: crate::window::Window,
    view: Retained<NSView>,
    controller: Retained<NSViewController>,
    size: crate::window::Size,
}

impl Au3Editor {
    fn open(unit: &Unit3, mode: crate::window::Mode, title: &str) -> Result<Self, String> {
        let controller = request_view_controller(&unit.unit)?;
        // The view is loaded on the main thread and retained with the controller.
        let view = controller.view();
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
        view.setFrame(objc2_foundation::NSRect::new(
            objc2_foundation::NSPoint::ZERO,
            objc2_foundation::NSSize::new(f64::from(size.width), f64::from(size.height)),
        ));
        Ok(Self { window, view, controller, size })
    }

    fn size(&self) -> crate::window::Size {
        self.size
    }

    fn resized(&mut self) -> Option<crate::window::Size> {
        let size = crate::window::client_size(self.window.id());
        (size != self.size && size.width > 0 && size.height > 0).then(|| {
            self.size = size;
            size
        })
    }

    fn fit(&mut self, size: crate::window::Size) {
        crate::window::resize(self.window.id(), size);
        self.size = size;
    }

    fn close(&mut self) {
        self.view.removeFromSuperview();
        // The controller's view is off the window; let the controller go before the window.
        let _ = &self.controller;
    }
}

#[cfg(test)]
#[path = "au3_tests.rs"]
mod tests;

/// Asks `unit` for its view controller on the main thread, running the main loop until the
/// extension answers.
fn request_view_controller(unit: &AUAudioUnit) -> Result<Retained<NSViewController>, String> {
    let (sender, receiver) = mpsc::channel::<usize>();
    let completion = RcBlock::new(move |controller: *mut NSViewController| {
        // SAFETY: the completion handler gives this block a +0 view controller; retaining it
        // takes the reference the main thread owns.
        let controller = unsafe { Retained::retain(controller) };
        let pointer = if let Some(controller) = controller { Retained::into_raw(controller) as usize } else { 0 };
        let _ = sender.send(pointer);
    });
    // SAFETY: a live unit; the completion block is copied by the call and kept until it has
    // run. The controller it gives is retained by the block for the main thread.
    unsafe { unit.requestViewControllerWithCompletionHandler(&completion) };
    let pointer = wait_for(&receiver, EDITOR_TIMEOUT)?;
    if pointer == 0 {
        return Err("the plug-in has no editor".into());
    }
    // SAFETY: the completion handler gave this call one retained reference.
    unsafe { Retained::from_raw(pointer as *mut NSViewController) }
        .ok_or_else(|| "the plug-in has no editor".to_string())
}
