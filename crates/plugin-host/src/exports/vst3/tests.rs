// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::controller::Controller;
use super::*;
use std::sync::Arc;
use std::sync::atomic::AtomicI32;
use vst3::ComPtr;

struct Queue {
    id: u32,
    points: Vec<(i32, f64)>,
}
impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}
impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> u32 {
        self.id
    }
    unsafe fn getPointCount(&self) -> i32 {
        self.points.len() as i32
    }
    unsafe fn getPoint(&self, index: i32, offset: *mut i32, value: *mut f64) -> tresult {
        let (at, to) = self.points[index as usize];
        // SAFETY: the tested adapter supplies writable stack outputs.
        unsafe {
            offset.write(at);
        }
        // SAFETY: the tested adapter supplies a separate writable value output.
        unsafe {
            value.write(to);
        }
        kResultOk
    }
    unsafe fn addPoint(&self, _offset: i32, _value: f64, _index: *mut i32) -> tresult {
        kNotImplemented
    }
}
struct Changes {
    queues: Vec<ComPtr<IParamValueQueue>>,
}
impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}
impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> i32 {
        self.queues.len() as i32
    }
    unsafe fn getParameterData(&self, index: i32) -> *mut IParamValueQueue {
        self.queues[index as usize].as_ptr()
    }
    unsafe fn addParameterData(&self, _id: *const u32, _index: *mut i32) -> *mut IParamValueQueue {
        std::ptr::null_mut()
    }
}

fn component_of(info: &'static DeviceInfo) -> Component {
    let component = Component {
        parameters: Parameters::new(info).unwrap(),
        runtime: RefCell::new(None),
        latency: AtomicU32::new(0),
        peer: AtomicPtr::new(std::ptr::null_mut()),
        peers: Mutex::new(Vec::new()),
        latency_message: latency_message(),
    };
    let mut setup = ProcessSetup {
        processMode: ProcessModes_::kOffline as int32,
        symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
        maxSamplesPerBlock: 256,
        sampleRate: 48_000.0,
    };
    // SAFETY: setup points to initialized stack storage for this synchronous call.
    assert_eq!(unsafe { component.setupProcessing(&mut setup) }, kResultOk);
    component
}

fn controller_wrapper(info: &'static DeviceInfo) -> ComWrapper<Controller> {
    ComWrapper::new(Controller { parameters: Parameters::new(info).unwrap(), handler: HandlerLink::new() })
}

fn component() -> Component {
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "utility").unwrap();
    component_of(info)
}

fn block(component: &Component, queues: Vec<(usize, Vec<(i32, f64)>)>, frames: usize) -> (tresult, Vec<f32>) {
    let changes = ComWrapper::new(Changes {
        queues: queues
            .into_iter()
            .map(|(index, points)| {
                ComWrapper::new(Queue { id: component.parameters.id(index).unwrap(), points }).to_com_ptr().unwrap()
            })
            .collect(),
    })
    .to_com_ptr::<IParameterChanges>()
    .unwrap();
    let mut left = vec![0.25; frames];
    let mut right = vec![-0.125; frames];
    let mut pointers = [left.as_mut_ptr(), right.as_mut_ptr()];
    // SAFETY: these ABI structs contain only numeric fields and nullable raw pointers.
    let mut bus: AudioBusBuffers = unsafe { std::mem::zeroed() };
    bus.numChannels = 2;
    bus.silenceFlags = 3;
    bus.__field0.channelBuffers32 = pointers.as_mut_ptr();
    // SAFETY: as above; required nonzero fields and pointers are assigned below.
    let mut data: ProcessData = unsafe { std::mem::zeroed() };
    data.symbolicSampleSize = SymbolicSampleSizes_::kSample32 as int32;
    data.numSamples = frames as i32;
    data.numInputs = 1;
    data.numOutputs = 1;
    data.inputs = &mut bus;
    data.outputs = &mut bus;
    data.inputParameterChanges = changes.as_ptr();
    // SAFETY: buses, queue COM objects and channel storage outlive the synchronous call.
    let result = unsafe { component.process(&mut data) };
    if result == kResultOk && frames > 0 {
        assert_eq!(bus.silenceFlags, 0);
    }
    (result, left.into_iter().zip(right).flat_map(|(l, r)| [l, r]).collect())
}

fn ramp_render(partitions: &[usize]) -> Vec<f32> {
    let component = component();
    let gain = &component.parameters.info.params[0];
    // Publish after setup: the implicit -1 start must use this accepted state.
    component.parameters.restore(&[(&gain.id, gain.from_normalized(0.2))]).unwrap();
    let mut position = 0;
    let mut rendered = Vec::new();
    for &frames in partitions {
        position += frames;
        let end = 0.2 + 0.6 * position as f64 / 256.0;
        let (result, audio) = block(&component, vec![(0, vec![(frames as i32 - 1, end)])], frames);
        assert_eq!(result, kResultOk);
        rendered.extend(audio);
    }
    rendered
}

#[test]
fn normalized_ramps_match_stock_and_do_not_depend_on_host_block_partition() {
    let whole = ramp_render(&[256]);
    for partition in [&[32; 8][..], &[17, 53, 1, 185][..]] {
        let split = ramp_render(partition);
        assert!(whole.iter().zip(split).all(|(a, b)| (a - b).abs() < 1e-6));
    }
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "utility").unwrap();
    let mut stock = suhina_device_registry::create(&info.id, 48_000.0).unwrap();
    stock.set_param(0, info.params[0].from_normalized(0.2));
    stock.reset();
    let mut expected = Vec::new();
    for frame in 0..256 {
        stock.set_param(0, info.params[0].from_normalized(0.2 + 0.6 * (frame + 1) as f64 / 256.0));
        let mut audio = [0.25, -0.125];
        stock.process(&NativeContext::default(), &mut audio);
        expected.extend(audio);
    }
    assert_eq!(whole, expected, "interpolate normalized values before the nonlinear gain conversion");
}

struct Handler {
    flags: Arc<AtomicI32>,
}

impl Class for Handler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn performEdit(&self, _id: ParamID, _value: ParamValue) -> tresult {
        kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        self.flags.fetch_or(flags, Ordering::Relaxed);
        kResultOk
    }
}

struct Proxy {
    target: ComPtr<IConnectionPoint>,
}
impl Class for Proxy {
    type Interfaces = (IConnectionPoint,);
}
impl IConnectionPointTrait for Proxy {
    unsafe fn connect(&self, _other: *mut IConnectionPoint) -> tresult {
        kResultOk
    }
    unsafe fn disconnect(&self, _other: *mut IConnectionPoint) -> tresult {
        kResultOk
    }
    unsafe fn notify(&self, message: *mut IMessage) -> tresult {
        // SAFETY: the host forwards a live message to the live target connection point.
        unsafe { self.target.notify(message) }
    }
}

#[test]
fn a_proxied_connection_point_delivers_the_latency_change_to_the_controller() {
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "bus-compressor").unwrap();
    let component = component_of(info);
    let controller = controller_wrapper(info);
    let target = controller.as_com_ref::<IConnectionPoint>().unwrap().to_com_ptr();
    let proxy = ComWrapper::new(Proxy { target });
    let proxy_connection = proxy.as_com_ref::<IConnectionPoint>().unwrap().as_ptr();
    // SAFETY: the proxy is live for this call and forwards to the controller.
    assert_eq!(unsafe { IConnectionPointTrait::connect(&component, proxy_connection) }, kResultOk);
    let flags = Arc::new(AtomicI32::new(0));
    let handler = ComWrapper::new(Handler { flags: Arc::clone(&flags) }).to_com_ptr::<IComponentHandler>().unwrap();
    // SAFETY: handler is a live host handler for the controller call.
    assert_eq!(unsafe { IEditControllerTrait::setComponentHandler(&*controller, handler.as_ptr()) }, kResultOk);
    let index = info.param_index("oversample").unwrap();
    let (result, _) = block(&component, vec![(index, vec![(0, 1.0)])], 16);
    assert_eq!(result, kResultOk);
    assert_ne!(flags.load(Ordering::Relaxed) & RestartFlags_::kLatencyChanged as int32, 0);
}

#[test]
fn a_latency_changing_parameter_updates_reported_latency_and_notifies_the_host() {
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "bus-compressor").unwrap();
    let component = component_of(info);
    let controller = controller_wrapper(info).to_com_ptr::<IEditController>().unwrap();
    let connection = controller.cast::<IConnectionPoint>().unwrap();
    // SAFETY: the controller is live for this call.
    assert_eq!(unsafe { IConnectionPointTrait::connect(&component, connection.as_ptr()) }, kResultOk);
    let flags = Arc::new(AtomicI32::new(0));
    let handler = ComWrapper::new(Handler { flags: Arc::clone(&flags) }).to_com_ptr::<IComponentHandler>().unwrap();
    // SAFETY: handler is a live host handler for the controller's lifetime.
    assert_eq!(unsafe { controller.setComponentHandler(handler.as_ptr()) }, kResultOk);
    let index = info.param_index("oversample").unwrap();
    // SAFETY: ParameterInfo is plain C data whose zero value is valid storage for this call.
    let mut parameter_info: ParameterInfo = unsafe { std::mem::zeroed() };
    // SAFETY: controller is live and parameter_info is writable.
    assert_eq!(unsafe { controller.getParameterInfo(index as i32, &mut parameter_info) }, kResultOk);
    assert_eq!(parameter_info.flags & ParameterInfo_::ParameterFlags_::kCanAutomate as int32, 0);
    let threshold = info.param_index("threshold").unwrap();
    // SAFETY: controller is live and parameter_info is writable.
    assert_eq!(unsafe { controller.getParameterInfo(threshold as i32, &mut parameter_info) }, kResultOk);
    assert_ne!(parameter_info.flags & ParameterInfo_::ParameterFlags_::kCanAutomate as int32, 0);
    // SAFETY: component is a live COM object and this call only returns a number.
    assert_eq!(unsafe { component.getLatencySamples() }, 0);
    let (result, _) = block(&component, vec![(index, vec![(0, 1.0)])], 16);
    assert_eq!(result, kResultOk);
    // SAFETY: component is a live COM object and this call only returns a number.
    assert_eq!(unsafe { component.getLatencySamples() }, 31);
    assert_ne!(flags.load(Ordering::Relaxed) & RestartFlags_::kLatencyChanged as int32, 0);
}

#[test]
fn queues_hold_after_last_point_and_discrete_parameters_change_only_at_the_point() {
    let component = component();
    let (result, audio) = block(&component, vec![(0, vec![(0, 0.3), (7, 0.7)]), (11, vec![(12, 1.0)])], 32);
    assert_eq!(result, kResultOk);
    let info = component.parameters.info;
    let mut stock = suhina_device_registry::create(&info.id, 48_000.0).unwrap();
    stock.reset();
    let mut expected = Vec::new();
    for frame in 0..32 {
        let normalized = if frame <= 7 { 0.3 + 0.4 * frame as f64 / 7.0 } else { 0.7 };
        stock.set_param(0, info.params[0].from_normalized(normalized));
        if frame == 12 {
            stock.set_param(11, 1.0);
        }
        let mut sample = [0.25, -0.125];
        stock.process(&NativeContext::default(), &mut sample);
        expected.extend(sample);
    }
    assert!(audio.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-6));
}

#[test]
fn malformed_queues_do_not_partially_apply_state_or_parameters() {
    for bad in [
        vec![(0, 0.8), (32, 0.5)],
        vec![(0, 0.8), (1, f64::NAN)],
        vec![(2, 0.8), (1, 0.5)],
        vec![(0, 1.01)],
        vec![(-1, 0.5)],
    ] {
        let component = component();
        let before = state::save(&component.parameters);
        let (result, output) = block(&component, vec![(0, bad)], 32);
        assert_eq!(result, kInvalidArgument);
        assert!(output.iter().all(|sample| *sample == 0.0));
        assert_eq!(state::save(&component.parameters), before);
    }
    let component = component();
    let before = state::save(&component.parameters);
    assert_eq!(block(&component, vec![(0, vec![(0, 0.5)]), (1, vec![(1, 0.6)])], 0).0, kInvalidArgument);
    assert_eq!(state::save(&component.parameters), before);
}

fn controller_for(info: &'static DeviceInfo) -> ComPtr<IEditController> {
    controller_wrapper(info).to_com_ptr::<IEditController>().unwrap()
}

fn wide_text(text: &str) -> [TChar; 128] {
    let mut out = [0; 128];
    for (slot, unit) in out.iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
    }
    out
}

/// The actual VST3 controller keeps bowed-string plain values and normalized conversions in the
/// old host domain at every legacy step, including the collapsed alias positions.
#[test]
fn bowed_string_controller_keeps_legacy_plain_and_normalized_values() {
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "violin").unwrap();
    let controller = controller_for(info);
    for (name, max, steps) in [("articulation", 5.0, 5), ("harmonic", 6.0, 6)] {
        let index = info.param_index(name).unwrap();
        let id = super::super::parameter_id(&info.params[index].id);
        // SAFETY: ParameterInfo is plain C data whose zero value is valid storage for this call.
        let mut parameter_info: ParameterInfo = unsafe { std::mem::zeroed() };
        // SAFETY: controller is a live COM object and parameter_info is a writable local output.
        assert_eq!(unsafe { controller.getParameterInfo(index as i32, &mut parameter_info) }, kResultOk);
        assert_eq!(parameter_info.stepCount, steps);
        assert_eq!(parameter_info.defaultNormalizedValue, 0.0);
        for old in 0..=steps {
            let plain = f64::from(old);
            let normalized = plain / max;
            // SAFETY: controller is a live COM object and these calls only pass numbers.
            assert_eq!(unsafe { controller.normalizedParamToPlain(id, normalized) }, plain, "{name} plain {old}");
            // SAFETY: controller is a live COM object and these calls only pass numbers.
            assert_eq!(unsafe { controller.plainParamToNormalized(id, plain) }, normalized, "{name} norm {old}");
            // SAFETY: controller is a live COM object and these calls only pass numbers.
            assert_eq!(unsafe { controller.setParamNormalized(id, normalized) }, kResultOk);
            // SAFETY: controller is a live COM object and these calls only pass numbers.
            assert_eq!(unsafe { controller.getParamNormalized(id) }, normalized, "{name} readback {old}");
            let mut output = [0 as TChar; 128];
            // SAFETY: controller is live and output is a writable 128-unit local buffer.
            assert_eq!(unsafe { controller.getParamStringByValue(id, normalized, &mut output) }, kResultOk);
            let end = output.iter().position(|unit| *unit == 0).unwrap_or(output.len());
            let label = String::from_utf16(&output[..end]).unwrap();
            assert_eq!(label, suhina_model::string_legacy_label(&info.id, name, plain).unwrap());
            let mut input = wide_text(&old.to_string());
            let mut value = 0.0;
            // SAFETY: controller is live; input is NUL-terminated and value is writable.
            assert_eq!(unsafe { controller.getParamValueByString(id, input.as_mut_ptr(), &mut value) }, kResultOk);
            assert_eq!(value, normalized, "{name} text {old}");
        }
    }
    // The collapsed aliases keep their exact host position: old Detache is plain 1 of 5, and an
    // old harmonic interval such as Artificial 15th is plain 6 of 6, not the canonical choice.
    let articulation = super::super::parameter_id("articulation");
    // SAFETY: controller is a live COM object and these calls only pass numbers.
    assert_eq!(unsafe { controller.normalizedParamToPlain(articulation, 1.0) }, 5.0);
    // SAFETY: controller is a live COM object and these calls only pass numbers.
    assert_eq!(unsafe { controller.setParamNormalized(articulation, 1.0) }, kResultOk);
    // SAFETY: controller is a live COM object and these calls only pass numbers.
    assert_eq!(unsafe { controller.getParamNormalized(articulation) }, 1.0);
    let mut output = [0 as TChar; 128];
    // SAFETY: controller is live and output is a writable 128-unit local buffer.
    assert_eq!(unsafe { controller.getParamStringByValue(articulation, 1.0, &mut output) }, kResultOk);
    let end = output.iter().position(|unit| *unit == 0).unwrap_or(output.len());
    assert_eq!(String::from_utf16(&output[..end]).unwrap(), "Retake");
    let harmonic = super::super::parameter_id("harmonic");
    // SAFETY: controller is a live COM object and this call only passes a number.
    assert_eq!(unsafe { controller.setParamNormalized(harmonic, 1.0) }, kResultOk);
    // SAFETY: controller is a live COM object and this call only asks for a number.
    assert_eq!(unsafe { controller.getParamNormalized(harmonic) }, 1.0);
    let mut input = wide_text("6");
    let mut value = 0.0;
    // SAFETY: controller is live; input is NUL-terminated and value is writable.
    assert_eq!(unsafe { controller.getParamValueByString(harmonic, input.as_mut_ptr(), &mut value) }, kResultOk);
    assert_eq!(value, 1.0);
}
