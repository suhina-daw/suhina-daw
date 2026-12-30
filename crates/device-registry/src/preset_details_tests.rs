// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::json;

use super::*;
use crate::{PRESET_VERSION, preset, preset_details, set_preset_details, write_preset_file};

fn details() -> PresetDetails {
    PresetDetails {
        author: "Aino".into(),
        artist: "Night Bus".into(),
        description: "For a dry vocal. Turn Gain down first.".into(),
        tags: vec!["vocal".into(), "warm".into()],
    }
}

#[test]
fn details_round_trip_through_a_preset_file_and_leave_its_sound_alone() {
    let plain = write_preset_file("utility", "Mine", None, &[("gain", -6.0)]).unwrap();
    assert_eq!(preset_details(&plain).unwrap(), PresetDetails::default());
    let told = set_preset_details(&plain, &details()).unwrap();
    assert_eq!(preset_details(&told).unwrap(), details());
    assert_eq!(preset(&told, 1).unwrap(), preset(&plain, 1).unwrap(), "name, values and file are the same");
    // Taking them away again gives the file as it was: an empty field is left out.
    assert_eq!(set_preset_details(&told, &PresetDetails::default()).unwrap(), plain);
}

/// An EQ preset of version 1 holds its cuts another way: editing its texts writes the version its
/// values are in now, and it sounds the same.
#[test]
fn telling_about_an_older_preset_moves_its_values_with_its_version() {
    let old = json!({ "format": "suhina-preset", "version": 1, "device": "eq", "role": "effect", "name": "Old",
        "author": "someone", "params": { "a1On": 1.0, "a1Type": 0.0, "a1Frequency": 90.0 } });
    let old = serde_json::to_vec(&old).unwrap();
    assert_eq!(preset_details(&old).unwrap().author, "someone", "every version's details are read");
    let told = set_preset_details(&old, &details()).unwrap();
    let file: Value = serde_json::from_slice(&told).unwrap();
    assert_eq!(file["version"], PRESET_VERSION);
    assert_eq!(preset(&told, 1).unwrap(), preset(&old, 1).unwrap());
}

/// A field a newer Suhina of the same version added is not lost by editing the texts here.
#[test]
fn what_the_reader_does_not_know_stays_in_the_file() {
    let plain = write_preset_file("utility", "Mine", None, &[]).unwrap();
    let mut file: Value = serde_json::from_slice(&plain).unwrap();
    file["params"]["later"] = json!(0.5);
    file["note"] = json!("kept");
    let told = set_preset_details(&serde_json::to_vec(&file).unwrap(), &details()).unwrap();
    let file: Value = serde_json::from_slice(&told).unwrap();
    assert_eq!((&file["params"]["later"], &file["note"]), (&json!(0.5), &json!("kept")));
}

#[test]
fn a_text_over_its_limit_is_refused_by_name_and_one_at_it_is_not() {
    let at = PresetDetails {
        author: "ä".repeat(64),
        artist: "ö".repeat(64),
        description: "å".repeat(500),
        tags: (0..8).map(|n| format!("{n}{}", "t".repeat(31))).collect(),
    };
    assert_eq!(at.checked().unwrap(), at, "characters are counted, not bytes");
    for (over, says) in [
        (PresetDetails { author: "a".repeat(65), ..details() }, "author"),
        (PresetDetails { artist: "a".repeat(65), ..details() }, "artist name"),
        (PresetDetails { description: "a".repeat(501), ..details() }, "description"),
        (PresetDetails { tags: vec!["a".repeat(33)], ..details() }, "tag"),
        (PresetDetails { tags: (0..9).map(|n| n.to_string()).collect(), ..details() }, "tags"),
    ] {
        let error = over.checked().unwrap_err();
        assert!(error.contains(says), "{error}");
    }
}

#[test]
fn hidden_characters_line_breaks_and_repeated_tags_are_taken_out() {
    let given = PresetDetails {
        author: " A\u{200B}ino\u{202E} ".into(),
        artist: "\u{FEFF}".into(),
        description: "One\nline\u{0}\there".into(),
        tags: vec!["Warm".into(), " ".into(), "warm".into(), "low end".into()],
    };
    let clean = given.checked().unwrap();
    assert_eq!(
        clean,
        PresetDetails {
            author: "Aino".into(),
            artist: String::new(),
            description: "One line here".into(),
            tags: vec!["Warm".into(), "low end".into()],
        }
    );
    assert_eq!(clean.maker(), "Aino", "with no artist name the author is shown");
}

/// A file from anywhere is read for its sound: its words are cut or left out, never a reason to
/// refuse it.
#[test]
fn a_reader_cuts_what_is_too_long_and_passes_over_what_is_no_text() {
    let plain = write_preset_file("utility", "Mine", None, &[]).unwrap();
    let mut file: Value = serde_json::from_slice(&plain).unwrap();
    file["author"] = json!("a".repeat(5000));
    file["artist"] = json!(7);
    file["description"] = json!(["no"]);
    file["tags"] = json!([1, "b".repeat(400), null, "c", "d", "e", "f", "g", "h", "i", "j"]);
    let read = preset_details(&serde_json::to_vec(&file).unwrap()).unwrap();
    assert_eq!(read.author.chars().count(), MAX_PRESET_NAME);
    assert_eq!((read.artist.as_str(), read.description.as_str()), ("", ""));
    assert_eq!(read.tags.len(), MAX_PRESET_TAGS);
    assert!(read.tags.iter().all(|tag| tag.chars().count() <= MAX_PRESET_TAG));
    read.checked().unwrap();
}

#[test]
fn a_file_that_is_no_device_preset_has_no_details_to_set() {
    assert!(set_preset_details(b"{}", &details()).is_err());
    assert!(set_preset_details(b"\xf0\x43", &details()).is_err());
    let later = json!({ "format": "suhina-preset", "version": PRESET_VERSION + 1, "device": "utility" });
    assert!(set_preset_details(&serde_json::to_vec(&later).unwrap(), &details()).is_err());
}

#[test]
fn a_presets_name_is_at_most_64_characters() {
    assert!(write_preset_file("utility", &"n".repeat(64), None, &[]).is_ok());
    assert!(write_preset_file("utility", &"n".repeat(65), None, &[]).unwrap_err().contains("64"));
}
