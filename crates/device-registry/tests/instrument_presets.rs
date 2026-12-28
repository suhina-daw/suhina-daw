// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The real preset codec preserves a canonical profile and rejects ambiguous resources.
#![allow(clippy::unwrap_used)] // deterministic fixture constructors
use serde_json::{Value, json};
use suhina_device_registry::{
    InstrumentPreset, ModalProfile, PresetModel, PresetSample, PresetSourceScope, preset, write_instrument_preset,
};
use suhina_dsp::modal::profile::ProfileMode;

fn state() -> InstrumentPreset {
    InstrumentPreset {
        profile: Some(
            ModalProfile::new(
                60,
                262.7,
                &[
                    ProfileMode { ratio: 1.0, magnitude: 0.8, decay_seconds: 1.3 },
                    ProfileMode { ratio: 2.756, magnitude: 0.2, decay_seconds: 0.4 },
                ],
            )
            .unwrap(),
        ),
        sample: Some(PresetSample {
            scope: PresetSourceScope::Preset,
            path: "Bell.assets/abc/owner.wav".into(),
            sha256: [17; 32],
            bytes: 1024,
        }),
        model: None,
    }
}

fn document() -> Value {
    serde_json::from_slice(
        &write_instrument_preset("Bell", &[("model_revision", 2.0), ("source", 2.0)], &state()).unwrap(),
    )
    .unwrap()
}

#[test]
fn canonical_profile_and_both_source_scopes_round_trip() {
    for scope in [PresetSourceScope::Preset, PresetSourceScope::Library] {
        let mut state = state();
        state.sample.as_mut().unwrap().scope = scope;
        let encoded = write_instrument_preset("Bell", &[("model_revision", 2.0), ("source", 2.0)], &state).unwrap();
        let read = preset(&encoded, 1).unwrap();
        assert_eq!(read.instrument.as_ref(), Some(&state));
        assert_eq!(read.device, "instrument");
        assert!(read.params.contains(&("source", 2.0)));
        assert_eq!(
            write_instrument_preset(&read.name, &read.params, read.instrument.as_ref().unwrap()).unwrap(),
            encoded
        );
    }
}

#[test]
fn unknown_or_malformed_state_never_turns_into_a_default_instrument() {
    for (pointer, bad) in [
        ("/version", json!(suhina_device_registry::PRESET_VERSION + 1)),
        ("/version", json!(1)),
        ("/params/model_revision", json!(1)),
        ("/params/model_revision", json!(99)),
        ("/instrument", Value::Null),
        ("/instrument/profile", json!([1, 2, 3])),
        ("/instrument/profile/0", json!(256)),
        ("/instrument/profile/9", json!(255)),
        ("/instrument/sample/scope", json!("absolute")),
        ("/instrument/sample/sha256", json!("abc")),
        ("/instrument/sample/sha256", json!("F".repeat(64))),
        ("/instrument/sample/bytes", json!(0)),
        ("/instrument/sample/bytes", json!(128 * 1024 * 1024 + 1)),
        ("/instrument/sample/path", json!("../outside.wav")),
        ("/instrument/sample/path", json!("C:/outside.wav")),
        ("/instrument/sample/path", json!("a\\outside.wav")),
        ("/instrument/sample/path", json!("/outside.wav")),
        ("/instrument/sample/path", json!("a/CON.wav")),
        ("/instrument/sample/path", json!("a/./b.wav")),
    ] {
        let mut value = document();
        *value.pointer_mut(pointer).unwrap() = bad;
        assert!(preset(&serde_json::to_vec(&value).unwrap(), 1).is_err(), "{pointer}: {value}");
    }
    let mut missing = document();
    missing["instrument"].as_object_mut().unwrap().remove("sample");
    assert!(preset(&serde_json::to_vec(&missing).unwrap(), 1).is_err());
    let mut extra = document();
    extra["instrument"]["other"] = json!(null);
    assert!(preset(&serde_json::to_vec(&extra).unwrap(), 1).is_err());
    assert!(preset(&vec![b' '; 65537], 1).is_err());
}

/// A fitted model set at revision 4, kept beside the preset.
fn fitted() -> InstrumentPreset {
    InstrumentPreset {
        profile: None,
        sample: None,
        model: Some(PresetModel { path: "Bell.assets/def/fitted-model.bin".into(), sha256: [34; 32], bytes: 4096 }),
    }
}

#[test]
fn the_default_body_and_a_fitted_model_round_trip_at_their_revisions() {
    // A new Instrument is at revision 3 with neither a profile nor a fitted model; an older
    // one at revision 1.
    let plain = InstrumentPreset { profile: None, sample: None, model: None };
    for revision in [1.0, 3.0] {
        let encoded = write_instrument_preset("Plain", &[("model_revision", revision)], &plain).unwrap();
        assert_eq!(preset(&encoded, 1).unwrap().instrument, Some(plain.clone()));
    }
    assert!(write_instrument_preset("Plain", &[("model_revision", 4.0)], &plain).is_err());
    let encoded = write_instrument_preset("Bell", &[("model_revision", 4.0)], &fitted()).unwrap();
    let read = preset(&encoded, 1).unwrap();
    assert_eq!(read.instrument, Some(fitted()));
    assert_eq!(write_instrument_preset(&read.name, &read.params, read.instrument.as_ref().unwrap()).unwrap(), encoded);
    // A first version-2 preset, written before the model field, has no fitted model.
    let mut old = document();
    old["instrument"].as_object_mut().unwrap().remove("model");
    assert_eq!(preset(&serde_json::to_vec(&old).unwrap(), 1).unwrap().instrument, Some(state()));
}

#[test]
fn a_fitted_model_reference_is_checked_like_a_source() {
    let document = || -> Value {
        serde_json::from_slice(&write_instrument_preset("Bell", &[("model_revision", 4.0)], &fitted()).unwrap())
            .unwrap()
    };
    for (pointer, bad) in [
        ("/params/model_revision", json!(3)),
        ("/params/model_revision", json!(2)),
        ("/instrument/model/sha256", json!("abc")),
        ("/instrument/model/bytes", json!(0)),
        ("/instrument/model/bytes", json!(4 * 1024 * 1024 + 1)),
        ("/instrument/model/path", json!("../fitted-model.bin")),
        ("/instrument/model/path", json!("/fitted-model.bin")),
        ("/instrument/model", json!({"path":"a.bin"})),
    ] {
        let mut value = document();
        *value.pointer_mut(pointer).unwrap() = bad;
        assert!(preset(&serde_json::to_vec(&value).unwrap(), 1).is_err(), "{pointer}: {value}");
    }
    // A profile and a fitted model at once is ambiguous.
    let mut both = fitted();
    both.profile = state().profile;
    assert!(write_instrument_preset("Bell", &[("model_revision", 4.0)], &both).is_err());
    assert!(write_instrument_preset("Bell", &[("model_revision", 2.0)], &both).is_err());
}

#[test]
fn plain_parameters_and_nam_files_carry_no_instrument_state() {
    for (device, file) in [("instrument", None), ("nam-amp-modeler", Some("Models/own.nam"))] {
        let encoded = suhina_device_registry::write_preset_file(device, "Own", file, &[]).unwrap();
        let value = serde_json::from_slice::<Value>(&encoded).unwrap();
        assert_eq!(value["version"], suhina_device_registry::PRESET_VERSION);
        assert!(value.get("instrument").is_none());
        let read = preset(&encoded, 1).unwrap();
        assert!(read.instrument.is_none());
        assert_eq!(read.file.as_deref(), file);
    }
}
