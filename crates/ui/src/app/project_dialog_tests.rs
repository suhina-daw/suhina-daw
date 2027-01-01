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
fn the_type_field_decides_the_save_names_extension() {
    assert_eq!(
        save_path("songs", "Night drive", SaveFormat::Suhina),
        Some(Path::new("songs").join("Night drive.suhina"))
    );
    assert_eq!(
        save_path("songs", "Night drive.dawproject", SaveFormat::Suhina),
        Some(Path::new("songs").join("Night drive.suhina"))
    );
    assert_eq!(
        save_path("songs", "Night drive", SaveFormat::Dawproject),
        Some(Path::new("songs").join("Night drive.dawproject"))
    );
    assert_eq!(
        save_path("songs", "Night drive.suhina", SaveFormat::Dawproject),
        Some(Path::new("songs").join("Night drive.dawproject"))
    );
    assert_eq!(
        save_path("songs", "Night drive.SUHINA", SaveFormat::Suhina),
        Some(Path::new("songs").join("Night drive.SUHINA"))
    );
    assert_eq!(
        save_path("songs", "Night drive.dawproject", SaveFormat::Dawproject),
        Some(Path::new("songs").join("Night drive.dawproject"))
    );
    assert_eq!(save_path("songs", "a/b", SaveFormat::Suhina), None);
    assert_eq!(save_path("songs", "", SaveFormat::Suhina), None);
    let mut name = "Night drive.dawproject".to_string();
    retarget_name(&mut name, SaveFormat::Suhina);
    assert_eq!(name, "Night drive.suhina");
    let mut plain = "Night drive".to_string();
    retarget_name(&mut plain, SaveFormat::Dawproject);
    assert_eq!(plain, "Night drive");
}

#[test]
fn the_save_prompt_makes_the_path_from_name_and_folder() {
    let prompt = SavePrompt {
        template: false,
        name: String::new(),
        folder: "songs".into(),
        focus: true,
        collect: false,
        format: SaveFormat::Suhina,
        replace: None,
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
    harness.get_by_label("Cancel saving").click();
    harness.run();
    assert_eq!(harness.state().1, Some(SaveChoice::Cancel));
}

#[test]
fn a_name_that_is_only_the_extension_is_refused() {
    assert_eq!(save_path("songs", ".dawproject", SaveFormat::Dawproject), None);
    assert_eq!(save_path("songs", ".suhina", SaveFormat::Suhina), None);
    assert_eq!(
        save_path("songs", "Night drive", SaveFormat::Dawproject),
        Some(Path::new("songs").join("Night drive.dawproject"))
    );
}

#[test]
fn the_type_field_saves_a_dawproject() {
    let prompt = SavePrompt {
        template: false,
        name: "Night drive".into(),
        folder: "songs".into(),
        focus: true,
        collect: false,
        format: SaveFormat::Suhina,
        replace: None,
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
    harness.get_by_label("Type Suhina project (.suhina)").click();
    harness.run();
    harness.get_by_label("DAWproject (.dawproject)").click();
    harness.run();
    assert_eq!(harness.state().0.format, SaveFormat::Dawproject);
    harness.get_by_label("Save").click();
    harness.run();
    assert_eq!(harness.state().1, Some(SaveChoice::Save(Path::new("songs").join("Night drive.dawproject"))));
}

#[test]
fn an_existing_file_asks_before_it_is_replaced() {
    let dir = std::env::temp_dir().join(format!("suhina-save-replace-{}", std::process::id()));
    let _fresh = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Night drive.suhina");
    std::fs::write(&file, b"already here").unwrap();
    let prompt = SavePrompt {
        template: false,
        name: "Night drive".into(),
        folder: dir.display().to_string(),
        focus: true,
        collect: false,
        format: SaveFormat::Suhina,
        replace: None,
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
    harness.get_by_label("Save").click();
    harness.run();
    assert_eq!(harness.state().1, None, "the file is not replaced yet");
    assert_eq!(harness.state().0.replace.as_deref(), Some(file.as_path()));
    // Cancelling the question goes back to the name and folder.
    harness.get_by_label("Cancel replacing").click();
    harness.run();
    assert_eq!(harness.state().0.replace, None);
    assert_eq!(harness.state().1, None);
    harness.get_by_label("Save").click();
    harness.run();
    harness.get_by_label("Replace file").click();
    harness.run();
    assert_eq!(harness.state().1, Some(SaveChoice::Save(file.clone())));
    let _clean = std::fs::remove_dir_all(&dir);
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

#[test]
fn save_preview_keeps_the_destination_and_name() {
    let folder = format!("{}Destination", "a very long folder/".repeat(12));
    let prompt = SavePrompt {
        template: false,
        name: "Track".into(),
        folder: folder.clone(),
        focus: true,
        collect: false,
        format: SaveFormat::Suhina,
        replace: None,
    };
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900., 600.)).build_ui_state(
        |ui, prompt: &mut SavePrompt| {
            show_save(ui, ui.max_rect(), prompt);
        },
        prompt,
    );
    h.run_steps(5);
    assert_eq!(h.state().folder, folder);
    assert!(h.output().shapes.iter().any(|s| matches!(&s.shape,egui::Shape::Text(t) if !t.galley.elided && t.galley.text().contains("Destination") && t.galley.text().contains("Track") && t.galley.text().contains('\u{2026}') && t.galley.size().x <= SAVE_WIDTH)));
}
