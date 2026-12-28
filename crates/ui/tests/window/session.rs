// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Launcher view: slots, scenes, launching, stop buttons, slot menus and drags between the views.

use super::*;

/// With more tracks than the view shows, the buttons that add a track stay whole at the end of
/// the sideways scroll instead of shrinking to nothing (reported on Discord).
#[test]
fn the_add_track_buttons_keep_their_width_with_many_tracks() {
    let mut session = Session::new(demo_project());
    for _ in 0..40 {
        session.execute("track.add", &json!({ "kind": "midi" })).unwrap();
    }
    let many = SessionHarness {
        grid: TrackGrid::build(session.project(), None),
        state: SessionViewState::default(),
        actions: Vec::new(),
    };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(SIZE).build_ui_state(
        |ui, v: &mut SessionHarness| session_view::show(ui, &v.grid, &[], &mut v.state, &mut v.actions),
        many,
    );
    theme::install(&harness.ctx);
    harness.run();
    // Scrolled as far right as it goes.
    harness.state_mut().state.scroll.x = f32::MAX;
    harness.run();
    // As wide as with a few tracks.
    let few = view();
    for label in ["+ MIDI track", "+ Audio track", "+ Return track"] {
        let (width, wanted) = (harness.get_by_label(label).rect().width(), few.get_by_label(label).rect().width());
        assert!(width >= wanted - 0.5, "{label} is {width} px wide, not {wanted}");
    }
    assert_eq!(clicked(&mut harness, "+ MIDI track")[0].id, "track.add");
}

#[test]
fn clicking_a_clip_launches_it() {
    let mut harness = view();
    assert_eq!(
        clicked(&mut harness, "Launch Walk on Bass (scene 2)"),
        [Action::new("clip.launch", json!({ "track": 2, "scene": 1 }))]
    );
}

#[test]
fn clicking_an_empty_slot_with_a_stop_button_stops_the_track() {
    let mut harness = view();
    assert_eq!(
        clicked(&mut harness, "Stop Keys (scene 1)"),
        [Action::new("clip.launch", json!({ "track": 3, "scene": 0 }))]
    );
}

#[test]
fn scenes_and_stop_buttons_send_their_commands() {
    let mut harness = view();
    assert_eq!(clicked(&mut harness, "Launch scene 3 Build"), [Action::new("scene.launch", json!({ "scene": 2 }))]);
    // A playing row's click stops its clips.
    harness.state_mut().grid.scenes[2].playing = true;
    harness.run();
    assert_eq!(clicked(&mut harness, "Stop scene 3 Build"), [Action::new("scene.stop", json!({ "scene": 2 }))]);
    harness.state_mut().grid.scenes[2].playing = false;
    harness.run();
    assert_eq!(clicked(&mut harness, "Stop Drums"), [Action::new("track.stop", json!({ "track": 1 }))]);
    assert_eq!(clicked(&mut harness, "Stop all clips"), [Action::new("launcher.stopAll", json!({}))]);
    // Under Stop all, a scene added after the last.
    assert_eq!(clicked(&mut harness, "Add a scene"), [Action::new("scene.insert", json!({}))]);
    assert_eq!(
        clicked(&mut harness, "Turn Vox off"),
        [Action::new("track.setMute", json!({ "tracks": [4], "mute": true }))]
    );
}

#[test]
fn a_scene_menu_inserts_duplicates_and_deletes_scenes() {
    let mut harness = view();
    for (entry, action) in [
        ("Insert scene below", Action::new("scene.insert", json!({ "scene": 3 }))),
        ("Duplicate scene", Action::new("scene.duplicate", json!({ "scene": 2 }))),
        ("Delete scene", Action::new("scene.delete", json!({ "scene": 2 }))),
    ] {
        harness.state_mut().actions.clear();
        harness.get_by_label("Launch scene 3 Build").click_secondary();
        harness.run();
        harness.get_by_label(entry).click();
        harness.run();
        assert_eq!(harness.state().actions, [action], "{entry}");
    }
}

#[test]
fn a_folded_group_hides_its_columns_in_the_session_view() {
    // Drums (track 1) inside the group.
    let mut project = project_with_a_group();
    project.tracks[0].parent = Some(suhina_engine::model::TrackId(20));
    let group = project.tracks.pop().unwrap();
    project.tracks.insert(0, group);
    let view =
        SessionHarness { grid: TrackGrid::build(&project, None), state: SessionViewState::default(), actions: vec![] };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(SIZE).build_ui_state(
        |ui, v: &mut SessionHarness| session_view::show(ui, &v.grid, &[], &mut v.state, &mut v.actions),
        view,
    );
    theme::install(&harness.ctx);
    harness.run();
    assert!(harness.query_by_label("Track Drums").is_some());
    harness.get_by_label("Fold Group").click();
    harness.run();
    assert!(harness.query_by_label("Track Drums").is_none());
    assert!(harness.query_by_label("Track Bass").is_some());
    harness.get_by_label("Unfold Group").click();
    harness.run();
    assert!(harness.query_by_label("Track Drums").is_some());
    assert!(harness.state().actions.is_empty());
}

/// A block of slots is counted across the track columns the view shows: a group's own column is
/// never in it, nor, while the group is folded, the tracks inside it (#1317).
#[test]
fn a_block_of_slots_counts_only_the_track_columns_shown() {
    let mut project = project_with_a_group();
    project.tracks[0].parent = Some(suhina_engine::model::TrackId(20));
    let drums = project.tracks[0].id;
    let group = project.tracks.pop().unwrap();
    project.tracks.insert(0, group);
    let view =
        SessionHarness { grid: TrackGrid::build(&project, None), state: SessionViewState::default(), actions: vec![] };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(SIZE).build_ui_state(
        |ui, v: &mut SessionHarness| session_view::show(ui, &v.grid, &[], &mut v.state, &mut v.actions),
        view,
    );
    theme::install(&harness.ctx);
    harness.run();
    let columns = harness.state().state.slot_columns().to_vec();
    assert!(!columns.contains(&suhina_engine::model::TrackId(20)), "no group column: {columns:?}");
    assert!(columns.contains(&drums), "the track in the group, unfolded");
    harness.get_by_label("Fold Group").click();
    harness.run();
    let columns = harness.state().state.slot_columns().to_vec();
    assert!(!columns.contains(&drums), "folded away: {columns:?}");
    assert!(!columns.is_empty());
}

#[test]
fn dragging_a_session_column_header_moves_the_track() {
    let mut harness = window(demo_app());
    let from = harness.get_by_label("Track Vox").rect().center();
    // Three columns left (117 points each), into the left half of Drums.
    let to = from - egui::vec2(3.0 * 117.0 + 30.0, 0.0);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from - egui::vec2(60.0, 0.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    assert_eq!(names(&harness)[..4], ["Vox", "Drums", "Bass", "Keys"]);
}

/// The name of each clip's content in Keys' slots, `None` for an empty slot.
fn keys_slots(harness: &Harness<'static, App>) -> Vec<Option<String>> {
    let Some(session) = harness.state().session() else { return Vec::new() };
    let p = session.project();
    let keys = p.tracks.iter().find(|t| t.name == "Keys").map(|t| t.id);
    let column = p.launcher.columns.iter().find(|c| Some(c.track) == keys);
    column
        .map(|c| {
            c.slots
                .iter()
                .map(|s| s.clip.as_ref().and_then(|clip| p.content(clip.content)).map(|c| c.name.clone()))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_double_click_on_an_empty_slot_of_a_midi_track_makes_an_empty_clip_there() {
    let mut harness = window_with_step(demo_app(), 1.0 / 60.0);
    assert_eq!(keys_slots(&harness).first(), Some(&None));
    let at = harness.get_by_label("Stop Keys (scene 1)").rect().center();
    double_click_at(&mut harness, at);
    assert_eq!(keys_slots(&harness).first(), Some(&Some("MIDI clip".to_string())));
    assert!(harness.query_by_label("Launch MIDI clip on Keys (scene 1)").is_some());
    // One undo step takes it back.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(keys_slots(&harness).first(), Some(&None));
    // A double-click on a slot with a clip launches it and makes nothing.
    let before = harness.state().session().map(|s| s.project().clone());
    let at = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    double_click_at(&mut harness, at);
    assert_eq!(harness.state().session().map(|s| s.project().clone()), before);
}

#[test]
fn a_double_click_on_an_empty_slot_of_an_audio_track_makes_an_empty_clip_there() {
    let mut harness = window_with_step(demo_app(), 1.0 / 60.0);
    // An audio track next to the demo's MIDI ones.
    harness.get_by_label("+ Audio track").click();
    harness.run();
    assert!(harness.query_by_label("Stop 5 Audio (scene 1)").is_some(), "the track's empty slot is there");
    let at = harness.get_by_label("Stop 5 Audio (scene 1)").rect().center();
    double_click_at(&mut harness, at);
    assert!(
        harness.query_by_label("Launch Audio clip on 5 Audio (scene 1)").is_some(),
        "the empty audio clip is there"
    );
    // One undo step takes it back.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(harness.query_by_label("Stop 5 Audio (scene 1)").is_some(), "the slot is empty again");
}

#[test]
fn the_delete_key_takes_a_selected_slot_clip_off_its_slot() {
    let mut harness = window_with_step(demo_app(), 1.0 / 60.0);
    // A double-click makes the empty clip in Keys' slot; its name area selects the clip.
    let at = harness.get_by_label("Stop Keys (scene 1)").rect().center();
    double_click_at(&mut harness, at);
    harness.get_by_label("Select MIDI clip on Keys (scene 1)").click();
    harness.run();
    // Delete takes the selected clip off its slot: the empty slot's stop control is back.
    harness.key_press(Key::Delete);
    harness.run();
    assert!(harness.query_by_label("Stop Keys (scene 1)").is_some(), "the slot is empty again");
    assert!(harness.query_by_label("Launch MIDI clip on Keys (scene 1)").is_none(), "the clip is gone");
    // One undo puts it back.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(harness.query_by_label("Launch MIDI clip on Keys (scene 1)").is_some(), "the clip is back");
}

#[test]
fn a_clips_name_selects_it_and_its_mark_launches_it() {
    let mut harness = view();
    let walk = (TrackId(2), 1);
    assert!(clicked(&mut harness, "Select Walk on Bass (scene 2)").is_empty(), "selecting does not launch");
    assert_eq!(harness.state().state.selected_slot, Some(walk));
    assert_eq!(harness.state().state.selected, Some(TrackId(2)), "its track is selected with it");

    // A launch selects the clip too, unless Select on launch is off.
    assert_eq!(
        clicked(&mut harness, "Launch Chords 1 on Keys (scene 2)"),
        [Action::new("clip.launch", json!({ "track": 3, "scene": 1 }))]
    );
    assert_eq!(harness.state().state.selected_slot, Some((TrackId(3), 1)));
    harness.state_mut().state.keep_selection_on_launch = true;
    clicked(&mut harness, "Launch Walk on Bass (scene 2)");
    assert_eq!(harness.state().state.selected_slot, Some((TrackId(3), 1)));

    // A track's header selects the track and ends the clip's selection.
    clicked(&mut harness, "Track Drums");
    assert_eq!((harness.state().state.selected_slot, harness.state().state.selected), (None, Some(TrackId(1))));
}

#[test]
fn the_arrows_step_through_the_slots_of_tracks_and_stop_at_the_edges() {
    use suhina_ui::session::session_view::{Step, step_slot};
    let grid = TrackGrid::build(&demo_project(), None);
    let (drums, bass, vox) = (TrackId(1), TrackId(2), TrackId(4));
    assert_eq!(step_slot(&grid, (bass, 1), Step::Up), Some((bass, 0)));
    assert_eq!(step_slot(&grid, (bass, 1), Step::Down), Some((bass, 2)));
    assert_eq!(step_slot(&grid, (bass, 1), Step::Left), Some((drums, 1)));
    assert_eq!(step_slot(&grid, (bass, 1), Step::Right), Some((TrackId(3), 1)));
    assert_eq!(step_slot(&grid, (bass, 0), Step::Up), None);
    assert_eq!(step_slot(&grid, (bass, 5), Step::Down), None);
    assert_eq!(step_slot(&grid, (drums, 2), Step::Left), None);
    // Return tracks have no slots, so the last track is the edge.
    assert_eq!(step_slot(&grid, (vox, 2), Step::Right), None);
    assert_eq!(step_slot(&grid, (TrackId(10), 0), Step::Down), None, "a return track is not in the grid of slots");
}

#[test]
fn a_slots_menu_copies_its_clip_and_pastes_once_something_is_copied() {
    let mut harness = view();
    harness.get_by_label("Launch Walk on Bass (scene 2)").click_secondary();
    harness.run();
    assert_eq!(harness.state().state.selected_slot, Some((suhina_engine::model::TrackId(2), 1)));
    harness.state_mut().actions.clear();
    harness.get_by_label_contains("Copy").click();
    harness.run();
    assert_eq!(harness.state().actions, [Action::new("clip.copy", json!({ "track": 2, "scene": 1 }))]);

    // Nothing copied: Paste is there but does nothing.
    harness.get_by_label("Stop Keys (scene 1)").click_secondary();
    harness.run();
    harness.state_mut().actions.clear();
    harness.get_by_label_contains("Paste").click();
    harness.run();
    assert!(harness.state().actions.is_empty());
    harness.key_press(Key::Escape);
    harness.run();

    harness.state_mut().state.can_paste = true;
    harness.run();
    harness.get_by_label("Stop Keys (scene 1)").click_secondary();
    harness.run();
    harness.state_mut().actions.clear();
    harness.get_by_label_contains("Paste").click();
    harness.run();
    assert_eq!(harness.state().actions, [Action::new("clip.paste", json!({ "track": 3, "scene": 0 }))]);
}

#[test]
fn a_playing_trigger_clips_click_stops_it() {
    let mut harness = view();
    // Walk's slot in scene 2, playing: its mark is the stop square, and the click stops the
    // track (a trigger clip listens for no release, so the press stops instead of relaunching).
    harness.state_mut().grid.columns[1].slots[1].state = SlotState::Playing;
    harness.run();
    assert_eq!(
        clicked(&mut harness, "Stop Walk on Bass (scene 2)"),
        [Action::new("track.stop", json!({ "track": 2 }))]
    );
}

#[test]
fn clicking_a_slot_selects_it_and_still_launches_or_stops() {
    let mut harness = view();
    assert_eq!(
        clicked(&mut harness, "Stop Keys (scene 1)"),
        [Action::new("clip.launch", json!({ "track": 3, "scene": 0 }))]
    );
    assert_eq!(harness.state().state.selected_slot, Some((suhina_engine::model::TrackId(3), 0)));
    clicked(&mut harness, "Launch Walk on Bass (scene 2)");
    assert_eq!(harness.state().state.selected_slot, Some((suhina_engine::model::TrackId(2), 1)));
}

/// What Drums' slot in `scene` (from 0) holds: its clip's content name.
fn drums_slot(harness: &Harness<'static, App>, scene: usize) -> Option<String> {
    let session = harness.state().session()?;
    let p = session.project();
    let clip = p.launcher.columns[0].slots[scene].clip.as_ref()?;
    p.content(clip.content).map(|c| c.name.clone())
}

/// After Escape, the rest of an arrangement clip's drag carries it nowhere: Tab with the button
/// still held shows the Launcher view, and letting go over a slot copies nothing into it (#1158).
#[test]
fn an_arrangement_clip_drag_let_go_of_with_escape_is_not_carried_by_tab() {
    let mut harness = arrangement_app();
    let from = harness.get_by_label("Clip Fill on Drums at bar 29").rect().center_top() + egui::vec2(0.0, 6.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from + egui::vec2(10.0, 0.0));
    harness.step();
    assert!(harness.state().arrangement().dragged_clip().is_some(), "the clip is dragged");
    harness.key_press(Key::Escape);
    harness.step();
    harness.hover_at(from + egui::vec2(14.0, 0.0));
    harness.step();
    assert_eq!(harness.state().arrangement().dragged_clip(), None, "nothing is held after Escape");
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Session);
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    assert_eq!(drums_slot(&harness, 4), None, "no clip was copied into the slot");
}

/// Pressing Tab while an arrangement clip is dragged switches the view and the drag goes on
/// as a carry: let go over a slot, the clip is copied into it (#1063).
#[test]
fn an_arrangement_clip_dragged_with_tab_switch_drops_into_a_slot() {
    let mut harness = arrangement_app();
    let from = harness.get_by_label("Clip Fill on Drums at bar 29").rect().center_top() + egui::vec2(0.0, 6.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from + egui::vec2(10.0, 0.0));
    harness.step();
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Session);
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    assert_eq!(drums_slot(&harness, 4).as_deref(), Some("Fill"));
    let starts: Vec<f64> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect())
        .unwrap_or_default();
    assert_eq!(starts, [0.0, 64.0, 112.0, 128.0], "the arrangement clip stays where it was");
}

/// Pressing Tab while a slot's clip is dragged switches the view and the drag goes on as a
/// carry: let go over a lane, the clip is copied there (#1063).
#[test]
fn a_slot_clip_dragged_with_tab_switch_drops_on_a_lane() {
    let mut harness = window(demo_app());
    let from = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from + egui::vec2(0.0, 12.0));
    harness.step();
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Arrangement);
    // Bars 1 to 8 of Bass are empty; Root starts at bar 9, 8 points a beat.
    let root = harness.get_by_label("Clip Root on Bass at bar 9").rect();
    let to = egui::pos2(root.left() - 16.0 * 8.0, root.center().y);
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    let bass: Vec<(f64, f64)> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[1].clips.iter().map(|c| (c.start, c.length)).collect())
        .unwrap_or_default();
    assert!(bass.contains(&(16.0, 4.0)), "{bass:?}");
    assert!(matches!(harness.state().status(), Status::Done(text) if text.contains("Copied Walk to Bass")));
}

#[test]
fn an_arrangement_clip_copied_with_ctrl_c_pastes_into_the_selected_slot() {
    let mut harness = arrangement_app();
    harness.get_by_label("Clip Fill on Drums at bar 29").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    harness.key_press(Key::Tab);
    harness.run();
    assert_eq!(harness.state().view(), View::Session);
    // Ctrl+V with no slot picked says what to do.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    assert!(matches!(harness.state().status(), Status::Hint(_)));
    harness.get_by_label("Stop Drums (scene 5)").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    assert_eq!(drums_slot(&harness, 4).as_deref(), Some("Fill"));
    let arranged = harness.state().session().map_or(0, |s| s.project().arrangement.lanes[0].clips.len());
    assert_eq!(arranged, 4, "the arrangement keeps its clips");
    // One undo step empties the slot again.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(drums_slot(&harness, 4), None);

    // A slot's clip copies with Ctrl+C and pastes into another slot.
    harness.get_by_label("Launch Fill on Drums (scene 4)").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    harness.get_by_label("Stop Drums (scene 5)").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    assert_eq!(drums_slot(&harness, 4).as_deref(), Some("Fill"));
}

/// Holds the pointer still for a second, a frame at a time, so a hover that waits fires.
fn wait_over(harness: &mut Harness<'static, App>, at: egui::Pos2) {
    for _ in 0..4 {
        harness.hover_at(at);
        harness.step();
    }
}

#[test]
fn an_arrangement_clip_dragged_over_the_session_switch_drops_into_a_slot() {
    let mut harness = arrangement_app();
    let from = harness.get_by_label("Clip Fill on Drums at bar 29").rect().center_top() + egui::vec2(0.0, 6.0);
    let switch = harness.get_by_label("Launcher view").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from + egui::vec2(10.0, 0.0));
    harness.step();
    wait_over(&mut harness, switch);
    assert_eq!(harness.state().view(), View::Session);
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    assert_eq!(drums_slot(&harness, 4).as_deref(), Some("Fill"));
    let starts: Vec<f64> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect())
        .unwrap_or_default();
    assert_eq!(starts, [0.0, 64.0, 112.0, 128.0], "the arrangement clip stays where it was");
}

#[test]
fn a_slot_clip_dragged_over_the_arrangement_switch_drops_on_a_lane() {
    let mut harness = window(demo_app());
    let from = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    let switch = harness.get_by_label("Arrangement view").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from + egui::vec2(0.0, 12.0));
    harness.step();
    wait_over(&mut harness, switch);
    assert_eq!(harness.state().view(), View::Arrangement);
    // Bars 1 to 8 of Bass are empty; Root starts at bar 9, 8 points a beat.
    let root = harness.get_by_label("Clip Root on Bass at bar 9").rect();
    let to = egui::pos2(root.left() - 16.0 * 8.0, root.center().y);
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    let bass: Vec<(f64, f64)> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[1].clips.iter().map(|c| (c.start, c.length)).collect())
        .unwrap_or_default();
    assert!(bass.contains(&(16.0, 4.0)), "{bass:?}");
    assert!(matches!(harness.state().status(), Status::Done(text) if text.contains("Copied Walk to Bass")));
}

/// Holding the mouse down on an arrangement clip and pressing Tab, before the pointer has
/// moved enough for the drag to be decided, carries it the same way: let go over a slot and
/// the clip is copied into it (#1063).
#[test]
fn an_arrangement_clip_pressed_with_tab_switch_drops_into_a_slot() {
    let mut harness = arrangement_app();
    let from = harness.get_by_label("Clip Fill on Drums at bar 29").rect().center_top() + egui::vec2(0.0, 6.0);
    harness.hover_at(from);
    harness.step();
    // The press, a frame for the view to see it, then Tab — the pointer never moves.
    harness.drag_at(from);
    harness.step();
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Session);
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    assert_eq!(drums_slot(&harness, 4).as_deref(), Some("Fill"));
    let starts: Vec<f64> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect())
        .unwrap_or_default();
    assert_eq!(starts, [0.0, 64.0, 112.0, 128.0], "the arrangement clip stays where it was");
}

/// Holding the mouse down on a slot's clip and pressing Tab, before the pointer has moved
/// enough for the drag to be decided, selects the slot and carries the clip the same way: let
/// go over a lane and the clip is copied there (#1063).
#[test]
fn a_slot_clip_pressed_with_tab_switch_drops_on_a_lane() {
    let mut harness = window(demo_app());
    let from = harness.get_by_label("Select Walk on Bass (scene 2)").rect().center();
    harness.hover_at(from);
    harness.step();
    // The press, a frame for the view to see it: the slot is selected at once.
    harness.drag_at(from);
    harness.step();
    assert_eq!(harness.state().selected_slot(), Some((TrackId(2), 1)));
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Arrangement);
    // Bars 1 to 8 of Bass are empty; Root starts at bar 9, 8 points a beat.
    let root = harness.get_by_label("Clip Root on Bass at bar 9").rect();
    let to = egui::pos2(root.left() - 16.0 * 8.0, root.center().y);
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    let bass: Vec<(f64, f64)> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[1].clips.iter().map(|c| (c.start, c.length)).collect())
        .unwrap_or_default();
    assert!(bass.contains(&(16.0, 4.0)), "{bass:?}");
    assert!(matches!(harness.state().status(), Status::Done(text) if text.contains("Copied Walk to Bass")));
}

/// A press that began a time selection (a clip's body, by default) grabs no clip: held through
/// a Tab it switches the view and carries nothing, and nothing is copied on the release.
#[test]
fn a_time_selection_press_held_through_tab_carries_nothing() {
    let mut harness = arrangement_app();
    let clip = harness.get_by_label("Clip Fill on Drums at bar 29").rect();
    let from = egui::pos2(clip.left() + 20.0, clip.bottom() - 6.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Session);
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    assert_eq!(drums_slot(&harness, 4), None, "the time selection carried no clip");
    let starts: Vec<f64> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect())
        .unwrap_or_default();
    assert_eq!(starts, [0.0, 64.0, 112.0, 128.0], "the arrangement clip stays where it was");
}

/// Tab, the move over the slot and the let-go land in one frame: the record of the held press
/// lives through the frame of its own release, so the switch's first frame probes the drop and
/// the copy lands on it.
#[test]
fn an_arrangement_clip_pressed_tab_and_let_go_in_one_frame_drops_into_a_slot() {
    // The slot's place: the layout is the same with the Session shown by Tab as shown directly.
    let slot = window(demo_app()).get_by_label("Stop Drums (scene 5)").rect().center();
    let mut harness = arrangement_app();
    let from = harness.get_by_label("Clip Fill on Drums at bar 29").rect().center_top() + egui::vec2(0.0, 6.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    // Tab, the move and the release are processed in one frame. A plain `drop_at` would follow
    // the release with the pointer gone; the release alone is sent here.
    harness.key_press(Key::Tab);
    harness.hover_at(slot);
    harness.event(egui::Event::PointerButton {
        pos: slot,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();
    harness.run();
    assert_eq!(drums_slot(&harness, 4).as_deref(), Some("Fill"), "the copy lands on the switch's own frame");
    let starts: Vec<f64> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect())
        .unwrap_or_default();
    assert_eq!(starts, [0.0, 64.0, 112.0, 128.0], "the arrangement clip stays where it was");
}

/// An empty slot has no clip to carry: a press held on it through a Tab switches the view and
/// carries nothing, and the release over a lane leaves the lane as it was, with no error.
#[test]
fn pressing_an_empty_slot_held_through_tab_carries_nothing() {
    // Keys' first slot without its stop button: an empty slot nothing launches or stops, the
    // kind the has-clip check must not carry.
    let mut project = demo_project();
    project.launcher.columns[2].slots[0].has_stop = false;
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    let bass_before: Vec<(f64, f64)> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[1].clips.iter().map(|c| (c.start, c.length)).collect())
        .unwrap_or_default();
    let from = harness.get_by_label("Empty slot on Keys (scene 1)").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Arrangement);
    // Bars 1 to 8 of Bass are empty; Root starts at bar 9, 8 points a beat.
    let root = harness.get_by_label("Clip Root on Bass at bar 9").rect();
    let to = egui::pos2(root.left() - 16.0 * 8.0, root.center().y);
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    let bass: Vec<(f64, f64)> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[1].clips.iter().map(|c| (c.start, c.length)).collect())
        .unwrap_or_default();
    assert_eq!(bass, bass_before, "the empty slot carried no clip");
    assert!(!matches!(harness.state().status(), Status::Error(_)), "{:?}", harness.state().status());
}

/// A press that was let go and followed by a new press, with no frame of no button down
/// between, carries only what the new press holds: the old record dies at the new press
/// (CodeRabbit review).
#[test]
fn a_new_press_replaces_the_record_of_the_press_before_it() {
    let mut harness = arrangement_app();
    let from = harness.get_by_label("Clip Fill on Drums at bar 29").rect().center_top() + egui::vec2(0.0, 6.0);
    // Bars 1 to 8 of Bass are empty: a lane spot no clip's own widget could say anything of.
    let root = harness.get_by_label("Clip Root on Bass at bar 9").rect();
    let empty = egui::pos2(root.left() - 16.0 * 8.0, root.center().y);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    // The release and the new press land as one frame's events: no frame in between where no
    // button is down. The new press begins on the empty lane spot.
    harness.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.drag_at(empty);
    harness.step();
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Session);
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    assert_eq!(drums_slot(&harness, 4), None, "the new press carried nothing of the old one");
    let starts: Vec<f64> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect())
        .unwrap_or_default();
    assert_eq!(starts, [0.0, 64.0, 112.0, 128.0], "the arrangement clip stays where it was");
}

/// A slot's clip deleted while its press is held: the record has no clip to carry, the view
/// switch under it carries nothing, and the release over a lane leaves the project as it was,
/// with no error.
#[test]
fn a_slot_clip_deleted_while_its_press_is_held_carries_nothing() {
    let mut harness = window(demo_app());
    let bass_before: Vec<(f64, f64)> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[1].clips.iter().map(|c| (c.start, c.length)).collect())
        .unwrap_or_default();
    let from = harness.get_by_label("Select Walk on Bass (scene 2)").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    // Delete takes the selected slot's clip while the press is still held.
    harness.key_press(Key::Delete);
    harness.step();
    assert!(harness.query_by_label("Select Walk on Bass (scene 2)").is_none(), "the clip is gone from the slot");
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Arrangement);
    // Bars 1 to 8 of Bass are empty; Root starts at bar 9, 8 points a beat.
    let root = harness.get_by_label("Clip Root on Bass at bar 9").rect();
    let to = egui::pos2(root.left() - 16.0 * 8.0, root.center().y);
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    let bass: Vec<(f64, f64)> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[1].clips.iter().map(|c| (c.start, c.length)).collect())
        .unwrap_or_default();
    assert_eq!(bass, bass_before, "a record of a clip that is gone carries nothing");
    assert!(!matches!(harness.state().status(), Status::Error(_)), "{:?}", harness.state().status());
}

/// With the Erase tool, a press held on a clip grabs nothing: the tool acts on its click, so a
/// view switch under the press carries nothing, and nothing is copied on the release.
#[test]
fn an_erase_tool_press_held_through_tab_carries_nothing() {
    let mut harness = arrangement_app();
    let mut settings = suhina_ui::settings::Settings::default();
    settings.view.arrangement_toolbar = true;
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    // A click on a lane gives the view the focus; 4 chooses Erase.
    harness.get_by_label("Lane Drums").click();
    harness.run();
    harness.key_press(Key::Num4);
    harness.run();
    // High on Beat B's body: the whole clip is in view (the one at bar 29 sits at the window's
    // edge and vanishes under a settings repaint).
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    let from = egui::pos2(clip.left() + 20.0, clip.top() + 4.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Session);
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    assert_eq!(drums_slot(&harness, 4), None, "the Erase tool's press carried nothing");
    // The clip stayed, for the Erase tool acts on a click and the press was let go elsewhere.
    let starts: Vec<f64> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect())
        .unwrap_or_default();
    assert_eq!(starts, [0.0, 64.0, 112.0, 128.0]);
}

/// With Ctrl choosing time selection on a clip's body, the modifiers can arrive while a press
/// is held: the press becomes a time-selection's then, and the tab under it carries nothing.
#[test]
fn a_press_the_modifiers_turn_into_a_time_selection_carries_nothing() {
    let mut harness = arrangement_app();
    let mut settings = suhina_ui::settings::Settings::default();
    settings.view.time_select_ctrl = true;
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    // High on the clip's body, where a plain press would grab it. Beat B's whole body is in
    // view; the clip at bar 29 sits at the window's edge and vanishes under a settings repaint.
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    let from = egui::pos2(clip.left() + 20.0, clip.top() + 4.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    // Ctrl down with the button still held: the press is a time selection's now.
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.step();
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Session);
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    assert_eq!(drums_slot(&harness, 4), None, "the press now selects time, and carries nothing");
    let starts: Vec<f64> = harness
        .state()
        .session()
        .map(|s| s.project().arrangement.lanes[0].clips.iter().map(|c| c.start).collect())
        .unwrap_or_default();
    assert_eq!(starts, [0.0, 64.0, 112.0, 128.0], "the arrangement clip stays where it was");
}

/// A slot's clip deleted while its press is held: the press carries nothing, so holding it over
/// the Arrangement view's name does not switch the view (CodeRabbit review).
#[test]
fn a_slot_clip_deleted_while_its_press_is_held_does_not_switch_the_view_on_hover() {
    let mut harness = window(demo_app());
    let from = harness.get_by_label("Select Walk on Bass (scene 2)").rect().center();
    let switch = harness.get_by_label("Arrangement view").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.key_press(Key::Delete);
    harness.step();
    assert!(harness.query_by_label("Select Walk on Bass (scene 2)").is_none(), "the clip is gone from the slot");
    wait_over(&mut harness, switch);
    assert_eq!(harness.state().view(), View::Session, "a press with no clip switched the view");
    harness.drop_at(switch);
    harness.run();
}

/// An arrangement clip deleted while its press is held: the Tab under the press carries
/// nothing, and the release over a slot copies nothing and reports no error (CodeRabbit
/// review).
#[test]
fn an_arrangement_clip_deleted_while_its_press_is_held_carries_nothing() {
    let mut harness = arrangement_app();
    let from = harness.get_by_label("Clip Fill on Drums at bar 29").rect().center_top() + egui::vec2(0.0, 6.0);
    // A click selects the clip, so Delete takes it while the next press is held on it.
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.drop_at(from);
    harness.run();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.key_press(Key::Delete);
    harness.step();
    assert!(harness.query_by_label("Clip Fill on Drums at bar 29").is_none(), "the clip is gone");
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Session);
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    assert_eq!(drums_slot(&harness, 4), None, "a deleted clip carried nothing");
    assert!(
        !matches!(harness.state().status(), Status::Error(text) if text.contains("does not exist")),
        "{:?}",
        harness.state().status()
    );
}

/// An undo while a slot's clip is carried can take the clip out of its slot: the carry lets
/// go, and the release over a lane copies nothing and reports no error (CodeRabbit review).
#[test]
fn an_undo_during_a_carry_lets_it_go() {
    let mut harness = window(demo_app());
    let bass = |h: &Harness<'static, App>| -> Vec<(f64, f64)> {
        h.state()
            .session()
            .map(|s| s.project().arrangement.lanes[1].clips.iter().map(|c| (c.start, c.length)).collect())
            .unwrap_or_default()
    };
    let bass_before = bass(&harness);
    // Walk copied into Drums' fifth slot: an edit the undo takes back.
    let walk = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.hover_at(walk);
    harness.step();
    harness.drag_at(walk);
    harness.step();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    assert_eq!(drums_slot(&harness, 4).as_deref(), Some("Walk"));
    // The copy pressed and carried to the Arrangement view.
    let from = harness.get_by_label("Select Walk on Drums (scene 5)").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Arrangement);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.step();
    assert_eq!(drums_slot(&harness, 4), None, "the undo took the copy back");
    // Bars 1 to 8 of Bass are empty; Root starts at bar 9, 8 points a beat.
    let root = harness.get_by_label("Clip Root on Bass at bar 9").rect();
    let to = egui::pos2(root.left() - 16.0 * 8.0, root.center().y);
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    assert_eq!(bass(&harness), bass_before, "the carry let go at the undo");
    assert!(!matches!(harness.state().status(), Status::Error(_)), "{:?}", harness.state().status());
}

/// With Ctrl choosing time selection, a time selection painted from a clip stays one when Ctrl
/// is let go mid-drag: the Tab after it carries no clip (CodeRabbit review).
#[test]
fn letting_go_of_ctrl_during_a_time_selection_grabs_no_clip() {
    let mut harness = arrangement_app();
    let mut settings = suhina_ui::settings::Settings::default();
    settings.view.time_select_ctrl = true;
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    let from = egui::pos2(clip.left() + 20.0, clip.top() + 4.0);
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from + egui::vec2(40.0, 0.0));
    harness.step();
    assert!(harness.state().arrangement().time_selection().is_some(), "Ctrl and a drag select time");
    // Ctrl let go with the button still held, then Tab.
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.step();
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Session);
    let slot = harness.get_by_label("Stop Drums (scene 5)").rect().center();
    harness.hover_at(slot);
    harness.step();
    harness.drop_at(slot);
    harness.run();
    assert_eq!(drums_slot(&harness, 4), None, "the time selection carried no clip");
}

/// With Select launched clip off, a press held on a clip's launch mark and carried away by Tab
/// is never a click: the press itself takes the focus off the tracks, so Delete afterwards
/// does not remove the track selected before it (CodeRabbit review).
#[test]
fn a_carried_launch_mark_press_takes_the_focus_off_a_selected_track() {
    let mut harness = window(demo_app());
    let ctx = harness.ctx.clone();
    // The settings as they are, the browser closed: its search field would take the keys.
    let mut settings = harness.state().settings().clone();
    settings.select_on_launch = false;
    harness.state_mut().set_settings(&ctx, settings);
    let tracks = |h: &Harness<'static, App>| h.state().session().map(|s| s.project().tracks.len()).unwrap_or(0);
    let before = tracks(&harness);
    harness.get_by_label("Track Bass").click();
    harness.run();
    let from = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    // Tab before the drag is decided: the pointer never moves on the slot.
    harness.key_press(Key::Tab);
    harness.step();
    assert_eq!(harness.state().view(), View::Arrangement);
    // Carried back over the Launcher view's name and let go there: nothing is dropped, and no
    // click follows.
    let back = harness.get_by_label("Launcher view").rect().center();
    wait_over(&mut harness, back);
    assert_eq!(harness.state().view(), View::Session);
    harness.drop_at(back);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(tracks(&harness), before, "Delete after the carried press removed the track selected before it");
}

/// Needs an audio device, so it is ignored by default, like the preview test.
#[test]
#[ignore]
fn launching_a_clip_grays_the_arrangement_until_back_to_arrangement() {
    let mut session = Session::new(demo_project());
    let player = suhina_output::open_chosen(
        session.project(),
        session.audio(),
        &suhina_engine::DeviceAssets::new(),
        &suhina_session::OutputChoice::default(),
        None,
    )
    .unwrap()
    .player;
    session.attach_player(player);
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.run();
    // Launch a clip while the transport plays, on a fine grid so it fires at once.
    harness.state_mut().projects_mut().execute("transport.play", &json!({})).unwrap();
    harness.state_mut().projects_mut().execute("launcher.setQuantization", &json!({ "value": "1/32" })).unwrap();
    harness.state_mut().projects_mut().execute("clip.launch", &json!({ "track": 1, "scene": 0 })).unwrap();
    for _ in 0..30 {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    eprintln!(
        "LAUNCHER STATE: {:?}",
        harness.state_mut().projects_mut().execute("launcher.state", &json!({})).unwrap()
    );
    // The Arrangement view: the Drums lane dims and Back to arrangement shows in the ruler.
    harness.get_by_label("Arrangement view").click();
    harness.run_steps(5);
    assert!(
        harness.query_by_label("Back to arrangement").is_some(),
        "the button shows while a track plays launched clips"
    );
    // Clicking it returns every track to its arrangement clips: the launched clip stops at
    // the next boundary (a 32nd here) with its fade, so wait for it.
    harness.get_by_label("Back to arrangement").click();
    let mut back = true;
    for _ in 0..200 {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
        if harness.query_by_label("Back to arrangement").is_none() {
            back = false;
            break;
        }
    }
    assert!(!back, "the arrangement is back");
}

/// A block of slots selected with Shift and dragged by one of its clips moves as one: the clip
/// dragged lands where it is dropped and the others keep their places beside it, in one undo step
/// (#1317).
#[test]
fn a_selected_block_of_slots_dragged_by_one_clip_moves_as_one() {
    let content = |h: &Harness<'static, App>, track: u32, scene: usize| {
        h.state().session().and_then(|s| {
            let p = s.project();
            p.launcher
                .columns
                .iter()
                .find(|c| c.track == TrackId(track))
                .and_then(|c| c.slots.get(scene))
                .and_then(|s| s.clip.as_ref())
                .map(|c| c.content)
        })
    };
    let mut harness = window(demo_app());
    let (root, walk) = (content(&harness, 2, 0), content(&harness, 2, 1));
    // Bass' Root and Walk (scenes 1 and 2), dragged by Walk to Keys' empty scene 6.
    harness.get_by_label("Select Root on Bass (scene 1)").click();
    harness.run();
    harness.get_by_label("Select Walk on Bass (scene 2)").click_modifiers(Modifiers::SHIFT);
    harness.run();
    let from = harness.get_by_label("Select Walk on Bass (scene 2)").rect().center();
    let to = harness.get_by_label("Stop Keys (scene 6)").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    assert_eq!(
        (content(&harness, 3, 4), content(&harness, 3, 5)),
        (root, walk),
        "the block one track right, 4 scenes down"
    );
    assert_eq!((content(&harness, 2, 0), content(&harness, 2, 1)), (None, None), "Bass' slots emptied");
    assert!(
        matches!(harness.state().status(), Status::Done(text) if text == "Moved 2 clips"),
        "{:?}",
        harness.state().status()
    );
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!((content(&harness, 2, 0), content(&harness, 2, 1)), (root, walk), "one undo puts it back");
}

#[test]
fn a_slot_drag_to_another_slot_moves_it_ctrl_drags_copy_and_an_occupied_one_swaps() {
    let slots = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| {
                let p = s.project();
                let of = |track: u32, scene: usize| {
                    p.launcher
                        .columns
                        .iter()
                        .find(|c| c.track == TrackId(track))
                        .and_then(|c| c.slots.get(scene))
                        .and_then(|s| s.clip.as_ref())
                        .map(|c| c.content)
                };
                (of(2, 1), of(2, 3), of(1, 0))
            })
            .unwrap_or((None, None, None))
    };
    let mut harness = window(demo_app());
    // Walk (Bass, scene 2) dragged to Bass' empty scene 4: it moves, the source empties.
    let from = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    let to = harness.get_by_label("Stop Bass (scene 4)").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    let (first, target, _) = slots(&harness);
    assert!(first.is_none(), "the source slot emptied");
    assert!(target.is_some(), "the clip is in scene 4 now");
    // The grid rebuilt: the moved clip's slot shows it, the emptied one is a stop control.
    assert!(harness.query_by_label("Launch Walk on Bass (scene 4)").is_some(), "the grid shows the moved clip");
    assert!(harness.query_by_label("Stop Bass (scene 2)").is_some(), "the source's slot is empty again");
    assert!(
        matches!(harness.state().status(), Status::Done(text) if text.contains("Moved")),
        "{:?}",
        harness.state().status()
    );
    // One undo moves it back.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    let (first, target, walk) = slots(&harness);
    assert!(first.is_some() && target.is_none(), "the clip is back");
    let _ = walk;
    // Ctrl+drag copies: both slots hold a clip (the copies' contents are their own). The
    // modifier is held over the drop: its state is set in the input directly (kittest's own
    // key presses reset the modifiers right after), and egui's state keeps it until changed.
    let from = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    let to = harness.get_by_label("Stop Bass (scene 4)").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.input_mut().events.push(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.step();
    harness.drop_at(to);
    // The drop's frame runs with the modifier still held; the reset comes after it.
    harness.run();
    harness.input_mut().events.push(egui::Event::ModifiersChanged(Modifiers::default()));
    harness.run();
    let (_, target, _) = slots(&harness);
    assert!(target.is_some(), "the copy landed");
    assert!(harness.query_by_label("Launch Walk on Bass (scene 2)").is_some(), "the source kept its clip");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    // A drag onto an occupied slot swaps the two: Walk to Beat's slot, Beat to Walk's.
    let (walk_content, _, beat_content) = slots(&harness);
    let walk = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    let beat = harness.get_by_label("Launch Beat A on Drums (scene 1)").rect().center();
    harness.hover_at(walk);
    harness.step();
    harness.drag_at(walk);
    harness.step();
    harness.hover_at(beat);
    harness.step();
    harness.drop_at(beat);
    harness.run();
    let (bass, _, drums) = slots(&harness);
    assert!(
        matches!(harness.state().status(), Status::Done(text) if text.contains("Swapped")),
        "{:?}",
        harness.state().status()
    );
    assert_eq!((bass, drums), (beat_content, walk_content), "Beat A is in Walk's slot and Walk in Beat A's");
}

#[test]
fn a_slots_context_menu_renames_its_clip() {
    let mut harness = window(demo_app_with_name_field());
    // Walk's slot in Bass, scene 2: a right-click opens the menu with the clip's name field
    // (the menu stays open on a click inside: CloseOnClickOutside).
    harness.get_by_label("Launch Walk on Bass (scene 2)").click_secondary();
    harness.run();
    assert!(harness.query_by_label_contains("Rename clip Walk").is_some(), "the menu carries the clip's name field");
    harness.get_by_label("Rename clip Walk").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.get_by_label("Rename clip Walk").type_text("Walk the bass");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    // The slot's label carries the new name; one undo brings Walk back.
    assert!(harness.query_by_label("Launch Walk the bass on Bass (scene 2)").is_some(), "the slot shows the new name");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(harness.query_by_label("Launch Walk on Bass (scene 2)").is_some(), "the undo brings the name back");
}

#[test]
fn rename_in_a_slots_menu_edits_the_name_on_the_slot_and_ctrl_r_does_too() {
    let mut harness = window(demo_app());
    // By default the menu carries Rename, not a name field.
    harness.get_by_label("Launch Walk on Bass (scene 2)").click_secondary();
    harness.run();
    assert!(harness.query_by_label_contains("Rename clip Walk").is_none(), "no field in the menu by default");
    // The item's label carries its key too ("Rename" and Ctrl+R).
    harness.get_by_label_contains("Rename").click();
    harness.run();
    assert!(harness.query_by_label("Clip name").is_some(), "Rename puts a name field on the slot");
    assert!(harness.query_by_label("Cancel").is_none(), "no dialog: the field is all there is");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Clip name").is_none(), "Escape leaves the name as it was");
    assert!(harness.query_by_label("Launch Walk on Bass (scene 2)").is_some());
    // Ctrl+R on the selected slot does the same; Enter renames.
    harness.get_by_label("Launch Walk on Bass (scene 2)").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
    harness.run();
    assert!(harness.query_by_label("Clip name").is_some(), "Ctrl+R edits the selected clip's name");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.get_by_label("Clip name").type_text("Riff");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.query_by_label("Launch Riff on Bass (scene 2)").is_some(), "the selected slot's clip is renamed");
}

/// A slot's right-click menu deletes its clip, MIDI or audio, as the Delete key does, in one
/// undo step; an empty slot's Delete is grayed out (#842).
#[test]
fn a_slots_context_menu_deletes_its_clip() {
    // A MIDI clip: Walk, in Bass's second slot.
    let mut harness = window(demo_app());
    harness.get_by_label("Launch Walk on Bass (scene 2)").click_secondary();
    harness.run();
    harness.get_by_label_contains("Delete").click();
    harness.run();
    assert!(harness.query_by_label("Launch Walk on Bass (scene 2)").is_none(), "the clip is gone");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(harness.query_by_label("Launch Walk on Bass (scene 2)").is_some(), "one undo brings it back");

    // An empty slot: nothing to delete.
    harness.get_by_label("Stop Keys (scene 1)").click_secondary();
    harness.run();
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label_contains("Delete")).is_disabled());
    harness.key_press(Key::Escape);
    harness.run();

    // An audio clip: the Loop track's, put in its first slot.
    let (mut project, waveforms) = project_with_audio();
    let clip = project.arrangement.lanes.last().and_then(|l| l.clips.first()).cloned().unwrap();
    project.launcher.columns.push(suhina_engine::model::LauncherColumn {
        track: suhina_engine::model::TrackId(30),
        slots: vec![suhina_engine::model::Slot { clip: Some(clip), has_stop: true }],
    });
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    app.set_waveforms(waveforms);
    let mut harness = window(app);
    harness.get_by_label("Launch Loop on Loop (scene 1)").click_secondary();
    harness.run();
    harness.get_by_label_contains("Delete").click();
    harness.run();
    assert!(harness.query_by_label("Launch Loop on Loop (scene 1)").is_none(), "the audio clip is gone");
}

#[test]
fn moving_the_session_view_with_the_middle_button_scrolls_it() {
    // Enough tracks that the columns run past the window.
    let mut session = Session::new(demo_project());
    for _ in 0..20 {
        session.execute("track.add", &json!({ "kind": "midi" })).unwrap();
    }
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = window(app);
    let header = |h: &Harness<'static, App>| h.get_by_label("Track Bass").rect().center();
    let before = header(&harness);
    let from = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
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
        harness.hover_at(from + egui::vec2(-50.0 * step as f32, 0.0));
        harness.run();
    }
    let to = from + egui::vec2(-200.0, 0.0);
    harness.input_mut().events.push(button(to, false));
    harness.run();
    let after = header(&harness);
    assert!(after.x < before.x - 150.0, "{before:?} -> {after:?}");
}

/// Main can be selected (#687): a click on its header shows its devices in the detail area,
/// where a device added to it appears.
#[test]
fn clicking_main_selects_it_and_its_devices_show() {
    let mut session = Session::new(demo_project());
    session.execute("device.add", &json!({ "track": "main", "id": "utility" })).unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_all_by_label("Select Main").next().unwrap().click();
    harness.run();
    assert!(harness.query_all_by_label_contains("Utility").next().is_some());
}

/// A command from the CLI, MCP or a surface program moves the window: the track highlight and
/// the device picked in the chain follow, and the chain shows the selected track's devices
/// (#1679, `docs/spec/selection.md` › The window follows).
#[test]
fn a_command_set_selection_moves_the_window() {
    let mut app = demo_app();
    let bass = app.session().and_then(|s| s.project().tracks.iter().find(|t| t.name == "Bass").map(|t| t.id)).unwrap();
    app.run(&Action::new("device.add", json!({ "track": bass.0, "id": "utility" })));
    app.run(&Action::new("device.select", json!({ "track": bass.0, "device": 0 })));
    let mut harness = window(app);
    harness.run();
    assert_eq!(harness.state().selected_tracks(), [bass], "the track highlight follows");
    assert_eq!(
        harness.state().picked_device().map(|(track, at)| (track, at.value())),
        Some((bass, json!(0))),
        "the chain's device follows"
    );
    assert!(harness.query_all_by_label_contains("Utility").next().is_some(), "the chain shows it");
}

/// A click that selects a track sets the same selection a command would: the reading answers
/// with the track and its first device (#1679, `docs/spec/selection.md` › The window follows).
#[test]
fn a_header_click_sets_the_session_selection() {
    let mut app = demo_app();
    let bass = app.session().and_then(|s| s.project().tracks.iter().find(|t| t.name == "Bass").map(|t| t.id)).unwrap();
    app.run(&Action::new("device.add", json!({ "track": bass.0, "id": "utility" })));
    let mut harness = window(app);
    harness.get_by_label("Track Bass").click();
    harness.run();
    let session = harness.state().session().unwrap();
    assert_eq!(session.selected_track(), Some(bass));
    assert_eq!(session.selected_device_path(), Some(vec![0]), "the track's first device");
}

/// Ctrl-click adds a header to the selection and Shift-click takes the run between, as in the
/// Arrangement view; Ctrl+D copies the selected tracks as one block after the last and selects
/// the copies (#208, #919).
#[test]
fn ctrl_and_shift_clicks_select_several_headers_and_ctrl_d_copies_them_as_a_block() {
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(demo_project()), &[]);
    let mut harness = window(app);
    let names = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().tracks.iter().map(|t| t.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::D);
    harness.run();
    assert_eq!(names(&harness)[..5], ["Drums", "Bass", "Drums (2)", "Bass (2)", "Keys"]);
    // The copies are selected: Delete removes them.
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(names(&harness)[..3], ["Drums", "Bass", "Keys"]);
    // Shift-click: Drums to Keys, three tracks; Ctrl-click takes Bass out again.
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Keys").click_modifiers(Modifiers::SHIFT);
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(names(&harness)[..2], ["Bass", "Vox"]);
}

/// With Select launched clip off, a click on a clip's launch mark still takes the focus off the
/// tracks: Delete after it does not remove the track selected before the launch.
#[test]
fn a_launch_marks_click_takes_the_focus_off_a_selected_track() {
    let mut harness = window(demo_app());
    let ctx = harness.ctx.clone();
    let settings = suhina_ui::settings::Settings { select_on_launch: false, ..Default::default() };
    harness.state_mut().set_settings(&ctx, settings);
    let tracks = |h: &Harness<'static, App>| h.state().session().map(|s| s.project().tracks.len()).unwrap_or(0);
    let before = tracks(&harness);
    harness.get_by_label("Track Bass").click();
    harness.run();
    harness.get_by_label("Launch Walk on Bass (scene 2)").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(tracks(&harness), before, "Delete after the launch removed the track selected before it");
}

/// A theme that pads the track columns moves every column's slots and the scene buttons down
/// together, so a scene's row still lines up with its slots (#1336).
#[test]
fn padded_track_columns_keep_their_slots_in_line_with_the_scenes() {
    let plain = view().get_by_label("Launch Walk on Bass (scene 2)").rect();
    suhina_ui::kit::native_css::set_user_sheet(Some("track-column { padding: 10px 2px 4px; }".into()));
    let harness = view();
    let slot = harness.get_by_label("Launch Walk on Bass (scene 2)").rect();
    let scene = harness.query_all_by_label_contains("Launch scene 2").next().map(|n| n.rect());
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert_eq!(slot.top(), plain.top() + 10.0, "below the column's top padding");
    assert_eq!(scene.map(|r| r.top()), Some(slot.top()), "the scene's row lines up with its slots");
}

/// A track column stays while its rows scroll: scrolled up, the rows are cut at its padding box,
/// so they neither draw over its top border nor take the pointer there (#1336).
#[test]
fn scrolled_slots_stay_inside_a_track_column_s_border() {
    let mut session = Session::new(demo_project());
    for _ in 0..30 {
        session.execute("scene.insert", &json!({ "scene": 0 })).unwrap();
    }
    let tall = SessionHarness {
        grid: TrackGrid::build(session.project(), None),
        state: SessionViewState::default(),
        actions: Vec::new(),
    };
    suhina_ui::kit::native_css::set_user_sheet(Some(
        "track-column { border-width: 6px; border-color: #FF00FF; }".into(),
    ));
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(SIZE).build_ui_state(
        |ui, v: &mut SessionHarness| {
            let _frame = suhina_ui::kit::native_css::frame(ui);
            session_view::show(ui, &v.grid, &[], &mut v.state, &mut v.actions)
        },
        tall,
    );
    theme::install(&harness.ctx);
    harness.run();
    let slots = |h: &Harness<'static, SessionHarness>| {
        h.ctx
            .viewport(|v| v.prev_pass.widgets.layers().flat_map(|(_, rects)| rects.iter()).copied().collect::<Vec<_>>())
    };
    // The highest slot under the column's top border, unscrolled: the body's top is 6 above it.
    let label = harness.query_all_by_label_contains("(scene 1)").next().map(|n| n.rect()).expect("a slot of scene 1");
    let inside = label.top();
    harness.state_mut().state.scroll.y = 4.0;
    harness.run();
    let moved = slots(&harness)
        .into_iter()
        .find(|w| w.rect.x_range() == label.x_range() && (w.rect.bottom() - (label.bottom() - 4.0)).abs() < 0.5);
    suhina_ui::kit::native_css::set_user_sheet(None);
    let moved = moved.expect("the slot, scrolled 4 points up");
    assert!(moved.interact_rect.top() >= inside - 0.5, "it takes the pointer only below the border: {moved:?}");
    assert!(moved.interact_rect.height() > 0.0, "and still where it shows: {moved:?}");
}

/// A selected column whose state rule gives it a thicker top border than a plain column: its first
/// slot is as tall as the other columns' first slots, whole and clickable (#1336).
#[test]
fn a_selected_column_s_thicker_top_border_keeps_its_first_slot_whole() {
    let mut harness = view();
    let selected = harness.state().grid.columns[0].track;
    harness.state_mut().state.selected = Some(selected);
    suhina_ui::kit::native_css::set_user_sheet(Some(
        "track-column { border-width: 2px; border-color: #FF00FF; } \
         track-column[selected] { border-top-width: 8px; }"
            .into(),
    ));
    harness.run();
    harness.run();
    let widgets = harness
        .ctx
        .viewport(|v| v.prev_pass.widgets.layers().flat_map(|(_, rects)| rects.iter()).copied().collect::<Vec<_>>());
    // Scene 1's launch buttons, left to right: the selected column's, then the next column's.
    let mut buttons: Vec<egui::Rect> = harness.query_all_by_label_contains("(scene 1)").map(|n| n.rect()).collect();
    suhina_ui::kit::native_css::set_user_sheet(None);
    buttons.sort_by(|a, b| a.left().total_cmp(&b.left()));
    let (selected, other) = (buttons[0], buttons[2]);
    let pointer = |rect: egui::Rect| widgets.iter().find(|w| w.rect == rect).map(|w| w.interact_rect);
    assert_eq!(
        selected.height(),
        other.height(),
        "the selected column's first slot is cut: {selected:?} against {other:?}"
    );
    assert_eq!(pointer(selected).map(|r| r.height()), Some(other.height()), "and takes the pointer whole");
}

/// A launcher clip's menu carries the palette: a swatch gives the clip its color, one undo step,
/// and Track color hands it back to its track's.
#[test]
fn a_slots_menu_colors_its_clip_and_track_color_hands_it_back() {
    let mut harness = window(demo_app());
    let walk_color = |harness: &egui_kittest::Harness<'_, App>| {
        let project = harness.state().session().map(|s| s.project().clone()).unwrap();
        let column = project.launcher.columns.iter().find(|c| c.track == suhina_engine::model::TrackId(2)).unwrap();
        column.slots[1].clip.as_ref().unwrap().color
    };
    let first = suhina_session::colors::PALETTE[0];
    let label = format!("Color #{:02x}{:02x}{:02x}", first.0, first.1, first.2);
    harness.get_by_label("Launch Walk on Bass (scene 2)").click_secondary();
    harness.run();
    harness.get_by_label(&label).click();
    harness.run();
    assert_eq!(walk_color(&harness), Some(first), "the swatch colors the slot's clip");
    harness.get_by_label("Launch Walk on Bass (scene 2)").click_secondary();
    harness.run();
    harness.get_by_label("Track color").click();
    harness.run();
    assert_eq!(walk_color(&harness), None, "Track color hands it back");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(walk_color(&harness), Some(first), "one undo brings the swatch's color back");
}

/// A clip dragged over the slots is drawn as a shadow where it would land: a fill of its color,
/// faded, in the target slot (#1317).
#[test]
fn a_carried_clip_is_drawn_as_a_shadow_where_it_would_land() {
    use suhina_ui::interaction::drop::{DropProbe, DropTarget};
    let mut harness = view();
    let grid = &harness.state().grid;
    let (track, scene, label, color) = grid
        .columns
        .iter()
        .find_map(|column| {
            column.slots.iter().enumerate().find_map(|(scene, slot)| {
                (!matches!(slot.state, SlotState::Empty | SlotState::EmptyStop)).then(|| {
                    let name = if slot.name.is_empty() { "clip" } else { slot.name.as_str() };
                    let color = slot.color.unwrap_or(column.color);
                    (column.track, scene, format!("Select {name} on {} (scene {})", column.name, scene + 1), color)
                })
            })
        })
        .expect("the demo has a clip in a slot");
    let at = harness.get_by_label(&label).rect().center();
    let faded = egui::Color32::from_rgb(color.0, color.1, color.2).gamma_multiply(0.45);
    let shadows = |harness: &Harness<'static, SessionHarness>| {
        fn walk(shape: &egui::Shape, color: egui::Color32, found: &mut usize) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, color, found)),
                egui::Shape::Rect(rect) if rect.fill == color => *found += 1,
                _ => {}
            }
        }
        let mut found = 0;
        harness.output().shapes.iter().for_each(|shape| walk(&shape.shape, faded, &mut found));
        found
    };
    assert_eq!(shadows(&harness), 0, "no shadow before a drag");
    harness.state_mut().state.carried = Some((track, scene));
    harness.state_mut().state.drop = Some(DropProbe::for_clip(at));
    harness.run();
    assert_eq!(
        harness.state().state.drop.as_ref().and_then(|p| p.target.clone()),
        Some(DropTarget::Slot { track, scene }),
        "the slot under the pointer is the target"
    );
    assert_eq!(shadows(&harness), 1, "the carried clip's shadow in it");
}

/// The demo in the window with twenty more tracks, so the columns run past its right edge.
///
/// Its frames are short: a finger held still for 0.8 seconds opens a menu instead of dragging.
fn many_tracks() -> Harness<'static, App> {
    let mut session = Session::new(demo_project());
    for _ in 0..20 {
        assert!(session.execute("track.add", &json!({ "kind": "midi" })).is_ok());
    }
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    window_with_step(app, 1.0 / 60.0)
}

/// #1997: a touch screen has no wheel, so a finger's drag from an empty slot moves the view, where
/// the mouse's draws a rectangle over the slots.
#[test]
fn a_finger_dragged_from_an_empty_slot_moves_the_session_view() {
    let mut harness = many_tracks();
    let bass = |h: &Harness<'static, App>| h.get_by_label("Track Bass").rect().center();
    let before = bass(&harness);
    let from = empty_slot(&harness);
    let drag = |harness: &mut Harness<'static, App>, finger: bool| {
        if finger {
            touch(harness, egui::TouchPhase::Start, from);
        }
        harness.drag_at(from);
        harness.step();
        for step in 1..=4 {
            let at = from + egui::vec2(-50.0 * step as f32, 0.0);
            if finger {
                touch(harness, egui::TouchPhase::Move, at);
            }
            harness.hover_at(at);
            harness.step();
        }
        if finger {
            touch(harness, egui::TouchPhase::End, from + egui::vec2(-200.0, 0.0));
        }
        harness.drop_at(from + egui::vec2(-200.0, 0.0));
        harness.run();
    };
    drag(&mut harness, false);
    assert_eq!(bass(&harness), before, "the mouse's drag leaves the view");
    drag(&mut harness, true);
    let after = bass(&harness);
    assert!(after.x < before.x - 100.0, "the view follows the finger: {before:?} -> {after:?}");
    harness.hover_at(from);
    harness.run();
    assert_eq!(bass(&harness), after, "and stays once the finger is lifted");
}

/// #1317: the mouse's drag from an empty slot selects the rectangle of slots it crosses.
#[test]
fn a_mouse_dragged_from_an_empty_slot_selects_a_rectangle_of_slots() {
    let mut harness = view();
    let from = harness.get_by_label("Stop Keys (scene 1)").rect().center();
    let to = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from.lerp(to, 0.5));
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.step();
    harness.drop_at(to);
    harness.run();
    let mut picked = harness.state().state.selected_slots.clone();
    picked.sort_unstable();
    let (bass, keys) = (TrackId(2), TrackId(3));
    assert_eq!(picked, [(bass, 0), (bass, 1), (keys, 0), (keys, 1)]);
}

/// An empty slot's stop button stops the track as the mouse presses it, but a finger may be there
/// to move the view: it stops the track with a tap and not with a drag (#1997).
#[test]
fn a_finger_stops_a_track_with_a_tap_and_not_with_a_drag() {
    let mut harness = view();
    let at = harness.get_by_label("Stop Keys (scene 1)").rect().center();
    let event = |phase, pos| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(1),
        phase,
        pos,
        force: None,
    };
    let mut stroke = |by: egui::Vec2| {
        harness.state_mut().actions.clear();
        harness.event(event(egui::TouchPhase::Start, at));
        harness.drag_at(at);
        if by != egui::Vec2::ZERO {
            harness.event(event(egui::TouchPhase::Move, at + by));
            harness.hover_at(at + by);
        }
        harness.event(event(egui::TouchPhase::End, at + by));
        harness.drop_at(at + by);
        harness.run();
        harness.state().actions.clone()
    };
    assert_eq!(stroke(egui::vec2(0.0, 60.0)), []);
    assert_eq!(stroke(egui::Vec2::ZERO), [Action::new("clip.launch", json!({ "track": 3, "scene": 0 }))]);
}

/// The middle of an empty slot right of the clips of the demo.
fn empty_slot(harness: &Harness<'static, App>) -> egui::Pos2 {
    let scene = harness.get_by_label("Launch Walk on Bass (scene 2)").rect().center();
    egui::pos2(900.0, scene.y)
}

fn touch(harness: &mut Harness<'static, App>, phase: egui::TouchPhase, pos: egui::Pos2) {
    harness.event(egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(1),
        phase,
        pos,
        force: None,
    });
}

/// #1997: the tracks out of view are reached with the scroll bar along the slots' bottom.
#[test]
fn the_session_view_has_a_scroll_bar_along_its_tracks() {
    let mut harness = many_tracks();
    let before = harness.get_by_label("Track Bass").rect().center();
    let bar = harness
        .query_all_by_role(egui::accesskit::Role::ScrollBar)
        .map(|bar| bar.rect())
        .find(|bar| bar.width() > bar.height())
        .unwrap();
    let from = egui::pos2(bar.left() + 10.0, bar.center().y);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + egui::vec2(100.0, 0.0));
    harness.run();
    harness.drop_at(from + egui::vec2(100.0, 0.0));
    harness.run();
    let after = harness.query_by_label("Track Bass").map(|header| header.rect().center());
    assert!(after.is_none_or(|after| after.x < before.x - 100.0), "{before:?} -> {after:?}");
}

/// #1998: the arrow keys move the highlight in a routing menu and Enter takes the entry, in the
/// whole window, where the shortcuts have the keys otherwise.
#[test]
fn the_arrow_keys_and_enter_choose_in_a_routing_menu() {
    let mut harness = window(demo_app());
    harness.get_by_label("Show the mixer's I/O").click();
    harness.run();
    harness.get_by_label("Select Walk on Bass (scene 2)").click();
    harness.run();
    let slot = harness.state().selected_slot();
    assert!(slot.is_some());
    let output = |h: &Harness<'static, App>| h.state().session().unwrap().project().tracks[0].midi_output.clone();
    let before = output(&harness);
    harness.get_by_label("Drums MIDI to: No output").click();
    harness.run();
    // No output, then the first of the other tracks.
    for _ in 0..2 {
        harness.key_press(Key::ArrowDown);
        harness.run();
    }
    assert_eq!(harness.state().selected_slot(), slot, "the selection behind the menu stays");
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.query_by_label("Drums MIDI to: No output").is_none(), "Enter took the highlighted track");
    assert_ne!(output(&harness), before);
    harness.key_press(Key::ArrowDown);
    harness.run();
    assert_ne!(harness.state().selected_slot(), slot, "with the menu closed the arrows are the selection's again");
}

/// #1998: with a menu open the arrow keys are the menu's; the slot selected behind it stays.
#[test]
fn the_arrow_keys_leave_the_selection_alone_while_a_menu_is_open() {
    let mut app = demo_app();
    // A mixer tall enough for the strips' outputs.
    let mut settings = app.settings().clone();
    settings.view.mixer_height = 430;
    app.set_settings(&egui::Context::default(), settings);
    let mut harness = window(app);
    harness.get_by_label("Select Walk on Bass (scene 2)").click();
    harness.run();
    let selected = |h: &Harness<'static, App>| h.state().selected_slot();
    let slot = selected(&harness);
    assert!(slot.is_some());
    harness.get_by_label_contains("Bass strip output:").click();
    harness.run();
    harness.key_press(Key::ArrowDown);
    harness.run();
    assert_eq!(selected(&harness), slot, "the menu is open");
    harness.key_press(Key::Escape);
    harness.run();
    harness.key_press(Key::ArrowDown);
    harness.run();
    assert_ne!(selected(&harness), slot, "the menu is closed");
}
