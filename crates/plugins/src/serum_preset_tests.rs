// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Synthetic CBOR only. No plug-in or third-party preset is needed.

#![allow(clippy::unwrap_used)]

use super::*;

fn preset(raw: &[u8]) -> Vec<u8> {
    let frame = compress_to_vec(raw, CompressionLevel::Fastest);
    let meta = json!({
        "fileType": "SerumPreset", "product": "Serum2", "version": 10.0,
        "productVersion": "2.1.4", "presetName": "Test", "hash": checksum(&frame),
    });
    let header = serde_json::to_vec(&meta).unwrap();
    let mut file = MAGIC.to_vec();
    file.extend_from_slice(&(header.len() as u64).to_le_bytes());
    file.extend_from_slice(&header);
    file.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    file.extend_from_slice(&2u32.to_le_bytes());
    file.extend_from_slice(&frame);
    file
}

fn root() -> Map {
    let mut map = Map::default();
    map.add("version", b"\xfa\x41\x20\x00\x00").unwrap();
    map.add("productVersion", b"\x652.1.4").unwrap();
    map.add("presetName", b"\x64Test").unwrap();
    map.add("fileType", b"\x6bSerumPreset").unwrap();
    map
}

#[test]
fn separate_states_preserve_the_sound_and_give_the_editor_its_names() {
    let mut arp = Map::default();
    arp.add("plainParams", b"\x67default").unwrap();
    let mut knob = Map::default();
    knob.add("name", b"\x64Knob").unwrap();
    let params = b"\xa1\x64gain\xfa\x3f\x00\x00\x00";
    knob.add("plainParams", params).unwrap();
    let mut raw = root();
    raw.add("Macro0", &knob.finish()).unwrap();
    raw.add("Arp0", &arp.finish()).unwrap();
    raw.add("blob", b"\x43\x01\xff\x00").unwrap();
    let state = read(&preset(&raw.finish())).unwrap();
    let (meta, data) = unpack(&state.data).unwrap();
    assert_eq!(meta["component"], "processor");
    assert_eq!(meta["version"], 10.0);
    let sound = fields(&data).unwrap();
    assert_eq!(sound["component"], b"\x69processor");
    assert_eq!(sound["blob"], b"\x43\x01\xff\x00");
    assert!(!sound.contains_key("presetName"));
    assert!(!sound.contains_key("fileType"));
    let arp = fields(sound["Arp0"]).unwrap();
    assert_eq!(arp["activeClip"], &[0]);
    assert_eq!(arp["plainParams"], &[0xa0]);
    let knob = fields(sound["Macro0"]).unwrap();
    assert!(!knob.contains_key("name"));
    assert_eq!(knob["plainParams"], params);
    let (meta, data) = unpack(state.controller.as_deref().unwrap()).unwrap();
    assert_eq!(meta["component"], "controller");
    assert_eq!(meta["presetName"], "Test");
    let panel = fields(&data).unwrap();
    assert_eq!(panel["component"], b"\x6acontroller");
    assert_eq!(panel["presetName"], b"\x64Test");
    assert_eq!(fields(panel["Macro0"]).unwrap()["name"], b"\x64Knob");
    assert!(!panel.contains_key("blob"));
    assert!(read(&state.data).is_err());
}

#[test]
fn lengths_versions_checksums_and_framing_are_checked() {
    let file = preset(&root().finish());
    assert!(read(&file).is_ok());
    for end in 0..file.len() {
        assert!(read(&file[..end]).is_err());
    }
    let at = 17 + u64::from_le_bytes(file[9..17].try_into().unwrap()) as usize;
    for offset in [0, 15, at, at + 4, file.len() - 1] {
        let mut bad = file.clone();
        bad[offset] ^= 0x80;
        assert!(read(&bad).is_err());
    }
    let mut bad = file;
    bad[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(read(&bad).is_err());
}

#[test]
fn refuse_duplicate_keys_excessive_nesting_bad_lengths_and_trailing_data() {
    for invalid in [
        &b"\xa2\x61x\x01\x61x\x02"[..],
        b"\xa1\x61x\x5b\xff\xff\xff\xff\xff\xff\xff\xff",
        b"\xa1\x61x\x9f\xff",
        b"\xa0\x00",
        b"\xa1\x61x\xc0\x00",
        b"\xa1\x61x\x61\xff",
        b"\xb9\x10\x01",
    ] {
        assert!(fields(invalid).is_err());
    }
    let mut deep = vec![0x81; 40];
    deep.push(0);
    let mut raw = root();
    raw.add("deep", &deep).unwrap();
    assert!(read(&preset(&raw.finish())).is_err());
}
