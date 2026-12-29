// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::json;

use super::plugin_row;

#[test]
fn the_manager_uses_the_display_name_and_keeps_the_spec_for_its_switches() {
    let entry = |file: &str, shown: &str| json!({ "format": "vst2", "id": "35334155", "name": "Comp", "shown_name": shown, "file": file });
    let stereo = plugin_row(&entry("/vst2/Comp.dll", "Comp (Stereo)"));
    let mono = plugin_row(&entry("/vst2/Mono/Comp.dll", "Comp (Mono)"));
    assert_eq!((stereo.name.as_str(), mono.name.as_str()), ("Comp (Stereo)", "Comp (Mono)"));
    assert_eq!(mono.spec, "vst2:/vst2/Mono/Comp.dll#35334155");
    assert_ne!(stereo.spec, mono.spec);
    assert_eq!(plugin_row(&json!({"name": "Comp"})).name, "Comp");
}

#[test]
fn settings_read_only_the_plugin_sections_being_drawn() {
    use super::{App, settings_view::Page};
    use suhina_plugins::library::Library;

    let ctx = egui::Context::default();
    let draw = |app: &mut App| {
        let mut output = ctx.run_ui(Default::default(), |ui| {
            app.settings_contents(ui, ui.max_rect());
        });
        output.textures_delta.clear();
    };
    let window = || App::with_library(Library::new(None, Default::default()).without_standard_folders());
    let mut app = window();
    app.page.page = Page::Projects;
    draw(&mut app);
    assert!(!app.plugins.manager_read && !app.plugins.folders_read && app.plugins.summary.is_none());
    app.page.search = "plug-in actions".into();
    draw(&mut app);
    assert!(app.plugins.summary.is_some());
    assert!(!app.plugins.manager_read && !app.plugins.folders_read);
    app.page.search = "plug-in folders".into();
    draw(&mut app);
    assert!(app.plugins.folders_read && !app.plugins.manager_read);

    let mut remembered = window();
    remembered.page.page = Page::Plugins;
    remembered.page.window = true;
    draw(&mut remembered);
    assert!(remembered.plugins.folders_read && remembered.plugins.summary.is_some());
    assert!(!remembered.plugins.manager_read);

    let mut direct = window();
    direct.plugins.manager.open = true;
    draw(&mut direct);
    assert!(direct.plugins.manager_read && direct.plugins.folders_read);
    assert!(direct.plugins.summary.is_none());
}

#[test]
fn a_scan_refreshes_the_summary_and_manager_independently() {
    use super::{App, RunningScan, ScanDone, settings_view::Page};
    use suhina_plugins::library::{Library, ScanSummary};

    let ctx = egui::Context::default();
    let library = Library::new(None, Default::default()).without_standard_folders();
    let mut app = App::with_library(library.clone());
    app.plugins.summary = Some(ScanSummary { found: 5, ..Default::default() });
    app.plugins.folders_read = true;
    app.plugins.manager_read = true;
    app.plugins.scanning = true;
    let (send, receive) = std::sync::mpsc::channel();
    app.scan = Some(RunningScan { receive, progress: Default::default(), started: std::time::Instant::now() });
    send.send(ScanDone { library, report: Ok((0, 0)) }).unwrap();
    app.poll_scan(&ctx);
    assert!(!app.plugins.scanning && !app.plugins.manager_read && !app.plugins.folders_read);
    app.page.page = Page::Plugins;
    let mut output = ctx.run_ui(Default::default(), |ui| {
        app.settings_page(ui);
    });
    output.textures_delta.clear();
    assert!(app.plugins.folders_read);
    assert_eq!(app.plugins.summary, Some(ScanSummary::default()));
    assert!(!app.plugins.manager_read);
}
