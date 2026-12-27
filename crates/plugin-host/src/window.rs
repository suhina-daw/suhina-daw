// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The windows plug-ins' editors live in: plain top-level windows on the host's main thread,
//! which the plug-ins' own views are attached to. Several may be open at once, one per
//! instance whose editor is open; what happened to each (asked to close, its size) is kept by
//! its id in a list on the main thread.
//!
//! Windows (Win32) and Linux (X11, through `x11rb`); macOS (AppKit, through `objc2-app-kit`):
//! one `NSWindow` per open editor, its content view the plug-in's view attaches into, the
//! application an accessory (no Dock icon of its own) whose events the main loop pumps.
//! Cross-process embedding does not exist there (a view of the host's process cannot attach
//! to another process's window), so an embedded editor opens in a window of its own instead.
//! On any other system opening one is an error for now (ADR 0006).
//!
//! An editor's window is owned by the engine's window when the engine names it
//! ([`set_owner`]): it floats above Suhina, has no taskbar entry of its own and is minimised
//! with it (Win32 owner window; X11 `WM_TRANSIENT_FOR`). macOS has no cross-process window
//! ownership either, so there the editor is a plain window of the host's process.
//!
//! An embedded editor ([`Window::open_embedded`]) is instead a child inside the engine's
//! window, where its device panel shows it: two windows, a *clip* the size of the panel's
//! visible area (what falls outside it is cut off, so a scrolled editor does not paint over the
//! rest of Suhina) and inside it the *view* the plug-in draws in, at the editor's full size.
//! The engine says where both go ([`place`]); until it does, the editor is hidden.

use std::cell::Cell;

thread_local! {
    /// Space presses caught in the editor windows since the host last sent them on.
    static TRANSPORT_KEYS: Cell<u32> = const { Cell::new(0) };
}

/// How many times Space was pressed in an editor window since the last call. The key is kept
/// from the plug-in: Space plays and stops the engine in every DAW, from its plug-in windows too.
pub(crate) fn take_transport_keys() -> u32 {
    TRANSPORT_KEYS.with(|k| k.replace(0))
}

/// The keys the app's computer keyboard plays (#944), as Windows virtual-key codes: A W S E D F
/// T G Y H U J K O L P and ; (VK_OEM_1) play, Z X move the octave, C V the velocity.
#[cfg(windows)]
fn is_note_key(key: u8) -> bool {
    b"AWSEDFTGYHUJKOLPZXCV".contains(&key) || key == 0xBA
}

thread_local! {
    static TYPED_KEYS: std::cell::RefCell<Vec<(u8, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(windows)]
fn caught_key(key: u8, pressed: bool) {
    TYPED_KEYS.with(|k| {
        let mut keys = k.borrow_mut();
        if keys.len() < 64 {
            keys.push((key, pressed));
        }
    });
}

/// The note keys caught in editor windows since the last call, oldest first.
pub(crate) fn take_typed_keys() -> Vec<(u8, bool)> {
    TYPED_KEYS.with(|k| std::mem::take(&mut *k.borrow_mut()))
}

thread_local! {
    static SHORTCUT_KEYS: std::cell::RefCell<Vec<suhina_plugins::protocol::ShortcutPress>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The app's shortcuts caught in editor windows since the last call, oldest first.
pub(crate) fn take_shortcut_keys() -> Vec<suhina_plugins::protocol::ShortcutPress> {
    SHORTCUT_KEYS.with(|k| std::mem::take(&mut *k.borrow_mut()))
}

#[cfg(windows)]
fn caught_shortcut(press: suhina_plugins::protocol::ShortcutPress) {
    SHORTCUT_KEYS.with(|k| {
        let mut keys = k.borrow_mut();
        if keys.len() < 32 {
            keys.push(press);
        }
    });
}

/// The name the app's key map gives a Windows virtual-key code, for the keys a shortcut can be
/// on: letters, digits (the number pad's too), F1 to F24, Tab, Enter, Escape, Backspace, Delete,
/// Insert, Home, End, the page keys, the arrows, plus, minus, comma and period. `None` for the
/// rest (the modifiers themselves among them).
#[cfg_attr(not(windows), allow(dead_code))]
fn shortcut_key_name(key: u8) -> Option<String> {
    const NAMED: [(u8, &str); 20] = [
        (0x08, "Backspace"),
        (0x09, "Tab"),
        (0x0D, "Enter"),
        (0x1B, "Escape"),
        (0x21, "PageUp"),
        (0x22, "PageDown"),
        (0x23, "End"),
        (0x24, "Home"),
        (0x25, "Left"),
        (0x26, "Up"),
        (0x27, "Right"),
        (0x28, "Down"),
        (0x2D, "Insert"),
        (0x2E, "Delete"),
        (0x6B, "Plus"),
        (0x6D, "Minus"),
        (0xBB, "Plus"),
        (0xBC, "Comma"),
        (0xBD, "Minus"),
        (0xBE, "Period"),
    ];
    match key {
        b'A'..=b'Z' | b'0'..=b'9' => Some(char::from(key).to_string()),
        // The number pad's digits.
        0x60..=0x69 => Some(char::from(b'0' + (key - 0x60)).to_string()),
        // F1 to F24.
        0x70..=0x87 => Some(format!("F{}", key - 0x70 + 1)),
        _ => NAMED.iter().find(|(code, _)| *code == key).map(|(_, name)| (*name).to_string()),
    }
}

thread_local! {
    /// The app's shortcuts the editors' windows pass on, as the engine last said
    /// (`editor_keys`); `None` before it has said.
    static EDITOR_KEYS: std::cell::RefCell<Option<Vec<suhina_plugins::protocol::KeyChord>>> =
        const { std::cell::RefCell::new(None) };
}

/// Takes in which of the app's shortcuts the editors' windows pass on (`editor_keys`).
pub(crate) fn set_editor_keys(keys: Vec<suhina_plugins::protocol::KeyChord>) {
    EDITOR_KEYS.with(|k| *k.borrow_mut() = Some(keys));
}

/// [`shortcut_press`] with the keys the engine last said the windows pass on.
#[cfg_attr(not(windows), allow(dead_code))]
fn app_shortcut(
    key: u8,
    modifiers: (bool, bool, bool),
    altgr: bool,
    repeat: bool,
) -> Option<suhina_plugins::protocol::ShortcutPress> {
    EDITOR_KEYS.with(|k| shortcut_press(key, modifiers, altgr, repeat, k.borrow().as_deref()))
}

/// Whether a key pressed in an editor window is one of the app's shortcuts rather than the
/// plug-in's: Ctrl or Alt held with a key (not Ctrl+Space, the plug-in's, nor Alt+F4, which
/// closes the window), a function key, or Tab. Plain keys, and Shift with them, stay with the
/// plug-in (its own arrows, Delete, letters), and so does everything while one of its text
/// fields has the keyboard. A key with AltGr (`altgr`: the right Alt, which comes with a left Ctrl
/// on the layouts that have it) stays with the plug-in too: it types a character there (`@`, `{`,
/// `€`), never a shortcut. Once the app has said which of its shortcuts the windows pass on
/// (`keys`, those that act on the project or the window as a whole), a key that is none of them
/// stays with the plug-in too: Ctrl+R and F2 would act on what the app has selected behind the
/// plug-in, and the plug-in may use them itself. `key` is a Windows virtual-key code. Returns
/// the press to send, or `None`.
#[cfg_attr(not(windows), allow(dead_code))]
fn shortcut_press(
    key: u8,
    (ctrl, shift, alt): (bool, bool, bool),
    altgr: bool,
    repeat: bool,
    keys: Option<&[suhina_plugins::protocol::KeyChord]>,
) -> Option<suhina_plugins::protocol::ShortcutPress> {
    if altgr {
        return None;
    }
    const VK_TAB: u8 = 0x09;
    const VK_SPACE: u8 = 0x20;
    const VK_F4: u8 = 0x73;
    let function = (0x70..=0x87).contains(&key);
    let wanted = match key {
        VK_SPACE => false,
        VK_F4 if alt => false,
        VK_TAB => !alt,
        _ => ctrl || alt || function,
    };
    let name = shortcut_key_name(key).filter(|_| wanted)?;
    let passed =
        |k: &suhina_plugins::protocol::KeyChord| k.key == name && k.ctrl == ctrl && k.shift == shift && k.alt == alt;
    if keys.is_some_and(|keys| !keys.iter().any(passed)) {
        return None;
    }
    Some(suhina_plugins::protocol::ShortcutPress { key: name, ctrl, shift, alt, repeat })
}

thread_local! {
    /// How the editors' own windows look, as the engine last said (`window_look`).
    static LOOK: Cell<suhina_plugins::protocol::WindowLook> = Cell::new(suhina_plugins::protocol::WindowLook::default());
    /// What the title bar's button set the shortcuts to, not yet sent to the engine.
    static TOGGLED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// How the editors' own windows look, as the engine last said.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn look() -> suhina_plugins::protocol::WindowLook {
    LOOK.with(Cell::get)
}

/// Takes in how the editors' own windows look: their title bars follow at once.
pub(crate) fn set_look(look: suhina_plugins::protocol::WindowLook) {
    LOOK.with(|l| l.set(look));
    #[cfg(windows)]
    imp::restyle();
}

/// The title bar's button was pressed: the app's shortcuts go to the app from the editors' windows,
/// or stay with the plug-ins, from now on in this process, and the engine is told so that the
/// setting and the other processes follow.
#[cfg_attr(not(windows), allow(dead_code))]
fn toggle_shortcuts() {
    let on = !look().shortcuts;
    LOOK.with(|l| l.set(suhina_plugins::protocol::WindowLook { shortcuts: on, ..l.get() }));
    TOGGLED.with(|t| t.set(Some(on)));
}

/// What the title bar's button set the shortcuts to since the last call, for the engine.
pub(crate) fn take_shortcuts_toggled() -> Option<bool> {
    TOGGLED.with(Cell::take)
}

/// The title bar Suhina draws over an editor in a window of its own, in pixels at 96 dpi: its
/// height, as the system's own and the application bar of Suhina's window.
const BAR_HEIGHT: f32 = 32.0;

/// How wide each of the window's buttons is, at 96 dpi: the system's own width.
const CONTROL_WIDTH: f32 = 46.0;

/// A rectangle in a window's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// What can be pressed on the title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Part {
    /// Where the app's shortcuts pressed in the window go.
    Shortcuts,
    Maximize,
    Close,
}

/// Where the title bar over an editor's window puts its parts, for a window `width` pixels wide
/// at `dpi`: at the left the shortcuts button (a keyboard) and the window's title beside it,
/// Suhina's logo in the middle, and the window's buttons at the right: Close, and Maximize for an
/// editor the user may resize. There is no Minimize: an editor's window belongs to Suhina's and
/// goes with it, and minimized on its own it would only leave a stub on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct PanelLayout {
    pub height: i32,
    pub shortcuts: Area,
    /// The room for the window's title, from the shortcuts button to the logo.
    pub title: Area,
    /// Suhina's logo, centered in the window; empty when the window is too narrow for it.
    pub logo: Area,
    pub maximize: Option<Area>,
    pub close: Area,
}

impl PanelLayout {
    /// The part under `(x, y)`, if any.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn part_at(&self, x: i32, y: i32) -> Option<Part> {
        [(Part::Shortcuts, Some(self.shortcuts)), (Part::Maximize, self.maximize), (Part::Close, Some(self.close))]
            .into_iter()
            .find_map(|(part, area)| area.filter(|a| a.width > 0 && a.contains(x, y)).map(|_| part))
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn panel_layout(width: i32, dpi: u32, resizable: bool) -> PanelLayout {
    let scale = dpi.clamp(48, 960) as f32 / 96.0;
    let px = |points: f32| (points * scale).round() as i32;
    let height = px(BAR_HEIGHT);
    let control = px(CONTROL_WIDTH);
    let button = |at: i32| Area { x: at, y: 0, width: control, height };
    let close = button(width - control);
    let maximize = resizable.then(|| button(close.x - control));
    // Where the window's buttons start.
    let buttons = maximize.map_or(close.x, |m| m.x);
    let margin = px(10.0);
    // At the left edge, the bar's height and a window button's width, as Close is at the right.
    let shortcuts = button(0);
    let title_x = shortcuts.x + shortcuts.width + px(8.0);
    // The logo in the middle of the window, as the application bar centers Suhina's name; left
    // out when it would run into the shortcuts button or the window's buttons.
    let logo_height = px(14.0);
    let logo_width = (logo_height as f32 * suhina_brand::aspect()).round() as i32;
    let logo_x = (width - logo_width) / 2;
    let fits = logo_x >= title_x + margin && logo_x + logo_width + margin <= buttons;
    let logo = if fits {
        Area { x: logo_x, y: (height - logo_height) / 2, width: logo_width, height: logo_height }
    } else {
        Area { x: logo_x, y: 0, width: 0, height: 0 }
    };
    let title_end = if fits { logo.x } else { buttons } - margin;
    let title = Area { x: title_x, y: 0, width: (title_end - title_x).max(0), height };
    PanelLayout { height, shortcuts, title, logo, maximize, close }
}

/// What the shortcuts button says: where the app's shortcuts pressed in the window go.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn shortcuts_label(on: bool) -> &'static str {
    if on { "Shortcuts: Suhina" } else { "Shortcuts: plug-in" }
}

#[cfg(any(windows, target_os = "macos"))]
fn caught_space(repeat: bool) {
    if !repeat {
        TRANSPORT_KEYS.with(|k| k.set(k.get().saturating_add(1)));
    }
}

pub(crate) use suhina_plugins::Placement;

thread_local! {
    static OWNER: Cell<Option<u64>> = const { Cell::new(None) };
}

/// The engine's window that the next editor window opened on this thread belongs to (a Win32
/// `HWND`, an X11 window id), or `None` for a window of its own.
pub(crate) fn set_owner(owner: Option<u64>) {
    OWNER.with(|o| o.set(owner));
}

/// The engine's window that the next editor window opened on this thread belongs to, as
/// [`set_owner`] set it: read only where a window can be opened (Windows, X11).
#[cfg(any(windows, target_os = "linux"))]
fn owner() -> Option<u64> {
    OWNER.with(Cell::get)
}

/// The size of a window's inside, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Size {
    pub width: u32,
    pub height: u32,
}

/// Names one open window, for the code that has no hold of the [`Window`] itself (a plug-in's
/// frame asking for a new size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowId(usize);

#[cfg(windows)]
#[path = "window/windows.rs"]
mod imp;

#[cfg(target_os = "linux")]
#[path = "window/x11.rs"]
mod imp;

#[cfg(not(any(windows, target_os = "linux")))]
#[path = "window/macos.rs"]
mod imp;

#[cfg(windows)]
mod file_drop;

/// Offers the file at `path` to the editor in `window` as a file dragged onto it; when its view
/// takes it, the file is dropped at the next [`pump`].
pub(crate) fn offer_file(window: WindowId, path: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    return file_drop::offer(window, path);
    #[cfg(not(windows))]
    {
        let _ = (window, path);
        Err("a file can be handed to a plug-in's window on Windows only".into())
    }
}

#[cfg(not(windows))]
pub(crate) use imp::any_open;
#[cfg(windows)]
pub(crate) use imp::{Waker, wait};
pub(crate) use imp::{Window, client_size, place, pump, resize, set_title, take_close_request};
#[cfg(target_os = "macos")]
pub(crate) use imp::{input_recent, watch_input};

/// Where an editor opens: a window of its own (owned by the engine's, when it named one with
/// [`set_owner`]), or embedded inside the engine's window `parent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Floating,
    Embedded { parent: u64 },
}

impl Window {
    /// Opens a window for an editor of inside `size` as `mode` says: floating, titled `title`
    /// and resizable by the user when `resizable`; or embedded and hidden until placed.
    pub(crate) fn open_as(mode: Mode, title: &str, size: Size, resizable: bool) -> Result<Self, String> {
        #[cfg(windows)]
        imp::interactive();
        match mode {
            Mode::Floating => Self::open(title, size, resizable),
            Mode::Embedded { parent } => Self::open_embedded(parent, size),
        }
    }
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
