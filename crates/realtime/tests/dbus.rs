// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Exercise the D-Bus header decoder shared by rtkit and AccessKit (RUSTSEC-2026-0724).
#![cfg(target_os = "linux")]

use zbus::message::{Flags, Header, Type};
use zbus::zvariant::{LE, Value, serialized::Context, to_bytes};

#[test]
fn unknown_fields_leave_known_fields_readable() {
    // A method return with extension fields on either side of the reply serial (code 5).
    let fields = vec![(10u8, Value::from("extension")), (5, Value::from(42u32)), (255, Value::from(7u8))];
    let wire = (b'l', Type::MethodReturn, 0u8, 1u8, 0u32, 1u32, fields);
    let bytes = to_bytes(Context::new_dbus(LE, 0), &wire).unwrap();
    let (header, read) = bytes.deserialize::<Header>().unwrap();
    assert_eq!(header.reply_serial().unwrap().get(), 42);
    assert_eq!(read, bytes.len());
}

#[test]
fn repeated_extensions_consume_the_whole_variant() {
    let fields =
        vec![(42u8, Value::from(vec![1u32, 2, 3])), (42, Value::from(("extra", 7u64))), (5, Value::from(42u32))];
    let wire = (b'l', Type::MethodReturn, 0u8, 1u8, 0u32, 1u32, fields);
    let bytes = to_bytes(Context::new_dbus(LE, 0), &wire).unwrap();
    let (header, _) = bytes.deserialize::<Header>().unwrap();
    assert_eq!(header.reply_serial().unwrap().get(), 42);
}

#[test]
fn truncated_extension_is_an_error() {
    let fields = vec![(5u8, Value::from(42u32)), (10, Value::from(1u64))];
    let wire = (b'l', Type::MethodReturn, 0u8, 1u8, 0u32, 1u32, fields);
    let bytes = to_bytes(Context::new_dbus(LE, 0), &wire).unwrap();
    assert!(bytes.slice(..bytes.len() - 1).deserialize::<Header>().is_err());
}

#[test]
fn unknown_flag_keeps_the_known_flags() {
    let fields = vec![(5u8, Value::from(42u32))];
    let wire = (b'l', Type::MethodReturn, 0x82u8, 1u8, 0u32, 1u32, fields);
    let bytes = to_bytes(Context::new_dbus(LE, 0), &wire).unwrap();
    let (header, _) = bytes.deserialize::<Header>().unwrap();
    assert_eq!(header.primary().flags(), Flags::NoAutoStart);
}

#[test]
fn reserved_code_and_invalid_reply_serial_still_fail() {
    for (code, serial) in [(0u8, 42u32), (5, 0)] {
        let wire = (b'l', Type::MethodReturn, 0u8, 1u8, 0u32, 1u32, vec![(code, Value::from(serial))]);
        let bytes = to_bytes(Context::new_dbus(LE, 0), &wire).unwrap();
        assert!(bytes.deserialize::<Header>().is_err());
    }
}
