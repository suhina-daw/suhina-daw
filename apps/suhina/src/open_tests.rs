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
