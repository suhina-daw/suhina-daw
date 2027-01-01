// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::exports::RememberedExport;
use super::*;
use crate::settings::RENDER_THREAD_CHOICES;

/// A project tab keeps its picked devices and its piano-roll selection; another project's tab
/// must not inherit them through the window's shared state.
#[test]
fn a_tab_keeps_its_device_and_piano_roll_state() {
    let mut app = App::new();
    let id = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    app.projects_mut().execute("device.add", &json!({"track": 1, "id": "utility"})).unwrap();
    app.device_focus = true;
    app.device_picks = vec![(TrackId(1), detail_view::DeviceAt(vec![0]))];
    app.piano_roll.focused = true;

    app.stash_shown();
    app.device_focus = false;
    app.device_picks.clear();
    app.piano_roll.focused = false;
    let stash = app.stashes.remove(&id).unwrap();
    app.restore(id, stash);

    assert!(app.device_focus);
    assert_eq!(app.device_picks, [(TrackId(1), detail_view::DeviceAt(vec![0]))]);
    assert!(app.piano_roll.focused);
}

#[test]
fn switching_tabs_keeps_each_tabs_device_and_piano_roll_state() {
    let mut app = App::new();
    let first = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    app.projects_mut().execute("device.add", &json!({"track": 1, "id": "utility"})).unwrap();
    app.piano_roll.quantize.amount = 37.0;
    app.device_focus = true;
    app.device_picks = vec![(TrackId(1), detail_view::DeviceAt(vec![0]))];
    app.piano_roll.focused = true;
    let second = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();

    app.projects.switch(first).unwrap();
    app.follow_active(&egui::Context::default());
    assert!(app.device_focus && app.piano_roll.focused, "the first tab keeps its state");
    assert_eq!(app.piano_roll.quantize.amount, 37.0);

    app.projects.switch(second).unwrap();
    app.follow_active(&egui::Context::default());
    assert!(!app.device_focus, "the second tab has no picked device");
    assert!(app.device_picks.is_empty());
    assert!(!app.piano_roll.focused, "the second tab has no piano-roll focus");
    assert_eq!(app.piano_roll.quantize.amount, 37.0, "quantise stays with the window, not the tab");
}

#[test]
fn a_device_removed_while_a_tab_is_inactive_is_not_picked_on_return() {
    let mut app = App::new();
    let first = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    app.projects_mut().execute("device.add", &json!({"track": 1, "id": "utility"})).unwrap();
    app.device_focus = true;
    app.device_picks = vec![(TrackId(1), detail_view::DeviceAt(vec![0]))];
    let second = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    app.projects_mut().execute_in(Some(first), "device.remove", &json!({"track": 1, "device": 0})).unwrap();

    app.projects.switch(first).unwrap();
    app.follow_active(&egui::Context::default());
    assert!(!app.device_focus);
    assert!(app.device_picks.is_empty(), "the removed device does not leave an index pick behind");
    assert_ne!(second, first);
}

#[test]
fn deleting_the_last_member_selects_the_nearest_surviving_neighbour() {
    for command in ["track.delete", "track.cut"] {
        for following in [false, true] {
            let builder =
                suhina_test_support::ProjectBuilder::new().midi_track(1, "A").midi_track(2, "B").midi_track(3, "C");
            let builder = if following { builder.midi_track(4, "D") } else { builder };
            let mut session = Session::new(builder.build_without_ids());
            session.execute("track.group", &json!({"tracks": [3], "name": "G"})).unwrap();
            let mut app = App::new();
            app.set_session(session, &[]);
            app.select_tracks(vec![TrackId(3)]);
            app.run(&Action::new(command, json!({"tracks": [3]})));
            let expected = TrackId(if following { 4 } else { 2 });
            assert_eq!(app.view.selected_tracks, [expected], "{command}, following={following}");
            assert_eq!(app.arrangement.selected_tracks, [expected]);
        }
    }
}

/// The detail area publishes its state for a controller's Detail View and Clip/Device View LEDs,
/// including when the window changes it without the controller.
#[test]
fn the_window_publishes_its_detail_state() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.detail_open = false;
    app.detail_showing = detail_view::Showing::Devices;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    assert_eq!(
        harness.state().session().unwrap().view_state(),
        suhina_session::ViewState { detail_open: false, detail_devices: false }
    );
    harness.state_mut().detail_open = true;
    harness.run();
    assert_eq!(
        harness.state().session().unwrap().view_state(),
        suhina_session::ViewState { detail_open: true, detail_devices: true }
    );
    harness.state_mut().detail_showing = detail_view::Showing::Clip;
    harness.run();
    assert_eq!(
        harness.state().session().unwrap().view_state(),
        suhina_session::ViewState { detail_open: true, detail_devices: false }
    );
    harness.state_mut().detail_open = false;
    harness.state_mut().detail_showing = detail_view::Showing::Devices;
    harness.run();
    assert_eq!(
        harness.state().session().unwrap().view_state(),
        suhina_session::ViewState { detail_open: false, detail_devices: false }
    );
}

/// The detail state still reaches controllers on a frame whose main view does not render: the
/// large sample map (or the detail area's height guard) skips the views' devices_asked call.
#[test]
fn the_window_publishes_its_detail_state_while_the_large_sample_map_hides_the_view() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.detail_open = false;
    app.detail_showing = detail_view::Showing::Devices;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.state_mut().do_action("view.sampleMap", &mut Vec::new());
    harness.run_steps(3);
    assert!(harness.state().sample_map.view.large, "the large sample map takes the main area");
    harness.state_mut().queue_action("view.detail");
    harness.run();
    assert!(harness.state().detail_open, "the queued window action opened the detail area");
    assert_eq!(
        harness.state().session().unwrap().view_state(),
        suhina_session::ViewState { detail_open: true, detail_devices: true },
        "the state reaches controllers without the main view rendering"
    );
    harness.state_mut().queue_action("view.detail");
    harness.run();
    assert!(!harness.state().detail_open);
    assert_eq!(
        harness.state().session().unwrap().view_state(),
        suhina_session::ViewState { detail_open: false, detail_devices: false }
    );
}

/// A Faust device is no plug-in: the `view.plugin` key passes over it to a plug-in further in the
/// chain, and a chain of only Faust devices has no editor for the key to toggle.
#[test]
fn the_plugin_key_passes_over_a_faust_device() {
    use plugin_host::first_plugin_editor;
    use suhina_session::PluginStatus::{Loading, Running};
    assert_eq!(
        first_plugin_editor(&[true, false], |index| Some((Running, index == 1))),
        Some((1, true)),
        "the plug-in after the Faust device, with its editor's state"
    );
    assert_eq!(first_plugin_editor(&[true], |_| Some((Running, false))), None, "a Faust device alone");
    assert_eq!(first_plugin_editor(&[false], |_| Some((Loading, false))), None, "a plug-in that does not run");
}

/// The `view.plugin` key does not open a Faust device's source: its panel button does that, and
/// the key goes on to a plug-in (or says there is none).
#[test]
fn the_plugin_key_does_not_open_a_faust_devices_source() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-key", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("gain.dsp");
    std::fs::write(&path, "process = _ * 0.5;\n").unwrap();
    let mut session = Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "A").build_without_ids());
    session.execute("device.addFaust", &json!({ "track": 1, "path": path })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    app.select_tracks(vec![TrackId(1)]);
    app.do_action("view.plugin", &mut Vec::new());
    assert!(app.source_editor.is_none(), "the key leaves the source editor closed");
    assert_eq!(app.status, Status::Hint("The selected track has no running plug-in".into()));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_cut_waits_for_consent_before_changing_any_clipboard() {
    use egui_kittest::kittest::Queryable;
    let mut session = Session::new(crate::demo::demo_project());
    let drums = session.project().tracks.iter().find(|t| t.name == "Drums").unwrap().id;
    session.execute("track.group", &json!({"tracks": [drums.0], "name": "Percussion"})).unwrap();
    session.execute("device.add", &json!({"track": "Percussion", "id": "utility"})).unwrap();
    session.execute("track.copy", &json!({"tracks": ["Keys", "Vox"]})).unwrap();
    let before = session.project().clone();
    let mut app = App::new();
    app.set_session(session, &[]);
    app.select_tracks(vec![drums]);
    app.copied_last = CopiedLast::Devices;
    let state = (app, "existing external clipboard text".to_owned(), Vec::<String>::new());
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(1280.0, 800.0)).build_ui_state(
            |ui, (app, clipboard, writes): &mut (App, String, Vec<String>)| {
                app.ui(ui);
                // The same platform commands a native backend would send to the OS clipboard.
                ui.ctx().output(|o| {
                    for command in &o.commands {
                        if let egui::OutputCommand::CopyText(text) = command {
                            clipboard.clone_from(text);
                            writes.push(text.clone());
                        }
                    }
                });
            },
            state,
        );
    harness.state_mut().0.queue_action("selection.cut");
    harness.run();
    assert!(harness.state().0.group_removal.is_some());
    assert_eq!(harness.state().0.session().unwrap().project(), &before);
    assert_eq!(harness.state().0.session().unwrap().copied_tracks(), 2);
    assert_eq!(harness.state().0.copied_last, CopiedLast::Devices);
    assert!(harness.state().2.is_empty());
    harness.get_by_label("Keep the project unchanged").click();
    harness.run();
    assert!(harness.state().0.group_removal.is_none());
    assert_eq!(harness.state().0.session().unwrap().project(), &before);
    assert_eq!(harness.state().0.session().unwrap().copied_tracks(), 2);
    assert_eq!(harness.state().0.copied_last, CopiedLast::Devices);
    assert_eq!(harness.state().1, "existing external clipboard text");
    assert!(harness.state().2.is_empty());
    harness.state_mut().0.queue_action("selection.cut");
    harness.run();
    harness.get_by_label("Remove the groups and their processing").click();
    harness.run();
    assert_eq!(harness.state().0.session().unwrap().copied_tracks(), 1);
    assert_eq!(harness.state().0.copied_last, CopiedLast::Other);
    assert_eq!(harness.state().2, ["Suhina: tracks copied"]);
    harness.state_mut().0.run(&Action::new("edit.undo", json!({})));
    assert_eq!(harness.state().0.session().unwrap().project(), &before);
}

/// A surface program's window action waits while a dialog holds the window's actions instead of
/// being drained and lost; it runs on the frame after the dialog closes.
#[test]
fn a_dialogs_frame_keeps_a_view_request_until_it_closes() {
    let mut session = Session::new(crate::demo::demo_project());
    session.execute("view.detail", &json!({})).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let before = app.detail_open;
    app.about_open = true;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    assert_eq!(harness.state().detail_open, before, "the dialog holds the request");
    harness.state_mut().about_open = false;
    harness.run();
    assert_eq!(harness.state().detail_open, !before, "the request runs once the dialog closes");
}

#[test]
fn every_long_group_name_in_the_removal_dialog_can_be_read() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let names: Vec<String> = (0..12).map(|i| format!("Group {i}: layered percussion and long atmospheric textures recorded in the large room with additional parallel processing")).collect();
    app.group_removal =
        Some((app.projects.active().unwrap(), Action::new("track.cut", json!({"tracks": [1]})), names.clone()));
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    for name in &names {
        harness.get_by_label(name).scroll_to_me();
        harness.run();
        let text = harness
            .output()
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == *name => Some((text, shape.clip_rect)),
                _ => None,
            })
            .unwrap();
        assert!(text.0.galley.rows.len() > 1, "long names wrap rather than truncate");
        let rect = text.0.galley.rect.translate(text.0.pos.to_vec2());
        assert!(
            text.1.expand(1.0).contains_rect(rect),
            "the complete name is visible: {name}: {rect:?} in {:?}",
            text.1
        );
    }
    assert!(harness.state().group_removal.is_some(), "reading the list does not remove anything");
}

#[test]
fn group_processing_consent_cancels_remembers_and_never_applies_to_command_clients() {
    use egui_kittest::kittest::Queryable;
    let mut session = Session::new(crate::demo::demo_project());
    let group = session.execute("track.group", &json!({"tracks": ["Drums"], "name": "Percussion"})).unwrap()["track"]
        .as_u64()
        .unwrap();
    session.execute("device.add", &json!({"track": group, "id": "utility"})).unwrap();
    let before = session.project().clone();
    let action = Action::new("track.setGroup", json!({"track": "Drums", "group": "none"}));
    let mut app = App::new();
    app.set_session(session, &[]);
    app.run(&action);
    assert!(app.group_removal.is_some());
    assert_eq!(app.session().unwrap().project(), &before);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Keep the project unchanged").click();
    harness.run();
    assert!(harness.state().group_removal.is_none());
    assert_eq!(harness.state().session().unwrap().project(), &before);
    assert!(!harness.state().settings.view.remove_group_processing);
    harness.state_mut().run(&action);
    harness.run();
    harness.get_by_label("Remember my choice").click();
    harness.run();
    harness.get_by_label("Remove the groups and their processing").click();
    harness.run();
    assert!(harness.state().settings.view.remove_group_processing);
    assert!(harness.state().session().unwrap().project().track(TrackId(group as u32)).is_none());
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    assert_eq!(harness.state().session().unwrap().project(), &before);
    // The preference belongs to desktop dispatch. A command client still needs consent.
    let error = harness.state_mut().projects.session_mut(None).unwrap().execute(action.id, &action.params).unwrap_err();
    assert!(!error.group_processing().is_empty());
    harness.state_mut().run(&action);
    assert!(harness.state().group_removal.is_none(), "remembered desktop choice skips the question");
    assert!(harness.state().session().unwrap().project().track(TrackId(group as u32)).is_none());
}

#[test]
fn the_map_window_stays_above_suhina_and_minimises_with_it() {
    use egui::WindowLevel::{AlwaysOnTop, Normal};
    assert_eq!(map_window_level(true, false), AlwaysOnTop, "a click in the main window keeps it above");
    assert_eq!(map_window_level(false, true), AlwaysOnTop);
    assert_eq!(map_window_level(false, false), Normal, "another program in use covers it");
    assert_eq!(follow_main_minimised(true, false), Some(true));
    assert_eq!(follow_main_minimised(true, true), None, "minimised once");
    assert_eq!(follow_main_minimised(false, true), Some(false), "restored with the main window");
    assert_eq!(follow_main_minimised(false, false), None, "minimised by hand stays so");
}

#[test]
fn a_pending_quit_check_continues_after_the_close_event_is_gone() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let id = app.projects.active().unwrap();
    app.projects.get_mut(id).unwrap().execute("track.delete", &json!({ "track": 1 })).unwrap();
    app.quit_checks = Some(vec![id]);
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.guard_quit(ui.ctx()));
    output.textures_delta.clear();
    assert!(app.quit_checks.is_none());
    assert!(matches!(app.unsaved_prompt, Some(Leaving { then: AfterLeaving::Quit(_), .. })));
    assert!(app.quitting.is_none(), "the save prompt must precede releasing the project");
}

/// One frame with the main window's content at `main` on the desktop; returns where a drag
/// is in the main window.
fn drag_pointer_in(app: &App, main: Rect, pointer: Option<Pos2>, screen: Option<(i32, i32)>) -> Option<Pos2> {
    let ctx = egui::Context::default();
    let mut input = egui::RawInput::default();
    if let Some(info) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
        info.inner_rect = Some(main);
    }
    if let Some(p) = pointer {
        input.events.push(egui::Event::PointerMoved(p));
    }
    let mut found = None;
    let mut output = ctx.run_ui(input, |ui| found = app.drag_pointer_with(ui.ctx(), screen));
    output.textures_delta.clear();
    found
}

#[test]
fn files_from_the_system_outline_the_target_they_hover_and_change_nothing_until_dropped() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let before = harness.state().session().map(|s| s.project().clone());
    let at = harness.get_by_label("Stop Keys (scene 1)").rect().center();
    harness.hover_at(at);
    let file = egui::HoveredFile { path: Some(PathBuf::from("/x/Groove.mid")), ..Default::default() };
    harness.input_mut().hovered_files.push(file);
    harness.step();
    let target = harness.state().view.drop.as_ref().and_then(|p| p.target.clone());
    assert!(matches!(target, Some(DropTarget::Slot { scene: 0, .. })), "{target:?}");
    // A project or a theme hovering is not a drag into the project.
    let file = egui::HoveredFile { path: Some(PathBuf::from("/x/Song.suhina")), ..Default::default() };
    harness.input_mut().hovered_files = vec![file];
    harness.step();
    assert_eq!(harness.state().view.drop, None);
    // Taken away again (the windowing layer clears them): nothing outlined, nothing added.
    harness.input_mut().hovered_files.clear();
    harness.step();
    assert_eq!(harness.state().view.drop, None);
    assert_eq!(harness.state().session().map(|s| s.project().clone()), before);
}

#[test]
fn a_menu_bar_item_chosen_while_the_question_about_a_clips_edits_is_open_does_nothing() {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    app.shown = View::Session;
    app.ara_prompt = Some((Action::new("clip.moveMany", serde_json::json!({})), "Plug-in".into()));
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.state_mut().queue_action("view.toggle");
    harness.run();
    assert_eq!(harness.state().shown, View::Session);
    assert!(harness.state().ara_prompt.is_some(), "the question is still asked");
    // Answered, the menu bar works again; the item chosen meanwhile is not run late.
    harness.state_mut().ara_prompt = None;
    harness.run();
    assert_eq!(harness.state().shown, View::Session);
    harness.state_mut().queue_action("view.toggle");
    harness.run();
    assert_eq!(harness.state().shown, View::Arrangement);
}

#[test]
fn an_agent_asking_to_connect_waits_for_the_question_about_a_clips_edits() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    app.ara_prompt = Some((Action::new("clip.moveMany", serde_json::json!({})), "Plug-in".into()));
    app.ask_agent(1, "Helper".into());
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    assert!(harness.query_by_label("Allow Helper").is_none(), "one dialog at a time");
    harness.state_mut().ara_prompt = None;
    harness.run();
    assert!(harness.query_by_label("Allow Helper").is_some());
}

#[test]
fn a_drag_from_the_map_window_lands_where_the_pointer_is_on_the_main_window() {
    let mut app = App::new();
    let main = Rect::from_min_size(Pos2::new(1920.0, 100.0), Vec2::new(1280.0, 800.0));
    // A drag in the main window itself: its own pointer.
    assert_eq!(drag_pointer_in(&app, main, Some(Pos2::new(40.0, 50.0)), None), Some(Pos2::new(40.0, 50.0)));
    // From the map's window: the desktop position, moved onto the main window.
    app.map_window.drag = Some(RemoteDrag { screen: Some(Pos2::new(2020.0, 400.0)), ..RemoteDrag::default() });
    assert_eq!(drag_pointer_in(&app, main, None, None), Some(Pos2::new(100.0, 300.0)));
    // Where the map's window cannot tell (no pointer over it yet), nothing is under the drag.
    app.map_window.drag = Some(RemoteDrag { screen: None, ..RemoteDrag::default() });
    assert_eq!(drag_pointer_in(&app, main, None, None), None);
    // A windowing layer that stopped reporting the map's pointer uses the desktop pointer.
    assert_eq!(drag_pointer_in(&app, main, None, Some((2020, 400))), Some(Pos2::new(100.0, 300.0)));
}

#[derive(Debug)]
struct TestFile(PathBuf);
impl egui::DroppedFile for TestFile {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

fn drop_window(view: View) -> egui_kittest::Harness<'static, App> {
    let mut project = suhina_session::blank_project();
    project.tracks[0].name = "First".into();
    project.tracks[1].name = "Second".into();
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    app.shown = view;
    app.view.selected = Some(TrackId(2));
    app.arrangement.selected_tracks = vec![TrackId(2)];
    let mut h = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    h.run();
    h
}

fn drop_sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/metronome/tick.wav")
}

#[test]
fn a_pointer_from_before_the_system_drag_does_not_target_a_slot() {
    use egui_kittest::kittest::Queryable;
    let mut h = drop_window(View::Session);
    h.hover_at(h.get_by_label("Stop First (scene 1)").rect().center());
    h.run();
    let path = drop_sample();
    h.input_mut().hovered_files.push(egui::HoveredFile { path: Some(path.clone()), ..Default::default() });
    h.step();
    assert!(h.state().view.drop.is_none() && h.state().arrangement.drop.is_none());
    assert_eq!(h.state().system_hint.as_deref(), Some("Drop as with Enter: Second in scene 1"));
    h.input_mut().hovered_files.clear();
    h.input_mut().dropped_files.push(std::sync::Arc::new(TestFile(path)));
    h.step();
    h.state_mut().finish_drop();
    assert!(h.state().system_hint.is_none());
    let columns = &h.state().session().unwrap().project().launcher.columns;
    assert!(columns[0].slots[0].clip.is_none());
    assert!(columns[1].slots[0].clip.is_some(), "{:?}", h.state().status());
}

#[test]
fn a_move_only_on_the_drop_frame_does_not_override_the_fallback_hint() {
    use egui_kittest::kittest::Queryable;
    let mut h = drop_window(View::Session);
    let at = h.get_by_label("Stop First (scene 1)").rect().center();
    let path = drop_sample();
    h.input_mut().hovered_files.push(egui::HoveredFile { path: Some(path.clone()), ..Default::default() });
    h.step();
    assert_eq!(h.state().system_hint.as_deref(), Some("Drop as with Enter: Second in scene 1"));
    h.input_mut().hovered_files.clear();
    h.input_mut().events.push(egui::Event::PointerMoved(at));
    h.input_mut().dropped_files.push(std::sync::Arc::new(TestFile(path)));
    h.step();
    h.state_mut().finish_drop();
    let p = h.state().session().unwrap().project();
    assert!(p.launcher.columns[0].slots[0].clip.is_none());
    assert!(p.launcher.columns[1].slots[0].clip.is_some());
}

#[test]
fn an_explicit_system_release_still_wins_over_the_fallback_hint() {
    let mut app = App::new();
    app.system_hint = Some("Drop as with Enter: Second in scene 1".into());
    let mut input = egui::RawInput::default();
    let at = Pos2::new(54.0, 123.0);
    input.dropped_files.push(std::sync::Arc::new(TestFile(drop_sample())));
    input.events.push(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    input.events.push(egui::Event::PointerMoved(Pos2::ZERO));
    egui::Context::default()
        .run_ui(input, |ui| {
            assert_eq!(app.drag_pointer_with(ui.ctx(), None), Some(at));
        })
        .textures_delta
        .clear();
}

#[test]
fn the_stems_fallback_hint_matches_the_new_group() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/data/tones-aac.stem.mp4");
    let items = vec![drop::system_file(&path).unwrap()];
    let mut h = drop_window(View::Arrangement);
    let app = h.state_mut();
    app.run(&Action::new("clip.create", json!({"track": 2, "scene": 0})));
    let target = DropTarget::Lane { track: TrackId(2), beat: 4.0 };
    assert!(app.refused_drop(&items, &target).is_none());
    assert!(app.carried_files(&items).is_empty());
    assert_eq!(app.plan_drop(&items, target.clone(), false).unwrap().label, "Add a group after Second");
    let mixed = [items[0].clone(), drop::system_file(&drop_sample()).unwrap()];
    assert!(app.refused_drop(&mixed, &target).is_some());
    assert_eq!(app.carried_files(&mixed).len(), 1);
    assert_eq!(
        app.fallback_hint(&items).unwrap(),
        "Drop as with Enter: a new group after Second at the play start marker"
    );
    app.add_to_selected(items);
    app.finish_drop();
    let p = app.session().unwrap().project();
    let group = &p.tracks[2];
    assert_eq!(group.name, "tones-aac");
    assert_eq!(p.tracks.iter().filter(|t| t.parent == Some(group.id)).count(), 5);
}

#[test]
fn fallback_hints_match_group_return_and_stems_routing() {
    for view in [View::Session, View::Arrangement] {
        let mut session = Session::new(suhina_session::blank_project());
        let group = session.execute("track.group", &json!({"tracks": [1, 2], "name": "Drums"})).unwrap();
        let group = TrackId(group["track"].as_u64().unwrap() as u32);
        let ret = session.execute("return.add", &json!({"name":"Room"})).unwrap();
        let ret = TrackId(ret["track"].as_u64().unwrap() as u32);
        let mut app = App::new();
        app.set_session(session, &[]);
        app.shown = view;
        let select = |app: &mut App, id| {
            app.view.selected = Some(id);
            app.arrangement.selected_tracks = vec![id];
        };
        let items = vec![drop::system_file(&drop_sample()).unwrap()];
        let stems = [drop::system_file(Path::new("beats.stem.mp4")).unwrap()];
        select(&mut app, TrackId(3));
        assert!(app.fallback_hint(&stems).unwrap().contains("a new group after "));
        select(&mut app, group);
        assert!(app.fallback_hint(&stems).unwrap().contains("a new group in Drums"));
        let project = app.session().unwrap().project();
        let before = project.tracks.len();
        let scene = project.launcher.scenes.len();
        let when = match view {
            View::Session => format!("in scene {}", scene + 1),
            View::Arrangement => "at the play start marker".into(),
        };
        assert_eq!(
            app.fallback_hint(&items).unwrap(),
            format!("Drop as with Enter: new tracks after the regular tracks {when}")
        );
        app.add_to_selected(items.clone());
        app.finish_drop();
        let p = app.session().unwrap().project();
        assert_eq!(p.tracks.len(), before + 1);
        let added = p.tracks.iter().find(|t| t.id.0 > ret.0).unwrap();
        assert!(added.content.audio && added.parent.is_none());
        assert_eq!(p.tracks.iter().filter(|t| t.parent == Some(group)).count(), 2);
        match view {
            View::Session => {
                assert!(p.launcher.columns.iter().find(|c| c.track == added.id).unwrap().slots[scene].clip.is_some())
            }
            View::Arrangement => {
                assert!(p.arrangement.lanes.iter().any(|l| l.track == Some(added.id) && !l.clips.is_empty()))
            }
        }
        let before = p.clone();
        select(&mut app, ret);
        assert_eq!(app.fallback_hint(&items).unwrap(), "Room cannot hold clips. Select an audio or MIDI track.");
        app.add_to_selected(items);
        app.finish_drop();
        assert_eq!(app.session().unwrap().project(), &before);
        assert!(matches!(app.status(), Status::Error(s) if s.contains("holds no clips")));
    }
}

#[test]
fn the_fallback_hint_includes_the_new_track_after_an_occupied_midi_track() {
    for view in [View::Session, View::Arrangement] {
        let mut h = drop_window(view);
        let app = h.state_mut();
        app.run(&Action::new("clip.create", json!({"track": 2, "scene": 0})));
        let items = vec![drop::system_file(&drop_sample()).unwrap()];
        let place = match view {
            View::Session => "in scene 2",
            View::Arrangement => "at the play start marker",
        };
        assert_eq!(
            app.fallback_hint(&items).unwrap(),
            format!("Drop as with Enter: a new audio track after Second {place}")
        );
        app.add_to_selected(items);
        app.finish_drop();
        let p = app.session().unwrap().project();
        let track = p.tracks[2].id;
        assert!(p.tracks[2].content.audio && !p.tracks[1].content.audio);
        match view {
            View::Session => {
                assert!(p.launcher.columns.iter().find(|c| c.track == track).unwrap().slots[1].clip.is_some())
            }
            View::Arrangement => {
                assert!(p.arrangement.lanes.iter().any(|l| l.track == Some(track) && !l.clips.is_empty()))
            }
        }
    }
}

#[test]
fn a_completed_decode_is_collected_before_an_add_from_the_sample_map() {
    let mut h = drop_window(View::Session);
    h.state_mut().set_browser_open(true);
    h.run();
    let app = h.state_mut();
    let (send, decoded) = std::sync::mpsc::channel();
    app.pending_drop = Some(PendingDrop {
        retry: None,
        project: app.projects.active(),
        commands: vec![("marker.add", json!({"beat": 4.0, "name": "First"}))],
        guards: vec![],
        quick_add: None,
        decoded,
    });
    send.send(Vec::new()).unwrap();
    app.sample_map.add.push(drop::system_file(&drop_sample()).unwrap());
    h.step();
    h.state_mut().finish_drop();
    let p = h.state().session().unwrap().project();
    assert_eq!(p.arrangement.markers[0].name, "First");
    assert_eq!(p.all_clips().count(), 1);
}

#[test]
fn a_sample_on_a_header_uses_that_track_in_either_view() {
    use egui_kittest::kittest::Queryable;
    for view in [View::Arrangement, View::Session] {
        for system in [true, false] {
            let mut h = drop_window(view);
            let at = h.get_by_label("Track First").rect().center();
            let path = drop_sample();
            let items = vec![drop::system_file(&path).unwrap()];
            if system {
                h.input_mut().hovered_files.push(egui::HoveredFile { path: Some(path.clone()), ..Default::default() });
            } else {
                h.drag_at(at);
                h.step();
                h.state_mut().browser.drag = Some(items.clone());
            }
            h.hover_at(at);
            h.step();
            let probe = match view {
                View::Arrangement => h.state().arrangement.drop.as_ref(),
                View::Session => h.state().view.drop.as_ref(),
            }
            .unwrap();
            assert!(probe.area.is_some_and(|r| r.contains(at)));
            let device = drop::system_file(Path::new("effect.dsp")).unwrap();
            assert_eq!(h.state().drop_target(&[device], Some(at)), Some(DropTarget::Track(TrackId(1))));
            let target = h.state().drop_target(&items, Some(at)).unwrap();
            let plan = h.state().plan_drop(&items, target, false).unwrap();
            assert_eq!(plan.commands[0].0, "clip.addFiles");
            assert!(plan.label.contains("First"), "{}", plan.label);
            if system {
                h.input_mut().hovered_files.clear();
                h.input_mut().dropped_files.push(std::sync::Arc::new(TestFile(path)));
            } else {
                h.drop_at(at);
            }
            h.step();
            h.state_mut().finish_drop();
            let p = h.state().session().unwrap().project();
            assert!(p.tracks[0].content.audio && !p.tracks[1].content.audio, "{:?}", h.state().status());
            match view {
                View::Session => assert!(p.launcher.columns[0].slots[0].clip.is_some()),
                View::Arrangement => assert_eq!(p.arrangement.lanes[0].clips[0].start, 0.0),
            }
            assert_eq!(p.all_clips().count(), 1);
            h.state_mut().run(&Action::new("edit.undo", json!({})));
            let p = h.state().session().unwrap().project();
            assert_eq!(p.all_clips().count(), 0);
            assert!(!p.tracks[0].content.audio);
        }
    }
}

#[test]
fn an_occupied_midi_header_refuses_audio_from_both_sources() {
    use egui_kittest::kittest::Queryable;
    for view in [View::Arrangement, View::Session] {
        for system in [true, false] {
            let mut h = drop_window(view);
            h.state_mut().run(&Action::new("clip.create", json!({"track": 1, "scene": 0})));
            h.run();
            let before = h.state().session().unwrap().project().clone();
            let at = h.get_by_label("Track First").rect().center();
            let path = drop_sample();
            let items = vec![drop::system_file(&path).unwrap()];
            if system {
                h.input_mut().hovered_files.push(egui::HoveredFile { path: Some(path.clone()), ..Default::default() });
            } else {
                h.drag_at(at);
                h.step();
                h.state_mut().browser.drag = Some(items.clone());
            }
            h.hover_at(at);
            h.step();
            let app = h.state();
            let target = app.drop_target(&items, Some(at)).unwrap();
            let probe = match view {
                View::Arrangement => app.arrangement.drop.as_ref(),
                View::Session => app.view.drop.as_ref(),
            }
            .unwrap();
            assert!(probe.area.is_none(), "a refused target has no outline");
            let why = app.refused_drop(&items, &target).unwrap();
            assert!(why.starts_with("First holds clips of another kind"));
            if system {
                h.input_mut().hovered_files.clear();
                h.input_mut().dropped_files.push(std::sync::Arc::new(TestFile(path)));
            } else {
                h.drop_at(at);
            }
            h.step();
            assert_eq!(h.state().status(), &Status::Hint(why));
            assert!(h.state().pending_drop.is_none());
            assert_eq!(h.state().session().unwrap().project(), &before);
        }
    }
}

#[test]
fn a_drop_uses_the_probed_position_even_if_the_cursor_moves_to_a_sampler() {
    let mut app = App::new();
    app.set_session(Session::new(suhina_session::blank_project()), &[]);
    app.shown = View::Arrangement;
    let items = vec![drop::system_file(&drop_sample()).unwrap()];
    let at = Pos2::new(100.0, 100.0);
    let mut probe = DropProbe::new(at, &items);
    probe.target = Some(DropTarget::Lane { track: TrackId(3), beat: 8.0 });
    app.arrangement.drop = Some(probe);
    let later = Pos2::new(100.0, 400.0);
    app.sample_drops.push((Rect::from_center_size(later, Vec2::splat(30.0)), TrackId(1), vec![0]));
    assert!(matches!(app.drop_target(&items, Some(later)), Some(DropTarget::Sampler { .. })));
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::PointerMoved(later));
    egui::Context::default()
        .run_ui(input, |ui| app.system_drag(ui, items.clone(), true, false, Some(at)))
        .textures_delta
        .clear();
    app.finish_drop();
    let p = app.session().unwrap().project();
    assert_eq!(p.arrangement.lanes[2].clips[0].start, 8.0);
    assert_eq!(p.all_clips().count(), 1);
}

#[test]
fn a_second_decode_cannot_replace_an_uncollected_drop() {
    for ready in [false, true] {
        let mut app = App::new();
        app.set_session(Session::new(suhina_session::blank_project()), &[]);
        let (send, decoded) = std::sync::mpsc::channel();
        app.pending_drop = Some(PendingDrop {
            retry: None,
            project: app.projects.active(),
            commands: vec![("marker.add", json!({"beat": 4.0, "name": "First"}))],
            guards: vec![],
            quick_add: None,
            decoded,
        });
        if ready {
            send.send(Vec::new()).unwrap();
        }
        app.relink(vec![("gone.wav".into(), drop_sample())]);
        assert!(matches!(app.status(), Status::Hint(s) if s.contains("Relink skipped")));
        app.decode_then_run_guarded(
            vec![drop_sample()],
            vec![],
            vec![],
            Some(QuickAddDrop { name: "Kit".into(), track: None }),
        );
        assert!(matches!(app.status(), Status::Hint(s) if s.contains("Quick add skipped")));
        app.decode_then_run(vec![drop_sample()], vec![("clip.addFiles", json!({}))]);
        assert!(matches!(app.status(), Status::Hint(s) if s.contains("previous samples")));
        if !ready {
            send.send(Vec::new()).unwrap();
        }
        app.finish_drop();
        assert!(matches!(app.status(), Status::Hint(s) | Status::Done(s) if s.contains("Files not added.")));
        let markers = &app.session().unwrap().project().arrangement.markers;
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].name, "First");
        app.run(&Action::new("edit.undo", json!({})));
        assert!(app.session().unwrap().project().arrangement.markers.is_empty());
    }
}

/// A file dragged in from the system is dropped on the frame egui-winit has cleared
/// `hovered_files` and set `dropped_files` instead; the desktop pointer, which the outline
/// followed while hovering, still has to place the drop (#1312).
#[test]
fn a_system_file_drop_uses_the_desktop_pointer_after_the_hover_files_are_cleared() {
    let app = App::new();
    let main = Rect::from_min_size(Pos2::new(1920.0, 100.0), Vec2::new(1280.0, 800.0));
    let screen = Some((2020, 400));
    let ctx = egui::Context::default();
    let mut input = egui::RawInput::default();
    if let Some(info) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
        info.inner_rect = Some(main);
    }
    // No pointer events come with the drag on Windows: egui's own pointer is not where the
    // pointer is.
    input.hovered_files.push(egui::HoveredFile { path: Some(PathBuf::from("/x/loop.wav")), ..Default::default() });
    let mut found = None;
    let mut output = ctx.run_ui(input, |ui| found = app.drag_pointer_with(ui.ctx(), screen));
    output.textures_delta.clear();
    assert_eq!(found, Some(Pos2::new(100.0, 300.0)), "the hover uses the desktop pointer");

    // egui-winit clears hovered_files on the drop frame and sets dropped_files instead.
    let mut input = egui::RawInput::default();
    if let Some(info) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
        info.inner_rect = Some(main);
    }
    input.dropped_files.push(std::sync::Arc::new(TestFile(PathBuf::from("/x/loop.wav"))));
    let mut found = None;
    let mut output = ctx.run_ui(input, |ui| found = app.drag_pointer_with(ui.ctx(), screen));
    output.textures_delta.clear();
    assert_eq!(found, Some(Pos2::new(100.0, 300.0)), "the drop lands where the outline showed");
}

#[test]
fn a_map_sample_drag_gives_the_pointer_for_the_pad_highlight() {
    use crate::interaction::drop::{BrowserItem, ItemKind};
    let item =
        BrowserItem { key: "/samples/kick.wav".into(), name: "kick.wav".into(), kind: ItemKind::Sample, plugin: false };
    let mut app = App::new();
    app.browser.drag = Some(vec![item.clone()]);
    app.map_window.drag = Some(RemoteDrag { screen: Some(Pos2::new(2020.0, 400.0)), ..RemoteDrag::default() });
    let main = Rect::from_min_size(Pos2::new(1920.0, 100.0), Vec2::new(1280.0, 800.0));
    let pointer = |app: &App, system: Option<&(Vec<BrowserItem>, bool)>, over_editor: bool| {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        if let Some(info) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            info.inner_rect = Some(main);
        }
        let mut found = None;
        let mut output = ctx.run_ui(input, |ui| found = app.sample_drop_pointer(ui, over_editor, system));
        output.textures_delta.clear();
        found
    };
    assert_eq!(
        pointer(&app, None, false),
        Some(Pos2::new(100.0, 300.0)),
        "the map window's pointer moves onto the main window"
    );
    assert_eq!(pointer(&app, None, true), None, "over a plug-in editor no pad is outlined");
    app.map_window.drag =
        Some(RemoteDrag { screen: Some(Pos2::new(2020.0, 400.0)), released: true, ..RemoteDrag::default() });
    assert_eq!(pointer(&app, None, false), None, "releasing clears the outline");
    app.map_window.drag =
        Some(RemoteDrag { screen: Some(Pos2::new(2020.0, 400.0)), escape: true, ..RemoteDrag::default() });
    assert_eq!(pointer(&app, None, false), None, "cancelling clears the outline");
    app.map_window.drag = Some(RemoteDrag { screen: Some(Pos2::new(2020.0, 400.0)), ..RemoteDrag::default() });
    app.browser.drag = Some(vec![BrowserItem {
        key: "device:utility".into(),
        name: "Utility".into(),
        kind: ItemKind::Effect,
        plugin: false,
    }]);
    assert_eq!(pointer(&app, None, false), None, "a device drag is not a sample drop");
}

#[test]
fn a_kit_preset_drop_decodes_its_samples_on_the_drop_worker() {
    let dir = std::env::temp_dir().join(format!("suhina-ui-kit-preset-drop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sample = dir.join("kick.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&sample, spec).unwrap();
    for _ in 0..4_800 {
        writer.write_sample(1_000_i16).unwrap();
    }
    writer.finalize().unwrap();
    let mut session = Session::new(suhina_session::blank_project());
    session.set_library_base(dir.clone());
    let track = session.execute("track.add", &json!({ "kind": "midi" })).unwrap()["track"].as_u64().unwrap();
    session.execute("device.addDrumKit", &json!({ "track": track })).unwrap();
    session
        .execute(
            "device.loadSample",
            &json!({ "track": track, "device": "0/0/0", "path": sample.display().to_string() }),
        )
        .unwrap();
    session.execute("device.savePreset", &json!({ "track": track, "device": 0, "name": "Kit A" })).unwrap();
    let preset = dir.join("Presets/drum-kit/Kit A.drum-kit.preset.suhina");
    let mut app = App::new();
    app.set_session(session, &[]);
    let item = drop::BrowserItem {
        key: preset.display().to_string(),
        name: "Kit A".into(),
        kind: drop::ItemKind::Preset,
        plugin: false,
    };
    let fast = app.plan_drop(std::slice::from_ref(&item), DropTarget::Chain(TrackId(track as u32)), false).unwrap();
    assert!(fast.samples.is_empty(), "a hover does not read the preset");
    let plan = app
        .plan_drop_with_resources(std::slice::from_ref(&item), DropTarget::Chain(TrackId(track as u32)), false)
        .unwrap();
    assert!(plan.samples.contains(&sample), "the preset's sample is handed to the worker");
    assert!(plan.commands.iter().any(|(id, _)| *id == "device.add"), "{:?}", plan.commands);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failed_sampler_decode_leaves_the_empty_track_unchanged() {
    let mut app = App::new();
    app.set_session(Session::new(suhina_session::blank_project()), &[]);
    let item = drop::system_file(Path::new("/invalid.wav")).unwrap();
    let plan = app.plan_drop(&[item], DropTarget::Chain(TrackId(1)), false).unwrap();
    let before = app.session().unwrap().project().clone();
    for short in [false, true] {
        let (send, decoded) = std::sync::mpsc::channel();
        let data = std::sync::Arc::new(suhina_engine::AudioData { sample_rate: 48000, channels: 1, samples: vec![0.] });
        let result = if short {
            vec![(PathBuf::from("/invalid.wav"), None, data.clone(), crate::kit::waveform::peaks(&data))]
        } else {
            vec![]
        };
        send.send(result).unwrap();
        app.pending_drop = Some(PendingDrop {
            retry: None,
            project: app.projects.active(),
            commands: plan.commands.clone(),
            guards: Vec::new(),
            quick_add: None,
            decoded,
        });
        app.poll_drop(&egui::Context::default());
        assert_eq!(app.session().unwrap().project(), &before);
        assert!(matches!(app.status, Status::Error(_)));
    }
}

#[test]
fn failed_pad_sample_decode_leaves_the_kit_unchanged() {
    let mut session = Session::new(suhina_session::blank_project());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let before = app.session().unwrap().project().clone();
    let target = DropTarget::Pad { track: TrackId(1), device: 0, pad: 1 };
    let kick = drop::system_file(Path::new("/samples/kick.wav")).unwrap();
    let snare = drop::system_file(Path::new("/samples/snare.wav")).unwrap();
    let plan = app.plan_drop(&[kick.clone(), snare], target.clone(), false).unwrap();
    assert_eq!(plan.commands.len(), 2, "both pads get a pad.loadSample");
    for decoded in [
        vec![],
        vec![(
            PathBuf::from("/samples/kick.wav"),
            None,
            std::sync::Arc::new(suhina_engine::AudioData { sample_rate: 48000, channels: 1, samples: vec![0.25; 480] }),
            crate::kit::waveform::peaks(&std::sync::Arc::new(suhina_engine::AudioData {
                sample_rate: 48000,
                channels: 1,
                samples: vec![0.25; 480],
            })),
        )],
    ] {
        let (send, channel) = std::sync::mpsc::channel();
        send.send(decoded).unwrap();
        app.pending_drop = Some(PendingDrop {
            retry: None,
            project: app.projects.active(),
            commands: plan.commands.clone(),
            guards: Vec::new(),
            quick_add: None,
            decoded: channel,
        });
        app.poll_drop(&egui::Context::default());
        assert_eq!(app.session().unwrap().project(), &before, "no pad loaded before every sample decoded");
        assert!(matches!(app.status, Status::Error(_)), "{:?}", app.status);
    }
}

#[test]
fn instrument_import_undo_clears_the_waveform_cache_and_keeps_its_sdk_panel() {
    let path = std::env::temp_dir().join(format!("suhina-instrument-panel-{}.wav", std::process::id()));
    let mut writer = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for i in 0..4800 {
        writer.write_sample(((i as f32 * 0.04).sin() * 8000.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
    let mut session = Session::new(suhina_session::blank_project());
    session.execute("device.add", &json!({"track":1,"id":"instrument"})).unwrap();
    session.execute("device.loadSample", &json!({"track":1,"device":0,"path":path})).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    app.view.selected = Some(TrackId(1));
    app.detail_open = true;
    app.detail_showing = detail_view::Showing::Devices;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run_steps(4);
    let id = crate::detail::device_canvas::sample_source_id(TrackId(1), 0);
    assert!(harness.ctx.data(|data| data.get_temp::<std::sync::Arc<suhina_engine::AudioData>>(id)).is_some());
    if let Some(output) = std::env::var_os("SUHINA_INSTRUMENT_PANEL_PNG") {
        harness.render().unwrap().save(output).unwrap();
    }
    harness.state_mut().run(&crate::kit::widgets::Action::new("edit.undo", json!({})));
    harness.run_steps(4);
    harness.ctx.data(|data| {
        assert!(data.get_temp::<std::sync::Arc<suhina_engine::AudioData>>(id).is_none());
        assert_eq!(data.get_temp::<String>(id.with("name")).as_deref(), Some(""));
        assert_eq!(data.get_temp::<[Option<f32>; 32]>(id.with("position")), Some([None; 32]));
    });
    assert!(harness.state().session().unwrap().project().channels[0].devices[0].sample_file().is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn sampler_source_uses_the_shown_track_when_two_tracks_share_a_channel() {
    let mut project = suhina_session::blank_project();
    project.tracks[1].channel = project.tracks[0].channel;
    let mut session = Session::new(project);
    session.execute("device.add", &json!({"track":2,"id":"sampler"})).unwrap();
    let mut project = session.project().clone();
    project.channels[0].devices[0].set_sample_file("shared.wav");
    let mut session = Session::new(project);
    let mut audio = suhina_engine::AudioPool::new();
    audio.files.insert(
        "shared.wav".into(),
        std::sync::Arc::new(suhina_engine::AudioData { sample_rate: 48000, channels: 1, samples: vec![0.25; 480] }),
    );
    session.set_audio(audio);
    let mut app = App::new();
    app.set_session(session, &[]);
    app.view.selected = Some(TrackId(2));
    app.detail_open = true;
    app.detail_showing = detail_view::Showing::Devices;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280., 800.))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.step();
    harness.step();
    harness.ctx.data(|data| {
        assert!(
            data.get_temp::<std::sync::Arc<suhina_engine::AudioData>>(crate::detail::device_canvas::sample_source_id(
                TrackId(2),
                0
            ))
            .is_some()
        );
        assert!(
            data.get_temp::<std::sync::Arc<suhina_engine::AudioData>>(crate::detail::device_canvas::sample_source_id(
                TrackId(1),
                0
            ))
            .is_none()
        );
    });
}

#[test]
fn a_pads_sampler_publishes_its_waveform_source_at_its_nested_path() {
    let path = std::env::temp_dir().join(format!("suhina-pad-source-{}.wav", std::process::id()));
    let mut writer = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for i in 0..4_800 {
        writer.write_sample(((i as f32 * 0.04).sin() * 8000.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
    let mut session = Session::new(suhina_session::blank_project());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    session
        .execute("device.loadSample", &json!({ "track": 1, "device": "0/0/0", "path": path.display().to_string() }))
        .unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    app.view.selected = Some(TrackId(1));
    app.detail_open = true;
    app.detail_showing = detail_view::Showing::Devices;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run_steps(4);
    harness.ctx.data(|data| {
        assert!(
            data.get_temp::<std::sync::Arc<suhina_engine::AudioData>>(
                crate::detail::device_canvas::sample_source_id_at(TrackId(1), &[0, 0, 0])
            )
            .is_some(),
            "the pad's Sampler is published at its full path"
        );
    });
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_pads_sampler_publishes_its_read_heads_at_its_nested_path() {
    let path = std::env::temp_dir().join(format!("suhina-pad-heads-ui-{}.wav", std::process::id()));
    let mut writer = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for i in 0..9_600 {
        writer.write_sample(((i as f32 * 0.04).sin() * 8000.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
    let mut session = Session::new(suhina_session::blank_project());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    session
        .execute("pad.loadSample", &json!({ "track": 1, "device": 0, "pad": 36, "path": path.display().to_string() }))
        .unwrap();
    let mut renderer =
        suhina_engine::Renderer::stopped(session.project(), session.audio(), 48_000, suhina_session::devices())
            .unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    session.execute("preview.noteOn", &json!({ "track": 1, "key": 36, "velocity": 100, "length": 0.5 })).unwrap();
    renderer.process(&mut [0.0f32; 512 * 2]);
    assert!(
        session
            .player()
            .unwrap()
            .meter_monitor()
            .sample_positions_at(TrackId(1), &[0, 36, 0])
            .into_iter()
            .flatten()
            .next()
            .is_some()
    );
    let mut app = App::new();
    app.set_session(session, &[]);
    app.view.selected = Some(TrackId(1));
    app.detail_open = true;
    app.detail_showing = detail_view::Showing::Devices;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run_steps(4);
    let pad_id = crate::detail::device_canvas::sample_source_id_at(TrackId(1), &[0, 36, 0]);
    let shown =
        harness.ctx.data(|data| data.get_temp::<[Option<f32>; 32]>(pad_id.with("position"))).unwrap_or([None; 32]);
    let first = shown.iter().flatten().next().expect("the open pad's Sampler shows its own read heads");
    assert!(
        shown.iter().flatten().all(|position| (0.0..=1.0).contains(position)),
        "the read heads are normalized sample positions"
    );
    let other_id = crate::detail::device_canvas::sample_source_id_at(TrackId(1), &[0, 38, 0]);
    let other =
        harness.ctx.data(|data| data.get_temp::<[Option<f32>; 32]>(other_id.with("position"))).unwrap_or([None; 32]);
    assert_eq!(other, [None; 32], "the other pad's Sampler shows none");
    let monitor = harness.state().session().unwrap().player().unwrap().meter_monitor();
    assert_eq!(shown, monitor.sample_positions_at(TrackId(1), &[0, 36, 0]), "the panel reads the full path's heads");
    // A block later the shown head has moved, and the other pad's stays absent.
    renderer.process(&mut [0.0f32; 512 * 2]);
    harness.run_steps(2);
    let moved =
        harness.ctx.data(|data| data.get_temp::<[Option<f32>; 32]>(pad_id.with("position"))).unwrap_or([None; 32]);
    let later = moved.iter().flatten().next().expect("the head stays shown while the sample plays");
    assert!(later > first, "the shown playhead moves: {first} -> {later}");
    let other =
        harness.ctx.data(|data| data.get_temp::<[Option<f32>; 32]>(other_id.with("position"))).unwrap_or([None; 32]);
    assert_eq!(other, [None; 32], "the other pad's Sampler still shows none");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_busy_sample_position_publication_keeps_the_last_coherent_read_heads() {
    let ctx = egui::Context::default();
    let id = egui::Id::unique("test-sample-panel");
    let mut heads = [None; 32];
    heads[0] = Some(0.4);
    detail_area::store_sample_positions(&ctx, id, suhina_engine::SamplePositions::Positions(heads));
    detail_area::store_sample_positions(&ctx, id, suhina_engine::SamplePositions::Busy);
    let kept = ctx.data(|d| d.get_temp::<[Option<f32>; 32]>(id.with("position")));
    assert_eq!(kept, Some(heads), "a busy publication leaves the last coherent display in place");
    detail_area::store_sample_positions(&ctx, id, suhina_engine::SamplePositions::Absent);
    let cleared = ctx.data(|d| d.get_temp::<[Option<f32>; 32]>(id.with("position")));
    assert_eq!(cleared, Some([None; 32]));
}

#[test]
fn sample_drops_into_empty_device_area_load_sampler() {
    let path = std::env::temp_dir().join(format!("suhina-device-drop-{}.wav", std::process::id()));
    let mut writer = hound::WavWriter::create(
        &path,
        hound::WavSpec { channels: 1, sample_rate: 8000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int },
    )
    .unwrap();
    for _ in 0..800 {
        writer.write_sample(1000i16).unwrap();
    }
    writer.finalize().unwrap();
    for system in [true, false] {
        let mut app = App::new();
        app.set_session(Session::new(suhina_session::blank_project()), &[]);
        app.view.selected = Some(TrackId(1));
        app.detail_open = true;
        app.detail_showing = detail_view::Showing::Devices;
        let mut harness = egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            .allow_missing_glyphs()
            .with_size(Vec2::new(1280., 800.))
            .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
        harness.run();
        let target = harness.state().detail_drop.unwrap().0.center();
        harness.hover_at(target);
        harness.step();
        if system {
            harness.hover_at(target);
            harness.input_mut().dropped_files.push(std::sync::Arc::new(TestFile(path.clone())));
        } else {
            harness.drag_at(target);
            harness.step();
            harness.state_mut().browser.drag = Some(vec![drop::system_file(&path).unwrap()]);
            harness.drop_at(target);
        }
        harness.step();
        harness.state_mut().finish_drop();
        let session = harness.state().session().unwrap();
        let devices = &session.project().channels[0].devices;
        assert_eq!(devices.len(), 1, "system={system}: {:?}", harness.state().status);
        assert_eq!(devices[0].kind, suhina_engine::model::DeviceKind::Builtin("sampler".into()));
        assert!(devices[0].sample_file().is_some());
        assert!(session.project().arrangement.lanes[0].clips.is_empty());
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn empty_midi_track_drop_adds_sampler_before_loading_source() {
    use suhina_engine::model::*;
    let mut app = App::new();
    app.set_session(
        Session::new(Project {
            tracks: vec![Track {
                content: ContentKinds { notes: true, audio: false },
                channel: Some(ChannelId(1)),
                ..Track::new(TrackId(1), "MIDI")
            }],
            channels: vec![Channel::new(ChannelId(1), "MIDI")],
            ..Project::default()
        }),
        &[],
    );
    let sample = drop::system_file(Path::new("/test.wav")).unwrap();
    // On the track's devices (the detail area): a Sampler that plays it.
    let plan = app.plan_drop(std::slice::from_ref(&sample), DropTarget::Chain(TrackId(1)), false).unwrap();
    assert_eq!(
        plan.commands,
        vec![
            ("device.add", json!({"track":1,"id":"sampler"})),
            ("device.loadSample", json!({"track":1,"device":0,"path":"/test.wav"}))
        ]
    );
    // On its slot or lane: a clip, as on any track (the empty MIDI track becomes an audio one).
    for target in [DropTarget::Slot { track: TrackId(1), scene: 0 }, DropTarget::Lane { track: TrackId(1), beat: 0. }] {
        let plan = app.plan_drop(std::slice::from_ref(&sample), target.clone(), false).unwrap();
        assert_eq!(plan.commands[0].0, "clip.addFiles", "{target:?}");
    }
    let stems = drop::system_file(Path::new("/test.stem.mp4")).unwrap();
    let plan = app.plan_drop(&[stems], DropTarget::Lane { track: TrackId(1), beat: 0. }, false).unwrap();
    assert_eq!(plan.commands[0].0, "clip.addFiles");
    let _ = app.run_drop(vec![("device.add", json!({"track":1,"id":"sampler"}))]);
    assert!(app.plan_drop(&[sample], DropTarget::Chain(TrackId(1)), false).is_none());
}

/// A device row dropped from the browser starts on the file its folder lists first
/// ([docs/spec/nam-amp-and-cab.md]): the first pack's first file, from the setting or the
/// default, in the same command one undo step takes back.
#[test]
fn a_device_row_dropped_on_a_track_starts_on_the_first_file_of_its_folder() {
    use suhina_engine::model::*;
    let dir = std::env::temp_dir().join(format!("suhina-app-drop-nam-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let irs = dir.join("IRs");
    for (pack, names) in [("Alpha", vec!["catty.wav", "drum.wav"]), ("Beta", vec!["zebra.wav"])] {
        std::fs::create_dir_all(irs.join(pack)).unwrap();
        for name in &names {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::create(irs.join(pack).join(name), spec).unwrap();
            writer.write_sample(16_384_i16).unwrap();
            drop(writer);
        }
    }
    let project = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: false, audio: true },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Audio")
        }],
        channels: vec![Channel::new(ChannelId(1), "Audio")],
        ..Project::default()
    };
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    app.set_nam_default_folders(dir.join("models"), irs.clone());

    let cab = drop::BrowserItem {
        key: "device:nam-cab-loader".into(),
        name: "Cab Loader".into(),
        kind: drop::ItemKind::Effect,
        plugin: false,
    };
    app.drop_items(std::slice::from_ref(&cab), DropTarget::Track(TrackId(1)), false);
    let session = app.session().unwrap();
    let channel = session.project().tracks.iter().find(|t| t.id.0 == 1).and_then(|t| t.channel).unwrap();
    let device = session.project().channel(channel).unwrap().devices.first().unwrap();
    let state =
        String::from_utf8(device.state.as_ref().map(|b| b.as_ref().to_vec()).unwrap_or_default()).unwrap_or_default();
    // The pack the executable carries lists first ([ADR 0036]): a dropped device starts on
    // its first file, by the key that loads anywhere — the test folder's own packs are
    // *beside* it, after, where the panels and the starts read them.
    assert_eq!(state, suhina_device_registry::builtin_file_key("nam-cab-loader", "Blackat Leon S7.wav"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_browser_slides_out_and_in_with_animations_on() {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    app.set_browser_open(true);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    assert_eq!(harness.state().browser_part, 1.0);
    harness.state_mut().set_browser_open(false);
    harness.step();
    harness.step();
    let part = harness.state().browser_part;
    assert!(part > 0.0 && part < 1.0, "half way out: {part}");
    harness.run_steps(30);
    assert_eq!(harness.state().browser_part, 0.0, "all the way out");
}

#[test]
fn the_large_sample_map_closes_with_its_button_and_with_escape() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    // Stepped while the map shows: it asks for frames while it lays out the files, which on
    // a slow machine outlasts what `run` waits for.
    harness.state_mut().do_action("view.sampleMap", &mut Vec::new());
    harness.run_steps(3);
    assert!(harness.state().sample_map.view.large);
    harness.get_by_label("Close sample map").click();
    harness.run_steps(3);
    assert!(!harness.state().sample_map.view.large, "the button closes it");
    harness.state_mut().do_action("view.sampleMap", &mut Vec::new());
    harness.run_steps(3);
    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);
    assert!(!harness.state().sample_map.view.large, "Escape closes it");
}

#[test]
fn a_ctrl_drag_copy_to_another_track_selects_the_copy() {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let project = app.session().unwrap().project().clone();
    let lanes: Vec<_> = project.arrangement.lanes.iter().filter(|l| l.track.is_some()).collect();
    let from = lanes.iter().find(|l| !l.clips.is_empty()).expect("the demo has an arrangement clip");
    let (track, clip) = (from.track.unwrap(), from.clips[0].id);
    let notes = |t: TrackId| project.tracks.iter().any(|x| x.id == t && x.content.notes);
    let to = lanes
        .iter()
        .filter_map(|l| l.track)
        .find(|t| *t != track && notes(*t) == notes(track))
        .expect("another track of the same kind");
    app.arrangement.select_clip(track, clip);
    let params = json!({ "clips": [{ "clip": clip.0 }], "beats": 64.0, "copy": true, "toTrack": to.0 });
    app.run(&Action::new("clip.moveMany", params));
    let picked = app.arrangement.selected_clips();
    assert_eq!(picked.len(), 1, "{picked:?}");
    assert_eq!(picked[0].0, to, "the copy on the other track is selected");
    assert_ne!(picked[0].1, clip);
}

#[test]
fn delete_after_a_header_click_removes_the_track_not_a_clip() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let count = |h: &egui_kittest::Harness<'_, App>| h.state().session().map_or(0, |s| s.project().tracks.len());
    let clips = |h: &egui_kittest::Harness<'_, App>| {
        h.state().session().map_or(0, |s| {
            s.project().launcher.columns.iter().flat_map(|c| &c.slots).filter(|s| s.clip.is_some()).count()
        })
    };
    let (tracks, slots) = (count(&harness), clips(&harness));
    harness.get_by_label("Track Keys").click();
    harness.run();
    harness.key_press(egui::Key::Delete);
    harness.run();
    assert_eq!(count(&harness), tracks - 1);
    assert!(harness.state().session().unwrap().project().tracks.iter().all(|t| t.name != "Keys"));
    assert!(clips(&harness) < slots, "the track's clips went with it, no other clip did");
}

/// One click on an Arrangement header makes its track the one worked on: a clip selected on
/// another track, which the detail area would go on showing, is let go of, as a double-click does;
/// a clip on the clicked track stays selected (#1339).
#[test]
fn a_header_click_lets_go_of_a_clip_on_another_track() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let project = app.session().unwrap().project().clone();
    let keys = project.tracks.iter().find(|t| t.name == "Keys").map(|t| t.id).expect("the demo has Keys");
    let clip_on = |wanted: &dyn Fn(TrackId) -> bool| {
        project.arrangement.lanes.iter().filter_map(|l| Some((l.track?, l.clips.first()?.id))).find(|(t, _)| wanted(*t))
    };
    let other = clip_on(&|t| t != keys).expect("a clip on another track");
    app.shown = View::Arrangement;
    app.arrangement.select_clip(other.0, other.1);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Track Keys").click();
    harness.run();
    assert_eq!(harness.state().arrangement.selected_clip(), None, "the other track's clip is let go of");
    assert_eq!(harness.state().arrangement.selected_tracks, vec![keys]);
    assert_eq!(harness.state().paste_track(), Some(keys), "the clicked track is the one worked on");

    // A clip on the clicked track stays selected.
    if let Some(own) = clip_on(&|t| t == keys) {
        harness.state_mut().arrangement.select_clip(own.0, own.1);
        harness.run();
        harness.get_by_label("Track Keys").click();
        harness.run();
        assert_eq!(harness.state().arrangement.selected_clip(), Some(own));
    }
}

/// The quick-add palette adds to the track worked on: a clip picked on another track after a
/// header click (the clip the piano roll shows) is that track, a header clicked after it its own
/// (#1356).
#[test]
fn the_quick_add_palette_targets_the_track_of_the_clip_worked_on() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let project = app.session().unwrap().project().clone();
    let keys = project.tracks.iter().find(|t| t.name == "Keys").map(|t| t.id).expect("the demo has Keys");
    let other = project
        .arrangement
        .lanes
        .iter()
        .filter_map(|l| Some((l.track?, l.clips.first()?.id)))
        .find(|(t, _)| *t != keys)
        .expect("a clip on another track");
    app.shown = View::Arrangement;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Track Keys").click();
    harness.run();
    harness.state_mut().arrangement.select_clip(other.0, other.1);
    harness.run();
    assert_eq!(harness.state().arrangement.selected_tracks, vec![keys], "the header stays selected");
    harness.state_mut().do_action("view.quickAdd", &mut Vec::new());
    harness.run();
    assert_eq!(
        harness.state().quick_add_target().and_then(|(track, _)| track),
        Some(other.0),
        "the clip's track, not the selected header's"
    );

    // A lane clicked last, after that clip: the lane's track.
    harness.state_mut().quick_add = None;
    harness.run();
    let lane = harness.get_by_label("Lane Keys").rect();
    let clips: Vec<Rect> = harness.query_all_by_label_contains(" on Keys at bar ").map(|n| n.rect()).collect();
    let empty = (0..200)
        .map(|i| egui::pos2(lane.right() - 12.0 - i as f32 * 8.0, lane.center().y))
        .find(|p| lane.contains(*p) && !clips.iter().any(|c| c.expand(2.0).contains(*p)))
        .expect("a spot of Keys' lane no clip covers");
    harness.hover_at(empty);
    harness.run();
    harness.drag_at(empty);
    harness.step();
    harness.drop_at(empty);
    harness.step();
    harness.run();
    assert_eq!(harness.state().arrangement.selected_clip(), None, "the lane took the click");
    harness.state_mut().do_action("view.quickAdd", &mut Vec::new());
    harness.run();
    assert_eq!(harness.state().quick_add_target().and_then(|(track, _)| track), Some(keys), "the lane's track");

    harness.state_mut().quick_add = None;
    harness.run();
    harness.get_by_label("Track Keys").click();
    harness.run();
    harness.state_mut().do_action("view.quickAdd", &mut Vec::new());
    harness.run();
    assert_eq!(harness.state().quick_add_target().and_then(|(track, _)| track), Some(keys), "a header clicked last");

    // In the Launcher view, the slot clicked last.
    harness.state_mut().quick_add = None;
    harness.state_mut().shown = View::Session;
    harness.state_mut().view.selected = Some(keys);
    harness.state_mut().view.selected_slot = Some((other.0, 0));
    harness.state_mut().view.track_focus = false;
    harness.state_mut().do_action("view.quickAdd", &mut Vec::new());
    assert_eq!(harness.state().quick_add_target().and_then(|(track, _)| track), Some(other.0), "the slot's track");
}

/// Main takes the quick-add palette's effects as a track does: with Main's header selected the
/// palette targets Main, offers effects and no instrument, and names it "Main".
#[test]
fn the_quick_add_palette_adds_effects_to_main() {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    assert!(app.session().unwrap().project().main_channel().is_some(), "the demo has Main");
    app.shown = View::Arrangement;
    app.arrangement.selected_tracks = vec![TrackId::MAIN];
    app.arrangement.track_focus = true;
    app.do_action("view.quickAdd", &mut Vec::new());
    assert_eq!(app.quick_add_target().and_then(|(track, _)| track), Some(TrackId::MAIN));
    assert_eq!(app.quick_add_notes(Some(TrackId::MAIN)), Some(false), "Main plays no notes");
    assert!(quick_add::offered("effect", Some(false)) && !quick_add::offered("instrument", Some(false)));
    assert_eq!(app.track_name(TrackId::MAIN), "Main");
}

/// The chain's + action targets its own track, not the track worked on otherwise, and lists
/// only devices.
#[test]
fn the_chains_add_action_targets_its_track_with_devices_only() {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    app.shown = View::Arrangement;
    app.arrangement.selected_tracks = vec![TrackId(1)];
    app.arrangement.track_focus = true;
    let action = Action::new("view.quickAdd", json!({ "track": 2, "devices": true }));
    assert!(app.window_action(&action), "the window handles it");
    assert_eq!(app.quick_add_target().and_then(|(track, _)| track), Some(TrackId(2)), "the chain's track");
    assert!(app.quick_add_devices_only(), "the palette lists devices only");
}

/// Ctrl+A with a track header clicked last selects every track but the returns, in both views,
/// and leaves the clips and the scroll alone; with a clip or lane clicked last it still selects
/// every clip.
#[test]
fn ctrl_a_on_a_track_header_selects_every_track() {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let project = app.session().unwrap().project().clone();
    let tracks: Vec<TrackId> = project
        .tracks
        .iter()
        .map(|t| t.id)
        .filter(|t| project.channel_of_track(*t).is_none_or(|c| c.role != suhina_engine::model::ChannelRole::Effect))
        .collect();
    assert!(tracks.len() > 1, "the demo has several tracks");
    let first = tracks[0];
    let last = *tracks.last().unwrap();

    app.shown = View::Arrangement;
    app.arrangement.selected_tracks = vec![last];
    app.arrangement.track_focus = true;
    app.arrangement.reveal = None;
    app.do_action("selection.selectAll", &mut Vec::new());
    assert_eq!(app.arrangement.selected_tracks, tracks, "every track, the returns left out");
    assert_eq!(app.view.selected_tracks, tracks, "the Launcher view's selection too");
    assert!(app.arrangement.selected_clips().is_empty(), "no clip picked");
    assert_eq!(app.arrangement.reveal, None, "the view does not scroll");

    // In the Launcher view, a header clicked last does the same.
    app.shown = View::Session;
    app.view.selected = Some(first);
    app.view.selected_tracks = vec![first];
    app.view.track_focus = true;
    app.do_action("selection.selectAll", &mut Vec::new());
    assert_eq!(app.view.selected_tracks, tracks);

    // A lane or clip clicked last: the clips, as before.
    app.shown = View::Arrangement;
    app.arrangement.track_focus = false;
    app.do_action("selection.selectAll", &mut Vec::new());
    assert!(!app.arrangement.selected_clips().is_empty(), "every clip");
}

/// With Settings › Plug-ins › Open editor when added on, a plug-in a command adds is
/// remembered with its project until it runs; built-in devices and the setting off remember
/// nothing, and one that never reports running is let go at its deadline, however many frames
/// come before it.
#[test]
fn an_added_plugin_waits_for_its_editor_only_with_the_setting_on() {
    use plugin_host::{EDITOR_WAIT, PendingEditor};
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let project = app.projects.active();
    let added = json!({ "device": 2 });
    app.note_added_plugin("device.addPlugin", &json!({ "track": 1, "plugin": "Nova" }), &added);
    assert!(app.pending_editors.is_empty(), "off by default");

    app.settings.plugin_editor_on_add = true;
    app.note_added_plugin("device.addPlugin", &json!({ "track": 1, "plugin": "Nova" }), &added);
    let first = app.pending_editors.first().map(|e| (e.project, e.track, e.device.clone()));
    assert_eq!(first, Some((project, TrackId(1), vec![2])));
    let new_track = json!({ "track": 9, "device": { "device": 0 } });
    app.note_added_plugin("track.add", &json!({ "device": "fm-synth" }), &new_track);
    assert_eq!(app.pending_editors.len(), 1, "a built-in device opens no editor");
    app.note_added_plugin("track.add", &json!({ "device": "VST3:Nova" }), &new_track);
    let last = app.pending_editors.last().map(|e| (e.track, e.device.clone()));
    assert_eq!(last, Some((TrackId(9), vec![0])), "a plug-in on a new track");
    app.note_added_plugin("device.addPlugin", &json!({ "track": 1, "plugin": "Nova" }), &json!({ "device": "2/1/0" }));
    let last = app.pending_editors.last().map(|e| e.device.clone());
    assert_eq!(last, Some(vec![2, 1, 0]), "inside a device group");

    // Nothing runs in the demo. The deadline is in time: any number of polls before it keeps an
    // entry, a poll at it lets it go.
    let now = std::time::Instant::now();
    let entry = |until| PendingEditor { project, track: TrackId(1), device: vec![2], until };
    app.pending_editors = vec![entry(now + EDITOR_WAIT), entry(now)];
    for _ in 0..1000 {
        app.open_pending_editors_at(now);
    }
    assert_eq!(app.pending_editors, vec![entry(now + EDITOR_WAIT)], "only the one at its deadline went");
    app.open_pending_editors_at(now + EDITOR_WAIT);
    assert!(app.pending_editors.is_empty(), "let go at its deadline");
}

/// A plug-in added by a preset file opens its editor whatever Settings › Plug-ins › Open editor when
/// added says; a built-in device's preset does not, and a preset only the plug-in reads opens it as
/// it is handed over.
#[test]
fn a_plugin_added_by_a_preset_file_opens_its_editor_with_the_setting_off() {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    assert!(!app.settings.plugin_editor_on_add);
    let (on_track, new_track) = (json!({ "track": 1, "preset": "/p/Lead.fxp" }), json!({ "preset": "/p/Lead.fxp" }));
    let plugin = json!({ "device": 2, "name": "Nova", "format": "vst3", "preset": "Lead" });
    let inside = json!({ "device": "2/1/0", "name": "Nova", "format": "vst2", "preset": "Lead" });
    let builtin = json!({ "device": 0, "id": "fm-synth", "name": "FM Synth", "preset": "Lead" });
    let handed = json!({ "device": 0, "name": "Nova", "format": "vst3", "preset": "Lead", "preset_loads": "later" });
    let direct = json!({ "device": 1, "format": "vst3", "preset": "Lead", "read_as": "serumpreset" });
    app.note_added_plugin("device.add", &on_track, &direct);
    app.note_added_plugin("track.add", &new_track, &json!({ "track": 9, "device": direct }));
    app.note_added_plugin("device.add", &on_track, &builtin);
    app.note_added_plugin("track.add", &new_track, &json!({ "track": 9, "device": builtin }));
    app.note_added_plugin("device.add", &on_track, &handed);
    app.note_added_plugin("track.add", &new_track, &json!({ "track": 9, "device": handed }));
    assert!(app.pending_editors.is_empty());

    app.note_added_plugin("device.add", &on_track, &plugin);
    app.note_added_plugin("device.add", &on_track, &inside);
    app.note_added_plugin("track.add", &new_track, &json!({ "track": 9, "device": plugin }));
    let places: Vec<_> = app.pending_editors.iter().map(|e| (e.track, e.device.clone())).collect();
    assert_eq!(places, [(TrackId(1), vec![2]), (TrackId(1), vec![2, 1, 0]), (TrackId(9), vec![2])]);
}

/// A pending editor opens only for a running plug-in in the project shown and before its
/// deadline; one that starts at the first poll after the deadline opens nothing.
#[test]
fn a_pending_editor_opens_only_before_its_deadline_in_its_project() {
    use plugin_host::{PendingStep, pending_step};
    use suhina_session::PluginStatus::{Failed, Loading, Running};
    let running = Some((Running, false));
    assert_eq!(pending_step(running.clone(), true, true), PendingStep::Open);
    assert_eq!(pending_step(running.clone(), true, false), PendingStep::LetGo, "running, but past its deadline");
    assert_eq!(pending_step(running, false, true), PendingStep::Wait, "its project not shown");
    assert_eq!(pending_step(Some((Loading, false)), true, true), PendingStep::Wait);
    assert_eq!(pending_step(None, true, true), PendingStep::Wait, "not reported yet");
    assert_eq!(pending_step(None, true, false), PendingStep::LetGo);
    assert_eq!(pending_step(Some((Running, true)), true, true), PendingStep::LetGo, "its editor opened already");
    assert_eq!(pending_step(Some((Failed("no".into()), false)), true, true), PendingStep::LetGo);
}

/// The ARA edits prompt and the missing files panel are drawn over the window: plug-in
/// editors hide, and the keys that edit the project wait until they close.
#[test]
fn the_ara_prompt_and_the_missing_files_panel_hold_the_keys_and_hide_the_editors() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    assert!(!app.over_the_window());
    app.missing.open = true;
    assert!(app.over_the_window());
    app.missing.open = false;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let count = |h: &egui_kittest::Harness<'_, App>| h.state().session().map_or(0, |s| s.project().tracks.len());
    let tracks = count(&harness);
    harness.get_by_label("Track Keys").click();
    harness.run();
    harness.state_mut().ara_prompt = Some((Action::new("clip.moveMany", json!({})), "Editor".into()));
    assert!(harness.state().over_the_window());
    harness.key_press(egui::Key::Delete);
    harness.run();
    assert_eq!(count(&harness), tracks, "Delete waits for the prompt");
}

/// Settings opened over an embedded plug-in editor hides it, and the editor shows again where it
/// was when Settings closes (#723). Settings in a window of its own covers nothing.
#[test]
fn settings_over_an_embedded_editor_hides_it_until_settings_closes() {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let placement = suhina_plugins::Placement {
        x: 10,
        y: 20,
        clip_x: 0,
        clip_y: 0,
        clip_width: 300,
        clip_height: 200,
        menus: [[0; 4]; 4],
    };
    let places = [detail_view::EditorPlace { track: TrackId(1), device: 0, placement, fit: None }];
    assert_eq!(harness.state().editors_shown(&places), &places[..], "nothing over the window");

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    harness.run();
    assert!(harness.state().settings_open);
    assert!(harness.state().editors_shown(&places).is_empty(), "hidden under Settings");

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    harness.run();
    assert!(!harness.state().settings_open);
    assert_eq!(harness.state().editors_shown(&places), &places[..], "shown again where it was");

    // Settings in a window of its own leaves the editor where it is.
    harness.state_mut().page.window = true;
    harness.state_mut().settings_open = true;
    assert_eq!(harness.state().editors_shown(&places), &places[..]);
}

#[test]
fn a_device_dropped_on_a_return_column_goes_on_the_return() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let at = harness.get_by_label("A Reverb channel strip").rect().center();
    let delay = BrowserItem {
        key: "device:delay".into(),
        name: "Delay".into(),
        kind: crate::interaction::drop::ItemKind::AudioEffect,
        plugin: false,
    };
    harness.state_mut().browser.drag = Some(vec![delay]);
    harness.hover_at(at);
    harness.run();
    let project = harness.state().session().map(|s| s.project().clone()).unwrap();
    let channel = project.tracks.iter().find(|t| t.name == "A Reverb").and_then(|t| t.channel).unwrap();
    let devices = &project.channel(channel).unwrap().devices;
    assert!(devices.iter().any(|d| d.name == "Delay"), "{devices:?}");
}

#[test]
fn pending_drop_is_cancelled_when_another_project_is_active() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let project = app.projects.active();
    let (send, decoded) = std::sync::mpsc::channel();
    send.send(Vec::new()).unwrap();
    app.pending_drop = Some(PendingDrop {
        retry: None,
        project,
        decoded,
        guards: Vec::new(),
        quick_add: None,
        commands: vec![("device.add", json!({"track":1,"id":"sampler"}))],
    });
    app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab);
    let before = app.session().unwrap().project().clone();
    app.poll_drop(&egui::Context::default());
    assert!(app.pending_drop.is_none());
    assert_eq!(app.session().unwrap().project(), &before);
}

#[test]
fn a_kit_preset_drop_says_when_a_sample_could_not_be_read() {
    let dir = std::env::temp_dir().join(format!("suhina-ui-kit-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sample = dir.join("kick.wav");
    let mut writer = hound::WavWriter::create(
        &sample,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..4_800 {
        writer.write_sample(1_000i16).unwrap();
    }
    writer.finalize().unwrap();
    let mut source = Session::new(suhina_session::blank_project());
    source.set_library_base(dir.clone());
    source.execute("track.add", &json!({ "kind": "midi" })).unwrap();
    source.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    source
        .execute("device.loadSample", &json!({ "track": 1, "device": "0/0/0", "path": sample.display().to_string() }))
        .unwrap();
    source.execute("device.savePreset", &json!({ "track": 1, "device": 0, "name": "Kit" })).unwrap();
    let preset = dir.join("Presets/drum-kit/Kit.drum-kit.preset.suhina");
    std::fs::remove_file(&sample).unwrap();

    let mut app = App::new();
    app.set_session(Session::new(suhina_session::blank_project()), &[]);
    let item = drop::BrowserItem {
        key: preset.display().to_string(),
        name: "Kit".into(),
        kind: drop::ItemKind::Preset,
        plugin: false,
    };
    let plan = app.plan_drop_with_resources(std::slice::from_ref(&item), DropTarget::Chain(TrackId(1)), false).unwrap();
    let (send, decoded) = std::sync::mpsc::channel();
    send.send(Vec::new()).unwrap();
    app.pending_drop = Some(PendingDrop {
        retry: None,
        project: app.projects.active(),
        commands: plan.commands,
        guards: Vec::new(),
        quick_add: None,
        decoded,
    });
    app.poll_drop(&egui::Context::default());
    let Status::Hint(message) = &app.status else { panic!("{:?}", app.status) };
    assert!(message.contains("sample did not load"), "{message}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pending_drop_is_cancelled_when_its_kit_was_replaced_while_samples_decoded() {
    let mut session = Session::new(suhina_session::blank_project());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let sample = drop::system_file(Path::new("/samples/kick.wav")).unwrap();
    let target = DropTarget::Pad { track: TrackId(1), device: 0, pad: 1 };
    let plan = app.plan_drop(std::slice::from_ref(&sample), target.clone(), false).unwrap();
    let guards = app.drop_guards(&target, &plan);
    assert_eq!(guards.len(), 1);

    app.projects.session_mut(None).unwrap().execute("device.remove", &json!({ "track": 1, "device": 0 })).unwrap();
    app.projects.session_mut(None).unwrap().execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    let before = app.session().unwrap().project().clone();
    let (send, decoded) = std::sync::mpsc::channel();
    let data =
        std::sync::Arc::new(suhina_engine::AudioData { sample_rate: 48000, channels: 1, samples: vec![0.25; 480] });
    send.send(vec![(PathBuf::from("/samples/kick.wav"), None, data.clone(), crate::kit::waveform::peaks(&data))])
        .unwrap();
    app.pending_drop = Some(PendingDrop {
        retry: None,
        project: app.projects.active(),
        commands: plan.commands,
        guards,
        quick_add: None,
        decoded,
    });
    app.poll_drop(&egui::Context::default());
    assert_eq!(app.session().unwrap().project(), &before, "the replacement kit is left alone");
    assert!(matches!(app.status, Status::Hint(_)));
}

#[test]
fn ram_is_shown_in_megabytes_or_gigabytes() {
    assert_eq!(ram_text(0), "0 MB");
    assert_eq!(ram_text(512 * 1024 * 1024), "512 MB");
    assert_eq!(ram_text(700_000_000), "668 MB");
    // From a gibibyte on, gigabytes with a decimal.
    assert_eq!(ram_text(1024 * 1024 * 1024), "1.0 GB");
    assert_eq!(ram_text(2 * 1024 * 1024 * 1024 + 555_745_280), "2.5 GB");
    // The measurement itself answers on this machine.
    assert!(memory_stats::memory_stats().is_some_and(|s| s.physical_mem > 0));
}

/// The window's memory goes into the trace at first, once a minute, and when it moved by more
/// than a tenth, not at every reading.
#[test]
fn memory_is_traced_when_it_moves_or_a_minute_has_passed() {
    use super::memory_trace::worth_tracing;
    const GIB: u64 = 1024 * 1024 * 1024;
    assert!(worth_tracing(None, GIB, 0.0));
    assert!(!worth_tracing(Some((GIB, 0.0)), GIB + GIB / 20, 1.0), "a twentieth more, a second later");
    assert!(worth_tracing(Some((GIB, 0.0)), GIB + GIB / 5, 1.0), "a fifth more");
    assert!(worth_tracing(Some((GIB, 0.0)), GIB / 2, 1.0), "half gone");
    assert!(worth_tracing(Some((GIB, 0.0)), GIB, 60.0), "a minute later");
}

/// The trace lists the loaded plug-ins by host process, each process with its memory, and the
/// ones no process is known for apart; the list's shape leaves the memory out, so it is written
/// again only when a plug-in starts, stops or moves.
#[test]
fn the_trace_lists_loaded_plug_ins_by_host_process() {
    use super::memory_trace::loaded_lines;
    use suhina_session::LoadedPlugin;
    const MIB: u64 = 1024 * 1024;
    let plugin =
        |name: &str, found: &'static str, status: &'static str, process: Option<u32>, place: &str| LoadedPlugin {
            name: name.into(),
            spec: if name.is_empty() { String::new() } else { format!("vst3:/plug-ins/{name}.vst3#id") },
            found,
            status,
            process,
            place: place.into(),
        };
    let plugins = [
        plugin("Sampler 8", "same", "running", Some(4812), "guitar"),
        plugin("Piano", "newer-version", "running", Some(5120), "piano"),
        plugin("Sampler 8", "same", "running", Some(4812), "melody"),
        plugin("Echo", "same", "loading", None, "A-Delay"),
        plugin("", "", "missing", None, "bass"),
    ];
    let (lines, shape) = loaded_lines(&plugins, &[(5120, 800 * MIB), (4812, 1865 * MIB)]);
    assert_eq!(
        lines,
        [
            "5 plug-ins in 2 host processes",
            "host 4812, 1.8 GB: Sampler 8 [vst3, same] on \"guitar\"; Sampler 8 [vst3, same] on \"melody\"",
            "host 5120, 800 MB: Piano [vst3, newer-version] on \"piano\"",
            "no host process known: Echo [vst3, same] on \"A-Delay\" (loading); an unknown plug-in on \"bass\" (missing)",
        ]
    );
    // The same plug-ins with other memory readings are the same list.
    let (_, later) = loaded_lines(&plugins, &[(5120, 900 * MIB), (4812, 2000 * MIB)]);
    assert_eq!(shape, later);
    // A process named by a plug-in before its first memory report is listed too.
    // A process's first report is a change: the list is written again with its size.
    let (early, unreported) = loaded_lines(&plugins[..1], &[]);
    let (_, reported) = loaded_lines(&plugins[..1], &[(4812, 300 * MIB)]);
    assert_ne!(unreported, reported);
    assert_eq!(early[1], "host 4812, no memory report yet: Sampler 8 [vst3, same] on \"guitar\"");
    assert_eq!(early[0], "1 plug-in in 1 host process");
    let (none, _) = loaded_lines(&[], &[]);
    assert_eq!(none, ["0 plug-ins in 0 host processes"]);
}

/// The trace's breakdown counts the open project's decoded audio by its samples' bytes and the
/// window's textures, and says them in one line.
#[test]
fn the_memory_breakdown_counts_audio_and_textures() {
    use super::memory_trace::Parts;
    const MIB: u64 = 1024 * 1024;
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let ctx = egui::Context::default();
    let before = Parts::gather(&app.projects, &ctx);
    assert_eq!(before.projects, 1);

    // A second of stereo at 48 kHz is 96 000 samples of four bytes.
    let mut pool = app.session().unwrap().audio().clone();
    let audio = suhina_engine::AudioData { sample_rate: 48_000, channels: 2, samples: vec![0.0; 96_000] };
    pool.files.insert("counted.wav".into(), std::sync::Arc::new(audio));
    let id = app.projects.active().unwrap();
    app.projects.get_mut(id).unwrap().set_audio(pool);
    let _texture =
        ctx.load_texture("counted", egui::ColorImage::filled([64, 32], egui::Color32::WHITE), Default::default());
    let after = Parts::gather(&app.projects, &ctx);
    assert_eq!(after.audio, (before.audio.0 + 1, before.audio.1 + 384_000));
    // The same decoded samples under a second name (the copy Collect and save makes) count once.
    let mut pool = app.session().unwrap().audio().clone();
    let shared = std::sync::Arc::clone(&pool.files["counted.wav"]);
    pool.files.insert("Samples/counted.wav".into(), shared);
    app.projects.get_mut(id).unwrap().set_audio(pool);
    assert_eq!(Parts::gather(&app.projects, &ctx).audio, after.audio);
    assert_eq!(after.textures.0, before.textures.0 + 1);
    assert_eq!(after.textures.1, before.textures.1 + 64 * 32 * 4);

    let parts = Parts {
        projects: 2,
        audio: (3, 87 * MIB),
        states: (9, 12 * MIB),
        undo: 34,
        textures: (214, 96 * MIB),
        committed: Some(612 * MIB),
    };
    assert_eq!(
        parts.text(),
        "2 projects, audio 3 files 87 MB, plug-in states 9 copies 12 MB, textures 214 in 96 MB, undo 34 steps, \
         committed 612 MB"
    );
}

/// One export runs on its worker at a time: a second is refused with where it is said, and
/// a dialog opened over the running one shows it busy again instead of starting over the
/// running job's receiver. What runs is the one whose result is taken, and closing the
/// dialog while it goes never means the window lost track of it.
#[test]
fn a_second_export_is_refused_while_one_runs_and_a_reopened_dialog_shows_it() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let dir = std::env::temp_dir().join(format!("suhina-export-one-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("one.wav");
    let job = ExportJob {
        path: path.clone(),
        format: None,
        sample_rate: 48_000,
        bit_depth: None,
        normalize: false,
        dither: None,
        mp3_rate: None,
        overwrite: false,
    };

    // The first export goes to its worker: its receiver is in the app from now on, whether
    // the render is at its first or its last block.
    app.start_export(job.clone());
    assert!(app.export.is_some(), "the first export's worker started");

    // File › Export… opened again over the running export shows it busy, its own settings.
    app.open_export();
    let dialog = app.export_dialog.as_ref().unwrap();
    assert!(dialog.busy, "the reopened dialog shows the running export");
    assert!(!dialog.path.is_empty(), "the dialog still names its file: {:?}", dialog.path);

    // A second export is refused, and nothing took the first one's result away.
    app.start_export(job);
    assert!(
        matches!(&app.status, Status::Error(text) if text.contains("already running")),
        "the second export is refused: {:?}",
        app.status
    );
    assert!(app.export_dialog.as_ref().is_some_and(|d| d.busy), "the dialog shows the running one");
    assert!(app.export.is_some(), "the first export's result is still coming");

    // Wait for the real worker's result without a clock, then return that result through
    // a ready channel so the normal polling path still owns all completion behavior.
    let result = app.export.as_ref().unwrap().recv().unwrap();
    let (done, receive) = std::sync::mpsc::channel();
    done.send(result).unwrap();
    app.export = Some(receive);
    // The first export lands its result; the dialog closes with it.
    let ctx = egui::Context::default();
    app.poll_export(&ctx);
    assert!(matches!(&app.status, Status::Done(text) if text.contains("Exported")), "{:?}", app.status);
    assert!(app.export.is_none(), "the finished export's receiver went with it");
    assert!(app.export_dialog.is_none(), "the finished export closed the dialog");
    assert!(path.exists(), "the first export wrote {}", path.display());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The project closed while the export's states were being gathered: the export stops,
/// said with the name it set out under (the feedback keeps naming a closed project), and
/// no worker is left running or a dialog stuck on Exporting….
#[test]
fn a_project_closed_during_the_gather_stops_the_export_with_its_name() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let id = app.projects.active().unwrap();
    let dir = std::env::temp_dir().join(format!("suhina-export-closed-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let job = ExportJob {
        path: dir.join("one.wav"),
        format: None,
        sample_rate: 48_000,
        bit_depth: None,
        normalize: false,
        dither: None,
        mp3_rate: None,
        overwrite: false,
    };

    // The export is gathering its states over the frames (a read pending): the app holds
    // the job, and the dialog is up showing Exporting… with the gather's working Cancel.
    let name = app.projects.name(id).unwrap_or("the mix").to_string();
    app.export_gather = Some((id, job, std::time::Instant::now() + std::time::Duration::from_secs(1), name.clone()));
    app.open_export();
    assert!(app.export_dialog.as_ref().is_some_and(|d| d.busy && d.gathering), "the dialog shows the gather");

    // The project's tab closes (nothing unsaved here, so it closes without asking).
    app.run(&Action::new("project.close", json!({ "project": id.0 })));
    assert!(app.projects.get(id).is_none(), "the project is gone");

    // The next frame's gather finds no project: the export is said with its name, no
    // worker started, and the dialog closed instead of saying Exporting… for ever.
    app.gather_export();
    assert!(app.export_gather.is_none(), "the gather's job went with it");
    assert!(app.export.is_none(), "no worker started");
    assert!(app.export_dialog.is_none(), "the stuck dialog closed with the export");
    assert!(
        matches!(&app.status, Status::Error(text) if text.contains(&format!("the export of {name} stopped: the project closed"))),
        "{:?}",
        app.status
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Cancelling a rendering export from its dialog asks the worker to stop and, when the worker
/// answers with the cancellation, closes the dialog and says so in the status.
#[test]
fn cancelling_a_rendering_export_asks_its_worker_to_stop_and_reports_it() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let id = app.projects.active().unwrap();
    let name = app.projects.name(id).unwrap_or("the mix").to_string();
    let cancelled = format!("the export of {name} was cancelled");
    let progress = std::sync::Arc::new(suhina_session::ExportProgress::default());
    let (done, receive) = std::sync::mpsc::channel();
    app.export = Some(receive);
    app.export_progress = Some(progress.clone());
    app.export_project = Some((id, name));
    let mut form = ExportDialog::new("/mixes/cancel.ogg".into());
    form.format = 3;
    app.export_form = Some(RememberedExport { project: id, form, restore_after_finish: true });
    app.open_export();
    assert!(app.export_dialog.as_ref().is_some_and(|dialog| dialog.busy), "the reopened dialog shows the export");
    assert_eq!(app.export_dialog.as_ref().unwrap().path, "/mixes/cancel.ogg");

    app.cancel_export();
    assert!(progress.cancelled(), "the worker was asked to stop");
    assert!(matches!(&app.status, Status::Hint(text) if text == &cancelled), "{:?}", app.status);

    done.send(Err(suhina_session::EXPORT_CANCELLED.to_string())).unwrap();
    let ctx = egui::Context::default();
    app.poll_export(&ctx);
    assert!(app.export.is_none(), "the cancelled export's receiver went with it");
    assert!(app.export_progress.is_none(), "its progress went with it");
    assert!(app.export_dialog.is_none(), "a cancelled export closes the dialog");
    assert!(matches!(&app.status, Status::Hint(text) if text == &cancelled), "{:?}", app.status);
    assert!(app.export_form.is_none(), "Cancel reverts the next dialog to the project's defaults");
    app.open_export();
    let reopened = app.export_dialog.as_ref().unwrap();
    assert_eq!(reopened.format, 0, "format returns to From the file name");
    assert!(reopened.path.ends_with(".wav"), "file returns to the project's .wav: {}", reopened.path);
}

/// Backgrounded export settings stay with the project: reopening while the job runs or after
/// it has finished shows its Ogg format and file name again, not a fresh `.wav` dialog.
#[test]
fn a_backgrounded_export_keeps_its_settings_after_it_finishes() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let id = app.projects.active().unwrap();
    let name = app.projects.name(id).unwrap_or("the mix").to_string();
    let progress = std::sync::Arc::new(suhina_session::ExportProgress::default());
    let (done, receive) = std::sync::mpsc::channel();
    app.export = Some(receive);
    app.export_progress = Some(progress);
    app.export_project = Some((id, name));
    app.open_export();
    let mut dialog = app.export_dialog.take().unwrap();
    dialog.format = 3; // Ogg Vorbis
    dialog.path = "/mixes/Song.ogg".into();
    dialog.busy = true;
    app.remember_export_dialog(dialog);
    assert!(app.export_dialog.is_none(), "Continue in background hides the dialog");

    // While it runs, reopening shows the job's settings and progress state.
    app.open_export();
    let running = app.export_dialog.as_ref().unwrap();
    assert!(running.busy);
    assert_eq!(running.format, 3);
    assert_eq!(running.path, "/mixes/Song.ogg");

    // Once it finishes, reopening still remembers them.
    done.send(Ok(json!({ "path": "/mixes/Song.ogg", "warnings": [] }))).unwrap();
    let ctx = egui::Context::default();
    app.poll_export(&ctx);
    assert!(app.export_dialog.is_none(), "finishing closes the open dialog");
    app.open_export();
    let reopened = app.export_dialog.as_ref().unwrap();
    assert!(!reopened.busy);
    assert_eq!(reopened.format, 3);
    assert_eq!(reopened.path, "/mixes/Song.ogg");
}

/// A new export remembers its own settings through a failed export; Cancel reverts to defaults.
#[test]
fn a_new_export_remembers_its_settings_until_cancel_reverts_to_defaults() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let id = app.projects.active().unwrap();
    let mut form = ExportDialog::new("/mixes/Old.ogg".into());
    form.format = 3;
    app.export_form = Some(RememberedExport { project: id, form, restore_after_finish: true });
    app.open_export();
    let dialog = app.export_dialog.as_mut().unwrap();
    assert_eq!(dialog.format, 3, "the old remembered form opens");
    dialog.format = 1; // WAV
    dialog.path = "/mixes/cancel.wav".into();
    let state = dialog.clone();
    app.remember_new_export_dialog(state);

    let job = ExportJob {
        path: "/mixes/cancel.wav".into(),
        format: Some("wav"),
        sample_rate: 0,
        bit_depth: None,
        normalize: false,
        dither: None,
        mp3_rate: None,
        overwrite: false,
    };
    app.start_export(job);
    assert!(
        matches!(&app.export_form, Some(remembered) if remembered.project == id && remembered.form.format == 1 && remembered.form.path == "/mixes/cancel.wav"),
        "a new export keeps its own settings: {:?}",
        app.export_form
    );
    // The worker answers on its channel; waiting on it is an explicit signal, not a clock.
    let result = app.export.take().unwrap().recv().unwrap();
    assert!(result.is_err(), "the bad sample rate is refused by the worker");
    let (done, receive) = std::sync::mpsc::channel();
    done.send(result).unwrap();
    app.export = Some(receive);
    let ctx = egui::Context::default();
    app.poll_export(&ctx);

    app.export_dialog = None;
    app.open_export();
    let reopened = app.export_dialog.as_ref().unwrap();
    assert_eq!(reopened.format, 1, "the failed export kept its new settings");
    assert_eq!(reopened.path, "/mixes/cancel.wav");

    // Cancel closes the dialog and resets the next one to the project's defaults.
    app.cancel_export();
    app.export_dialog = None;
    app.open_export();
    let after_cancel = app.export_dialog.as_ref().unwrap();
    assert_eq!(after_cancel.format, 0);
    assert!(after_cancel.path.ends_with(".wav"));
}

/// Remembered settings belong to one project; opening Export in another starts fresh.
#[test]
fn another_projects_export_dialog_starts_fresh() {
    let mut app = App::new();
    let first = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let mut form = ExportDialog::new("/mixes/First.ogg".into());
    form.format = 3;
    app.export_form = Some(RememberedExport { project: first, form, restore_after_finish: true });
    let second = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    assert_ne!(first, second, "the second project is active");
    app.open_export();
    let dialog = app.export_dialog.as_ref().unwrap();
    assert_eq!(dialog.format, 0, "format resets to From the file name");
    assert!(dialog.path.ends_with(".wav"), "file resets to the project's .wav: {}", dialog.path);
    assert!(app.export_form.is_none(), "the first project's remembered dialog is dropped");
}

/// Another project opening Export while a backgrounded job runs keeps the running form to show
/// that job, but does not restore it for its project after the job finishes.
#[test]
fn another_projects_export_during_a_running_export_drops_restoration_but_keeps_the_form() {
    let mut app = App::new();
    let first = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let second = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    app.projects.switch(first).unwrap();
    let name = app.projects.name(first).unwrap_or("the mix").to_string();
    let progress = std::sync::Arc::new(suhina_session::ExportProgress::default());
    let (done, receive) = std::sync::mpsc::channel();
    app.export = Some(receive);
    app.export_progress = Some(progress);
    app.export_project = Some((first, name));
    let mut form = ExportDialog::new("/mixes/First.ogg".into());
    form.format = 3;
    form.busy = true;
    app.export_form = Some(RememberedExport { project: first, form, restore_after_finish: true });

    app.projects.switch(second).unwrap();
    app.open_export();
    let running = app.export_dialog.as_ref().unwrap();
    assert!(running.busy);
    assert_eq!(running.format, 3, "the other project still shows the running job's settings");

    // Backgrounding from the second project does not overwrite or restore the first's form.
    let dialog = app.export_dialog.take().unwrap();
    app.remember_export_dialog(dialog);
    assert!(
        matches!(&app.export_form, Some(remembered) if remembered.project == first && !remembered.restore_after_finish),
        "the running form is kept but marked non-restorable"
    );

    // Opening Export again while it still runs keeps showing that job's settings.
    app.open_export();
    let again = app.export_dialog.as_ref().unwrap();
    assert!(again.busy);
    assert_eq!(again.format, 3);
    assert_eq!(again.path, "/mixes/First.ogg");

    done.send(Ok(json!({ "path": "/mixes/First.ogg", "warnings": [] }))).unwrap();
    let ctx = egui::Context::default();
    app.poll_export(&ctx);
    app.projects.switch(first).unwrap();
    app.open_export();
    let reopened = app.export_dialog.as_ref().unwrap();
    assert_eq!(reopened.format, 0, "the first project's dialog starts fresh after finishing");
    assert!(reopened.path.ends_with(".wav"), "{}", reopened.path);
}

/// A real worker failure after Cancel keeps its error instead of being reported as cancelled.
#[test]
fn a_worker_failure_after_cancel_is_reported_as_a_failure() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let id = app.projects.active().unwrap();
    let name = app.projects.name(id).unwrap_or("the mix").to_string();
    let progress = std::sync::Arc::new(suhina_session::ExportProgress::default());
    let (done, receive) = std::sync::mpsc::channel();
    app.export = Some(receive);
    app.export_progress = Some(progress.clone());
    app.export_project = Some((id, name));
    app.open_export();
    app.cancel_export();
    assert!(progress.cancelled());

    done.send(Err("disk full".into())).unwrap();
    let ctx = egui::Context::default();
    app.poll_export(&ctx);
    assert!(matches!(&app.status, Status::Error(text) if text.contains("disk full")), "{:?}", app.status);
    assert!(app.export_dialog.is_some(), "a failed export keeps its dialog");
}

/// A worker that ends without a result is an error even when Cancel was pressed.
#[test]
fn a_worker_that_stops_without_a_result_after_cancel_is_an_error() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let id = app.projects.active().unwrap();
    let name = app.projects.name(id).unwrap_or("the mix").to_string();
    let progress = std::sync::Arc::new(suhina_session::ExportProgress::default());
    let (done, receive) = std::sync::mpsc::channel();
    app.export = Some(receive);
    app.export_progress = Some(progress);
    app.export_project = Some((id, name));
    app.open_export();
    app.cancel_export();
    drop(done);

    let ctx = egui::Context::default();
    app.poll_export(&ctx);
    assert!(
        matches!(&app.status, Status::Error(text) if text.contains("stopped without a result")),
        "{:?}",
        app.status
    );
    assert!(app.export_dialog.is_some(), "a failed export keeps its dialog");
}

#[test]
fn a_panel_the_theme_lays_over_the_view_is_drawn_above_it() {
    let ctx = egui::Context::default();
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.animations = false;
    app.settings.browser_open = true;
    app.use_test_skin(crate::kit::skin::Skin {
        css: Some(std::sync::Arc::from(
            "#panel-browser { grid-area: main; width: 260px; justify-self: start; margin: 0; }",
        )),
        ..Default::default()
    });
    let layer = egui::LayerId::new(egui::Order::Middle, Id::unique(("workspace-overlay", "panel-browser")));
    let mut drawn = false;
    for _ in 0..4 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                app.ui(ui);
                drawn = ui.ctx().graphics(|layers| layers.get(layer).is_some_and(|list| !list.is_empty()));
            },
        );
        output.textures_delta.clear();
    }
    app.use_test_skin(crate::kit::skin::Skin::default());
    assert!(drawn, "the browser is drawn on its own layer over the view");
}

#[test]
fn a_bar_draws_its_separator_in_its_own_border_color() {
    let ctx = egui::Context::default();
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.animations = false;
    app.use_test_skin(crate::kit::skin::Skin {
        css: Some(std::sync::Arc::from("menu-bar { border-color: #FF0000; }")),
        ..Default::default()
    });
    let red = egui::Color32::from_rgb(0xFF, 0, 0);
    let mut found = false;
    for _ in 0..4 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| app.ui(ui),
        );
        output.textures_delta.clear();
        // The separator runs the window's whole width; the toolbar's own lines are short.
        found = output.shapes.iter().any(|shape| match &shape.shape {
            egui::Shape::LineSegment { points, stroke } => {
                stroke.color == red && (points[1].x - points[0].x).abs() > 1000.0
            }
            egui::Shape::Rect(rect) => rect.fill == red && rect.rect.width() > 1000.0 && rect.rect.height() <= 2.0,
            _ => false,
        });
    }
    app.use_test_skin(crate::kit::skin::Skin::default());
    assert!(found, "the line under the menu bar is red");
}

/// The green rectangles across the window one settled frame paints with `css` as the theme.
fn wide_green_rects(css: &str) -> Vec<Rect> {
    let ctx = egui::Context::default();
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.animations = false;
    app.use_test_skin(crate::kit::skin::Skin { css: Some(std::sync::Arc::from(css)), ..Default::default() });
    let green = egui::Color32::from_rgb(0, 0xFF, 0);
    let mut found = Vec::new();
    for _ in 0..4 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| app.ui(ui),
        );
        output.textures_delta.clear();
        found = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == green && rect.rect.width() > 1000.0 => Some(rect.rect),
                _ => None,
            })
            .collect();
    }
    app.use_test_skin(crate::kit::skin::Skin::default());
    found
}

/// How far down the window's own bars start: where Suhina draws its title bar (Windows), the
/// application bar's 28 points, its line included, are above the menu bar.
fn application_bar() -> f32 {
    if crate::kit::platform::current().draws_own_title_bar() { 28.0 } else { 0.0 }
}

#[test]
fn a_bar_s_line_is_its_bottom_border_and_without_one_the_bar_is_a_line_shorter() {
    // The line under the menu bar is its border, in its border color, inside its box.
    let lined = wide_green_rects("menu-bar { border-color: #00FF00; }");
    let line = lined.iter().find(|rect| rect.height() <= 1.0).expect("the line under the bar");
    assert_eq!(line.bottom(), application_bar() + theme::MENU_BAR, "at the bar's bottom edge: {lined:?}");
    // Without a border the bar has no line, and is that line shorter.
    let bare = wide_green_rects("menu-bar { background-color: #00FF00; border-width: 0; }");
    let bar = bare.iter().find(|rect| rect.height() > 1.0).expect("the bar");
    assert_eq!(bar.height(), theme::MENU_BAR - 1.0, "{bare:?}");
    // Padding grows the bar around what it holds.
    let padded = wide_green_rects("menu-bar { background-color: #00FF00; padding: 3px 0; }");
    let bar = padded.iter().find(|rect| rect.height() > 1.0).expect("the bar");
    assert_eq!(bar.height(), theme::MENU_BAR + 6.0, "{padded:?}");
}

/// Without a sheet the project tabs keep the native line under them, as every other bar does
/// (#1336).
#[test]
fn without_a_sheet_the_project_tabs_have_their_line() {
    let ctx = egui::Context::default();
    let mut app = App::new();
    app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab);
    app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab);
    app.settings.animations = false;
    app.use_test_skin(crate::kit::skin::Skin::default());
    let mut lines = Vec::new();
    for _ in 0..3 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| app.ui(ui),
        );
        output.textures_delta.clear();
        lines = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect.fill == crate::kit::theme::studio("border")
                        && rect.rect.width() > 1000.0
                        && rect.rect.height() == 1.0 =>
                {
                    Some(rect.rect.bottom())
                }
                _ => None,
            })
            .collect();
    }
    assert!(lines.contains(&(application_bar() + theme::MENU_BAR + TABS)), "a line at the tabs' bottom: {lines:?}");
}

#[test]
fn a_theme_keeps_the_header_column_at_its_least_width() {
    let ctx = egui::Context::default();
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.animations = false;
    app.shown = View::Arrangement;
    // As a theme file is read.
    let css = "arrangement { header-min-width: 330px; }";
    let mut theme = crate::kit::theme::Theme::default();
    assert!(crate::kit::theme_css::read_host_rules(&mut theme, css).is_empty());
    theme.skin.css = Some(std::sync::Arc::from(css));
    app.use_test_skin(theme.skin);
    app.arrangement.header_width = 200.0;
    for _ in 0..3 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| app.ui(ui),
        );
        output.textures_delta.clear();
    }
    app.use_test_skin(crate::kit::skin::Skin::default());
    assert_eq!(app.arrangement.header_width, 330.0);
}

#[test]
fn an_arrangement_header_and_name_draw_the_sheet_s_backgrounds() {
    let ctx = egui::Context::default();
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.animations = false;
    app.shown = View::Arrangement;
    app.use_test_skin(crate::kit::skin::Skin {
        css: Some(std::sync::Arc::from(
            "arrangement track-header { background-color: #102030; } \
             arrangement track-name { background-color: #FF0000; }",
        )),
        ..Default::default()
    });
    let (mut header, mut name) = (false, false);
    for _ in 0..4 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| app.ui(ui),
        );
        output.textures_delta.clear();
        for shape in &output.shapes {
            if let egui::Shape::Rect(rect) = &shape.shape {
                header |= rect.fill == egui::Color32::from_rgb(0x10, 0x20, 0x30);
                name |= rect.fill == egui::Color32::from_rgb(0xFF, 0, 0);
            }
        }
    }
    app.use_test_skin(crate::kit::skin::Skin::default());
    assert!(header && name, "header {header}, name {name}");
}

#[test]
fn a_clip_takes_its_radius_opacity_and_name_color_from_the_sheet() {
    let ctx = egui::Context::default();
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.animations = false;
    app.shown = View::Arrangement;
    app.use_test_skin(crate::kit::skin::Skin {
        css: Some(std::sync::Arc::from(
            "clip { border-radius: 9px; opacity: 0.5; background-color: #2040FF; } \
             clip-name { color: #FF0000; }",
        )),
        ..Default::default()
    });
    let (mut round, mut faded, mut red_name) = (false, false, false);
    for _ in 0..4 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| app.ui(ui),
        );
        output.textures_delta.clear();
        for shape in &output.shapes {
            match &shape.shape {
                egui::Shape::Rect(rect) if rect.corner_radius.nw == 9 => {
                    round = true;
                    faded |= rect.fill.a() < 200;
                }
                egui::Shape::Text(text) => {
                    red_name |= text.galley.job.sections.iter().any(|s| {
                        let c = s.format.color;
                        c.to_array()[0] > 0 && c.to_array()[1] == 0 && c.to_array()[2] == 0
                    });
                }
                _ => {}
            }
        }
    }
    app.use_test_skin(crate::kit::skin::Skin::default());
    assert!(round && faded && red_name, "round {round}, faded {faded}, red name {red_name}");
}

/// A track's name is typed on where it reads: the field has nothing behind it, and the header
/// leaves its own name out meanwhile, so only the field's text is drawn there.
#[test]
fn a_rename_in_place_types_on_the_name_with_nothing_behind_it() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.animations = false;
    app.shown = View::Arrangement;
    let track = app.session().unwrap().project().tracks[0].id.0;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size((1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let name = harness.state().session().unwrap().project().tracks[0].name.clone();
    harness.state_mut().rename = Some((json!({ "rename_track": track }), name.clone(), false));
    harness.run();
    harness.run();
    let field = harness.get_by_label("Track name").rect();
    let behind = harness.output().shapes.iter().any(|shape| {
        matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.fill.a() == u8::MAX && rect.rect.contains_rect(field)
                && rect.rect.width() < field.width() + 8.0)
    });
    assert!(!behind, "no back of its own under the field");
    let drawn_in_field = harness
        .output()
        .shapes
        .iter()
        .filter(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text)
                if text.galley.text() == name && field.expand(2.0).contains(text.pos + text.galley.size() / 2.0))
        })
        .count();
    assert_eq!(drawn_in_field, 1, "the name drawn once there, by the field");
}

#[test]
fn a_theme_s_grid_moves_the_controls_and_keeps_the_project() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.animations = false;
    app.settings.browser_open = true;
    app.detail_open = true;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size((1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    // Let the normal first-frame project/theme initialization finish before
    // checking that changing presentation does not edit the project.
    let before = harness.state().session().unwrap().project().clone();
    harness.state_mut().use_test_skin(crate::kit::skin::Skin {css:Some(std::sync::Arc::from("#panel-browser {grid-area:right;width:240px;margin:0 0 0 8px;} #panel-detail {height:160px;margin-top:8px;}")),..Default::default()});
    harness.run();
    let slot = harness.get_by_label("Stop Keys (scene 1)").rect();
    assert!(slot.right() < 1032.0, "the slot is in the main rectangle the sheet gives: {slot:?}");
    assert!(harness.query_by_label("Detail area splitter").is_none());
    assert_eq!(harness.state().session().unwrap().project(), &before);
    harness.state_mut().use_test_skin(crate::kit::skin::Skin::default());
    harness.run();
    let native_slot = harness.get_by_label("Stop Keys (scene 1)").rect();
    assert!(
        native_slot.left() > slot.left() + 100.0,
        "removing the sheet puts the browser back at the left: {slot:?} -> {native_slot:?}"
    );
    assert!(harness.query_by_label("Detail area splitter").is_some());
    assert_eq!(harness.state().session().unwrap().project(), &before);
    crate::kit::skin::configure(&crate::kit::skin::Skin::default());
}

/// A rename in the launcher view's header reads as the name itself: the name's size, centered in
/// the header as the name is, and no selection color of the theme's, which reads as a box of
/// its own on a colored header (#916).
#[test]
fn a_rename_in_a_session_header_reads_as_the_name() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.animations = false;
    app.shown = View::Session;
    let track = app.session().unwrap().project().tracks[0].id.0;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size((1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.state_mut().rename = Some((json!({ "rename_track": track }), "Renamed".into(), false));
    harness.run();
    harness.run();
    let field = harness.get_by_label("Track name").rect();
    let text = harness
        .output()
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "Renamed" => Some(text.clone()),
            _ => None,
        })
        .expect("the field's text");
    let size = text.galley.job.sections.first().map(|s| s.format.font_id.size);
    assert_eq!(size, Some(theme::TEXT), "the name's own size");
    let middle = text.pos.y + text.galley.size().y / 2.0;
    assert!((middle - field.center().y).abs() <= 1.5, "centered: text at {middle}, field {field:?}");
}

/// Every copy in Suhina puts a line on the system clipboard, automation, devices and tracks too,
/// so Ctrl+V reaches the keymap after it even when the clipboard held no text (#916).
#[test]
fn copies_put_a_line_on_the_system_clipboard() {
    for command in [
        "automation.copy",
        "device.copy",
        "track.copy",
        "track.cut",
        "clip.copy",
        "note.cut",
        "range.copy",
        "range.cut",
    ] {
        assert!(clipboard_line(command).is_some_and(|line| line.starts_with("Suhina: ")), "{command}");
    }
    assert_eq!(clipboard_line("automation.paste"), None);
}

#[test]
fn the_pack_lists_first() {
    let set = super::shipped_set("nam-amp-modeler").expect("the Amp Modeler ships files");
    assert_eq!(set.name, "Suhina");
    assert!(
        set.files
            .iter()
            .any(|(key, name)| key == "builtin:nam-amp-modeler/Suhina Overdrive.nam" && name == "Suhina Overdrive"),
        "{set:?}"
    );
    let cab = super::shipped_set("nam-cab-loader").expect("the Cab Loader ships files");
    assert_eq!(cab.name, "Suhina");
    assert!(
        cab.files.iter().any(|(key, name)| key == "builtin:nam-cab-loader/Synthetic Cabinet Plain.wav"
            && name == "Synthetic Cabinet Plain")
    );
    assert_eq!(super::shipped_set("compressor"), None, "a device without files lists none");
}

/// A real library after the unpack: the Suhina folders are on the disk too, so the scan's own
/// "Suhina" set stands beside the shipped one — a device placed there still starts on a file,
/// and the lists hold both packs and every file. The hand check that read "not selecting
/// suhina for amp models or cabinets" ran against a build without this.
#[test]
fn a_new_device_starts_on_a_file_in_the_library_the_unpacked_or_else_the_pack() {
    use suhina_engine::model::*;

    let dir = std::env::temp_dir().join(format!("suhina-app-real-library-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (models, irs) = (dir.join("Amp models"), dir.join("Cabinets"));
    for (id, folder) in [("nam-amp-modeler", &models), ("nam-cab-loader", &irs)] {
        let suhina = folder.join("Suhina");
        std::fs::create_dir_all(&suhina).unwrap();
        for (name, bytes) in suhina_device_registry::pack_files(id) {
            std::fs::write(suhina.join(name), bytes).unwrap();
        }
    }
    let project = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: false, audio: true },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Audio")
        }],
        channels: vec![Channel::new(ChannelId(1), "Audio")],
        ..Project::default()
    };
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    app.set_nam_default_folders(models.clone(), irs.clone());
    for id in ["nam-amp-modeler", "nam-cab-loader"] {
        let file = app.device_default_file(id).unwrap_or_else(|| panic!("{id} starts on a file"));
        // The rows carry the canonical compare form ([ADR 0036] › 5, the review): the
        // folders' starts fold the same way the rows do.
        let starts = |folder: &std::path::Path| {
            file.starts_with(&crate::detail::device_widgets::canonical_paths(folder.display().to_string().as_str()))
        };
        assert!(starts(&models) || starts(&irs), "{id}: {file}");
    }
    let lists = app.nam_lists();
    assert_eq!(
        lists.models.first().map(|set| (set.name.clone(), set.files.len())),
        Some(("Suhina".to_owned(), 18)),
        "the unpacked pack lists first either way"
    );
    assert_eq!(lists.irs.first().map(|set| (set.name.clone(), set.files.len())), Some(("Suhina".to_owned(), 26)));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A collection arrives grouped by source: its capture folders sit one level under the folder
/// the setting names and list as their own packs, named with their group
/// ([docs/spec/nam-amp-and-cab.md] › Folders › Packs). A capture dropped into a collection
/// after a read lists again with the next read: the check watches the collection's own
/// folder, no restart asked ([ADR 0036] › 5, the library's folders are the users').
/// Sets a folder's modification time. `std::fs::set_times` would do it by path, but it is newer
/// than the workspace's `rust-version`, so the folder is opened and its handle set: Windows opens a
/// folder only with `FILE_FLAG_BACKUP_SEMANTICS`, and setting its times needs
/// `FILE_WRITE_ATTRIBUTES`; elsewhere a read-only handle is enough for the folder's owner.
fn set_folder_modified(path: &std::path::Path, time: std::time::SystemTime) -> std::io::Result<()> {
    #[cfg(windows)]
    let folder = {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        std::fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?
    };
    #[cfg(not(windows))]
    let folder = std::fs::File::open(path)?;
    folder.set_modified(time)
}

#[test]
fn a_grouped_collection_lists_its_capture_packs_and_a_new_capture_lists_again() {
    use suhina_engine::model::*;

    let dir = std::env::temp_dir().join(format!("suhina-app-grouped-packs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (models, irs) = (dir.join("Amp models"), dir.join("Cabinets"));
    let capture = models.join("Live Amp Modeler").join("Albion Chime (Slammin Captures)");
    std::fs::create_dir_all(&capture).unwrap();
    std::fs::write(capture.join("Chime Low.nam"), b"capture").unwrap();
    let project = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: false, audio: true },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Audio")
        }],
        channels: vec![Channel::new(ChannelId(1), "Audio")],
        ..Project::default()
    };
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    app.set_nam_default_folders(models.clone(), irs.clone());
    // The collection's stamp is set to a known past instant: the freshness check reads the
    // folders' own mtimes, and on a filesystem whose stamps tie between the two writes the
    // capture dropped in later must still change them (a test never depends on how busy the
    // machine was between the writes).
    let group = models.join("Live Amp Modeler");
    set_folder_modified(&group, std::time::SystemTime::UNIX_EPOCH).expect("the collection's stamp is set");
    set_folder_modified(&capture, std::time::SystemTime::UNIX_EPOCH).expect("the capture's stamp is set");
    let lists = app.nam_lists();
    assert_eq!(
        lists.models.iter().find(|set| set.name == "Live Amp Modeler / Albion Chime (Slammin Captures)"),
        Some(&crate::detail::device_widgets::Set {
            name: "Live Amp Modeler / Albion Chime (Slammin Captures)".into(),
            // The scan's rows carry the canonical compare form ([ADR 0036] › 5, the review):
            // the expected file folds the same way.
            files: vec![(
                crate::detail::device_widgets::canonical_paths(
                    capture.join("Chime Low.nam").display().to_string().as_str()
                ),
                "Chime Low.nam".into()
            )],
        }),
        "the capture pack lists with its group and its file whole"
    );
    // A new capture dropped into the collection later: the collection's own folder changed,
    // so the check reads anew and the pack lists beside the first. The check is throttled
    // ([ADR 0036] › 5, the review), so the test makes it due — a test never waits on the
    // clock.
    let capture_3 = models.join("Live Amp Modeler").join("British Classic (Slammin Captures)");
    std::fs::create_dir_all(&capture_3).unwrap();
    std::fs::write(capture_3.join("Classic Bass.nam"), b"capture").unwrap();
    app.nam_cache.checked = None;
    let lists = app.nam_lists();
    assert!(
        lists.models.iter().any(|set| set.name == "Live Amp Modeler / British Classic (Slammin Captures)"),
        "a capture added after a read lists again: {:?}",
        lists.models
    );
    // A file dropped inside an existing capture folder later: only the capture's own stamp
    // changes (its parents' do not), so the watch holds the capture folders too — the pack
    // lists its file with the next read.
    std::fs::write(capture.join("Chime High.nam"), b"capture").unwrap();
    app.nam_cache.checked = None;
    let lists = app.nam_lists();
    let chime = lists.models.iter().find(|set| set.name == "Live Amp Modeler / Albion Chime (Slammin Captures)");
    assert!(
        chime.is_some_and(|set| set.files.iter().any(|(path, _)| path.ends_with("Chime High.nam"))),
        "a file added inside a capture folder lists again: {chime:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A stock preset that names no file — the trims — lands *loaded* too: the placed Cab Loader
/// runs the folder's first impulse response with the trim's values beside it, and the undo
/// takes the whole add back (docs/spec/nam-amp-and-cab.md › The file a device starts on).
#[test]
fn a_trim_preset_placed_starts_the_cab_on_the_folders_first_file() {
    use suhina_engine::model::*;

    let dir = std::env::temp_dir().join(format!("suhina-app-trim-drop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (models, irs) = (dir.join("Amp models"), dir.join("Cabinets"));
    for (id, folder) in [("nam-amp-modeler", &models), ("nam-cab-loader", &irs)] {
        let suhina = folder.join("Suhina");
        std::fs::create_dir_all(&suhina).unwrap();
        for (name, bytes) in suhina_device_registry::pack_files(id) {
            std::fs::write(suhina.join(name), bytes).unwrap();
        }
    }
    let project = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: false, audio: true },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Audio")
        }],
        channels: vec![Channel::new(ChannelId(1), "Audio")],
        ..Project::default()
    };
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    app.set_nam_default_folders(models.clone(), irs.clone());
    app.set_library_base(dir.clone());
    app.drop_items(
        std::slice::from_ref(&drop::BrowserItem {
            key: "stock:nam-cab-loader/rumble-cut".into(),
            name: "Rumble Cut".into(),
            kind: drop::ItemKind::Preset,
            plugin: false,
        }),
        DropTarget::Track(TrackId(1)),
        false,
    );
    let session = app.session().unwrap();
    let channel = session.project().tracks[0].channel.unwrap();
    let device = session.project().channel(channel).unwrap().devices.first().unwrap();
    let state = device.state.as_ref().map(|b| String::from_utf8_lossy(b.as_ref()).into_owned()).unwrap_or_default();
    assert_eq!(state, "Cabinets/Suhina/Blackat Leon S7.wav", "the start file stores relative to the library");
    let cut = device.params.iter().find(|p| p.id == "cutBass").map(|p| p.value).unwrap_or_default();
    assert_eq!(cut, -6.0, "the trim's values ride beside the file");
    // One undo takes the whole add (the file and the values) back.
    app.run(&crate::kit::widgets::Action::new("edit.undo", serde_json::json!({})));
    let channel = app.session().unwrap().project().tracks[0].channel.unwrap();
    assert!(
        app.session().unwrap().project().channel(channel).unwrap().devices.is_empty(),
        "the device with its file went"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A time selection painted in one row of a stack: the edit keys name that row's clips, so
/// Delete, Cut, Copy, Split, Duplicate and Consolidate leave the other rows be (#701).
#[test]
fn the_edit_keys_on_a_row_of_a_stack_keep_to_its_clips() {
    use suhina_engine::model::{Clip, ContentId, Note};
    let project = suhina_test_support::ProjectBuilder::from(suhina_session::blank_project())
        .notes(1, "Riff", 4.0, vec![Note::new(0.0, 4.0, 60, 0.8)])
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .clip(1, Clip::new(ContentId(1), 2.0, 4.0))
        .build_without_ids();
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(project), &[]);
    app.shown = View::Arrangement;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let app = harness.state_mut();
    let lane = app.timeline.as_ref().unwrap().2.lanes.iter().find(|l| l.track == TrackId(1)).unwrap().clone();
    let upper = lane.clips.iter().find(|c| c.row == 1).expect("a stack of two rows");
    assert_eq!(upper.rows, 2);
    use crate::arrangement::arrangement_view::TimeSelection;
    let span = TimeSelection { tracks: vec![TrackId(1)], start: 2.0, end: 4.0, row: Some((1, 2)) };
    for (key, command) in [
        ("selection.delete", "range.delete"),
        ("selection.cut", "range.cut"),
        ("selection.copy", "range.copy"),
        ("selection.split", "range.split"),
        ("selection.duplicate", "range.duplicate"),
        ("selection.consolidate", "clip.consolidate"),
    ] {
        app.arrangement.set_time_selection(Some(span.clone()));
        let mut actions = Vec::new();
        app.do_action(key, &mut actions);
        let sent = actions.iter().find(|a| a.id == command).unwrap_or_else(|| panic!("{key}: {actions:?}"));
        assert_eq!(sent.params["clips"], json!([upper.id.0]), "{key}");
    }
    // Over the whole track, no clips are named: every row.
    app.arrangement.set_time_selection(Some(TimeSelection { row: None, ..span }));
    let mut actions = Vec::new();
    app.do_action("selection.delete", &mut actions);
    assert!(actions.iter().any(|a| a.id == "range.delete" && a.params.get("clips").is_none()), "{actions:?}");
}

/// Ctrl+D on a row of a stack names that row's clips under the copy too, so it replaces the
/// row's clips where it lands and no other row's, and it stacks when the stacking setting for
/// the clips it copies is on, as a copied clip does (#701).
#[test]
fn ctrl_d_on_a_row_of_a_stack_names_its_clips_where_the_copy_lands_and_follows_stacking() {
    use crate::arrangement::arrangement_view::TimeSelection;
    use suhina_engine::model::{Clip, ContentId, Note};
    let project = suhina_test_support::ProjectBuilder::from(suhina_session::blank_project())
        .notes(1, "Riff", 4.0, vec![Note::new(0.0, 4.0, 60, 0.8)])
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .clip(1, Clip::new(ContentId(1), 2.0, 4.0))
        .clip(1, Clip::new(ContentId(1), 5.0, 3.0))
        .build_without_ids();
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(project), &[]);
    app.shown = View::Arrangement;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let app = harness.state_mut();
    let lane = app.timeline.as_ref().unwrap().2.lanes.iter().find(|l| l.track == TrackId(1)).unwrap().clone();
    let first = lane.clips.iter().find(|c| c.start == 0.0).unwrap();
    let later = lane.clips.iter().find(|c| c.start == 5.0).unwrap();
    assert_eq!((first.row, later.row), (0, 0), "the clips from 0 and from 5 share a row");
    // Beats 2 to 4 of that row: the copy lands on 4 to 6, over the clip from 5.
    let span = TimeSelection { tracks: vec![TrackId(1)], start: 2.0, end: 4.0, row: Some((0, 2)) };
    let sent = |app: &mut App| {
        app.arrangement.set_time_selection(Some(span.clone()));
        let mut actions = Vec::new();
        app.do_action("selection.duplicate", &mut actions);
        actions.into_iter().find(|a| a.id == "range.duplicate").expect("range.duplicate").params
    };
    let params = sent(app);
    assert_eq!(params["clips"], json!([first.id.0, later.id.0]));
    assert!(params.get("stack").is_none(), "stacking is off by default");
    app.settings.midi_stacking = true;
    assert_eq!(sent(app)["stack"], json!(true), "MIDI stacking is on");
}

/// A parameter moved in a plug-in's own editor changes the project, so the timeline is built
/// again in that frame: its lane is still brought into view, against the timeline built then
/// (#1205), not lost with the one that was cached.
#[test]
fn a_parameter_moved_in_an_editor_shows_in_its_lanes_when_the_timeline_is_rebuilt() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    let track = harness.state().session().unwrap().project().tracks.iter().find(|t| t.name == "Drums").unwrap().id;
    let key = crate::arrangement::automation_lanes::LaneKey::mixer("mute");
    // As a frame in which an editor's edit came in: the moved parameter waits, and the cached
    // timeline is gone.
    harness.state_mut().touched_lanes.push((track, key.clone()));
    harness.state_mut().timeline = None;
    harness.run();
    assert_eq!(harness.state().arrangement.automation.last_lane, Some((track, key)));
    assert!(harness.state().touched_lanes.is_empty(), "focused once");
}

/// A plug-in's editor that edits clips (ARA) lies in the clip editor's box with no piano roll's
/// round it: a theme that pads `piano-roll` does not add to the area around it (#1336).
#[test]
fn a_plug_in_s_clip_editor_takes_no_piano_roll_insets() {
    use detail_area::Edits;
    let boxes = crate::detail::detail_view::BoxInsets { detail: 4.0, device: 6.0, editor: 10.0, piano: 40.0 };
    let around = |edits| DetailInsets::around(2.0, boxes, 8.0, edits);
    assert_eq!(around(Edits::None).area, 2.0 + 4.0 + 8.0, "the panel's, the area's and the shown device's");
    assert_eq!(around(Edits::PianoRoll).area, 2.0 + 10.0 + 40.0);
    assert_eq!(around(Edits::Plugin).area, 2.0 + 10.0, "the clip editor's alone");
    assert_eq!(around(Edits::Plugin).piano, around(Edits::PianoRoll).piano, "the piano roll's least height");
}

/// The ARA editor's × sends `view.editor`: the window hides the editor itself, as the piano
/// roll's × does, and nothing reaches the session (which would answer "unknown command").
#[test]
fn the_ara_editors_x_hides_the_editor_in_the_window() {
    let mut app = App::new();
    app.detail_open = true;
    assert!(app.window_action(&Action::new("view.editor", serde_json::json!({}))));
    assert!(!app.detail_open && app.editor_closed, "hidden as an editor: selecting a clip opens it again");
    // A session command is not the window's.
    assert!(!app.window_action(&Action::new("transport.play", serde_json::json!({}))));
}

/// A NAM device inside a group's branch gets its shown name and fault note as one on the
/// track's chain does, so its panel does not call a loaded model missing
/// ([docs/spec/nam-amp-and-cab.md] › The panel).
#[test]
fn a_nam_device_inside_a_group_has_its_name_and_note_looked_up() {
    use suhina_engine::model::*;

    let amp = |path: &str| {
        let mut device = Device::new("NAM Amp Modeler", DeviceKind::Builtin("nam-amp-modeler".into()));
        device.state = Some(path.as_bytes().into());
        device
    };
    let branch = Branch { devices: vec![amp("nowhere/inner.nam")], ..Branch::new("Branch 1") };
    let mut channel = Channel::new(ChannelId(1), "Audio");
    channel.devices = vec![amp("nowhere/outer.nam"), Device::group("Group", DeviceGroup::with_branches(vec![branch]))];
    let project = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: false, audio: true },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Audio")
        }],
        channels: vec![channel],
        ..Project::default()
    };
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let names = app.nam_names();
    assert!(names.contains_key("nowhere/outer.nam"), "{names:?}");
    assert!(names.contains_key("nowhere/inner.nam"), "the grouped device's file is looked up: {names:?}");
    let notes = app.nam_notes();
    assert_eq!(
        notes.contains_key("nowhere/inner.nam"),
        notes.contains_key("nowhere/outer.nam"),
        "the grouped device's note is read as the chain's is: {notes:?}"
    );
}

/// Opening a file in place of a project reads its plug-ins for edits a frame at a time, never all
/// at once in the click's frame (that held the window for up to a second with many plug-ins);
/// once read, unsaved changes are asked about, and a project without any is replaced at once.
#[test]
fn opening_in_place_reads_the_plug_ins_across_frames_then_asks_or_opens() {
    let frame = |app: &mut App| {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.poll_leave_check(ui.ctx()));
        output.textures_delta.clear();
    };
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let id = app.projects.active().unwrap();
    app.projects.get_mut(id).unwrap().execute("track.delete", &json!({ "track": 1 })).unwrap();
    app.open_as(PathBuf::from("next.suhina"), OpenAs::Replace);
    assert!(!app.leave_checks.is_empty(), "the click only starts the read");
    assert!(app.unsaved_prompt.is_none() && app.open_request.is_none());
    for _ in 0..4 {
        frame(&mut app);
    }
    assert!(app.leave_checks.is_empty());
    assert!(matches!(app.unsaved_prompt, Some(Leaving { then: AfterLeaving::Replace(_), .. })));

    let mut clean = App::new();
    clean.set_session(Session::new(crate::demo::demo_project()), &[]);
    clean.open_as(PathBuf::from("next.suhina"), OpenAs::Replace);
    for _ in 0..4 {
        frame(&mut clean);
    }
    assert!(clean.unsaved_prompt.is_none());
    assert!(matches!(clean.open_request, Some((_, OpenAs::Replace))));
}

/// Runs `app`'s leave checks for a few frames, as the window does each frame.
fn poll_leave_checks(app: &mut App) {
    for _ in 0..4 {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.poll_leave_check(ui.ctx()));
        output.textures_delta.clear();
    }
}

/// A file opened in place of one project while another became the active one meanwhile: the
/// project it would replace is checked too, and its unsaved changes are asked about, never
/// closed unasked.
#[test]
fn opening_in_place_checks_the_project_active_when_the_read_ends() {
    let mut app = App::new();
    let clean = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let dirty = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    app.projects.get_mut(dirty).unwrap().execute("track.delete", &json!({ "track": 1 })).unwrap();
    app.projects.switch(clean).unwrap();
    app.open_as(PathBuf::from("next.suhina"), OpenAs::Replace);
    // While the clean one's plug-ins are read, the dirty one is made active.
    app.projects.switch(dirty).unwrap();
    poll_leave_checks(&mut app);
    assert!(app.open_request.is_none(), "nothing is replaced unasked");
    assert!(
        matches!(app.unsaved_prompt, Some(Leaving { project, then: AfterLeaving::Replace(_) }) if project == dirty),
        "{:?}",
        app.unsaved_prompt
    );
}

/// Two projects closed while the first one's plug-ins are still read: both are read in turn and
/// both close; the second close does not replace the first.
#[test]
fn two_closes_asked_in_a_row_both_go_on() {
    let mut app = App::new();
    let first = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let second = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let close = |project: ProjectId| Action::new("project.close", json!({ "project": project.0 }));
    for project in [first, second] {
        app.leave_checks.push_back(LeaveCheck { project, then: LeaveThen::Close(close(project)) });
    }
    poll_leave_checks(&mut app);
    let (project, _) = app.checked_close.take().expect("the first close is checked");
    assert_eq!(project, first);
    assert_eq!(app.leave_checks.len(), 1, "the second waits its turn");
    poll_leave_checks(&mut app);
    assert_eq!(app.checked_close.take().map(|(p, _)| p), Some(second));
}

/// A checked close that comes due while a dialog holds the window's actions waits for it, and
/// runs once the dialog is gone. While it waits it is a leave check again, not an action handed
/// to the held ones every frame, and its plug-ins are read again before it runs: an edit made in
/// a plug-in's editor while the dialog was open still asks whether to save.
#[test]
fn a_checked_close_waits_for_a_dialog_that_holds_the_actions() {
    let mut app = App::new();
    app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let closing = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    app.checked_close = Some((closing, Action::new("project.close", json!({ "project": closing.0 }))));
    app.about_open = true;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run_steps(3);
    assert!(harness.state().projects.get(closing).is_some(), "the dialog holds it");
    assert!(harness.state().checked_close.is_none(), "not handed to the held actions");
    let waiting = |app: &App| {
        app.leave_checks.iter().filter(|c| c.project == closing && matches!(c.then, LeaveThen::Close(_))).count()
    };
    assert_eq!(waiting(harness.state()), 1, "a leave check again, once");
    harness.state_mut().about_open = false;
    harness.run_steps(3);
    assert!(harness.state().projects.get(closing).is_none(), "closed once the dialog is gone");
    assert_eq!(waiting(harness.state()), 0);
}

/// Two files asked to open in place of a project with unsaved changes, one after the other: the
/// question about the first one stays until it is answered, and the second one's check waits
/// behind it instead of taking its place.
#[test]
fn a_second_open_in_place_waits_for_the_first_ones_question() {
    let mut app = App::new();
    let dirty = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    app.projects.get_mut(dirty).unwrap().execute("track.delete", &json!({ "track": 1 })).unwrap();
    app.open_as(PathBuf::from("first.suhina"), OpenAs::Replace);
    app.open_as(PathBuf::from("second.suhina"), OpenAs::Replace);
    poll_leave_checks(&mut app);
    let asked = |app: &App| match &app.unsaved_prompt {
        Some(Leaving { then: AfterLeaving::Replace(path), .. }) => Some(path.clone()),
        _ => None,
    };
    assert_eq!(asked(&app), Some(PathBuf::from("first.suhina")));
    poll_leave_checks(&mut app);
    assert_eq!(asked(&app), Some(PathBuf::from("first.suhina")), "still the first one's question");
    assert_eq!(app.leave_checks.len(), 1, "the second waits");
}

/// A file asked to open in place of one project, then another project made active and a second
/// file asked for it: when the first check ends, the first file is checked against the project
/// active now, ahead of the second, so its question comes first.
#[test]
fn a_retargeted_open_in_place_keeps_its_place_in_the_queue() {
    let mut app = App::new();
    let clean = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let dirty = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    app.projects.get_mut(dirty).unwrap().execute("track.delete", &json!({ "track": 1 })).unwrap();
    app.projects.switch(clean).unwrap();
    app.open_as(PathBuf::from("first.suhina"), OpenAs::Replace);
    app.projects.switch(dirty).unwrap();
    app.open_as(PathBuf::from("second.suhina"), OpenAs::Replace);
    poll_leave_checks(&mut app);
    assert!(
        matches!(&app.unsaved_prompt, Some(Leaving { project, then: AfterLeaving::Replace(path) })
            if *project == dirty && path == &PathBuf::from("first.suhina")),
        "{:?}",
        app.unsaved_prompt
    );
}

/// A checked close and a second close of the same project in one frame (a click on its tab's
/// close button released as its read ended): it closes once, and the second reports no error.
#[test]
fn a_checked_close_and_a_click_on_its_tab_close_it_once() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::new();
    app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let closing = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let label = format!("Close {}", app.projects.name(closing).unwrap());
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run_steps(2);
    // The pointer moves over the close button and presses it, a frame each; the release, which
    // makes the click, comes in the frame the checked close runs in.
    let pos = harness.get_by_label(&label).rect().center();
    let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
    harness.input_mut().events.push(egui::Event::PointerMoved(pos));
    harness.step();
    harness.input_mut().events.push(egui::Event::PointerButton { pos, button, pressed: true, modifiers });
    harness.step();
    harness.state_mut().checked_close = Some((closing, Action::new("project.close", json!({ "project": closing.0 }))));
    harness.input_mut().events.push(egui::Event::PointerButton { pos, button, pressed: false, modifiers });
    harness.step();
    assert!(harness.state().projects.get(closing).is_none(), "closed");
    assert!(!matches!(harness.state().status, Status::Error(_)), "{:?}", harness.state().status);
}

/// Two warped audio clips, A in track 1's first slot and B in its second, each playing a file of
/// its own (two seconds over four beats, a marker at each end), in an app; and A's and B's ids.
#[allow(clippy::unwrap_used)]
fn app_with_two_audio_slots() -> (App, ClipId, ClipId) {
    use suhina_engine::model::{AudioRegion, Clip, ContentId, WarpMarker};
    let region = |file: &str| AudioRegion {
        file: file.into(),
        absolute_file: None,
        sample_rate: Some(8000),
        channels: Some(1),
        duration_seconds: Some(2.0),
        stream: None,
    };
    let clip = |content: u32| {
        let mut clip = Clip::new(ContentId(content), 0.0, 4.0);
        clip.audio.warped = true;
        clip.audio.warp_markers =
            vec![WarpMarker { time: 0.0, audio_time: 0.0 }, WarpMarker { time: 4.0, audio_time: 2.0 }];
        clip
    };
    let project = suhina_test_support::ProjectBuilder::new()
        .audio_track(1, "Loops")
        .audio(1, "A", 4.0, region("a.wav"))
        .audio(2, "B", 4.0, region("b.wav"))
        .slot(1, 0, clip(1))
        .slot(1, 1, clip(2))
        .build();
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let (a, b) = (slot_clip(&app, 0).unwrap(), slot_clip(&app, 1).unwrap());
    (app, a, b)
}

/// The id of the clip in track 1's slot of `scene`.
fn slot_clip(app: &App, scene: usize) -> Option<ClipId> {
    let column = app.session()?.project().launcher.columns.first()?;
    column.slots.get(scene)?.clip.as_ref().map(|clip| clip.id)
}

/// How many warp markers the launcher clip `id` has.
fn slot_markers(app: &App, id: ClipId) -> usize {
    let Some(session) = app.session() else { return 0 };
    let mut clips =
        session.project().launcher.columns.iter().flat_map(|c| c.slots.iter()).filter_map(|s| s.clip.as_ref());
    clips.find(|clip| clip.id == id).map_or(0, |clip| clip.audio.warp_markers.len())
}

/// A Launcher command that waits for the background analysis names its clip by id, not by the
/// slot it was in: another clip moved into that slot meanwhile is not the one it edits.
#[test]
fn a_launcher_edit_waiting_for_transients_edits_its_clip_after_another_takes_the_slot() {
    let (mut app, a, b) = app_with_two_audio_slots();
    let mut params = json!({ "track": 1, "scene": 0 });
    app.bind_to_clip(&mut params);
    assert_eq!(params, json!({ "clip": a.0 }), "named by the clip, not the slot");
    // Params that name a clip already, and a slot with no clip, stay as they are.
    let mut named = json!({ "track": 1, "clip": b.0 });
    app.bind_to_clip(&mut named);
    assert_eq!(named, json!({ "track": 1, "clip": b.0 }));
    let mut empty = json!({ "track": 1, "scene": 7 });
    app.bind_to_clip(&mut empty);
    assert_eq!(empty, json!({ "track": 1, "scene": 7 }));
    // B moves into A's slot (the two swap) before the held command goes: it edits A.
    app.run(&Action::new("clip.moveSlot", json!({ "track": 1, "scene": 1, "toScene": 0 })));
    assert_eq!(slot_clip(&app, 0), Some(b), "B is in the slot A was in");
    let mut held = params.clone();
    held["transients"] = json!([0.5, 1.0]);
    app.run(&Action::new("clip.addWarpMarkersAtTransients", held));
    assert_eq!(slot_markers(&app, a), 4, "A, in the other slot now, took the markers");
    assert_eq!(slot_markers(&app, b), 2, "B did not");
}

/// A confirmed reset of a clip's warp drops the transient placements still waiting for that clip,
/// which would put markers back after the reset; those for another clip still go.
#[test]
fn a_confirmed_warp_reset_drops_the_placements_waiting_for_that_clip() {
    let (mut app, a, b) = app_with_two_audio_slots();
    let project = app.projects.active();
    let place = |id: ClipId| Action::new("clip.addWarpMarkersAtTransients", json!({ "clip": id.0 }));
    app.transients_waiting = vec![(project, place(a)), (project, place(b))];
    // The reset names A by its slot, as the editor sends it.
    let reset = Action::new("clip.resetWarp", json!({ "track": 1, "scene": 0 }));
    let sent = app.with_transients(&egui::Context::default(), vec![reset.clone()]);
    // B's goes as it is (the window holds no samples of its file); A's is gone.
    assert_eq!(sent, [place(b), reset]);
    assert!(app.transients_waiting.is_empty());
}

/// A command that waited for the background analysis and becomes ready while a dialog holds the
/// actions (About) waits on until the dialog closes, rather than being dropped with what was done
/// behind the dialog.
#[test]
fn a_waiting_transient_edit_waits_for_a_dialog_to_close() {
    let (mut app, a, _) = app_with_two_audio_slots();
    let project = app.projects.active();
    // With its note starts already: ready as soon as it may go.
    let waiting = Action::new("clip.addWarpMarkersAtTransients", json!({ "clip": a.0, "transients": [0.5, 1.0] }));
    app.transients_waiting = vec![(project, waiting)];
    app.about_open = true;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run_steps(2);
    assert_eq!(harness.state().transients_waiting.len(), 1, "it waits behind About");
    assert_eq!(slot_markers(harness.state(), a), 2);
    harness.state_mut().about_open = false;
    harness.run_steps(2);
    assert!(harness.state().transients_waiting.is_empty());
    assert_eq!(slot_markers(harness.state(), a), 4, "and goes once About is closed");
}

/// With several slots selected in the Launcher view, Delete, Ctrl+C and Ctrl+D act on all of
/// them, as one command each (#1317).
#[test]
fn the_edit_keys_act_on_several_selected_slots() {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
    app.shown = View::Session;
    let tracks: Vec<TrackId> = app.session().unwrap().project().launcher.columns.iter().map(|c| c.track).collect();
    let (a, b) = (tracks[0], tracks[1]);
    app.view.select_slot(a, 0);
    app.view.selected_slots = vec![(a, 0), (a, 1), (b, 0), (b, 1)];
    let slots = json!([
        { "track": a.0, "scene": 0 }, { "track": a.0, "scene": 1 }, { "track": b.0, "scene": 0 }, { "track": b.0, "scene": 1 }
    ]);

    let mut actions = Vec::new();
    app.do_action("selection.copy", &mut actions);
    assert_eq!(actions, [Action::new("clip.copy", json!({ "slots": slots }))]);

    let mut actions = Vec::new();
    app.do_action("selection.duplicate", &mut actions);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].id, "clip.moveSlot");
    assert_eq!(
        (&actions[0].params["toScene"], &actions[0].params["copy"]),
        (&json!(2), &json!(true)),
        "right below the block"
    );

    let mut actions = Vec::new();
    app.do_action("selection.delete", &mut actions);
    assert_eq!(actions, [Action::new("clip.delete", json!({ "slots": slots }))]);
    assert!(app.view.picked_slots().is_empty(), "the slots let go once their clips are deleted");
}

/// The status line names a track by its name, not its id (an imported track's id is a large
/// number), and says how many slots a copy took.
#[test]
fn the_status_line_names_tracks_and_counts_copied_slots() {
    let name =
        |id: &serde_json::Value| if id == &json!(131109) { "drumclone".to_string() } else { format!("track {id}") };
    let launched = actions::describe(&Action::new("clip.launch", json!({ "track": 131109, "scene": 2 })), &name);
    assert_eq!(launched.as_deref(), Some("Launched scene 3 on drumclone"));
    let pasted = actions::describe(&Action::new("clip.paste", json!({ "track": 131109, "scene": 0 })), &name);
    assert_eq!(pasted.as_deref(), Some("Pasted into scene 1 on drumclone"));
    let slots = json!([{ "track": 1, "scene": 0 }, { "track": 1, "scene": 1 }, { "track": 1, "scene": 2 }]);
    let copied = actions::describe(&Action::new("clip.copy", json!({ "slots": slots })), &name);
    assert_eq!(copied.as_deref(), Some("Copied 3 slots"));
    let deleted = actions::describe(&Action::new("clip.delete", json!({ "slots": slots })), &name);
    assert_eq!(deleted.as_deref(), Some("Deleted the clips of 3 slots"));
    let one = actions::describe(&Action::new("clip.copy", json!({ "track": 1, "scene": 0 })), &name);
    assert_eq!(one.as_deref(), Some("Copied the clip"));
}

/// A shortcut pressed in a plug-in's editor window comes into the frame as the key it is, with
/// its modifiers (Ctrl as the command key), so the key map runs it; a name the key map does not
/// know is passed over.
#[test]
fn a_shortcut_from_an_editor_window_is_pressed_in_the_window() {
    use suhina_plugins::protocol::ShortcutPress;
    let press =
        |key: &str, ctrl: bool, shift: bool| ShortcutPress { key: key.into(), ctrl, shift, alt: false, repeat: false };
    let mut pending = Some(vec![press("S", true, false), press("Z", true, true), press("NoSuchKey", true, false)]);
    let mut harness = egui_kittest::Harness::builder().build_ui_state(
        move |ui, seen: &mut Vec<&'static str>| {
            if let Some(presses) = pending.take() {
                editor_shortcuts(ui.ctx(), presses);
            }
            let ctrl_s = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);
            let redo = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z);
            if ui.input_mut(|i| i.consume_shortcut(&redo)) {
                seen.push("Ctrl+Shift+Z");
            }
            if ui.input_mut(|i| i.consume_shortcut(&ctrl_s)) {
                seen.push("Ctrl+S");
            }
        },
        Vec::new(),
    );
    harness.run();
    assert_eq!(harness.state(), &["Ctrl+Shift+Z", "Ctrl+S"]);
}

/// The plug-ins' own windows take the theme's colors (their title bar's background as the
/// application bar's, its words, its line, the button's accent) and the setting, and the button on one of their panels sets the
/// setting, which goes back to every window.
#[test]
fn plug_in_windows_follow_the_theme_and_their_button_sets_the_setting() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let rgb = |name: &str| {
        let [r, g, b, _] = crate::kit::theme::studio(name).to_srgba_unmultiplied();
        [r, g, b]
    };
    let look = harness.state().window_look_sent.expect("the hosts were given a look");
    assert_eq!(look.accent, rgb("accent"));
    assert_eq!(look.panel, rgb("window-background"), "as the application bar");
    assert_eq!(look.border, rgb("border"));
    assert_eq!(look.text, rgb("text-primary"));
    assert!(look.shortcuts, "on by default");
    // The panel's button, as a host reports it.
    harness.state_mut().follow_plugin_windows(Some(false));
    harness.run();
    assert!(!harness.state().settings.plugin_window_shortcuts, "the setting follows the button");
    assert_eq!(harness.state().window_look_sent.map(|l| l.shortcuts), Some(false), "and goes back to the windows");
}

/// The plug-ins' own windows pass on the shortcuts that act on the project or the window as a
/// whole (save, undo, record, the view's Tab), and keep with the plug-in those that act on what is
/// selected behind it: Ctrl+R renames, F2 colors, Ctrl+C copies. A key moved in the key map
/// follows.
#[test]
fn plug_in_windows_pass_on_only_the_window_wide_shortcuts() {
    use suhina_plugins::protocol::KeyChord;
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let chord = |key: &str, ctrl: bool, shift: bool| KeyChord { key: key.into(), ctrl, shift, alt: false };
    let keys = harness.state().editor_keys_sent.clone().expect("the hosts were given the keys");
    for passed in
        [chord("S", true, false), chord("Z", true, false), chord("F9", false, false), chord("Tab", false, false)]
    {
        assert!(keys.contains(&passed), "{passed:?} goes to the app");
    }
    for kept in [chord("R", true, false), chord("F2", false, false), chord("C", true, false), chord("D", true, false)] {
        assert!(!keys.contains(&kept), "{kept:?} stays with the plug-in");
    }
    let mut keymap = harness.state().keymap.clone();
    keymap.set("file.save", vec![crate::settings::keymap::Shortcut::parse("Ctrl+Shift+W").expect("a key")]);
    harness.state_mut().set_keymap(keymap);
    harness.run();
    let keys = harness.state().editor_keys_sent.clone().expect("given again");
    assert!(keys.contains(&chord("W", true, true)), "the moved key goes");
    assert!(!keys.contains(&chord("S", true, false)), "the old one stays with the plug-in");
}

/// Where the pick goes once devices leave a chain: to the first shown device after them, or the
/// last shown one before when they were the last, by where it is after the removal; never the
/// clip host, which its chain does not show; nowhere when none is left.
#[test]
fn the_pick_goes_beside_the_removed_devices() {
    use super::plugin_host::beside_removed;
    let four = [false; 4];
    assert_eq!(beside_removed(&four, &[3]), Some(2), "the last: the one before");
    assert_eq!(beside_removed(&four, &[1]), Some(1), "one inside: the next, now in its place");
    assert_eq!(beside_removed(&four, &[1, 2]), Some(1), "a run: the one after it");
    assert_eq!(beside_removed(&four, &[2, 3]), Some(1), "the last ones: the one before them");
    assert_eq!(beside_removed(&four, &[0, 1, 2, 3]), None, "none left");
    // The clip host first in the chain, never picked.
    let hosted = [true, false, false];
    assert_eq!(beside_removed(&hosted, &[2]), Some(1));
    assert_eq!(beside_removed(&[true, false], &[1]), None, "only the host left");
}

/// A project opened while the Configure dialog is open closes it: its track and device places
/// name a device in the project being left, not one in the project that took its place.
#[test]
fn opening_a_project_closes_the_configure_dialog() {
    use crate::detail::detail_view::{self, Detail, build};
    use suhina_engine::model::{Device, DeviceKind};

    let mut project = crate::demo::demo_project();
    project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let project = app.session().unwrap().project();
    let Detail::Devices(chain) = build(project, Some(TrackId(1)), None) else { panic!() };
    let device = chain.devices[0].clone();
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    detail_view::open_configure(&harness.ctx, TrackId(1), device.at.clone(), device.id);
    harness.state_mut().plugin_configure = Some((TrackId(1), device));
    harness.state_mut().plugin_configure_project = harness.state().projects.active();
    harness.state_mut().open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab);
    harness.run();
    assert!(harness.state().plugin_configure.is_none(), "the dialog is gone with the project it was opened in");
    assert_eq!(detail_view::configured(&harness.ctx), None, "and its target is cleared");
}

/// A key mapped to a slot launches nothing while the Configure dialog is open.
#[test]
fn configure_holds_a_mapped_launch_key() {
    use crate::detail::detail_view::{Detail, build};
    use egui::{Event, Key, Modifiers, RawInput};
    use suhina_engine::model::{ControllerMapping, Device, DeviceKind, MappingSource, MappingTarget};

    let mut project = crate::demo::demo_project();
    project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    project.controller_mappings.push(ControllerMapping {
        source: MappingSource::key("Q").unwrap(),
        target: MappingTarget::Slot { track: TrackId(1), scene: 0 },
    });
    let press = || RawInput {
        events: vec![Event::Key {
            key: Key::Q,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut plain = App::new();
    plain.set_session(Session::new(project.clone()), &[]);
    let mut actions = Vec::new();
    let mut output = egui::Context::default().run_ui(press(), |ui| plain.launch_keys(ui, &mut actions));
    output.textures_delta.clear();
    assert!(actions.iter().any(|action| action.id == "clip.launch"), "the mapping launches the slot: {actions:?}");

    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    let device = chain.devices[0].clone();
    let mut held = App::new();
    held.set_session(Session::new(project), &[]);
    held.plugin_configure = Some((TrackId(1), device));
    let mut actions = Vec::new();
    let mut output = egui::Context::default().run_ui(press(), |ui| held.launch_keys(ui, &mut actions));
    output.textures_delta.clear();
    assert!(actions.is_empty(), "the dialog holds the key: {actions:?}");
}

/// The demo with a device on Bass, its whole window drawn.
fn freeze_window() -> egui_kittest::Harness<'static, App> {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.run(&Action::new("device.add", json!({"track": "Bass", "id": "utility"})));
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness
}

fn is_frozen(app: &App, name: &str) -> bool {
    app.session().is_some_and(|s| s.project().tracks.iter().any(|t| t.name == name && t.frozen))
}

#[test]
fn a_tracks_menu_freezes_it_and_its_header_says_so() {
    use egui_kittest::kittest::Queryable;
    for view in ["Arrangement view", "Launcher view"] {
        let mut harness = freeze_window();
        harness.get_by_label(view).click();
        harness.run();
        assert!(harness.query_by_label_contains("Bass: Waiting to freeze").is_none());
        harness.get_by_label("Track Bass").click_secondary();
        harness.run();
        harness.get_by_label("Freeze").click();
        harness.run();
        assert!(is_frozen(harness.state(), "Bass"), "{view}");
        // No audio output renders it here.
        harness.get_by_label_contains("Bass: Waiting to freeze");
        harness.get_by_label("Track Bass").click_secondary();
        harness.run();
        harness.get_by_label("Unfreeze").click();
        harness.run();
        assert!(!is_frozen(harness.state(), "Bass"), "{view}");
        assert!(harness.query_by_label_contains("Bass: Waiting to freeze").is_none());
    }
}

#[test]
fn freeze_in_the_menu_takes_every_selected_track() {
    use egui_kittest::kittest::Queryable;
    let mut harness = freeze_window();
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let ids = ["Drums", "Bass"]
        .map(|name| harness.state().session().unwrap().project().tracks.iter().find(|t| t.name == name).unwrap().id);
    harness.state_mut().select_tracks(ids.to_vec());
    harness.run();
    harness.get_by_label("Track Bass").click_secondary();
    harness.run();
    harness.get_by_label("Freeze selected tracks").click();
    harness.run();
    assert!(is_frozen(harness.state(), "Drums") && is_frozen(harness.state(), "Bass"));
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    assert!(!is_frozen(harness.state(), "Drums") && !is_frozen(harness.state(), "Bass"), "one undo step");
}

#[test]
fn an_edit_of_a_frozen_track_asks_to_unfreeze_it() {
    use egui_kittest::kittest::Queryable;
    let mut harness = freeze_window();
    harness.state_mut().run(&Action::new("track.freeze", json!({"track": "Bass"})));
    let before = harness.state().session().unwrap().project().clone();
    let devices = |app: &App| {
        let project = app.session().unwrap().project();
        let track = project.tracks.iter().find(|t| t.name == "Bass").unwrap().id;
        project.channel_of_track(track).unwrap().devices.len()
    };
    let count = devices(harness.state());
    let add = Action::new("device.add", json!({"track": "Bass", "id": "utility"}));

    harness.state_mut().run(&add);
    harness.run();
    harness.get_by_label("Keep the track frozen").click();
    harness.run();
    assert!(harness.state().unfreeze.is_none());
    assert_eq!(harness.state().session().unwrap().project(), &before);

    harness.state_mut().run(&add);
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().unfreeze.is_none(), "Escape cancels");
    assert_eq!(harness.state().session().unwrap().project(), &before);

    harness.state_mut().run(&add);
    harness.run();
    harness.get_by_label("Unfreeze the track").click();
    harness.run();
    assert!(!is_frozen(harness.state(), "Bass"));
    assert_eq!(devices(harness.state()), count + 1, "the edit is made once it is unfrozen");

    // A drag's value is not set on its own afterwards.
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    let mut live = harness.state().session().unwrap().project().clone();
    live.tracks.iter_mut().for_each(|t| t.frozen = false);
    harness.state_mut().run(&Action::new("track.freeze", json!({"track": "Bass"})));
    let drag = json!({"track": "Bass", "device": count - 1, "param": "gain", "value": -9.0, "gesture": "drag"});
    harness.state_mut().run(&Action::new("device.setParam", drag));
    harness.run();
    harness.get_by_label("Unfreeze the track").click();
    harness.run();
    assert_eq!(harness.state().session().unwrap().project(), &live);
}

/// The files over a limit that a drag or a typed number only passes must not be deleted.
#[test]
fn a_custom_space_for_frozen_tracks_counts_once_it_is_settled() {
    use egui_kittest::kittest::Queryable;
    const GB: u64 = 1_000_000_000;
    let mut harness = freeze_window();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    harness.run_steps(8);
    harness.get_by_label("Settings page: Projects and backups").click();
    harness.run_steps(8);
    assert!(harness.query_by_label("Custom space").is_none());
    harness.get_by_label("Space for frozen tracks: Custom").scroll_to_me();
    harness.run_steps(8);
    harness.get_by_label("Space for frozen tracks: Custom").click();
    harness.run_steps(8);
    let limit = |h: &egui_kittest::Harness<'static, App>| h.state().projects.freeze_limit();
    assert_eq!(limit(&harness), Some(20 * GB));

    harness.get_by_label("Custom space").scroll_to_me();
    harness.run_steps(8);
    let at = harness.get_by_label("Custom space").rect().center();
    harness.hover_at(at);
    harness.step();
    harness.drag_at(at);
    harness.step();
    for x in [-5.0, -10.0, -15.0] {
        harness.hover_at(at + Vec2::new(x, 0.0));
        harness.step();
    }
    let dragged = harness.state().settings().freeze_space_custom;
    assert!(dragged < 20, "{dragged}");
    assert_eq!(limit(&harness), Some(20 * GB), "still dragged");
    harness.drop_at(at + Vec2::new(-15.0, 0.0));
    harness.run_steps(8);
    let dragged = harness.state().settings().freeze_space_custom;
    assert_eq!(limit(&harness), Some(u64::from(dragged) * GB));

    harness.get_by_label("Custom space").click();
    harness.run_steps(8);
    for digit in ["5", "0"] {
        harness.event(egui::Event::Text(digit.to_owned()));
        harness.run_steps(2);
        assert_eq!(limit(&harness), Some(u64::from(dragged) * GB), "still typed");
    }
    harness.key_press(egui::Key::Enter);
    harness.run_steps(8);
    assert_eq!(harness.state().settings().freeze_space_custom, 50);
    assert_eq!(limit(&harness), Some(50 * GB));
}

#[test]
fn a_frozen_tracks_devices_are_covered_until_it_is_unfrozen() {
    use egui_kittest::kittest::Queryable;
    let mut harness = freeze_window();
    let bass = harness.state().session().unwrap().project().tracks.iter().find(|t| t.name == "Bass").unwrap().id;
    harness.state_mut().run(&Action::new("track.freeze", json!({"track": "Bass"})));
    harness.state_mut().show_devices_of(bass);
    harness.run();
    let before = harness.state().session().unwrap().project().clone();
    let cover = harness.get_by_label("Bass is frozen").rect();
    // Anywhere on the panels: the cover takes the click, and nothing is asked.
    for x in (0..40).map(|i| cover.left() + 6.0 + i as f32 * 12.0).filter(|x| *x < cover.center().x - 60.0) {
        let at = egui::Pos2::new(x, cover.top() + 12.0);
        harness.hover_at(at);
        harness.step();
        harness.drag_at(at);
        harness.step();
        harness.drop_at(at);
        harness.run();
    }
    assert_eq!(harness.state().session().unwrap().project(), &before);
    assert!(harness.state().unfreeze.is_none());
    harness.get_by_label("Unfreeze Bass").click();
    harness.run();
    assert!(!is_frozen(harness.state(), "Bass"));
    assert!(harness.query_by_label("Bass is frozen").is_none());
}

#[test]
fn picking_a_dsp_adds_a_faust_device_to_the_selected_track() {
    let dir = std::env::temp_dir().join(format!("suhina-test-{}-faust-pick", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("gain.dsp");
    std::fs::write(&path, "process = _ * 0.5;\n").unwrap();
    let session = Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "A").build_without_ids());
    let mut app = App::new();
    app.set_session(session, &[]);
    app.select_tracks(vec![TrackId(1)]);
    app.set_picked(PickField::FaustFile, path.clone());
    assert!(matches!(
        app.session().unwrap().project().channels[0].devices[0].kind,
        suhina_engine::model::DeviceKind::Faust { .. }
    ));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_faust_source_editor_opens_a_devices_source() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-editor", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("gain.dsp");
    std::fs::write(&path, "process = _ * 0.5;\n").unwrap();
    let mut session = Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "A").build_without_ids());
    session.execute("device.addFaust", &json!({ "track": 1, "path": path })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    app.run(&Action::new("ui.editFaustSource", json!({ "track": 1, "device": 0 })));
    let editor = app.source_editor.as_ref().expect("the editor opened");
    assert_eq!(editor.text, "process = _ * 0.5;\n");
    assert_eq!(editor.original, editor.text);
    assert_eq!(editor.name, "gain");
    assert_eq!(Some(editor.project), app.projects.active());
    assert_eq!(
        editor.id,
        app.session().unwrap().project().channels[0].devices[0].id.0,
        "the editor holds the device it read"
    );
    assert!(app.dialog_holds_actions(), "the source editor holds the keymap's actions");
    let project = editor.project;
    app.projects.close(project).unwrap();
    app.follow_active(&egui::Context::default());
    assert!(app.source_editor.is_none(), "the editor goes with its project");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn the_clip_editor_and_move_prompt_follow_the_assigned_hosts() {
    use suhina_engine::model::*;
    let track = TrackId(1);
    let mut project = suhina_test_support::ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio_track(2, "Lead")
        .audio(1, "Take", 12.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .clip(1, Clip::new(ContentId(1), 4.0, 4.0))
        .clip(1, Clip::new(ContentId(1), 8.0, 4.0))
        .build();
    for name in ["Tune", "Pitch"] {
        let mut host = Device::new(name, DeviceKind::Vst3 { id: name.into() });
        host.clip_host = true;
        project.channels[0].devices.push(host);
    }
    project.assign_ids().unwrap();
    let devices = &project.channels[0].devices;
    let clips = &mut project.arrangement.lanes[0].clips;
    clips[0].ara = Some(devices[0].id);
    clips[1].ara = Some(devices[1].id);
    let (a, b, dry) = (clips[0].id, clips[1].id, clips[2].id);
    let session = Session::new(project.clone());
    let editor = |reports: &[(usize, bool)]| detail_area::ara_editor(&session, track, b, reports.iter().copied());
    assert_eq!(editor(&[(0, true)]), None, "wait for Pitch");
    for reports in [[(0, true), (1, false)], [(1, false), (0, true)]] {
        assert_eq!(editor(&reports), Some((track, b, 1, false)));
    }
    project.arrangement.lanes[0].clips[1].ara = Some(project.channels[0].devices[0].id);
    let changed = Session::new(project);
    assert_eq!(
        detail_area::ara_editor(&changed, track, b, [(1, false), (0, true)].into_iter()),
        Some((track, b, 0, true))
    );

    let mut app = App::new();
    app.set_session(session, &[]);
    let ask = |id: ClipId| app.ara_clips_leaving(&Action::new("clip.move", json!({"clip": id.0, "toTrack": 2})));
    assert_eq!(ask(b).as_deref(), Some("Pitch"));
    assert_eq!(ask(dry), None);
    let mixed =
        Action::new("clip.moveMany", json!({"clips": [{"clip": a.0}, {"clip": dry.0}, {"clip": b.0}], "toTrack": 2}));
    assert_eq!(app.ara_clips_leaving(&mixed).as_deref(), Some("Tune, Pitch"));
}

/// Editor bookkeeping keeps the device id where a host may move in the chain: the stage stays
/// on its plug-in when an earlier host is removed, and its current index resolves from the id.
#[test]
fn ara_editor_bookkeeping_keeps_the_device_id_when_a_host_moves() {
    use suhina_engine::model::*;
    let mut project = suhina_test_support::ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let channel = project.tracks[0].channel.unwrap();
    for name in ["Tune", "Pitch"] {
        let mut host = Device::new(name, DeviceKind::Vst3 { id: name.into() });
        host.clip_host = true;
        project.channels.iter_mut().find(|c| c.id == channel).unwrap().devices.push(host);
    }
    project.assign_ids().unwrap();
    let pitch = project.channels.iter().find(|c| c.id == channel).unwrap().devices[1].id;
    let clip = project.arrangement.lanes[0].clips[0].id;
    project.arrangement.lanes[0].clips[0].ara = Some(pitch);
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let project_id = app.projects.active().unwrap();
    app.focus_ara_stage(TrackId(1), clip, 1);
    assert_eq!(app.ara_stage, Some((project_id, TrackId(1), clip, pitch)));
    app.projects.session_mut(None).unwrap().execute("device.remove", &json!({"track": 1, "device": 0})).unwrap();
    let session = app.session().unwrap();
    assert_eq!(detail_area::device_index_of(session, TrackId(1), pitch), Some(0));
    assert_eq!(detail_area::device_id_at(session, TrackId(1), 0), Some(pitch));
    assert_eq!(app.ara_stage, Some((project_id, TrackId(1), clip, pitch)), "the stage follows the stable id");
}

/// An audio clip's menu keys its ARA editor by its spec, even when the device has been renamed:
/// the timeline carries both the shown device name and the assigned plug-in's spec.
#[test]
fn a_clip_carries_its_assigned_ara_spec_beside_a_renamed_host_name() {
    use suhina_engine::model::*;
    use suhina_plugins::scan::{Catalog, PluginInfo};
    let mut project = suhina_test_support::ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let channel = project.tracks[0].channel.unwrap();
    let mut host = Device::new("My Tune", DeviceKind::Vst3 { id: "00112233445566778899AABBCCDDEEFF".into() });
    host.clip_host = true;
    project.channels.iter_mut().find(|c| c.id == channel).unwrap().devices.push(host);
    project.assign_ids().unwrap();
    let host = project.channels.iter().find(|c| c.id == channel).unwrap().devices[0].id;
    let clip = project.arrangement.lanes[0].clips[0].id;
    project.arrangement.lanes[0].clips[0].ara = Some(host);
    let info = PluginInfo {
        path: std::path::PathBuf::from("Tune.vst3"),
        id: "00112233445566778899AABBCCDDEEFF".into(),
        name: "Tune".into(),
        vendor: "Vendor".into(),
        version: "1".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: true,
    };
    let mut catalog = Catalog::new();
    catalog.insert(info.path.clone(), vec![info.clone()]);
    let dir = std::env::temp_dir().join(format!("suhina-ui-ara-spec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("plugin-catalog.json"), catalog.to_json()).unwrap();
    let library = suhina_plugins::library::Library::new(Some(settings), std::path::PathBuf::from("no-such-host"));
    let mut app = App::with_library(library);
    app.set_session(Session::new(project), &[]);
    app.shown = View::Arrangement;
    app.detail_open = true;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let lane = harness.state().timeline.as_ref().unwrap().2.lanes.iter().find(|l| l.track == TrackId(1)).unwrap();
    let shown = lane.clips.iter().find(|c| c.id == clip).unwrap();
    assert_eq!(shown.ara.as_deref(), Some("My Tune"));
    assert_eq!(shown.ara_spec.as_deref(), Some(info.spec().as_str()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_sample_dropped_on_a_drum_kit_pad_fills_its_sampler() {
    use crate::interaction::drop::DropTarget;
    let track_id = |session: &suhina_session::Session| {
        session.project().tracks.iter().find(|t| t.content.notes && t.channel.is_some()).map(|t| t.id).unwrap()
    };
    let mut session = suhina_session::Session::new(suhina_session::blank_project());
    let track = track_id(&session);
    session.execute("device.addDrumKit", &json!({"track": track.0})).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let sample = drop::system_file(Path::new("/samples/kick.wav")).unwrap();
    let target = DropTarget::Pad { track, device: 0, pad: 1 };
    let plan = app.plan_drop(std::slice::from_ref(&sample), target.clone(), false).unwrap();
    assert_eq!(plan.commands.len(), 1, "one command, one undo step");
    assert_eq!(plan.commands[0].0, "pad.loadSample");
    assert_eq!(plan.commands[0].1["device"], 0);
    assert_eq!(plan.commands[0].1["pad"], 1);
    assert_eq!(plan.label, "Load a sample on Pad 2");

    // An empty pad takes the sample in the same command: it gets its Sampler there.
    app.projects
        .session_mut(None)
        .unwrap()
        .execute("device.remove", &json!({"track": track.0, "device": "0/1/0"}))
        .unwrap();
    let plan = app.plan_drop(std::slice::from_ref(&sample), target.clone(), false).unwrap();
    assert_eq!(plan.commands.len(), 1, "an empty pad is one undo step too");
    assert_eq!(plan.commands[0].0, "pad.loadSample");
    assert_eq!(plan.commands[0].1["pad"], 1);

    // A pad holding another instrument is left alone.
    app.projects
        .session_mut(None)
        .unwrap()
        .execute("device.add", &json!({"track": track.0, "position": "0/1/0", "id": "fm-synth"}))
        .unwrap();
    assert!(app.plan_drop(std::slice::from_ref(&sample), target, false).is_none());
}

#[test]
fn several_samples_dragged_from_the_map_fill_the_pads_from_the_one_they_land_on() {
    use crate::interaction::drop::DropTarget;
    let mut session = suhina_session::Session::new(suhina_session::blank_project());
    let track = session.project().tracks.iter().find(|t| t.content.notes && t.channel.is_some()).map(|t| t.id).unwrap();
    session.execute("device.addDrumKit", &json!({"track": track.0})).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let items: Vec<_> = ["kick", "snare", "hat"]
        .iter()
        .map(|name| drop::system_file(Path::new(&format!("/samples/{name}.wav"))).unwrap())
        .collect();
    let plan = app.plan_drop(&items, DropTarget::Pad { track, device: 0, pad: 1 }, false).unwrap();
    let loads: Vec<_> = plan.commands.iter().filter(|(id, _)| *id == "pad.loadSample").collect();
    assert_eq!(loads.len(), 3);
    assert_eq!(loads[0].1["pad"], 1);
    assert_eq!(loads[1].1["pad"], 2);
    assert_eq!(loads[2].1["pad"], 3);
    assert_eq!(plan.samples, ["/samples/kick.wav", "/samples/snare.wav", "/samples/hat.wav"].map(PathBuf::from));
    assert_eq!(plan.label, "Load 3 samples on pads 2–4");
}

#[test]
fn a_pad_accepts_instrument_and_effect_drops_with_labels_refusals_and_undo() {
    use crate::interaction::drop::{BrowserItem, DropTarget, ItemKind};
    let mut session =
        Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    let group = session.project().channels[0].devices[0].as_group().unwrap().clone();
    let sibling = group.branches[36].devices[0].id;
    let mut app = App::new();
    app.set_session(session, &[]);
    let instrument = BrowserItem {
        key: "device:fm-synth".into(),
        name: "FM Synth".into(),
        kind: ItemKind::Instrument,
        plugin: false,
    };
    let delay = BrowserItem { key: "device:delay".into(), name: "Delay".into(), kind: ItemKind::Effect, plugin: false };
    let target = DropTarget::Pad { track: TrackId(1), device: 0, pad: 37 };
    // The drag probe resolves a device over a recorded pad to the pad itself, not the track.
    app.pad_drops = vec![crate::detail::device_canvas::PadTarget {
        rect: Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0)),
        track: TrackId(1),
        device: 0,
        pad: 37,
    }];
    assert_eq!(app.drop_target(std::slice::from_ref(&instrument), Some(Pos2::new(10.0, 10.0))), Some(target.clone()));
    assert_eq!(app.drop_target(std::slice::from_ref(&delay), Some(Pos2::new(10.0, 10.0))), Some(target.clone()));
    // A later bank's untouched pad: an instrument replaces its silent Sampler, keeping the key.
    let plan = app.plan_drop(std::slice::from_ref(&instrument), target.clone(), false).unwrap();
    assert_eq!(plan.label, "Replace Sampler on Pad 38 with FM Synth");
    assert_eq!(plan.commands[0].0, "device.add");
    assert_eq!(plan.commands[0].1["position"], "0/37/0");
    app.drop_items(std::slice::from_ref(&instrument), target.clone(), false);
    let group = app.session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert_eq!(group.branches[37].devices.len(), 1);
    assert_eq!(group.branches[37].devices[0].name, "FM Synth");
    assert_eq!(group.branches[37].key_low, 37, "the pad's trigger key is unchanged");
    assert_eq!(group.branches[36].devices[0].id, sibling, "sibling pads are untouched");
    // An effect appends after the instrument without changing the note or sibling pads.
    let plan = app.plan_drop(std::slice::from_ref(&delay), target.clone(), false).unwrap();
    assert_eq!(plan.label, "Add Delay to Pad 38");
    assert_eq!(plan.commands[0].1["position"], "0/37/1");
    app.drop_items(std::slice::from_ref(&delay), target.clone(), false);
    let group = app.session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert_eq!(group.branches[37].devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["FM Synth", "Delay"]);
    assert_eq!(group.branches[37].key_low, 37);
    // A configured pad refuses a replacing instrument, and the label says why.
    assert!(app.plan_drop(std::slice::from_ref(&instrument), target.clone(), false).is_none());
    assert_eq!(
        app.drop_refusal_label(std::slice::from_ref(&instrument), &target).as_deref(),
        Some("Pad 38 has a configured chain; clear it first")
    );
    // One undo takes the effect drop back; the configured instrument stays.
    app.run(&Action::new("edit.undo", json!({})));
    let group = app.session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert_eq!(group.branches[37].devices.len(), 1);
    // The instrument drop itself is one undo step back to the untouched kit.
    app.run(&Action::new("edit.undo", json!({})));
    let group = app.session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert_eq!(group.branches[37].devices[0].name, "Sampler");
    // An empty pad takes an instrument at its first place; an effect needs an instrument first.
    app.projects.session_mut(None).unwrap().execute("pad.clear", &json!({"track":1,"device":0,"pad":38})).unwrap();
    let target = DropTarget::Pad { track: TrackId(1), device: 0, pad: 38 };
    assert_eq!(
        app.drop_refusal_label(std::slice::from_ref(&delay), &target).as_deref(),
        Some("Add an instrument to Pad 39 before an effect")
    );
    let plan = app.plan_drop(std::slice::from_ref(&instrument), target.clone(), false).unwrap();
    assert_eq!(plan.label, "Insert FM Synth on Pad 39");
    app.drop_items(std::slice::from_ref(&instrument), target.clone(), false);
    let group = app.session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert_eq!(group.branches[38].devices[0].name, "FM Synth");
    assert_eq!(group.branches[38].key_low, 38);
    // An invalid or stale command target leaves the project unchanged.
    let before = app.session().unwrap().project().clone();
    let stale = ("device.add", json!({"track":1,"id":"fm-synth","position":"0/38/0"}));
    assert!(app.projects.session_mut(None).unwrap().execute(stale.0, &stale.1).is_err());
    assert_eq!(app.session().unwrap().project(), &before);
}

#[test]
fn a_multi_item_pad_drop_names_samples() {
    use crate::interaction::drop::{BrowserItem, DropTarget, ItemKind};
    let app = App::new();
    let target = DropTarget::Pad { track: TrackId(1), device: 0, pad: 37 };
    let sample =
        |name: &str| BrowserItem { key: name.into(), name: name.into(), kind: ItemKind::Sample, plugin: false };
    let instrument = BrowserItem {
        key: "device:fm-synth".into(),
        name: "FM Synth".into(),
        kind: ItemKind::Instrument,
        plugin: false,
    };
    assert_eq!(
        app.drop_refusal_label(&[sample("a.wav"), sample("b.wav")], &target).as_deref(),
        Some("Drop one sample on Pad 38")
    );
    assert_eq!(
        app.drop_refusal_label(&[sample("a.wav"), instrument], &target).as_deref(),
        Some("Drop one item on Pad 38")
    );
}

#[test]
fn a_midi_effect_drop_on_a_pad_goes_before_its_instrument() {
    use crate::interaction::drop::{BrowserItem, DropTarget, ItemKind};
    let mut session =
        Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let pitch =
        BrowserItem { key: "device:pitch".into(), name: "Pitch".into(), kind: ItemKind::MidiEffect, plugin: false };
    let target = DropTarget::Pad { track: TrackId(1), device: 0, pad: 37 };
    let plan = app.plan_drop(std::slice::from_ref(&pitch), target.clone(), false).unwrap();
    assert_eq!(plan.label, "Add Pitch to Pad 38");
    assert_eq!(plan.commands[0].0, "device.add");
    assert_eq!(plan.commands[0].1["id"], "pitch");
    assert_eq!(plan.commands[0].1["position"], "0/37/0");
    app.drop_items(std::slice::from_ref(&pitch), target.clone(), false);
    let group = app.session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert_eq!(group.branches[37].devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["Pitch", "Sampler"]);
    // A second MIDI effect goes after the first, still before the instrument.
    let plan = app.plan_drop(std::slice::from_ref(&pitch), target.clone(), false).unwrap();
    assert_eq!(plan.commands[0].1["position"], "0/37/1");
    // An empty pad needs an instrument first, and says so.
    app.projects.session_mut(None).unwrap().execute("pad.clear", &json!({"track":1,"device":0,"pad":38})).unwrap();
    let empty = DropTarget::Pad { track: TrackId(1), device: 0, pad: 38 };
    assert!(app.plan_drop(std::slice::from_ref(&pitch), empty.clone(), false).is_none());
    assert_eq!(
        app.drop_refusal_label(std::slice::from_ref(&pitch), &empty).as_deref(),
        Some("Add an instrument to Pad 39 before a MIDI effect")
    );
}

#[test]
fn preset_voices_files_and_sdk_instruments_drop_on_pad_targets() {
    use crate::interaction::drop::{BrowserItem, DropTarget, ItemKind};
    let dir = std::env::temp_dir().join(format!("suhina-ui-pad-roles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fm_path = dir.join("Bass.fm-synth.preset.suhina");
    std::fs::write(&fm_path, suhina_device_registry::write_preset_file("fm-synth", "Bass", None, &[]).unwrap())
        .unwrap();
    let fx_path = dir.join("Half.utility.preset.suhina");
    std::fs::write(&fx_path, suhina_device_registry::write_preset_file("utility", "Half", None, &[]).unwrap()).unwrap();
    let sd_path = dir.join("inst.sd");
    let mut graph =
        suhina_device_sdk::DeviceGraph::new("test.pad-inst", "Pad Inst", suhina_device_sdk::DeviceRole::Instrument);
    graph.nodes = vec![
        suhina_device_sdk::Node::new("in", suhina_device_sdk::NodeKind::MidiGate),
        suhina_device_sdk::Node::audio_output("out"),
    ];
    graph.connections = vec![suhina_device_sdk::Connection::new("in", "out")];
    graph.write_file(&sd_path).unwrap();
    let dsp_path = dir.join("inst.dsp");
    std::fs::write(&dsp_path, "declare role \"instrument\";\ngate = button(\"gate\");\nprocess = gate * 0.5;\n")
        .unwrap();
    let voice_path = dir.join("bank.syx");
    std::fs::write(&voice_path, b"").unwrap();

    let mut session =
        Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let target = DropTarget::Pad { track: TrackId(1), device: 0, pad: 0 };
    let fm =
        BrowserItem { key: fm_path.display().to_string(), name: "Bass".into(), kind: ItemKind::Preset, plugin: false };
    let plan = app.plan_drop(std::slice::from_ref(&fm), target.clone(), false).unwrap();
    assert_eq!(plan.label, "Replace Sampler on Pad 1 with Bass");
    assert_eq!(plan.commands[0].0, "device.add");
    assert_eq!(plan.commands[0].1["preset"], json!(fm_path.display().to_string()));
    assert_eq!(plan.commands[0].1["position"], json!("0/0/0"));

    let voice = BrowserItem {
        key: format!("{}#2", voice_path.display()),
        name: "Voice 2".into(),
        kind: ItemKind::Preset,
        plugin: false,
    };
    let plan = app.plan_drop(&[voice], target.clone(), false).unwrap();
    assert_eq!(plan.label, "Replace Sampler on Pad 1 with Voice 2");
    assert_eq!(plan.commands[0].0, "device.add");
    assert_eq!(plan.commands[0].1["voice"], json!(2));
    assert_eq!(plan.commands[0].1["position"], json!("0/0/0"));

    let fx =
        BrowserItem { key: fx_path.display().to_string(), name: "Half".into(), kind: ItemKind::Preset, plugin: false };
    let plan = app.plan_drop(&[fx], target.clone(), false).unwrap();
    assert_eq!(plan.label, "Add Half to Pad 1");
    assert_eq!(plan.commands[0].1["position"], json!("0/0/1"));

    for (pad, path, name, role, id) in [
        (1, &sd_path, "Pad Inst", ItemKind::AudioEffect, "device.addSd"),
        (2, &dsp_path, "inst", ItemKind::AudioEffect, "device.addFaust"),
    ] {
        app.projects
            .session_mut(None)
            .unwrap()
            .execute("pad.clear", &json!({ "track": 1, "device": 0, "pad": pad }))
            .unwrap();
        let item = BrowserItem { key: path.display().to_string(), name: name.into(), kind: role, plugin: false };
        let plan = app
            .plan_drop(std::slice::from_ref(&item), DropTarget::Pad { track: TrackId(1), device: 0, pad }, false)
            .unwrap();
        assert_eq!(plan.label, format!("Insert {name} on Pad {}", pad + 1));
        assert_eq!(plan.commands[0].0, id);
        assert_eq!(plan.commands[0].1["position"], json!(format!("0/{pad}/0")));
    }

    // Executing on an untouched pad replaces its silent Sampler with the preset's instrument.
    app.drop_items(std::slice::from_ref(&fm), target, false);
    let group = app.session().unwrap().project().channels[0].devices[0].as_group().unwrap();
    assert_eq!(group.branches[0].devices.len(), 1);
    assert_eq!(group.branches[0].devices[0].name, "Bass");
    assert_eq!(group.branches[0].devices[0].preset_of(), Some("FM Synth"));
    assert_eq!(group.branches[0].key_low, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_kit_panel_mixes_pads_with_sends_and_keeps_selection_in_step() {
    use egui_kittest::kittest::Queryable;
    let mut session =
        Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    // Two populated pads in different banks, with a return and a send.
    session.execute("device.add", &json!({"track":1,"position":"0/0/0","id":"fm-synth"})).unwrap();
    session.execute("device.add", &json!({"track":1,"position":"0/80/0","id":"fm-synth"})).unwrap();
    session.execute("pad.addReturn", &json!({"track":1,"device":0,"name":"Room"})).unwrap();
    session.execute("device.add", &json!({"track":1,"id":"delay","position":"0/128/0"})).unwrap();
    session.execute("pad.setSend", &json!({"track":1,"device":0,"pad":0,"return":0,"amount":0.5})).unwrap();
    session.execute("pad.setSend", &json!({"track":1,"device":0,"pad":127,"return":0,"amount":0.25})).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    app.detail_height = 600.0;
    app.detail_shown = Vec2::new(260.0, 600.0);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    assert!(harness.query_by_label("Pad mixer").is_some());
    assert!(harness.query_by_label("Mix pad 1 Pad 1").is_none(), "the mixer is collapsed by default");
    assert!(harness.query_by_label("Mute return Room").is_none(), "and the returns with it");
    harness.get_by_label("Pad mixer").click();
    harness.run();
    // Returns list their effect; mute and remove are commands.
    harness.get_by_label("Mute return Room").click();
    harness.run();
    assert!(harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().returns[0].mute);
    harness.get_by_label("Unmute return Room").click();
    harness.run();
    // The mixer lists populated pads only (selected pad included), with send rows.
    assert!(harness.query_by_label("Mix pad 1 Pad 1").is_some());
    assert!(harness.query_by_label("Mix pad 81 Pad 81").is_some());
    assert!(harness.query_by_label("Mix pad 2 Pad 2").is_none(), "empty/untouched pads are hidden by default");
    assert!(harness.query_by_label("S1 50%").is_some(), "the selected pad's send slider shows its level");
    // Mute and solo in the mixer run the existing branch commands.
    harness.get_by_label("Mute pad 81").click();
    harness.run();
    assert!(harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().branches[80].mute);
    harness.get_by_label("Solo pad 81").click();
    harness.run();
    assert!(harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().branches[80].solo);
    // Undo takes back the last branch command, one step.
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
    let group = harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert!(!group.branches[80].solo);
    assert!(group.branches[80].mute);
    // Picking pad 81 in the mixer selects its chain and reveals its bank in the grid.
    harness.get_by_label("Mix pad 81 Pad 81").click();
    harness.run();
    let at = detail_view::DeviceAt(vec![0]);
    let mixer_start =
        |ctx: &egui::Context| ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("drum-mixer-scroll", 1, &at))));
    let branch = harness.ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("group-branch", 1, &at))));
    assert_eq!(branch, Some(80));
    let scroll = harness.ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("drum-scroll", 1, &at))));
    assert_eq!(scroll, Some(20), "the grid scrolls to the bank holding Pad 81");
    // Dragging a send in the mixer sets it through pad.setSend as one gesture.
    let send_rect = harness.get_by_label("S1 0%").rect();
    let start = send_rect.center();
    harness.hover_at(start);
    harness.run();
    harness.drag_at(start);
    harness.run();
    harness.hover_at(start + egui::vec2(20.0, 0.0));
    harness.run();
    harness.drop_at(start + egui::vec2(20.0, 0.0));
    harness.run();
    let group = harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert!(group.branches[80].sends[0] > 0.0, "dragging right raises the send: {:?}", group.branches[80].sends);
    // Selecting an empty pad at the top does not switch on Show empty pads; its own strip is
    // still listed because a selected pad is included by default.
    let empty_pad = format!("Pad 82 {}", crate::interaction::key_name::key_name(81));
    harness.get_by_label(&empty_pad).click();
    harness.run();
    assert!(harness.query_by_label("Show empty pads in the mixer").is_some());
    assert!(harness.query_by_label("Mix pad 82 Pad 82").is_some());
    // Show empty pads lists them without renumbering pad addresses: pad 2 is pad index 1.
    harness.get_by_label("Show empty pads in the mixer").click();
    harness.run();
    assert!(harness.query_by_label("Mix pad 2 Pad 2").is_some());
    // The mixer has a bounded viewport: it scrolls to the last pad, which can be picked, muted
    // and sent with the pointer.
    assert!(harness.query_by_label("Mix pad 128 Pad 128").is_none(), "pad 128 is below the viewport");
    let over = harness.get_by_label("Mix pad 2 Pad 2").rect().center();
    harness.hover_at(over);
    harness.run();
    for _ in 0..40 {
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -200.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        });
        harness.step();
    }
    harness.run_steps(2);
    assert!(harness.query_by_label("Mix pad 128 Pad 128").is_some(), "scrolling reaches pad 128");
    let mixer_before = mixer_start(&harness.ctx);
    assert_eq!(mixer_before, Some(124), "the wheel scrolled to the last four strips");
    // Editing a control on the empty slot selects its pad and reveals its bank.
    let send_rect = harness.get_by_label("S1 25%").rect();
    let start = send_rect.center();
    harness.hover_at(start);
    harness.run();
    harness.drag_at(start);
    harness.run();
    harness.hover_at(start + egui::vec2(20.0, 0.0));
    harness.run();
    harness.drop_at(start + egui::vec2(20.0, 0.0));
    harness.run();
    let picked = harness.ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("group-branch", 1, &at))));
    assert_eq!(picked, Some(127));
    let scroll = harness.ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("drum-scroll", 1, &at))));
    assert_eq!(scroll, Some(28), "editing a mixer row reveals its bank");
    assert!(harness.query_by_label("Pad 128 G8").is_some(), "the grid shows bank 8");
    assert_eq!(mixer_start(&harness.ctx), mixer_before, "dragging a mixer control leaves its scroll alone");
    harness.get_by_label("Mute pad 128").click();
    harness.run();
    assert!(harness.query_by_label("Pad 128 G8").is_some(), "the grid stays on bank 8");
    let group = harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert!(group.branches[127].mute);
    assert!(group.branches[127].sends[0] > 0.25, "dragging right raises pad 128's send");
    // Manual mixer scrolling is left alone until the top grid selects a pad; selecting Pad 128
    // again (even though it is already selected) brings its strip back into view.
    let over = harness.get_by_label("Mix pad 128 Pad 128").rect().center();
    harness.hover_at(over);
    harness.run();
    for _ in 0..40 {
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, 200.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        });
        harness.step();
    }
    harness.run_steps(2);
    assert_eq!(mixer_start(&harness.ctx), Some(0), "manual scrolling moves the mixer off the selected pad");
    harness.run();
    assert_eq!(mixer_start(&harness.ctx), Some(0), "an unchanged selection does not pull the mixer back");
    harness.get_by_label("Pad 128 G8").click();
    harness.run();
    assert_eq!(mixer_start(&harness.ctx), Some(124), "selecting a top pad reveals its mixer strip");
    assert!(harness.query_by_label("Mix pad 128 Pad 128").is_some());
    // Selecting a different pad in another bank moves the mixer to that strip instead.
    harness.get_by_label("Show bank 1").click();
    harness.run();
    harness.get_by_label("Pad 1 C-2 (FM Synth)").click();
    harness.run();
    assert_eq!(mixer_start(&harness.ctx), Some(0));
    assert!(harness.query_by_label("Mix pad 1 Pad 1").is_some());
    assert!(harness.query_by_label("Mix pad 128 Pad 128").is_none(), "the mixer left the last bank");
}

#[test]
fn midi_follow_selects_reveals_and_never_steals_from_preview_or_playback() {
    use egui_kittest::kittest::Queryable;
    use suhina_engine::model::{Branch, Device, DeviceKind};
    use suhina_engine::{LiveEvent, LiveSource};
    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids();
    let mut pads: Vec<Branch> = (0..128)
        .map(|i| {
            let mut pad = Branch::pad(format!("Pad {}", i + 1), i as u8);
            pad.devices.push(Device::new("Sampler", DeviceKind::Builtin("sampler".into())));
            pad
        })
        .collect();
    // Layered key 63 with overlapping velocity ranges: high velocities match pads 69 and 70
    // (lowest index 69), low velocities match 63 and 69 (lowest 63). Key 50 is unassigned.
    pads[63].velocity_high = 50;
    pads[69].key_low = 63;
    pads[69].key_high = 63;
    pads[70].key_low = 63;
    pads[70].key_high = 63;
    pads[70].velocity_low = 100;
    pads[50].key_low = 100;
    pads[50].key_high = 100;
    project.channels[0].devices.push(Device::drum_kit("Drum Kit", pads));
    let mut session = Session::new(project);
    session.execute("track.setArm", &json!({"track": 1, "armed": true})).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_max_steps(20)
        .with_size(Vec2::new(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.pad_follow_midi = true;
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    let live = harness.state().projects.live_input();
    let source = LiveSource { port: 7, channel: 0 };
    let at = detail_view::DeviceAt(vec![0]);
    let branch = |ctx: &egui::Context| ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("group-branch", 1, &at))));
    let row = |ctx: &egui::Context| ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("drum-scroll", 1, &at))));
    // Click Pad 1 so the selection is known, then turn follow off: a note changes nothing.
    harness.get_by_label("Pad 1 C-2").click();
    harness.run();
    assert_eq!(branch(&ctx), Some(0));
    let mut off = harness.state().settings().clone();
    off.pad_follow_midi = false;
    harness.state_mut().set_settings(&ctx, off);
    harness.run();
    live.send_from(source, LiveEvent::NoteOn { key: 63, velocity: 1.0 });
    harness.run_steps(2);
    assert_eq!(branch(&ctx), Some(0), "follow off leaves the current selection put");
    let mut on = harness.state().settings().clone();
    on.pad_follow_midi = true;
    harness.state_mut().set_settings(&ctx, on);
    harness.run();
    // A live MIDI note selects its track, kit and branch and reveals its bank, without retrigger.
    live.send_from(source, LiveEvent::NoteOn { key: 63, velocity: 1.0 });
    harness.run_steps(2);
    assert_eq!(harness.state().session().unwrap().selected_track(), Some(TrackId(1)));
    assert_eq!(harness.state().selected_device, Some((TrackId(1), at.clone())));
    assert_eq!(branch(&ctx), Some(69), "the lowest matching layer wins at full velocity");
    assert_eq!(row(&ctx), Some(16), "the grid scrolls to Pad 70's bank (16..31)");
    assert!(live.drain_observed().is_empty(), "follow sent no new live note");
    // A soft note matches the lower-velocity layer only.
    live.send_from(source, LiveEvent::NoteOn { key: 63, velocity: 0.2 });
    harness.run_steps(2);
    assert_eq!(branch(&ctx), Some(63), "velocity range picks the low layer");
    // A medium note matches neither 63's range nor 70's, leaving the layers' overlap (69).
    live.send_from(source, LiveEvent::NoteOn { key: 63, velocity: 0.6 });
    harness.run_steps(2);
    assert_eq!(branch(&ctx), Some(69));
    // Unassigned key: key 50 plays no pad and leaves the selection where it is.
    live.send_from(source, LiveEvent::NoteOn { key: 50, velocity: 1.0 });
    harness.run_steps(2);
    assert_eq!(branch(&ctx), Some(69), "an unassigned key changes nothing");
    // Preview does not go through live input and does not move the pad selection.
    harness.state_mut().run(&Action::new("preview.noteOn", json!({"track":1,"key":10})));
    harness.run_steps(2);
    assert_eq!(branch(&ctx), Some(69), "preview does not steal the selection");
    // Bank boundaries: key 0 reveals bank 1, key 127 reveals bank 8.
    live.send_from(source, LiveEvent::NoteOn { key: 0, velocity: 1.0 });
    harness.run_steps(2);
    assert_eq!((branch(&ctx), row(&ctx)), (Some(0), Some(0)));
    live.send_from(source, LiveEvent::NoteOn { key: 127, velocity: 1.0 });
    harness.run_steps(2);
    assert_eq!((branch(&ctx), row(&ctx)), (Some(127), Some(28)), "the last bank shows keys 112–127");
    // Rapid notes in one batch end on the last matching pad.
    live.send_from(source, LiveEvent::NoteOn { key: 4, velocity: 1.0 });
    live.send_from(source, LiveEvent::NoteOn { key: 100, velocity: 1.0 });
    live.send_from(source, LiveEvent::NoteOn { key: 12, velocity: 1.0 });
    harness.run_steps(2);
    assert_eq!(branch(&ctx), Some(12));
    // The computer keyboard and other in-app port-0 notes are not followed.
    live.send(LiveEvent::NoteOn { key: 40, velocity: 1.0 });
    harness.run_steps(2);
    assert_eq!(branch(&ctx), Some(12), "port 0 does not move the pad selection");
    live.send(LiveEvent::NoteOff { key: 40 });
    // A followed note opens the devices view when the detail area is hidden.
    harness.state_mut().detail_open = false;
    live.send_from(source, LiveEvent::NoteOn { key: 5, velocity: 1.0 });
    harness.run_steps(2);
    assert!(harness.state().detail_open, "follow opens the detail area");
    assert_eq!(harness.state().detail_showing, detail_view::Showing::Devices);
    assert_eq!(branch(&ctx), Some(5));
    // A source the kit's track does not hear (its input port is off) changes nothing.
    harness
        .state_mut()
        .projects
        .session_mut(None)
        .unwrap()
        .execute("track.setMidiInput", &json!({"track": 1, "port": "none"}))
        .unwrap();
    live.send_from(source, LiveEvent::NoteOn { key: 20, velocity: 1.0 });
    harness.run_steps(2);
    assert_eq!(branch(&ctx), Some(5), "a note routed to another track does not follow here");
    harness
        .state_mut()
        .projects
        .session_mut(None)
        .unwrap()
        .execute("track.setMidiInput", &json!({"track": 1, "port": "all"}))
        .unwrap();
    // With follow turned off again the selection stays put.
    let mut settings = harness.state().settings().clone();
    settings.pad_follow_midi = false;
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    live.send_from(source, LiveEvent::NoteOn { key: 20, velocity: 1.0 });
    harness.run_steps(2);
    assert_eq!(branch(&ctx), Some(5));
}

#[test]
fn pad_controller_bank_sync_follows_first_last_banks_and_releases_on_focus_loss() {
    use egui_kittest::kittest::Queryable;
    use suhina_engine::{LiveEvent, LiveSource};
    let mut session =
        Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    session.execute("track.setArm", &json!({ "track": 1, "armed": true })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_max_steps(20)
        .with_size(Vec2::new(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.pad_controller_sync = true;
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    let live = harness.state().projects.live_input();
    let first: [u8; 16] = std::array::from_fn(|i| i as u8);
    assert_eq!(live.pad_bank(), Some(first), "the first bank maps controller notes 36–51 to keys 0–15");
    harness.get_by_label("Show bank 8").click();
    harness.run();
    let last: [u8; 16] = std::array::from_fn(|i| 112 + i as u8);
    assert_eq!(live.pad_bank(), Some(last), "the last bank maps them to keys 112–127");
    // A controller note held on the old bank is released when the bank changes.
    let source = LiveSource { port: 7, channel: 0 };
    harness.get_by_label("Show bank 1").click();
    harness.run();
    live.send_from(source, LiveEvent::NoteOn { key: 36, velocity: 1.0 });
    assert_eq!(live.held_pad_notes(), [0]);
    harness.get_by_label("Show bank 8").click();
    harness.run();
    assert!(live.held_pad_notes().is_empty(), "the bank change released the note of the old bank");
    // Focus loss releases held mapped notes without dropping the mapping.
    live.send_from(source, LiveEvent::NoteOn { key: 36, velocity: 1.0 });
    assert_eq!(live.held_pad_notes(), [112]);
    harness.event(egui::Event::WindowFocused(false));
    harness.run();
    assert!(live.held_pad_notes().is_empty(), "losing focus leaves no stuck note");
    assert_eq!(live.pad_bank(), Some(last));
    // Hiding the kit panel drops the mapping and releases the notes it held.
    live.send_from(source, LiveEvent::NoteOn { key: 36, velocity: 1.0 });
    assert_eq!(live.held_pad_notes(), [112]);
    harness.state_mut().detail_open = false;
    harness.run();
    assert_eq!(live.pad_bank(), None, "no kit panel is visible so the mapping is dropped");
    assert!(live.held_pad_notes().is_empty(), "hiding the panel leaves no stuck note");
    harness.state_mut().detail_open = true;
    harness.run();
    assert_eq!(live.pad_bank(), Some(last), "showing the panel maps its bank again");
    // Turning the setting off drops the bank mapping; other MIDI inputs keep their notes.
    let mut settings = harness.state().settings().clone();
    settings.pad_controller_sync = false;
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    assert_eq!(live.pad_bank(), None);
}

#[test]
fn follow_and_bank_sync_keep_a_visible_controller_hold_playing() {
    use egui_kittest::kittest::Queryable;
    use suhina_engine::{LiveEvent, LiveSource};
    let mut session =
        Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    session.execute("track.setArm", &json!({ "track": 1, "armed": true })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_max_steps(20)
        .with_size(Vec2::new(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.pad_controller_sync = true;
    settings.pad_follow_midi = true;
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    let live = harness.state().projects.live_input();
    let at = detail_view::DeviceAt(vec![0]);
    let scroll_id = egui::Id::unique(("drum-scroll", 1, &at));
    // Scroll down one row: the visible controller bank is keys 4..19.
    harness.ctx.data_mut(|d| d.insert_temp(scroll_id, 1usize));
    harness.run();
    let row_keys: [u8; 16] = std::array::from_fn(|i| 4 + i as u8);
    assert_eq!(live.pad_bank(), Some(row_keys));
    let source = LiveSource { port: 7, channel: 0 };
    live.send_from(source, LiveEvent::NoteOn { key: 36, velocity: 1.0 });
    assert_eq!(live.held_pad_notes(), [4]);
    harness.run_steps(2);
    // Following the visible pad keeps the row (bank) in place and the held note sounding.
    let branch = harness.ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("group-branch", 1, &at))));
    assert_eq!(branch, Some(4));
    assert_eq!(harness.ctx.data(|d| d.get_temp::<usize>(scroll_id)), Some(1), "the visible row stays put");
    assert_eq!(live.held_pad_notes(), [4], "follow did not release the note that picked the pad");
    assert_eq!(live.pad_bank(), Some(row_keys));
    // A real bank change still releases the held controller note.
    harness.ctx.data_mut(|d| d.insert_temp(scroll_id, 0usize));
    harness.run();
    assert!(live.held_pad_notes().is_empty(), "an actual bank change releases the hold");
}

#[test]
fn option_dragging_a_pad_layers_it_and_clear_pad_menu_clears_it() {
    use egui_kittest::kittest::Queryable;
    let mut session =
        Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    session.execute("device.add", &json!({"track":1,"position":"0/0/0","id":"fm-synth"})).unwrap();
    session.execute("device.add", &json!({"track":1,"position":"0/2/0","id":"fm-synth"})).unwrap();
    let before = session.project().clone();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_max_steps(20)
        .with_size(Vec2::new(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    let from = harness.get_by_label("Pad 1 C-2 (FM Synth)").rect().center();
    let to = harness.get_by_label_contains("Pad 3 ").rect().center();
    harness.hover_at(from);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + (to - from) * 0.5);
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    harness.run();
    let group = harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert!(group.branches[0].devices.is_empty(), "the source pad is emptied");
    let layers = group.branches[2].devices[0].as_group().expect("a nested Layers group");
    assert_eq!(layers.branches.len(), 2);
    assert_eq!(layers.branches[0].devices[0].name, "FM Synth");
    assert_eq!(layers.branches[1].devices[0].name, "FM Synth");
    assert_eq!(group.branches[2].key_low, 2, "the destination keeps its key");
    assert!(harness.query_by_label("Pad 3 D-2 (2 layers)").is_some(), "the pad shows its layer count");
    // One undo step restores both pads.
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
    let after_undo = harness.state().session().unwrap().project().clone();
    assert_eq!(after_undo.channels[0].devices, before.channels[0].devices, "both pads restored");
    assert_eq!(after_undo.tracks, before.tracks);
    let mut expected = before;
    expected.next_id = after_undo.next_id;
    assert_eq!(after_undo, expected);
    // A MIDI effect in front of the instrument does not hide the pad's sound.
    harness
        .state_mut()
        .projects
        .session_mut(None)
        .unwrap()
        .execute("device.add", &json!({"track":1,"id":"pitch","position":"0/2/0"}))
        .unwrap();
    harness.run();
    assert!(harness.query_by_label("Pad 3 D-2 (FM Synth)").is_some());
    // The pad menu edits the trigger note and velocity range, then clears the pad.
    harness.get_by_label_contains("Pad 3 ").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Trigger note").is_some());
    assert!(harness.query_by_label("Velocity range").is_some());
    harness.get_by_label("Trigger note").hover();
    harness.run();
    click_slider_rail(&mut harness, "Note", 0.5);
    let key = {
        let group = harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
        assert_ne!((group.branches[2].key_low, group.branches[2].key_high), (2, 2), "the trigger note moved");
        assert_eq!(group.branches[2].key_low, group.branches[2].key_high);
        group.branches[2].key_low
    };
    assert!((63..=65).contains(&key), "the slider set the key under the pointer: {key}");
    harness.get_by_label_contains("Pad 3 ").click_secondary();
    harness.run();
    harness.get_by_label("Velocity range").hover();
    harness.run();
    click_slider_rail(&mut harness, "Low", 0.25);
    let low = harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().branches[2]
        .velocity_low;
    assert!((30..=35).contains(&low), "the Low slider set the velocity floor: {low}");
    harness.get_by_label_contains("Pad 3 ").click_secondary();
    harness.run();
    harness.get_by_label("Velocity range").hover();
    harness.run();
    click_slider_rail(&mut harness, "High", 0.5);
    let branch =
        harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().branches[2].clone();
    assert!(
        branch.velocity_high < 127 && branch.velocity_high >= branch.velocity_low,
        "{:?}",
        (branch.velocity_low, branch.velocity_high)
    );
    harness.get_by_label_contains("Pad 3 ").click_secondary();
    harness.run();
    harness.get_by_label("Clear pad").click();
    harness.run();
    let group = harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert!(group.branches[2].devices.is_empty(), "Clear pad removes the chain in one step");
    assert!(harness.query_all_by_label_contains("(Empty)").next().is_none(), "a cleared pad carries no Empty text");
}

/// Clicks a menu slider's rail at `along` (0 to 1) and runs the frame.
fn click_slider_rail(harness: &mut egui_kittest::Harness<'_, App>, name: &str, along: f32) {
    use egui_kittest::kittest::Queryable;
    let rail = harness.get_by_label(name).rect();
    let at = egui::pos2(rail.left() + 4.0 + along * (rail.width() - 8.0), rail.center().y);
    harness.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    harness.run();
    harness.run();
}

#[test]
fn pad_replacement_mode_previews_from_drops_and_accepts_or_cancels_from_the_panel() {
    use crate::interaction::drop::{DropTarget, system_file};
    use egui_kittest::kittest::Queryable;
    let folder = std::env::temp_dir().join(format!("suhina-ui-replace-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let wav = |name: &str| {
        let path = folder.join(name);
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for _ in 0..2_400 {
            writer.write_sample(1_000_i16).unwrap();
        }
        writer.finalize().unwrap();
        path
    };
    let original = wav("original.wav");
    let candidate = wav("candidate.wav");
    let mut session =
        Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    session.execute("device.loadSample", &json!({"track":1,"device":"0/0/0","path":original})).unwrap();
    let before = session.project().clone();
    let mut app = App::new();
    app.set_session(session, &[]);
    let started = app
        .projects
        .session_mut(None)
        .unwrap()
        .execute("pad.beginSampleReplace", &json!({"track":1,"device":0,"pad":0}))
        .unwrap();
    let token = started["token"].as_u64().unwrap();
    // A sample dropped on the target pad previews as the replacement candidate.
    let item = system_file(&candidate).unwrap();
    let target = DropTarget::Pad { track: TrackId(1), device: 0, pad: 0 };
    let plan = app.plan_drop(std::slice::from_ref(&item), target.clone(), false).unwrap();
    assert_eq!(plan.commands[0].0, "pad.previewSample");
    assert_eq!(plan.commands[0].1["token"], token);
    assert_eq!(plan.label, "Preview candidate.wav on Pad 1");
    assert_eq!(plan.samples, vec![candidate.clone()]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_max_steps(20)
        .with_size(Vec2::new(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    assert!(harness.query_by_label("Accept sample replacement on Pad 1").is_some());
    assert!(harness.query_by_label("Cancel sample replacement on Pad 1").is_some());
    // Preview the candidate through the same command a decoded drop would run.
    harness
        .state_mut()
        .run(&Action::new("pad.previewSample", json!({"track":1,"device":0,"pad":0,"path":candidate,"token":token})));
    harness.run();
    let file = |session: &Session| {
        session.project().channels[0].devices[0].as_group().unwrap().branches[0].devices[0]
            .sample_file()
            .map(str::to_owned)
    };
    assert_eq!(
        file(harness.state().session().unwrap()),
        Some(original.display().to_string()),
        "the preview stays beside the project until accepted"
    );
    assert_eq!(
        harness.state().session().unwrap().sample_replacement().unwrap().path,
        Some(candidate.clone()),
        "the replacement session names the candidate"
    );
    // Cancel restores the original sound without an undo entry.
    harness.get_by_label("Cancel sample replacement on Pad 1").click();
    harness.run();
    assert_eq!(file(harness.state().session().unwrap()), Some(original.display().to_string()));
    assert!(harness.state().session().unwrap().sample_replacement().is_none());
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
    assert!(file(harness.state().session().unwrap()).is_none(), "undo reaches the earlier load, not the audition");
    harness.state_mut().run(&Action::new("edit.redo", json!({})));
    harness.run();
    assert_eq!(harness.state().session().unwrap().project(), &before);
    // Accept commits the candidate once; undo returns to the original sound.
    let started = harness
        .state_mut()
        .projects
        .session_mut(None)
        .unwrap()
        .execute("pad.beginSampleReplace", &json!({"track":1,"device":0,"pad":0}))
        .unwrap();
    let token = started["token"].as_u64().unwrap();
    harness
        .state_mut()
        .run(&Action::new("pad.previewSample", json!({"track":1,"device":0,"pad":0,"path":candidate,"token":token})));
    harness.run();
    harness.get_by_label("Accept sample replacement on Pad 1").click();
    harness.run();
    assert_eq!(file(harness.state().session().unwrap()), Some(candidate.display().to_string()));
    assert!(harness.state().session().unwrap().sample_replacement().is_none());
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
    assert_eq!(harness.state().session().unwrap().project(), &before);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn dragging_a_pad_in_the_grid_moves_its_chain_one_undo_step() {
    use egui_kittest::kittest::Queryable;
    let mut session =
        Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    session.execute("device.add", &json!({"track":1,"position":"0/0/0","id":"fm-synth"})).unwrap();
    let before = session.project().clone();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_max_steps(20)
        .with_size(Vec2::new(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    let from = harness.get_by_label("Pad 1 C-2 (FM Synth)").rect().center();
    let to = harness.get_by_label("Pad 2 C#-2").rect().center();
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + (to - from) * 0.5);
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    let group = harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert!(group.branches[0].devices.is_empty(), "the source pad is emptied");
    assert_eq!(group.branches[1].devices[0].name, "FM Synth");
    assert_eq!(group.branches[1].key_low, 1, "the moved chain plays the destination key");
    assert!(harness.query_by_label("Pad 1 C-2").is_some(), "the emptied source pad shows only its number and note");
    assert!(
        harness.query_all_by_label_contains("(Empty)").next().is_none(),
        "an emptied source pad carries no Empty text"
    );
    // One undo step puts the pad back where it was.
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
    assert_eq!(harness.state().session().unwrap().project(), &before);
}

#[test]
fn dragging_a_pad_switches_banks_and_drops_there() {
    use egui_kittest::kittest::Queryable;
    let mut session =
        Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids());
    session.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    session.execute("device.add", &json!({"track":1,"position":"0/0/0","id":"fm-synth"})).unwrap();
    let before = session.project().clone();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_max_steps(20)
        .with_size(Vec2::new(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    let from = harness.get_by_label("Pad 1 C-2 (FM Synth)").rect().center();
    let bank = harness.get_by_label("Show bank 2").rect().center();
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + (bank - from) * 0.5);
    harness.run();
    harness.hover_at(bank);
    harness.run();
    let to = harness.get_by_label("Pad 17 E-1").rect().center();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    let group = harness.state().session().unwrap().project().channels[0].devices[0].as_group().unwrap().clone();
    assert!(group.branches[0].devices.is_empty(), "the source pad is emptied");
    assert_eq!(group.branches[16].devices[0].name, "FM Synth");
    assert_eq!(group.branches[16].key_low, 16, "the moved chain plays the destination key");
    harness.state_mut().run(&Action::new("edit.undo", json!({})));
    harness.run();
    assert_eq!(harness.state().session().unwrap().project(), &before);
}

/// Choosing an existing clip host on the track for a clip that plays through another host
/// rebinds the clip to it, instead of navigating to another clip that already uses it.
#[test]
fn choosing_an_existing_host_rebinds_the_clip() {
    use suhina_engine::model::*;
    use suhina_plugins::scan::{Catalog, PluginInfo};
    let mut project = suhina_test_support::ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .clip(1, Clip::new(ContentId(1), 4.0, 4.0))
        .build();
    let channel = project.tracks[0].channel.unwrap();
    let tune_id = "00112233445566778899AABBCCDDEEFF";
    let pitch_id = "FFEEDDCCBBAA99887766554433221100";
    for (name, id) in [("Tune", tune_id), ("Pitch", pitch_id)] {
        let mut host = Device::new(name, DeviceKind::Vst3 { id: id.into() });
        host.clip_host = true;
        project.channel_mut(channel).unwrap().devices.push(host);
    }
    project.assign_ids().unwrap();
    let tune = project.channel_of_track(TrackId(1)).unwrap().devices[0].id;
    let pitch = project.channel_of_track(TrackId(1)).unwrap().devices[1].id;
    let clips = &mut project.arrangement.lanes[0].clips;
    clips[0].ara = Some(tune);
    clips[1].ara = Some(pitch);
    let (a, b) = (clips[0].id, clips[1].id);
    let info = |name: &str, id: &str| PluginInfo {
        path: format!("{name}.vst3").into(),
        id: id.into(),
        name: name.into(),
        vendor: "Vendor".into(),
        version: "1".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: true,
    };
    let tune_info = info("Tune", tune_id);
    let pitch_info = info("Pitch", pitch_id);
    let pitch_spec = pitch_info.spec();
    let mut catalog = Catalog::new();
    for info in [tune_info, pitch_info] {
        catalog.insert(info.path.clone(), vec![info]);
    }
    let mut session = Session::new(project);
    session.rack_mut().set_env(std::sync::Arc::new(suhina_session::PluginEnv::new(catalog, "no-such-host".into())));
    let mut app = App::new();
    app.set_session(session, &[]);
    app.shown = View::Arrangement;
    app.arrangement.select_clip(TrackId(1), a);
    assert!(app.window_action(&Action::new("view.araEditor", json!({"track": 1, "clip": a.0, "plugin": pitch_spec}),)));
    let clip = app.session().unwrap().project().clip(a).unwrap();
    assert_eq!(clip.ara, Some(pitch), "clip A now plays through the chosen existing host");
    assert_eq!(app.session().unwrap().project().clip(b).unwrap().ara, Some(pitch));
}

/// Missing editor reports are not treated as an open editor, and a hidden editor is not left in
/// the speculative cache's target when the detail area switches to Devices.
#[test]
fn a_missing_report_does_not_claim_the_editor_was_open_and_hides_the_cache_target() {
    use suhina_engine::model::*;
    let mut project = suhina_test_support::ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let channel = project.tracks[0].channel.unwrap();
    let mut host = Device::new("Tune", DeviceKind::Vst3 { id: "Tune".into() });
    host.clip_host = true;
    project.channel_mut(channel).unwrap().devices.push(host);
    project.assign_ids().unwrap();
    let host_id = project.channel_of_track(TrackId(1)).unwrap().devices[0].id;
    let clip = project.arrangement.lanes[0].clips[0].id;
    project.clip_mut(clip).unwrap().ara = Some(host_id);
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    app.shown = View::Arrangement;
    app.detail_open = true;
    app.detail_showing = detail_view::Showing::Clip;
    app.track_devices = false;
    app.arrangement.select_clip(TrackId(1), clip);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    assert!(harness.state().ara_told.is_some());
    assert!(harness.state().ara_was_open.is_none(), "a missing report is not open");
    assert!(harness.state().ara_opened.is_none());
    harness.state_mut().detail_showing = detail_view::Showing::Devices;
    harness.run();
    assert!(harness.state().ara_told.is_none(), "the hidden editor is no cache target");
    assert!(harness.state().ara_cache.status(TrackId(1), clip).is_none());
}

/// Switching tabs or closing the project cancels an ARA render job of the project left behind,
/// so it cannot finish into the new project or write after close.
#[test]
fn switching_or_closing_a_project_cancels_its_ara_render() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
    let mut app = App::new();
    let first = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let second = app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();
    let job = |project| {
        let cancel = Arc::new(AtomicBool::new(false));
        let (_send, receive) = std::sync::mpsc::channel();
        let request = RenderingAra {
            progress: Arc::new(AtomicU8::new(u8::MAX)),
            cancel: cancel.clone(),
            source: "Tune".into(),
            destination: None,
            project,
            track: TrackId(1),
            clip: ClipId(1),
            work: AraWork::Rendering(receive),
        };
        (request, cancel)
    };
    // Switching away cancels.
    app.projects.switch(first).unwrap();
    let (request, cancel) = job(first);
    app.rendering_ara = Some(request);
    app.run(&Action::new("project.switch", json!({"project": second.0})));
    assert!(cancel.load(Ordering::Relaxed));
    assert!(app.rendering_ara.is_none());
    // Closing a project cancels its render too.
    app.projects.switch(first).unwrap();
    let (request, cancel) = job(first);
    app.rendering_ara = Some(request);
    app.run(&Action::new("project.close", json!({"project": first.0})));
    assert!(cancel.load(Ordering::Relaxed));
    assert!(app.rendering_ara.is_none());
    assert!(app.projects.get(first).is_none());
}

/// A dialog open over the window owns Escape: the press closes the dialog and leaves Map mode
/// armed for later.
#[test]
fn escape_closes_an_open_dialog_before_cancelling_map_mode() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let bass = app.session().unwrap().project().tracks.iter().find(|t| t.name == "Bass").unwrap().id;
    app.run(&Action::new("device.add", json!({ "track": bass.0, "id": "lfo" })));
    let (index, lfo_id) = {
        let project = app.session().unwrap().project();
        let channel = project.channel_of_track(bass).unwrap();
        let (index, device) = channel
            .devices
            .iter()
            .enumerate()
            .rev()
            .find(|(_, d)| matches!(&d.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "lfo"))
            .expect("the added LFO");
        (index, device.id)
    };
    app.select_tracks(vec![bass]);
    app.detail_open = true;
    let project_id = app.projects.active().unwrap();
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    crate::detail::lfo_modulation::arm(&harness.ctx, bass, &detail_view::DeviceAt::at(index), lfo_id, 1);
    harness.state_mut().unfreeze = Some((
        project_id,
        Action::new("device.setParam", json!({ "track": bass.0, "device": 0, "param": "gain", "value": 0.0 })),
        bass,
        "Bass".into(),
    ));
    harness.run();
    assert!(harness.state().unfreeze.is_some(), "the dialog is drawn");
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_some());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().unfreeze.is_none(), "Escape closes the dialog");
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_some(), "Map mode stays armed");
}

/// A dialog drawn later in the frame (a folder-drop prompt) owns Escape before Map mode is
/// disarmed, just like the unfreeze dialog.
#[test]
fn escape_closes_folder_drop_dialog_before_cancelling_map_mode() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let bass = app.session().unwrap().project().tracks.iter().find(|t| t.name == "Bass").unwrap().id;
    app.run(&Action::new("device.add", json!({ "track": bass.0, "id": "lfo" })));
    let (index, lfo_id) = {
        let project = app.session().unwrap().project();
        let channel = project.channel_of_track(bass).unwrap();
        let (index, device) = channel
            .devices
            .iter()
            .enumerate()
            .rev()
            .find(|(_, d)| matches!(&d.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "lfo"))
            .expect("the added LFO");
        (index, device.id)
    };
    app.select_tracks(vec![bass]);
    app.detail_open = true;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    crate::detail::lfo_modulation::arm(&harness.ctx, bass, &detail_view::DeviceAt::at(index), lfo_id, 1);
    harness.state_mut().folder_drop = Some((vec![PathBuf::from("drop.wav")], PathBuf::from("/tmp/folder")));
    harness.run();
    assert!(harness.state().folder_drop.is_some(), "the folder-drop dialog is drawn");
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_some());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().folder_drop.is_none(), "Escape closes the dialog");
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_some(), "Map mode stays armed");
}

/// Folder-move confirmations and the open/zip prompt bars own Escape before Map mode is
/// disarmed, just like the other modal dialogs.
#[test]
fn escape_closes_folder_move_and_prompt_bars_before_cancelling_map_mode() {
    let setup = || {
        let mut app = App::new();
        app.set_session(Session::new(crate::demo::demo_project()), &[]);
        let bass = app.session().unwrap().project().tracks.iter().find(|t| t.name == "Bass").unwrap().id;
        app.run(&Action::new("device.add", json!({ "track": bass.0, "id": "lfo" })));
        let (index, lfo_id) = {
            let project = app.session().unwrap().project();
            let channel = project.channel_of_track(bass).unwrap();
            let (index, device) = channel
                .devices
                .iter()
                .enumerate()
                .rev()
                .find(|(_, d)| matches!(&d.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "lfo"))
                .expect("the added LFO");
            (index, device.id)
        };
        app.select_tracks(vec![bass]);
        app.detail_open = true;
        let harness = egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            .with_size(Vec2::new(1280.0, 800.0))
            .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
        (harness, bass, index, lfo_id)
    };
    // Folder move confirmation.
    let (mut harness, bass, index, lfo_id) = setup();
    harness.run();
    crate::detail::lfo_modulation::arm(&harness.ctx, bass, &detail_view::DeviceAt::at(index), lfo_id, 1);
    harness.state_mut().folder_move = Some((PickField::ThemesFolder, Some(PathBuf::from("/tmp/themes"))));
    harness.run();
    assert!(harness.state().folder_move.is_some(), "the folder-move dialog is drawn");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().folder_move.is_none(), "Escape closes folder move");
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_some(), "Map mode stays armed");
    // Open-in-place/new-tab prompt bar.
    let (mut harness, bass, index, lfo_id) = setup();
    harness.run();
    crate::detail::lfo_modulation::arm(&harness.ctx, bass, &detail_view::DeviceAt::at(index), lfo_id, 1);
    harness.state_mut().open_prompt = Some(PathBuf::from("/tmp/song.suhina"));
    harness.run();
    assert!(harness.state().open_prompt.is_some(), "the open prompt bar is drawn");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().open_prompt.is_none(), "Escape closes the open prompt");
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_some(), "Map mode stays armed");
    // Zip unpack prompt bar.
    let (mut harness, bass, index, lfo_id) = setup();
    harness.run();
    crate::detail::lfo_modulation::arm(&harness.ctx, bass, &detail_view::DeviceAt::at(index), lfo_id, 1);
    harness.state_mut().zip_prompt = Some(tabs::ZipPrompt::new(
        PathBuf::from("/tmp/Song.zip"),
        suhina_session::ZippedProject { project: "Song.als".into(), files: 1, bytes: 10 },
    ));
    harness.run();
    assert!(harness.state().zip_prompt.is_some(), "the zip prompt bar is drawn");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().zip_prompt.is_none(), "Escape closes the zip prompt");
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_some(), "Map mode stays armed");
}

/// With Map mode armed over an expanded panel, Escape cancels Map mode first and keeps the
/// panel open; a second Escape then closes it.
#[test]
fn escape_cancels_map_mode_before_closing_the_expanded_panel() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let bass = app.session().unwrap().project().tracks.iter().find(|t| t.name == "Bass").unwrap().id;
    app.run(&Action::new("device.add", json!({ "track": bass.0, "id": "lfo" })));
    let (index, lfo_id) = {
        let project = app.session().unwrap().project();
        let channel = project.channel_of_track(bass).unwrap();
        let (index, device) = channel
            .devices
            .iter()
            .enumerate()
            .rev()
            .find(|(_, d)| matches!(&d.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "lfo"))
            .expect("the added LFO");
        (index, device.id)
    };
    app.select_tracks(vec![bass]);
    app.detail_open = true;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    let at = detail_view::DeviceAt::at(index);
    detail_view::open_expanded(&harness.ctx, bass, at.clone());
    crate::detail::lfo_modulation::arm(&harness.ctx, bass, &at, lfo_id, 1);
    harness.run();
    assert!(detail_view::expanded(&harness.ctx).is_some(), "the LFO's expanded panel is open");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_none(), "the first Escape cancels Map mode");
    assert!(detail_view::expanded(&harness.ctx).is_some(), "the expanded panel stays open");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(detail_view::expanded(&harness.ctx).is_none(), "the next Escape closes the panel");
}

/// The non-blocking recovery offer owns Escape ahead of Map mode but does not hold the
/// keymap's shortcuts and window actions; loading and audio-preparation dialogs behave the same.
#[test]
fn the_recovery_offer_owns_escape_without_holding_shortcut_actions() {
    let leftover = suhina_session::backup::Leftover {
        backup: PathBuf::from("/tmp/Song.suhina~"),
        file: None,
        written: std::time::SystemTime::UNIX_EPOCH,
    };
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.recovery_open = Some(leftover.clone());
    assert!(!app.dialog_holds_actions(), "the recovery offer lets shortcuts and window actions run");
    assert!(app.dialog_owns_escape(), "Escape closes the recovery offer before Map mode");
    app.recovery_open = None;
    app.recovery.push(leftover);
    assert!(!app.dialog_holds_actions(), "the recovery offer list lets shortcuts run");
    assert!(app.dialog_owns_escape(), "Escape closes the offered backup before Map mode");
    app.recovery.clear();
    assert!(!app.dialog_owns_escape());
}

/// A demo project with the Bass track showing its devices and an armed LFO slot 1.
fn armed_lfo_harness() -> (egui_kittest::Harness<'static, App>, TrackId, usize, suhina_engine::model::DeviceId) {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let bass = app.session().unwrap().project().tracks.iter().find(|t| t.name == "Bass").unwrap().id;
    app.run(&Action::new("device.add", json!({ "track": bass.0, "id": "lfo" })));
    let (index, lfo_id) = {
        let project = app.session().unwrap().project();
        let channel = project.channel_of_track(bass).unwrap();
        let (index, device) = channel
            .devices
            .iter()
            .enumerate()
            .rev()
            .find(|(_, d)| matches!(&d.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "lfo"))
            .expect("the added LFO");
        (index, device.id)
    };
    app.select_tracks(vec![bass]);
    app.detail_open = true;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    crate::detail::lfo_modulation::arm(&harness.ctx, bass, &detail_view::DeviceAt::at(index), lfo_id, 1);
    harness.run();
    (harness, bass, index, lfo_id)
}

/// Map mode's Escape cancels Map mode before the focused piano roll's deselect key, and does
/// not count toward the double-Escape focus mode.
#[test]
fn escape_in_map_mode_with_piano_roll_focus_cancels_map_mode_only() {
    let (mut harness, _, _, _) = armed_lfo_harness();
    harness.state_mut().piano_roll.focused = true;
    harness.run();
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_some());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_none(), "Map mode is cancelled");
    assert!(
        harness.state().last_escape.is_none() && !harness.state().escape_twice,
        "the Map-mode Escape is not counted as the first of two for focus mode"
    );
}

/// Escape during a browser drag cancels the drag before Map mode sees it, and does not count
/// toward double-Escape focus mode.
#[test]
fn escape_during_a_browser_drag_cancels_the_drag_before_map_mode() {
    let (mut harness, _, _, _) = armed_lfo_harness();
    let pos = Pos2::new(400.0, 400.0);
    harness.hover_at(pos);
    harness.step();
    harness.drag_at(pos);
    harness.state_mut().browser.drag = Some(vec![BrowserItem {
        key: "device:delay".into(),
        name: "Delay".into(),
        kind: crate::interaction::drop::ItemKind::AudioEffect,
        plugin: false,
    }]);
    harness.step();
    assert!(harness.state().browser.drag.is_some());
    harness.key_press(egui::Key::Escape);
    harness.step();
    assert!(harness.state().browser.drag.is_none(), "the drag's Escape cancels the drag");
    assert!(crate::detail::lfo_modulation::armed(&harness.ctx).is_some(), "Map mode stays armed for the drag's Escape");
    assert!(harness.state().last_escape.is_none(), "the drag's Escape does not seed double Escape");
    harness.drop_at(pos);
    harness.step();
}

/// The audio-preparation dialog takes Escape only while it is shown; when it is hidden the
/// loading list behind it does not make that dialog own Escape.
#[test]
fn a_hidden_audio_preparation_dialog_does_not_own_escape_for_the_loading_list() {
    use super::keys::plugin_dialogs_own_escape;
    assert!(
        !plugin_dialogs_own_escape(true, true, false, true),
        "hidden preparing dialog with a non-empty loading list owns no Escape"
    );
    assert!(plugin_dialogs_own_escape(true, false, false, true), "shown preparing dialog owns Escape");
    assert!(plugin_dialogs_own_escape(false, true, false, true), "shown loading dialog owns Escape");
    assert!(!plugin_dialogs_own_escape(false, true, true, true), "hidden loading dialog owns none");
    assert!(!plugin_dialogs_own_escape(false, false, false, false), "nothing loading owns none");
}

/// A non-blocking dialog owns Escape before the expanded panel closes.
#[test]
fn a_non_blocking_dialog_owns_escape_before_the_expanded_panel() {
    let (mut harness, bass, index, _) = armed_lfo_harness();
    let at = detail_view::DeviceAt::at(index);
    detail_view::open_expanded(&harness.ctx, bass, at.clone());
    harness.state_mut().recovery_open = Some(suhina_session::backup::Leftover {
        backup: PathBuf::from("/tmp/Song.suhina~"),
        file: None,
        written: std::time::SystemTime::UNIX_EPOCH,
    });
    harness.run();
    assert!(detail_view::expanded(&harness.ctx).is_some(), "the expanded panel is open");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(detail_view::expanded(&harness.ctx).is_some(), "the non-blocking dialog owns Escape first");
}

/// With a mapped parameter but no engine player, the detail area asks for no modulation repaint,
/// so the window can come to rest.
#[test]
fn a_mapped_parameter_without_a_player_lets_the_window_rest() {
    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0]
        .devices
        .push(suhina_engine::model::Device::new("LFO", suhina_engine::model::DeviceKind::Builtin("lfo".into())));
    project.channels[0].devices.push(suhina_engine::model::Device::new(
        "Utility",
        suhina_engine::model::DeviceKind::Builtin("utility".into()),
    ));
    let mut project = suhina_test_support::with_ids(project);
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(suhina_engine::model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "gain".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    app.select_tracks(vec![TrackId(1)]);
    app.detail_open = true;
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1280.0, 800.0))
        .with_max_steps(120)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    assert!(harness.state().session().unwrap().player().is_none());
    assert!(
        harness.try_run().is_ok(),
        "an idle window with a mapped parameter but no player settles: {:?}",
        harness.ctx.repaint_causes()
    );
}

#[test]
fn startup_settings_set_the_process_render_pool_for_every_choice() {
    // Keep the process-wide pool and the limited lanes apart from other UI tests.
    const CHILD: &str = "SUHINA_TEST_STARTUP_RENDER_POOL";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "app::tests::startup_settings_set_the_process_render_pool_for_every_choice",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env_remove(suhina_engine::RENDER_THREADS_VAR)
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let ctx = egui::Context::default();
    let mut app = App::new();
    let mut settings = Settings::default();
    app.set_settings(&ctx, settings.clone());
    assert_eq!(app.render_threads_applied, Some(1));
    assert_eq!(suhina_engine::process_render_threads(), 1, "the fresh-install default is Off");
    for choice in RENDER_THREAD_CHOICES {
        settings.render_threads = choice;
        let expected = suhina_engine::render_threads_for(choice as usize);
        app.set_settings(&ctx, settings.clone());
        assert_eq!(app.render_threads_applied, Some(choice));
        assert_eq!(
            suhina_engine::process_render_threads(),
            expected,
            "the startup setting {choice} applied its process render threads"
        );
    }
}
