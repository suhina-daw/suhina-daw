// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::path::PathBuf;

#[test]
fn choosing_the_format_swaps_the_file_names_extension() {
    assert_eq!(with_extension("/mixes/Song.wav", "ogg"), "/mixes/Song.ogg");
    assert_eq!(with_extension("Song", "flac"), "Song.flac");
    assert_eq!(with_extension("  /a/b/night.drive.WAV ", "ogg"), "/a/b/night.drive.ogg");
    assert_eq!(with_extension("", "wav"), "");
    // The separators the user typed stay as they typed them, a Windows path included.
    assert_eq!(with_extension(r"C:\mixes\Song.wav", "ogg"), r"C:\mixes\Song.ogg");
    // A folder's own path has no file to rename, and neither has "." or "..".
    assert_eq!(with_extension("/mixes/", "ogg"), "/mixes/");
    assert_eq!(with_extension(".", "ogg"), ".");
    assert_eq!(with_extension("..", "ogg"), "..");
    assert_eq!(with_extension("/a/b/Song", "mp3"), "/a/b/Song.mp3");
}

#[test]
fn a_running_export_dialog_shows_its_progress_bar_and_continues_in_the_background() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT as _, Queryable};

    struct Probe {
        dialog: ExportDialog,
        choice: Option<ExportChoice>,
    }

    let mut dialog = ExportDialog::new(PathBuf::from("/mixes/Song.wav"));
    dialog.busy = true;
    dialog.progress = ExportProgressSnapshot { stage: ExportStage::Rendering, done: 250, total: 1000 };
    let probe = Probe { dialog, choice: None };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(800.0, 500.0)).build_ui_state(
        |ui, probe: &mut Probe| {
            if probe.choice.is_none() {
                probe.choice = show_export(ui, ui.max_rect(), &mut probe.dialog, &Project::default());
            }
        },
        probe,
    );
    harness.run();
    let bar = harness.get_by_role_and_label(egui::accesskit::Role::ProgressIndicator, "Export progress");
    assert_eq!(bar.accesskit_node().numeric_value(), Some(25.0), "the bar shows frames rendered against total");
    harness.get_by_label("Exporting… rendering 25%");
    assert!(harness.query_by_label("Export the mix to the file").is_none(), "no second export while one runs");
    assert!(harness.get_by_label("File to export to").accesskit_node().is_disabled(), "the file waits while busy");
    assert!(
        harness.get_by_label("Format From the file name").accesskit_node().is_disabled(),
        "the format waits while busy"
    );
    assert!(
        harness.get_by_label("Browse for the file to export to").accesskit_node().is_disabled(),
        "Browse waits while busy"
    );
    assert!(harness.get_by_label("Normalize").accesskit_node().is_disabled(), "options wait while busy");
    harness.get_by_label("Continue in background").click();
    harness.run();
    assert!(matches!(harness.state().choice, Some(ExportChoice::Background)));

    // Cancelling the running export and closing it are distinct choices; a gathering export's
    // close still cancels the gather.
    let mut dialog = ExportDialog::new(PathBuf::from("/mixes/Song.wav"));
    dialog.busy = true;
    dialog.progress = ExportProgressSnapshot { stage: ExportStage::Encoding, done: 1, total: 2 };
    let probe = Probe { dialog, choice: None };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(800.0, 500.0)).build_ui_state(
        |ui, probe: &mut Probe| {
            if probe.choice.is_none() {
                probe.choice = show_export(ui, ui.max_rect(), &mut probe.dialog, &Project::default());
            }
        },
        probe,
    );
    harness.run();
    let bar = harness.get_by_role_and_label(egui::accesskit::Role::ProgressIndicator, "Export progress");
    assert_eq!(bar.accesskit_node().numeric_value(), Some(50.0));
    harness.get_by_label("Exporting… encoding 50%");
    harness.get_by_label("Cancel exporting").click();
    harness.run();
    assert!(matches!(harness.state().choice, Some(ExportChoice::Cancel)));
}

#[test]
fn six_cells_with_two_formats_preview_twelve_files_and_keep_the_same_selection() {
    let p = crate::demo::demo_project();
    let mut dialog = ExportDialog::new("/mixes/Song.wav".into());
    dialog.clock = Clock::new(&p, 48000, Some([4.0, 12.0]));
    dialog.sources.capture(&p, &[]);
    let mut range = Range::first(&dialog.clock);
    range.cells = BTreeSet::from([Source::Main, Source::Track(p.tracks[0].id), Source::Track(p.tracks[1].id)]);
    dialog.ranges = vec![range.clone(), range];
    dialog.ranges[1].name = "Chorus".into();
    dialog.matrix = true;
    dialog.output = Output::from_queue(
        &json!({"path":"mixes","matrix":{"pattern":"{range}/{source}","formats":[{"format":"wav"},{"format":"mp3"}]}}),
    );
    let params = dialog.request().unwrap();
    let names = suhina_session::export_preview(&p, "Song", Path::new("mixes"), &params["matrix"]).unwrap();
    assert_eq!(names.len(), 12);
    dialog.refresh(&p, &egui::Context::default());
    let timeline = 2.0 * dialog.ranges[0].seconds(&dialog.clock, 0.0);
    assert_eq!(dialog.preview.seconds, timeline, "stems stay aligned across all codecs");
    assert_eq!(dialog.preview.bytes, timeline * 3.0 * dialog.output.bytes_per_second(true));
    assert!(names.contains(&PathBuf::from("mixes/Selection/Main.wav")));
    assert!(names.contains(&PathBuf::from("mixes/Chorus/Main.mp3")));
    dialog.switch();
    assert_eq!(dialog.request().unwrap()["matrix"]["ranges"][0]["start"], 4.0);
    dialog.switch();
    assert_eq!(dialog.request().unwrap(), params);
}

#[test]
fn a_new_destination_invalidates_replacement_consent_and_queue_reservations_cannot_be_overwritten() {
    let p = crate::demo::demo_project();
    let mut dialog = ExportDialog::new("mixes/Song.wav".into());
    dialog.clock = Clock::new(&p, 48000, None);
    dialog.ranges = vec![Range::first(&dialog.clock)];
    let ctx = egui::Context::default();
    let target = PathBuf::from("mixes").join("Song.wav");
    dialog.queue.receive(json!({"jobs":[{"job":5,"files":[target],"status":"pending"}]}));
    dialog.refresh(&p, &ctx);
    assert_eq!(dialog.preview.files().unwrap().reserved, 1);
    dialog.preview.replace = true;
    assert!(!dialog.preview.ready());
    dialog.output.file = "Another.wav".into();
    dialog.refresh(&p, &ctx);
    assert!(!dialog.preview.replace);
    assert_eq!(dialog.preview.files().unwrap().reserved, 0);
}

#[test]
fn a_narrow_dialog_keeps_the_inspector_accessible_and_disables_unavailable_ranges() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT as _, Queryable};
    let project = crate::demo::demo_project();
    let mut dialog = ExportDialog::new("mixes/Song.wav".into());
    dialog.clock = Clock::new(&project, 48000, None);
    dialog.ranges = vec![Range::first(&dialog.clock)];
    dialog.sources.capture(&project, &[]);
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(530.0, 680.0)).build_ui_state(
        move |ui, state: &mut ExportDialog| {
            let _ = show_export(ui, ui.max_rect(), state, &project);
        },
        dialog,
    );
    h.run();
    assert!(h.get_by_label("Export range Selection").accesskit_node().is_disabled());
    h.get_by_label("Settings").click();
    h.run();
    h.get_by_label("Export folder");
    h.get_by_label("Sources").click();
    h.run();
    h.get_by_label("Export Start");
    h.get_by_label("Render matrix…").click();
    h.run();
    h.get_by_label("Add range").click();
    h.run();
    assert_eq!(h.state().ranges.len(), 2);
    h.get_by_label("Export Main in Range 2").click();
    h.run();
    h.key_press(Key::ArrowLeft);
    h.run();
    h.key_press(Key::Space);
    h.run();
    assert!(h.state().ranges.iter().all(|r| !r.cells.contains(&Source::Main)));
}

#[test]
fn editing_a_queued_destination_keeps_the_captured_project_and_ranges() {
    let captured = json!({
        "job":7,"title":"Yesterday","path":"out",
        "matrix":{"project":"Yesterday","date":"2026-03-19","pattern":"{project}/{source}",
        "ranges":[{"name":"Bridge","start":17,"end":24,"sources":[16]}],
        "formats":[{"format":"flac","sampleRate":44100,"bitDepth":"16","dither":false}]}
    });
    let mut dialog = ExportDialog::new("other/Today.wav".into());
    dialog.queue.edit =
        Some(queue::Edit { id: 7, matrix: captured["matrix"].clone(), output: Output::from_queue(&captured) });
    dialog.pick_folder(Path::new("revised"));
    let request = dialog.request().unwrap();
    assert_eq!(request["job"], 7);
    assert_eq!(request["path"], "revised");
    for key in ["project", "date", "pattern", "ranges", "formats"] {
        assert_eq!(request["matrix"][key], captured["matrix"][key]);
    }
    assert_eq!(dialog.output.folder, "other");
}

#[test]
fn queue_buttons_refer_to_job_ids_even_if_the_order_changes() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut dialog = ExportDialog::new("folder/Untitled.wav".into());
    dialog.queue_result(json!({"jobs":[
        {"job":36,"status":"paused","title":"Yesterday","files":["first.wav"]},
        {"job":3,"status":"finished","title":"Completed","files":["done.mp3"]},
        {"job":9,"status":"attention","title":"Today","error":"Missing audio","files":["today.wav"],"missing":["kick.wav"]}
    ]}));
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(990.0, 700.0)).build_ui_state(
        |ui, (state, action): &mut (ExportDialog, Option<ExportChoice>)| {
            if action.is_none() {
                *action = show_export(ui, ui.max_rect(), state, &Project::default());
            }
        },
        (dialog, None),
    );
    h.run();
    h.get_by_label("Retry job 36");
    h.get_by_label("Missing files… job 9");
    assert!(h.query_by_label("Retry job 3").is_none());
    h.get_by_label("Move up job 9").click();
    h.run();
    assert_eq!(
        h.state().1,
        Some(ExportChoice::Export(ExportJob { command: "queue.move", params: json!({"job":9,"index":1}) }))
    );
}
