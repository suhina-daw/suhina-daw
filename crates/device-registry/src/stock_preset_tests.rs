// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What every stock preset must pass (ADR 0014 › 5): these run on each file of `presets/`, so a
//! new preset is checked with nothing to add here. Everything wrong is reported in one run, by
//! file.

use suhina_device_api::conformance::test_signal;
use suhina_device_api::{NoteEvent, ProcessContext, Role};

use super::stock_files::{self, StockFile, keyed, preset_name};
use super::*;

const RATE: u32 = 48_000;
/// Frames a device processes at a time.
const BLOCK: usize = 512;
/// How long a preset is rendered, in seconds: an instrument's note is held for all but the last.
const SECONDS: usize = 4;
/// The peak of the noise and tone an effect gets, -13 dBFS, which leaves room for a preset that
/// turns up.
const INPUT: f32 = 0.224;
/// The quietest peak that counts as heard, -50 dBFS.
const HEARD: f32 = 0.003;
/// The note an instrument holds: middle C, which every bowed string reaches.
const NOTE: u8 = 60;

/// What is wrong with the preset file at `path` whose key is `key` and whose text is `text`, each
/// fault naming its field; empty for one that can ship.
fn faults(key: &str, path: &str, text: &str) -> Vec<String> {
    let (preset, details) = match read_preset_file(text.as_bytes()) {
        Ok(read) => read,
        Err(e) => return vec![e],
    };
    let mut faults = Vec::new();
    if text.len() > MAX_PRESET_BYTES {
        faults.push(format!("the file is over {} KiB", MAX_PRESET_BYTES / 1024));
    }
    let device = key.split('/').next().unwrap();
    if preset.device != device {
        faults.push(format!("device is {:?}, and the file lies in presets/{device}", preset.device));
    }
    let named = path.rsplit('/').next().and_then(|file| preset_name(device, file));
    if named != Some(&preset.name) {
        faults.push(format!("name is {:?}, and the file is named after {:?}", preset.name, named.unwrap_or_default()));
    }
    if let Err(e) = check_preset_name(&preset.name) {
        faults.push(format!("name: {e}"));
    }
    if DEVICES.iter().any(|device| device.name.eq_ignore_ascii_case(&preset.name)) {
        faults.push(format!("name is {:?}, a device's own: the two would look the same in a list", preset.name));
    }
    if details.author.is_empty() {
        faults.push("author: a stock preset says who made it".into());
    }
    if details.tags.is_empty() {
        faults.push("tags: a stock preset has at least one".into());
    }
    let file: serde_json::Value = serde_json::from_str(text).unwrap();
    // The reader cuts and cleans a text; a file that ships holds it as it is shown.
    let mut shown = file.clone();
    details.write(shown.as_object_mut().unwrap());
    for field in ["author", "artist", "description", "tags"] {
        let given = &file[field];
        let empty = given == "" || given.as_array().is_some_and(Vec::is_empty);
        if !empty && shown[field] != *given {
            faults.push(format!("{field}: too long, or with hidden characters, empty or repeated parts"));
        }
    }
    let values = file["params"].as_object().unwrap();
    for (id, read) in &preset.params {
        match values.get(*id).and_then(serde_json::Value::as_f64) {
            None => faults.push(format!("params: {id} is missing")),
            Some(value) if value != *read => faults.push(format!("params: {id} is {value}, which is read as {read}")),
            Some(_) => {}
        }
    }
    for id in values.keys().filter(|id| !preset.params.iter().any(|(known, _)| known == id)) {
        faults.push(format!("params: {} has no {id}", preset.device));
    }
    match peak(&preset) {
        Err(e) => faults.push(e),
        Ok(peak) if peak < HEARD => faults.push(format!("it renders silence: a peak of {:.1} dBFS", decibels(peak))),
        Ok(peak) if peak > 1.0 => {
            faults.push(format!("it renders over full scale: a peak of {:+.1} dBFS", decibels(peak)));
        }
        Ok(_) => {}
    }
    faults
}

fn decibels(level: f32) -> f32 {
    20.0 * level.log10()
}

/// The highest sample of what the preset plays, built as the engine builds a device
/// (`slot_factory.rs`): an effect on noise and a low tone, an instrument on a held note. A MIDI
/// effect has no sound of its own, so its peak is 1 when it plays a note and 0 when it plays none.
fn peak(preset: &Preset) -> Result<f32, String> {
    let asset = match preset.file.as_deref() {
        None => None,
        Some(file) => {
            let (device, name) = builtin_file_key_parts(file)
                .ok_or_else(|| format!("file is {file:?}, and a stock preset's is builtin:<device id>/<file name>"))?;
            Some(load_builtin_file(device, name, RATE).map_err(|e| format!("file is {file:?}: {e}"))?)
        }
    };
    let mut device =
        create_with(preset.device, f64::from(RATE), asset.as_ref()).ok_or("the device is not made at 48 kHz")?;
    if let Some(instrument) = &preset.instrument {
        if instrument.sample.is_some() || instrument.model.is_some() {
            return Err("instrument: a stock preset brings no sample or model file of its own".into());
        }
        if let Some(profile) = &instrument.profile {
            device.load_model_state(&profile.encode()).map_err(|e| format!("instrument: {e}"))?;
        }
    }
    let info = device.info().clone();
    for (id, value) in &preset.params {
        device.set_param(info.param_index(id).unwrap(), *value);
    }
    device.built();
    device.reset();

    let frames = SECONDS * RATE as usize;
    let released = frames - RATE as usize;
    let mut buffer = match info.role {
        Role::Effect => {
            let signal = test_signal(frames);
            let level = INPUT / highest(&signal);
            signal.iter().map(|sample| sample * level).collect()
        }
        Role::Instrument | Role::MidiEffect => vec![0.0; frames * 2],
    };
    // A MIDI effect gets every key: it may let only one of them through.
    let keys = if info.role == Role::MidiEffect { 0..=127 } else { NOTE..=NOTE };
    let mut played = false;
    for (n, block) in buffer.chunks_mut(BLOCK * 2).enumerate() {
        let frame = n * BLOCK;
        let context = ProcessContext { tempo: 120.0, beat: frame as f64 / f64::from(RATE) * 2.0, playing: true };
        let mut notes = Vec::new();
        if frame == 0 {
            notes.extend(keys.clone().map(|key| (0, NoteEvent::On { key, velocity: 0.8 })));
        } else if (frame..frame + BLOCK).contains(&released) {
            notes.extend(keys.clone().map(|key| (0, NoteEvent::Off { key, velocity: 0.0 })));
        }
        match info.role {
            Role::Effect => device.process(&context, block),
            Role::Instrument => {
                device.set_context(&context);
                notes.iter().for_each(|(_, note)| device.event(*note));
                device.process(&context, block);
            }
            Role::MidiEffect => {
                let mut out = [(0, NoteEvent::AllNotesOff); 256];
                let written = device.process_events(&context, BLOCK, &notes, &mut out);
                played |= out[..written].iter().any(|(_, note)| matches!(note, NoteEvent::On { .. }));
            }
        }
    }
    if info.role == Role::MidiEffect {
        return Ok(if played { 1.0 } else { 0.0 });
    }
    if buffer.iter().any(|sample| !sample.is_finite()) {
        return Err("it renders a value that is not a number".into());
    }
    Ok(highest(&buffer))
}

fn highest(samples: &[f32]) -> f32 {
    samples.iter().map(|sample| sample.abs()).fold(0.0, f32::max)
}

/// Every fault of the stock presets, each with its file's name in front.
#[test]
fn every_stock_preset_can_ship() {
    let wrong: Vec<String> = STOCK
        .iter()
        .flat_map(|(key, path, text)| faults(key, path, text).into_iter().map(move |fault| format!("{path}: {fault}")))
        .collect();
    assert!(wrong.is_empty(), "\n{}\n", wrong.join("\n"));
    assert_eq!(stock_presets().len(), STOCK.len(), "every file is a preset the app lists");
}

/// The build ran again after the last change to the folder.
#[test]
fn every_file_in_the_folder_is_built_in() {
    let files = stock_files::find(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../presets")).unwrap();
    let built: Vec<StockFile> =
        STOCK.iter().map(|(key, path, _)| StockFile { key: (*key).into(), path: (*path).into() }).collect();
    assert_eq!(built, files);
}

/// Pins and recent items keep a preset's key, so the keys from before the build listed the files
/// itself stay. A new preset needs no line here.
#[test]
fn the_first_stock_presets_keep_their_keys() {
    for key in [
        "eq/vocal-clean-up",
        "eq/kick-punch",
        "eq/bass-room",
        "eq/mid-side-widening",
        "eq/gentle-master-tilt",
        "eq/de-esser",
        "eq/resonance-tamer",
        "eq/telephone",
        "fm-synth/warm-fm-bass",
        "fm-synth/drawbar-organ",
        "fm-synth/struck-fm-keys",
        "fm-synth/wide-trance-pad",
        "fm-synth/slow-warm-pad",
        "subtractive/warm-poly-pad",
        "subtractive/round-bass",
        "subtractive/glass-keys",
        "subtractive/wide-unison-lead",
        "subtractive/crisp-stereo-pluck",
        "nam-amp-modeler/bright-clean",
        "nam-amp-modeler/tight-high-gain",
        "nam-amp-modeler/warm-crunch",
        "nam-amp-modeler/dark-lead",
        "nam-amp-modeler/clean-boost",
        "nam-cab-loader/rumble-cut",
        "nam-cab-loader/dark-cabinet",
        "nam-cab-loader/bright-cabinet",
        "nam-cab-loader/mid-dip",
        "nam-cab-loader/second-cab",
    ] {
        assert!(stock_preset(key).is_some(), "{key}");
    }
}

fn files(names: &[(&str, &str)]) -> Vec<(String, String)> {
    names.iter().map(|(device, file)| (device.to_string(), file.to_string())).collect()
}

#[test]
fn a_key_is_the_files_name_in_lower_case_with_hyphens() {
    let found = keyed(&files(&[
        ("eq", "Mid-Side  (Wide) No. 2!.eq.preset.suhina"),
        ("delay", "80's Echo.delay.preset.suhina"),
        ("eq", "Air.eq.preset.suhina"),
    ]))
    .unwrap();
    let keys: Vec<&str> = found.iter().map(|file| file.key.as_str()).collect();
    assert_eq!(keys, ["delay/80-s-echo", "eq/air", "eq/mid-side-wide-no-2"], "in order, whatever order they came in");
    assert_eq!(found[1].path, "presets/eq/Air.eq.preset.suhina");
}

#[test]
fn a_file_that_cannot_be_a_stock_preset_fails_the_build_by_name() {
    let twice = keyed(&files(&[
        ("eq", "Low End.eq.preset.suhina"),
        ("eq", "Air.eq.preset.suhina"),
        ("eq", "low-end.eq.preset.suhina"),
    ]))
    .unwrap_err();
    assert_eq!(
        twice,
        ["presets/eq/Low End.eq.preset.suhina and presets/eq/low-end.eq.preset.suhina: both give the key eq/low-end; \
          rename one"]
    );
    for bad in ["Air.preset.suhina", "Air.reverb.preset.suhina", ".eq.preset.suhina", "Air.eq.suhina", "notes.txt"] {
        let fault = keyed(&files(&[("eq", bad)])).unwrap_err();
        assert_eq!(
            fault,
            [format!("presets/eq/{bad}: a preset in this folder is named <preset name>.eq.preset.suhina")]
        );
    }
    let nameless = keyed(&files(&[("eq", "+++.eq.preset.suhina")])).unwrap_err();
    assert!(nameless[0].starts_with("presets/eq/+++.eq.preset.suhina: "), "{nameless:?}");
}

/// A preset beside the devices' folders and a folder inside one are faults; the README and a file
/// manager's hidden file are not.
#[test]
fn a_misplaced_file_fails_the_build_by_name() {
    let presets = std::env::temp_dir().join(format!("suhina-stock-files-{}", std::process::id()));
    std::fs::create_dir_all(presets.join("eq")).unwrap();
    for file in ["README.md", ".DS_Store", "eq/.DS_Store", "eq/Air.eq.preset.suhina"] {
        std::fs::write(presets.join(file), "").unwrap();
    }
    let good = stock_files::find(&presets);
    std::fs::write(presets.join("Low.eq.preset.suhina"), "").unwrap();
    std::fs::create_dir_all(presets.join("eq/mine")).unwrap();
    let mut bad = stock_files::find(&presets).unwrap_err();
    std::fs::remove_dir_all(&presets).unwrap();
    assert_eq!(good, Ok(vec![StockFile { key: "eq/air".into(), path: "presets/eq/Air.eq.preset.suhina".into() }]));
    bad.sort();
    assert_eq!(bad.len(), 2, "{bad:?}");
    assert!(bad[0].starts_with("presets/Low.eq.preset.suhina: "), "{bad:?}");
    assert!(bad[1].starts_with("presets/eq/mine: "), "{bad:?}");
}

/// A fault says which field is wrong: a Utility preset of one change each.
#[test]
fn a_faulty_stock_preset_is_told_by_its_field() {
    let mut good: serde_json::Value =
        serde_json::from_slice(&write_preset_file("utility", "Mine", None, &[]).unwrap()).unwrap();
    good["tags"] = serde_json::json!(["plain"]);
    good["author"] = "someone".into();
    let check = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut file = good.clone();
        change(&mut file);
        faults("utility/mine", "presets/utility/Mine.utility.preset.suhina", &file.to_string())
    };
    assert_eq!(check(&|_| {}), Vec::<String>::new());

    let first = info("utility").unwrap().params.first().unwrap();
    let id = &*first.id;
    let one = |change: &dyn Fn(&mut serde_json::Value), said: &str| {
        let faults = check(change);
        assert!(faults.len() == 1 && faults[0].contains(said), "{said}: {faults:?}");
    };
    one(&|file| file["name"] = "Other".into(), "name is \"Other\"");
    one(&|file| file["tags"] = serde_json::json!([]), "tags");
    one(&|file| file["author"] = "".into(), "author");
    one(&|file| file["description"] = "d".repeat(501).into(), "description");
    one(&|file| file["params"][id] = (first.max + 1.0).into(), id);
    one(&|file| drop(file["params"].as_object_mut().unwrap().remove(id)), &format!("{id} is missing"));
    one(&|file| file["params"]["nothing"] = 0.into(), "has no nothing");
    one(&|file| file["role"] = "instrument".into(), "effect");
    one(&|file| file["version"] = (PRESET_VERSION + 1).into(), "version");

    let mut device_name = good.clone();
    device_name["name"] = "Reverb".into();
    let as_device = faults("utility/reverb", "presets/utility/Reverb.utility.preset.suhina", &device_name.to_string());
    assert!(as_device.len() == 1 && as_device[0].contains("a device's own"), "{as_device:?}");

    let elsewhere = faults("delay/mine", "presets/delay/Mine.delay.preset.suhina", &good.to_string());
    assert!(elsewhere.iter().any(|fault| fault.contains("device is \"utility\"")), "{elsewhere:?}");
}

/// The render is what finds a preset nobody would hear and one that clips.
#[test]
fn a_silent_and_a_clipping_stock_preset_are_told() {
    let rendered = |device: &str, values: &[(&str, f64)]| {
        let mut file: serde_json::Value =
            serde_json::from_slice(&write_preset_file(device, "Mine", None, values).unwrap()).unwrap();
        file["tags"] = serde_json::json!(["plain"]);
        file["author"] = "someone".into();
        faults(&format!("{device}/mine"), &format!("presets/{device}/Mine.{device}.preset.suhina"), &file.to_string())
    };
    assert_eq!(rendered("utility", &[]), Vec::<String>::new());
    for lowest in [0.0, 61.0, 127.0] {
        let one_key = rendered("pitch", &[("lowest", lowest), ("range", 0.0)]);
        assert_eq!(one_key, Vec::<String>::new(), "it plays key {lowest} alone");
    }
    let lowest_gain = info("utility").unwrap().params.iter().find(|param| param.id == "gain").unwrap().min;
    for silent in [rendered("utility", &[("gain", lowest_gain)]), rendered("fm-synth", &[("volume", -70.0)])] {
        assert!(silent.len() == 1 && silent[0].contains("silence"), "{silent:?}");
    }
    // The input peaks at -13 dBFS, so 12 dB more fits and 14 dB does not.
    assert_eq!(rendered("utility", &[("gain", 12.0)]), Vec::<String>::new());
    for gain in [14.0, 20.0] {
        let loud = rendered("utility", &[("gain", gain)]);
        assert!(loud.len() == 1 && loud[0].contains("over full scale"), "{gain} dB: {loud:?}");
    }
}
