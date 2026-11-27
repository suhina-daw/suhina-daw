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

/// The title bar over an editor's window: the window's buttons at the right, the system's width
/// each, Maximize only for an editor that can be resized; the shortcuts button at the left; and
/// the room for the logo and the title between them. All of it scales with the window.
#[test]
fn the_title_bar_puts_the_shortcuts_left_and_the_window_buttons_right() {
    let bar = panel_layout(600, 96, false);
    assert_eq!(bar.height, 32);
    assert_eq!(bar.close, Area { x: 600 - 46, y: 0, width: 46, height: 32 });
    assert_eq!(bar.maximize, None, "an editor that cannot be resized");
    assert_eq!(bar.minimize.x, 600 - 2 * 46);
    assert_eq!((bar.shortcuts.x, bar.shortcuts.width, bar.shortcuts.height), (8, 130, 20));
    assert_eq!(bar.title.x, 8 + 130 + 8);
    assert_eq!(bar.title.x + bar.title.width, bar.minimize.x - 8);
    let resizable = panel_layout(600, 96, true);
    assert_eq!(resizable.maximize.map(|m| m.x), Some(600 - 2 * 46));
    assert_eq!(resizable.minimize.x, 600 - 3 * 46);
    // At 150 % everything is half again as large.
    let large = panel_layout(900, 144, true);
    assert_eq!((large.height, large.close.width, large.logo_height), (48, 69, 21));
    // A narrow window keeps the window's buttons; the shortcuts button gives way.
    let narrow = panel_layout(160, 96, false);
    assert!(narrow.shortcuts.x + narrow.shortcuts.width <= narrow.minimize.x, "{narrow:?}");
    assert!(narrow.title.width >= 0);
}

/// What a press lands on: each button, and nothing over the title, which moves the window.
#[test]
fn a_press_lands_on_the_part_under_it() {
    let bar = panel_layout(600, 96, true);
    assert_eq!(bar.part_at(bar.close.x + 5, 5), Some(Part::Close));
    assert_eq!(bar.part_at(bar.maximize.map_or(0, |m| m.x) + 5, 5), Some(Part::Maximize));
    assert_eq!(bar.part_at(bar.minimize.x + 5, 5), Some(Part::Minimize));
    assert_eq!(bar.part_at(bar.shortcuts.x + 2, bar.shortcuts.y + 2), Some(Part::Shortcuts));
    assert_eq!(bar.part_at(300, 10), None, "the title");
    assert_eq!(panel_layout(600, 96, false).part_at(600 - 2 * 46 + 5, 5), Some(Part::Minimize));
}

/// The logo and the title are centered in the window together, and kept in their room: pushed
/// right of the shortcuts button, and the words cut where the window's buttons start.
#[test]
fn the_logo_and_the_title_are_centered_in_their_room() {
    let room = Area { x: 146, y: 0, width: 300, height: 32 };
    // 48 + 6 + 100 = 154 wide in a 600 wide window: centered at 223.
    assert_eq!(title_place(room, 600, 48, 6, 100), (223, 277, 100));
    // Too far left for the room: it starts where the room does.
    assert_eq!(title_place(room, 300, 48, 6, 100).0, 146);
    // Wider than the room: the words are cut at its end.
    let (logo, words, width) = title_place(room, 600, 48, 6, 400);
    assert_eq!((logo, words), (146, 200));
    assert_eq!(width, 146 + 300 - 200);
}

/// The button says where the app's shortcuts pressed in the window go.
#[test]
fn the_shortcuts_button_names_where_they_go() {
    assert_eq!(shortcuts_label(true), "Shortcuts: Suhina");
    assert_eq!(shortcuts_label(false), "Shortcuts: plug-in");
}

/// The look the engine sends is the look the windows draw, and the title bar's button flips where
/// the shortcuts go at once and tells the engine, once.
#[test]
fn the_button_flips_the_shortcuts_and_tells_the_engine_once() {
    let dark = suhina_plugins::protocol::WindowLook { panel: [1, 2, 3], ..Default::default() };
    set_look(dark);
    assert_eq!(look(), dark);
    toggle_shortcuts();
    assert!(!look().shortcuts, "they stay with the plug-in now");
    assert_eq!(look().panel, [1, 2, 3], "the colors are kept");
    assert_eq!(take_shortcuts_toggled(), Some(false));
    assert_eq!(take_shortcuts_toggled(), None);
}
