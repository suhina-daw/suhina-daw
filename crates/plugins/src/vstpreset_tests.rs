// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const ID: &str = "0123456789ABCDEF0123456789abcdef";

#[test]
fn a_written_preset_reads_back_with_both_states() {
    let file = write(ID, b"component state", Some(b"controller")).unwrap();
    let preset = read(&file).unwrap();
    assert_eq!(preset.class_id, ID);
    assert_eq!(preset.component, b"component state");
    assert_eq!(preset.controller, Some(&b"controller"[..]));
    assert!(preset_shaped(&file));
}

#[test]
fn a_preset_without_a_controller_state_has_none() {
    let file = write(ID, b"only this", None).unwrap();
    let preset = read(&file).unwrap();
    assert_eq!(preset.component, b"only this");
    assert_eq!(preset.controller, None);
}

#[test]
fn the_layout_is_the_documented_one() {
    let file = write(ID, b"abc", None).unwrap();
    assert_eq!(&file[..4], b"VST3");
    assert_eq!(&file[4..8], &1i32.to_le_bytes());
    assert_eq!(&file[8..40], ID.as_bytes());
    assert_eq!(&file[40..48], &51i64.to_le_bytes(), "the list follows the header and the three bytes");
    assert_eq!(&file[48..51], b"abc");
    assert_eq!(&file[51..55], b"List");
    assert_eq!(&file[55..59], &1i32.to_le_bytes());
    assert_eq!(&file[59..63], b"Comp");
    assert_eq!(&file[63..71], &48i64.to_le_bytes());
    assert_eq!(&file[71..79], &3i64.to_le_bytes());
    assert_eq!(file.len(), 79);
}

#[test]
fn the_class_id_is_compared_without_regard_to_case() {
    let file = write(ID, b"x", None).unwrap();
    let preset = read(&file).unwrap();
    assert!(preset.is_for(&ID.to_ascii_lowercase()));
    assert!(preset.is_for(&ID.to_ascii_uppercase()));
    assert!(!preset.is_for("00000000000000000000000000000000"));
}

#[test]
fn chunks_that_are_not_states_are_skipped() {
    // A file with an `Info` chunk before the component's.
    let mut file = Vec::new();
    file.extend_from_slice(b"VST3");
    file.extend_from_slice(&1i32.to_le_bytes());
    file.extend_from_slice(ID.as_bytes());
    file.extend_from_slice(&(48i64 + 4 + 5).to_le_bytes());
    file.extend_from_slice(b"<xml");
    file.extend_from_slice(b"state");
    file.extend_from_slice(b"List");
    file.extend_from_slice(&2i32.to_le_bytes());
    for (id, offset, size) in [(b"Info", 48i64, 4i64), (b"Comp", 52, 5)] {
        file.extend_from_slice(id);
        file.extend_from_slice(&offset.to_le_bytes());
        file.extend_from_slice(&size.to_le_bytes());
    }
    let preset = read(&file).unwrap();
    assert_eq!(preset.component, b"state");
    assert_eq!(preset.controller, None);
}

#[test]
fn malformed_files_are_refused_without_a_panic() {
    let good = write(ID, b"component", Some(b"controller")).unwrap();
    assert!(read(b"").is_err());
    assert!(read(b"VST3").is_err());
    assert!(read(b"CcnK and so on, a VST2 program, not a preset").is_err());
    // Cut anywhere, it is refused.
    for cut in 0..good.len() {
        assert!(read(&good[..cut]).is_err(), "cut at {cut}");
    }
    // A class id that is not hex digits.
    let mut bad_id = good.clone();
    bad_id[8] = b'!';
    assert!(read(&bad_id).is_err());
    // A list offset that points outside the file, is negative, or lies inside the header.
    for offset in [i64::MAX, -1, 0, 8] {
        let mut bad = good.clone();
        bad[40..48].copy_from_slice(&offset.to_le_bytes());
        assert!(read(&bad).is_err(), "list at {offset}");
    }
    // An entry count that is negative or huge.
    let list = good.len() - (8 + 2 * 20);
    for count in [-1i32, i32::MAX] {
        let mut bad = good.clone();
        bad[list + 4..list + 8].copy_from_slice(&count.to_le_bytes());
        assert!(read(&bad).is_err(), "{count} entries");
    }
    // A chunk whose offset or size reaches outside the file.
    for (field, value) in [(4usize, i64::MAX), (4, -1), (12, i64::MAX), (12, -1)] {
        let mut bad = good.clone();
        let at = list + 8 + field;
        bad[at..at + 8].copy_from_slice(&value.to_le_bytes());
        assert!(read(&bad).is_err(), "field {field} = {value}");
    }
    // No component state at all.
    let mut none = good.clone();
    none[list + 8..list + 12].copy_from_slice(b"Info");
    assert!(read(&none).is_err());
}

#[test]
fn a_class_id_that_is_not_32_hex_digits_is_not_written() {
    assert!(write("short", b"x", None).is_err());
    assert!(write("zz23456789ABCDEF0123456789abcdef", b"x", None).is_err());
}
