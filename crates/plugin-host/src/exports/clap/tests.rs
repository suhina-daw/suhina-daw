// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{ExportEntry, Parameters, state};
use clack_extensions::latency::PluginLatency;
use clack_extensions::params::{
    HostParams, HostParamsImplMainThread, HostParamsImplShared, ParamClearFlags, ParamInfoBuffer, ParamRescanFlags,
    PluginParams,
};
use clack_extensions::state::PluginState;
use clack_host::events::event_types::ParamValueEvent;
use clack_host::prelude::*;
use clack_host::utils::ClapId;
use std::cell::Cell;
use std::ffi::CString;
use std::rc::Rc;

struct Host;
struct Shared;
struct Editor {
    notifications: Cell<usize>,
    flags: Cell<ParamRescanFlags>,
    cached_value: Cell<f64>,
}
struct Main(Rc<Editor>);
impl HostHandlers for Host {
    type Shared<'a> = Shared;
    type MainThread<'a> = Main;
    type AudioProcessor<'a> = ();
    fn declare_extensions(builder: &mut HostExtensions<Self>, _shared: &Shared) {
        builder.register::<HostParams>();
    }
}
impl SharedHandler<'_> for Shared {
    fn request_restart(&self) {}
    fn request_process(&self) {}
    fn request_callback(&self) {}
}
impl HostParamsImplShared for Shared {
    fn request_flush(&self) {}
}
impl MainThreadHandler<'_> for Main {}
impl HostParamsImplMainThread for Main {
    fn rescan(&self, flags: ParamRescanFlags) {
        self.0.notifications.set(self.0.notifications.get() + 1);
        self.0.flags.set(flags);
    }
    fn clear(&self, _id: ClapId, _flags: ParamClearFlags) {}
}

#[test]
fn successful_state_load_invalidates_cached_editor_values_but_rejected_state_does_not() {
    let editor = Rc::new(Editor {
        notifications: Cell::new(0),
        flags: Cell::new(ParamRescanFlags::empty()),
        cached_value: Cell::new(0.0),
    });
    let entry = PluginEntry::load_from_clack::<ExportEntry>(c"/native-state-test.clap").unwrap();
    let host = HostInfo::new("Suhina test host", "Suhina", "", "1").unwrap();
    let mut plugin = PluginInstance::<Host>::new(
        |_| Shared,
        |_| Main(Rc::clone(&editor)),
        &entry,
        c"org.suhina.device.utility",
        &host,
    )
    .unwrap();
    let handle = plugin.plugin_handle();
    let params = handle.get_extension::<PluginParams>().unwrap();
    let state_extension = handle.get_extension::<PluginState>().unwrap();
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "utility").unwrap();
    let parameters = Parameters::new(info).unwrap();
    let id = ClapId::new(parameters.id(0).unwrap());
    editor.cached_value.set(params.get_value(&handle, id).unwrap());
    parameters.control_set(id.get(), -12.0);
    let saved = state::save(&parameters);
    state_extension.load(&handle, &mut saved.as_slice()).unwrap();
    assert_eq!(editor.notifications.get(), 1);
    assert_eq!(editor.flags.get(), ParamRescanFlags::VALUES);
    assert_ne!(editor.cached_value.get(), -12.0, "the fixture caches values until the host handles rescan");
    if editor.flags.replace(ParamRescanFlags::empty()).contains(ParamRescanFlags::VALUES) {
        editor.cached_value.set(params.get_value(&handle, id).unwrap());
    }
    assert_eq!(editor.cached_value.get(), -12.0);
    let mut round_trip = Vec::new();
    state_extension.save(&handle, &mut round_trip).unwrap();
    assert_eq!(round_trip, saved, "no audio processing is needed to expose accepted state");
    assert!(state_extension.load(&handle, &mut &saved[..saved.len() - 1]).is_err());
    assert_eq!(editor.notifications.get(), 1);
    assert!(editor.flags.get().is_empty());
    assert_eq!(params.get_value(&handle, id), Some(editor.cached_value.get()));
}

#[test]
fn loading_state_with_oversampling_updates_reported_latency_and_marks_oversampling_unautomatable() {
    let editor = Rc::new(Editor {
        notifications: Cell::new(0),
        flags: Cell::new(ParamRescanFlags::empty()),
        cached_value: Cell::new(0.0),
    });
    let entry = PluginEntry::load_from_clack::<ExportEntry>(c"/native-latency-test.clap").unwrap();
    let host = HostInfo::new("Suhina test host", "Suhina", "", "1").unwrap();
    let mut plugin = PluginInstance::<Host>::new(
        |_| Shared,
        |_| Main(Rc::clone(&editor)),
        &entry,
        c"org.suhina.device.bus-compressor",
        &host,
    )
    .unwrap();
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "bus-compressor").unwrap();
    let index = info.param_index("oversample").unwrap();
    let parameters = Parameters::new(info).unwrap();
    let id = ClapId::new(parameters.id(index).unwrap());
    let handle = plugin.plugin_handle();
    let params = handle.get_extension::<PluginParams>().unwrap();
    let mut buffer = ParamInfoBuffer::new();
    let parameter_info = params.get_info(&handle, index as u32, &mut buffer).unwrap();
    assert!(!parameter_info.flags.contains(clack_extensions::params::ParamInfoFlags::IS_AUTOMATABLE));
    let latency = handle.get_extension::<PluginLatency>().unwrap();
    assert_eq!(latency.get(&handle), 0);
    parameters.set(id.get(), 1.0);
    let saved = state::save(&parameters);
    let state_extension = handle.get_extension::<PluginState>().unwrap();
    state_extension.load(&handle, &mut saved.as_slice()).unwrap();
    assert_eq!(latency.get(&handle), 31);
}

/// The actual CLAP adapter keeps the bowed-string articulation and harmonic host values in the
/// old plain ranges, reads every old choice back as set, displays the old choice names and
/// converts text in that same domain.
#[test]
fn bowed_string_parameters_keep_the_old_host_plain_values() {
    let editor = Rc::new(Editor {
        notifications: Cell::new(0),
        flags: Cell::new(ParamRescanFlags::empty()),
        cached_value: Cell::new(0.0),
    });
    let entry = PluginEntry::load_from_clack::<ExportEntry>(c"/native-string-test.clap").unwrap();
    let host = HostInfo::new("Suhina test host", "Suhina", "", "1").unwrap();
    let mut plugin = PluginInstance::<Host>::new(
        |_| Shared,
        |_| Main(Rc::clone(&editor)),
        &entry,
        c"org.suhina.device.violin",
        &host,
    )
    .unwrap();
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "violin").unwrap();
    let parameters = Parameters::new(info).unwrap();
    let articulation_index = info.param_index("articulation").unwrap();
    let harmonic_index = info.param_index("harmonic").unwrap();
    let articulation_id = ClapId::new(parameters.id(articulation_index).unwrap());
    let harmonic_id = ClapId::new(parameters.id(harmonic_index).unwrap());
    let params = plugin.plugin_handle().get_extension::<PluginParams>().unwrap();
    let handle = plugin.plugin_handle();
    let mut buffer = ParamInfoBuffer::new();
    let articulation_info = params.get_info(&handle, articulation_index as u32, &mut buffer).unwrap();
    assert_eq!((articulation_info.min_value, articulation_info.max_value), (0.0, 5.0));
    assert_eq!(articulation_info.default_value, 0.0);
    let mut buffer = ParamInfoBuffer::new();
    let harmonic_info = params.get_info(&handle, harmonic_index as u32, &mut buffer).unwrap();
    assert_eq!((harmonic_info.min_value, harmonic_info.max_value), (0.0, 6.0));
    assert_eq!(harmonic_info.default_value, 0.0);
    for old in 0..=5 {
        let plain = f64::from(old);
        let text = CString::new(old.to_string()).unwrap();
        let handle = plugin.plugin_handle();
        assert_eq!(params.text_to_value(&handle, articulation_id, &text), Some(plain));
        let mut input = EventBuffer::new();
        input.push(&ParamValueEvent::new(0, articulation_id, Pckn::match_all(), plain));
        let input = InputEvents::from_buffer(&input);
        let mut output = EventBuffer::new();
        let mut output = OutputEvents::from_buffer(&mut output);
        let mut inactive = plugin.inactive_plugin_handle().unwrap();
        params.flush(&mut inactive, &input, &mut output);
        let handle = plugin.plugin_handle();
        assert_eq!(params.get_value(&handle, articulation_id), Some(plain), "articulation plain {old}");
        let mut shown = [0u8; 64];
        let label = params.value_to_text(&handle, articulation_id, plain, &mut shown).unwrap();
        let label = std::str::from_utf8(label.split(|b| *b == 0).next().unwrap_or_default()).unwrap();
        assert_eq!(label, suhina_model::string_legacy_label(&info.id, "articulation", plain).unwrap());
    }
    for old in 0..=6 {
        let plain = f64::from(old);
        let mut input = EventBuffer::new();
        input.push(&ParamValueEvent::new(0, harmonic_id, Pckn::match_all(), plain));
        let input = InputEvents::from_buffer(&input);
        let mut output = EventBuffer::new();
        let mut output = OutputEvents::from_buffer(&mut output);
        let mut inactive = plugin.inactive_plugin_handle().unwrap();
        params.flush(&mut inactive, &input, &mut output);
        let handle = plugin.plugin_handle();
        assert_eq!(params.get_value(&handle, harmonic_id), Some(plain), "harmonic plain {old}");
        let mut shown = [0u8; 64];
        let label = params.value_to_text(&handle, harmonic_id, plain, &mut shown).unwrap();
        let label = std::str::from_utf8(label.split(|b| *b == 0).next().unwrap_or_default()).unwrap();
        assert_eq!(label, suhina_model::string_legacy_label(&info.id, "harmonic", plain).unwrap());
    }
}
