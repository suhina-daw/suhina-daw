// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn the_fm_synths_panel_shows_every_algorithm_and_draws_its_partials() {
    use suhina_device_sdk::ui::UiGesture;
    let panel = panel("fm-synth").unwrap();
    let (compact, expanded) = (panel.ui.as_ref().unwrap(), panel.expanded.as_ref().unwrap());
    let count = |canvas: &suhina_device_sdk::ui::DeviceUi, prefix: &str| {
        canvas.controls.iter().filter(|c| c.id.starts_with(prefix)).count()
    };
    assert_eq!(count(compact, "algorithm_picture_"), 43);
    assert_eq!(count(expanded, "x_pick_"), 43);
    for canvas in [compact, expanded] {
        let bars = canvas.controls.iter().filter(|c| matches!(c.gesture, UiGesture::Draw(_))).count();
        assert_eq!(bars, 6 * (16 + 32 + 64));
    }
    assert!(compact.controls.iter().any(|c| matches!(c.gesture, UiGesture::Expand(8))), "Random's way to its settings");
    // The larger view is a strip above the row, which stays in view, and is no higher than it needs.
    assert!(expanded.strip);
    assert!(compact.size[0] < 1100.0 && expanded.size[1] < 240.0);
    // The LFO's and the filter's main controls stay in view: nothing makes them follow the page.
    for id in ["filterFreq_main", "filterRes_main", "filterType_main", "lfo2Wave_main", "lfo2Amount_main"] {
        let control = compact.controls.iter().find(|c| c.id == id).unwrap();
        assert!(control.visible_when.is_none(), "{id}");
    }
    // A control that changes a value says what it is for, not how a mouse moves it.
    for canvas in [compact, expanded] {
        for control in canvas.controls.iter().filter(|c| !matches!(c.gesture, UiGesture::Draw(_))) {
            assert!(!control.tooltip.contains("drag"), "{}: {}", control.id, control.tooltip);
            if control.y.is_some() && matches!(control.gesture, UiGesture::Drag) {
                assert!(control.tooltip.len() > control.name.len(), "{} says nothing", control.id);
            }
        }
    }
    // An operator's square in the picture selects it, in every algorithm and on both canvases.
    for canvas in [compact, expanded] {
        let squares = canvas.controls.iter().filter(|c| c.id.starts_with("pick_op")).count();
        assert_eq!(squares, 43 * 6);
    }
    // A card on the Algorithm page takes the click anywhere on it, its picture included.
    let card = expanded.controls.iter().find(|c| c.id == "x_pick_5").unwrap();
    assert!(matches!(card.gesture, UiGesture::Set(5)));
    assert!(card.bounds[3] > 40.0, "the whole card, not its number");
    let drawn = suhina_device_fm_synth::params::WAVES.iter().position(|w| *w == "Drawn");
    let wanted = compact.controls.iter().find_map(|c| match c.gesture {
        UiGesture::Draw(wave) => Some(usize::from(wave)),
        _ => None,
    });
    assert_eq!(wanted, drawn, "drawing asks for the Drawn wave");
}

#[test]
fn a_dx7_voice_is_a_preset_for_the_fm_synth() {
    use suhina_device_fm_synth::patch::{Patch, write_bank, write_voice};
    let mut patch = Patch::default();
    patch.set_name("GLASS BELL");
    patch.set(134, 21); // algorithm 22
    let single = write_voice(&patch);
    let preset = preset(&single, 1).unwrap();
    assert_eq!((preset.device, preset.name.as_str()), ("fm-synth", "GLASS BELL"));
    assert_eq!(preset.params.len(), suhina_device_fm_synth::INFO.params.len());
    let mut synth = suhina_device_fm_synth::FmSynth::new();
    synth.load_patch(&patch);
    for (i, (id, value)) in preset.params.iter().enumerate() {
        assert_eq!(Some(*value), synth.param(i), "{id}");
    }
    assert_eq!(preset_voices(&single).unwrap(), vec![(1, "GLASS BELL".to_string())]);

    let bank = write_bank(&vec![patch; 32]);
    assert_eq!(preset_voices(&bank).unwrap().len(), 32);
    assert_eq!(super::preset(&bank, 32).unwrap().name, "GLASS BELL");
    assert!(super::preset(&bank, 33).is_err());
    assert!(super::preset(&bank, 0).is_err());
    assert!(super::preset(b"not a preset", 1).is_err());
    assert!(super::preset(&vec![0u8; MAX_PRESET_BYTES + 1], 1).is_err());
}

#[test]
fn every_stock_preset_reads_and_gives_every_parameter_of_its_device() {
    assert_eq!(stock_presets().len(), STOCK_FILES.len(), "a file does not read");
    for (key, text) in STOCK_FILES {
        let file: serde_json::Value = serde_json::from_str(text).unwrap();
        let stock = stock_preset(key).unwrap();
        let device = info(stock.preset.device).unwrap();
        assert_eq!(key.split('/').next(), Some(&*device.id), "{key} lies in its device's folder");
        assert!(text.len() <= MAX_PRESET_BYTES, "{key}");
        let values = file["params"].as_object().unwrap();
        assert_eq!(values.len(), device.params.len(), "{key}: every parameter, and no other");
        for (param, (id, value)) in device.params.iter().zip(&stock.preset.params) {
            assert_eq!(param.id, *id);
            assert_eq!(values[*id].as_f64(), Some(*value), "{key}: {id}");
            assert!((param.min..=param.max).contains(value), "{key}: {id} is outside its range");
        }
        assert!(!stock.tags.is_empty(), "{key}");
    }
}

#[test]
fn the_multiband_ott_stock_preset_matches_the_panels_quick_preset() {
    let panel = panel("multiband").unwrap();
    let quick = panel
        .ui
        .as_ref()
        .unwrap()
        .presets
        .iter()
        .find(|preset| preset.name == "OTT")
        .expect("the panel has the OTT quick preset");
    let stock = stock_preset("multiband/ott").unwrap();
    for (id, value) in &quick.values {
        let (_, preset_value) = stock
            .preset
            .params
            .iter()
            .find(|(param, _)| *param == id)
            .unwrap_or_else(|| panic!("the OTT stock preset lacks {id}"));
        assert_eq!(preset_value, value, "{id}");
    }
    let leftover: Vec<&str> =
        stock.preset.params.iter().map(|(id, _)| *id).filter(|id| !quick.values.contains_key(*id)).collect();
    assert_eq!(leftover, ["band", "meterRange"], "the quick preset leaves out what changes no sound");
}

#[test]
fn every_preset_file_in_the_folder_is_built_in() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../presets");
    let mut files = 0;
    for device in std::fs::read_dir(folder).unwrap().flatten().filter(|e| e.path().is_dir()) {
        let device_id = device.file_name().to_string_lossy().into_owned();
        for file in std::fs::read_dir(device.path()).unwrap().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            assert!(name.ends_with(&format!(".{device_id}.preset.suhina")), "{name}");
            let stem = name.split('.').next().unwrap().to_string();
            assert!(
                stock_presets().iter().any(|s| s.preset.name == stem),
                "{name} is not in STOCK_FILES, or has another name inside"
            );
            files += 1;
        }
    }
    assert_eq!(files, STOCK_FILES.len());
}

#[test]
fn a_device_preset_file_is_read_and_a_bad_one_refused() {
    let file = |rest: &str| {
        format!(
            r#"{{ "format": "suhina-preset", "version": 1, "device": "fm-synth", "role": "instrument", "name": "Mine", {rest} }}"#
        )
    };
    let good = file(r#""params": { "volume": -3.0, "gone": 1.0 }"#);
    let read = preset(good.as_bytes(), 1).unwrap();
    assert_eq!((read.device, read.name.as_str()), ("fm-synth", "Mine"));
    let value = |id: &str| read.params.iter().find(|(p, _)| *p == id).unwrap().1;
    assert_eq!(value("volume"), -3.0);
    assert_eq!(value("voices"), 16.0, "what it leaves out takes its default");
    assert!(read.params.iter().all(|(id, _)| *id != "gone"), "what the device lacks is left out");
    assert_eq!(preset_voices(good.as_bytes()).unwrap(), vec![(1, "Mine".to_string())]);
    assert!(preset(good.as_bytes(), 2).is_err());
    for bad in [
        file(r#""params": { "volume": 99.0 }"#),
        file(r#""params": { "volume": "loud" }"#),
        file(r#""nothing": 1"#),
        good.replace("suhina-preset", "other"),
        good.replace(r#""version": 1"#, r#""version": 4"#),
        good.replace(r#""version": 1"#, r#""version": 0"#),
        good.replace(r#""fm-synth""#, r#""nothing""#),
        good.replace(r#""instrument""#, r#""effect""#),
        good.replace(r#""Mine""#, r#""  ""#),
        "{ not json".to_string(),
    ] {
        assert!(preset(bad.as_bytes(), 1).is_err(), "{bad}");
    }
    let mut large = good.into_bytes();
    large.resize(MAX_PRESET_BYTES + 1, b' ');
    assert!(preset(&large, 1).is_err());
}

/// An EQ preset of version 1 holds the types as they were before the cut slopes: a 48 dB high
/// cut reads as a High Cut with a 48 dB/octave Slope, a bell as the bell now. One of version 2 is
/// read as it is (docs/spec/eq.md › Projects saved before the cut slopes).
#[test]
fn an_eq_preset_of_version_1_takes_the_cut_slopes() {
    let file = |version: u32| {
        format!(
            r#"{{ "format": "suhina-preset", "version": {version}, "device": "eq", "role": "effect", "name": "Old",
                "params": {{ "a1Type": 7, "a2Type": 3 }} }}"#
        )
    };
    let value = |read: &Preset, id: &str| read.params.iter().find(|(p, _)| *p == id).map(|p| p.1);
    let old = preset(file(1).as_bytes(), 1).unwrap();
    assert_eq!(value(&old, "a1Type"), Some(5.0), "a high cut");
    assert_eq!(value(&old, "a1Slope"), Some(6.0), "of 48 dB/octave");
    assert_eq!(value(&old, "a2Type"), Some(2.0), "a bell");
    let new = preset(file(2).as_bytes(), 1).unwrap();
    assert_eq!(value(&new, "a1Type"), Some(7.0), "version 2 is the types as they are: a flat tilt");
    assert_eq!(value(&new, "a2Type"), Some(3.0), "a notch");
    let written = write_preset_file("eq", "New", None, &[("a1Type", 0.0)]).unwrap();
    assert!(String::from_utf8_lossy(&written).contains(&format!(r#""version": {PRESET_VERSION}"#)));
}

/// A bowed-string preset before version 3 holds the old articulation and harmonic choices:
/// they move onto the compact controls, and a version 3 preset is read as it is.
#[test]
fn strings_presets_before_version_3_take_the_compact_controls() {
    let file = |version: u32, params: &str| {
        format!(
            r#"{{ "format": "suhina-preset", "version": {version}, "device": "violin", "role": "instrument", "name": "Old", "params": {{ {params} }} }}"#
        )
    };
    let read = preset(file(2, r#""articulation": 2, "harmonic": 5, "volume": -3.0"#).as_bytes(), 1).unwrap();
    let value = |id: &str| read.params.iter().find(|(p, _)| *p == id).map(|p| p.1);
    assert_eq!(value("articulation"), Some(1.0), "Martele");
    assert_eq!(value("harmonic"), Some(1.0), "any old harmonic interval is on");
    assert_eq!(value("volume"), Some(-3.0), "other parameters are unchanged");
    let current = preset(file(3, r#""articulation": 2, "harmonic": 1"#).as_bytes(), 1).unwrap();
    assert_eq!(current.params.iter().find(|(p, _)| *p == "articulation").map(|p| p.1), Some(2.0), "Spiccato");
    assert!(preset(file(2, r#""harmonic": 7"#).as_bytes(), 1).is_err(), "an old value past its range is refused");
    assert!(preset(file(2, r#""articulation": -1"#).as_bytes(), 1).is_err());
}

/// An EQ preset that holds the audition is read with none: no band is heard alone once it loads.
#[test]
fn an_eq_presets_audition_is_dropped() {
    let file = r#"{ "format": "suhina-preset", "version": 2, "device": "eq", "role": "effect", "name": "Held",
        "params": { "audition": 3, "auditionLevel": 6, "auditionKind": 1, "a3Gain": 2 } }"#;
    let read = preset(file.as_bytes(), 1).unwrap();
    let value = |id: &str| read.params.iter().find(|(p, _)| *p == id).map(|p| p.1);
    assert_eq!(value("audition"), Some(0.0));
    assert_eq!(value("auditionLevel"), Some(0.0));
    assert_eq!(value("auditionKind"), Some(0.0));
    assert_eq!(value("a3Gain"), Some(2.0), "the stored values stay");
}

#[test]
fn a_written_preset_file_reads_back_its_name_file_and_values() {
    // A file device's preset carries the file it selects through ADR 0014's `file` field.
    let values: [(&str, f64); 2] = [("inputGain", -1.0), ("eqBass", 1.0)];
    let bytes = write_preset_file(
        "nam-amp-modeler",
        "Home Crunch",
        Some("builtin:nam-amp-modeler/Tim R JCM2000 Crunch.nam"),
        &values,
    )
    .unwrap();
    let read = preset(&bytes, 1).unwrap();
    assert_eq!(read.name, "Home Crunch");
    assert_eq!(read.file.as_deref(), Some("builtin:nam-amp-modeler/Tim R JCM2000 Crunch.nam"));
    let value = |id: &str| read.params.iter().find(|(p, _)| *p == id).unwrap().1;
    assert_eq!(value("inputGain"), -1.0);
    assert_eq!(value("eqBass"), 1.0);
    assert_eq!(value("eqOn"), 1.0, "what the write leaves out takes its default");
    // Every declared parameter is in the file, so a device reading it keeps the values it has.
    let written: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(written["params"].as_object().unwrap().len(), info("nam-amp-modeler").unwrap().params.len());
    // The file rides the same format's shape, and is read by the same code.
    assert_eq!(written["format"], "suhina-preset");
    assert_eq!(preset_voices(&bytes).unwrap(), vec![(1, "Home Crunch".to_string())]);
}

#[test]
fn a_preset_may_name_a_file() {
    let file = |rest: &str| {
        format!(
            r#"{{ "format": "suhina-preset", "version": 1, "device": "nam-amp-modeler", "role": "effect", "name": "Mine", {rest} }}"#
        )
    };
    let named = file(r#""file": "builtin:nam-amp-modeler/Tim R JCM2000 Crunch.nam", "params": {}"#);
    let read = preset(named.as_bytes(), 1).unwrap();
    assert_eq!(read.file.as_deref(), Some("builtin:nam-amp-modeler/Tim R JCM2000 Crunch.nam"));
    // A file another device's pack is keyed to is refused here as at the write, before the
    // device is added without its file ([ADR 0014] › Amendment: a preset may name a file);
    // a blank is no file at all.
    let cross = file(r#""file": "builtin:nam-cab-loader/x.wav", "params": {}"#);
    assert!(preset(cross.as_bytes(), 1).is_err(), "the amp modeler runs no cab loader file");
    let blank = file(r#""file": "  ", "params": {}"#);
    assert_eq!(preset(blank.as_bytes(), 1).unwrap().file, None);
    // Where the device runs no file, a named one is refused: the preset could never be kept.
    let no_file = |id: &str| {
        format!(
            r#"{{ "format": "suhina-preset", "version": 1, "device": "{id}", "role": "effect", "name": "Mine", "file": "x.wav", "params": {{}} }}"#
        )
    };
    assert!(preset(no_file("compressor").as_bytes(), 1).is_err(), "the compressor runs no file");
    for bad in [file(r#""file": 1, "params": {}"#), file(r#""file": [], "params": {}"#)] {
        assert!(preset(bad.as_bytes(), 1).is_err(), "{bad}");
    }
    // A preset is the format people share, so its file is a shipped key or a library-relative
    // path ([ADR 0014] › Amendment, the review): an absolute or a `..`-climbing text would
    // have the added device read another machine's file the moment the preset landed.
    let relative = file(r#""file": "Sounds/NAM/Amp models/Suhina/Suhina Overdrive.nam", "params": {}"#);
    assert_eq!(
        preset(relative.as_bytes(), 1).unwrap().file.as_deref(),
        Some("Sounds/NAM/Amp models/Suhina/Suhina Overdrive.nam"),
        "a library-relative path reads"
    );
    for outside in [
        file(r#""file": "/etc/passwd.nam", "params": {}"#),
        file(r#""file": "../outside.nam", "params": {}"#),
        file(r#""file": "Sounds/NAM/../../outside.nam", "params": {}"#),
    ] {
        assert!(preset(outside.as_bytes(), 1).is_err(), "{outside}");
    }
}

#[test]
fn a_saved_preset_file_is_whole_or_refused() {
    let values: [(&str, f64); 0] = [];
    // Every declared parameter goes in, so a device reading it later keeps what it is given.
    let bytes = write_preset_file("nam-amp-modeler", "Home Crunch", None, &values).unwrap();
    assert_eq!(preset(&bytes, 1).unwrap().file, None);
    let squeeze: [(&str, f64); 0] = [];
    assert!(write_preset_file("compressor", "Home Squeeze", None, squeeze.as_slice()).is_ok());
    let out_of_range: [(&str, f64); 1] = [("inputGain", 999.0)];
    for (device, name, file, values, why) in [
        ("nam-amp-modeler", "", None, values.as_slice(), "no name"),
        ("nam-amp-modeler", " a/b ", None, values.as_slice(), "a slash is not a file name"),
        ("nam-amp-modeler", "..", None, values.as_slice(), "a relative climb is not one"),
        (
            "nam-amp-modeler",
            "Mine",
            Some("builtin:compressor/other.wav"),
            values.as_slice(),
            "a file is written by the session",
        ),
        ("compressor", "Mine", Some("x.wav"), squeeze.as_slice(), "the compressor runs no file"),
        ("nothing", "Mine", None, values.as_slice(), "no device"),
        ("nam-amp-modeler", "Mine", None, out_of_range.as_slice(), "a value outside the range"),
        (
            "nam-amp-modeler",
            "Mine",
            Some("/etc/passwd.nam"),
            values.as_slice(),
            "an absolute path is not a preset's file",
        ),
        ("nam-amp-modeler", "Mine", Some("../outside.nam"), values.as_slice(), "a climb leaves the library"),
        ("nam-amp-modeler", "a*b", None, values.as_slice(), "a star is not a file name"),
        ("nam-amp-modeler", "a?b", None, values.as_slice(), "a question mark is not one"),
        ("nam-amp-modeler", "a\"b", None, values.as_slice(), "a quote is not one"),
        ("nam-amp-modeler", "a<b", None, values.as_slice(), "a left angle is not one"),
        ("nam-amp-modeler", "a>b", None, values.as_slice(), "a right angle is not one"),
        ("nam-amp-modeler", "a|b", None, values.as_slice(), "a pipe is not one"),
        ("nam-amp-modeler", "CON", None, values.as_slice(), "a reserved device name is not one"),
        ("nam-amp-modeler", "com1", None, values.as_slice(), "a reserved name any case"),
        ("nam-amp-modeler", "LPT9.txt", None, values.as_slice(), "a reserved stem before dots"),
    ] {
        assert!(write_preset_file(device, name, file, values).is_err(), "{why}");
    }
    // The name a preset carries is the trimmed one: a name typed with padding writes the same
    // file a plain typing of it replaces ([ADR 0014] › 5, the review).
    let padded = write_preset_file("nam-amp-modeler", "  Lead  ", None, values.as_slice()).unwrap();
    assert_eq!(preset(&padded, 1).unwrap().name, "Lead", "the trimmed name carries");
    // A library-relative file writes and reads back: the one form a shared preset carries
    // beside the shipped key ([ADR 0014] › Amendment, the review).
    let with_file = write_preset_file(
        "nam-amp-modeler",
        "Home Crunch",
        Some("Sounds/NAM/Amp models/Suhina/Suhina Overdrive.nam"),
        values.as_slice(),
    )
    .unwrap();
    assert_eq!(
        preset(&with_file, 1).unwrap().file.as_deref(),
        Some("Sounds/NAM/Amp models/Suhina/Suhina Overdrive.nam"),
        "a library-relative file writes and reads back"
    );
    let read = preset(&bytes, 1).unwrap();
    assert!(read.params.iter().any(|(id, _)| *id == "inputGain"), "the file still carries every declared parameter");
}

#[test]
fn every_stock_preset_naming_a_file_loads_it_from_the_pack() {
    for stock in stock_presets() {
        if let Some(file) = &stock.preset.file {
            let Some((device, name)) = file.strip_prefix("builtin:").and_then(|rest| rest.split_once('/')) else {
                panic!("{} names {}: a stock preset's file is builtin:<device id>/<file name>", stock.key, file);
            };
            load_builtin_file(device, name, 48_000).unwrap_or_else(|e| panic!("{}: {file}: {e}", stock.key));
        }
    }
}

#[test]
fn every_layout_loads_and_names_only_its_devices_parameters() {
    // A layout that names a parameter id its device lacks fails here, rather than falling
    // back to the generated list unnoticed.
    for info in DEVICES {
        if let Some(layout) = layout(&info.id) {
            let panel = layout
                .as_ref()
                .map_err(|e| e.to_string())
                .and_then(|layout| layout.panel(info).map_err(|e| e.to_string()))
                .unwrap_or_else(|e| panic!("{}: {e}", info.id));
            assert_eq!(panel_ids(&panel), info.params.iter().map(|p| p.id.clone()).collect::<Vec<_>>());
        }
    }
    for (id, _) in layout_files() {
        assert!(super::info(id).is_some(), "panel.json for unknown device {id}");
    }
    assert!(layout("sampler").is_some(), "the sampler has its own layout");
}

/// A layout is parsed once for its dials, however often a reading asks: the FM Synth's panel is
/// 4.4 MB, and `project.selection` is re-read on every look. The cache is local to the test, so
/// another test cannot warm the counter first.
#[test]
fn a_devices_layout_is_parsed_once_for_its_dials() {
    let cache = LayoutCache::new();
    let first = dials_in(&cache, "fm-synth", &[]);
    let second = dials_in(&cache, "fm-synth", &[]);
    assert_eq!(first, second, "the same dials on every read");
    assert_eq!(cache.parses(), 1, "the layout was parsed more than once");
    assert_eq!(cache.computes(), 1, "the dial plan was worked out more than once");
}

/// A panel that mixes native dials with number fields and envelopes gives a controller both:
/// the Sampler's envelope times follow its cutoff and resonance instead of being out of reach
/// (#1719 review).
#[test]
fn a_partly_native_panel_keeps_its_unplaced_continuous_parameters() {
    let sampler = dials("sampler");
    let at =
        |id: &str| sampler.iter().position(|dial| dial == id).unwrap_or_else(|| panic!("the dial {id}: {sampler:?}"));
    assert!(at("cutoff") < at("attack"), "the native dials come first: {sampler:?}");
    assert!(sampler.iter().any(|id| id == "filter_attack"), "{sampler:?}");
    assert!(!sampler.iter().any(|id| id == "mode"), "a choice is not a dial: {sampler:?}");
}

/// A dial whose visibility reads the page or the selected operator is the page's own, even when
/// it is shown on both pages the old fixed probes happened to test (#1719 review).
#[test]
fn a_dial_that_reads_the_panel_state_is_the_pages_own() {
    assert!(reads_panel_state(&UiValue::parameter("panel.page", false)));
    assert!(reads_panel_state(&UiValue::parameter("panel.op", false)));
    assert!(!reads_panel_state(&UiValue::parameter("op1.envMode", false)));
    assert!(reads_panel_state(&(UiValue::parameter("panel.page", false) + 1f32.into())));
    assert!(reads_panel_state(&(UiValue::from(2.) * UiValue::parameter("panel.op", false))));
}

#[test]
fn the_compressors_canvas_holds_every_parameter_around_its_display() {
    let canvas = panel("compressor").unwrap().ui.clone().unwrap();
    assert_eq!(canvas.size[1], builtin::COMPACT_HEIGHT);
    assert_eq!(canvas.hidden_parameters.len(), suhina_device_compressor::INFO.params.len());
    assert!(canvas.controls.iter().any(|c| matches!(c.widget, Some(suhina_device_sdk::ui::Widget::CompressorDisplay))));
}

#[test]
fn the_overdrives_canvas_holds_every_parameter_in_the_compact_panel() {
    let canvas = panel("overdrive").unwrap().ui.clone().unwrap();
    assert_eq!(canvas.size, [builtin::COMPACT_WIDTH, builtin::COMPACT_HEIGHT]);
    // Every parameter is on the canvas, so the generated list shows none of them twice.
    assert_eq!(canvas.hidden_parameters.len(), suhina_device_overdrive::INFO.params.len());
    for c in &canvas.controls {
        let [x, y, w, h] = c.bounds;
        assert!(x + w <= canvas.size[0] && y + h <= canvas.size[1], "{} is outside", c.id);
    }
    let band = canvas.controls.iter().find(|c| c.id == "band").unwrap();
    let axes = (band.x.as_ref().map(|b| b.parameter.as_str()), band.y.as_ref().map(|b| b.parameter.as_str()));
    assert_eq!(axes, (Some("bandFrequency"), Some("bandWidth")));
}

#[test]
fn the_reverbs_expanded_panel_has_every_parameter_and_the_compact_one_fits() {
    let panel = panel("reverb").unwrap();
    let compact = panel.ui.as_ref().unwrap();
    assert_eq!(compact.size, [builtin::COMPACT_WIDTH, builtin::COMPACT_HEIGHT]);
    for c in &compact.controls {
        let [x, y, w, h] = c.bounds;
        assert!(x + w <= compact.size[0] && y + h <= compact.size[1], "{} is outside", c.id);
    }
    // The compact panel shows the main ones; the rest are reachable only in the expanded one.
    let mut bound: Vec<&str> = (panel.expanded.as_ref().unwrap().controls.iter())
        .flat_map(|c| [c.x.as_ref(), c.y.as_ref()])
        .flatten()
        .map(|b| b.parameter.as_str())
        .collect();
    bound.sort_unstable();
    bound.dedup();
    assert_eq!(bound.len(), suhina_device_reverb::INFO.params.len());
}

#[test]
fn the_instrument_editor_covers_sound_controls_without_exposing_metadata_or_navigation() {
    let panel = panel("instrument").unwrap();
    let compact = panel.ui.as_ref().unwrap();
    let expanded = panel.expanded.as_ref().unwrap();
    assert!(compact.size[0] <= 620.0);
    assert_eq!(compact.size[1], builtin::COMPACT_HEIGHT);
    assert_eq!(panel.parameters.len(), suhina_device_instrument::PARAMS.len());
    let bound: std::collections::HashSet<_> =
        expanded.controls.iter().flat_map(|c| c.x.iter().chain(c.y.iter())).map(|b| b.parameter.as_str()).collect();
    for parameter in &suhina_device_instrument::PARAMS {
        assert_eq!(bound.contains(parameter.id.as_ref()), parameter.id != "model_revision", "{}", parameter.id);
        assert!(compact.hidden_parameters.contains(&parameter.id.to_string()));
    }
    assert!(bound.contains(suhina_device_sdk::ui::PAGE_ID));
    assert!(panel.parameters.iter().all(|p| !p.id.starts_with('#')));
    // The layers' names show the body layer (page 0) and the sample layer (page 1).
    for (page, layer) in ["body", "sample"].into_iter().enumerate() {
        assert!(expanded.controls.iter().any(|c| c.name == format!("Show the {layer} layer")
            && c.gesture == suhina_device_sdk::ui::UiGesture::Set(page as u16)));
    }
}

#[test]
fn the_subtractive_panel_covers_every_parameter_and_has_a_live_meter() {
    use suhina_device_sdk::ui::UiExpression;
    let panel = panel("subtractive").unwrap();
    let compact = panel.ui.as_ref().unwrap();
    let expanded = panel.expanded.as_ref().unwrap();
    assert_eq!(panel.parameters.len(), suhina_device_subtractive::INFO.params.len());
    assert_eq!(compact.hidden_parameters.len(), panel.parameters.len());
    let bound: std::collections::HashSet<&str> = expanded
        .controls
        .iter()
        .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
        .map(|b| b.parameter.as_str())
        .collect();
    for parameter in suhina_device_subtractive::INFO.params.iter() {
        assert!(bound.contains(&*parameter.id), "{} is not on the editor", parameter.id);
    }
    for canvas in [compact, expanded] {
        for c in &canvas.controls {
            let [x, y, w, h] = c.bounds;
            assert!(x >= 0.0 && y >= 0.0 && x + w <= canvas.size[0] && y + h <= canvas.size[1], "{} is outside", c.id);
        }
    }
    let meter = compact.controls.iter().find(|c| c.name == "Output peak").expect("the compact meter");
    assert!(matches!(meter.widget, Some(suhina_device_sdk::ui::Widget::Graphic { .. })));
    let _ = UiExpression::Readout { index: 3 };
}

#[test]
fn every_device_has_a_panel_with_its_parameters() {
    for info in DEVICES {
        let panel = panel(&info.id).unwrap_or_else(|| panic!("{} has no panel", info.id));
        assert_eq!(panel_ids(panel), info.params.iter().map(|p| &*p.id).collect::<Vec<_>>(), "{}", info.id);
        for (parameter, native) in panel.parameters.iter().zip(info.params.iter()) {
            assert_eq!((parameter.min, parameter.max, parameter.default), (native.min, native.max, native.default));
        }
    }
    // A device without a layout gets the generated list; MIDI effects get a panel too.
    assert!(panel("saturator").is_some_and(|p| p.ui.is_none()));
    assert!(panel("pitch").is_some_and(|p| p.ui.is_some()));
    assert!(panel("sampler").is_some_and(|p| p.ui.is_some()));
    assert!(panel("no-such-device").is_none());
}

#[test]
fn utility_shows_every_parameter_in_one_compact_panel() {
    let panel = panel("utility").unwrap();
    let ui = panel.ui.as_ref().unwrap();
    assert_eq!(ui.size, [builtin::COMPACT_WIDTH, builtin::COMPACT_HEIGHT]);
    for p in &panel.parameters {
        assert!(ui.hidden_parameters.contains(&p.id), "extra list row for {}", p.id);
        assert!(
            ui.controls.iter().any(|c| c.visible_when.is_none() && c.x.iter().chain(&c.y).any(|b| b.parameter == p.id)),
            "missing {}",
            p.id
        );
    }
    for (i, c) in ui.controls.iter().enumerate() {
        let [x, y, w, h] = c.bounds;
        for other in &ui.controls[..i] {
            let [u, v, a, b] = other.bounds;
            assert!(x + w <= u || u + a <= x || y + h <= v || v + b <= y, "{} overlaps {}", c.id, other.id);
        }
    }
}

#[test]
fn every_json_layout_fits_its_canvases_and_reaches_every_parameter() {
    for (id, _) in layout_files() {
        let panel = panel(id).unwrap();
        if let Some(compact) = &panel.ui {
            assert!(compact.size[1] <= builtin::COMPACT_HEIGHT, "{id}: the compact canvas scrolls");
        }
        let canvases: Vec<_> = [&panel.ui, &panel.expanded].into_iter().flatten().collect();
        for canvas in &canvases {
            for c in &canvas.controls {
                let [x, y, w, h] = c.bounds;
                assert!(x + w <= canvas.size[0] && y + h <= canvas.size[1], "{id}: {} is outside", c.id);
            }
        }
        // A parameter is reachable on a canvas control or, when the compact canvas does not
        // hide it, in the generated list under it.
        let hidden = panel.ui.as_ref().map_or(&[][..], |c| &c.hidden_parameters[..]);
        for p in &panel.parameters {
            let bound = canvases
                .iter()
                .flat_map(|c| &c.controls)
                .any(|c| [&c.x, &c.y].into_iter().flatten().any(|b| b.parameter == p.id));
            assert!(bound || !hidden.contains(&p.id), "{id}: {} cannot be reached", p.id);
        }
    }
}

fn panel_ids(panel: &Panel) -> Vec<&str> {
    panel.parameters.iter().map(|p| p.id.as_str()).collect()
}

#[test]
fn every_listed_device_can_be_made_and_ids_are_unique() {
    for (i, info) in DEVICES.iter().enumerate() {
        let device = create(&info.id, 48_000.0).unwrap_or_else(|| panic!("{} cannot be made", info.id));
        assert_eq!(device.info(), *info);
        assert_eq!(super::info(&info.id), Some(*info));
        assert!(DEVICES.iter().skip(i + 1).all(|other| other.id != info.id), "{} twice", info.id);
    }
    assert!(create("no-such-device", 48_000.0).is_none());
    assert!(info("").is_none());
}

#[test]
fn only_the_nam_devices_run_a_file_and_every_row_is_found_by_its_id() {
    let files: Vec<&str> = ENTRIES.iter().filter(|e| e.file.is_some()).map(|e| &*e.info.id).collect();
    assert_eq!(files, ["nam-amp-modeler", "nam-cab-loader"]);
    for (entry, info) in ENTRIES.iter().zip(DEVICES) {
        assert_eq!(entry.info, info);
        assert_eq!(is_file_device(&info.id), entry.file.is_some());
    }
    assert!(!is_file_device("no-such-device"));
    assert_eq!(file_extension("nam-amp-modeler"), Some("nam"));
    assert_eq!(file_extension("nam-cab-loader"), Some("wav"));
    assert_eq!(file_extension("compressor"), None);
}

#[test]
fn a_file_is_refused_before_it_is_read_when_the_device_runs_no_file_or_another_kind() {
    let path = std::path::Path::new("/no/such/folder/model.wav");
    assert_eq!(load_file("compressor", path, 48_000).unwrap_err(), "\"compressor\" does not run a file");
    assert_eq!(load_file("nam-amp-modeler", path, 48_000).unwrap_err(), "a nam-amp-modeler runs a .nam file");
    let unc = std::path::Path::new(r"\\server\share\model.txt");
    assert_eq!(load_file("nam-cab-loader", unc, 48_000).unwrap_err(), "a nam-cab-loader runs a .wav file");
    // The right extension is read, and a missing file says so.
    assert!(load_file("nam-cab-loader", path, 48_000).is_err());
}

#[test]
fn a_device_ignores_an_asset_another_device_read() {
    let dir = std::env::temp_dir().join(format!("suhina-registry-asset-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("ir.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&wav, spec).unwrap();
    for s in [1.0f32, 0.5, 0.25] {
        writer.write_sample(s).unwrap();
    }
    writer.finalize().unwrap();
    let asset = load_file("nam-cab-loader", &wav, 48_000).unwrap();
    assert_eq!(asset.device(), "nam-cab-loader");
    // The cab's shown name is its own file, never its folder's (~issue 1289).
    assert_eq!(asset_name(&asset, &wav).as_deref(), Some("ir"));
    assert!(create_with("nam-cab-loader", 48_000.0, Some(&asset)).is_some());
    // The Amp Modeler is given the IR: it starts at its defaults, as with no file.
    let amp = create_with("nam-amp-modeler", 48_000.0, Some(&asset)).unwrap();
    assert_eq!(amp.info().id, "nam-amp-modeler");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn every_layout_loads_so_none_is_reported() {
    assert_eq!(layout_errors(), Vec::<(&str, String)>::new());
}

#[test]
fn the_multiband_panel_switches_bands_and_opens_an_expanded_spectrum() {
    let panel = panel("multiband").unwrap();
    let compact = panel.ui.as_ref().unwrap();
    // One tab per band sets the shown band; each band's knobs show only for it.
    let tabs = compact.controls.iter().filter(|c| c.x.as_ref().is_some_and(|b| b.parameter == "band")).count();
    assert_eq!(tabs, 3);
    for band in ["low", "mid", "high"] {
        let knob = compact.controls.iter().find(|c| c.id == format!("{band}Attack")).unwrap();
        assert!(knob.visible_when.is_some(), "{band}: its knobs show for its tab only");
    }
    assert!(panel.expanded.as_ref().is_some_and(|e| e.size[0] > compact.size[0]));
}

#[test]
fn every_pack_file_is_named_for_its_device_and_reads() {
    assert!(is_file_device("nam-amp-modeler") && is_file_device("nam-cab-loader"));
    for (device, name, bytes) in super::PACK_FILES {
        let extension = file_extension(device).unwrap();
        assert!(name.ends_with(&format!(".{extension}")), "{name} does not end in .{extension}");
        assert!(bytes.len() <= 8 << 20, "{name} is {}, which is too large a first cut", bytes.len());
        match *device {
            "nam-amp-modeler" => {
                let model = suhina_device_nam_amp_modeler::model::read_bytes(bytes)
                    .unwrap_or_else(|e| panic!("{name} does not read: {e}"));
                nam_rs::Model::from_nam(&model).expect("{name} does not run");
            }
            "nam-cab-loader" => {
                suhina_device_nam_cab_loader::ir::read_bytes(bytes, 48_000)
                    .unwrap_or_else(|e| panic!("{name} does not read: {e}"));
            }
            _ => panic!("{name} is in the pack for {device:?}, which runs no file"),
        }
        let key = builtin_file_key(device, name);
        assert!(key == format!("builtin:{device}/{name}"), "{key} does not carry {device:?} as its folder");
        assert!(pack_files(device).iter().any(|(file_name, _)| *file_name == *name), "{name} is not in pack_files");
    }
    // The ADR's ceiling for the whole pack ([ADR 0036]): it grows through this bound and the
    // download window is its valve.
    assert!(pack_bytes() <= 16 << 20, "the pack is {} bytes, more than the ADR's ceiling", pack_bytes());
}

#[test]
fn the_amp_modelers_artwork_is_embedded_from_its_files() {
    // The panel's images ride beside its panel.json as files and land in its compact canvas's
    // assets as the layout loads, a dark and a light head and one knob face for both; its knobs
    // name that image as their face.
    let panel = panel("nam-amp-modeler").unwrap();
    let canvas = panel.ui.as_ref().expect("the amp has a canvas");
    let ids: Vec<&str> = canvas.assets.iter().map(|asset| asset.id.as_str()).collect();
    assert_eq!(ids, ["background-dark", "background-light", "knob"]);
    for artwork in &canvas.assets[..2] {
        assert_eq!(artwork.dimensions().unwrap(), [1284, 504], "three times the canvas");
    }
    let face = |c: &&suhina_device_sdk::ui::CustomControl| matches!(&c.widget, Some(suhina_device_sdk::ui::Widget::Dial { image: Some(id), .. }) if id == "knob");
    // Each knob once, the same face on either head.
    assert_eq!(canvas.controls.iter().filter(face).count(), 6, "every knob draws the device's face");
    // Its toggles are the canvas's buttons, so a theme's button artwork and rules reach them
    // (#1500): drawn in their own colors they took none of it.
    for (id, label) in [("eq", "EQ"), ("hq", "HQ"), ("mono", "Mono")] {
        let toggle = canvas.controls.iter().find(|c| c.id == id).expect("the toggle");
        assert!(
            matches!(&toggle.widget, Some(suhina_device_sdk::ui::Widget::Button { label: l, .. }) if l == label),
            "{id}: {:?}",
            toggle.widget
        );
        assert!(toggle.drawing.is_empty(), "{id} draws as a button, not a drawing of its own");
    }
    // The panel's own sheet styles them: its buttons take no theme artwork (`image: none`).
    let style = canvas.style.as_deref().expect("the amp has a style sheet");
    assert!(style.contains("button { image: none;"), "{style}");
    assert!(layout_errors().is_empty(), "{:?}", layout_errors());
}

/// The Cab Loader's panel carries the cabinet in the Amp Modeler's look: its images ride beside
/// its panel.json and land in the compact canvas, and its knobs name the shared knob face.
#[test]
fn the_cab_loaders_artwork_is_embedded_from_its_files() {
    let panel = panel("nam-cab-loader").unwrap();
    let canvas = panel.ui.as_ref().expect("the cab loader has a canvas");
    let ids: Vec<&str> = canvas.assets.iter().map(|asset| asset.id.as_str()).collect();
    assert_eq!(ids, ["background-dark", "background-light", "knob"]);
    for artwork in &canvas.assets[..2] {
        assert_eq!(artwork.dimensions().unwrap(), [1284, 504], "three times the canvas");
    }
    let face = |c: &&suhina_device_sdk::ui::CustomControl| matches!(&c.widget, Some(suhina_device_sdk::ui::Widget::Dial { image: Some(id), .. }) if id == "knob");
    assert_eq!(canvas.controls.iter().filter(face).count(), 5, "every knob draws the device's face");
    for (id, label) in [("phase", "Phase"), ("hp", "HP")] {
        let toggle = canvas.controls.iter().find(|c| c.id == id).expect("the toggle");
        assert!(
            matches!(&toggle.widget, Some(suhina_device_sdk::ui::Widget::Button { label: l, .. }) if l == label),
            "{id}: {:?}",
            toggle.widget
        );
        assert!(toggle.drawing.is_empty(), "{id} draws as a button, not a drawing of its own");
    }
    let style = canvas.style.as_deref().expect("the cab loader has a style sheet");
    assert!(style.contains("button { image: none;"), "{style}");
    assert!(layout_errors().is_empty(), "{:?}", layout_errors());
}

/// A panel's sheet is scoped to its device, so the Cab Loader repeats the Amp Modeler's rules.
/// This holds the shared look together: the rules both panels use are identical, and a change to
/// one that is meant for both has to change the other too.
#[test]
fn the_nam_panels_keep_the_same_shared_style_rules() {
    fn sheet(id: &str) -> &'static str {
        let panel = panel(id).unwrap();
        panel.ui.as_ref().and_then(|ui| ui.style.as_deref()).expect("the panel's sheet")
    }
    fn shared(sheet: &str) -> (String, String) {
        let buttons = sheet
            .find("button {")
            .and_then(|start| sheet.find(" dropdown {").map(|end| sheet[start..end].to_owned()))
            .unwrap_or_default();
        let knobs = sheet.find("knob {").map(|start| sheet[start..].to_owned()).unwrap_or_default();
        (buttons, knobs)
    }
    assert_eq!(
        shared(sheet("nam-amp-modeler")),
        shared(sheet("nam-cab-loader")),
        "the NAM panels' shared style rules differ"
    );
}

/// A controller follows the compact panel's dials, then its other continuous parameters.
#[test]
fn the_panel_dials_follow_their_control_positions() {
    assert_eq!(
        dials("dj-eq"),
        ["low", "mid", "high", "lowFrequency", "highFrequency"],
        "the DJ EQ's three big dials then the two frequency dials"
    );
    assert_eq!(
        dials("utility"),
        ["width", "gain", "balance", "midSide", "bassMonoFrequency"],
        "the two Utility dials, then the sliders"
    );
    // A compact panel with no native dial yet keeps its continuous parameters, in order.
    let band = dials("multiband");
    assert!(band.contains(&"lowCrossover".to_string()), "{band:?}");
    assert!(!band.iter().any(|id| id == "peak"), "a toggle is not a dial: {band:?}");
}

/// Subtractive puts its compact panel dials first, then its remaining continuous and integer
/// controls quadrant by quadrant in the expanded panel, row-major inside each quadrant (including
/// numeric fields).
#[test]
fn the_subtractives_dials_follow_compact_order_then_expanded_quadrants() {
    let dials = dials("subtractive");
    assert_eq!(
        &dials[..20],
        [
            "osc1_oct",
            "osc1_shape",
            "osc2_oct",
            "osc2_detune",
            "osc1_gain",
            "osc2_gain",
            "noise_gain",
            "filter_freq",
            "filter_res",
            "filter_key",
            "filter_hp",
            "env1_attack",
            "env1_decay",
            "env1_sustain",
            "env1_release",
            "lfo_rate",
            "lfo_amount",
            "variation",
            "glide",
            "volume",
        ],
        "{dials:?}"
    );
    assert_eq!(
        &dials[20..],
        [
            "osc1_shape_mod_amount",
            "filter_mod1_amount",
            "filter_mod2_amount",
            "pitch_mod1_amount",
            "pitch_mod2_amount",
            "sub_oct",
            "sub_gain",
            "env2_attack",
            "env2_decay",
            "env2_sustain",
            "env2_release",
            "env2_tilt",
            "env2_hold",
            "env2_rate",
            "env2_ratio",
            "env2_time",
            "lfo_ratio",
            "lfo_time",
            "lfo_amount_mod_amount",
            "mod1_amount",
            "mod2_amount",
            "mod3_amount",
            "mono_thickness",
            "stereo_spread",
            "unison_strength",
            "vel_to_vol",
            "transpose",
            "pitch_bend_range",
            "variation_seed",
            "lfo2_amount",
            "lfo2_rate",
            "lfo2_ratio",
            "lfo2_time",
            "lfo2_amount_mod_amount",
        ],
        "{dials:?}"
    );
    assert_eq!(dials.len(), 54, "every continuous and integer parameter is reachable once: {dials:?}");
    assert_eq!(
        dials_with("subtractive", &[("env2_rate_mode".to_string(), 3.0), ("lfo_rate_mode".to_string(), 3.0)]),
        dials,
        "the fixed order does not change with the rate modes"
    );
}

/// A device's persisted parameter map keeps only its enabled dials in its own order, ignoring
/// unknown or repeated entries and leaving other devices' dial plans unchanged.
#[test]
fn a_parameter_map_orders_and_disables_a_builtin_devices_dials() {
    assert!(parameter_map_supported("subtractive"));
    assert!(!parameter_map_supported("fm-synth"));
    let candidates = dial_candidates("subtractive");
    assert_eq!(candidates, dials("subtractive"));
    assert!(dial_candidates("fm-synth").is_empty());
    let map = vec![
        "volume".to_string(),
        "filter_freq".to_string(),
        "not-an-id".to_string(),
        "volume".to_string(),
        "osc1_shape".to_string(),
    ];
    assert_eq!(
        dials_with_map("subtractive", &[], Some(&map)),
        ["volume", "filter_freq", "osc1_shape"],
        "mapped order wins; unknown and repeated ids are ignored"
    );
    assert!(dials_with_map("subtractive", &[], Some(&[])).is_empty(), "an empty map disables all dials");
    assert_eq!(dials_with_map("subtractive", &[], None), candidates);
    let fm = dials("fm-synth");
    assert_eq!(dials_with_map("fm-synth", &[], Some(&map)), fm, "other devices keep their plan for now");
}

/// The FM Synth opens on Env; the device's Env model chooses the page's dials. The ADSR/time
/// model gives the eight envelope dials first, then the always-visible dials; the Rates model
/// gives its four rates and four levels first. The operator table's fields are not dials.
#[test]
fn the_fm_synths_envelope_dials_follow_the_chosen_model() {
    let time = dials_with("fm-synth", &[("op1.envMode".to_string(), 1.0)]);
    assert_eq!(
        &time[..8],
        [
            "op1.env.attack",
            "op1.env.decay",
            "op1.env.sustain",
            "op1.env.release",
            "op1.env.initial",
            "op1.env.peak",
            "op1.env.timeByVel",
            "op1.env.timeByKey",
        ],
        "{time:?}"
    );
    assert_eq!(
        &time[8..15],
        ["lfo2Rate", "lfo2Amount", "filterFreq", "filterRes", "spread", "volume", "random.amount"],
        "the always-visible dials follow the page's: {time:?}"
    );
    assert!(!time.iter().any(|id| id == "panel.op"), "the page's operator is not a dial: {time:?}");
    assert!(time.iter().any(|id| id == "op1.coarse"), "a number field the panel leaves unplaced follows: {time:?}");
    assert!(time.len() > 15, "Bank pages on through the rest: {time:?}");
    assert!(time.iter().any(|id| id == "op1.rate1"), "the page's other model follows: {time:?}");

    let rates = dials_with("fm-synth", &[("op1.envMode".to_string(), 0.0)]);
    assert_eq!(
        &rates[..8],
        ["op1.rate1", "op1.rate2", "op1.rate3", "op1.rate4", "op1.level1", "op1.level2", "op1.level3", "op1.level4"],
        "{rates:?}"
    );
}

/// Every dial on the FM Synth's panel is the SDK's native widget, with no hand-drawn dial: the
/// envelope's first eight dials draw from the theme and carry no drawing of their own (#1718).
#[test]
fn the_fm_synths_dials_are_native_widgets() {
    let panel = panel("fm-synth").unwrap();
    let canvas = panel.ui.as_ref().unwrap();
    for id in [
        "op1.env.attack_time",
        "op1.env.decay_time",
        "op1.env.sustain_time",
        "op1.env.release_time",
        "op1.env.initial_time",
        "op1.env.peak_time",
        "op1.env.timeByVel_time",
        "op1.env.timeByKey_time",
        "lfo2Rate_main_low",
        "lfo2Rate_main_high",
        "lfo2Amount_main",
        "filterFreq_main",
        "filterRes_main",
        "spread",
        "volume",
        "random.amount",
    ] {
        let control = canvas.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("the dial {id}"));
        assert!(matches!(control.widget, Some(Widget::Dial { .. })), "{id}: {:?}", control.widget);
        assert!(control.drawing.is_empty(), "{id} draws no dial by hand");
    }
}

/// The Random page's own Amount dial is also one that stays on every page: the controller's list
/// carries it once, in the page's place, not twice (#1718).
#[test]
fn the_fm_synths_random_amount_is_a_dial_once() {
    let page = dials_with("fm-synth", &[("panel.page".to_string(), 8.0)]);
    assert_eq!(&page[..2], ["random.amount", "random.seed"], "{page:?}");
    assert_eq!(page.iter().filter(|id| *id == "random.amount").count(), 1, "{page:?}");
}

#[test]
fn the_bowed_string_devices_start_with_smart_spectral_defaults() {
    let expected: [(&str, [f64; 15]); 4] = [
        ("violin", [27.0, 0.10, 10.0, 0.20, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.35, 0.25, 0.55, 1.0]),
        ("viola", [34.0, 0.11, 10.0, 0.18, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.35, 0.26, 0.54, 1.0]),
        ("cello", [45.0, 0.10, 10.0, 0.22, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.35, 0.27, 0.52, 1.0]),
        ("double-bass", [55.0, 0.09, 10.0, 0.23, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.35, 0.28, 0.51, 1.0]),
    ];
    for (id, expected_values) in expected {
        let values = new_device_params(id);
        let info = info(id).unwrap();
        assert_eq!(values.len(), info.params.len(), "{id} must seed every parameter");
        for (param, value) in values {
            let parameter =
                info.params.iter().find(|p| p.id == *param).unwrap_or_else(|| panic!("unknown {id} parameter {param}"));
            assert!(
                value.is_finite() && *value >= parameter.min && *value <= parameter.max,
                "{id} {param}: {value} outside {}..{}",
                parameter.min,
                parameter.max
            );
        }
        let mut ids: Vec<&str> = values.iter().map(|(param, _)| *param).collect();
        ids.sort_unstable();
        let mut expected_ids: Vec<&str> = info.params.iter().map(|p| p.id.as_ref()).collect();
        expected_ids.sort_unstable();
        assert_eq!(ids, expected_ids, "{id} must seed every parameter once");
        for (index, (param, value)) in values.iter().enumerate() {
            assert_eq!(param, &info.params[index].id, "{id} parameter order");
            assert!((*value - expected_values[index]).abs() < 1e-12, "{id} {param}: {value}");
        }
        assert!(values.iter().find(|(param, _)| *param == "engine").is_none());
    }
}
