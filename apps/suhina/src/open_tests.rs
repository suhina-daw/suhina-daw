// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A window with nothing started, around `app`.
fn window(app: App) -> Window {
    Window {
        app,
        agents: None,
        splash: None,
        start_up: None,
        graphics_now: Graphics::default(),
        editors_embeddable: false,
        see_through: Some(false),
        blurred: false,
        themes: theme_io::ThemeIo::new(theme_files::ThemeFiles::new(None)).unwrap(),
        themes_folder: None,
        folder_moved: false,
        data_folder: String::new(),
        theme_error: None,
        recent: recent::Recent::load(None),
        #[cfg(target_os = "macos")]
        mac_menu: None,
    }
}

/// The themes' worker starts again after a move let go of its folder, even when that folder is
/// still the one Settings names, and what the status bar says of the move stays.
#[test]
fn themes_are_saved_again_after_a_move_and_its_message_stays() {
    let folder = std::env::temp_dir().join(format!("suhina-themes-after-move-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&folder);
    let mut app = App::new();
    app.set_default_themes_folder(folder.clone());
    let mut window = window(app);
    let ctx = eframe::egui::Context::default();
    window.sync_themes(&ctx);
    assert_eq!(window.themes_folder.as_ref(), Some(&folder));
    window.release_themes();
    window.folder_moved = true;
    window.app.set_status(Status::Done("Moved".into()));
    window.sync_themes(&ctx);
    assert_eq!(window.themes_folder.as_ref(), Some(&folder));
    assert!(matches!(window.app.status(), Status::Done(message) if message == "Moved"));
    window.themes.queue(suhina_ui::settings::themes::FileAction::Save { id: "night".into(), theme: Box::default() });
    // Ending the worker waits for what was queued.
    window.themes.finish();
    assert!(folder.join("night").is_dir(), "the theme was written");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_project_blocked_by_a_native_panel_is_not_remembered() {
    struct Panel;
    impl suhina_session::LiveOutput for Panel {
        fn info(&self) -> suhina_session::OutputInfo {
            Default::default()
        }
        fn control_panel_open(&self) -> bool {
            true
        }
    }
    let path = std::env::temp_dir().join(format!("suhina-blocked-open-{}.suhina", std::process::id()));
    Session::new(Default::default()).save(&path, false).unwrap();
    let mut app = App::new();
    let mut session = Session::new(Default::default());
    let mut renderer =
        suhina_engine::Renderer::stopped(session.project(), &Default::default(), 48_000, suhina_session::devices())
            .unwrap();
    session.attach_player(suhina_session::Player::with_output(renderer.controller(), None, std::sync::Arc::new(Panel)));
    let active = app.projects_mut().add(session, None).unwrap();
    let mut window = window(app);
    window.open(&path, OpenAs::NewTab);
    assert!(window.recent.existing().is_empty());
    assert_eq!(window.app.projects().active(), Some(active));
    assert_eq!(window.app.projects().len(), 1);
    assert!(matches!(window.app.status(), Status::Error(message) if message.contains("control panel")));
    std::fs::remove_file(path).unwrap();
}

/// Settings, keys and recent projects the new folder had are kept, and are the ones in use after
/// the move: the ones of the old folder are not written over them.
#[test]
fn what_the_new_settings_folder_had_is_kept_and_used() {
    let folder = std::env::temp_dir().join(format!("suhina-kept-settings-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let theirs = Settings { theme: "day".into(), ..Settings::default() }.to_text();
    std::fs::write(folder.join(SETTINGS_FILE), &theirs).unwrap();
    std::fs::write(folder.join(RECENT_FILE), "their project\n").unwrap();
    let ctx = eframe::egui::Context::default();
    let mut window = window(App::new());
    window.app.set_settings(&ctx, Settings { theme: "night".into(), ..Settings::default() });
    window.data_folder = folder.display().to_string();
    assert!(window.use_kept_files(&ctx, &folder, &[]));
    assert_eq!(window.app.settings().theme, "day");
    assert_eq!(window.app.settings().data_folder, window.data_folder);
    assert!(window.app.take_changed_settings().is_none(), "nothing to write over them");
    assert_eq!(std::fs::read_to_string(folder.join(SETTINGS_FILE)).unwrap(), theirs);
    assert_eq!(load_settings(Some(&folder)).0.theme, "day", "and at the next start");
    // The files the move copied are the ones in use already.
    window.app.set_settings(&ctx, Settings { theme: "night".into(), ..Settings::default() });
    let copied = [(PathBuf::from("old"), folder.join(SETTINGS_FILE))];
    assert!(!window.use_kept_files(&ctx, &folder, &copied));
    assert_eq!(window.app.settings().theme, "night");
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Settings that could not be saved do not move the settings folder: it stays in use, and the
/// setting names it again.
#[test]
fn a_failed_save_leaves_the_settings_folder_where_it_is() {
    let ctx = eframe::egui::Context::default();
    let mut window = window(App::new());
    window.data_folder = "in use".into();
    window.app.set_settings(&ctx, Settings { data_folder: "chosen".into(), ..Settings::default() });
    window.settings_saved(&ctx, Err("no room".into()), "chosen");
    assert_eq!(window.data_folder, "in use");
    assert_eq!(window.app.settings().data_folder, "in use");
    assert!(!window.folder_moved);
    assert!(matches!(window.app.status(), Status::Error(message) if message == "no room"));
}

/// Saving over a settings file that is a link writes the file it names and keeps the link, so a
/// move of the settings folder still finds it.
#[cfg(unix)]
#[test]
fn a_linked_settings_file_is_written_through_its_link() {
    let folder = std::env::temp_dir().join(format!("suhina-linked-settings-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&folder);
    let from = folder.join("from");
    std::fs::create_dir_all(&from).unwrap();
    let (target, link) = (folder.join("mine.txt"), from.join(SETTINGS_FILE));
    std::os::unix::fs::symlink(&target, &link).unwrap();
    // The file it names is not there: an error, and the link stays as it was.
    assert!(write_whole(&link, "theme = night\n").is_err());
    assert_eq!(std::fs::read_link(&link).unwrap(), target);
    assert!(!target.exists() && !suhina_fs::beside(&link).exists());
    std::fs::write(&target, "theme = day\n").unwrap();
    let is_link = || std::fs::symlink_metadata(&link).is_ok_and(|m| m.is_symlink());
    write_whole(&link, "theme = night\n").unwrap();
    assert!(is_link());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "theme = night\n");
    for (to, switched) in [("refused", Err("no pointer".to_string())), ("moved", Ok(()))] {
        let moved = data_folder::move_data(&from, &folder.join(to), false, true, || switched.clone());
        assert_eq!(moved.is_ok(), switched.is_ok());
        assert!(is_link() && target.is_file());
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
