// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

static WOKEN: AtomicUsize = AtomicUsize::new(0);

// One test, because the queue and the wake are the program's own: a second test using them
// could run at the same time and take this one's files.
#[test]
fn files_queue_in_order_wake_the_window_once_per_event_and_are_taken_once() {
    // Off the main thread, so on macOS no handler is put in place: only the wake is kept.
    install(Box::new(|| {
        WOKEN.fetch_add(1, Ordering::SeqCst);
    }));
    assert!(take().is_empty(), "nothing asked for yet");

    received(vec![PathBuf::from("/a/One.suhina"), PathBuf::from("/b/Two.suhina")]);
    received(Vec::new());
    received(vec![PathBuf::from("/c/Three.suhina")]);
    assert_eq!(WOKEN.load(Ordering::SeqCst), 2, "an event without files does not wake the window");

    assert_eq!(
        take(),
        vec![PathBuf::from("/a/One.suhina"), PathBuf::from("/b/Two.suhina"), PathBuf::from("/c/Three.suhina")]
    );
    assert!(take().is_empty(), "taken files are gone");

    install(Box::new(|| {}));
    received(vec![PathBuf::from("/d/Four.suhina")]);
    assert_eq!(WOKEN.load(Ordering::SeqCst), 3, "a second install keeps the first wake");
    assert_eq!(take(), vec![PathBuf::from("/d/Four.suhina")]);
}

#[cfg(target_os = "macos")]
mod mac_events {
    use objc2_foundation::{NSAppleEventDescriptor, NSString, NSURL};
    use std::path::PathBuf;

    fn file(path: &str) -> objc2::rc::Retained<NSAppleEventDescriptor> {
        NSAppleEventDescriptor::descriptorWithFileURL(&NSURL::fileURLWithPath(&NSString::from_str(path)))
    }

    #[test]
    fn a_list_of_file_urls_gives_their_paths_in_order() {
        let list = NSAppleEventDescriptor::listDescriptor();
        // Index 0 appends.
        list.insertDescriptor_atIndex(&file("/Users/me/Music/First song.suhina"), 0);
        list.insertDescriptor_atIndex(&file("/Users/me/Music/Ääni.suhina"), 0);
        assert_eq!(
            super::super::mac::files_of_list(&list),
            vec![PathBuf::from("/Users/me/Music/First song.suhina"), PathBuf::from("/Users/me/Music/Ääni.suhina")]
        );
    }

    #[test]
    fn one_file_url_in_place_of_a_list_counts_as_one() {
        assert_eq!(
            super::super::mac::files_of_list(&file("/tmp/Alone.suhina")),
            vec![PathBuf::from("/tmp/Alone.suhina")]
        );
    }

    #[test]
    fn an_item_that_is_not_a_file_is_left_out() {
        let list = NSAppleEventDescriptor::listDescriptor();
        list.insertDescriptor_atIndex(&NSAppleEventDescriptor::descriptorWithInt32(7), 0);
        list.insertDescriptor_atIndex(&file("/tmp/Kept.suhina"), 0);
        assert_eq!(super::super::mac::files_of_list(&list), vec![PathBuf::from("/tmp/Kept.suhina")]);
    }
}
