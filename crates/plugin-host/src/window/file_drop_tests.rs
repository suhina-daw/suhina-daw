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

/// A pointer of a test's own, which the view may ask instead of the system's.
#[derive(Default)]
struct TestPointer {
    at: Cell<(i32, i32)>,
    puts: Cell<u32>,
}

impl Pointer for TestPointer {
    fn at(&self) -> Option<(i32, i32)> {
        Some(self.at.get())
    }
    fn put(&self, to: (i32, i32)) -> bool {
        self.puts.set(self.puts.get() + 1);
        self.at.set(to);
        true
    }
}

/// Far from every window of the tests.
const AWAY: (i32, i32) = (-30_000, -30_000);

/// A view that takes files of one extension.
#[implement(IDropTarget)]
struct View {
    takes: &'static str,
    seen: Rc<Seen>,
    /// What it said to the drag that entered, for the moves that carry no data.
    said: Cell<DROPEFFECT>,
    /// The window and the pointer a view asks that goes by where the pointer is, not by the place
    /// it is given.
    asks: Option<(HWND, Rc<TestPointer>)>,
    /// How far the person moves the pointer while the file is dropped.
    moves: (i32, i32),
}

impl View {
    fn here(&self) -> bool {
        self.asks.as_ref().is_none_or(|(window, pointer)| pointer_on(*window, pointer.as_ref()))
    }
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
        let taken = self.here() && file.is_some_and(|f| f.extension().is_some_and(|e| e == self.takes));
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
        unsafe { effect.write(if self.here() { self.said.get() } else { DROPEFFECT_NONE }) };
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
        if self.here() {
            self.seen.dropped.borrow_mut().extend(file_of(data));
        }
        if let Some((_, pointer)) = &self.asks {
            let (x, y) = pointer.at.get();
            pointer.at.set((x + self.moves.0, y + self.moves.1));
        }
        Ok(())
    }
}

/// An editor's window whose view takes `.preset` files, and what the view saw.
fn editor() -> (Window, Rc<Seen>) {
    editor_asking(None, (0, 0))
}

/// [`editor`] with a view that goes by where `pointer` is, which the person moves by `moves`
/// during the drop.
fn editor_asking(pointer: Option<&Rc<TestPointer>>, moves: (i32, i32)) -> (Window, Rc<Seen>) {
    // SAFETY: a null reserved argument, as the function requires; asking twice is allowed.
    let _ = unsafe { OleInitialize(None) };
    let window = Window::open("file drop", Size { width: 300, height: 200 }, false).unwrap();
    let seen = Rc::new(Seen::default());
    let asks = pointer.map(|p| (window.handle(), Rc::clone(p)));
    let view: IDropTarget =
        View { takes: "preset", seen: Rc::clone(&seen), said: Cell::new(DROPEFFECT_NONE), asks, moves }.into();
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
    let pointer = TestPointer::default();
    pointer.at.set(AWAY);
    let path = file("takes", "Lead ä.preset");
    offer_with(window.id(), &path, &pointer).unwrap();
    assert!(seen.dropped.borrow().is_empty(), "the answer goes out before the drop");
    finish_with(&pointer);
    finish_with(&pointer);
    let dropped = seen.dropped.borrow().clone();
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0].file_name(), path.file_name());
    assert_eq!(seen.left.get(), 0);
    assert_eq!(pointer.puts.get(), 0, "a view that goes by the place it is given leaves the pointer alone");
    done(window);
}

#[test]
fn a_view_that_asks_where_the_pointer_is_gets_it_for_the_calls_and_it_goes_back() {
    let pointer = Rc::new(TestPointer::default());
    pointer.at.set(AWAY);
    let (window, seen) = editor_asking(Some(&pointer), (0, 0));
    offer_with(window.id(), &file("asks", "Lead.preset"), pointer.as_ref()).unwrap();
    assert_eq!(pointer.at.get(), AWAY, "back after the offer");
    assert!(seen.dropped.borrow().is_empty());
    finish_with(pointer.as_ref());
    assert_eq!(seen.dropped.borrow().len(), 1);
    assert_eq!(pointer.at.get(), AWAY, "back after the drop");
    assert_eq!(seen.entered.get(), seen.left.get() + 1, "each refused drag left, the taken one was dropped");
    done(window);
}

#[test]
fn a_pointer_that_leaves_the_window_before_the_drop_is_put_on_it_for_the_drop() {
    let pointer = Rc::new(TestPointer::default());
    let (window, seen) = editor_asking(Some(&pointer), (0, 0));
    let middle = points(window.handle())[0];
    pointer.at.set((middle.x, middle.y));
    offer_with(window.id(), &file("leaves", "Lead.preset"), pointer.as_ref()).unwrap();
    assert_eq!(pointer.puts.get(), 0, "it was on the window already");
    pointer.at.set(AWAY);
    finish_with(pointer.as_ref());
    assert_eq!(seen.dropped.borrow().len(), 1);
    assert_eq!(pointer.at.get(), AWAY);
    done(window);
}

#[test]
fn a_pointer_moved_during_the_drop_goes_back_by_as_much_and_one_taken_away_stays() {
    for (moves, kept) in [((7, -3), false), ((MOVED_ON + 1, 0), true)] {
        let pointer = Rc::new(TestPointer::default());
        pointer.at.set(AWAY);
        let (window, seen) = editor_asking(Some(&pointer), moves);
        let middle = points(window.handle())[0];
        offer_with(window.id(), &file("moves", "Lead.preset"), pointer.as_ref()).unwrap();
        finish_with(pointer.as_ref());
        assert_eq!(seen.dropped.borrow().len(), 1);
        let from = if kept { (middle.x, middle.y) } else { AWAY };
        assert_eq!(pointer.at.get(), (from.0 + moves.0, from.1 + moves.1));
        done(window);
    }
}

#[test]
fn a_file_the_view_does_not_take_is_refused_and_never_dropped() {
    let (window, seen) = editor();
    let pointer = TestPointer::default();
    pointer.at.set(AWAY);
    let refused = offer_with(window.id(), &file("refuses", "Lead.txt"), &pointer).unwrap_err();
    assert_eq!(pointer.at.get(), AWAY, "the pointer went back");
    assert!(refused.contains("does not take"), "{refused}");
    finish_with(&pointer);
    assert!(seen.dropped.borrow().is_empty());
    assert_eq!(seen.entered.get(), seen.left.get(), "every drag that entered left again");
    done(window);
}

#[test]
fn a_window_without_a_drop_target_and_a_missing_file_are_errors() {
    let (window, _) = editor();
    let pointer = TestPointer::default();
    let missing = std::env::temp_dir().join("suhina-file-drop-missing.preset");
    assert!(offer_with(window.id(), &missing, &pointer).unwrap_err().contains("no such file"));
    assert!(offer_with(window.id(), Path::new("Lead.preset"), &pointer).unwrap_err().contains("absolute"));
    let id = window.id();
    // SAFETY: the window `editor` registered.
    unsafe { RevokeDragDrop(OleWindow(window.handle())) }.unwrap();
    let refused = offer_with(id, &file("no-target", "Lead.preset"), &pointer).unwrap_err();
    assert!(refused.contains("no dropped files"), "{refused}");
}

#[test]
fn an_editor_closed_before_the_drop_gets_none() {
    let (window, seen) = editor();
    let pointer = TestPointer::default();
    offer_with(window.id(), &file("closed", "Lead.preset"), &pointer).unwrap();
    // SAFETY: the window `editor` registered.
    unsafe { RevokeDragDrop(OleWindow(window.handle())) }.unwrap();
    drop(window);
    finish_with(&pointer);
    assert!(seen.dropped.borrow().is_empty());
}

#[test]
fn a_path_is_named_as_the_shell_parses_it() {
    assert_eq!(shell_name(Path::new(r"\\?\C:\Presets\a.preset")).unwrap(), r"C:\Presets\a.preset");
    assert_eq!(shell_name(Path::new(r"\\?\UNC\host\share\a.preset")).unwrap(), r"\\host\share\a.preset");
    assert_eq!(shell_name(Path::new("C:/Presets/a.preset")).unwrap(), r"C:\Presets\a.preset");
    assert!(shell_name(Path::new(r"Presets\a.preset")).is_err());
}
