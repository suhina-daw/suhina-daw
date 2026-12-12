// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The files Finder asks Suhina to open: a double-clicked `.suhina` project, or one dropped on
//! the app's icon in the Dock ([ADR 0042](../../docs/decisions/0042-installers.md) › 4).
//!
//! On Windows and Linux such a file arrives as an argument, which `suhina` reads like any other.
//! macOS starts an app bundle without one and sends an *open documents* Apple event instead, at
//! launch and again for each file opened while the app runs. winit hands that event to no one,
//! so this crate takes it: [`install`] puts a handler in place before the event loop runs, the
//! handler queues each file and calls the `wake` it was given, and the window collects the queue
//! with [`take`] each frame.
//!
//! This is one of the crates allowed `unsafe`: Objective-C calls whose signatures the compiler
//! cannot check (`mac` below). Everything outward is safe and panic-free, and on the other systems
//! [`install`] does nothing and [`take`] stays empty.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// What the window is asked for a frame with when a file comes in.
pub type Wake = Box<dyn Fn() + Send + Sync>;

/// The most files waiting at once. An event names as many files as Finder was given, so the queue
/// and the decoding of an event stop here; the files past it are counted, not kept.
pub const MOST: usize = 64;

/// Files asked for and not yet taken, and how many past [`MOST`] were left out.
static QUEUE: Mutex<Taken> = Mutex::new(Taken { files: Vec::new(), left_out: 0 });
/// Set once, by [`install`].
static WAKE: OnceLock<Wake> = OnceLock::new();

/// Starts receiving the files Finder asks Suhina to open, and calls `wake` whenever one comes
/// in. Called once, on the main thread, before the event loop starts (the launch's own files
/// arrive while it starts); a later call, or one from another thread, does nothing.
pub fn install(wake: Wake) {
    let first = WAKE.set(wake).is_ok();
    #[cfg(target_os = "macos")]
    if first {
        mac::install();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = first;
}

/// What [`take`] hands over.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// The files asked for since the last call, oldest first: at most [`MOST`].
    pub files: Vec<PathBuf>,
    /// How many more were asked for than the queue keeps; the window says so.
    pub left_out: usize,
}

/// The files asked for since the last call, and how many were left out.
pub fn take() -> Taken {
    match QUEUE.lock() {
        Ok(mut queue) => std::mem::take(&mut *queue),
        Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
    }
}

/// Queues the files one event asked for, up to [`MOST`] waiting, counts the rest and the `more`
/// the event named past what was decoded, and wakes the window. Only macOS's handler and the
/// tests call it.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn received(files: Vec<PathBuf>, more: usize) {
    if files.is_empty() && more == 0 {
        return;
    }
    let mut queue = match QUEUE.lock() {
        Ok(queue) => queue,
        Err(poisoned) => poisoned.into_inner(),
    };
    let room = MOST.saturating_sub(queue.files.len());
    let past = files.len().saturating_sub(room);
    queue.files.extend(files.into_iter().take(room));
    queue.left_out = queue.left_out.saturating_add(past).saturating_add(more);
    drop(queue);
    if let Some(wake) = WAKE.get() {
        wake();
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::path::PathBuf;
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol};
    use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_foundation::{
        NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter, NSString,
    };

    /// `kCoreEventClass`, `kAEOpenDocuments` and `keyDirectObject`: four-character codes.
    const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
    const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
    const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

    define_class!(
        // SAFETY:
        // - NSObject has no requirements of its subclasses.
        // - `Handler` has no instance variables and does not implement `Drop`.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "SuhinaOpenDocumentsHandler"]
        struct Handler;

        impl Handler {
            // SAFETY: the signature NSAppleEventManager calls a handler's selector with:
            // `- (void)handleEvent:(NSAppleEventDescriptor *)event
            //    withReplyEvent:(NSAppleEventDescriptor *)reply`.
            #[unsafe(method(handleOpenDocuments:withReplyEvent:))]
            fn handle_open_documents(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
                let (files, more) = files_of_event(event);
                super::received(files, more);
            }
        }

        unsafe impl NSObjectProtocol for Handler {}
    );

    /// Waits for the app to start launching, then puts the handler in place. AppKit installs its
    /// own open-documents handler as the app launches, before it says it will finish launching,
    /// and sends the launch's own files after that; a handler put in place then replaces AppKit's
    /// and gets them.
    pub(super) fn install() {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let center = NSNotificationCenter::defaultCenter();
        let name = NSString::from_str("NSApplicationWillFinishLaunchingNotification");
        let block = RcBlock::new(|_notification: NonNull<NSNotification>| {
            if let Some(thread) = MainThreadMarker::new() {
                put_handler_in_place(thread);
            }
        });
        // SAFETY: no object filter, and no queue, so the block runs on the thread that posts the
        // notification (NSApplication's, the main thread) and needs to be sent nowhere; the
        // block takes the notification as the method declares it.
        let observer = unsafe { center.addObserverForName_object_queue_usingBlock(Some(&name), None, None, &block) };
        // The center keeps the block; the observer token is kept for the life of the program, so
        // the observation is never removed.
        std::mem::forget(observer);
    }

    fn put_handler_in_place(thread: MainThreadMarker) {
        // SAFETY: `init` on a freshly allocated NSObject subclass with no instance variables.
        let handler: Retained<Handler> = unsafe { msg_send![Handler::alloc(thread), init] };
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: `handler` implements the selector with the signature the manager calls it with
        // (`Handler` above); the event class and id are `AEEventClass` and `AEEventID`, both
        // four-character codes (`u32`).
        let () = unsafe {
            msg_send![
                &manager,
                setEventHandler: &*handler,
                andSelector: sel!(handleOpenDocuments:withReplyEvent:),
                forEventClass: CORE_EVENT_CLASS,
                andEventID: OPEN_DOCUMENTS
            ]
        };
        // The manager does not keep its handler: it stays for the life of the program.
        std::mem::forget(handler);
    }

    /// The files an open-documents event names (its direct object, a list of file URLs), and how
    /// many items past [`super::MOST`] were not read.
    fn files_of_event(event: &NSAppleEventDescriptor) -> (Vec<PathBuf>, usize) {
        // SAFETY: `paramDescriptorForKeyword:` takes an `AEKeyword`, a four-character code
        // (`u32`), and returns a descriptor or nil.
        let list: Option<Retained<NSAppleEventDescriptor>> =
            unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
        list.map(|list| files_of_list(&list)).unwrap_or_default()
    }

    /// The paths of the file URLs among the first [`super::MOST`] items of `list`, and how many
    /// items past those were not read; a single file URL in place of a list counts as one.
    pub(super) fn files_of_list(list: &NSAppleEventDescriptor) -> (Vec<PathBuf>, usize) {
        let count = list.numberOfItems();
        if count < 1 {
            return (path_of(list).into_iter().collect(), 0);
        }
        let most = isize::try_from(super::MOST).unwrap_or(isize::MAX);
        let read = count.min(most);
        let more = usize::try_from(count.saturating_sub(read)).unwrap_or(usize::MAX);
        // Items count from 1.
        let files = (1..=read).filter_map(|i| list.descriptorAtIndex(i)).filter_map(|item| path_of(&item)).collect();
        (files, more)
    }

    fn path_of(item: &NSAppleEventDescriptor) -> Option<PathBuf> {
        let url = item.fileURLValue()?;
        url.path().map(|path| PathBuf::from(path.to_string()))
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
