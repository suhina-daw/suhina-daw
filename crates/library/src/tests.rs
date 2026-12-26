// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The library as a whole: folders added and kept on disk, searching, listing, the background
//! thread and its watching.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::*;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-library-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn touch(path: &Path) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, b"x").unwrap();
}

/// A sample pack: drums, loops and MIDI.
fn pack(root: &Path) {
    for file in [
        "Drums/Kick 1.wav",
        "Drums/Kick 2.wav",
        "Drums/Kick 10.wav",
        "Drums/Snare Tight.wav",
        "Loops/Funky Kick Loop 120bpm.wav",
        "Loops/kick.wav",
        "MIDI/Bass Line.mid",
        "Presets/bells.syx",
        "Docs/readme.txt",
    ] {
        touch(&root.join(file));
    }
}

#[test]
fn folders_are_added_kept_and_read_back_with_their_index() {
    let settings = temp("settings");
    let samples = temp("samples");
    pack(&samples);
    let mut library = Library::new(Some(settings.clone()));
    let added = library.add_folder(&samples).unwrap();
    assert_eq!(added, samples);
    assert!(library.add_folder(&samples).is_err(), "twice");
    assert!(library.add_folder(&samples.join("Docs/readme.txt")).is_err(), "not a folder");
    assert!(library.add_folder(&samples.join("nothing")).is_err());
    let status = library.folders();
    assert_eq!((status.len(), status[0].files), (1, 8));

    // A new library on the same settings reads the folder and its index from disk.
    let mut again = Library::new(Some(settings.clone()));
    assert_eq!(again.folders()[0].files, 8);
    assert_eq!(again.files(Some(FileKind::Midi)).map(|f| f.rel).collect::<Vec<_>>(), ["MIDI/Bass Line.mid"]);
    again.remove_folder(&samples).unwrap();
    assert!(Library::new(Some(settings.clone())).folders().is_empty());
    assert!(again.remove_folder(&samples).is_err());
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&samples);
}

#[test]
fn search_ranks_exact_then_prefix_then_word_start_then_the_rest() {
    let samples = temp("search");
    pack(&samples);
    let mut library = Library::default();
    library.add_folder(&samples).unwrap();
    let names = |library: &mut Library, query: Query| -> Vec<String> {
        library.search(&query).iter().map(|f| f.name().to_string()).collect()
    };
    let found = names(&mut library, Query { text: "kick".into(), ..Query::default() });
    assert_eq!(found, ["kick.wav", "Kick 1.wav", "Kick 2.wav", "Kick 10.wav", "Funky Kick Loop 120bpm.wav"]);
    // Every word must match, in the name or the path below the folder.
    assert_eq!(names(&mut library, Query { text: "drums snare".into(), ..Query::default() }), ["Snare Tight.wav"]);
    assert_eq!(names(&mut library, Query { text: "KICK loop".into(), ..Query::default() }).len(), 2);
    assert!(names(&mut library, Query { text: "nothing like it".into(), ..Query::default() }).is_empty());
    // Kinds, a folder inside and the limit narrow it.
    assert_eq!(names(&mut library, Query { kinds: vec![FileKind::Midi], ..Query::default() }), ["Bass Line.mid"]);
    let within = Query { text: "kick".into(), within: Some(samples.join("Drums")), ..Query::default() };
    assert_eq!(names(&mut library, within).len(), 3);
    assert_eq!(names(&mut library, Query { limit: 2, ..Query::default() }).len(), 2);
    // Tags ([#1254]: a query's tags are the tag ids).
    let kick = samples.join("Loops").join("kick.wav").display().to_string();
    library.set_tag("Red", None, None, None).unwrap();
    let red = library.tag_id_of("Red").unwrap();
    library.tag(&kick, red, true).unwrap();
    assert_eq!(names(&mut library, Query { tags: vec![red], ..Query::default() }), ["kick.wav"]);
    let _ = std::fs::remove_dir_all(&samples);
}

#[test]
fn a_search_finds_a_name_by_any_part_of_it_with_or_without_spaces() {
    let ranked = |text: &str, name: &str, path: &str| rank(&words(text), name, path);
    // Any part of the name, without regard to case.
    assert_eq!(ranked("Grand", "GrandPianos", ""), Some(1));
    assert_eq!(ranked("piano", "GrandPianos", ""), Some(3));
    assert_eq!(ranked("ANDPIA", "GrandPianos", ""), Some(3));
    // Spaces and punctuation do not count, in the search or in the name.
    assert_eq!(ranked("grandpiano", "Grand Pianos", ""), Some(1));
    assert_eq!(ranked("grandpianos", "Grand-Pianos x64", ""), Some(1));
    assert_eq!(ranked("grand pianos", "GrandPianos", ""), Some(1));
    assert_eq!(ranked("kick01", "Kick 01.wav", ""), Some(1));
    assert_eq!(ranked("grand-pi", "Grand Pianos", ""), Some(1));
    // A word longer than the name's stem is no prefix of it, though the path holds it.
    assert_eq!(ranked("grandpianosx64", "Grand Pianos", "Keys/Grand Pianos x64.dll"), Some(3));
    assert_eq!(ranked("pianosx64", "Grand Pianos", "Keys/Grand Pianos x64.dll"), Some(3));
    // The path below the folder counts too, with or without its spaces.
    assert_eq!(ranked("grandpianos", "TP", "Keys/Grand Pianos x64.dll"), Some(3));
    // Every word must still match somewhere; punctuation alone matches nothing it is not in.
    assert_eq!(ranked("grand organ", "Grand Pianos", ""), None);
    assert_eq!(ranked("grandorgan", "Grand Pianos", ""), None);
    assert_eq!(ranked("-", "Grand Pianos", ""), None);
    // The exact name still comes first.
    assert_eq!(ranked("grandpianos", "GrandPianos", ""), Some(0));
}

#[test]
fn listing_shows_folders_first_in_natural_order_and_only_known_kinds() {
    let samples = temp("list");
    pack(&samples);
    let library = Library::default();
    let drums = library.list(&samples.join("Drums")).unwrap();
    assert_eq!(
        drums.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
        ["Kick 1.wav", "Kick 2.wav", "Kick 10.wav", "Snare Tight.wav"]
    );
    let top = library.list(&samples).unwrap();
    assert!(top.iter().all(|l| l.kind.is_none()), "only folders at the top");
    assert!(top.iter().any(|l| l.name == "Docs"), "folders are shown even when empty of known files");
    assert!(library.list(&samples.join("missing")).is_err());
    let _ = std::fs::remove_dir_all(&samples);
}

#[test]
fn holds_tells_whether_a_folder_has_files_of_a_kind() {
    let samples = temp("holds");
    pack(&samples);
    let mut library = Library::default();
    library.add_folder(&samples).unwrap();
    assert_eq!(library.holds(&samples.join("Drums"), &[FileKind::Sample]), Some(true));
    assert_eq!(library.holds(&samples.join("Drums"), &[FileKind::Midi]), Some(false));
    assert_eq!(library.holds(&samples.join("Docs"), &[]), Some(false));
    assert_eq!(library.holds(&std::env::temp_dir(), &[]), None, "not in the library");
    let _ = std::fs::remove_dir_all(&samples);
}

#[test]
fn natural_order_compares_numbers_as_numbers() {
    let mut names = vec!["Kick 10", "kick 2", "Kick 1", "Kick 02b", "Hat", "Kick"];
    names.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(names, ["Hat", "Kick", "Kick 1", "kick 2", "Kick 02b", "Kick 10"]);
}

#[test]
fn the_background_thread_reads_new_folders_and_refreshes() {
    let settings = temp("thread-settings");
    let samples = temp("thread");
    pack(&samples);
    let mut library = Library::new(Some(settings.clone()));
    library.start().unwrap();
    library.add_folder(&samples).unwrap();
    assert!(library.wait_idle(Duration::from_secs(20)));
    let status = library.folders();
    assert_eq!(status[0].files, 8);
    assert!(matches!(status[0].state, FolderState::Watching | FolderState::Polling), "{:?}", status[0].state);

    touch(&samples.join("Drums/Clap.wav"));
    library.refresh(Some(&samples)).unwrap();
    assert!(library.wait_idle(Duration::from_secs(20)));
    assert_eq!(library.folders()[0].files, 9);
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&samples);
}

#[test]
fn a_watched_folder_notices_new_files_by_itself() {
    let samples = temp("watch");
    pack(&samples);
    let mut library = Library::default();
    library.start().unwrap();
    library.add_folder(&samples).unwrap();
    assert!(library.wait_idle(Duration::from_secs(20)));
    if library.folders()[0].state != FolderState::Watching {
        return; // A system without file-system events (a network drive) polls instead.
    }
    touch(&samples.join("Loops/new loop.wav"));
    let until = Instant::now() + Duration::from_secs(60);
    while Instant::now() < until && library.folders()[0].files != 9 {
        library.poll();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(library.folders()[0].files, 9);
    let _ = std::fs::remove_dir_all(&samples);
}

#[test]
fn a_saved_index_is_brought_up_to_date_when_the_library_starts() {
    let settings = temp("start-settings");
    let samples = temp("start");
    pack(&samples);
    Library::new(Some(settings.clone())).add_folder(&samples).unwrap();
    // While Suhina was closed: a file went and a folder came.
    std::fs::remove_file(samples.join("Drums/Kick 1.wav")).unwrap();
    touch(&samples.join("New/hit.wav"));
    // Times have a second's resolution on some systems; make the saved ones old.
    let mut library = Library::new(Some(settings.clone()));
    let file = library.index_file(&samples).unwrap();
    let mut saved = FolderIndex::load(&samples, &file).unwrap();
    for time in saved.dirs.values_mut() {
        *time = 0;
    }
    saved.save(&samples, &file).unwrap();
    assert_eq!(library.folders()[0].files, 8, "the saved index, as it was");
    library.start().unwrap();
    assert!(library.wait_idle(Duration::from_secs(20)));
    let rels: Vec<String> = library.files(None).map(|f| f.rel).collect();
    assert!(rels.contains(&"New/hit.wav".to_string()) && !rels.contains(&"Drums/Kick 1.wav".to_string()), "{rels:?}");
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&samples);
}

#[test]
fn pins_recent_and_tags_are_kept() {
    let settings = temp("places");
    let mut library = Library::new(Some(settings.clone()));
    library.pin("device:overdrive").unwrap();
    library.record(Group::Instruments, "device:fm-synth").unwrap();
    library.set_tag("Vocals", Some("#AA00AA"), None, None).unwrap();
    let vocals = library.tag_id_of("Vocals").unwrap();
    library.tag("/x.wav", vocals, true).unwrap();
    let mut again = Library::new(Some(settings.clone()));
    assert_eq!(again.pinned(), ["device:overdrive"]);
    assert_eq!(again.recent(Group::Instruments), ["device:fm-synth"]);
    assert_eq!(again.item_tags("/x.wav"), [vocals]);
    assert!(again.tag_flat().iter().any(|t| t.name == "Vocals"));
    // The count the footer's dot hovers with, without copying the tagged items.
    assert_eq!(again.tagged_count(vocals), 1);
    assert_eq!(again.tagged_count(99999), 0);
    again.tag("/y.wav", vocals, true).unwrap();
    assert_eq!(again.tagged_count(vocals), 2);
    again.tag("/y.wav", vocals, false).unwrap();
    assert_eq!(again.tagged_count(vocals), 1);
    assert!(again.take_warnings().is_empty());
    let _ = std::fs::remove_dir_all(&settings);
}

#[test]
fn network_paths_are_polled() {
    if cfg!(windows) {
        assert!(on_network_drive(Path::new(r"\\server\share\samples")));
        assert!(!on_network_drive(Path::new(r"C:\samples")));
        assert!(!on_network_drive(Path::new(r"\\?\C:\samples")));
    }
    assert!(!on_network_drive(&std::env::temp_dir()));
}

#[test]
fn a_prepared_search_answers_as_a_search_does_and_a_cancelled_one_finds_nothing() {
    let samples = temp("prepared");
    pack(&samples);
    let mut library = Library::default();
    library.add_folder(&samples).unwrap();
    let query = Query { text: "kick".into(), ..Query::default() };
    let search = library.prepare_search(&query);
    assert!(search.files() > 0);
    let looking = std::sync::atomic::AtomicBool::new(false);
    assert_eq!(search.run(&looking), library.search(&query));
    looking.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(search.run(&looking).is_empty());
    // Fewer results than matches keep the best ones, in order.
    let two = Query { text: "kick".into(), limit: 2, ..Query::default() };
    assert_eq!(library.search(&two), library.search(&query)[..2]);
}

#[test]
fn the_same_name_in_several_folders_keeps_the_folders_order_under_a_limit() {
    let folders: Vec<_> = (0..16).map(|n| temp(&format!("same-name-{n}"))).collect();
    let mut library = Library::default();
    for folder in &folders {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("kick.wav"), b"x").unwrap();
        library.add_folder(folder).unwrap();
    }
    let all = library.search(&Query { text: "kick".into(), ..Query::default() });
    assert_eq!(all.len(), folders.len());
    for limit in 1..folders.len() {
        let some = library.search(&Query { text: "kick".into(), limit, ..Query::default() });
        assert_eq!(some, all[..limit], "limit {limit}");
    }
    for folder in &folders {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// A failed save of `forget` leaves the store as it was, so a later call tries again and the
/// records do not come back after a restart.
#[test]
fn forgetting_an_item_keeps_it_when_the_store_cannot_be_saved() {
    let settings = temp("forget-save-fails");
    let mut library = Library::new(Some(settings.clone()));
    library.pin("/a/kick.wav").unwrap();
    let blocked = settings.join("browser.json.saving");
    std::fs::create_dir(&blocked).unwrap();
    assert!(library.forget(Path::new("/a/kick.wav")).is_err());
    assert!(library.pinned().contains(&"/a/kick.wav".to_string()), "a failed save keeps the pin in memory");
    std::fs::remove_dir(&blocked).unwrap();
    library.forget(Path::new("/a/kick.wav")).unwrap();
    assert!(library.pinned().is_empty());
    let mut reopened = Library::new(Some(settings.clone()));
    assert!(reopened.pinned().is_empty(), "the successful retry is persisted");
    let _ = std::fs::remove_dir_all(&settings);
}

#[test]
fn a_moved_files_tag_records_move_with_it_and_the_revision_advances() {
    let settings = temp("relocate-tags");
    let mut library = Library::new(Some(settings.clone()));
    library.set_tag("Vocals", Some("#AA00AA"), None, None).unwrap();
    // The store's own tags carry ids; the first one drawn is Vocals here.
    let vocals = store::tags_iter(&library.tags().clone()).find(|t| t.name == "Vocals").map(|t| t.id).unwrap_or(1);
    library.tag("/a/loop.wav", vocals, true).unwrap();
    let before = library.tag_revision();
    library.relocate(Path::new("/a/loop.wav"), Path::new("/b/loop.wav")).unwrap();
    assert_eq!(library.item_tags("/b/loop.wav"), [vocals]);
    assert!(library.item_tags("/a/loop.wav").is_empty());
    assert_ne!(
        library.tag_revision(),
        before,
        "the sidebar's caches read the move as a change (a now-unused tag must dim again)"
    );
    // The counts go with the move: the file the tag carries is the moved one.
    assert_eq!(library.tagged_count(vocals), 1);
    assert!(library.take_warnings().is_empty());
    let _ = std::fs::remove_dir_all(&settings);
}

/// A folder kept for presets lists its presets and nothing else, so a plug-in's own audio files
/// stay out of the samples; the choice is kept over a restart, can be changed, and is read by
/// the background thread too (`docs/spec/browser.md` › Places).
#[test]
fn a_folder_lists_what_it_is_kept_for() {
    let settings = temp("content-settings");
    let folder = temp("content");
    for file in ["Tables/Saw.wav", "Presets/Lead.fxp", "Presets/Pad.vstpreset", "riff.mid"] {
        touch(&folder.join(file));
    }
    let rels = |library: &mut Library| library.files(None).map(|f| f.rel).collect::<Vec<_>>();
    let mut library = Library::new(Some(settings.clone()));
    library.add_folder_as(&folder, FolderContent::Presets).unwrap();
    assert_eq!(rels(&mut library), ["Presets/Lead.fxp", "Presets/Pad.vstpreset"]);
    assert_eq!(library.files(Some(FileKind::Sample)).count(), 0, "its audio files are not samples to find");

    // A new start reads the same from the saved index, and a refresh keeps to it.
    let mut library = Library::new(Some(settings.clone()));
    assert_eq!(library.folders()[0].content, FolderContent::Presets);
    assert_eq!(rels(&mut library).len(), 2);
    library.refresh(Some(&folder)).unwrap();
    assert_eq!(rels(&mut library).len(), 2);

    // Kept for samples: everything but the presets. Kept for everything: all of it.
    library.set_folder_content(&folder, FolderContent::Samples).unwrap();
    assert_eq!(rels(&mut library), ["Tables/Saw.wav", "riff.mid"]);
    library.set_folder_content(&folder, FolderContent::All).unwrap();
    assert_eq!(library.folders()[0].content, FolderContent::All);
    assert_eq!(rels(&mut library).len(), 4);
    assert!(
        library.set_folder_content(&folder.join("Tables"), FolderContent::Presets).is_err(),
        "not a folder of the library"
    );

    // On the background thread.
    library.start().unwrap();
    assert!(library.wait_idle(Duration::from_secs(20)));
    library.set_folder_content(&folder, FolderContent::Presets).unwrap();
    assert!(library.wait_idle(Duration::from_secs(20)));
    assert_eq!(rels(&mut library), ["Presets/Lead.fxp", "Presets/Pad.vstpreset"]);
    library.refresh(Some(&folder)).unwrap();
    assert!(library.wait_idle(Duration::from_secs(20)));
    assert_eq!(rels(&mut library).len(), 2, "a refresh reads it as a folder of presets again");
    drop(library);

    // An index saved for another content is not used: the folder is read for what it is kept for.
    let library = Library::new(Some(settings.clone()));
    let file = library.index_file(&folder).unwrap();
    FolderIndex::scan(&folder).save(&folder, &file).unwrap();
    let mut library = Library::new(Some(settings.clone()));
    assert_eq!(library.folders()[0].content, FolderContent::Presets);
    assert_eq!(rels(&mut library).len(), 0, "the index for everything is left unread");
    library.refresh(Some(&folder)).unwrap();
    assert_eq!(rels(&mut library).len(), 2);

    // A removed folder leaves no record of what it was kept for.
    library.remove_folder(&folder).unwrap();
    library.add_folder(&folder).unwrap();
    assert_eq!(library.folders()[0].content, FolderContent::All);
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&folder);
}

/// What browser.json says a folder is kept for is read only for the library's own folders and
/// only as a content this version knows; anything else is a folder kept for everything.
#[test]
fn a_folders_content_in_the_file_is_read_with_care() {
    let text = serde_json::json!({
        "folders": ["/music/presets", "/music/samples", "/music/odd"],
        "folder_content": {
            "/music/presets": "presets",
            "/music/samples": "samples",
            "/music/odd": "videos",
            "/music/elsewhere": "presets",
            "/music/number": 7,
        },
    });
    let mut warnings = Vec::new();
    let read = |value: &serde_json::Value, warnings: &mut Vec<String>| {
        crate::store::Store::from_map(value.as_object().unwrap(), warnings)
    };
    let store = read(&text, &mut warnings);
    assert_eq!(store.content_of(Path::new("/music/presets")), FolderContent::Presets);
    assert_eq!(store.content_of(Path::new("/music/samples")), FolderContent::Samples);
    assert_eq!(store.content_of(Path::new("/music/odd")), FolderContent::All);
    assert_eq!(store.folder_content.len(), 2, "a folder outside the list gets no record");
    let again = read(&store.to_json(), &mut warnings);
    assert_eq!(again, store);
    // A file from before folders had a content reads as before.
    let old = read(&serde_json::json!({ "folders": ["/music/presets"] }), &mut warnings);
    assert_eq!(old.content_of(Path::new("/music/presets")), FolderContent::All);
}
