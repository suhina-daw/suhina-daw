// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use windows::Win32::Foundation::HWND as OleWindow;
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Ref, implement};

use super::*;
use crate::window::{Size, Window};

/// What a drop target of the tests saw.
#[derive(Default)]
struct Seen {
    entered: Cell<u32>,
    left: Cell<u32>,
    dropped: RefCell<Vec<PathBuf>>,
}

/// A view that takes files of one extension.
#[implement(IDropTarget)]
struct View {
    takes: &'static str,
    seen: Rc<Seen>,
    /// What it said to the drag that entered, for the moves that carry no data.
    said: Cell<DROPEFFECT>,
}

/// The first file of a drag, as a plug-in reads it.
fn file_of(data: Ref<IDataObject>) -> Option<PathBuf> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let data = data.as_ref()?;
    // SAFETY: a live data object asked for a format the call only reads.
    let mut medium = unsafe { data.GetData(&format) }.ok()?;
    // SAFETY: the medium was asked for as global memory.
    let memory = unsafe { medium.u.hGlobal };
    let mut name = [0u16; 1024];
    // SAFETY: the drop list just received, and room of our own.
    let length = unsafe { DragQueryFileW(HDROP(memory.0), 0, Some(&mut name)) } as usize;
    // SAFETY: the medium is ours to release, once.
    unsafe { ReleaseStgMedium(&mut medium) };
    Some(PathBuf::from(String::from_utf16_lossy(&name[..length])))
}

impl View_Impl {
    fn answer(&self, file: Option<PathBuf>, effect: *mut DROPEFFECT) {
        let taken = file.is_some_and(|f| f.extension().is_some_and(|e| e == self.takes));
        self.said.set(if taken { DROPEFFECT_COPY } else { DROPEFFECT_NONE });
        // SAFETY: the caller's effect, valid for the call.
        unsafe { effect.write(self.said.get()) };
    }
}

impl IDropTarget_Impl for View_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.seen.entered.set(self.seen.entered.get() + 1);
        self.answer(file_of(data), effect);
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        // SAFETY: the caller's effect, valid for the call.
        unsafe { effect.write(self.said.get()) };
        Ok(())
    }
    fn DragLeave(&self) -> windows::core::Result<()> {
        self.seen.left.set(self.seen.left.get() + 1);
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        _: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.seen.dropped.borrow_mut().extend(file_of(data));
        Ok(())
    }
}

/// An editor's window whose view takes `.preset` files, and what the view saw.
fn editor() -> (Window, Rc<Seen>) {
    // SAFETY: a null reserved argument, as the function requires; asking twice is allowed.
    let _ = unsafe { OleInitialize(None) };
    let window = Window::open("file drop", Size { width: 300, height: 200 }, false).unwrap();
    let seen = Rc::new(Seen::default());
    let view: IDropTarget = View { takes: "preset", seen: Rc::clone(&seen), said: Cell::new(DROPEFFECT_NONE) }.into();
    // SAFETY: a live window of this thread and a live target.
    unsafe { RegisterDragDrop(OleWindow(window.handle()), &view) }.unwrap();
    (window, seen)
}

fn done(window: Window) {
    // SAFETY: the window `editor` registered.
    unsafe { RevokeDragDrop(OleWindow(window.handle())) }.unwrap();
}

/// A file of the tests' own in a folder of its own.
fn file(test: &str, name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("suhina-file-drop-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, b"a preset").unwrap();
    path
}

#[test]
fn a_file_the_view_takes_is_dropped_once_at_the_next_turn() {
    let (window, seen) = editor();
    let path = file("takes", "Lead ä.preset");
    offer(window.id(), &path).unwrap();
    assert!(seen.dropped.borrow().is_empty(), "the answer goes out before the drop");
    finish();
    finish();
    let dropped = seen.dropped.borrow().clone();
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0].file_name(), path.file_name());
    assert_eq!(seen.left.get(), 0);
    done(window);
}

#[test]
fn a_file_the_view_does_not_take_is_refused_and_never_dropped() {
    let (window, seen) = editor();
    let refused = offer(window.id(), &file("refuses", "Lead.txt")).unwrap_err();
    assert!(refused.contains("does not take"), "{refused}");
    finish();
    assert!(seen.dropped.borrow().is_empty());
    assert_eq!(seen.entered.get(), seen.left.get(), "every drag that entered left again");
    done(window);
}

#[test]
fn a_window_without_a_drop_target_and_a_missing_file_are_errors() {
    let (window, _) = editor();
    let missing = std::env::temp_dir().join("suhina-file-drop-missing.preset");
    assert!(offer(window.id(), &missing).unwrap_err().contains("no such file"));
    assert!(offer(window.id(), Path::new("Lead.preset")).unwrap_err().contains("absolute"));
    let id = window.id();
    // SAFETY: the window `editor` registered.
    unsafe { RevokeDragDrop(OleWindow(window.handle())) }.unwrap();
    assert!(offer(id, &file("no-target", "Lead.preset")).unwrap_err().contains("no dropped files"));
}

#[test]
fn an_editor_closed_before_the_drop_gets_none() {
    let (window, seen) = editor();
    offer(window.id(), &file("closed", "Lead.preset")).unwrap();
    // SAFETY: the window `editor` registered.
    unsafe { RevokeDragDrop(OleWindow(window.handle())) }.unwrap();
    drop(window);
    finish();
    assert!(seen.dropped.borrow().is_empty());
}

#[test]
fn a_path_is_named_as_the_shell_parses_it() {
    assert_eq!(shell_name(Path::new(r"\\?\C:\Presets\a.preset")).unwrap(), r"C:\Presets\a.preset");
    assert_eq!(shell_name(Path::new(r"\\?\UNC\host\share\a.preset")).unwrap(), r"\\host\share\a.preset");
    assert_eq!(shell_name(Path::new("C:/Presets/a.preset")).unwrap(), r"C:\Presets\a.preset");
    assert!(shell_name(Path::new(r"Presets\a.preset")).is_err());
}
