// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

fn dialog(lists: Lists) -> Harness<'static, (DialogState, Option<Choice>)> {
    Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 600.0)).build_ui_state(
        move |ui, (state, chosen): &mut (DialogState, Option<Choice>)| {
            let area = ui.max_rect();
            if let Some(choice) = show(ui, area, state, &lists) {
                *chosen = Some(choice);
            }
        },
        (DialogState::default(), None),
    )
}

#[test]
fn the_dialog_makes_new_projects_and_opens_recent_ones() {
    let lists = Lists {
        recent: vec![PathBuf::from("songs/Night.suhina")],
        templates: vec![
            PathBuf::from("templates/Beat.suhina"),
            PathBuf::from("templates/Groove.suhina"),
            PathBuf::from("templates/Old.als"),
        ],
        templates_folder: "templates".into(),
        new_returns: true,
        ..Lists::default()
    };
    let mut harness = dialog(lists);
    harness.run();
    harness.get_by_label("New blank project").click();
    harness.run();
    assert_eq!(harness.state().1, Some(Choice::NewBlank { returns: true }));
    // The other way, for this project only (#898).
    harness.get_by_label("New blank project without returns").click();
    harness.run();
    assert_eq!(harness.state().1, Some(Choice::NewBlank { returns: false }));
    harness.get_by_label("Template Beat").click();
    harness.run();
    assert_eq!(harness.state().1, Some(Choice::NewFromTemplate("templates/Beat.suhina".into())));
    harness.get_by_label("Template Groove").click();
    harness.run();
    assert_eq!(harness.state().1, Some(Choice::NewFromTemplate("templates/Groove.suhina".into())));
    harness.get_by_label("Recent Night").click();
    harness.run();
    assert_eq!(harness.state().1, Some(Choice::Open("songs/Night.suhina".into())));
}

/// Projects and templates of the same name: each row opens its own (#1229).
#[test]
fn rows_of_the_same_name_open_their_own_project() {
    let lists = Lists {
        recent: vec![PathBuf::from("a/Song.suhina"), PathBuf::from("b/Song.suhina")],
        templates: vec![PathBuf::from("templates/Song.suhina"), PathBuf::from("templates/Song.als")],
        templates_folder: "templates".into(),
        ..Lists::default()
    };
    let mut harness = dialog(lists);
    harness.run();
    for (label, at, choice) in [
        ("Recent Song", 0, Choice::Open("a/Song.suhina".into())),
        ("Recent Song", 1, Choice::Open("b/Song.suhina".into())),
        ("Template Song", 0, Choice::NewFromTemplate("templates/Song.suhina".into())),
        ("Template Song", 1, Choice::NewFromTemplate("templates/Song.als".into())),
    ] {
        let mut rows: Vec<_> = harness.query_all_by_label(label).collect();
        assert_eq!(rows.len(), 2, "{label}");
        rows.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
        rows[at].click();
        harness.run();
        assert_eq!(harness.state().1, Some(choice));
    }
}

#[test]
fn a_typed_path_is_opened_and_escape_closes() {
    let mut harness = dialog(Lists::default());
    harness.run();
    harness.get_by_label("Project path").click();
    harness.run();
    harness.get_by_label("Project path").type_text("\"C:/songs/a.als\"");
    harness.run();
    harness.get_by_label("Open the project at the path").click();
    harness.run();
    assert_eq!(harness.state().1, Some(Choice::Open("C:/songs/a.als".into())));
    harness.state_mut().1 = None;
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(harness.state().1, Some(Choice::Close));
}

#[test]
fn the_save_prompt_makes_the_path_from_name_and_folder() {
    let prompt = SavePrompt {
        template: false,
        name: String::new(),
        folder: "songs".into(),
        focus: true,
        collect: false,
        live_set: false,
    };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 600.0)).build_ui_state(
        |ui, (prompt, chosen): &mut (SavePrompt, Option<SaveChoice>)| {
            let area = ui.max_rect();
            if let Some(choice) = show_save(ui, area, prompt) {
                *chosen = Some(choice);
            }
        },
        (prompt, None),
    );
    harness.run();
    // Without a name there is nothing to save.
    harness.get_by_label("Save").click();
    harness.run();
    assert_eq!(harness.state().1, None);
    harness.get_by_label("Name").click();
    harness.run();
    harness.get_by_label("Name").type_text("Night drive");
    harness.run();
    harness.get_by_label("Save").click();
    harness.run();
    assert_eq!(harness.state().1, Some(SaveChoice::Save(Path::new("songs").join("Night drive.suhina"))));
    // The format choice: a copy as a Live Set takes the .als extension.
    harness.get_by_label("A copy as an Ableton Live Set (.als)").click();
    harness.run();
    assert!(harness.state().0.live_set);
    harness.get_by_label("Save").click();
    harness.run();
    assert_eq!(harness.state().1, Some(SaveChoice::Save(Path::new("songs").join("Night drive.als"))));
    harness.get_by_label("Cancel saving").click();
    harness.run();
    assert_eq!(harness.state().1, Some(SaveChoice::Cancel));
}

#[test]
fn the_offer_of_a_backup_opens_shows_or_ignores_it() {
    for (label, choice) in [
        ("Open the backup", RecoveryChoice::Open),
        ("Show the backup's folder", RecoveryChoice::ShowFolder),
        ("Ignore the backup", RecoveryChoice::Ignore),
        ("Close Backup found", RecoveryChoice::Ignore),
    ] {
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 600.0)).build_ui_state(
            |ui, chosen: &mut Option<RecoveryChoice>| {
                let area = ui.max_rect();
                if let Some(choice) = show_recovery(ui, area, "Song", "2026-10-15 14:05", true) {
                    *chosen = Some(choice);
                }
            },
            None,
        );
        harness.run();
        harness.get_by_label(label).click();
        harness.run();
        assert_eq!(*harness.state(), Some(choice), "{label}");
    }
}
