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
    assert_eq!(take(), Taken::default(), "nothing asked for yet");

    received(vec![PathBuf::from("/a/One.suhina"), PathBuf::from("/b/Two.suhina")], 0);
    received(Vec::new(), 0);
    received(vec![PathBuf::from("/c/Three.suhina")], 0);
    assert_eq!(WOKEN.load(Ordering::SeqCst), 2, "an event without files does not wake the window");

    assert_eq!(
        take().files,
        vec![PathBuf::from("/a/One.suhina"), PathBuf::from("/b/Two.suhina"), PathBuf::from("/c/Three.suhina")]
    );
    assert_eq!(take(), Taken::default(), "taken files are gone");

    install(Box::new(|| {}));
    received(vec![PathBuf::from("/d/Four.suhina")], 0);
    assert_eq!(WOKEN.load(Ordering::SeqCst), 3, "a second install keeps the first wake");
    assert_eq!(take().files, vec![PathBuf::from("/d/Four.suhina")]);

    // The queue keeps MOST files; the rest, and the items an event named past what was read,
    // are counted, and the first ones stay in order.
    let many: Vec<PathBuf> = (0..MOST + 3).map(|i| PathBuf::from(format!("/m/{i}.suhina"))).collect();
    received(many[..MOST - 1].to_vec(), 0);
    received(many[MOST - 1..].to_vec(), 5);
    let taken = take();
    assert_eq!(taken.files, many[..MOST].to_vec());
    assert_eq!(taken.left_out, 3 + 5);
    assert_eq!(WOKEN.load(Ordering::SeqCst), 5);
    received(Vec::new(), 2);
    assert_eq!(take(), Taken { files: Vec::new(), left_out: 2 }, "a count alone wakes and is told");
    assert_eq!(WOKEN.load(Ordering::SeqCst), 6);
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
        // NSURL keeps a file path in decomposed form: "Ä" comes back as "A" and a combining
        // diaeresis, and Suhina opens the file by that path.
        assert_eq!(
            super::super::mac::files_of_list(&list),
            (
                vec![
                    PathBuf::from("/Users/me/Music/First song.suhina"),
                    PathBuf::from("/Users/me/Music/A\u{308}a\u{308}ni.suhina")
                ],
                0
            )
        );
    }

    #[test]
    fn one_file_url_in_place_of_a_list_counts_as_one() {
        assert_eq!(
            super::super::mac::files_of_list(&file("/tmp/Alone.suhina")),
            (vec![PathBuf::from("/tmp/Alone.suhina")], 0)
        );
    }

    #[test]
    fn an_item_that_is_not_a_file_is_left_out() {
        let list = NSAppleEventDescriptor::listDescriptor();
        list.insertDescriptor_atIndex(&NSAppleEventDescriptor::descriptorWithInt32(7), 0);
        list.insertDescriptor_atIndex(&file("/tmp/Kept.suhina"), 0);
        assert_eq!(super::super::mac::files_of_list(&list), (vec![PathBuf::from("/tmp/Kept.suhina")], 0));
    }

    #[test]
    fn a_list_longer_than_the_queue_is_read_up_to_it_and_the_rest_counted() {
        let list = NSAppleEventDescriptor::listDescriptor();
        for i in 0..super::super::MOST + 2 {
            list.insertDescriptor_atIndex(&file(&format!("/tmp/{i}.suhina")), 0);
        }
        let (files, more) = super::super::mac::files_of_list(&list);
        assert_eq!(files.len(), super::super::MOST);
        assert_eq!(files.first(), Some(&PathBuf::from("/tmp/0.suhina")));
        assert_eq!(more, 2);
    }
}
