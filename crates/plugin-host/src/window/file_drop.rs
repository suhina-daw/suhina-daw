// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Hands a file to a plug-in's editor as a file dragged onto its window
//! (`docs/spec/plugin-hosting.md` › Presets only the plug-in reads). Windows only: the editor's
//! view registered an OLE drop target for its window in this process, and that target is given
//! the same calls a drag from the file manager gives it, with the shell's own data object for
//! the file. What is in the file is never read here.
//!
//! A drag's calls say where the file is, but some views ask the system where the pointer is
//! instead, and take nothing while it is outside their window. For those the pointer is put on
//! the window for as long as each call takes, and then back ([`Held`]).

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::Path;

use windows::Win32::Foundation::POINTL;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};
use windows::core::{HSTRING, Interface, w};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GWL_STYLE, GetCursorPos, GetPropW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
    IsWindow, SetCursorPos, WS_VISIBLE,
};

use super::WindowId;

/// The most windows of one editor that are looked at.
const MAX_WINDOWS: usize = 256;

/// How far, in pixels each way, the pointer may have moved during a call for that to be the person
/// moving it on: it then goes back by as much. Farther off it is where they took it, such as to a
/// dialog the plug-in opened, and it stays there.
const MOVED_ON: i32 = 200;

/// The pointer, which the tests keep one of their own of: the real one is the whole system's.
trait Pointer {
    /// Where it is on the screen, `None` where the system does not say.
    fn at(&self) -> Option<(i32, i32)>;
    /// Puts it at `to`; whether the system did.
    fn put(&self, to: (i32, i32)) -> bool;
}

/// The system's pointer.
struct SystemPointer;

impl Pointer for SystemPointer {
    fn at(&self) -> Option<(i32, i32)> {
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY: a point of our own to fill.
        (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x, point.y))
    }
    fn put(&self, (x, y): (i32, i32)) -> bool {
        // SAFETY: takes two numbers; any are allowed.
        unsafe { SetCursorPos(x, y) != 0 }
    }
}

/// The pointer held on a plug-in's window, put back when this is dropped.
struct Held<'a> {
    pointer: &'a dyn Pointer,
    before: (i32, i32),
    /// Where the system put it, which at the edge of a screen is not where it was asked to.
    held: (i32, i32),
}

impl<'a> Held<'a> {
    fn on(pointer: &'a dyn Pointer, at: POINTL) -> Option<Self> {
        let before = pointer.at()?;
        if !pointer.put((at.x, at.y)) {
            return None;
        }
        Some(Self { pointer, before, held: pointer.at().unwrap_or((at.x, at.y)) })
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let Some(now) = self.pointer.at() else { return };
        let moved = (now.0.saturating_sub(self.held.0), now.1.saturating_sub(self.held.1));
        if moved.0.saturating_abs() <= MOVED_ON && moved.1.saturating_abs() <= MOVED_ON {
            self.pointer.put((self.before.0.saturating_add(moved.0), self.before.1.saturating_add(moved.1)));
        }
    }
}

/// A file a drop target said yes to, dropped at the next turn of the main loop.
struct Accepted {
    window: HWND,
    target: IDropTarget,
    data: IDataObject,
    at: POINTL,
    asked: Asked,
}

/// Where the pointer was when a view said yes, which the drop repeats.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// Outside the window: the view goes by the place it is given.
    Outside,
    /// On the window by itself: the view may go by either.
    Inside,
    /// Put there, after the view had refused the file.
    Held,
}

thread_local! {
    static ACCEPTED: RefCell<Vec<Accepted>> = const { RefCell::new(Vec::new()) };
}

/// Offers the file at `path` to the editor in the window `editor`. When its view takes it, the
/// file is dropped by the next [`finish`], after the engine has its answer: what a plug-in does
/// on a drop (a dialog of its own among it) then runs as after a drop by hand.
pub(crate) fn offer(editor: WindowId, path: &Path) -> Result<(), String> {
    offer_with(editor, path, &SystemPointer)
}

fn offer_with(editor: WindowId, path: &Path, pointer: &dyn Pointer) -> Result<(), String> {
    let name = shell_name(path)?;
    if !path.is_file() {
        return Err(format!("{name}: no such file"));
    }
    let targets = drop_targets(editor.0 as HWND);
    if targets.is_empty() {
        return Err("the plug-in's window takes no dropped files".into());
    }
    let data = data_object(&name)?;
    // The pointer is left alone unless every view refuses the file without it.
    for hold in [false, true] {
        for (window, target) in &targets {
            for at in points(*window) {
                let asked = match (hold, pointer_on(*window, pointer)) {
                    (true, _) => Asked::Held,
                    (false, true) => Asked::Inside,
                    (false, false) => Asked::Outside,
                };
                let held = if hold { Held::on(pointer, at) } else { None };
                if hold && held.is_none() {
                    continue;
                }
                if takes(target, &data, at) {
                    let accepted = Accepted { window: *window, target: target.clone(), data, at, asked };
                    ACCEPTED.with(|a| a.borrow_mut().push(accepted));
                    return Ok(());
                }
            }
        }
    }
    Err("the plug-in's window does not take this file".into())
}

/// Drops the files [`offer`] found a taker for. Called from the host's main loop.
pub(crate) fn finish() {
    finish_with(&SystemPointer);
}

fn finish_with(pointer: &dyn Pointer) {
    // Taken out first: a drop can run the main loop's messages again from inside the plug-in.
    for Accepted { window, target, data, at, asked } in ACCEPTED.with(|a| std::mem::take(&mut *a.borrow_mut())) {
        // SAFETY: only asks whether the handle still names a window; any value is allowed.
        if unsafe { IsWindow(window) } == 0 {
            continue;
        }
        // The person may have moved the pointer off the window since the view said yes.
        let hold = match asked {
            Asked::Outside => false,
            Asked::Inside => !pointer_on(window, pointer),
            Asked::Held => true,
        };
        let _held = if hold { Held::on(pointer, at) } else { None };
        let mut effect = DROPEFFECT_COPY;
        // SAFETY: a live target of a window of this thread, and a live data object.
        if let Err(e) = unsafe { target.Drop(&data, MODIFIERKEYS_FLAGS(0), at, &mut effect) } {
            suhina_plugins::trace!("file drop: the plug-in failed: {e}");
        }
    }
}

/// The path as the shell parses it: absolute, with backslashes and without the `\\?\` prefix.
fn shell_name(path: &Path) -> Result<String, String> {
    let text = path.to_str().ok_or("the file's path is not Unicode")?.replace('/', "\\");
    let text = match (text.strip_prefix(r"\\?\UNC\"), text.strip_prefix(r"\\?\")) {
        (Some(share), _) => format!(r"\\{share}"),
        (None, Some(plain)) => plain.to_string(),
        (None, None) => text,
    };
    if Path::new(&text).is_absolute() { Ok(text) } else { Err("the file's path must be absolute".into()) }
}

/// What the file manager puts on a drag of the file.
fn data_object(name: &str) -> Result<IDataObject, String> {
    let said = |e: windows::core::Error| format!("{name}: {e}");
    // SAFETY: a terminated string that outlives the call, on a thread with COM initialized
    // (`prepare_main_thread`).
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(name), None) }.map_err(said)?;
    // SAFETY: a live item asked for one of the shell's documented handlers.
    unsafe { item.BindToHandler(None, &BHID_DataObject) }.map_err(said)
}

/// Whether `target` takes `data` at `at`: the enter and the move of a drag. One that does not is
/// told that the drag left.
fn takes(target: &IDropTarget, data: &IDataObject, at: POINTL) -> bool {
    let mut effect = DROPEFFECT_COPY;
    // SAFETY: a live target of a window of this thread, and a live data object.
    let entered = unsafe { target.DragEnter(data, MODIFIERKEYS_FLAGS(MK_LBUTTON.0), at, &mut effect) }.is_ok();
    if entered {
        // A drag always moves over the window before it is let go, and what the view says then is
        // what counts; some views decide only there.
        effect = DROPEFFECT_COPY;
        // SAFETY: as above.
        let moved = unsafe { target.DragOver(MODIFIERKEYS_FLAGS(MK_LBUTTON.0), at, &mut effect) };
        if moved.is_err() {
            effect = DROPEFFECT_NONE;
        }
    }
    let taken = entered && effect != DROPEFFECT_NONE;
    if entered && !taken {
        // SAFETY: as above.
        let _ = unsafe { target.DragLeave() };
    }
    taken
}

/// Where `window` is on the screen; `None` for one that is gone.
fn place(window: HWND) -> Option<RECT> {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a rectangle of our own to fill; a window that is gone fails.
    (unsafe { GetWindowRect(window, &mut rect) } != 0).then_some(rect)
}

/// Whether the pointer is within `window`.
fn pointer_on(window: HWND, pointer: &dyn Pointer) -> bool {
    let (Some(rect), Some((x, y))) = (place(window), pointer.at()) else { return false };
    (rect.left..rect.right).contains(&x) && (rect.top..rect.bottom).contains(&y)
}

/// Where on the window the file is offered, in the screen's pixels: its middle, then its top,
/// where synthesizers show the name of their preset.
fn points(window: HWND) -> Vec<POINTL> {
    let Some(rect) = place(window) else { return Vec::new() };
    let (width, height) = (rect.right.saturating_sub(rect.left), rect.bottom.saturating_sub(rect.top));
    if width <= 0 || height <= 0 {
        return Vec::new();
    }
    let x = rect.left.saturating_add(width / 2);
    [height / 2, height / 20].map(|down| POINTL { x, y: rect.top.saturating_add(down) }).to_vec()
}

/// The shown windows of the editor in `top` that take drops, with their targets.
fn drop_targets(top: HWND) -> Vec<(HWND, IDropTarget)> {
    let mut windows: Vec<HWND> = vec![top];
    // SAFETY: the callback only runs during the call, with the list of ours it is handed.
    unsafe { EnumChildWindows(top, Some(collect), (&raw mut windows) as LPARAM) };
    windows.into_iter().filter_map(|window| Some((window, target_of(window)?))).collect()
}

unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> i32 {
    // SAFETY: `drop_targets` passes its own list, which outlives the enumeration and is not
    // touched by anything else during it.
    let Some(windows) = (unsafe { (list as *mut Vec<HWND>).as_mut() }) else { return 0 };
    windows.push(window);
    i32::from(windows.len() < MAX_WINDOWS)
}

/// The drop target registered for `window`, when it is a shown window of this thread. Only its
/// own style is asked: an editor embedded in Suhina's window is hidden with the window around it
/// until the device view places it, and takes a file all the same.
///
/// Windows has no call that gives a window's drop target back. OLE keeps the pointer
/// `RegisterDragDrop` was given in this property of the window, where it is valid in the process
/// that registered it; another thread's target belongs to that thread's apartment, so it is left.
fn target_of(window: HWND) -> Option<IDropTarget> {
    // SAFETY: only reads which thread made the window; no process id is asked for.
    let owner = unsafe { GetWindowThreadProcessId(window, std::ptr::null_mut()) };
    // SAFETY: takes nothing and cannot fail.
    let own = unsafe { GetCurrentThreadId() };
    // SAFETY: only reads the window's style; a window that is gone gives 0.
    let style = unsafe { GetWindowLongW(window, GWL_STYLE) }.cast_unsigned();
    if owner != own || style & WS_VISIBLE == 0 {
        return None;
    }
    // SAFETY: a terminated name; a window without the property gives null.
    let raw: *mut c_void = unsafe { GetPropW(window, w!("OleDropTargetInterface").as_ptr()) };
    // SAFETY: null, or the target OLE holds a reference to while it is registered for this
    // window, which only this thread can revoke; `cloned` takes a reference of our own.
    unsafe { IDropTarget::from_raw_borrowed(&raw) }.cloned()
}

#[cfg(test)]
#[path = "file_drop_tests.rs"]
mod tests;
