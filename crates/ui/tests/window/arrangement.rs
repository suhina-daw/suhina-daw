// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Arrangement: clips, lanes, markers, the loop brace, the ruler, fades, headers and groups.

use super::*;

#[test]
fn dragging_a_clip_moves_it_on_the_bar_grid() {
    let mut harness = arrangement_app();
    let from = harness.get_by_label("Clip Beat B on Drums at bar 17").rect().center_top() + egui::vec2(0.0, 6.0);
    // 8 points a beat by default, so 64 points are two bars.
    let to = from + egui::vec2(64.0, 0.0);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + egui::vec2(30.0, 0.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    let starts: Vec<f64> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect())
        .unwrap_or_default();
    assert!(starts.contains(&72.0), "{starts:?}");
    assert!(!starts.contains(&64.0), "{starts:?}");
}

#[test]
fn moving_the_view_with_the_middle_button_over_a_clip_leaves_the_clip_alone() {
    let mut harness = arrangement_app();
    let starts = |h: &Harness<'static, App>| {
        h.state().session().map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect::<Vec<_>>())
    };
    let before = starts(&harness);
    let from = harness.get_by_label("Clip Beat B on Drums at bar 17").rect().center_top() + egui::vec2(0.0, 6.0);
    let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.hover_at(from);
    harness.run();
    harness.input_mut().events.push(button(from, true));
    harness.run();
    for step in 1..=4 {
        harness.hover_at(from + egui::vec2(-20.0 * step as f32, 0.0));
        harness.run();
    }
    let to = from + egui::vec2(-80.0, 0.0);
    harness.input_mut().events.push(button(to, false));
    harness.run();
    assert_eq!(starts(&harness), before);
}

/// Clicks the name bar of the clip labelled `label`, which picks it whole.
fn click_name_bar(harness: &mut Harness<'static, App>, label: &str) {
    let at = harness.get_by_label(label).rect().center_top() + egui::vec2(0.0, 6.0);
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run();
}

/// Drags the clip labelled `label` by `by` points in the Arrangement view.
fn drag_clip(harness: &mut Harness<'static, App>, label: &str, by: egui::Vec2) {
    // By its name bar: its body selects time.
    let from = harness.get_by_label(label).rect().center_top() + egui::vec2(0.0, 6.0);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + by * 0.5);
    harness.run();
    harness.hover_at(from + by);
    harness.run();
    harness.drop_at(from + by);
    harness.run();
}

#[test]
fn a_dropped_clip_replaces_what_it_covers_unless_midi_stacking_is_on() {
    let starts = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| (c.start, c.length)).collect::<Vec<_>>())
    };
    // Beat B (bars 17-28) moves two bars later, over Fill (bars 29-32), which is shortened.
    let mut harness = arrangement_app();
    drag_clip(&mut harness, "Clip Beat B on Drums at bar 17", egui::vec2(64.0, 0.0));
    assert_eq!(starts(&harness).map(|s| s.contains(&(120.0, 8.0))), Some(true));

    let mut harness = arrangement_app();
    let settings = suhina_ui::settings::Settings { midi_stacking: true, ..Default::default() };
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    drag_clip(&mut harness, "Clip Beat B on Drums at bar 17", egui::vec2(64.0, 0.0));
    assert_eq!(starts(&harness).map(|s| s.contains(&(112.0, 16.0))), Some(true));
}

#[test]
fn dragging_a_clip_down_moves_it_to_the_next_track() {
    let mut harness = arrangement_app();
    let from = harness.get_by_label("Clip Beat B on Drums at bar 17").rect().center_top() + egui::vec2(0.0, 6.0);
    // Move to the next track using the drawn geometry, independent of UI density.
    let drums = harness.get_by_label("Track Drums").rect();
    let bass = harness.get_by_label("Track Bass").rect();
    let to = from + egui::vec2(0.0, bass.top() - drums.top());
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + egui::vec2(0.0, 20.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    let project = harness.state().session().map(|s| s.project().clone()).unwrap_or_default();
    let drums: Vec<f64> = project.arrangement.lanes[0].clips.iter().map(|c| c.start).collect();
    let bass: Vec<f64> = project.arrangement.lanes[1].clips.iter().map(|c| c.start).collect();
    assert!(!drums.contains(&64.0), "{drums:?}");
    assert!(bass.contains(&64.0), "{bass:?}");
}

/// The demo project in the Arrangement view with `renderer` (stopped, made from the demo
/// project) as its player, driven by the test instead of an audio device.
fn arrangement_app_with_engine(renderer: &mut suhina_engine::Renderer) -> Harness<'static, App> {
    let mut session = Session::new(demo_project());
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness
}

/// Renders a block, so the engine takes the commands sent so far.
fn render_a_block(renderer: &mut suhina_engine::Renderer) {
    renderer.process(&mut [0.0f32; 2 * 64]);
}

/// Markers under the ruler: M adds one at the play start marker, a right-click on the marker row
/// adds one there on the grid, a click on a marker jumps to it and loops to the next marker, its
/// menu deletes it.
#[test]
fn markers_are_added_jumped_to_and_deleted_from_the_marker_row() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut harness = arrangement_app_with_engine(&mut renderer);
    let monitor = renderer.monitor();
    let markers = |h: &Harness<'static, App>| -> Vec<(f64, String)> {
        h.state()
            .session()
            .map_or(Vec::new(), |s| s.project().arrangement.markers.iter().map(|m| (m.beat, m.name.clone())).collect())
    };
    // The play start marker to bar 5 (beat 16), then M adds a marker there.
    let ruler = harness.get_by_label("Ruler").rect();
    let at = egui::pos2(ruler.left() + 130.0, ruler.center().y);
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run();
    render_a_block(&mut renderer);
    harness.key_press(Key::M);
    harness.run();
    assert_eq!(markers(&harness), [(16.0, "Marker 1".to_string())]);

    // A right-click in the middle of the row offers a marker on the bar there (8 points a beat).
    let row = harness.get_by_label("Markers").rect();
    let bar = ((f64::from(row.center().x - row.left()) / 8.0) / 4.0).round() * 4.0;
    assert!(bar > 16.0, "{bar}");
    harness.get_by_label("Markers").click_secondary();
    harness.run();
    harness.get_by_label("Add marker here").click();
    harness.run();
    assert_eq!(markers(&harness), [(16.0, "Marker 1".to_string()), (bar, "Marker 2".to_string())]);

    // A click on a marker moves the play start marker there.
    harness.get_by_label("Marker Marker 2").click();
    harness.run();
    render_a_block(&mut renderer);
    assert_eq!(monitor.start_beat(), bar);
    let looped = |h: &Harness<'static, App>| {
        let transport = h.state().session().map(|s| s.project().transport.clone()).unwrap_or_default();
        (transport.loop_range.map(|r| (r.start, r.end)), transport.loop_enabled)
    };
    assert_ne!(looped(&harness), (Some((16.0, bar)), true), "the last marker only jumps");

    // A click on a marker with one after it loops from it to the next.
    harness.get_by_label("Marker Marker 1").click();
    harness.run();
    render_a_block(&mut renderer);
    assert_eq!(looped(&harness), (Some((16.0, bar)), true));
    assert_eq!(monitor.start_beat(), 16.0);

    // Its menu deletes it, and undo brings it back.
    harness.get_by_label("Marker Marker 1").click_secondary();
    harness.run();
    harness.get_by_label("Delete marker").click();
    harness.run();
    assert_eq!(markers(&harness), [(bar, "Marker 2".to_string())]);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(markers(&harness).len(), 2);

    // Dragged two bars to the right (64 points), it lands on the bar grid there.
    let from = harness.get_by_label("Marker Marker 1").rect().left_center() + egui::vec2(4.0, 0.0);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + egui::vec2(30.0, 0.0));
    harness.run();
    harness.hover_at(from + egui::vec2(64.0, 0.0));
    harness.run();
    harness.drop_at(from + egui::vec2(64.0, 0.0));
    harness.run();
    assert_eq!(markers(&harness)[0], (24.0, "Marker 1".to_string()));
}

/// A marker's right-click menu renames it: the name field takes a click and typing, and Enter
/// applies the new name.
#[test]
fn a_marker_context_menu_renames_it() {
    let mut harness = arrangement_app();
    harness.state_mut().run(&Action::new("marker.add", json!({ "beat": 16.0, "name": "Verse" })));
    harness.run();
    assert!(harness.query_by_label("Marker Verse").is_some());
    harness.get_by_label("Marker Verse").click_secondary();
    harness.run();
    harness.get_by_label("Rename marker Verse").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.get_by_label("Rename marker Verse").type_text("Chorus");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.query_by_label("Marker Chorus").is_some(), "the marker was renamed");
    assert!(harness.query_by_label("Marker Verse").is_none(), "the old name is gone");
}

/// "Rename" in a marker's menu puts the caret in the name field with the old name picked, so
/// typing replaces it and Enter applies it.
#[test]
fn the_rename_item_puts_the_caret_in_the_marker_name() {
    let mut harness = arrangement_app();
    harness.state_mut().run(&Action::new("marker.add", json!({ "beat": 16.0, "name": "Verse" })));
    harness.run();
    harness.get_by_label("Marker Verse").click_secondary();
    harness.run();
    harness.get_by_label("Rename").click();
    harness.run();
    harness.get_by_label("Rename marker Verse").type_text("Chorus");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.query_by_label("Marker Chorus").is_some(), "the marker was renamed");
    assert!(harness.query_by_label("Marker Verse").is_none(), "the old name is gone");
}

fn marker_draft() -> Harness<'static, App> {
    let mut h = arrangement_app();
    h.state_mut().run(&Action::new("marker.add", json!({ "beat": 16.0, "name": "Verse" })));
    h.run();
    h.get_by_label("Marker Verse").click_secondary();
    h.run();
    h.get_by_label("Rename").click();
    h.run();
    h.get_by_label("Rename marker Verse").type_text("Chorus");
    h.run();
    h
}

#[test]
fn marker_draft_follows_the_marker_when_an_earlier_one_is_added() {
    let mut h = marker_draft();
    h.state_mut().run(&Action::new("marker.add", json!({ "beat": 4.0, "name": "Intro" })));
    h.run();
    h.key_press(Key::Enter);
    h.run();
    let markers = &h.state().session().unwrap().project().arrangement.markers;
    assert_eq!((markers[0].name.as_str(), markers[1].name.as_str()), ("Intro", "Chorus"));
}

#[test]
fn marker_menu_jump_and_delete_follow_a_marker_moved_past_another() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut h = arrangement_app_with_engine(&mut renderer);
    for (beat, name) in [(16, "Verse"), (32, "Bridge")] {
        h.state_mut().run(&Action::new("marker.add", json!({ "beat": beat, "name": name })));
    }
    h.run();
    h.get_by_label("Marker Verse").click_secondary();
    h.run();
    h.state_mut().run(&Action::new("marker.move", json!({ "index": 0, "beat": 48 })));
    h.run();
    h.get_by_label("Jump to marker").click();
    h.run();
    render_a_block(&mut renderer);
    assert_eq!(renderer.monitor().start_beat(), 48.0);
    h.get_by_label("Marker Verse").click_secondary();
    h.run();
    h.state_mut().run(&Action::new("marker.move", json!({ "index": 1, "beat": 16 })));
    h.run();
    h.get_by_label("Delete marker").click();
    h.run();
    let markers = &h.state().session().unwrap().project().arrangement.markers;
    assert_eq!(markers.len(), 1);
    assert_eq!(markers[0].name, "Bridge");
}

#[test]
fn deleting_the_marker_discards_its_open_draft() {
    let mut h = marker_draft();
    h.state_mut().run(&Action::new("marker.add", json!({ "beat": 32.0, "name": "Outro" })));
    h.state_mut().run(&Action::new("marker.delete", json!({ "index": 0 })));
    h.run();
    assert!(h.query_by_label("Rename").is_none());
    h.key_press(Key::Enter);
    h.run();
    let markers = &h.state().session().unwrap().project().arrangement.markers;
    assert_eq!(markers.len(), 1);
    assert_eq!(markers[0].name, "Outro");
}

#[test]
fn escape_discards_a_marker_draft_and_rename_is_one_undo_step() {
    let mut h = marker_draft();
    h.key_press(Key::Escape);
    h.run();
    assert!(h.query_by_label("Rename").is_none());
    h.get_by_label("Marker Verse").click_secondary();
    h.run();
    h.get_by_label("Rename").click();
    h.run();
    h.get_by_label("Rename marker Verse").type_text("Bridge");
    h.run();
    h.get_by_label("Rename").click();
    h.run();
    assert!(h.query_by_label("Marker Bridge").is_some());
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert!(h.query_by_label("Marker Verse").is_some());
}

/// The demo project in the Arrangement with a loop from beat 4 to beat 12, and a click on its
/// brace at beat 8 (8 points a beat by default).
fn arrangement_with_a_clicked_loop_brace() -> Harness<'static, App> {
    let mut harness = arrangement_app();
    harness.state_mut().run(&Action::new("transport.setLoop", json!({ "start": 4.0, "end": 12.0, "enabled": true })));
    harness.run();
    let row = harness.get_by_label("Loop brace").rect();
    let at = egui::pos2(row.left() + 8.0 * 8.0, row.center().y);
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run();
    harness
}

/// The id of the track named `name` in the project open.
fn track_id(h: &Harness<'static, App>, name: &str) -> Option<TrackId> {
    h.state().session().and_then(|s| s.project().tracks.iter().find(|t| t.name == name).map(|t| t.id))
}

/// A click on the loop brace selects its span in time over every track and leaves the loop as
/// it was (`docs/spec/arrangement-editing.md` › Loop region).
#[test]
fn a_click_on_the_loop_brace_selects_its_span_over_every_track() {
    let harness = arrangement_with_a_clicked_loop_brace();
    let span = harness.state().arrangement().time_selection().cloned();
    let span = span.expect("the click made a time selection");
    assert_eq!((span.start, span.end), (4.0, 12.0));
    for name in ["Drums", "Bass", "Keys"] {
        let id = track_id(&harness, name).expect("a demo track");
        assert!(span.tracks.contains(&id), "{name} is in the selection: {:?}", span.tracks);
    }
    let transport = harness.state().session().map(|s| s.project().transport.clone()).unwrap_or_default();
    assert_eq!((transport.loop_range.map(|r| (r.start, r.end)), transport.loop_enabled), (Some((4.0, 12.0)), true));
}

/// A click on the empty space under the tracks lets go of the time selection the brace made.
#[test]
fn a_click_under_the_tracks_lets_go_of_the_braces_selection() {
    let mut harness = arrangement_with_a_clicked_loop_brace();
    assert!(harness.state().arrangement().time_selection().is_some());
    let x = harness.get_by_label("Loop brace").rect().right() - 20.0;
    let y = harness.get_by_label("+ Audio track").rect().center().y;
    let at = egui::pos2(x, y);
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run();
    assert!(harness.state().arrangement().time_selection().is_none(), "the click let go of it");
}

/// A header clicked after the brace takes the span over to its track, and Delete then removes
/// the track (the header click is the newer act), not what plays in the span; one undo brings
/// it back (`docs/spec/arrangement-editing.md` › the track headers).
#[test]
fn after_a_brace_click_a_header_click_gives_delete_to_the_tracks() {
    let mut harness = arrangement_with_a_clicked_loop_brace();
    let before = names(&harness);
    let drums = track_id(&harness, "Drums").expect("a demo track");
    harness.get_by_label("Track Drums").click();
    harness.run();
    let span = harness.state().arrangement().time_selection().map(|s| (s.tracks.clone(), s.start, s.end));
    assert_eq!(span, Some((vec![drums], 4.0, 12.0)), "the span goes over to the clicked track");
    harness.key_press(Key::Delete);
    harness.run();
    assert!(!names(&harness).iter().any(|n| n == "Drums"), "Delete removed the track: {:?}", names(&harness));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(names(&harness), before, "one undo brings it back");
}

/// A device picked in the detail area, then another track's header clicked: Delete removes that
/// track, not the device picked before the click, which stays on its track
/// (`docs/spec/arrangement-editing.md` › the track headers).
#[test]
fn a_header_click_after_a_device_pick_gives_delete_to_the_tracks() {
    let devices = |h: &Harness<'static, App>| {
        let drums = track_id(h, "Drums")?;
        h.state().session().and_then(|s| s.project().channel_of_track(drums).map(|c| c.devices.len()))
    };
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Device Utility").click();
    harness.run();
    harness.get_by_label("Track Bass").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(!names(&harness).iter().any(|n| n == "Bass"), "Delete removed the track: {:?}", names(&harness));
    assert_eq!(devices(&harness), Some(1), "the device picked before the header click stays");
}

/// The loop brace row under the ruler: a drag draws a region on the bar grid and turns looping
/// on, Ctrl+L turns it off and on, a click on the brace selects its span without switching
/// looping, its end and its middle are dragged, and undo takes an edit back
/// (`docs/spec/arrangement-editing.md` › Loop region).
#[test]
fn a_loop_region_is_drawn_resized_moved_and_toggled_in_the_loop_brace_row() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut harness = arrangement_app_with_engine(&mut renderer);
    let looped = |h: &Harness<'static, App>| {
        let transport = h.state().session().map(|s| s.project().transport.clone()).unwrap_or_default();
        (transport.loop_range.map(|r| (r.start, r.end)), transport.loop_enabled)
    };
    let drag = |h: &mut Harness<'static, App>, from: egui::Pos2, by: f32| {
        h.hover_at(from);
        h.run();
        h.drag_at(from);
        h.run();
        h.hover_at(from + egui::vec2(by / 2.0, 0.0));
        h.run();
        h.hover_at(from + egui::vec2(by, 0.0));
        h.run();
        h.drop_at(from + egui::vec2(by, 0.0));
        h.run();
    };
    // 8 points a beat: from beat 4 to beat 12, a little off the bars, lands on them.
    let row = harness.get_by_label("Loop brace").rect();
    let at_beat = |beat: f32| egui::pos2(row.left() + beat * 8.0, row.center().y);
    drag(&mut harness, at_beat(4.0) + egui::vec2(3.0, 0.0), 8.0 * 8.0 - 5.0);
    assert_eq!(looped(&harness), (Some((4.0, 12.0)), true));

    // Ctrl+L turns it off; a click on the brace selects its span and leaves looping off, and
    // Ctrl+L then loops that span again.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::L);
    harness.run();
    assert_eq!(looped(&harness), (Some((4.0, 12.0)), false));
    harness.hover_at(at_beat(8.0));
    harness.run();
    harness.drag_at(at_beat(8.0));
    harness.drop_at(at_beat(8.0));
    harness.run();
    assert_eq!(looped(&harness), (Some((4.0, 12.0)), false), "a click never switches looping");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::L);
    harness.run();
    assert_eq!(looped(&harness), (Some((4.0, 12.0)), true));

    // The end dragged two bars right, then the whole brace one bar right.
    drag(&mut harness, at_beat(12.0), 64.0);
    assert_eq!(looped(&harness), (Some((4.0, 20.0)), true));
    drag(&mut harness, at_beat(10.0), 32.0);
    assert_eq!(looped(&harness), (Some((8.0, 24.0)), true));

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(looped(&harness), (Some((4.0, 20.0)), true));
}

#[test]
fn a_click_on_the_ruler_moves_the_play_start_marker_on_the_grid() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut harness = arrangement_app_with_engine(&mut renderer);
    let monitor = renderer.monitor();
    let ruler = harness.get_by_label("Ruler").rect();
    // 8 points a beat by default, so the grid is a bar: 130 points in is beat 16.25, bar 5.
    let at = egui::pos2(ruler.left() + 130.0, ruler.center().y);
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run();
    render_a_block(&mut renderer);
    assert_eq!(monitor.start_beat(), 16.0);
    assert!(!monitor.running());

    // Play starts there; Stop goes back to it, as the setting says by default.
    harness.get_by_label("Play").click();
    harness.run();
    render_a_block(&mut renderer);
    assert!(monitor.running() && monitor.beat() >= 16.0);
    for _ in 0..400 {
        render_a_block(&mut renderer);
    }
    harness.get_by_label("Stop").click();
    // While playing the window repaints on its own: step it instead of running it to rest.
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!((monitor.running(), monitor.start_beat(), monitor.beat()), (false, 16.0, 16.0));

    // With Stop set to stay, the marker moves to where it stopped.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    harness.run();
    harness.get_by_label("Settings page: Arrangement").click();
    harness.run();
    harness.get_by_label("Playhead after Stop: Stay").click();
    harness.run();
    assert_eq!(
        harness.state_mut().take_changed_settings().map(|s| s.stop),
        Some(suhina_ui::settings::StopReturn::Here)
    );
    harness.get_by_label("Close settings").click();
    harness.run();
    harness.get_by_label("Play").click();
    harness.run();
    for _ in 0..375 {
        render_a_block(&mut renderer);
    }
    harness.get_by_label("Stop").click();
    // While playing the window repaints on its own: step it instead of running it to rest.
    harness.run_steps(2);
    render_a_block(&mut renderer);
    // 375 blocks of 64 frames at 120 bpm are one beat, and the blocks around Play and Stop.
    assert!((monitor.start_beat() - 17.0).abs() < 0.03, "{}", monitor.start_beat());
}

#[test]
fn play_starts_from_the_selected_clip_as_the_setting_says() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut harness = arrangement_app_with_engine(&mut renderer);
    let monitor = renderer.monitor();
    let stop = |harness: &mut Harness<'static, App>, renderer: &mut suhina_engine::Renderer| {
        harness.get_by_label("Stop").click();
        harness.run_steps(2);
        render_a_block(renderer);
    };

    // By default Where Play starts the selected clip: picked whole, by its name bar.
    click_name_bar(&mut harness, "Clip Beat B on Drums at bar 17");
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!((monitor.running(), monitor.start_beat()), (true, 64.0));
    stop(&mut harness, &mut renderer);

    // With Play from set to the selected clip, Space and the Play button start there too.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    harness.run();
    harness.get_by_label("Settings page: Arrangement").click();
    harness.run();
    harness.get_by_label("Play from: Marker").click();
    harness.run();
    harness.get_by_label("Play from: Selected clip").click();
    harness.run();
    assert_eq!(
        harness.state_mut().take_changed_settings().map(|s| s.play_from),
        Some(suhina_ui::settings::PlayFrom::Clip)
    );
    harness.get_by_label("Close settings").click();
    harness.run();
    click_name_bar(&mut harness, "Clip Beat A on Drums at bar 1");
    harness.key_press(Key::Space);
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!((monitor.running(), monitor.start_beat()), (true, 0.0));
    stop(&mut harness, &mut renderer);
    click_name_bar(&mut harness, "Clip Beat B on Drums at bar 17");
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!((monitor.running(), monitor.start_beat()), (true, 64.0));
    stop(&mut harness, &mut renderer);

    // A click in the body of the selected clip sets where play starts, the clip still picked:
    // two bars in (8 points a beat), Play starts there and not from the clip's start.
    let body = harness.get_by_label("Clip Beat B on Drums at bar 17").rect().left_center() + egui::vec2(64.0, 0.0);
    harness.hover_at(body);
    harness.run();
    harness.drag_at(body);
    harness.drop_at(body);
    harness.run_steps(2);
    assert!(harness.state().arrangement().selected_clip().is_some(), "the clip stays picked");
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!((monitor.running(), monitor.start_beat()), (true, 72.0));
    stop(&mut harness, &mut renderer);

    // In the Launcher view the selection is not shown, so Where Play starts the marker; stopping
    // again first puts the marker at the beginning.
    stop(&mut harness, &mut renderer);
    assert_eq!(monitor.start_beat(), 0.0);
    harness.get_by_label("Launcher view").click();
    harness.run();
    harness.key_press(Key::Space);
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!((monitor.running(), monitor.start_beat()), (true, 0.0));
}

#[test]
fn a_click_on_the_ruler_after_picking_a_clip_is_where_play_starts() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut harness = arrangement_app_with_engine(&mut renderer);
    let monitor = renderer.monitor();
    let stop = |harness: &mut Harness<'static, App>, renderer: &mut suhina_engine::Renderer| {
        harness.get_by_label("Stop").click();
        harness.run_steps(2);
        render_a_block(renderer);
    };
    let ruler_click = |harness: &mut Harness<'static, App>| {
        let ruler = harness.get_by_label("Ruler").rect();
        // 8 points a beat by default, so the grid is a bar: 130 points in is beat 16.25, bar 5.
        let at = egui::pos2(ruler.left() + 130.0, ruler.center().y);
        harness.hover_at(at);
        harness.run();
        harness.drag_at(at);
        harness.drop_at(at);
        harness.run();
    };

    // The clip picked whole, then the ruler clicked: Play and Space start at the ruler's beat,
    // the clip still picked (the regression: they went back to the clip's start).
    click_name_bar(&mut harness, "Clip Beat B on Drums at bar 17");
    render_a_block(&mut renderer);
    ruler_click(&mut harness);
    render_a_block(&mut renderer);
    assert_eq!(monitor.start_beat(), 16.0);
    assert!(harness.state().arrangement().selected_clip().is_some(), "the clip stays picked");
    harness.key_press(Key::Space);
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!((monitor.running(), monitor.start_beat()), (true, 16.0));
    stop(&mut harness, &mut renderer);
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!((monitor.running(), monitor.start_beat()), (true, 16.0));
    stop(&mut harness, &mut renderer);

    // Its name bar clicked again, play starts from the clip once more.
    click_name_bar(&mut harness, "Clip Beat B on Drums at bar 17");
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!((monitor.running(), monitor.start_beat()), (true, 64.0));
}

#[test]
fn arrangement_headers_turn_tracks_off() {
    let mut harness = arrangement_app();
    harness.get_by_label("Turn Keys off").click();
    harness.run();
    assert_eq!(harness.state().session().map(|s| s.project().channels[2].mute), Some(true));
    assert!(harness.query_by_label("Keys volume").is_some());
    assert!(harness.query_by_label("Keys pan").is_some());
}

#[test]
fn ctrl_t_adds_an_audio_track_and_ctrl_shift_t_a_midi_one() {
    let mut harness = window(demo_app());
    // (audio tracks, MIDI tracks)
    let kinds = |h: &Harness<'static, App>| {
        let p = h.state().session().unwrap().project();
        (p.tracks.iter().filter(|t| t.content.audio).count(), p.tracks.iter().filter(|t| t.content.notes).count())
    };
    let (audio, midi) = kinds(&harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::T);
    harness.run();
    assert_eq!(kinds(&harness), (audio + 1, midi), "Ctrl+T: an audio track");
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::T);
    harness.run();
    assert_eq!(kinds(&harness), (audio + 1, midi + 1), "Ctrl+Shift+T: a MIDI track");
}

#[test]
fn a_tall_header_routes_its_track_into_a_group() {
    struct Arrangement {
        timeline: Timeline,
        state: ArrangementViewState,
        actions: Vec<Action>,
    }
    let mut state = ArrangementViewState::default();
    state.set_lane_height(suhina_engine::model::TrackId(2), 90.0);
    let view = Arrangement { timeline: Timeline::build(&project_with_a_group(), None), state, actions: Vec::new() };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(SIZE).build_ui_state(
        |ui, v: &mut Arrangement| arrangement_view::show(ui, &v.timeline, &mut v.state, &mut v.actions),
        view,
    );
    theme::install(&harness.ctx);
    harness.run();
    // Only the tall lane shows its output.
    assert_eq!(harness.query_all_by_label_contains("output:").count(), 1);
    harness.get_by_label("Bass output: Main").click();
    harness.run();
    harness.get_by_label("Group").click();
    harness.run();
    assert_eq!(harness.state().actions, [Action::new("track.setOutput", json!({ "track": 2, "to": 20 }))]);
}

#[test]
fn selected_tracks_group_with_ctrl_g() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run();
    assert_eq!(names(&harness)[..3], ["Group", "Drums", "Bass"]);
    assert!(harness.query_by_label("Track Group").is_some());
}

#[test]
fn shift_clicking_a_header_takes_the_run_of_tracks_between() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Keys").click_modifiers(Modifiers::SHIFT);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run();
    assert_eq!(names(&harness)[..4], ["Group", "Drums", "Bass", "Keys"]);
}

/// With several tracks selected, the track menu's Assign track color to all clips gives every
/// selected track's clips their track's color back, not only the clicked one's, in one undo step.
#[test]
fn assign_track_color_to_all_clips_acts_on_every_selected_track() {
    let mut harness = arrangement_app();
    let own_colors = |h: &Harness<'static, App>| -> Vec<bool> {
        h.state()
            .session()
            .map(|s| {
                let p = s.project();
                ["Drums", "Bass"]
                    .iter()
                    .map(|name| {
                        let track = p.tracks.iter().find(|t| t.name == *name).map(|t| t.id);
                        p.arrangement
                            .lanes
                            .iter()
                            .find(|l| l.track == track)
                            .is_some_and(|l| l.clips.iter().any(|c| c.color.is_some()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    for name in ["Drums", "Bass"] {
        harness.state_mut().run(&Action::new("clip.setColor", json!({ "track": name, "color": "#123456" })));
    }
    harness.run();
    assert_eq!(own_colors(&harness), [true, true]);
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::SHIFT);
    harness.run();
    harness.get_by_label("Track Bass").click_secondary();
    harness.run();
    harness.get_by_label("Assign track color to all clips").click();
    harness.run();
    assert_eq!(own_colors(&harness), [false, false], "both tracks' clips");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(own_colors(&harness), [true, true], "one undo step");
}

/// With several tracks selected, the track menu's Assign track name to clips names every selected
/// track's clips after their own track, not only the clicked one's, in one undo step.
#[test]
fn assign_track_name_to_clips_acts_on_every_selected_track() {
    let mut harness = arrangement_app();
    // Whether every clip of Drums, and of Bass, is named after its track.
    let named = |h: &Harness<'static, App>| -> Vec<bool> {
        h.state()
            .session()
            .map(|s| {
                let p = s.project();
                ["Drums", "Bass"]
                    .iter()
                    .map(|name| {
                        let track = p.tracks.iter().find(|t| t.name == *name).map(|t| t.id);
                        p.arrangement.lanes.iter().find(|l| l.track == track).is_some_and(|l| {
                            !l.clips.is_empty()
                                && l.clips
                                    .iter()
                                    .all(|c| p.content(c.content).is_some_and(|content| content.name == *name))
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    assert_eq!(named(&harness), [false, false], "the demo's clips have names of their own");
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::SHIFT);
    harness.run();
    harness.get_by_label("Track Bass").click_secondary();
    harness.run();
    harness.get_by_label("Assign track name to clips").click();
    harness.run();
    assert_eq!(named(&harness), [true, true], "both tracks' clips");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(named(&harness), [false, false], "one undo step");
}

/// How many arrangement clips each of the first four tracks has.
fn clip_counts(h: &Harness<'static, App>) -> Vec<usize> {
    h.state()
        .session()
        .map(|s| {
            let p = s.project();
            p.tracks
                .iter()
                .filter_map(|t| p.arrangement.lanes.iter().find(|l| l.track == Some(t.id)))
                .map(|l| l.clips.len())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn shift_clicking_a_clip_takes_the_run_between_and_the_key_mutes_it() {
    let mut harness = arrangement_app();
    harness.get_by_label("Clip Beat A on Drums at bar 1").click();
    harness.run();
    harness.get_by_label("Clip Beat B on Drums at bar 17").click_modifiers(Modifiers::SHIFT);
    harness.run();
    // The run from bar 1 to bar 17 on Drums: the first two clips, and no others.
    harness.key_press(Key::Num0);
    harness.run();
    let muted: Vec<bool> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.enabled).collect())
        .unwrap_or_default();
    assert_eq!(muted, [false, false, true, true], "the run went quiet, the rest plays on");

    // The same key again turns the selection back on.
    harness.key_press(Key::Num0);
    harness.run();
    let back: Vec<bool> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.enabled).collect())
        .unwrap_or_default();
    assert_eq!(back, [true, true, true, true]);
}

#[test]
fn ctrl_clicking_adds_a_clip_and_cut_takes_the_selection_in_one_step() {
    let mut harness = arrangement_app();
    let before = clip_counts(&harness);
    harness.get_by_label("Clip Beat A on Drums at bar 1").click();
    harness.run();
    harness.get_by_label("Clip Beat B on Drums at bar 17").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    assert_eq!(clip_counts(&harness)[0], before[0] - 2, "both clicked clips went together");

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(clip_counts(&harness), before, "one undo brings both back");
}

#[test]
fn select_all_and_delete_clear_the_arrangement_in_one_step() {
    let mut harness = arrangement_app();
    let before = clip_counts(&harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(clip_counts(&harness).iter().all(|n| *n == 0), "{:?}", clip_counts(&harness));

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(clip_counts(&harness), before, "one undo brings the whole arrangement back");
}

#[test]
fn a_clips_menu_mutes_the_clip_it_fell_on() {
    let mut harness = arrangement_app();
    harness.get_by_label("Clip Beat A on Drums at bar 1").click_secondary();
    harness.run();
    harness.get_by_label_contains("Mute").click();
    harness.run();
    assert!(!harness.state().session().is_some_and(|s| s.project().arrangement.lanes[0].clips[0].enabled));

    // With the clip off, the menu offers to turn it back on.
    harness.get_by_label("Clip Beat A on Drums at bar 1").click_secondary();
    harness.run();
    assert!(harness.query_by_label_contains("Unmute").is_some());
}

#[test]
fn a_groups_fold_triangle_hides_its_tracks_and_draws_their_clips_on_its_row() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run();
    assert!(harness.query_by_label("Track Drums").is_some(), "a group's tracks keep their lanes");

    harness.get_by_label("Fold Group").click();
    harness.run();
    assert!(harness.query_by_label("Track Group").is_some(), "the group keeps its row");
    assert!(harness.query_by_label("Track Drums").is_none(), "folding takes its tracks' lanes away");
    assert!(harness.query_by_label("Track Bass").is_none());
    // The group's row draws every track inside it as a thin row of its clips' marks, so it shows
    // how much is in there and where; the clips themselves are picked once it is unfolded.
    assert!(harness.query_by_label_contains("Clip Walk on Bass").is_none(), "marks, not clips to pick");

    harness.get_by_label("Unfold Group").click();
    harness.run();
    assert!(harness.query_by_label("Track Drums").is_some(), "unfolding brings the lanes back");
}

#[test]
fn menus_delete_a_track_and_duplicate_a_clip() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Keys").click_secondary();
    harness.run();
    harness.get_by_label("Delete track").click();
    harness.run();
    assert!(!names(&harness).contains(&"Keys".to_string()));

    let clips =
        |h: &Harness<'static, App>| h.state().session().map_or(0, |s| s.project().arrangement.lanes[0].clips.len());
    let before = clips(&harness);
    harness.get_by_label("Clip Fill on Drums at bar 29").click_secondary();
    harness.run();
    // "Duplicate", not "Duplicate linked".
    harness.get_by(|n| n.label().is_some_and(|l| l.starts_with("Duplicate") && !l.contains("linked"))).click();
    harness.run();
    // The copy sits after Fill and shortens the clip it lands on, so there is one more clip.
    assert_eq!(clips(&harness), before + 1);
    let fill_copies = harness.state().session().map_or(0, |s| {
        s.project().arrangement.lanes[0].clips.iter().filter(|c| c.start == 128.0 && c.length == 16.0).count()
    });
    assert_eq!(fill_copies, 1, "the copy of Fill sits at bar 33");
}

#[test]
fn dragging_a_header_moves_the_track() {
    let mut harness = arrangement_app();
    let from = harness.get_by_label("Track Vox").rect().center();
    // Target the upper half of the first track, independent of lane height.
    let drums = harness.get_by_label("Track Drums").rect();
    let to = egui::pos2(from.x, drums.top() + drums.height() * 0.2);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from - egui::vec2(0.0, 40.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    assert_eq!(names(&harness)[..4], ["Vox", "Drums", "Bass", "Keys"]);
}

fn parent_name(h: &Harness<'static, App>, name: &str) -> Option<String> {
    let session = h.state().session()?;
    let p = session.project();
    let parent = p.tracks.iter().find(|t| t.name == name)?.parent?;
    p.track(parent).map(|t| t.name.clone())
}

#[test]
fn groups_nest_fold_and_take_tracks_from_the_menu_and_by_dragging() {
    let mut harness = arrangement_app();
    // Drums into a group, and that group into another.
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run();
    harness.get_by_label("Track Group").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run();
    assert_eq!(names(&harness)[..3], ["Group", "Group", "Drums"]);
    assert_eq!(parent_name(&harness, "Drums").as_deref(), Some("Group"));

    // Ancestor bands stay aligned while each deeper level becomes thinner.
    let groups: Vec<_> = harness.get_all_by_label("Group color").map(|node| node.rect()).collect();
    let drums = harness.get_by_label("Drums color").rect();
    assert_eq!(groups.len(), 2);
    assert_eq!((groups[0].width(), groups[1].width(), drums.width()), (6.0, 4.0, 3.0));
    let inward = |rect: egui::Rect| {
        if harness.state().arrangement().headers_left { -rect.right() } else { rect.left() }
    };
    assert_eq!(inward(groups[1]) - inward(groups[0]), 8.0);
    assert_eq!(inward(drums) - inward(groups[1]), 6.0);

    // Keys into the outer group from its menu.
    harness.get_by_label("Track Keys").click_secondary();
    harness.run();
    harness.get_by_label_contains("Move into group").click();
    harness.run();
    // The submenu's first entry, the outer group; the menu's own Group (Ctrl+G) comes before it.
    harness.get_all_by_label("Group").nth(1).unwrap().click();
    harness.run();
    assert!(parent_name(&harness, "Keys").is_some());

    // Folding the outer group hides everything inside it; unfolding shows it again.
    assert_eq!(harness.query_all_by_label("Fold Group").count(), 2);
    harness.get_all_by_label("Fold Group").next().unwrap().click();
    harness.run();
    assert!(harness.query_by_label("Track Drums").is_none());
    assert!(harness.query_by_label("Track Keys").is_none());
    assert_eq!(harness.query_all_by_label("Track Group").count(), 1);
    harness.get_by_label("Unfold Group").click();
    harness.run();
    assert!(harness.query_by_label("Track Drums").is_some());

    // Keys out of its group again, from its menu.
    harness.get_by_label("Track Keys").click_secondary();
    harness.run();
    harness.get_by_label("Move out of group").click();
    harness.run();
    assert_eq!(parent_name(&harness, "Keys"), None);
    assert_eq!(harness.state().session().map(|s| s.project().validate()), Some(Ok(())));
}

#[test]
fn dragging_a_header_into_a_group_header_puts_the_track_in_the_group() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run();
    let from = harness.get_by_label("Track Vox").rect().center();
    let group = harness.get_by_label("Track Group").rect();
    // The middle of the group's header is inside, even when it is folded.
    let to = egui::pos2(from.x, group.center().y);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from - egui::vec2(0.0, 40.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    assert_eq!(names(&harness)[..3], ["Group", "Vox", "Drums"]);
    assert_eq!(parent_name(&harness, "Vox").as_deref(), Some("Group"));
}

/// The same gesture in both views, with every combination of group/folder, open/folded,
/// and single/multiple selection.
#[test]
fn headers_move_selected_tracks_into_open_and_folded_containers_in_both_views() {
    for arrangement in [false, true] {
        for folder in [false, true] {
            for folded in [false, true] {
                for multiple in [false, true] {
                    let mut session = Session::new(demo_project());
                    session
                        .execute(
                            if folder { "track.folder" } else { "track.group" },
                            &json!({"tracks": ["Drums"], "name": "Container"}),
                        )
                        .unwrap();
                    let before = session.project().clone();
                    let mut app = demo_app();
                    app.set_session(session, &[]);
                    let mut harness = window(app);
                    if arrangement {
                        harness.get_by_label("Arrangement view").click();
                        harness.run();
                    }
                    if folded {
                        harness.get_by_label("Fold Container").click();
                        harness.run();
                    }
                    harness.get_by_label("Track Vox").click();
                    harness.run();
                    if multiple {
                        harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
                        harness.run();
                    }
                    let from = harness.get_by_label("Track Vox").rect().center();
                    let to = harness.get_by_label("Track Container").rect().center();
                    harness.hover_at(from);
                    harness.run();
                    harness.drag_at(from);
                    harness.step();
                    harness.hover_at(to);
                    harness.step();
                    harness.drop_at(to);
                    harness.run();
                    assert_eq!(
                        parent_name(&harness, "Vox").as_deref(),
                        Some("Container"),
                        "arrangement={arrangement}, folder={folder}, folded={folded}, multiple={multiple}"
                    );
                    if multiple {
                        assert_eq!(parent_name(&harness, "Bass").as_deref(), Some("Container"));
                        assert_eq!(names(&harness)[..5], ["Container", "Bass", "Vox", "Drums", "Keys"]);
                    } else {
                        assert_eq!(parent_name(&harness, "Bass"), None);
                        assert_eq!(names(&harness)[..5], ["Container", "Vox", "Drums", "Bass", "Keys"]);
                    }
                    assert_eq!(
                        harness.query_by_label("Track Vox").is_none(),
                        folded,
                        "dropping inside preserves the container's fold state"
                    );
                    let moved = harness.state().session().unwrap().project().clone();
                    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
                    harness.run();
                    assert_eq!(harness.state().session().unwrap().project(), &before);
                    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
                    harness.run();
                    assert_eq!(harness.state().session().unwrap().project(), &moved);
                }
            }
        }
    }
}

#[test]
fn container_headers_have_wide_fold_targets_and_double_click_toggles_them() {
    for arrangement in [false, true] {
        for folder in [false, true] {
            let mut session = Session::new(demo_project());
            session
                .execute(
                    if folder { "track.folder" } else { "track.group" },
                    &json!({"tracks": ["Drums"], "name": "Container"}),
                )
                .unwrap();
            let before = session.project().clone();
            let mut app = demo_app();
            app.set_session(session, &[]);
            let mut harness = window_with_step(app, 1.0 / 60.0);
            if arrangement {
                harness.get_by_label("Arrangement view").click();
                harness.run();
            }
            let target = harness.get_by_label("Fold Container").rect();
            assert!(target.width() >= 20.0, "{target:?}");
            // The button's margin works, not just the tiny painted triangle in the center.
            let edge = egui::pos2(target.left() + 1.0, target.center().y);
            harness.hover_at(edge);
            harness.run();
            harness.drag_at(edge);
            harness.drop_at(edge);
            harness.run();
            assert!(harness.query_by_label("Track Drums").is_none());
            let at = harness.get_by_label("Track Container").rect().center();
            double_click_at(&mut harness, at);
            assert!(harness.query_by_label("Track Drums").is_some());
            double_click_at(&mut harness, at);
            assert!(harness.query_by_label("Track Drums").is_none());
            assert_eq!(
                harness.state().session().unwrap().project(),
                &before,
                "folding is view state, not a project edit"
            );
        }
    }
}

#[test]
fn container_disclosure_uses_the_full_inner_edge_and_leaves_the_color_band_separate() {
    struct Arrangement {
        timeline: Timeline,
        state: ArrangementViewState,
        actions: Vec<Action>,
    }
    for headers_left in [false, true] {
        for folder in [false, true] {
            let mut session = Session::new(demo_project());
            session
                .execute(
                    if folder { "track.folder" } else { "track.group" },
                    &json!({"tracks": ["Drums"], "name": "Container"}),
                )
                .unwrap();
            let container = session.project().tracks.iter().find(|t| t.name == "Container").unwrap().id;
            let mut state = ArrangementViewState::default();
            state.headers_left = headers_left;
            state.set_lane_height(container, 160.0);
            let view = Arrangement { timeline: Timeline::build(session.project(), None), state, actions: Vec::new() };
            let mut harness = Harness::builder().allow_missing_glyphs().with_size(SIZE).build_ui_state(
                |ui, v: &mut Arrangement| arrangement_view::show(ui, &v.timeline, &mut v.state, &mut v.actions),
                view,
            );
            theme::install(&harness.ctx);
            harness.run();
            let header = harness.get_by_label("Track Container").rect();
            let target = harness.get_by_label("Fold Container").rect();
            let color = harness.get_by_label("Container color").rect();
            assert!((target.top() - header.top()).abs() <= 1.0, "{target:?} / {header:?}");
            assert!((target.bottom() - header.bottom()).abs() <= 1.0, "{target:?} / {header:?}");
            assert_eq!(target.center().x > header.center().x, headers_left);
            assert!(!target.intersects(color), "the color strip keeps its own action");
            // Exercise the entire gutter, well away from the small glyph at the top.
            for fraction in [0.08, 0.5, 0.92] {
                let at = egui::pos2(target.center().x, target.top() + target.height() * fraction);
                for folded in [true, false] {
                    harness.hover_at(at);
                    harness.run();
                    harness.drag_at(at);
                    harness.drop_at(at);
                    harness.run();
                    assert_eq!(harness.query_by_label("Track Drums").is_none(), folded);
                }
            }
            assert!(harness.state().actions.is_empty(), "folding is view state");
            harness.get_by_label("Container color").click();
            harness.run();
            assert!(harness.query_by_label("More colors").is_some(), "the strip opens the color menu");
            assert!(harness.query_by_label("Track Drums").is_some(), "color selection does not fold");
        }
    }
}

#[test]
fn dragging_an_audio_clips_gain_sets_it() {
    let mut harness = window(audio_app());
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let field = harness.get_by_label("Gain of Loop on Loop").rect().center();
    harness.hover_at(field);
    harness.run();
    harness.drag_at(field);
    harness.run();
    harness.hover_at(field - egui::vec2(0.0, 15.0));
    harness.run();
    harness.hover_at(field - egui::vec2(0.0, 30.0));
    harness.run();
    harness.drop_at(field - egui::vec2(0.0, 30.0));
    harness.run();
    let gain = harness.state().session().and_then(|s| {
        let clips = s.project().arrangement.lanes.iter().flat_map(|l| &l.clips);
        clips.into_iter().find(|c| c.content == suhina_engine::model::ContentId(300)).map(|c| c.audio.gain)
    });
    // 30 points up at 0.1 dB a point: +3 dB.
    assert!(gain.is_some_and(|g| (g - 1.4125).abs() < 1e-3), "{gain:?}");
}

/// A value set by a key in the middle of a gain drag stands: the drag lets go, and its release does
/// not bring the dragged value back (#1158).
#[test]
fn a_key_step_during_a_gain_drag_is_not_undone_by_its_release() {
    let mut harness = window(audio_app());
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let field = harness.get_by_label("Gain of Loop on Loop").rect().center();
    harness.hover_at(field);
    harness.run();
    harness.drag_at(field);
    harness.run();
    harness.hover_at(field - egui::vec2(0.0, 15.0));
    harness.run();
    harness.hover_at(field - egui::vec2(0.0, 30.0));
    harness.run();
    harness.key_press(Key::ArrowUp);
    harness.run();
    harness.drop_at(field - egui::vec2(0.0, 30.0));
    harness.run();
    let gain = harness.state().session().and_then(|s| {
        let clips = s.project().arrangement.lanes.iter().flat_map(|l| &l.clips);
        clips.into_iter().find(|c| c.content == suhina_engine::model::ContentId(300)).map(|c| c.audio.gain)
    });
    // The step is +1 dB from the clip's gain; the 3 dB the drag held is not committed after it.
    assert!(gain.is_some_and(|g| (g - 1.1220).abs() < 1e-3), "{gain:?}");
}

/// A value typed in the middle of a gain drag stands: the drag lets go, and its release does
/// not bring the dragged value back (#1158).
#[test]
fn a_typed_gain_during_a_gain_drag_is_not_undone_by_its_release() {
    let mut harness = window(audio_app());
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let field = harness.get_by_label("Gain of Loop on Loop").rect().center();
    harness.hover_at(field);
    harness.run();
    harness.drag_at(field);
    harness.run();
    harness.hover_at(field - egui::vec2(0.0, 15.0));
    harness.run();
    harness.hover_at(field - egui::vec2(0.0, 30.0));
    harness.run();
    harness.event(egui::Event::Text("2".into()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    harness.drop_at(field - egui::vec2(0.0, 30.0));
    harness.run();
    let gain = harness.state().session().and_then(|s| {
        let clips = s.project().arrangement.lanes.iter().flat_map(|l| &l.clips);
        clips.into_iter().find(|c| c.content == suhina_engine::model::ContentId(300)).map(|c| c.audio.gain)
    });
    // The 2 dB typed stands; the 3 dB the drag held is not committed after it.
    assert!(gain.is_some_and(|g| (g - 1.2589).abs() < 1e-3), "{gain:?}");
}

/// The Loop clip's fade-in and fade-out in the project.
fn loop_fades(harness: &Harness<'static, App>) -> Option<(f64, f64)> {
    let session = harness.state().session()?;
    let lane =
        session.project().arrangement.lanes.iter().find(|l| l.track == Some(suhina_engine::model::TrackId(30)))?;
    lane.clips.first().map(|clip| (clip.fade_in, clip.fade_out))
}

/// Drags the control labelled `label` sideways by `dx` points.
fn drag_sideways(harness: &mut Harness<'static, App>, label: &str, dx: f32) {
    let from = harness.get_by_label(label).rect().center();
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + egui::vec2(dx / 2.0, 0.0));
    harness.run();
    harness.hover_at(from + egui::vec2(dx, 0.0));
    harness.run();
    harness.drop_at(from + egui::vec2(dx, 0.0));
    harness.run();
}

#[test]
fn dragging_a_fade_handle_sets_the_fade_on_the_grid_and_a_double_click_removes_it() {
    let mut harness = window_with_step(audio_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    // The handles show on the selected clip.
    assert!(harness.query_by_label("Fade-in of Loop on Loop").is_none());
    harness.get_by_label("Clip Loop on Loop at bar 1").click();
    harness.run();

    // 8 points a beat and a bar grid at this zoom: 3 beats right ends the fade on bar 2.
    drag_sideways(&mut harness, "Fade-in of Loop on Loop", 24.0);
    assert_eq!(loop_fades(&harness), Some((4.0, 0.0)));
    // The fade-out, 3 beats left from the clip's end at beat 16: on bar 4, 4 beats long.
    drag_sideways(&mut harness, "Fade-out of Loop on Loop", -24.0);
    assert_eq!(loop_fades(&harness), Some((4.0, 4.0)));
    // Each drag is one undo step.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(loop_fades(&harness), Some((4.0, 0.0)));

    // A fade cannot reach past the other one: the fade-in stops where the clip has room.
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    harness.run();
    drag_sideways(&mut harness, "Fade-in of Loop on Loop", 200.0);
    assert_eq!(loop_fades(&harness), Some((12.0, 4.0)));

    // A double-click removes the fade.
    let handle = harness.get_by_label("Fade-in of Loop on Loop").rect().center();
    harness.hover_at(handle);
    harness.run();
    // Press and release in one frame each, a few frames apart: a double-click.
    for _ in 0..2 {
        harness.hover_at(handle);
        harness.drag_at(handle);
        harness.drop_at(handle);
        harness.step();
    }
    harness.run();
    assert_eq!(loop_fades(&harness), Some((0.0, 4.0)));
}

/// The Loop clip's fade-in shape and curve in the project.
fn loop_fade_in_curve(harness: &Harness<'static, App>) -> Option<suhina_engine::model::FadeCurve> {
    let session = harness.state().session()?;
    let lane =
        session.project().arrangement.lanes.iter().find(|l| l.track == Some(suhina_engine::model::TrackId(30)))?;
    lane.clips.first().map(|clip| clip.fade_in_curve)
}

/// A fade's menu resets it: no fade, its shape and curve the defaults (#916).
#[test]
fn a_fades_menu_resets_it() {
    use suhina_engine::model::{FadeCurve, FadeShape};
    let mut harness = window_with_step(audio_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness.get_by_label("Clip Loop on Loop at bar 1").click();
    harness.run();
    drag_sideways(&mut harness, "Fade-in of Loop on Loop", 24.0);
    harness.get_by_label("Fade-in of Loop on Loop").click_secondary();
    harness.run();
    harness.get_by_label("Equal power").click();
    harness.run();
    assert_eq!(loop_fade_in_curve(&harness), Some(FadeCurve { shape: FadeShape::EqualPower, curve: 0.0 }));
    harness.get_by_label("Fade-in of Loop on Loop").click_secondary();
    harness.run();
    harness.get_by_label("Reset fade").click();
    harness.run();
    assert_eq!(loop_fade_in_curve(&harness), Some(FadeCurve::default()));
    let fade_in = harness
        .state()
        .session()
        .and_then(|s| s.project().arrangement.lanes.iter().flat_map(|l| &l.clips).next().map(|c| c.fade_in));
    assert_eq!(fade_in, Some(0.0));
}

/// A fade's menu stays open on a clip that is only hovered, not selected: the menu opens under
/// the pointer, and the handles it belongs to stay while it is open.
#[test]
fn a_fades_menu_stays_open_on_a_clip_not_selected() {
    use suhina_engine::model::{FadeCurve, FadeShape};
    let mut harness = window_with_step(audio_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    // Hovered, not selected: the handles show while the pointer is over the clip.
    let clip = harness.get_by_label("Clip Loop on Loop at bar 1").rect();
    harness.hover_at(clip.center());
    harness.run();
    // Then onto the fade-in handle at the clip's corner, over the Edit gain envelope button's
    // edge, and a right-click: the handle takes it, and its menu stays while the pointer is on it.
    let handle = harness.get_by_label("Fade-in of Loop on Loop").rect().center();
    harness.hover_at(handle);
    harness.run();
    harness.get_by_label("Fade-in of Loop on Loop").click_secondary();
    harness.run();
    for _ in 0..10 {
        harness.step();
    }
    assert!(harness.query_by_label("Cosine").is_some(), "the shape menu is still open");
    harness.get_by_label("Cosine").click();
    harness.run();
    assert_eq!(loop_fade_in_curve(&harness), Some(FadeCurve { shape: FadeShape::Cosine, curve: 0.0 }));
}

/// A right-click on a fade handle picks the shape; the curve handle on the fade's line bends it
/// with a vertical drag and a double-click straightens it (#197).
#[test]
fn a_fades_shape_is_picked_from_its_menu_and_its_curve_dragged() {
    use suhina_engine::model::{FadeCurve, FadeShape};
    let mut harness = window_with_step(audio_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness.get_by_label("Clip Loop on Loop at bar 1").click();
    harness.run();
    // A 4-beat fade-in, 32 points wide: wide enough for a curve handle.
    drag_sideways(&mut harness, "Fade-in of Loop on Loop", 24.0);
    assert_eq!(loop_fade_in_curve(&harness), Some(FadeCurve::default()));

    harness.get_by_label("Fade-in of Loop on Loop").click_secondary();
    harness.run();
    harness.get_by_label("Equal power").click();
    harness.run();
    assert_eq!(loop_fade_in_curve(&harness), Some(FadeCurve { shape: FadeShape::EqualPower, curve: 0.0 }));

    // Down by 12 points: the handle follows the pointer, and the curve bends towards −.
    let handle = harness.get_by_label("Fade-in curve of Loop on Loop").rect();
    let from = handle.center();
    let to = from + egui::vec2(0.0, 12.0);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from.lerp(to, 0.5));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    let bent = loop_fade_in_curve(&harness).map(|c| c.curve).unwrap_or_default();
    assert!(bent < -0.05 && bent > -1.0, "{bent}");
    let now = harness.get_by_label("Fade-in curve of Loop on Loop").rect().center();
    assert!((now.y - to.y).abs() < 1.0, "the handle is at {now:?}, the pointer let go at {to:?}");
    assert_eq!(loop_fade_in_curve(&harness).map(|c| c.shape), Some(FadeShape::EqualPower));

    // A double-click sets the curve back to 0 (half a second after the drag, as a person would).
    let handle = harness.get_by_label("Fade-in curve of Loop on Loop").rect().center();
    for _ in 0..30 {
        harness.step();
    }
    for _ in 0..2 {
        harness.hover_at(handle);
        harness.drag_at(handle);
        harness.drop_at(handle);
        harness.step();
    }
    harness.run();
    assert_eq!(loop_fade_in_curve(&harness), Some(FadeCurve { shape: FadeShape::EqualPower, curve: 0.0 }));
}

#[test]
fn keys_copy_paste_and_delete_the_selected_clip() {
    let mut harness = arrangement_app();
    let spans = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| (c.start, c.length)).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    harness.get_by_label("Clip Fill on Drums at bar 29").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    // The copy lands right after Fill (bar 33) and shortens what it covers.
    assert!(spans(&harness).contains(&(128.0, 16.0)), "{:?}", spans(&harness));

    let before = spans(&harness).len();
    harness.get_by_label("Clip Beat A on Drums at bar 1").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(spans(&harness).len(), before - 1);
    assert!(!spans(&harness).contains(&(0.0, 64.0)));
}

/// The selection names a clip by its id (ADR 0025): when a clip before it moves away, the
/// selected clip's index changes, and the key still acts on the clip that was clicked.
#[test]
fn the_selected_clip_stays_selected_when_a_clip_before_it_moves() {
    let mut harness = arrangement_app();
    let drums = |h: &Harness<'static, App>| {
        h.state().session().map(|s| s.project().arrangement.lanes[0].clips.clone()).unwrap_or_default()
    };
    harness.get_by_label("Clip Fill on Drums at bar 29").click();
    harness.run();
    let fill = drums(&harness).iter().find(|c| c.start == 112.0).map(|c| c.id).unwrap();
    assert_eq!(harness.state().selected_clip(), Some((TrackId(1), fill)));
    let index = |h: &Harness<'static, App>| drums(h).iter().position(|c| c.id == fill);
    let before = index(&harness);

    // Beat A, the first clip on Drums, moves to the end: Fill is one place earlier on the lane.
    let beat_a = drums(&harness)[0].id;
    harness.state_mut().run(&Action::new("clip.move", json!({ "clip": beat_a.0, "start": 400 })));
    harness.run();
    assert_eq!(index(&harness), before.map(|i| i - 1));
    assert_eq!(harness.state().selected_clip(), Some((TrackId(1), fill)), "still Fill");

    // Delete takes away Fill, not the clip that is now where Fill was.
    harness.key_press(Key::Delete);
    harness.run();
    let left = drums(&harness);
    assert!(left.iter().all(|c| c.id != fill), "Fill is gone");
    assert!(left.iter().any(|c| c.id == beat_a), "Beat A is still there");
}

#[test]
fn paste_and_duplicate_keys_follow_the_midi_stacking_setting() {
    let spans = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| (c.start, c.length)).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    for key in [Key::V, Key::D] {
        let mut harness = arrangement_app();
        let settings = suhina_ui::settings::Settings { midi_stacking: true, ..Default::default() };
        let ctx = harness.ctx.clone();
        harness.state_mut().set_settings(&ctx, settings);
        harness.run();
        let before = spans(&harness);
        harness.get_by_label("Clip Beat B on Drums at bar 17").click();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, key);
        harness.run();
        // The copy of Beat B (bars 17-28) lies over Fill (bars 29-32), which keeps its span.
        let after = spans(&harness);
        assert!(after.contains(&(112.0, 48.0)), "{key:?}: {after:?}");
        assert_eq!(after.len(), before.len() + 1, "{key:?}: {after:?}");
        assert!(before.iter().all(|s| after.contains(s)), "{key:?}: {before:?} -> {after:?}");
    }
}

/// The audio ask is the three of them at once: the double-click makes the empty audio clip,
/// the menu's name field renames it, and the drag to another slot moves it, like a MIDI clip.
#[test]
fn an_audio_clip_renames_and_moves_like_a_midi_one() {
    let mut harness = window_with_step(demo_app_with_name_field(), 1.0 / 60.0);
    // An audio track and its empty clip, made with the double-click.
    harness.get_by_label("+ Audio track").click();
    harness.run();
    let at = harness.get_by_label("Stop 5 Audio (scene 1)").rect().center();
    double_click_at(&mut harness, at);
    harness.run();
    assert!(harness.query_by_label("Launch Audio clip on 5 Audio (scene 1)").is_some());

    // Renaming through the slot's menu: click into the field, select all, type, Enter.
    harness.get_by_label("Launch Audio clip on 5 Audio (scene 1)").click_secondary();
    harness.run();
    harness.get_by_label("Rename clip Audio clip").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.get_by_label("Rename clip Audio clip").type_text("Break");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.query_by_label("Launch Break on 5 Audio (scene 1)").is_some(), "the audio clip took the name");

    // Dragging it to the next scene moves it.
    let from = harness.get_by_label("Launch Break on 5 Audio (scene 1)").rect().center();
    let to = harness.get_by_label("Stop 5 Audio (scene 2)").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    assert!(harness.query_by_label("Launch Break on 5 Audio (scene 2)").is_some(), "the audio clip moved by drag");
    assert!(harness.query_by_label("Stop 5 Audio (scene 1)").is_some(), "the source emptied");
    assert!(
        matches!(harness.state().status(), Status::Done(text) if text.contains("Moved")),
        "{:?}",
        harness.state().status()
    );
}

#[test]
fn a_double_click_on_an_empty_spot_of_an_audio_lane_makes_a_clip_there() {
    let mut harness = window_with_step(demo_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    // An audio track next to the demo's MIDI ones; its empty lane shows in the arrangement.
    harness.get_by_label("+ Audio track").click();
    harness.run();
    assert!(harness.query_by_label("Lane 5 Audio").is_some(), "the lane is there");
    let at = harness.get_by_label("Lane 5 Audio").rect().center();
    double_click_at(&mut harness, at);
    let made = harness.state().session().and_then(|s| {
        s.project()
            .arrangement
            .lanes
            .iter()
            .find(|l| l.name == "# Audio")
            .map(|l| l.clips.len().max(1) == l.clips.len() && !l.clips.is_empty())
    });
    assert!(made.unwrap_or(false), "the empty audio clip is in the lane");
    // The made clip is selected; the detail area shows it.
    assert!(harness.query_all_by_label_contains("Audio clip").next().is_some(), "it is selected");
}

#[test]
fn a_double_click_on_an_empty_spot_of_a_midi_lane_makes_a_bar_long_clip_on_the_grid_and_selects_it() {
    let mut harness = window_with_step(demo_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let lane = harness.get_by_label("Lane Keys").rect();
    let clips: Vec<egui::Rect> = harness.query_all_by_label_contains(" on Keys at bar ").map(|n| n.rect()).collect();
    // The rightmost spot of the lane that no clip covers, a little into a bar (8 points a beat).
    let at = (0..200)
        .map(|i| egui::pos2(lane.right() - 12.0 - i as f32 * 8.0, lane.center().y))
        .find(|p| lane.contains(*p) && !clips.iter().any(|c| c.expand(2.0).contains(*p)))
        .unwrap();
    let count = |h: &Harness<'static, App>| {
        h.state().session().map_or(0, |s| {
            let p = s.project();
            let keys = p.tracks.iter().find(|t| t.name == "Keys").map(|t| t.id);
            p.arrangement.lanes.iter().filter(|l| l.track == keys).map(|l| l.clips.len()).sum::<usize>()
        })
    };
    let before = count(&harness);
    double_click_at(&mut harness, at);
    assert_eq!(count(&harness), before + 1);
    let session = harness.state().session().unwrap();
    let p = session.project();
    let keys = p.tracks.iter().find(|t| t.name == "Keys").map(|t| t.id).unwrap();
    let lane = p.arrangement.lanes.iter().find(|l| l.track == Some(keys)).unwrap();
    let made = lane.clips.iter().find(|c| p.content(c.content).is_some_and(|x| x.name == "MIDI clip")).unwrap();
    assert_eq!(made.length, 4.0, "one bar of 4/4");
    assert_eq!(made.start % 4.0, 0.0, "on the bar grid at this zoom: {}", made.start);
    assert_eq!(harness.state().selected_clip(), Some((keys, made.id)), "the new clip is selected");
}

#[test]
fn a_critical_command_from_the_window_is_backed_up_first() {
    let dir = crate::temp_dir::TempDir::new("ui-critical");
    let file = dir.join("Song.suhina");
    Session::new(demo_project()).save(&file, false).unwrap();
    let mut app = App::new();
    app.projects_mut().set_backup_folder(Some(dir.join("settings")));
    app.projects_mut().set_backup_settings(suhina_session::backup::Interval::Critical, true);
    app.set_session(Session::open(&file).unwrap().0, &[]);
    app.run(&Action::new("transport.setTempo", json!({ "bpm": 101 })));
    assert!(!dir.join(".backup").exists(), "an ordinary edit is not critical");
    let track = app.session().unwrap().project().tracks.first().unwrap().id.0;
    app.run(&Action::new("track.delete", json!({ "track": track })));
    let tracks = app.session().unwrap().project().tracks.len();
    // The backup thread finishes, and quitting is critical too: a second backup has the delete.
    assert!(app.finish_backups());
    let mut kept: Vec<usize> = std::fs::read_dir(dir.join(".backup"))
        .unwrap()
        .map(|e| Session::open(&e.unwrap().path()).unwrap().0.project().tracks.len())
        .collect();
    kept.sort();
    assert_eq!(kept, [tracks, tracks + 1]);
}

#[test]
fn escape_or_a_drop_on_nothing_leaves_the_project_alone() {
    let project = |h: &Harness<'static, App>| h.state().session().map(|s| s.project().clone());
    let mut harness = window(demo_app());
    let before = project(&harness);
    let from = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from + egui::vec2(0.0, 12.0));
    harness.step();
    harness.key_press(Key::Escape);
    harness.run();
    harness.drop_at(from + egui::vec2(0.0, 12.0));
    harness.run();
    assert_eq!(project(&harness), before);
    // Dropped back on its own slot, or on a track header: nothing either.
    for to in [from, harness.get_by_label("Track Keys").rect().center()] {
        harness.hover_at(from);
        harness.step();
        harness.drag_at(from);
        harness.step();
        harness.hover_at(from + egui::vec2(0.0, 12.0));
        harness.step();
        harness.hover_at(to);
        harness.step();
        harness.drop_at(to);
        harness.run();
        assert_eq!(project(&harness), before);
    }
}

#[test]
fn an_empty_rename_field_clears_the_clips_name() {
    let mut harness = window(demo_app_with_name_field());
    harness.get_by_label("Launch Walk on Bass (scene 2)").click_secondary();
    harness.run();
    harness.get_by_label("Rename clip Walk").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.key_press(Key::Backspace);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.query_by_label("Launch clip on Bass (scene 2)").is_some(), "the empty draft clears the name");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(harness.query_by_label("Launch Walk on Bass (scene 2)").is_some(), "the undo brings the name back");
}

#[test]
fn a_rename_draft_dies_with_its_menu() {
    let mut harness = window(demo_app_with_name_field());
    harness.get_by_label("Launch Walk on Bass (scene 2)").click_secondary();
    harness.run();
    harness.get_by_label("Rename clip Walk").click();
    harness.run();
    harness.get_by_label("Rename clip Walk").type_text("X");
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_label_contains("Rename clip").is_none(), "the menu closed");
    // Reopening starts from the name as it is now, not the typing that was never applied.
    harness.get_by_label("Launch Walk on Bass (scene 2)").click_secondary();
    harness.run();
    let field = harness.get_by_label("Rename clip Walk");
    assert_eq!(field.value().as_deref(), Some("Walk"), "the reopened field carries the name, not the stale draft");
}

#[test]
fn ctrl_r_on_an_arrangement_clip_edits_its_name_on_the_clip() {
    let mut harness = arrangement_app();
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    harness.get_by_label("Clip Beat B on Drums at bar 17").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
    harness.run();
    let field = harness.get_by_label("Clip name").rect();
    assert!((field.top() - clip.top()).abs() < 4.0, "the field is on the clip: {field:?} on {clip:?}");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.get_by_label("Clip name").type_text("Fill");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.query_by_label("Clip Fill on Drums at bar 17").is_some(), "renamed in place");
}

#[test]
fn dragging_one_of_several_selected_clips_moves_them_all() {
    let mut harness = arrangement_app();
    let starts = |h: &Harness<'static, App>| {
        h.state().session().map(|s| {
            s.project().arrangement.lanes.iter().flat_map(|l| l.clips.iter().map(|c| c.start)).collect::<Vec<_>>()
        })
    };
    let before = starts(&harness).unwrap();
    assert!(before.len() > 1);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    // Two bars later: 64 points at 8 points a beat.
    drag_clip(&mut harness, "Clip Beat B on Drums at bar 17", egui::vec2(64.0, 0.0));
    let after = starts(&harness).unwrap();
    let mut want: Vec<f64> = before.iter().map(|s| s + 8.0).collect();
    let mut got = after.clone();
    want.sort_by(f64::total_cmp);
    got.sort_by(f64::total_cmp);
    assert_eq!(got, want, "every selected clip moved by two bars");
}

#[test]
fn dragging_a_midi_clips_right_edge_makes_it_longer_on_the_grid() {
    let mut harness = arrangement_app();
    let beat_b = |h: &Harness<'static, App>| {
        let p = h.state().session().unwrap().project();
        let track = p.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id);
        let lane = p.arrangement.lanes.iter().find(|l| l.track == track).unwrap();
        lane.clips.iter().find(|c| (c.start - 64.0).abs() < 1e-6).map(|c| c.length).unwrap()
    };
    let before = beat_b(&harness);
    let edge = harness.get_by_label("Right edge of Beat B on Drums").rect().center();
    // One bar: 32 points at 8 points a beat.
    let to = edge + egui::vec2(32.0, 0.0);
    harness.hover_at(edge);
    harness.run();
    harness.drag_at(edge);
    harness.run();
    harness.hover_at(edge + egui::vec2(16.0, 0.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    assert_eq!(beat_b(&harness), before + 4.0, "a bar longer");
}

/// The length of Beat B on Drums, the clip from beat 64.
fn beat_b_length(h: &Harness<'static, App>) -> Option<f64> {
    let p = h.state().session()?.project();
    let track = p.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id);
    let lane = p.arrangement.lanes.iter().find(|l| l.track == track)?;
    lane.clips.iter().find(|c| (c.start - 64.0).abs() < 1e-6).map(|c| c.length)
}

/// Escape lets go of a drag under way: the edge's release then trims nothing (#1158).
#[test]
fn escape_cancels_a_clip_edge_drag() {
    let mut harness = arrangement_app();
    let before = beat_b_length(&harness).unwrap();
    let edge = harness.get_by_label("Right edge of Beat B on Drums").rect().center();
    let to = edge + egui::vec2(32.0, 0.0);
    harness.hover_at(edge);
    harness.run();
    harness.drag_at(edge);
    harness.run();
    harness.hover_at(edge + egui::vec2(16.0, 0.0));
    harness.run();
    assert!(harness.state().arrangement().gesture_under_way(), "the edge is being dragged");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().arrangement().gesture_under_way(), "Escape let go of it");
    // Moving on and letting go with the button still held from before does nothing.
    harness.hover_at(to);
    harness.run();
    assert!(!harness.state().arrangement().gesture_under_way(), "the held drag did not start again");
    harness.drop_at(to);
    harness.run();
    assert_eq!(beat_b_length(&harness), Some(before), "the clip kept its length");
}

/// A drag let go of while the Arrangement was not drawn (Tab to the Launcher view mid-drag) ends
/// without doing anything, and the next drag starts as usual (#1158).
#[test]
fn a_drag_released_out_of_sight_ends_and_the_next_one_starts() {
    let mut harness = arrangement_app();
    let before = beat_b_length(&harness).unwrap();
    let edge = harness.get_by_label("Right edge of Beat B on Drums").rect().center();
    let to = edge + egui::vec2(32.0, 0.0);
    harness.hover_at(edge);
    harness.run();
    harness.drag_at(edge);
    harness.run();
    harness.hover_at(edge + egui::vec2(16.0, 0.0));
    harness.run();
    harness.key_press(Key::Tab);
    harness.run();
    assert!(harness.query_by_label("Right edge of Beat B on Drums").is_none(), "the Launcher view is shown");
    harness.drop_at(to);
    harness.run();
    assert!(!harness.state().arrangement().gesture_under_way(), "the lost drag ended in the Launcher view");
    harness.key_press(Key::Tab);
    harness.run();
    assert_eq!(beat_b_length(&harness), Some(before), "its release did nothing");
    // A new drag of the edge trims the clip by a bar.
    harness.hover_at(edge);
    harness.run();
    harness.drag_at(edge);
    harness.run();
    harness.hover_at(edge + egui::vec2(16.0, 0.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    assert_eq!(beat_b_length(&harness), Some(before + 4.0), "a bar longer");
}

/// The clip is drawn at its new length from the frame the button comes up on. In the window the
/// trim runs after that frame is drawn, and the clip showed as it was before the drag for that
/// one frame; the test harness draws the frame again once the trim ran, so it can only check that
/// the clip ends where it was let go.
#[test]
fn a_released_clip_edge_stays_where_it_was_let_go() {
    let mut harness = arrangement_app();
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    let edge = harness.get_by_label("Right edge of Beat B on Drums").rect().center();
    let to = edge + egui::vec2(32.0, 0.0);
    harness.hover_at(edge);
    harness.run();
    harness.drag_at(edge);
    harness.run();
    harness.hover_at(edge + egui::vec2(16.0, 0.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    let body_ends = |h: &Harness<'static, App>| -> Vec<f32> {
        let mut out = Vec::new();
        for clipped in &h.output().shapes {
            let mut stack = vec![clipped.shape.clone()];
            while let Some(shape) = stack.pop() {
                match shape {
                    egui::Shape::Vec(inner) => stack.extend(inner),
                    egui::Shape::Rect(r)
                        if r.fill.a() > 0
                            && (r.rect.left() - clip.left()).abs() < 1.5
                            && (r.rect.top() - clip.top()).abs() < 1.5 =>
                    {
                        out.push(r.rect.right());
                    }
                    _ => {}
                }
            }
        }
        out
    };
    let dragged = body_ends(&harness).into_iter().fold(f32::MIN, f32::max);
    harness.drop_at(to);
    harness.step();
    let released = body_ends(&harness).into_iter().fold(f32::MIN, f32::max);
    assert!((released - dragged).abs() < 1.5, "drawn at {released} the frame it was let go, {dragged} while dragged");
    assert!(released > clip.right() + 16.0, "not back at its old end {}", clip.right());
}

#[test]
fn ctrl_l_loops_the_time_selection_even_with_clips_in_it_selected() {
    let mut harness = arrangement_app();
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    // A selection rectangle from empty space before the clip into it picks the clip too.
    let ruler = harness.get_by_label("Ruler").rect();
    let (from, to) =
        (egui::pos2(clip.left() - 64.0, ruler.center().y), egui::pos2(clip.left() + 32.0, ruler.center().y));
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    let span = harness.state().arrangement().time_selection().map(|s| (s.start, s.end)).unwrap();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::L);
    harness.run();
    let transport = harness.state().session().unwrap().project().transport.clone();
    assert!(transport.loop_enabled);
    assert_eq!(transport.loop_range.map(|r| (r.start, r.end)), Some(span), "the loop is the selection");
}

/// Painting a time selection, along the ruler or over the lanes, moves the play start marker to
/// its start when the button goes up, so Play starts there (#937).
#[test]
fn a_painted_time_selection_moves_the_play_start_to_its_start() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut harness = arrangement_app_with_engine(&mut renderer);
    let monitor = renderer.monitor();
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    let ruler = harness.get_by_label("Ruler").rect();
    let mut paint = |harness: &mut Harness<'static, App>, y: f32, from: f32, to: f32| {
        let (from, to) = (egui::pos2(from, y), egui::pos2(to, y));
        harness.hover_at(from);
        harness.run();
        harness.drag_at(from);
        harness.run();
        harness.hover_at(to);
        harness.run();
        harness.drop_at(to);
        harness.run();
        render_a_block(&mut renderer);
        harness.state().arrangement().time_selection().map(|s| s.start).unwrap()
    };
    // Along the ruler, painted right to left: the start is the earlier edge.
    let start = paint(&mut harness, ruler.center().y, clip.right() - 33.0, clip.left() + 33.0);
    assert_eq!(monitor.start_beat(), start);
    assert!(start > 64.0, "{start}");
    // Over the lanes, from the empty space before the clip.
    let start = paint(&mut harness, clip.center().y, clip.left() - 64.0, clip.left() + 32.0);
    assert_eq!(monitor.start_beat(), start);
    assert!(start < 64.0, "{start}");
    // A clip picked whole, then a span painted on the ruler before it: Play starts at the span,
    // not at the clip still picked.
    click_name_bar(&mut harness, "Clip Beat B on Drums at bar 17");
    let start = paint(&mut harness, ruler.center().y, clip.left() - 96.0, clip.left() - 48.0);
    assert!(harness.state().arrangement().selected_clip().is_some(), "the clip stays picked");
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!((monitor.running(), monitor.start_beat()), (true, start));
}

/// Painted during playback, a time selection moves the marker and playback goes on where it is;
/// Select All afterwards makes the selection span every clip (#937).
#[test]
fn a_time_selection_painted_while_playing_moves_only_the_marker() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut harness = arrangement_app_with_engine(&mut renderer);
    let monitor = renderer.monitor();
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    let ruler = harness.get_by_label("Ruler").rect();
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    render_a_block(&mut renderer);
    let before = monitor.beat();
    let (from, to) =
        (egui::pos2(clip.left() - 96.0, ruler.center().y), egui::pos2(clip.left() - 48.0, ruler.center().y));
    harness.hover_at(from);
    harness.run_steps(2);
    harness.drag_at(from);
    harness.run_steps(2);
    harness.hover_at(to);
    harness.run_steps(2);
    harness.drop_at(to);
    harness.run_steps(2);
    render_a_block(&mut renderer);
    let start = harness.state().arrangement().time_selection().map(|s| s.start).unwrap();
    assert!(monitor.running());
    assert_eq!(monitor.start_beat(), start);
    assert!(monitor.beat() < start, "playback did not jump: {before} -> {}", monitor.beat());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run_steps(2);
    let all = harness.state().arrangement().time_selection().cloned().unwrap();
    assert!(all.start < start && all.end > all.start, "every clip's span: {} to {}", all.start, all.end);
    assert!(!harness.state().arrangement().selected_clips().is_empty(), "and the clips are picked");
}

#[test]
fn touching_a_short_clips_edge_with_a_coarse_grid_changes_nothing() {
    let mut harness = arrangement_app();
    let length = |h: &Harness<'static, App>| {
        let p = h.state().session().unwrap().project();
        let track = p.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id);
        let lane = p.arrangement.lanes.iter().find(|l| l.track == track).unwrap();
        lane.clips.iter().find(|c| (c.start - 64.0).abs() < 1e-6).map(|c| c.length).unwrap()
    };
    let before = length(&harness);
    let edge = harness.get_by_label("Right edge of Beat B on Drums").rect().center();
    // A press and a let-go two points along: the edge stays where it was.
    harness.hover_at(edge);
    harness.run();
    harness.drag_at(edge);
    harness.run();
    harness.hover_at(edge + egui::vec2(2.0, 0.0));
    harness.run();
    harness.drop_at(edge + egui::vec2(2.0, 0.0));
    harness.run();
    assert_eq!(length(&harness), before);
}

#[test]
fn ctrl_dragging_a_clip_copies_it_and_leaves_the_original() {
    let mut harness = arrangement_app();
    let starts = |h: &Harness<'static, App>| {
        let p = h.state().session().unwrap().project();
        let track = p.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id);
        p.arrangement.lanes.iter().find(|l| l.track == track).unwrap().clips.iter().map(|c| c.start).collect::<Vec<_>>()
    };
    let before = starts(&harness);
    let from = harness.get_by_label("Clip Beat B on Drums at bar 17").rect().center_top() + egui::vec2(0.0, 6.0);
    let to = from + egui::vec2(256.0, 0.0);
    harness.hover_at(from);
    harness.run();
    // Ctrl (Cmd) held through the drag.
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + egui::vec2(128.0, 0.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::default()));
    harness.run();
    let after = starts(&harness);
    // (The copy replaces what it lands on, as a moved clip does.)
    assert!(after.contains(&64.0), "the original stays at bar 17: {before:?} -> {after:?}");
    assert!(after.contains(&96.0), "the copy is 8 bars later");
}

#[test]
fn a_drag_on_the_ruler_selects_time_and_delete_removes_only_what_is_inside() {
    let mut harness = arrangement_app();
    let drums = |h: &Harness<'static, App>| {
        h.state().session().map(|s| {
            let p = s.project();
            let track = p.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id);
            p.arrangement
                .lanes
                .iter()
                .find(|l| l.track == track)
                .map(|l| l.clips.iter().map(|c| (c.start, c.length)).collect::<Vec<_>>())
        })
    };
    let before = drums(&harness).flatten().unwrap();
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    let ruler = harness.get_by_label("Ruler").rect();
    // One bar into the clip to one bar before its end, on the bar grid (32 points a bar).
    let (from, to) =
        (egui::pos2(clip.left() + 33.0, ruler.center().y), egui::pos2(clip.right() - 33.0, ruler.center().y));
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    assert!(harness.state().arrangement().time_selection().is_some(), "the ruler's drag selected time");
    harness.key_press(Key::Delete);
    harness.run();
    let after = drums(&harness).flatten().unwrap();
    assert_eq!(after.len(), before.len() + 1, "the clip split around the gap: {before:?} -> {after:?}");
    let total = |c: &[(f64, f64)]| c.iter().map(|(_, l)| l).sum::<f64>();
    assert!(total(&after) < total(&before), "the inside went");
}

#[test]
fn ctrl_r_after_a_header_click_renames_the_track_in_its_header() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Bass").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
    harness.run();
    assert!(harness.query_by_label("Track name").is_some(), "Ctrl+R edits the track's name");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.get_by_label("Track name").type_text("Sub");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    let names: Vec<String> =
        harness.state().session().unwrap().project().tracks.iter().map(|t| t.name.clone()).collect();
    assert!(names.contains(&"Sub".to_string()) && !names.contains(&"Bass".to_string()), "{names:?}");
}

#[test]
fn ctrl_r_with_several_clips_selected_renames_them_all() {
    let mut harness = arrangement_app();
    harness.get_by_label("Clip Beat B on Drums at bar 17").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    let count = harness.state().arrangement().selected_clips().len();
    assert!(count > 1, "Ctrl+A selects several");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.get_by_label("Clip name").type_text("Same");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    let project = harness.state().session().unwrap().project().clone();
    let named = project
        .arrangement
        .lanes
        .iter()
        .flat_map(|l| &l.clips)
        .filter(|c| project.contents.iter().any(|x| x.id == c.content && x.name == "Same"))
        .count();
    assert_eq!(named, count);
}

/// After a header click the edit keys act on tracks (#919): Ctrl+D duplicates the selected
/// tracks right after themselves, Ctrl+X cuts and Ctrl+V pastes them back.
#[test]
fn the_edit_keys_copy_cut_paste_and_duplicate_selected_tracks() {
    let mut harness = arrangement_app();
    let names = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().tracks.iter().map(|t| t.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::D);
    harness.run();
    assert_eq!(names(&harness)[..2], ["Drums", "Drums (2)"]);
    harness.get_by_label("Track Bass").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    assert!(!names(&harness).contains(&"Bass".to_string()), "{:?}", names(&harness));
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    let after = names(&harness);
    let drums = after.iter().position(|n| n == "Drums").unwrap();
    assert_eq!(after.get(drums + 1).map(String::as_str), Some("Bass"), "{after:?}");
}

/// A header click, then a time painted over the lanes: the edit keys act on the painted time,
/// not on the track (#1199). A header click after the paint gives them back to the tracks.
#[test]
fn a_time_painted_after_a_header_click_takes_the_edit_keys_from_the_track() {
    let mut harness = arrangement_app();
    let names = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().tracks.iter().map(|t| t.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let drums_length = |h: &Harness<'static, App>| {
        h.state().session().map_or(0.0, |s| {
            let p = s.project();
            let drums = p.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id);
            p.arrangement
                .lanes
                .iter()
                .filter(|l| l.track == drums)
                .flat_map(|l| &l.clips)
                .map(|c| c.length)
                .sum::<f64>()
        })
    };
    let before = names(&harness);
    let length = drums_length(&harness);
    harness.get_by_label("Track Drums").click();
    harness.run();
    assert!(harness.state().arrangement().track_focus);
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    let (from, to) = (egui::pos2(clip.left() - 64.0, clip.center().y), egui::pos2(clip.left() + 32.0, clip.center().y));
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    assert!(harness.state().arrangement().time_selection().is_some(), "time was painted");
    assert!(!harness.state().arrangement().track_focus, "the paint took the edit keys");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    assert_eq!(names(&harness), before, "no track was cut");
    assert!(drums_length(&harness) < length - 1e-6, "the painted time was cut out of the clip");
    // A header click afterwards: Ctrl+X cuts the track again (#919).
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    assert!(!names(&harness).contains(&"Drums".to_string()), "{:?}", names(&harness));
}

/// While playing, a click in a clip's body moves the play start marker and leaves playback
/// where it is; the ruler's seek waits for the next bar (#657).
#[test]
fn a_click_in_the_tracks_while_playing_moves_the_marker_not_playback() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut harness = arrangement_app_with_engine(&mut renderer);
    let monitor = renderer.monitor();
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    for _ in 0..10 {
        render_a_block(&mut renderer);
    }
    let body = harness.get_by_label("Clip Beat B on Drums at bar 17").rect().center();
    harness.hover_at(body);
    harness.run_steps(2);
    harness.drag_at(body);
    harness.drop_at(body);
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert!(monitor.running());
    assert!(monitor.beat() < 4.0, "playback goes on: {}", monitor.beat());
    assert!(monitor.start_beat() >= 64.0, "the marker moved: {}", monitor.start_beat());
    // The ruler's seek waits for the next bar of the launch quantisation (1 bar).
    let ruler = harness.get_by_label("Ruler").rect();
    let at = egui::pos2(ruler.left() + 130.0, ruler.center().y);
    harness.hover_at(at);
    harness.run_steps(2);
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run_steps(2);
    render_a_block(&mut renderer);
    assert_eq!(monitor.pending_jump(), Some(16.0));
    assert!(monitor.beat() < 4.0, "{}", monitor.beat());
}

/// While playing, Ctrl+E splits the clicked clip where it was clicked, not at the moving
/// playhead (#1186).
#[test]
fn ctrl_e_while_playing_splits_where_the_clip_was_clicked() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut harness = arrangement_app_with_engine(&mut renderer);
    let monitor = renderer.monitor();
    let starts = |h: &Harness<'static, App>| {
        h.state().session().map_or(Vec::new(), |s| {
            let p = s.project();
            let drums = p.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id);
            p.arrangement.lanes.iter().filter(|l| l.track == drums).flat_map(|l| &l.clips).map(|c| c.start).collect()
        })
    };
    let before = starts(&harness).len();
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    for _ in 0..10 {
        render_a_block(&mut renderer);
    }
    let body = harness.get_by_label("Clip Beat B on Drums at bar 17").rect().center();
    harness.hover_at(body);
    harness.run_steps(2);
    harness.drag_at(body);
    harness.drop_at(body);
    harness.run_steps(2);
    render_a_block(&mut renderer);
    harness.run_steps(2);
    let clicked = monitor.start_beat();
    assert!(clicked > 64.0, "the click put the marker in the clip: {clicked}");
    assert!(monitor.beat() < 64.0, "the playhead is elsewhere: {}", monitor.beat());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::E);
    harness.run_steps(2);
    let after = starts(&harness);
    assert_eq!(after.len(), before + 1, "the clip was split: {after:?}");
    assert!(after.iter().any(|s| (s - clicked).abs() < 1e-6), "cut at the clicked beat {clicked}: {after:?}");
}

/// After Delete or Ctrl+X the next track is selected, Ctrl+V pastes a cut track back, and a new
/// track is selected (#918, #919).
#[test]
fn delete_and_cut_select_the_next_track_and_ctrl_v_pastes_back() {
    let mut harness = arrangement_app();
    let names = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().tracks.iter().map(|t| t.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let selected = |h: &Harness<'static, App>| {
        h.state().session().and_then(|s| {
            let p = s.project();
            h.state().selected_tracks().first().and_then(|id| p.track(*id)).map(|t| t.name.clone())
        })
    };
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(selected(&harness).as_deref(), Some("Bass"));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    assert!(!names(&harness).contains(&"Bass".to_string()));
    assert_eq!(selected(&harness).as_deref(), Some("Keys"));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    let after = names(&harness);
    let keys = after.iter().position(|n| n == "Keys").unwrap();
    assert_eq!(after.get(keys + 1).map(String::as_str), Some("Bass"), "{after:?}");
    // A new track is selected.
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::T);
    harness.run();
    assert_eq!(selected(&harness).as_deref(), Some("# MIDI"));
}

/// The empty area below the tracks has a menu with the insert items and the track clipboard, and
/// a right-click on + Audio track inserts several tracks at once (#947).
#[test]
fn the_empty_area_menu_pastes_tracks_and_insert_multiple_adds_several() {
    let mut harness = arrangement_app();
    let count = |h: &Harness<'static, App>| h.state().session().map_or(0, |s| s.project().tracks.len());
    let before = count(&harness);
    harness.get_by_label("Empty space").click_secondary();
    harness.run();
    assert!(harness.query_by_label_contains("Insert MIDI track").is_some());
    harness.key_press(Key::Escape);
    harness.run();
    // Copy a track, then Paste from the empty area's menu.
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    harness.get_by_label("Empty space").click_secondary();
    harness.run();
    harness.get_by_label_contains("Paste").click();
    harness.run();
    assert_eq!(count(&harness), before + 1);
    // Insert multiple: four audio tracks in one go, one undo step.
    harness.get_by_label("+ Audio track").click_secondary();
    harness.run();
    harness.get_by_label("Insert").click();
    harness.run();
    assert_eq!(count(&harness), before + 5);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(count(&harness), before + 1);
}

/// A track with take lanes has a button in its header that hides and shows them, and a click on
/// a take puts its part on the track in the take's color (#953).
#[test]
fn the_take_lanes_button_hides_them_and_a_comped_part_takes_the_takes_color() {
    let mut project = demo_project();
    let drums = project.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id).unwrap();
    let clip = project
        .arrangement
        .lanes
        .iter()
        .find(|l| l.track == Some(drums))
        .and_then(|l| l.clips.first())
        .cloned()
        .unwrap();
    project.arrangement.takes.push(suhina_engine::model::TakeLane {
        track: drums,
        name: "Take 1".into(),
        clips: vec![suhina_engine::model::Clip { id: suhina_engine::model::ClipId::NONE, ..clip.clone() }],
        color: None,
    });
    project.assign_ids().unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    assert!(harness.query_by_label("Drums Take 1").is_some());
    harness.get_by_label("Hide take lanes of Drums").click();
    harness.run();
    assert!(harness.query_by_label("Drums Take 1").is_none());
    harness.get_by_label("Show take lanes of Drums").click();
    harness.run();
    // The track's clip is the take's own pass, so it reads as a part of Take 1 (#989). A click on
    // the take's clip comps it, colored: at the clip's own place on the row, the same as on the
    // track's lane.
    let lane = harness.get_by_label("Clip Drums Take 1 on Drums at bar 1").rect();
    let row = harness.get_by_label("Comp from Drums Take 1").rect();
    let at = egui::pos2(lane.center().x, row.center().y);
    harness.hover_at(at);
    harness.run();
    // One click takes nothing (a double-click takes the whole piece).
    let before = harness.state().session().map(|s| s.project().arrangement.lanes.clone());
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run();
    let after = harness.state().session().map(|s| s.project().arrangement.lanes.clone());
    assert_eq!(after, before, "a click takes nothing");
    // It picks the piece under it, for Delete.
    assert_eq!(harness.state().arrangement().take_selected, [(drums, 1, 0)], "the click picked the piece");
    // A drag across part of it puts that part on the track.
    let to = egui::pos2(lane.left() + lane.width() * 0.75, row.center().y);
    harness.drag_at(at);
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    let colored = harness.state().session().is_some_and(|s| {
        s.project()
            .arrangement
            .lanes
            .iter()
            .filter(|l| l.track == Some(drums))
            .flat_map(|l| &l.clips)
            .any(|c| c.color.is_some())
    });
    assert!(colored, "the comped part shows the take's color");
    // The part is still named after its take, and the take lane's menu recolors it.
    harness.get_by_label("Clip Drums Take 1 on Drums at bar 1");
    harness.get_by_label("Comp from Drums Take 1").click_secondary();
    harness.run();
    // Submenus: their buttons carry an arrow after the name.
    harness.get_by_label_contains("Recolor lane");
    assert_eq!(harness.query_all_by_label_contains("Recolor").count(), 2, "Recolor lane, and Recolor for the piece");
    harness.get_by_label("Delete take");
}

/// The rename field opens with the whole name selected, so typing replaces it (#916).
/// A rename in place starts from the name as it reads, the cursor after it and nothing selected:
/// what is typed goes on the end, and Escape leaves the name as it was.
#[test]
fn renaming_in_place_keeps_the_name_with_the_cursor_after_it() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Bass").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
    harness.run();
    harness.run();
    assert_eq!(harness.get_by_label("Track name").value().as_deref(), Some("Bass"), "the name as it reads");
    harness.event(egui::Event::Text(" Sub".into()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    let names = |harness: &Harness<'static, App>| -> Vec<String> {
        harness.state().session().unwrap().project().tracks.iter().map(|t| t.name.clone()).collect()
    };
    assert!(names(&harness).contains(&"Bass Sub".to_string()), "typed on the end: {:?}", names(&harness));
    harness.get_by_label("Track Bass Sub").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
    harness.run();
    harness.run();
    harness.event(egui::Event::Text(" Gone".into()));
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
    assert!(names(&harness).contains(&"Bass Sub".to_string()), "Escape leaves it: {:?}", names(&harness));
}

/// A click on the piano roll's ruler sets where playback starts, at that beat of the clip on the
/// arrangement (#951).
#[test]
fn a_click_on_the_piano_rolls_ruler_sets_where_playback_starts() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut harness = arrangement_app_with_engine(&mut renderer);
    let monitor = renderer.monitor();
    // The clip at bar 17 (beat 64), opened (a double-click): its piano roll in the detail area.
    open_clip(&mut harness, "Clip Beat B on Drums at bar 17");
    harness.run_steps(2);
    let ruler = harness.get_by_label("Piano roll ruler").rect();
    // Low on the ruler, under the loop row, a little in from the clip's start.
    let at = egui::pos2(ruler.left() + 40.0, ruler.bottom() - 3.0);
    harness.hover_at(at);
    harness.run_steps(2);
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run_steps(2);
    render_a_block(&mut renderer);
    let start = monitor.start_beat();
    assert!((64.0..72.0).contains(&start), "the marker is inside the clip: {start}");
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Play start at beat").is_some(), "and shows in the piano roll");
}

/// With the toolbar on, the tool keys choose the Arrangement's tools while it has the focus, and
/// the Erase tool deletes a clicked clip (#991).
#[test]
fn the_arrangement_toolbar_tools_act_on_clips_and_its_keys_choose_them() {
    let mut harness = arrangement_app();
    assert!(harness.query_by_label("Arrangement tool Erase").is_none(), "no toolbar by default");
    let mut settings = suhina_ui::settings::Settings::default();
    settings.view.arrangement_toolbar = true;
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    harness.get_by_label("Arrangement tool Select");
    // A click on an empty lane gives the view the focus; 4 chooses Erase.
    harness.get_by_label("Lane Drums").click();
    harness.run();
    harness.key_press(Key::Num4);
    harness.run();
    let clips = |h: &Harness<'_, App>| h.state().session().map_or(0, |s| s.project().all_clips().count());
    let before = clips(&harness);
    harness.get_by_label("Clip Beat B on Drums at bar 17").click();
    harness.run();
    assert_eq!(clips(&harness), before - 1, "the Erase tool deleted the clip");
    // 1 goes back to Select: a click only selects.
    harness.key_press(Key::Num1);
    harness.run();
    harness.get_by_label("Clip Beat A on Drums at bar 1").click();
    harness.run();
    assert_eq!(clips(&harness), before - 1);
}

/// The Range tool paints a time selection from anywhere on a clip — its top half included —
/// and the clip stays (#991).
#[test]
fn the_range_tool_selects_time_from_anywhere_on_a_clip() {
    let mut harness = arrangement_app();
    let mut settings = suhina_ui::settings::Settings::default();
    settings.view.arrangement_toolbar = true;
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    // A click on a lane gives the view the focus; 2 chooses Range.
    harness.get_by_label("Lane Drums").click();
    harness.run();
    harness.key_press(Key::Num2);
    harness.run();
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    // High on the clip's body: the Range tool does not need the lower half. The whole clip is
    // in view (the one at bar 29 sits at the window's edge and vanishes under a setting's
    // repaint).
    let from = egui::pos2(clip.left() + 20.0, clip.top() + 4.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    let to = egui::pos2(clip.left() + 120.0, from.y);
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    assert!(
        harness.state().arrangement().time_selection().is_some(),
        "the Range tool selected time from the clip's top half"
    );
    let starts: Vec<f64> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect())
        .unwrap_or_default();
    assert_eq!(starts, [0.0, 64.0, 112.0, 128.0], "the clip was not moved by the drag");
}

/// The line under a take lane makes that lane taller, the others staying as they are; a
/// double-click puts it back (#1078).
#[test]
fn a_take_lanes_edge_drags_its_height() {
    let mut project = demo_project();
    let drums = project.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id).unwrap();
    let clip = project
        .arrangement
        .lanes
        .iter()
        .find(|l| l.track == Some(drums))
        .and_then(|l| l.clips.first())
        .cloned()
        .unwrap();
    for n in 1..=2 {
        project.arrangement.takes.push(suhina_engine::model::TakeLane {
            track: drums,
            name: format!("Take {n}"),
            clips: vec![suhina_engine::model::Clip { id: suhina_engine::model::ClipId::NONE, ..clip.clone() }],
            color: None,
        });
    }
    project.assign_ids().unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let height = |h: &Harness<'static, App>| h.get_by_label("Comp from Drums Take 1").rect().height();
    let before = height(&harness);
    let edge = harness.get_by_label("Height of Drums Take 1").rect().center();
    harness.drag_at(edge);
    harness.run();
    harness.hover_at(edge + egui::vec2(0.0, 30.0));
    harness.run();
    harness.drop_at(edge + egui::vec2(0.0, 30.0));
    harness.run();
    assert!(height(&harness) > before + 20.0, "{before} -> {}", height(&harness));
    let second = harness.get_by_label("Comp from Drums Take 2").rect().height();
    assert!((second - before).abs() < 1.0, "the other lane stays: {before} -> {second}");
}

/// A window on the Drums track's first clip as two take lanes of `length` beats, in the
/// Arrangement.
#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
pub(super) fn window_with_drums_takes(length: f64) -> Harness<'static, App> {
    let mut project = demo_project();
    let drums = project.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id).unwrap();
    let clip = project
        .arrangement
        .lanes
        .iter()
        .find(|l| l.track == Some(drums))
        .and_then(|l| l.clips.first())
        .cloned()
        .unwrap();
    for n in 1..=2 {
        project.arrangement.takes.push(suhina_engine::model::TakeLane {
            track: drums,
            name: format!("Take {n}"),
            clips: vec![suhina_engine::model::Clip { id: suhina_engine::model::ClipId::NONE, length, ..clip.clone() }],
            color: None,
        });
    }
    project.assign_ids().unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness
}

fn take_pieces(harness: &Harness<'static, App>) -> Vec<Vec<(f64, f64)>> {
    let takes = harness.state().session().map(|s| s.project().arrangement.takes.clone()).unwrap_or_default();
    takes.iter().map(|t| t.clips.iter().map(|c| (c.start, c.length)).collect()).collect()
}

fn drag_between(harness: &mut Harness<'static, App>, from: egui::Pos2, to: egui::Pos2) {
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
}

/// With Ctrl a drag paints an area across take lanes; Delete takes what is in it, in one undo
/// step, and a click lets go of it (#1078), picking the piece under it instead.
#[test]
fn ctrl_paints_an_area_across_take_lanes_and_delete_takes_it() {
    let mut harness = window_with_drums_takes(32.0);
    let before = take_pieces(&harness);
    let from = harness.get_by_label("Comp from Drums Take 1").rect().left_center() + egui::vec2(60.0, 0.0);
    let to = harness.get_by_label("Comp from Drums Take 2").rect().left_center() + egui::vec2(150.0, 0.0);
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    drag_between(&mut harness, from, to);
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    assert_eq!(take_pieces(&harness), before, "painting changes nothing");
    harness.key_press(Key::Delete);
    harness.run();
    let after = take_pieces(&harness);
    assert!(after.iter().all(|pieces| pieces.len() == 2), "each take is cut in two: {after:?}");
    assert_eq!(after[0], after[1], "the same span goes from both");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(take_pieces(&harness), before, "one undo step");
    // Painted again, then a click without Ctrl lets go of the area and picks the piece under it:
    // Delete takes that piece alone, not the area's span from both takes.
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    drag_between(&mut harness, from, to);
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.hover_at(from);
    harness.drag_at(from);
    harness.drop_at(from);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(take_pieces(&harness), [Vec::new(), before[1].clone()], "the clicked piece alone");
}

/// A piece of a take moves as a clip does: a drag from its name bar moves it on the grid and leaves
/// the other lanes, while a drag from its body comps and Ctrl there only paints (#1078).
#[test]
fn a_take_piece_moves_from_its_name_bar_on_the_grid() {
    let mut harness = window_with_drums_takes(8.0);
    let before = take_pieces(&harness);
    let from = harness.get_by_label("Comp from Drums Take 1").rect().left_top() + egui::vec2(20.0, 5.0);
    drag_between(&mut harness, from, from + egui::vec2(77.0, 0.0));
    let moved = take_pieces(&harness);
    assert!(moved[0][0].0 > before[0][0].0, "{moved:?}");
    assert_eq!(moved[1], before[1], "the other lane stays");
    let by = moved[0][0].0 - before[0][0].0;
    assert!((by * 16.0 - (by * 16.0).round()).abs() < 1e-6, "on the grid: {by}");
    // With Ctrl the same drag only paints.
    let now = take_pieces(&harness);
    let from = harness.get_by_label("Comp from Drums Take 2").rect().left_top() + egui::vec2(20.0, 5.0);
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    drag_between(&mut harness, from, from + egui::vec2(77.0, 0.0));
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    assert_eq!(take_pieces(&harness), now, "Ctrl paints and moves nothing");
}

/// With Ctrl selecting time a clip moves from anywhere, but a piece of a take moves only from its name
/// bar, so a drag below it still comps.
#[test]
fn with_ctrl_selecting_time_a_drag_below_a_pieces_name_bar_still_comps() {
    let mut harness = window_with_drums_takes(8.0);
    let mut settings = suhina_ui::settings::Settings::default();
    settings.view.time_select_ctrl = true;
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    let on_track = |h: &Harness<'static, App>| {
        let project = h.state().session().map(|s| s.project().clone()).unwrap();
        let drums = project.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id).unwrap();
        let lane = project.arrangement.lanes.iter().find(|l| l.track == Some(drums)).unwrap();
        lane.clips.iter().map(|c| (c.id, c.start, c.length)).collect::<Vec<_>>()
    };
    let (pieces, parts) = (take_pieces(&harness), on_track(&harness));
    let rect = harness.get_by_label("Comp from Drums Take 1").rect();
    let from = rect.left_top() + egui::vec2(20.0, rect.height() * 0.75);
    drag_between(&mut harness, from, from + egui::vec2(77.0, 0.0));
    assert_eq!(take_pieces(&harness), pieces, "the piece stays");
    assert_ne!(on_track(&harness), parts, "the part dragged over goes onto the track");
    // Its name bar still moves it.
    let from = harness.get_by_label("Comp from Drums Take 2").rect().left_top() + egui::vec2(20.0, 5.0);
    drag_between(&mut harness, from, from + egui::vec2(77.0, 0.0));
    let moved = take_pieces(&harness);
    assert!(moved[1][0].0 > pieces[1][0].0, "{moved:?}");
}

/// A piece's lower right corner drags its edge out, and the part of the recording comes back
/// (#1078).
#[test]
fn a_take_pieces_corner_drags_its_edge() {
    let mut harness = window_with_drums_takes(2.0);
    let before = take_pieces(&harness);
    let corner = harness.get_by_label("End of Drums Take 1 piece 1").rect().center();
    drag_between(&mut harness, corner, corner + egui::vec2(60.0, 0.0));
    let after = take_pieces(&harness);
    assert!(after[0][0].1 > before[0][0].1, "{after:?}");
    assert_eq!(after[0][0].0, before[0][0].0, "its start stays");
    assert_eq!(after[1], before[1], "the other lane stays");
}

/// With Ctrl held a take lane takes ordinary clicks: a drag comps nothing (#989).
#[test]
fn with_ctrl_a_take_lane_drag_comps_nothing() {
    let mut project = demo_project();
    let drums = project.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id).unwrap();
    let clip = project
        .arrangement
        .lanes
        .iter()
        .find(|l| l.track == Some(drums))
        .and_then(|l| l.clips.first())
        .cloned()
        .unwrap();
    project.arrangement.takes.push(suhina_engine::model::TakeLane {
        track: drums,
        name: "Take 1".into(),
        clips: vec![suhina_engine::model::Clip { id: suhina_engine::model::ClipId::NONE, ..clip }],
        color: None,
    });
    project.assign_ids().unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let row = harness.get_by_label("Comp from Drums Take 1").rect();
    let lanes = |h: &Harness<'static, App>| h.state().session().map(|s| s.project().arrangement.lanes.clone());
    let before = lanes(&harness);
    let (from, to) = (row.left_center() + egui::vec2(20.0, 0.0), row.left_center() + egui::vec2(120.0, 0.0));
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    assert_eq!(lanes(&harness), before);
    // Without Ctrl the same drag comps.
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    assert_ne!(lanes(&harness), before);
}

/// Ctrl and a click pick take pieces, a second one lets go of it, and Delete deletes those picked;
/// a take left with none goes (#989).
#[test]
fn ctrl_clicks_pick_take_pieces_and_delete_deletes_them() {
    let mut project = demo_project();
    let drums = project.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id).unwrap();
    let clip = project
        .arrangement
        .lanes
        .iter()
        .find(|l| l.track == Some(drums))
        .and_then(|l| l.clips.first())
        .cloned()
        .unwrap();
    for n in 1..=2 {
        project.arrangement.takes.push(suhina_engine::model::TakeLane {
            track: drums,
            name: format!("Take {n}"),
            clips: vec![suhina_engine::model::Clip { id: suhina_engine::model::ClipId::NONE, ..clip.clone() }],
            color: None,
        });
    }
    project.assign_ids().unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let takes = |h: &Harness<'static, App>| h.state().session().map_or(0, |s| s.project().arrangement.takes.len());
    let click = |h: &mut Harness<'static, App>, label: &str| {
        let at = h.get_by_label(label).rect().left_center() + egui::vec2(20.0, 0.0);
        h.hover_at(at);
        h.drag_at(at);
        h.drop_at(at);
        h.run();
    };
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    click(&mut harness, "Comp from Drums Take 1");
    click(&mut harness, "Comp from Drums Take 2");
    // A second Ctrl-click lets go of Take 2's piece again.
    click(&mut harness, "Comp from Drums Take 2");
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.key_press(Key::Delete);
    harness.run();
    let pieces = take_pieces(&harness);
    assert_eq!((pieces[0].len(), pieces[1].len()), (0, 1), "only the picked piece went: {pieces:?}");
    assert_eq!(takes(&harness), 2, "its emptied lane stays");
    assert!(
        harness.state().session().is_some_and(|s| !s.project().arrangement.lanes.iter().all(|l| l.clips.is_empty()))
    );
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(takes(&harness), 2);
    // A click without Ctrl lets go of what was picked: Delete then leaves the takes alone.
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    click(&mut harness, "Comp from Drums Take 1");
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    click(&mut harness, "Comp from Drums Take 1");
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(takes(&harness), 2);
}

/// A take lane's header: S solos it, the up arrow puts it on the track, ✕ deletes it (#989).
#[test]
fn a_take_lanes_header_buttons_solo_promote_and_delete_it() {
    let mut project = demo_project();
    let drums = project.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id).unwrap();
    let clip = project
        .arrangement
        .lanes
        .iter()
        .find(|l| l.track == Some(drums))
        .and_then(|l| l.clips.first())
        .cloned()
        .unwrap();
    project.arrangement.takes.push(suhina_engine::model::TakeLane {
        track: drums,
        name: "Take 1".into(),
        clips: vec![suhina_engine::model::Clip { id: suhina_engine::model::ClipId::NONE, start: 200.0, ..clip }],
        color: None,
    });
    project.assign_ids().unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness.get_by_label("Solo Drums Take 1").click();
    harness.run();
    assert_eq!(harness.state().session().and_then(Session::take_solo), Some((drums, 1)));
    harness.get_by_label("Solo Drums Take 1").click();
    harness.run();
    assert_eq!(harness.state().session().and_then(Session::take_solo), None);
    let clips = |h: &Harness<'static, App>| {
        h.state().session().map_or(0, |s| {
            s.project()
                .arrangement
                .lanes
                .iter()
                .filter(|l| l.track == Some(drums))
                .map(|l| l.clips.len())
                .sum::<usize>()
        })
    };
    let before = clips(&harness);
    harness.get_by_label("Put Drums Take 1 on the track").click();
    harness.run();
    assert_eq!(clips(&harness), before + 1, "the take is on the track");
    harness.get_by_label("Delete Drums Take 1").click();
    harness.run();
    assert!(harness.state().session().is_some_and(|s| s.project().arrangement.takes.is_empty()));
}

/// A track header's volume and pan, clicked, take a typed number with Enter.
#[test]
fn a_header_volume_and_pan_take_a_typed_number() {
    let mut harness = arrangement_app();
    let channel = |h: &Harness<'static, App>| h.state().session().unwrap().project().channels[0].clone();
    let name = harness.state().session().unwrap().project().tracks[0].name.clone();
    harness.get_by_label(&format!("{name} volume")).click();
    harness.run();
    harness.event(egui::Event::Text("-12".into()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    let db = 20.0 * channel(&harness).volume.log10();
    assert!((db + 12.0).abs() < 0.05, "volume typed: {db}");
    harness.run_steps(60);
    harness.get_by_label(&format!("{name} pan")).click();
    harness.run();
    // The pan's own scale: 50L to 50R, so -25 is half left.
    harness.event(egui::Event::Text("-25".into()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!((channel(&harness).pan + 0.5).abs() < 0.01, "pan typed: {}", channel(&harness).pan);
}

/// Two takes of one audio content on the Loop track, with nothing on the track yet.
#[allow(clippy::unwrap_used)]
fn window_with_audio_takes() -> Harness<'static, App> {
    let (mut project, waveforms) = super::project_with_audio();
    let lane = project.arrangement.lanes.iter_mut().find(|l| l.name == "Loop").unwrap();
    let track = lane.track.unwrap();
    let clip = suhina_engine::model::Clip { loop_range: None, length: 4.0, ..lane.clips.remove(0) };
    for n in 1..=2 {
        project.arrangement.takes.push(suhina_engine::model::TakeLane {
            track,
            name: format!("Take {n}"),
            clips: vec![clip.clone()],
            color: None,
        });
    }
    project.assign_ids().unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    app.set_waveforms(waveforms);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness
}

/// Parts of two audio takes that meet show one crossfade with a handle at each end, in place of
/// their own fades at the cut, and a drag of either end sets the fades of both parts (#1078).
#[test]
fn a_crossfade_between_parts_of_two_takes_shows_and_its_handle_sets_its_length() {
    let mut harness = window_with_audio_takes();
    assert!(harness.query_by_label("Crossfade end on Loop").is_none(), "nothing has been comped");
    let id = 30;
    // Different passes of the content, so the parts are of two takes.
    let moved = json!({ "track": id, "takes": [2], "pieces": [0], "by": 4.0 });
    harness.state_mut().run(&Action::new("take.movePieces", moved));
    harness.state_mut().run(&Action::new("take.comp", json!({ "track": id, "take": 1 })));
    harness.state_mut().run(&Action::new("take.comp", json!({ "track": id, "take": 2 })));
    harness.run();
    let at = harness.get_by_label("Crossfade end on Loop").rect().center();
    drag_between(&mut harness, at, at + egui::vec2(20.0, 0.0));
    let fades = |h: &Harness<'static, App>| {
        let project = h.state().session().map(|s| s.project().clone()).unwrap();
        let clips = &project.arrangement.lanes.iter().find(|l| l.track.map(|t| t.0) == Some(id)).unwrap().clips;
        let out = clips.iter().map(|c| c.fade_out).fold(0.0, f64::max);
        let into = clips.iter().map(|c| c.fade_in).fold(0.0, f64::max);
        (out, into)
    };
    let (out, into) = fades(&harness);
    assert!(out > 0.5, "the drag made it longer: {out}");
    assert_eq!(out, into, "the two parts' fades are one crossfade");
    // The handle where the curves cross bends both of them and leaves the length.
    let curves = |h: &Harness<'static, App>| {
        let project = h.state().session().map(|s| s.project().clone()).unwrap();
        let clips = &project.arrangement.lanes.iter().find(|l| l.track.map(|t| t.0) == Some(id)).unwrap().clips;
        let out = clips.iter().map(|c| c.fade_out_curve.curve).fold(0.0, f64::max);
        let into = clips.iter().map(|c| c.fade_in_curve.curve).fold(0.0, f64::max);
        (out, into)
    };
    assert_eq!(curves(&harness), (0.0, 0.0), "not bent yet");
    let at = harness.get_by_label("Crossfade curve on Loop").rect().center();
    drag_between(&mut harness, at, at + egui::vec2(0.0, -10.0));
    let (bent, bent_in) = curves(&harness);
    assert!(bent > 0.0, "dragged up it stays louder through the cut: {bent}");
    assert_eq!(bent, bent_in, "both curves take the bend");
    assert_eq!(fades(&harness).0, out, "the bend leaves the length");
    // The other end mirrors it: dragged towards the cut, the crossfade gets shorter.
    let at = harness.get_by_label("Crossfade start on Loop").rect().center();
    drag_between(&mut harness, at, at + egui::vec2(10.0, 0.0));
    let (shorter, into) = fades(&harness);
    assert!(shorter < out, "{shorter} is shorter than {out}");
    assert_eq!(shorter, into);
    assert_eq!(curves(&harness).0, bent, "the length leaves the bend");
    // The parts' fades at the cut have no handles of their own: a picked part shows only the one
    // at its outer edge, and the crossfade stays.
    let shows = |h: &Harness<'static, App>, label: &str| h.query_by_label(label).is_some();
    harness.get_by_label("Clip Loop Take 1 on Loop at bar 1").click();
    harness.run();
    assert!(shows(&harness, "Fade-in of Loop Take 1 on Loop"), "the first part's outer edge");
    assert!(!shows(&harness, "Fade-out of Loop Take 1 on Loop"), "the first part's edge at the cut");
    harness.get_by_label("Clip Loop Take 2 on Loop at bar 2").click();
    harness.run();
    assert!(shows(&harness, "Fade-out of Loop Take 2 on Loop"), "the second part's outer edge");
    assert!(!shows(&harness, "Fade-in of Loop Take 2 on Loop"), "the second part's edge at the cut");
    assert!(shows(&harness, "Crossfade end on Loop"), "the crossfade stays");
}

/// A clip moved to another track stays picked there, so the next move takes it along.
#[test]
fn a_clip_moved_to_another_track_stays_picked() {
    let mut harness = arrangement_app();
    harness.get_by_label("Clip Beat A on Drums at bar 1").click();
    harness.run();
    let (track, clip) = harness.state().selected_clip().unwrap();
    let moved = json!({ "clips": [{ "clip": clip.0 }], "beats": 0.0, "toNewTrack": true });
    harness.state_mut().run(&Action::new("clip.moveMany", moved));
    harness.run();
    let (now, same) = harness.state().selected_clip().unwrap();
    assert_eq!(same, clip);
    assert_ne!(now, track, "it is on the new track");
}

/// A take lane's menu adds a take and offers the Arrangement's grid; its header picks it, so Delete
/// deletes it, and Ctrl adds another in one undo step; a click elsewhere lets go.
#[test]
fn take_lanes_are_added_from_their_menu_and_picked_and_deleted_by_their_headers() {
    let mut harness = window_with_drums_takes(8.0);
    let names = |h: &Harness<'static, App>| -> Vec<String> {
        let project = h.state().session().map(|s| s.project().clone()).unwrap();
        project.arrangement.takes.iter().map(|t| t.name.clone()).collect()
    };
    harness.get_by_label("Drums Take 1").click_secondary();
    harness.run();
    assert!(harness.query_all_by_label_contains("Narrow grid").count() > 0, "the grid is in the menu");
    harness.get_by_label("Add take").click();
    harness.run();
    assert_eq!(names(&harness), ["Take 1", "Take 2", "Take 3"]);
    // The lane stays picked by no press elsewhere: a click on a lane lets go of it first.
    harness.get_by_label("Drums Take 3").click();
    harness.run();
    let body = harness.get_by_label("Comp from Drums Take 2").rect().center();
    harness.hover_at(body);
    harness.drag_at(body);
    harness.drop_at(body);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(names(&harness).len(), 3, "let go of by the click on the lane");
    harness.get_by_label("Drums Take 3").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(names(&harness), ["Take 1", "Take 2"]);
    let click = |h: &mut Harness<'static, App>, label: &str| {
        let at = h.get_by_label(label).rect().center();
        h.hover_at(at);
        h.drag_at(at);
        h.drop_at(at);
        h.run();
    };
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    click(&mut harness, "Drums Take 1");
    click(&mut harness, "Drums Take 2");
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.key_press(Key::Delete);
    harness.run();
    assert!(names(&harness).is_empty());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(names(&harness).len(), 2, "one undo step");
}

/// A piece dragged by its name bar onto another lane goes there, and the lane it left stays.
#[test]
fn a_piece_dragged_to_another_lane_goes_there() {
    let mut harness = window_with_drums_takes(8.0);
    let at = |h: &Harness<'static, App>, label: &str| h.get_by_label(label).rect().left_top() + egui::vec2(24.0, 6.0);
    let (from, to) = (at(&harness, "Comp from Drums Take 1"), at(&harness, "Comp from Drums Take 2"));
    drag_between(&mut harness, from, to);
    let pieces = take_pieces(&harness);
    assert_eq!((pieces[0].len(), pieces[1].len()), (0, 1), "{pieces:?}");
    assert_eq!(harness.state().session().map(|s| s.project().arrangement.takes.len()), Some(2));
}

/// Notes do not crossfade: parts of two MIDI takes that meet show nothing over their cut.
#[test]
fn parts_of_two_midi_takes_show_no_crossfade() {
    let mut harness = window_with_drums_takes(8.0);
    let project = harness.state().session().map(|s| s.project().clone()).unwrap();
    let id = project.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id).unwrap().0;
    let moved = json!({ "track": id, "takes": [2], "pieces": [0], "by": 8.0 });
    harness.state_mut().run(&Action::new("take.movePieces", moved));
    harness.state_mut().run(&Action::new("take.comp", json!({ "track": id, "take": 1 })));
    harness.state_mut().run(&Action::new("take.comp", json!({ "track": id, "take": 2 })));
    harness.run();
    assert!(harness.query_by_label("Crossfade end on Drums").is_none());
}

/// The ruler's right-click menu sets a time signature from the bar line there, a change's line
/// drags to another bar, and the menu removes it; each is one undo step (#1259, #1264).
#[test]
fn the_ruler_adds_moves_and_removes_a_time_signature_change() {
    let mut harness = arrangement_app();
    let changes = |h: &Harness<'static, App>| -> Vec<(u32, u8, u8)> {
        h.state().session().map_or(Vec::new(), |s| {
            let t = &s.project().transport;
            t.time_signature_changes
                .iter()
                .map(|c| (c.bar, c.time_signature.numerator, c.time_signature.denominator))
                .collect()
        })
    };
    // A right-click in the middle of the marker row: the bar line nearest it (8 points a beat,
    // 4/4), counted from 0.
    let row = harness.get_by_label("Markers").rect();
    let bar = (f64::from(row.center().x - row.left()) / 8.0 / 4.0).round() as u32;
    assert!(bar > 4, "{bar}");
    harness.get_by_label("Markers").click_secondary();
    harness.run();
    harness.get_by_label(&format!("Time signature from bar {}", bar + 1)).click();
    harness.run();
    harness.get_by_label("3/4").click();
    harness.run();
    assert_eq!(changes(&harness), [(bar, 3, 4)]);

    // Its line on the ruler drags two bars to the left.
    let line = harness.get_by_label(&format!("Time-signature change at bar {}", bar + 1)).rect().center();
    let to = line - egui::vec2(64.0, 0.0);
    harness.hover_at(line);
    harness.run();
    harness.drag_at(line);
    harness.run();
    harness.hover_at(line - egui::vec2(30.0, 0.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    assert_eq!(changes(&harness), [(bar - 2, 3, 4)]);

    // A right-click right on its line on the ruler opens the ruler's menu, which removes it (the
    // line once took the press for its drag and no menu opened).
    let at = harness.get_by_label(&format!("Time-signature change at bar {}", bar - 1)).rect().center();
    harness.hover_at(at);
    harness.run();
    for pressed in [true, false] {
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
    assert!(harness.query_by_label("Show all clips").is_some());
    harness.get_by_label(&format!("Remove the time-signature change at bar {}", bar - 1)).click();
    harness.run();
    assert!(changes(&harness).is_empty());

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(changes(&harness), [(bar - 2, 3, 4)]);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(changes(&harness), [(bar, 3, 4)]);
}

/// A click into the ruler menu's time-signature field keeps the menu open, so a signature can be
/// typed there; Enter sets it (a click on any item of a menu closes it, and closed this one).
#[test]
fn a_click_into_the_ruler_menus_signature_field_keeps_it_open() {
    let mut harness = arrangement_app();
    let row = harness.get_by_label("Markers").rect();
    let bar = (f64::from(row.center().x - row.left()) / 8.0 / 4.0).round() as u32;
    harness.get_by_label("Markers").click_secondary();
    harness.run();
    harness.get_by_label(&format!("Time signature from bar {}", bar + 1)).click();
    harness.run();
    harness.get_by_label("Type a time signature").click();
    harness.run();
    assert!(harness.query_by_label("Type a time signature").is_some(), "the click closed the menu");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.get_by_label("Type a time signature").type_text("5/4");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    let changes: Vec<(u32, u8, u8)> = harness.state().session().map_or(Vec::new(), |s| {
        let t = &s.project().transport;
        t.time_signature_changes
            .iter()
            .map(|c| (c.bar, c.time_signature.numerator, c.time_signature.denominator))
            .collect()
    });
    assert_eq!(changes, [(bar, 5, 4)]);
}

/// A clip carried onto another track takes its gain envelope's button (and line) with it while it
/// is dragged, not leaving them on the track it came from until it is let go of.
#[test]
fn a_clip_carried_to_another_track_leaves_no_envelope_behind() {
    let mut harness = window_with_step(audio_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::T);
    harness.run();
    assert!(harness.query_by_label("Edit gain envelope of Loop").is_some());
    let clip = harness.get_by_label("Clip Loop on Loop at bar 1").rect();
    let from = clip.center_top() + egui::vec2(0.0, 6.0);
    // The new track's lane is under the Loop track's.
    let to = from + egui::vec2(0.0, clip.height() + 12.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from + egui::vec2(0.0, 6.0));
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.step();
    assert!(
        harness.query_by_label("Edit gain envelope of Loop").is_none(),
        "while carried, nothing of the clip is drawn on the track it left"
    );
    harness.drop_at(to);
    harness.run();
    assert!(harness.query_by_label("Clip Loop on Loop at bar 1").is_none(), "it moved to the new track");
    assert!(harness.query_by_label("Edit gain envelope of Loop").is_some(), "back with the clip once it lands");
}

/// Edit gain envelope opens every audio clip's envelope at once by default (a mode Alt+E turns off
/// again); with Settings › Gain envelope › Envelope editing on one clip at a time, only the
/// clip's own (`docs/spec/clip-panel.md` › Gain envelope).
#[test]
fn edit_gain_envelope_opens_every_clip_or_one_by_the_setting() {
    let mut harness = window_with_step(audio_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    click_name_bar(&mut harness, "Clip Loop on Loop at bar 1");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::D);
    harness.run();
    let open = |h: &Harness<'static, App>| h.query_all_by_label("Gain envelope of Loop").count();
    harness.get_all_by_label("Edit gain envelope of Loop").next().expect("a button").click();
    harness.run();
    assert_eq!(open(&harness), 2, "both clips' envelopes open");
    harness.key_press_modifiers(Modifiers::ALT, Key::E);
    harness.run();
    assert_eq!(open(&harness), 0, "Alt+E leaves the mode");
    let mut settings = suhina_ui::settings::Settings::default();
    settings.view.envelope_all = false;
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    harness.get_all_by_label("Edit gain envelope of Loop").next().expect("a button").click();
    harness.run();
    assert_eq!(open(&harness), 1, "one clip at a time");
}

/// Two envelope points never sit on top of each other on screen, Free move or not: a click on
/// the line within a dot's width of a point adds none, and a point let go next to another is
/// one with it.
#[test]
fn envelope_points_on_top_of_each_other_are_one() {
    let mut harness = window_with_step(audio_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let clip = harness.get_by_label("Clip Loop on Loop at bar 1").rect();
    click_name_bar(&mut harness, "Clip Loop on Loop at bar 1");
    harness.get_by_label("Edit gain envelope of Loop").click();
    harness.run();
    harness.get_by_label("Free move").click();
    harness.run();
    let body = harness.get_by_label("Gain envelope of Loop").rect();
    let press = |harness: &mut Harness<'static, App>, from: egui::Pos2, to: egui::Pos2| {
        // Half a second on from the last press: two presses close together are a double-click.
        for _ in 0..30 {
            harness.step();
        }
        harness.hover_at(from);
        harness.run();
        harness.drag_at(from);
        harness.run();
        harness.hover_at(to);
        harness.run();
        harness.drop_at(to);
        harness.run();
    };
    let at = egui::pos2(clip.left() + clip.width() * 0.4, body.center().y);
    press(&mut harness, at, at);
    assert_eq!(loop_envelope(&harness).len(), 1);
    // Just beside it, past the point's own grip but within its dot's width: no second one.
    let beside = at + egui::vec2(7.0, 0.0);
    press(&mut harness, beside, beside);
    assert_eq!(loop_envelope(&harness).len(), 1, "no point on top of another");
    // A second one between two passes of the first, dragged back next to the first, is one with it.
    // The clip loops its audio every 32 points here, the point with it: half-way between passes.
    let later = at + egui::vec2(16.0, 0.0);
    press(&mut harness, later, later);
    assert_eq!(loop_envelope(&harness).len(), 2);
    // Its dot where it was added (by content beat it may come first: the clip loops).
    let point = (1..=2)
        .flat_map(|n| {
            harness
                .get_all_by_label(&format!("Envelope point {n} of Loop"))
                .map(|n| n.rect().center())
                .collect::<Vec<_>>()
        })
        .min_by(|a, b| a.distance(later).total_cmp(&b.distance(later)))
        .expect("the point");
    press(&mut harness, point, at + egui::vec2(3.0, 1.0));
    assert_eq!(loop_envelope(&harness).len(), 1, "let go on the first: {:?}", loop_envelope(&harness));
    // The clip's menu has Free move (on here) and the envelope's own grid, down to 1/64.
    harness.get_by_label("Clip Loop on Loop at bar 1").click_secondary();
    harness.run();
    // The menu's item (the button under the clip's name has the same name).
    harness.get_all_by_label("Free move").last().expect("the menu item").click();
    harness.run();
    assert!(!suhina_ui::arrangement::envelope::free_move(&harness.ctx), "Free move from the menu");
    harness.get_by_label("Clip Loop on Loop at bar 1").click_secondary();
    harness.run();
    harness.get_by_label("Envelope grid").hover();
    harness.run();
    harness.get_by_label("1/64").click();
    harness.run();
    assert_eq!(suhina_ui::arrangement::envelope::grid_beats(&harness.ctx, 4.0), 1.0 / 16.0);
}

/// The Loop clip's gain envelope points, as the project has them.
fn loop_envelope(harness: &Harness<'static, App>) -> Vec<(f64, f64)> {
    harness
        .state()
        .session()
        .and_then(|s| {
            let clips = s.project().arrangement.lanes.iter().flat_map(|l| &l.clips);
            clips
                .into_iter()
                .find(|c| c.content == suhina_engine::model::ContentId(300))
                .map(|c| c.audio.gain_envelope.iter().map(|p| (p.beat, p.db)).collect::<Vec<_>>())
        })
        .unwrap_or_default()
}

/// Edit gain envelope (the button left of the clip's name, Alt+E or the clip panel's switch)
/// opens the clip's gain envelope on its waveform: a click on its line adds a point on it, a drag
/// from the line adds one and moves it on the 1 dB grid (a click away from the line adds nothing),
/// a double-click on a point puts it at 0 dB, Shift and a drag of the line moves the whole line,
/// Alt and a click on a point removes it, and the clip's menu clears them, each one undo step
/// (`docs/spec/clip-panel.md` › Gain envelope).
#[test]
fn a_clips_gain_envelope_is_drawn_and_edited_on_its_waveform() {
    let mut harness = window_with_step(audio_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let clip = harness.get_by_label("Clip Loop on Loop at bar 1").rect();
    // Opened with a double-click on its name bar, so the clip panel shows its Envelope switch.
    double_click_at(&mut harness, clip.center_top() + egui::vec2(0.0, 6.0));
    harness.get_by_label("Edit gain envelope of Loop").click();
    harness.run();
    assert!(harness.query_by_label("Envelope: On").is_some(), "the panel's switch follows the button");
    assert!(harness.query_by_label("Free move").is_some(), "Free move shows under the name while editing");
    // A click low in the clip's body, away from the line, adds nothing.
    let body = harness.get_by_label("Gain envelope of Loop").rect();
    let low = egui::pos2(clip.center().x, body.bottom() - 2.0);
    harness.hover_at(low);
    harness.run();
    harness.drag_at(low);
    harness.run();
    harness.drop_at(low);
    harness.run();
    assert!(loop_envelope(&harness).is_empty(), "only the line adds points");
    // A drag from the line (0 dB, across the middle) adds a point and takes it down, on the grids.
    let on_line = egui::pos2(clip.center().x, body.center().y);
    harness.hover_at(on_line);
    harness.run();
    harness.drag_at(on_line);
    harness.run();
    harness.hover_at(on_line + egui::vec2(0.0, 8.0));
    harness.run();
    harness.hover_at(low);
    harness.run();
    // The project has the point while the button is still down, so the clip is heard as dragged.
    let live = loop_envelope(&harness);
    assert!(live.len() == 1 && live[0].1 < 0.0, "set while dragging: {live:?}");
    harness.drop_at(low);
    harness.run();
    let points = loop_envelope(&harness);
    assert_eq!(points.len(), 1, "{points:?}");
    assert!(points[0].1 < 0.0, "below 0 dB, where it was taken: {points:?}");
    assert_eq!(points[0].1, points[0].1.round(), "on the 1 dB grid: {points:?}");
    assert_eq!(points[0].0 * 4.0, (points[0].0 * 4.0).round(), "on the envelope's 1/16 grid: {points:?}");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(loop_envelope(&harness).is_empty());
    // With Free move a click on the line adds a point where it is clicked, off the beat grid,
    // at the line's level.
    harness.get_by_label("Free move").click();
    harness.run();
    let at = egui::pos2(clip.left() + clip.width() * 0.4, body.center().y);
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.run();
    harness.drop_at(at);
    harness.run();
    let points = loop_envelope(&harness);
    assert_eq!(points.len(), 1, "{points:?}");
    assert!(points[0].0 > 0.0 && points[0].1 == 0.0, "{points:?}");
    // Dragged up, it rises.
    let point = harness.get_all_by_label("Envelope point 1 of Loop").next().expect("the point").rect().center();
    harness.hover_at(point);
    harness.run();
    harness.drag_at(point);
    harness.run();
    harness.hover_at(point - egui::vec2(0.0, 6.0));
    harness.run();
    harness.hover_at(point - egui::vec2(0.0, 12.0));
    harness.run();
    let live = loop_envelope(&harness);
    assert!(live[0].1 > points[0].1, "it rises in the project while dragged: {live:?}");
    harness.drop_at(point - egui::vec2(0.0, 12.0));
    harness.run();
    let moved = loop_envelope(&harness);
    assert_eq!(moved.len(), 1);
    assert!(moved[0].1 > points[0].1, "{moved:?} after {points:?}");
    // The drag's frames are one undo step: it puts the point back where it was added.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(loop_envelope(&harness), points);
    // With Free move off again, a point dragged with Alt held still moves freely, off the grids.
    harness.get_by_label("Free move").click();
    harness.run();
    let point = harness.get_all_by_label("Envelope point 1 of Loop").next().expect("the point").rect().center();
    harness.hover_at(point);
    harness.run();
    harness.drag_at(point);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    harness.hover_at(point + egui::vec2(3.0, -4.0));
    harness.run();
    harness.hover_at(point + egui::vec2(7.0, -9.0));
    harness.run();
    harness.drop_at(point + egui::vec2(7.0, -9.0));
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    let free = loop_envelope(&harness);
    assert_eq!(free.len(), 1, "{free:?}");
    assert!(free[0].0 > points[0].0 && free[0].0 != free[0].0.round(), "off the beat grid: {free:?}");
    assert!(free[0].1 > points[0].1, "higher: {free:?} after {points:?}");
    // A double-click on the point puts it back at 0 dB, where it is.
    let point = harness.get_all_by_label("Envelope point 1 of Loop").next().expect("the point").rect().center();
    double_click_at(&mut harness, point);
    assert_eq!(loop_envelope(&harness), vec![(free[0].0, 0.0)]);
    // Shift and a drag of the line, away from the point, moves the whole line down, on the grid.
    let on_line = egui::pos2(clip.left() + clip.width() * 0.85, body.center().y);
    harness.event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
    harness.hover_at(on_line);
    harness.run();
    harness.drag_at(on_line);
    harness.run();
    harness.hover_at(on_line + egui::vec2(0.0, 8.0));
    harness.run();
    harness.hover_at(on_line + egui::vec2(0.0, 20.0));
    harness.run();
    harness.drop_at(on_line + egui::vec2(0.0, 20.0));
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    let lowered = loop_envelope(&harness);
    assert_eq!(lowered.len(), 1, "{lowered:?}");
    assert_eq!(lowered[0].0, free[0].0, "it moves up and down only: {lowered:?}");
    assert!(lowered[0].1 < 0.0 && lowered[0].1 == lowered[0].1.round(), "down, on the 1 dB grid: {lowered:?}");
    // Alt and a click on the point takes it away.
    let point = harness.get_all_by_label("Envelope point 1 of Loop").next().expect("the point").rect().center();
    harness.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    harness.hover_at(point);
    harness.run();
    harness.drag_at(point);
    harness.run();
    harness.drop_at(point);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    assert!(loop_envelope(&harness).is_empty(), "Alt+click removes the point");
    // Clear gain envelope in the clip's menu takes them all away.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(loop_envelope(&harness), lowered);
    harness.get_by_label("Clip Loop on Loop at bar 1").click_secondary();
    harness.run();
    harness.get_by_label("Clear gain envelope").click();
    harness.run();
    assert!(loop_envelope(&harness).is_empty(), "the menu clears it");
    // Alt+E stops editing: the body no longer takes clicks.
    harness.key_press_modifiers(Modifiers::ALT, Key::E);
    harness.run();
    harness.run();
    assert!(harness.query_by_label("Gain envelope of Loop").is_none());
    assert!(harness.query_by_label("Envelope: Off").is_some());
}

/// Several selected tracks go as one undo step, from Delete and from the track menu: one Ctrl+Z
/// brings them all back, one Ctrl+Shift+Z deletes them again (#1188).
#[test]
fn deleting_several_tracks_is_one_undo_step() {
    let gone = ["Drums", "Bass", "Keys"];
    let has = |h: &Harness<'static, App>, name: &str| names(h).iter().any(|n| n == name);
    let select = |h: &mut Harness<'static, App>| {
        h.get_by_label("Track Drums").click();
        h.run();
        h.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
        h.run();
        h.get_by_label("Track Keys").click_modifiers(Modifiers::COMMAND);
        h.run();
    };
    for menu in [false, true] {
        let mut harness = arrangement_app();
        let before = names(&harness);
        select(&mut harness);
        if menu {
            harness.get_by_label("Track Bass").click_secondary();
            harness.run();
            harness.get_by_label("Delete track").click();
        } else {
            harness.key_press(Key::Delete);
        }
        harness.run();
        assert!(gone.iter().all(|n| !has(&harness, n)), "menu {menu}: {:?}", names(&harness));
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run();
        assert_eq!(names(&harness), before, "menu {menu}: one undo brings all three back in their places");
        harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        harness.run();
        assert!(gone.iter().all(|n| !has(&harness, n)), "menu {menu}: one redo deletes them again");
    }
}

/// While a clip's right edge is held, its fade-out handle goes along with it on every frame, not
/// only once the edge is let go (#698).
#[test]
fn the_fade_handles_follow_a_right_edge_while_it_is_dragged() {
    let mut harness = window_with_step(audio_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness.get_by_label("Clip Loop on Loop at bar 1").click();
    harness.run();
    let handle = |h: &Harness<'static, App>| h.get_by_label("Fade-out of Loop on Loop").rect().center().x;
    let before = handle(&harness);
    // Left a bar: 32 points at 8 points a beat.
    let edge = harness.get_by_label("Right edge of Loop on Loop").rect().center();
    let to = edge - egui::vec2(32.0, 0.0);
    harness.hover_at(edge);
    harness.run();
    harness.drag_at(edge);
    harness.run();
    harness.hover_at(edge - egui::vec2(16.0, 0.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    let held = handle(&harness);
    assert!((before - held - 32.0).abs() < 2.0, "the handle moved with the held edge: {before} → {held}");
    harness.drop_at(to);
    harness.run();
    assert!((handle(&harness) - held).abs() < 2.0, "and stays there once it is let go");
}

/// A click on another clip of the same track moves the highlight in the frames the click makes:
/// the clip drawn before the clicked one shows it is no longer selected without the pointer
/// having to move again (#695). egui draws a frame after any input by itself, so here the frame
/// the click's own repaint asks for (`arrangement_view/clip.rs`) comes either way; this checks
/// what those frames show.
#[test]
fn the_selection_moves_at_once_to_another_clip_on_the_same_track() {
    let mut harness = arrangement_app();
    use egui_kittest::kittest::NodeT as _;
    let selected = |h: &Harness<'static, App>, label: &str| {
        h.get_by_label(label).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    let (first, later) = ("Clip Beat A on Drums at bar 1", "Clip Beat B on Drums at bar 17");
    click_name_bar(&mut harness, later);
    assert!(selected(&harness, later) && !selected(&harness, first));
    click_name_bar(&mut harness, first);
    assert!(selected(&harness, first), "the clicked clip shows it is selected");
    assert!(!selected(&harness, later), "the one before it no longer does");
    click_name_bar(&mut harness, later);
    assert!(selected(&harness, later) && !selected(&harness, first));
}

/// A selection rectangle dragged past the lanes' edge scrolls them along and picks the clips it
/// reaches that were out of view when the drag began (#691).
#[test]
fn a_selection_rectangle_past_the_edge_scrolls_and_picks_clips_out_of_view() {
    let mut harness = arrangement_app();
    harness.set_size(egui::vec2(900.0, 800.0));
    harness.run();
    // A clip by its track and the beat it starts on.
    let id = |h: &Harness<'static, App>, track: &str, start: f64| {
        let p = h.state().session().unwrap().project();
        let track = p.tracks.iter().find(|t| t.name == track).map(|t| t.id);
        let lane = p.arrangement.lanes.iter().find(|l| l.track == track).unwrap();
        lane.clips.iter().find(|c| (c.start - start).abs() < 1e-6).map(|c| c.id).unwrap()
    };
    // Root at bar 9, Chords 2 at bar 25.
    let (root, chords) = (id(&harness, "Bass", 32.0), id(&harness, "Keys", 96.0));
    assert!(harness.query_by_label("Clip Chords 2 on Keys at bar 25").is_none_or(|n| n.rect().left() > 900.0));
    // From the empty lower half of Bass's lane before Root, down to Keys and past the right edge.
    let bass = harness.get_by_label("Track Bass").rect();
    let keys = harness.get_by_label("Track Keys").rect();
    let from = egui::pos2(bass.right() + 40.0, bass.bottom() - 6.0);
    let past = egui::pos2(899.0, keys.center().y);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(egui::pos2(from.x + 40.0, past.y));
    harness.step();
    // Held past the edge, each frame scrolls a little further.
    for _ in 0..120 {
        harness.hover_at(past);
        harness.step();
    }
    let scrolled = harness.state().arrangement().scroll.x;
    assert!(scrolled > 200.0, "the lanes scrolled along: {scrolled}");
    harness.drop_at(past);
    harness.step();
    harness.run();
    let picked: Vec<_> = harness.state().arrangement().selected_clips().iter().map(|(_, c)| *c).collect();
    assert!(picked.contains(&root), "the clip where it began: {picked:?}");
    assert!(picked.contains(&chords), "a clip out of view when it began: {picked:?}");
}

/// A click on an unselected track's header outlines it from the first frame in the color it
/// keeps: the header's element is selected in the frame that selects the track, so its border is
/// not the unselected look's for one frame (a flicker, #1023's combined pull request).
#[test]
fn a_clicked_header_s_outline_does_not_flicker() {
    // The strokes of plain rectangles as wide as the header, inside it.
    fn outlines(h: &Harness<'static, App>, inside: egui::Rect) -> Vec<egui::Color32> {
        fn walk(shape: &egui::Shape, inside: egui::Rect, out: &mut Vec<egui::Color32>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, inside, out)),
                egui::Shape::Rect(rect)
                    if inside.expand(0.5).contains_rect(rect.rect)
                        && rect.rect.width() > inside.width() * 0.6
                        && rect.stroke.width > 0.0
                        && rect.stroke.color != egui::Color32::TRANSPARENT =>
                {
                    out.push(rect.stroke.color)
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        h.output().shapes.iter().for_each(|s| walk(&s.shape, inside, &mut out));
        out
    }
    let mut h = arrangement_app();
    h.run();
    let rect = h.get_by_label("Track Keys").rect();
    // Over the header's body, clear of its controls on the left.
    let at = rect.center() + egui::vec2(rect.width() * 0.3, 0.0);
    h.event(egui::Event::PointerMoved(at));
    h.step();
    assert!(outlines(&h, rect).is_empty(), "an unselected header has no outline");
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        h.step();
    }
    let first = outlines(&h, rect);
    for _ in 0..3 {
        h.step();
    }
    let settled = outlines(&h, rect);
    assert!(!settled.is_empty(), "the selected header is outlined");
    assert_eq!(first, settled, "the frame of the click outlines it as the frames after do");
}

#[test]
fn elapsed_time_is_below_the_tracks_and_shows_clock_labels() {
    let h = arrangement_app();
    let strip = h.get_by_label("Elapsed time").rect();
    let ruler = h.get_by_label("Ruler").rect();
    assert!(strip.top() > ruler.bottom());
    assert!(h.output().shapes.iter().any(|item| {
        matches!(&item.shape, egui::Shape::Text(t)
            if t.galley.text().contains("0:00") && strip.contains(t.visual_bounding_rect().center()))
    }));
}

#[test]
fn clicking_elapsed_time_keeps_the_picked_take_as_the_delete_target() {
    let mut h = window_with_drums_takes(8.0);
    h.get_by_label("Drums Take 2").click();
    h.run();
    let picked = h.state().arrangement().take_lanes_picked.clone();
    assert_eq!(picked.len(), 1);
    let at = h.get_by_label("Elapsed time").rect().center();
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.run();
    assert_eq!(h.state().arrangement().take_lanes_picked, picked);
    h.key_press(Key::Delete);
    h.run();
    let takes = &h.state().session().unwrap().project().arrangement.takes;
    assert_eq!(takes.len(), 1);
    assert_eq!(takes[0].name, "Take 1");
}

/// The loop brace's right-click menu, drawn with the kit's rows, turns looping off and on (#1688).
#[test]
fn the_loop_braces_menu_turns_looping_off_and_on() {
    let mut harness = arrangement_with_a_clicked_loop_brace();
    let enabled = |h: &Harness<'static, App>| h.state().session().is_some_and(|s| s.project().transport.loop_enabled);
    assert!(enabled(&harness));
    harness.get_by_label("Loop brace").click_secondary();
    harness.run();
    harness.get_by_label("Turn loop off").click();
    harness.run();
    assert!(!enabled(&harness));
    harness.get_by_label("Loop brace").click_secondary();
    harness.run();
    harness.get_by_label("Turn loop on").click();
    harness.run();
    assert!(enabled(&harness));
}

/// The Arrangement toolbar's grid button opens the grid's entries, drawn with the kit's rows; a
/// pick changes the grid the button shows (#1688).
#[test]
fn the_arrangement_toolbars_grid_button_opens_the_grid_entries() {
    use egui_kittest::kittest::NodeT;
    let mut harness = arrangement_app();
    let mut settings = suhina_ui::settings::Settings::default();
    settings.view.arrangement_toolbar = true;
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    let shown = |h: &Harness<'static, App>| h.get_by_label_contains("Arrangement grid").accesskit_node().label();
    let before = shown(&harness);
    harness.get_by_label_contains("Arrangement grid").click();
    harness.run();
    harness.get_by_label("Narrow grid").click();
    harness.run();
    assert!(harness.query_by_label("Narrow grid").is_none(), "the pick closed the menu");
    assert_ne!(shown(&harness), before, "the grid changed");
}

/// With the tracks zoomed so tall that they fill the view many times over, the wheel still
/// scrolls on past the last track to the empty space under it, where the grid goes on and the
/// buttons that add a track are.
#[test]
fn tall_tracks_scroll_on_to_the_empty_space_under_them() {
    let mut harness = arrangement_app();
    let at = harness.get_by_label("Clip Beat B on Drums at bar 17").rect().center_top() + egui::vec2(0.0, 6.0);
    harness.hover_at(at);
    harness.run();
    let wheel = |delta: f32, modifiers: Modifiers| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, delta),
        modifiers,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    };
    // Alt and the wheel make every lane as tall as it goes.
    harness.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    for _ in 0..20 {
        harness.input_mut().events.push(wheel(200.0, Modifiers::ALT));
        harness.run();
    }
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    // The wheel alone, down as far as it goes.
    for _ in 0..80 {
        harness.input_mut().events.push(wheel(-400.0, Modifiers::NONE));
        harness.run();
    }
    let button = harness.query_by_label("+ Audio track").map(|n| n.rect());
    let button = button.expect("the empty space under the tracks is in view");
    let screen = harness.ctx.content_rect();
    assert!(button.bottom() <= screen.bottom() && button.top() >= screen.top(), "{button:?} in {screen:?}");
}

/// A finger's drag on a touch screen from `from`, `by` along.
fn finger_drag(harness: &mut Harness<'static, App>, from: egui::Pos2, by: egui::Vec2) {
    let touch = |phase, pos| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(1),
        phase,
        pos,
        force: None,
    };
    harness.event(touch(egui::TouchPhase::Start, from));
    harness.drag_at(from);
    harness.step();
    for part in [0.25, 0.5, 0.75, 1.0] {
        let at = from + by * part;
        harness.event(touch(egui::TouchPhase::Move, at));
        harness.hover_at(at);
        harness.step();
    }
    harness.event(touch(egui::TouchPhase::End, from + by));
    harness.drop_at(from + by);
    harness.run();
}

/// #1997: a finger's drag from an empty spot of a lane, or from the empty space under the tracks,
/// moves the timeline and selects no time.
#[test]
fn a_finger_dragged_over_empty_space_moves_the_arrangement() {
    // Short frames: a finger held still for 0.8 seconds opens a menu instead of dragging.
    let mut harness = window_with_step(demo_app(), 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let drag = |harness: &mut Harness<'static, App>, from: egui::Pos2, by: f32| {
        finger_drag(harness, from, egui::vec2(by, 0.0));
        harness.state().arrangement().scroll.x
    };
    // Bass's lane is empty before Root at bar 9, 256 points in.
    let bass = harness.get_by_label("Track Bass").rect();
    let along = drag(&mut harness, egui::pos2(bass.right() + 230.0, bass.center().y), -200.0);
    assert!(along > 100.0, "the timeline follows the finger: {along}");
    assert!(harness.state().arrangement().time_selection().is_none(), "and no time is selected");
    // Under the tracks, back the other way.
    let button = harness.get_by_label("+ Audio track").rect();
    let back = drag(&mut harness, egui::pos2(button.center().x, button.bottom() + 40.0), 100.0);
    assert!(back < along - 50.0, "and from under the tracks: {along} -> {back}");
}

/// #1997: returns with no room above Main are scrolled to with a finger and with a bar of their own,
/// and the tracks stay where they are.
#[test]
fn a_finger_and_a_bar_scroll_the_returns_of_a_short_view() {
    let mut session = Session::new(suhina_session::blank_project());
    for _ in 0..8 {
        session.execute("return.add", &json!({})).unwrap();
    }
    let project = session.project();
    let is_return =
        |id| project.channel_of_track(id).is_some_and(|c| c.role == suhina_engine::model::ChannelRole::Effect);
    let returns: Vec<String> =
        project.tracks.iter().filter(|t| is_return(t.id)).map(|t| format!("Track {}", t.name)).collect();
    let (first, last) = (returns.first().unwrap().clone(), returns.last().unwrap().clone());
    let mut app = demo_app();
    app.set_session(session, &[]);
    let mut harness = window_with_step(app, 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.set_size(egui::vec2(1280.0, 500.0));
    harness.run();
    let row = harness.get_by_label(&first).rect();
    let main = harness.get_by_label("Select Main").rect();
    // The whole row, between where the first return began and Main.
    let shown = |h: &Harness<'static, App>, name: &str| {
        h.query_by_label(name).map(|r| r.rect()).is_some_and(|r| {
            r.height() > row.height() - 1.0 && r.top() > row.top() - 1.0 && r.bottom() < main.top() + 1.0
        })
    };
    assert!(shown(&harness, &first) && !shown(&harness, &last), "the last return has no room");
    finger_drag(&mut harness, egui::pos2(row.right() + 230.0, row.center().y), egui::vec2(0.0, -180.0));
    assert!(shown(&harness, &last) && !shown(&harness, &first), "the returns follow the finger");
    assert_eq!(harness.get_by_label("Select Main").rect(), main, "Main stays");
    assert_eq!(harness.state().arrangement().scroll, egui::Vec2::ZERO, "and so do the tracks");
    // Back with the bar at the right end of their rows.
    let bar = harness
        .query_all_by_role(egui::accesskit::Role::ScrollBar)
        .map(|bar| bar.rect())
        .find(|bar| bar.height() > bar.width() && bar.top() >= row.top() - 1.0 && bar.bottom() <= main.top() + 1.0)
        .unwrap();
    let from = egui::pos2(bar.center().x, bar.bottom() - 5.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from - egui::vec2(0.0, 200.0));
    harness.step();
    harness.drop_at(from - egui::vec2(0.0, 200.0));
    harness.run();
    assert!(shown(&harness, &first) && !shown(&harness, &last), "the bar brings the first back");
}

/// #1997: tracks further down than the view reaches are scrolled to with the bar beside them.
#[test]
fn the_arrangement_has_a_scroll_bar_down_its_tracks() {
    let mut session = Session::new(demo_project());
    for _ in 0..30 {
        session.execute("track.add", &json!({ "kind": "midi" })).unwrap();
    }
    let mut app = demo_app();
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let bar = harness
        .query_all_by_role(egui::accesskit::Role::ScrollBar)
        .map(|bar| bar.rect())
        .find(|bar| bar.height() > bar.width())
        .unwrap();
    let from = egui::pos2(bar.center().x, bar.top() + 10.0);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + egui::vec2(0.0, 100.0));
    harness.run();
    harness.drop_at(from + egui::vec2(0.0, 100.0));
    harness.run();
    assert!(harness.state().arrangement().scroll.y > 100.0, "{}", harness.state().arrangement().scroll.y);
}

#[test]
fn double_clicking_the_brace_disables_the_loop_and_keeps_the_range() {
    let mut h = window_with_step(demo_app(), 1.0 / 60.0);
    h.get_by_label("Arrangement view").click();
    h.run();
    h.state_mut().run(&Action::new("transport.setLoop", json!({ "start": 4.0, "end": 12.0, "enabled": true })));
    h.run();
    let row = h.get_by_label("Loop brace").rect();
    let at = egui::pos2(row.left() + 64.0, row.center().y);
    double_click_at(&mut h, at);
    h.run();
    let transport = &h.state().session().unwrap().project().transport;
    assert!(!transport.loop_enabled);
    assert_eq!(transport.loop_range.map(|r| (r.start, r.end)), Some((4.0, 12.0)));
}

/// Short frames expose seeks that accidentally wait for the double-click interval.
#[allow(clippy::unwrap_used)]
fn ruler_with_player() -> (Harness<'static, App>, suhina_engine::Renderer) {
    let project = demo_project();
    let mut renderer =
        suhina_engine::Renderer::stopped(&project, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .unwrap();
    let mut session = Session::new(project);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut h = window_with_step(app, 1.0 / 60.0);
    h.get_by_label("Arrangement view").click();
    h.run();
    (h, renderer)
}

fn click_ruler_at_bar_five(h: &mut Harness<'static, App>) {
    let ruler = h.get_by_label("Ruler").rect();
    let at = egui::pos2(ruler.left() + 130.0, ruler.center().y);
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.drop_at(at);
    h.step();
}

#[test]
fn ruler_seek_without_quantization_is_immediate_and_does_not_repeat_on_return() {
    let (mut h, mut renderer) = ruler_with_player();
    let monitor = renderer.monitor();
    h.state_mut().projects_mut().execute("launcher.setQuantization", &json!({"value": "none"})).unwrap();
    h.state_mut().projects_mut().execute("transport.play", &json!({})).unwrap();
    render_a_block(&mut renderer);
    click_ruler_at_bar_five(&mut h);
    render_a_block(&mut renderer);
    assert!((16.0..16.01).contains(&monitor.beat()), "{}", monitor.beat());
    h.get_by_label("Launcher view").click();
    h.run_steps(25);
    for _ in 0..100 {
        render_a_block(&mut renderer);
    }
    let before = monitor.beat();
    h.get_by_label("Arrangement view").click();
    h.run_steps(3);
    render_a_block(&mut renderer);
    assert!(monitor.beat() > before);
    assert_eq!(monitor.pending_jump(), None);
}

#[test]
fn ruler_seek_just_before_the_bar_lands_on_that_boundary() {
    let (mut h, mut renderer) = ruler_with_player();
    let monitor = renderer.monitor();
    // At 120 BPM the next bar is 100 ms away, inside the double-click interval.
    h.state_mut().projects_mut().execute("transport.setStart", &json!({"beats": 3.8})).unwrap();
    h.state_mut().projects_mut().execute("transport.play", &json!({})).unwrap();
    render_a_block(&mut renderer);
    assert!((3.8..3.81).contains(&monitor.beat()));
    click_ruler_at_bar_five(&mut h);
    render_a_block(&mut renderer);
    assert_eq!(monitor.pending_jump(), Some(16.0));
    for _ in 0..75 {
        render_a_block(&mut renderer);
    }
    assert!((16.0..16.01).contains(&monitor.beat()), "{}", monitor.beat());
    assert_eq!(monitor.pending_jump(), None);
}

#[test]
fn ruler_menu_fits_during_playback_without_scheduling_a_jump() {
    let (mut h, mut renderer) = ruler_with_player();
    let monitor = renderer.monitor();
    h.state_mut().projects_mut().execute("transport.play", &json!({})).unwrap();
    render_a_block(&mut renderer);
    h.run_steps(2);
    let clip = "Clip Beat A on Drums at bar 1";
    let before = h.get_by_label(clip).rect().width();
    h.get_by_label("Ruler").click_secondary();
    h.run_steps(3);
    h.get_by_label("Show all clips").click();
    h.run_steps(3);
    render_a_block(&mut renderer);
    assert_ne!(h.get_by_label(clip).rect().width(), before);
    assert!(monitor.running() && monitor.beat() < 0.01);
    assert_eq!(monitor.pending_jump(), None);
}

#[test]
fn double_click_and_ruler_menu_fit_the_same_song() {
    let (mut h, mut renderer) = ruler_with_player();
    h.state_mut().projects_mut().execute("transport.setStart", &json!({"beats": 8.0})).unwrap();
    render_a_block(&mut renderer);
    h.run();
    let ruler = h.get_by_label("Ruler").rect();
    let label = "Clip Beat A on Drums at bar 1";
    let initial = h.get_by_label(label).rect();
    let at = ruler.center();
    double_click_at(&mut h, at);
    h.run();
    render_a_block(&mut renderer);
    assert_eq!(renderer.monitor().start_beat(), 8.0);
    let fitted = h.get_by_label(label).rect();
    assert_ne!(initial.width(), fitted.width());
    let mut h = arrangement_app();
    assert_eq!(h.get_by_label(label).rect().x_range(), initial.x_range());
    h.get_by_label("Ruler").click_secondary();
    h.run();
    h.get_by_label("Show all clips").click();
    h.run();
    assert_eq!(h.get_by_label(label).rect().x_range(), fitted.x_range());
}

#[test]
fn double_clicking_a_time_signature_fits_and_restores_the_start_marker() {
    let (mut h, mut renderer) = ruler_with_player();
    h.state_mut().run(&Action::new("timeSignature.add", json!({"bar": 5, "numerator": 3, "denominator": 4})));
    h.state_mut().run(&Action::new("transport.setStart", json!({"beats": 8.0})));
    render_a_block(&mut renderer);
    h.run();
    let clip = "Clip Beat A on Drums at bar 1";
    let before = h.get_by_label(clip).rect().width();
    let at = h.get_by_label("Time-signature change at bar 5").rect().center();
    double_click_at(&mut h, at);
    render_a_block(&mut renderer);
    assert_ne!(h.get_by_label(clip).rect().width(), before);
    assert_eq!(renderer.monitor().start_beat(), 8.0);
}

#[test]
fn clicks_on_adjoining_rows_are_independent_in_either_order() {
    for brace_first in [false, true] {
        for gap in [2., 9.] {
            let (mut h, mut renderer) = ruler_with_player();
            h.state_mut().run(&Action::new("transport.setLoop", json!({"start":4.0,"end":12.0,"enabled":true})));
            render_a_block(&mut renderer);
            h.run_steps(8);
            let r = h.get_by_label("Ruler").rect();
            let b = h.get_by_label("Loop brace").rect();
            let ruler = egui::pos2(r.left() + 64., r.bottom() - gap);
            let brace = egui::pos2(ruler.x, b.top() + gap);
            for at in if brace_first { [brace, ruler] } else { [ruler, brace] } {
                h.hover_at(at);
                h.step();
                h.drag_at(at);
                h.drop_at(at);
                h.step();
                render_a_block(&mut renderer);
            }
            assert!(h.state().session().unwrap().project().transport.loop_enabled);
            assert_eq!(renderer.monitor().start_beat(), if brace_first { 8. } else { 4. });
        }
    }
}

// A busy window can deliver both presses and releases before the next frame.
fn two_clicks_in_one_frame(h: &mut Harness<'static, App>, first: egui::Pos2, second: egui::Pos2) {
    h.hover_at(first);
    h.step();
    for pos in [first, second] {
        h.input_mut().events.push(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
    }
    h.step();
}

#[test]
fn ruler_clicks_in_one_frame_fit_without_moving_the_start() {
    let (mut h, mut renderer) = ruler_with_player();
    let ruler = h.get_by_label("Ruler").rect();
    let at = |x| egui::pos2(ruler.left() + x, ruler.center().y);
    h.hover_at(at(64.));
    h.step();
    h.drag_at(at(64.));
    h.drop_at(at(64.));
    h.step();
    render_a_block(&mut renderer);
    h.run_steps(20);
    assert_eq!(renderer.monitor().start_beat(), 8.);

    let before = h.state().arrangement().beat_width;
    two_clicks_in_one_frame(&mut h, at(128.), at(130.));
    render_a_block(&mut renderer);
    assert_eq!(renderer.monitor().start_beat(), 8.);
    assert_ne!(h.state().arrangement().beat_width, before);
}

#[test]
fn ruler_clicks_in_one_frame_seek_to_the_first_click_during_playback() {
    let (mut h, mut renderer) = ruler_with_player();
    h.state_mut().projects_mut().execute("launcher.setQuantization", &json!({"value": "none"})).unwrap();
    h.state_mut().projects_mut().execute("transport.play", &json!({})).unwrap();
    render_a_block(&mut renderer);
    let width = h.state().arrangement().beat_width;
    let ruler = h.get_by_label("Ruler").rect();
    // Straddle the midpoint between grid lines at beats 12 and 16.
    let middle = egui::pos2(ruler.left() + 14. * width, ruler.center().y);
    let offset = egui::vec2(1., 0.);
    two_clicks_in_one_frame(&mut h, middle - offset, middle + offset);
    render_a_block(&mut renderer);
    let beat = renderer.monitor().beat();
    assert!((12.0..12.01).contains(&beat), "{beat}");
    assert_eq!(h.state().arrangement().beat_width, width);
}

#[test]
fn brace_clicks_in_one_frame_must_both_hit_the_brace() {
    let (mut h, mut renderer) = ruler_with_player();
    h.state_mut().run(&Action::new("transport.setLoop", json!({"start":4.0,"end":12.0,"enabled":true})));
    render_a_block(&mut renderer);
    h.run_steps(8);
    let b = h.get_by_label("Loop brace").rect();
    let at = |x| egui::pos2(b.left() + x, b.center().y);
    // At 8 points per beat the left grip starts at x = 32 - 10.
    two_clicks_in_one_frame(&mut h, at(20.), at(23.));
    assert!(h.state().session().unwrap().project().transport.loop_enabled);
    two_clicks_in_one_frame(&mut h, at(64.), at(65.));
    let transport = &h.state().session().unwrap().project().transport;
    assert!(!transport.loop_enabled);
    assert_eq!(transport.loop_range.map(|r| (r.start, r.end)), Some((4., 12.)));
}

#[test]
fn adjoining_row_clicks_in_one_frame_are_not_a_double_click() {
    let (mut h, mut renderer) = ruler_with_player();
    h.state_mut().run(&Action::new("transport.setLoop", json!({"start":4.0,"end":12.0,"enabled":true})));
    render_a_block(&mut renderer);
    h.run_steps(8);
    let r = h.get_by_label("Ruler").rect();
    let b = h.get_by_label("Loop brace").rect();
    let ruler = egui::pos2(r.left() + 64., r.bottom() - 2.);
    let brace = egui::pos2(ruler.x, b.top() + 2.);
    let width = h.state().arrangement().beat_width;
    two_clicks_in_one_frame(&mut h, ruler, brace);
    render_a_block(&mut renderer);
    assert!(h.state().session().unwrap().project().transport.loop_enabled);
    assert_eq!(renderer.monitor().start_beat(), 4.);
    h.run_steps(20);
    two_clicks_in_one_frame(&mut h, brace, ruler);
    render_a_block(&mut renderer);
    assert_eq!(renderer.monitor().start_beat(), 8.);
    assert_eq!(h.state().arrangement().beat_width, width);
}
