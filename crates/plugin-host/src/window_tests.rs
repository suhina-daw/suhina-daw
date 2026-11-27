// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A shortcut's key is sent by the name the app's key map reads: the letters, the digits of both
/// rows, the function keys and the named keys; a modifier or an unknown code is no key.
#[test]
fn shortcut_keys_are_named_as_the_key_map_names_them() {
    let name = |code: u8| shortcut_key_name(code);
    assert_eq!(name(b'S').as_deref(), Some("S"));
    assert_eq!(name(b'0').as_deref(), Some("0"));
    assert_eq!(name(0x63).as_deref(), Some("3"), "the number pad's 3");
    assert_eq!(name(0x70).as_deref(), Some("F1"));
    assert_eq!(name(0x78).as_deref(), Some("F9"));
    assert_eq!(name(0x87).as_deref(), Some("F24"));
    assert_eq!(name(0x09).as_deref(), Some("Tab"));
    assert_eq!(name(0x26).as_deref(), Some("Up"));
    assert_eq!(name(0xBB).as_deref(), Some("Plus"));
    assert_eq!(name(0x6D).as_deref(), Some("Minus"), "the number pad's minus");
    for modifier in [0x10, 0x11, 0x12, 0x5B, 0xA0, 0xA2, 0xA4] {
        assert_eq!(name(modifier), None, "{modifier:#x}");
    }
    assert_eq!(name(0xFF), None);
}

/// Ctrl or Alt with a key, a function key and Tab are the app's; a plain key, Shift with one,
/// Ctrl+Space, Alt+F4 and Alt+Tab stay with the plug-in.
#[test]
fn which_keys_in_an_editor_window_are_the_apps() {
    let app = |key: u8, ctrl: bool, shift: bool, alt: bool| shortcut_press(key, ctrl, shift, alt, false);
    let s = app(b'S', true, false, false).expect("Ctrl+S");
    assert_eq!((s.key.as_str(), s.ctrl, s.shift, s.alt), ("S", true, false, false));
    assert!(app(b'Z', true, true, false).is_some(), "Ctrl+Shift+Z");
    assert!(app(b'E', false, false, true).is_some(), "Alt+E");
    assert!(app(0x78, false, false, false).is_some(), "F9");
    assert!(app(0x09, false, true, false).is_some(), "Shift+Tab");
    assert!(app(0x09, true, false, false).is_some(), "Ctrl+Tab");
    assert!(app(b'A', false, false, false).is_none(), "a plain letter");
    assert!(app(0x2E, false, false, false).is_none(), "Delete");
    assert!(app(0x26, false, true, false).is_none(), "Shift+Up");
    assert!(app(0x20, true, false, false).is_none(), "Ctrl+Space");
    assert!(app(0x73, false, false, true).is_none(), "Alt+F4");
    assert!(app(0x09, false, false, true).is_none(), "Alt+Tab");
    assert!(app(0x11, true, false, false).is_none(), "Ctrl alone");
}

/// The shortcuts caught are taken once, in the order they came.
#[cfg(windows)]
#[test]
fn caught_shortcuts_are_taken_once_in_order() {
    let press = |key: &str| suhina_plugins::protocol::ShortcutPress {
        key: key.into(),
        ctrl: true,
        shift: false,
        alt: false,
        repeat: false,
    };
    caught_shortcut(press("S"));
    caught_shortcut(press("Z"));
    let taken: Vec<String> = take_shortcut_keys().into_iter().map(|p| p.key).collect();
    assert_eq!(taken, ["S", "Z"]);
    assert!(take_shortcut_keys().is_empty());
}
