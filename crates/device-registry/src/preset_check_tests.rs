// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A shared preset's check: one test for each kind of faulty file, and what honest files hold.

use serde_json::json;

use super::*;
use crate::{InstrumentPreset, PresetModel, PresetSample, PresetSourceScope, write_instrument_preset};
use crate::{STOCK, write_preset_file};

/// A preset that can be shared.
fn good(device: &str) -> Value {
    let mut file: Value = serde_json::from_slice(&write_preset_file(device, "Mine", None, &[]).unwrap()).unwrap();
    file["author"] = "me".into();
    file["tags"] = json!(["plain"]);
    file
}

/// What the check says of `text`, one line a fault.
fn told(text: &str) -> Vec<String> {
    check_shared_preset(text.as_bytes()).iter().map(PresetFault::to_string).collect()
}

/// What the check says of a Utility preset after `change`.
fn changed(change: impl FnOnce(&mut Value)) -> Vec<String> {
    let mut file = good("utility");
    change(&mut file);
    told(&file.to_string())
}

/// The check finds one fault, which starts with `starts` and holds `holds`.
#[track_caller]
fn one(faults: &[String], starts: &str, holds: &str) {
    assert!(
        matches!(faults, [fault] if fault.starts_with(starts) && fault.contains(holds)),
        "{starts} … {holds}: {faults:?}"
    );
}

#[test]
fn a_preset_of_every_device_can_be_shared() {
    for info in DEVICES.iter().filter(|info| info.id != NOT_SHARED) {
        assert_eq!(told(&good(&info.id).to_string()), Vec::<String>::new(), "{}", info.id);
    }
}

#[test]
fn a_file_over_the_size_limit_is_refused_and_one_at_it_is_not() {
    let mut text = good("utility").to_string();
    text.push_str(&" ".repeat(MAX_SHARED_PRESET_BYTES - text.len()));
    assert_eq!(told(&text), Vec::<String>::new());
    text.push(' ');
    one(&told(&text), "file: ", "over 60000 bytes");
}

#[test]
fn what_is_not_a_preset_file_is_refused() {
    let text = good("utility").to_string();
    for bad in ["", "PK\u{3}\u{4}", "[]", "\u{feff}{}", &text[..text.len() - 1], &format!("{text}{{}}")] {
        one(&told(bad), "file: is not a preset file", "");
    }
    one(&changed(|file| file["format"] = "suhina".into()), "format: ", "suhina-preset");
    one(&changed(|file| file["format"] = "suhina-device-group".into()), "format: ", "drum kit");
    assert_eq!(check_shared_preset(b"{\"\xff\": 1}").len(), 1, "not UTF-8");
}

#[test]
fn a_key_given_twice_is_refused_however_it_is_written() {
    let text = good("utility").to_string();
    for twice in [
        text.replacen("\"role\"", "\"name\":\"Other\",\"role\"", 1),
        text.replacen("\"role\"", "\"n\\u0061me\":\"Other\",\"role\"", 1),
        text.replacen("\"params\":{", "\"params\":{\"gain\":0,", 1),
    ] {
        assert_ne!(twice, text);
        one(&told(&twice), "file: ", "is given twice");
    }
}

#[test]
fn a_deeply_nested_file_is_refused() {
    let deep = format!("{{\"tags\":{}{}}}", "[".repeat(20_000), "]".repeat(20_000));
    one(&told(&deep), "file: ", "recursion limit");
    one(&told(&"{\"a\":".repeat(9_000)), "file: ", "recursion limit");
}

#[test]
fn an_unknown_field_version_device_or_role_is_refused() {
    one(&changed(|file| file["script"] = 1.into()), "file: ", "no field \"script\"");
    for version in [json!(0), json!(PRESET_VERSION + 1), json!("1"), json!(1.0), Value::Null] {
        one(&changed(|file| file["version"] = version), "version: ", "");
    }
    one(&changed(|file| file["device"] = "other".into()), "device: ", "\"other\"");
    one(&changed(|file| file["device"] = 1.into()), "device: ", "");
    one(&changed(|file| file["role"] = "instrument".into()), "role: ", "effect");
}

#[test]
fn every_parameter_is_given_once_as_a_number_in_its_range() {
    let gain = info("utility").unwrap().params.iter().find(|param| param.id == "gain").unwrap();
    one(&changed(|file| file["params"]["gain"] = (gain.max + 0.001).into()), "params: gain is ", "outside");
    one(&changed(|file| file["params"]["gain"] = (gain.min - 0.001).into()), "params: gain is ", "outside");
    for value in [json!("0"), json!(true), Value::Null, json!([0])] {
        one(&changed(|file| file["params"]["gain"] = value), "params: gain ", "not a number");
    }
    one(&changed(|file| drop(file["params"].as_object_mut().unwrap().remove("gain"))), "params: gain ", "missing");
    one(&changed(|file| file["params"]["drive"] = 0.into()), "params: ", "has no \"drive\"");
    one(&changed(|file| file["params"] = json!([1])), "params: ", "not an object");
    let mut file = good("utility");
    file["params"]["gain"] = "GAIN".into();
    for number in ["NaN", "Infinity", "1e999"] {
        one(&told(&file.to_string().replace("\"GAIN\"", number)), "file: is not a preset file", "");
    }
}

/// An EQ preset from before the cut slopes holds types the reader moves to others, so what is
/// shared is a new save.
#[test]
fn a_value_the_reader_moves_is_refused() {
    let mut file = good("eq");
    file["version"] = 1.into();
    one(&told(&file.to_string()), "params: ", "save the preset again");
}

#[test]
fn only_a_file_that_ships_with_the_device_is_named() {
    let (name, _) = pack_files("nam-cab-loader")[0];
    let with = |device: &str, named: Value| {
        let mut file = good(device);
        file["file"] = named;
        told(&file.to_string())
    };
    assert_eq!(with("nam-cab-loader", builtin_file_key("nam-cab-loader", name).into()), Vec::<String>::new());
    one(&with("nam-amp-modeler", builtin_file_key("nam-cab-loader", name).into()), "file: ", "does not ship");
    one(&with("nam-cab-loader", "builtin:nam-cab-loader/../secret".into()), "file: ", "does not ship");
    for own in ["Sounds/Mine.wav", "/etc/passwd", "C:\\Mine.wav", "\\\\server\\share\\Mine.wav", "../Mine.wav", ""] {
        one(&with("nam-cab-loader", own.into()), "file: ", "the sender's own");
    }
    one(&with("nam-cab-loader", "https://example.com/Mine.wav".into()), "file: ", "web address");
    one(&with("nam-cab-loader", Value::Null), "file: ", "not text");
    one(&with("utility", "Sounds/Mine.wav".into()), "file: ", "does not run");
}

#[test]
fn an_instrument_preset_is_refused_with_and_without_a_file_of_its_own() {
    one(&told(&good("instrument").to_string()), "device: ", "not shared yet");
    let sample = PresetSample { scope: PresetSourceScope::Library, path: "Mine.wav".into(), sha256: [0; 32], bytes: 1 };
    let model = PresetModel { path: "Mine.assets/fitted-model.bin".into(), sha256: [0; 32], bytes: 1 };
    let none = InstrumentPreset { profile: None, sample: None, model: None };
    for (instrument, revision) in [
        (none.clone(), 1.0),
        (InstrumentPreset { sample: Some(sample), ..none.clone() }, 1.0),
        (InstrumentPreset { model: Some(model), ..none }, 4.0),
    ] {
        let bytes = write_instrument_preset("Mine", &[("model_revision", revision)], &instrument).unwrap();
        one(&told(&String::from_utf8(bytes).unwrap()), "device: ", "a sample or model file of its own");
    }
    one(&changed(|file| file["instrument"] = json!({})), "file: ", "no field \"instrument\"");
}

/// The EQ's audition is what is heard while a band is dragged; the reader drops it from a file.
#[test]
fn an_eq_preset_that_holds_an_audition_is_refused() {
    for id in suhina_model::EQ_PASSING {
        let mut file = good("eq");
        assert_eq!(file["params"][id], 0.0, "{id}");
        file["params"][id] = 1.into();
        one(&told(&file.to_string()), "params: ", &format!("{id} is 1.0, outside 0 to 0"));
    }
}

#[test]
fn a_preset_says_its_name_its_author_and_a_tag() {
    for field in ["name", "author"] {
        one(&changed(|file| drop(file.as_object_mut().unwrap().remove(field))), field, "is missing");
        one(&changed(|file| file[field] = "  ".into()), field, "is empty");
        one(&changed(|file| file[field] = 7.into()), field, "is not text");
    }
    one(&changed(|file| file["description"] = Value::Null), "description: ", "is not text");
    for empty in ["", "  "] {
        assert_eq!(
            changed(|file| file["artist"] = empty.into()),
            Vec::<String>::new(),
            "an optional text may be empty"
        );
    }
    one(&changed(|file| drop(file.as_object_mut().unwrap().remove("tags"))), "tags: ", "at least one");
    one(&changed(|file| file["tags"] = json!([])), "tags: ", "at least one");
    one(&changed(|file| file["tags"] = "warm".into()), "tags: ", "not a list");
    one(&changed(|file| file["tags"] = json!(["warm", 1])), "tags: ", "not text");
    one(&changed(|file| file["tags"] = json!(["warm", " "])), "tags: ", "empty");
    one(&changed(|file| file["tags"] = json!(["Warm", "warm "])), "tags: ", "twice");
    for name in ["../Mine", "con.warm", "Mine.", "a:b"] {
        one(&changed(|file| file["name"] = name.into()), "name: ", "");
    }
    for name in ["COM\u{b9}", "com\u{b2}", "COM\u{b3}", "LPT\u{b9}", "LPT\u{b2}", "lpt\u{b3}.x", "COM1", "nul"] {
        one(&changed(|file| file["name"] = name.into()), "name: ", "cannot be a file's name");
        assert!(crate::check_preset_name(name).is_err(), "{name}: not saved either");
    }
    for name in ["COM10", "LPT"] {
        assert_eq!(changed(|file| file["name"] = name.into()), Vec::<String>::new(), "{name}");
    }
    for name in ["Reverb", "reverb "] {
        one(&changed(|file| file["name"] = name.into()), "name: ", "a device's own");
    }
    one(&changed(|file| file["name"] = "\u{591c}".into()), "name: ", "a letter from a to z");
    one(&changed(|file| file["name"] = format!("a{}", "\u{1f31e}".repeat(63)).into()), "name: ", "too long");
}

/// Lengths are counted in characters, not bytes, and a text of just the limit passes.
#[test]
fn a_text_over_its_limit_is_refused() {
    let long = |count: usize| format!("a{}", "\u{e4}".repeat(count - 1));
    for (field, limit) in [("name", 64), ("author", 64), ("artist", 64), ("description", 500)] {
        assert_eq!(changed(|file| file[field] = long(limit).into()), Vec::<String>::new(), "{field}");
        one(&changed(|file| file[field] = long(limit + 1).into()), field, "over the limit");
    }
    assert_eq!(changed(|file| file["tags"] = json!([long(32)])), Vec::<String>::new());
    one(&changed(|file| file["tags"] = json!([long(33)])), "tags: ", "over the limit");
    // The reader cuts a text before it takes the spaces off, so what is only spaces up to there is lost.
    for (field, text) in [("author", format!("{}Aino", " ".repeat(128))), ("artist", " ".repeat(65))] {
        one(&changed(|file| file[field] = text.into()), field, "over the limit");
    }
    one(&changed(|file| file["tags"] = json!([format!("{}warm", " ".repeat(64))])), "tags: ", "over the limit");
    let mut file = good("utility");
    (file["author"], file["tags"]) = (long(64).into(), json!([long(32)]));
    let read = crate::PresetDetails::read(&file);
    assert_eq!((read.author, read.tags), (long(64), vec![long(32)]), "what passes is kept");
    let tags = |count: usize| Value::from((0..count).map(|n| n.to_string()).collect::<Vec<_>>());
    assert_eq!(changed(|file| file["tags"] = tags(8)), Vec::<String>::new());
    one(&changed(|file| file["tags"] = tags(9)), "tags: ", "over the limit of 8");
}

#[test]
fn a_path_or_a_web_address_in_a_text_is_refused_and_honest_text_is_not() {
    type Set = fn(&mut Value, &str);
    let texts: [Set; 4] = [
        |file, text| file["author"] = text.into(),
        |file, text| file["artist"] = text.into(),
        |file, text| file["description"] = text.into(),
        |file, text| file["tags"] = json!([text]),
    ];
    for set in texts {
        for address in ["see https://example.com/a", "(www.example.com)", "MAILTO:me@example.com"] {
            let faults = changed(|file| set(file, address));
            assert!(faults.len() == 1 && faults[0].contains("web address"), "{address}: {faults:?}");
        }
        for path in [
            "C:\\Users\\me",
            "d:/sounds",
            "\\\\server\\share",
            "/home/me/a.wav",
            "~/a.wav",
            "../a",
            "x/../y",
            "/take.wav",
            "(/take.wav)",
        ] {
            let faults = changed(|file| set(file, path));
            assert!(faults.len() == 1 && faults[0].contains("file's path"), "{path}: {faults:?}");
        }
        for honest in [
            "mid/side",
            "24/7",
            "kick /snare",
            "/pad.",
            "1 /1.5",
            "</b>",
            "and/or/both",
            "1/4",
            "w/ delay",
            "No.2: warm",
            "AC\\DC",
            "wait.../more",
            "/",
            "me@home",
            "<b>bold</b>",
            "Y\u{f6}n \u{e4}\u{e4}ni \u{591c} \u{1f31e}",
        ] {
            assert_eq!(changed(|file| set(file, honest)), Vec::<String>::new(), "{honest}");
        }
    }
}

#[test]
fn a_control_or_hidden_character_is_refused_in_every_text() {
    for hidden in [
        '\0',
        '\n',
        '\u{1b}',
        '\u{7f}',
        '\u{85}',
        '\u{ad}',
        '\u{200b}',
        '\u{202e}',
        '\u{2067}',
        '\u{feff}',
        '\u{e0068}',
    ] {
        for field in ["name", "author", "artist", "description"] {
            one(&changed(|file| file[field] = format!("a{hidden}b").into()), field, "hidden character");
        }
        one(&changed(|file| file["tags"] = json!([format!("a{hidden}b")])), "tags: ", "hidden character");
        // On its own too, where trimming would leave nothing to look at.
        for field in ["name", "author", "artist", "description"] {
            one(&changed(|file| file[field] = hidden.to_string().into()), field, "hidden character");
        }
        one(&changed(|file| file["tags"] = json!([hidden.to_string()])), "tags: ", "hidden character");
    }
}

/// Whatever a file holds, what is said of it is one short line with nothing hidden in it.
#[test]
fn a_fault_is_safe_to_print() {
    let nasty = format!("x\r\n::error::\u{1b}[2J\u{202e}\u{2028}{}", "y".repeat(5_000));
    let mut files: Vec<String> = Vec::new();
    for field in FIELDS {
        let mut file = good("nam-cab-loader");
        file[field] = nasty.as_str().into();
        files.push(file.to_string());
    }
    let mut file = good("utility");
    file[&nasty] = 1.into();
    files.push(file.to_string());
    let mut file = good("utility");
    file["params"][&nasty] = 1.into();
    file["tags"] = json!([nasty, nasty]);
    files.push(file.to_string());
    let key = Value::from(nasty.as_str());
    files.push(format!("{{{key}: 1, {key}: 1}}"));
    for file in files {
        let faults = told(&file);
        assert!(!faults.is_empty(), "{file}");
        for fault in faults {
            assert!(!fault.chars().any(|c| c.is_control() || is_hidden(c)), "{fault:?}");
            assert!(fault.chars().count() < 400, "{fault}");
        }
    }
}

#[test]
fn a_file_with_thousands_of_faults_is_told_in_a_few_lines() {
    let faults = changed(|file| {
        for n in 0..5_000 {
            file["params"][format!("p{n}")] = 0.into();
        }
    });
    assert_eq!(faults.len(), MAX_FAULTS + 1);
    assert_eq!(faults.last().unwrap(), "file: 4980 more faults");
}

/// The website reads this file and refuses a preset by the same limits. It changes with a device's
/// parameters, never with a new preset.
#[test]
fn the_websites_rules_are_the_devices_of_today() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide-data/preset-rules.json");
    let rules = preset_rules();
    if std::env::var_os("SUHINA_BLESS").is_some() {
        std::fs::write(&path, &rules).unwrap();
    }
    let kept = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert!(
        kept == rules,
        "docs/guide-data/preset-rules.json is not up to date: run SUHINA_BLESS=1 cargo test -p suhina-device-registry \
         the_websites_rules and commit the file"
    );

    let read: Value = serde_json::from_str(&rules).unwrap();
    assert_eq!(read["schema"], 1);
    assert_eq!(read["presetVersions"], json!([3, 4]));
    assert_eq!((&read["maxFileBytes"], &read["maxFiles"]), (&json!(60_000), &json!(20)));
    assert_eq!(
        read["text"],
        json!({ "name": 64, "author": 64, "artist": 64, "description": 500, "tag": 32, "tags": 8 }),
        "the website's form is built on these"
    );
    let devices = read["devices"].as_array().unwrap();
    assert_eq!(devices.len(), DEVICES.len());
    for (device, info) in devices.iter().zip(DEVICES) {
        assert_eq!(device["id"], *info.id);
        let params = device["params"].as_array().unwrap();
        assert_eq!(params.len(), info.params.len(), "{}", info.id);
        for (param, known) in params.iter().zip(info.params.iter()) {
            assert_eq!(param["id"], *known.id);
            assert_eq!((param["min"].as_f64(), param["max"].as_f64()), {
                let (min, max) = range(info, known);
                (Some(min), Some(max))
            });
        }
    }
    for (key, _, text) in STOCK {
        let file: Value = serde_json::from_str(text).unwrap();
        let device = devices.iter().find(|device| device["id"] == file["device"]).unwrap();
        let named = &file["file"];
        assert!(named.is_null() || device["files"].as_array().unwrap().contains(named), "{key}");
    }
}
