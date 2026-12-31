// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_api::{DeviceInfo, Role};

#[test]
fn pending_state_is_immediately_visible_and_applied_before_automation() {
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "utility").unwrap();
    let parameters = Parameters::new(info).unwrap();
    let id = parameters.id(0).unwrap();
    let mut processor = Processor::new(&parameters, 48_000.0, 16).unwrap();
    parameters.restore(&[(&info.params[0].id, 0.5)]).unwrap();
    assert_eq!(parameters.value(0), Some(0.5));
    let saved = state::save(&parameters);
    let copy = Parameters::new(info).unwrap();
    state::load(&copy, &saved).unwrap();
    assert_eq!(copy.value(0), Some(0.5));
    processor
        .process(
            &parameters,
            ProcessContext::default(),
            &mut [0.0; 32],
            None,
            &[Event { frame: 0, kind: EventKind::Parameter { id, value: 0.7 } }],
        )
        .unwrap();
    assert_eq!(processor.device.param(0), Some(0.7));
    drop(processor);
    let resumed = Processor::new(&parameters, 48_000.0, 16).unwrap();
    assert_eq!(resumed.device.param(0), Some(0.7), "reactivation must not replay already-consumed state");
}

#[test]
fn control_flush_after_load_before_activation_wins_over_pending_state() {
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "utility").unwrap();
    let parameters = Parameters::new(info).unwrap();
    parameters.restore(&[(&info.params[0].id, 0.5)]).unwrap();
    parameters.control_set(parameters.id(0).unwrap(), 0.7);
    assert_eq!(parameters.value(0), Some(0.7));
    let processor = Processor::new(&parameters, 48_000.0, 16).unwrap();
    assert_eq!(processor.device.param(0), Some(0.7));
}

#[test]
fn incomplete_publication_defers_without_waiting_or_applying_partial_values() {
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "utility").unwrap();
    let parameters = Parameters::new(info).unwrap();
    let mut processor = Processor::new(&parameters, 48_000.0, 16).unwrap();
    let before = processor.device.param(0);
    // Deterministically stop the single control writer midway through publication.
    parameters.revision.store(1, Ordering::SeqCst);
    parameters.pending[0].store(0.5f64.to_bits(), Ordering::SeqCst);
    processor.sync_parameters(&parameters);
    assert_eq!(processor.device.param(0), before);
    assert_eq!(parameters.applied.load(Ordering::SeqCst), 0);
    parameters.revision.store(2, Ordering::SeqCst);
    processor.sync_parameters(&parameters);
    assert_eq!(processor.device.param(0), Some(0.5));
    assert_eq!(parameters.applied.load(Ordering::SeqCst), 2);
}

#[test]
fn a_latency_changing_parameter_updates_the_adapter_latency() {
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "bus-compressor").unwrap();
    let oversample = info.param_index("oversample").unwrap();
    assert!(!info.params[oversample].automatable);
    let parameters = Parameters::new(info).unwrap();
    let id = parameters.id(oversample).unwrap();
    let mut processor = Processor::new(&parameters, 48_000.0, 32).unwrap();
    assert_eq!(processor.latency(), 0);
    processor
        .process(
            &parameters,
            ProcessContext::default(),
            &mut [0.0; 32],
            None,
            &[Event { frame: 0, kind: EventKind::Parameter { id, value: 1.0 } }],
        )
        .unwrap();
    assert_eq!(processor.latency(), 31);
    drop(processor);
    assert_eq!(Processor::new(&parameters, 48_000.0, 32).unwrap().latency(), 31);
}

#[test]
fn every_registry_device_has_collision_free_stable_parameter_ids() {
    for info in suhina_device_registry::DEVICES {
        let parameters = Parameters::new(info).unwrap();
        for (index, parameter) in info.params.iter().enumerate() {
            assert_eq!(parameters.index(parameter_id(&parameter.id)), Some(index), "{}", info.id);
        }
    }
}

#[test]
fn native_and_adapter_render_identically_for_every_audio_device() {
    let context = ProcessContext { tempo: 137.0, beat: 4.0, playing: true };
    for info in suhina_device_registry::DEVICES {
        if info.role == Role::MidiEffect {
            continue;
        }
        let parameters = Parameters::new(info).unwrap();
        let mut adapter = Processor::new(&parameters, 48_000.0, 256).unwrap();
        let mut stock = suhina_device_registry::create(&info.id, 48_000.0).unwrap();
        stock.reset();
        let note = NoteEvent::On { key: 60, velocity: 0.8 };
        let mut actual: Vec<f32> = (0..512).map(|i| (i as f32 * 0.17).sin() * 0.2).collect();
        let mut expected = actual.clone();
        stock.set_context(&context);
        stock.process(&context, &mut expected[..74]);
        let at_note = ProcessContext { beat: context.beat + 37.0 * context.tempo / (60.0 * 48_000.0), ..context };
        stock.set_context(&at_note);
        stock.event(note);
        stock.process(&at_note, &mut expected[74..]);
        adapter
            .process(&parameters, context, &mut actual, None, &[Event { frame: 37, kind: EventKind::Note(note) }])
            .unwrap();
        assert_eq!(actual, expected, "{}", info.id);
    }
}

#[test]
fn automation_and_key_input_follow_stock_sample_boundaries() {
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "compressor").unwrap();
    let parameters = Parameters::new(info).unwrap();
    let mut adapter = Processor::new(&parameters, 48_000.0, 128).unwrap();
    let mut stock = suhina_device_registry::create(&info.id, 48_000.0).unwrap();
    stock.reset();
    let index = 0;
    let value = info.params[index].max;
    let mut actual = vec![0.3; 256];
    let mut expected = actual.clone();
    let key = vec![0.9; 256];
    let context = ProcessContext::default();
    stock.process_keyed(&context, &key[..34], &mut expected[..34]);
    stock.set_param(index, value);
    stock.process_keyed(&context, &key[34..], &mut expected[34..]);
    adapter
        .process(
            &parameters,
            context,
            &mut actual,
            Some(&key),
            &[Event { frame: 17, kind: EventKind::Parameter { id: parameters.id(index).unwrap(), value } }],
        )
        .unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn malformed_blocks_and_unsorted_events_never_change_parameters() {
    let info = suhina_device_registry::DEVICES[0];
    let parameters = Parameters::new(info).unwrap();
    let mut adapter = Processor::new(&parameters, 48_000.0, 16).unwrap();
    let before = state::save(&parameters);
    let event =
        Event { frame: 8, kind: EventKind::Parameter { id: parameters.id(0).unwrap(), value: info.params[0].max } };
    assert_eq!(
        adapter.process(&parameters, ProcessContext::default(), &mut [0.0; 33], None, &[]),
        Err(ExportError::InvalidBlock)
    );
    assert_eq!(
        adapter.process(
            &parameters,
            ProcessContext::default(),
            &mut [0.0; 32],
            None,
            &[event, Event { frame: 7, ..event }]
        ),
        Err(ExportError::InvalidEvents)
    );
    assert_eq!(before, state::save(&parameters));
    assert!(Processor::new(&parameters, f64::NAN, 16).is_err());
    assert!(Processor::new(&parameters, 48_000.0, usize::MAX).is_err());
}

#[test]
fn state_round_trips_all_parameters_and_rejects_partial_invalid_input_atomically() {
    for info in suhina_device_registry::DEVICES {
        let source = Parameters::new(info).unwrap();
        for (index, parameter) in info.params.iter().enumerate() {
            source.set(source.id(index).unwrap(), parameter.max);
        }
        let bytes = state::save(&source);
        let destination = Parameters::new(info).unwrap();
        state::load(&destination, &bytes).unwrap();
        assert_eq!(state::save(&destination), bytes);
        for length in [0, 5, 8, bytes.len().saturating_sub(1)] {
            assert!(state::load(&destination, &bytes[..length]).is_err());
            assert_eq!(state::save(&destination), bytes);
        }
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(state::load(&destination, &extra).is_err());
        assert_eq!(state::save(&destination), bytes);
        let mut non_finite = bytes.clone();
        let end = non_finite.len();
        non_finite[end - 8..].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(state::load(&destination, &non_finite).is_err());
        assert_eq!(state::save(&destination), bytes);
    }
}

/// Exported bowed-string devices keep the old host-facing ranges, exact host values (including
/// collapsed aliases) and version 1 state values, which stay readable by older binaries.
#[test]
fn bowed_string_legacy_host_mapping_and_state_are_preserved() {
    let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "violin").unwrap();
    let articulation_index = info.param_index("articulation").unwrap();
    let harmonic_index = info.param_index("harmonic").unwrap();
    let (articulation, harmonic) = (&info.params[articulation_index], &info.params[harmonic_index]);
    assert_eq!(host_bounds(&info.id, articulation), (0.0, 5.0));
    assert_eq!(host_steps(&info.id, articulation), 5);
    assert_eq!(host_bounds(&info.id, harmonic), (0.0, 6.0));
    assert_eq!(host_steps(&info.id, harmonic), 6);
    assert_eq!(host_plain_from_normalized(&info.id, articulation, 0.4), 2.0);
    assert_eq!(host_normalized_from_plain(&info.id, articulation, 2.0), 0.4);
    let parameters = Parameters::new(info).unwrap();
    let articulation_id = parameters.id(articulation_index).unwrap();
    parameters.set_host(articulation_id, 2.0);
    assert_eq!(parameters.value(articulation_index), Some(1.0), "old Martele maps to Martele");
    assert_eq!(parameters.host_value(articulation_index), Some(2.0), "host reads back Martele");
    assert_eq!(host_plain_from_device(&info.id, articulation, 1.0), 2.0);
    assert_eq!(device_from_host_normalized(&info.id, articulation, 0.6), 2.0, "old Spiccato");
    assert_eq!(device_from_host_normalized(&info.id, articulation, 1.0), 0.0, "old Retake maps to Arco");
    assert_eq!(device_from_host_normalized(&info.id, harmonic, 1.0), 1.0, "any old harmonic interval is on");
    assert_eq!(device_from_host_normalized(&info.id, harmonic, 0.0), 0.0, "old Off is off");
    // Every legacy step keeps its compact device value, its host-facing value and the normalized
    // conversion in both directions.
    for old in 0..=5 {
        let plain = f64::from(old);
        let loaded = Parameters::new(info).unwrap();
        state::load(&loaded, &v1_state(info, &[("articulation", plain)])).unwrap();
        assert_eq!(
            loaded.value(articulation_index),
            suhina_model::string_legacy_value(&info.id, "articulation", plain)
        );
        assert_eq!(loaded.host_value(articulation_index), Some(plain), "articulation host value {old}");
        assert_eq!(
            host_plain_from_normalized(
                &info.id,
                articulation,
                host_normalized_from_plain(&info.id, articulation, plain)
            ),
            plain
        );
        let saved = state::save(&loaded);
        assert_eq!(&saved[..6], b"SHDV\x01\x00");
        let again = Parameters::new(info).unwrap();
        state::load(&again, &saved).unwrap();
        assert_eq!(again.value(articulation_index), loaded.value(articulation_index));
        assert_eq!(again.host_value(articulation_index), Some(plain));
    }
    for old in 0..=6 {
        let plain = f64::from(old);
        let loaded = Parameters::new(info).unwrap();
        state::load(&loaded, &v1_state(info, &[("harmonic", plain)])).unwrap();
        assert_eq!(loaded.value(harmonic_index), suhina_model::string_legacy_value(&info.id, "harmonic", plain));
        assert_eq!(loaded.host_value(harmonic_index), Some(plain), "harmonic host value {old}");
        assert_eq!(
            host_plain_from_normalized(&info.id, harmonic, host_normalized_from_plain(&info.id, harmonic, plain)),
            plain
        );
        let saved = state::save(&loaded);
        assert_eq!(&saved[..6], b"SHDV\x01\x00");
        let again = Parameters::new(info).unwrap();
        state::load(&again, &saved).unwrap();
        assert_eq!(again.value(harmonic_index), loaded.value(harmonic_index));
        assert_eq!(again.host_value(harmonic_index), Some(plain));
    }
    // A state saved with the old values stays readable by the old binary byte for byte: its
    // articulation is 4 (Tremolo) and its harmonic is 6 (Artificial 15th).
    let bytes = v1_state(info, &[("articulation", 4.0), ("harmonic", 6.0)]);
    let loaded = Parameters::new(info).unwrap();
    state::load(&loaded, &bytes).unwrap();
    assert_eq!(loaded.value(articulation_index), Some(3.0), "old Tremolo");
    assert_eq!(loaded.value(harmonic_index), Some(1.0), "old Artificial 15th is on");
    assert_eq!(loaded.host_value(articulation_index), Some(4.0));
    assert_eq!(loaded.host_value(harmonic_index), Some(6.0));
    let saved = state::save(&loaded);
    assert_eq!(&saved[..6], b"SHDV\x01\x00");
    let reloaded = Parameters::new(info).unwrap();
    state::load(&reloaded, &saved).unwrap();
    assert_eq!(reloaded.value(articulation_index), Some(3.0));
    assert_eq!(reloaded.value(harmonic_index), Some(1.0));
    assert_eq!(reloaded.host_value(articulation_index), Some(4.0));
    assert_eq!(reloaded.host_value(harmonic_index), Some(6.0));
    // Compact values set through the device API save as the old choices an older binary reads.
    let fresh = Parameters::new(info).unwrap();
    fresh.set(articulation_id, 2.0);
    let fresh_harmonic = fresh.id(harmonic_index).unwrap();
    fresh.set(fresh_harmonic, 1.0);
    let saved = state::save(&fresh);
    let reader = Parameters::new(info).unwrap();
    state::load(&reader, &saved).unwrap();
    assert_eq!(reader.host_value(articulation_index), Some(3.0), "Spiccato saves as old Spiccato");
    assert_eq!(reader.host_value(harmonic_index), Some(1.0), "Harmonic on saves as old Natural Octave");
    assert_eq!(reader.value(articulation_index), Some(2.0));
}

fn v1_state(info: &DeviceInfo, values: &[(&str, f64)]) -> Vec<u8> {
    let mut bytes = b"SHDV\x01\x00".to_vec();
    bytes.extend_from_slice(&(info.id.len() as u16).to_le_bytes());
    bytes.extend_from_slice(info.id.as_bytes());
    bytes.extend_from_slice(&(values.len() as u32).to_le_bytes());
    for (id, value) in values {
        bytes.extend_from_slice(&(id.len() as u16).to_le_bytes());
        bytes.extend_from_slice(id.as_bytes());
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn exported_device_process_restores_the_host_floating_point_mode() {
    #[inline(never)]
    fn halved_smallest() -> f32 {
        let value = std::hint::black_box(f32::MIN_POSITIVE) * std::hint::black_box(0.5);
        std::hint::black_box(value)
    }
    let seen = std::thread::spawn(|| {
        suhina_ipc::denormals::clear();
        let info = suhina_device_registry::DEVICES.iter().find(|info| info.id == "violin").unwrap();
        let parameters = Parameters::new(info).unwrap();
        let mut processor = Processor::new(&parameters, 48_000.0, 64).unwrap();
        let mut audio = [0.0f32; 128];
        processor.process(&parameters, ProcessContext::default(), &mut audio, None, &[]).unwrap();
        halved_smallest()
    });
    let restored = seen.join().expect("thread");
    assert!(
        restored > 0.0 && restored < f32::MIN_POSITIVE,
        "exported device left the host thread flushing subnormals: {restored:e}"
    );
}
