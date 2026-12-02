// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Each built-in device written as its Live device and read back gives the values it had.

use super::*;
use suhina_model::DeviceKind;

/// `device` written as its Live element, then read by the importer: its id and values.
fn round_trip(device: &Device, info: crate::write_sampler::SampleInfo) -> (Vec<DeviceParam>, Vec<String>, Vec<String>) {
    let DeviceKind::Builtin(id) = &device.kind else { panic!("not built in") };
    let element = live_device(id).unwrap();
    let mut x = Xml::new();
    x.open(element, &[]);
    let mut notes = Vec::new();
    let rest = write_builtin(&mut x, device, id, info, &mut notes);
    x.close(element);
    let xml = x.into_string();
    let doc = roxmltree::Document::parse(&xml).unwrap_or_else(|e| panic!("{e}\n{xml}"));
    let mut warnings = Vec::new();
    let params = if id == "sampler" {
        crate::devices::sampler(doc.root_element(), &mut |w| warnings.push(w)).unwrap().params
    } else {
        let (read, _, params) = crate::devices::builtin(doc.root_element(), &mut |w| warnings.push(w)).unwrap();
        assert_eq!(read, id);
        params
    };
    assert!(warnings.is_empty(), "{id}: {warnings:?}");
    (params, rest, notes)
}

fn device(id: &str, params: Vec<DeviceParam>) -> Device {
    let mut device = Device::new(id, DeviceKind::Builtin(id.into()));
    device.params = params;
    device
}

/// A value each kind of stored field reads back exactly or nearly so.
fn sample_value(store: Store) -> f64 {
    match store {
        Flag | NotFlag => 1.0,
        Store::Gain { .. } => -6.0,
        Times(_) => 0.25,
        Plus(_) => 0.5,
        Minus(_) => 2.0,
        Same | Step => 1.0,
    }
}

fn assert_same(id: &str, wrote: &[DeviceParam], read: &[DeviceParam]) {
    for param in wrote {
        let back = read.iter().find(|p| p.id == param.id).unwrap_or_else(|| panic!("{id}: {} not read back", param.id));
        assert!(
            (back.value - param.value).abs() < 1e-9,
            "{id}: {} wrote {} read {}",
            param.id,
            param.value,
            back.value
        );
    }
}

#[test]
fn every_mapped_value_reads_back() {
    let tables: [(&str, &[Field]); 6] = [
        ("reverb", REVERB),
        ("delay", DELAY),
        ("saturator", SATURATOR),
        ("dj-eq", DJ_EQ),
        ("pitch", PITCH),
        ("multiband", MULTIBAND),
    ];
    for (id, table) in tables {
        let mut params: Vec<DeviceParam> =
            table.iter().map(|f| DeviceParam::new(f.ours, sample_value(f.store))).collect();
        if id == "multiband" {
            for band in ["low", "mid", "high"] {
                for (field, _, store, _) in MULTIBAND_BAND {
                    params.push(DeviceParam::new(format!("{band}{field}"), sample_value(*store)));
                }
            }
        }
        let (read, rest, notes) = round_trip(&device(id, params.clone()), None);
        assert!(rest.is_empty() && notes.is_empty(), "{id}: {rest:?} {notes:?}");
        assert_same(id, &params, &read);
    }
}

#[test]
fn utility_width_mid_side_and_channel() {
    for (width, mid_side, channel) in [(1.5, 0.0, 0.0), (1.0, -0.5, 1.0), (1.0, 0.5, 2.0), (0.0, 0.0, 3.0)] {
        let mut params: Vec<DeviceParam> =
            UTILITY.iter().map(|f| DeviceParam::new(f.ours, sample_value(f.store))).collect();
        params.extend([
            DeviceParam::new("width", width),
            DeviceParam::new("midSide", mid_side),
            DeviceParam::new("channel", channel),
        ]);
        let (read, rest, _) = round_trip(&device("utility", params.clone()), None);
        assert!(rest.is_empty(), "{rest:?}");
        assert_same("utility", &params, &read);
    }
}

#[test]
fn eq_bands_and_modes_read_back() {
    for mode in [0.0, 1.0, 2.0] {
        let mut params =
            vec![DeviceParam::new("output", -2.0), DeviceParam::new("scale", 0.5), DeviceParam::new("adaptiveQ", 1.0)];
        for band in 1..=16 {
            params.push(DeviceParam::new(format!("a{band}On"), 1.0));
            params.push(DeviceParam::new(format!("a{band}Frequency"), 100.0 * band as f64));
            params.push(DeviceParam::new(format!("a{band}Gain"), band as f64 - 8.0));
            params.push(DeviceParam::new(format!("a{band}Q"), 0.71));
        }
        // A bell, a 48 dB low cut and a 12 dB high cut.
        params.push(DeviceParam::new("a1Type", 2.0));
        params.push(DeviceParam::new("a2Type", 0.0));
        params.push(DeviceParam::new("a2Slope", 6.0));
        params.push(DeviceParam::new("a3Type", 5.0));
        params.push(DeviceParam::new("a3Slope", 1.0));
        if mode != 0.0 {
            let (a, b) = if mode == 1.0 { (1.0, 2.0) } else { (3.0, 4.0) };
            for band in 1..=8 {
                params.push(DeviceParam::new(format!("a{band}Place"), a));
                params.push(DeviceParam::new(format!("a{}Place", band + 8), b));
                params.push(DeviceParam::new(format!("a{}InUse", band + 8), 1.0));
            }
        }
        let (read, rest, notes) = round_trip(&device("eq", params.clone()), None);
        assert!(rest.is_empty() && notes.is_empty(), "mode {mode}: {rest:?} {notes:?}");
        assert_same("eq", &params, &read);
        assert_eq!(read.len(), params.len(), "mode {mode}: {read:?}");
    }
}

#[test]
fn eq_bands_past_sixteen_and_tilts_are_listed() {
    let params = vec![DeviceParam::new("a17Gain", 3.0), DeviceParam::new("a1Type", 6.0)];
    let (_, rest, notes) = round_trip(&device("eq", params), None);
    assert_eq!(rest, ["a17Gain"]);
    assert!(notes.iter().any(|n| n.contains("tilt")), "{notes:?}");
}

#[test]
fn sampler_reads_back_as_a_simpler() {
    let mut params = vec![
        DeviceParam::new("start", 0.25),
        DeviceParam::new("end", 0.75),
        DeviceParam::new("root", 62.0),
        DeviceParam::new("key_low", 36.0),
        DeviceParam::new("key_high", 84.0),
        DeviceParam::new("reverse", 1.0),
        DeviceParam::new("pitch", 3.0),
        DeviceParam::new("cents", -20.0),
        DeviceParam::new("gain", -6.0),
        DeviceParam::new("pan", 0.25),
        DeviceParam::new("velocity", 0.5),
        DeviceParam::new("attack", 0.01),
        DeviceParam::new("decay", 0.5),
        DeviceParam::new("sustain", 0.7),
        DeviceParam::new("release", 1.25),
        DeviceParam::new("filter", 2.0),
        DeviceParam::new("cutoff", 1200.0),
        DeviceParam::new("filter_slope", 1.0),
        DeviceParam::new("resonance", 2.0),
        DeviceParam::new("poly", 8.0),
        DeviceParam::new("voice_mode", 0.0),
        DeviceParam::new("retrigger", 1.0),
        DeviceParam::new("playback", 2.0),
        DeviceParam::new("loop_start", 0.5),
        DeviceParam::new("loop_end", 0.75),
    ];
    let mut d = device("sampler", params.clone());
    d.set_sample_reference("Samples/kick.wav", "/tmp/Samples/kick.wav");
    let (read, rest, notes) = round_trip(&d, Some((192_000.0, 48_000.0)));
    assert!(rest.is_empty() && notes.is_empty(), "{rest:?} {notes:?}");
    // The reader adds the values it always sets: velocities over the full range and the volume.
    params.push(DeviceParam::new("velocity_low", 1.0 / 127.0));
    params.push(DeviceParam::new("velocity_high", 1.0));
    for param in &params {
        let back = read.iter().find(|p| p.id == param.id).unwrap_or_else(|| panic!("{} not read back", param.id));
        assert!((back.value - param.value).abs() < 1e-6, "{} wrote {} read {}", param.id, param.value, back.value);
    }
}
