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
    let app = |key: u8, ctrl: bool, shift: bool, alt: bool| shortcut_press(key, (ctrl, shift, alt), false, false, None);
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

/// A key with AltGr types a character in the plug-in (`@`, `{`, `€` on a Finnish or German layout),
/// though it comes with Ctrl and Alt held: it never runs a shortcut.
#[test]
fn altgr_keys_stay_with_the_plug_in() {
    for key in [b'2', b'7', b'0', b'E', 0xDB] {
        assert!(shortcut_press(key, (true, false, true), true, false, None).is_none(), "AltGr with {key:#x}");
        assert!(shortcut_press(key, (true, true, true), true, false, None).is_none(), "AltGr+Shift with {key:#x}");
    }
    assert!(shortcut_press(b'E', (true, false, true), false, false, None).is_some(), "Ctrl+Alt+E without AltGr");
}

/// Once the app has said which of its shortcuts the windows pass on, only those go to it: Ctrl+R
/// and F2, which would act on what it has selected behind the plug-in, stay with the plug-in.
#[test]
fn only_the_keys_the_app_passes_on_are_its() {
    use suhina_plugins::protocol::KeyChord;
    let chord = |key: &str, ctrl: bool, shift: bool| KeyChord { key: key.into(), ctrl, shift, alt: false };
    let keys =
        [chord("S", true, false), chord("Z", true, false), chord("F9", false, false), chord("Tab", false, false)];
    let app = |key: u8, ctrl: bool, shift: bool| shortcut_press(key, (ctrl, shift, false), false, false, Some(&keys));
    assert!(app(b'S', true, false).is_some(), "Ctrl+S saves");
    assert!(app(b'Z', true, false).is_some(), "Ctrl+Z undoes");
    assert!(app(0x78, false, false).is_some(), "F9 records");
    assert!(app(0x09, false, false).is_some(), "Tab switches the view");
    assert!(app(b'R', true, false).is_none(), "Ctrl+R stays with the plug-in");
    assert!(app(0x71, false, false).is_none(), "F2 stays with the plug-in");
    assert!(app(b'Z', true, true).is_none(), "Ctrl+Shift+Z is another key, passed on only when named");
    assert!(app(b'A', false, false).is_none(), "a plain letter still stays");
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

/// The title bar over an editor's window: at the left the shortcuts button (a keyboard) and the
/// title's room beside it up to the logo, Suhina's logo in the middle of the window, and the
/// window's buttons at the right, the system's width each: Close, and Maximize only for an editor
/// that can be resized; no Minimize. All of it scales with the window.
#[test]
fn the_title_bar_puts_the_shortcuts_and_title_left_the_logo_in_the_middle_and_the_buttons_right() {
    let bar = panel_layout(600, 96, false);
    assert_eq!(bar.height, 32);
    assert_eq!(bar.shortcuts, Area { x: 0, y: 0, width: 46, height: 32 }, "at the left edge, as Close at the right");
    let logo_width = (14.0 * suhina_brand::aspect()).round() as i32;
    assert_eq!(bar.logo, Area { x: (600 - logo_width) / 2, y: 9, width: logo_width, height: 14 });
    assert_eq!(bar.title, Area { x: 46 + 8, y: 0, width: bar.logo.x - 10 - (46 + 8), height: 32 });
    assert_eq!(bar.close, Area { x: 600 - 46, y: 0, width: 46, height: 32 });
    assert_eq!(bar.maximize, None, "an editor that cannot be resized");
    let resizable = panel_layout(600, 96, true);
    assert_eq!(resizable.maximize.map(|m| m.x), Some(600 - 2 * 46));
    // At 150 % everything is half again as large.
    let large = panel_layout(900, 144, true);
    assert_eq!((large.height, large.close.width, large.shortcuts.width, large.logo.height), (48, 69, 69, 21));
    // A window too narrow for the logo leaves it out and gives the title the room up to the
    // window's buttons.
    let narrow = panel_layout(150, 96, false);
    assert_eq!(narrow.logo.width, 0);
    assert_eq!(narrow.title.x + narrow.title.width, narrow.close.x - 10);
}

/// What a press lands on: each button, and nothing over the title or the logo, which move the
/// window.
#[test]
fn a_press_lands_on_the_part_under_it() {
    let bar = panel_layout(600, 96, true);
    assert_eq!(bar.part_at(bar.close.x + 5, 5), Some(Part::Close));
    assert_eq!(bar.part_at(bar.maximize.map_or(0, |m| m.x) + 5, 5), Some(Part::Maximize));
    assert_eq!(bar.part_at(bar.shortcuts.x + 2, bar.shortcuts.y + 2), Some(Part::Shortcuts));
    assert_eq!(bar.part_at(bar.logo.x + 2, bar.logo.y + 2), None, "the logo");
    assert_eq!(bar.part_at(bar.title.x + 5, 10), None, "the title");
    assert_eq!(panel_layout(600, 96, false).part_at(600 - 2 * 46 + 5, 5), None, "no Minimize");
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
