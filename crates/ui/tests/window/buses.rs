// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Buses in both views: adding one, routing tracks into it, the output lists, the first send into
//! an empty one, and hiding their rows (`docs/spec/buses.md`).

use super::*;
use egui_kittest::kittest::NodeT;

#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn track(harness: &Harness<'static, App>, name: &str) -> suhina_engine::model::Track {
    harness.state().session().unwrap().project().tracks.iter().find(|t| t.name == name).unwrap().clone()
}

/// The name of the track that `name` plays into, "Main" for the main channel.
#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn plays_into(harness: &Harness<'static, App>, name: &str) -> String {
    let project = harness.state().session().unwrap().project();
    let output = project.channel(track(harness, name).channel.unwrap()).unwrap().output;
    project.tracks.iter().find(|t| t.channel == output).map_or("Main".into(), |t| t.name.clone())
}

/// Runs `id` as an agent would, and draws the result.
#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn run(harness: &mut Harness<'static, App>, id: &str, params: serde_json::Value) {
    harness.state_mut().projects_mut().execute(id, &params).unwrap();
    harness.state_mut().note_outside_change();
    harness.run();
}

/// The Launcher view with strips tall enough to show their output lists.
fn launcher_with_outputs() -> Harness<'static, App> {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.mixer_height = 320;
    app.set_settings(&egui::Context::default(), settings);
    window(app)
}

#[test]
fn insert_bus_adds_an_empty_bus_that_is_selected() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Bass").click_secondary();
    harness.run();
    harness.get_by_label("Insert bus").click();
    harness.run();
    let bus = track(&harness, "Bus");
    assert!(bus.bus);
    assert_eq!(harness.state().selected_tracks(), [bus.id]);
    assert_eq!(plays_into(&harness, "Bus"), "Main");
    assert_eq!(plays_into(&harness, "Bass"), "Main", "an empty bus routes nothing");
}

#[test]
fn route_to_new_bus_takes_every_selected_track_in_one_undo_step() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::SHIFT);
    harness.run();
    harness.get_by_label("Track Bass").click_secondary();
    harness.run();
    harness.get_by_label("Route to new bus").click();
    harness.run();
    assert_eq!([plays_into(&harness, "Drums"), plays_into(&harness, "Bass")], ["Bus", "Bus"]);
    assert_eq!(plays_into(&harness, "Keys"), "Main");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!([plays_into(&harness, "Drums"), plays_into(&harness, "Bass")], ["Main", "Main"]);
    assert!(harness.query_by_label("Track Bus").is_none());
}

#[test]
fn a_bus_menu_groups_it_and_routes_it_to_a_new_bus() {
    let mut harness = arrangement_app();
    run(&mut harness, "bus.add", json!({}));
    harness.get_by_label("Track Bus").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Put in a folder").is_some());
    assert!(harness.query_by_label("Route to new bus").is_some());
    assert!(harness.query_by_label("Duplicate").is_some());
    harness.get_by_label("Group").click();
    harness.run();
    assert_eq!(plays_into(&harness, "Bus"), "Group");
}

#[test]
fn an_output_that_would_loop_is_grayed_in_the_list() {
    let mut harness = launcher_with_outputs();
    run(&mut harness, "bus.add", json!({ "name": "One" }));
    run(&mut harness, "bus.add", json!({ "name": "Two", "tracks": ["One"] }));
    harness.get_by_label_contains("Two strip output: Main").click();
    harness.run();
    assert!(harness.query_by_label("Buses").is_some(), "the buses have a heading");
    harness
        .query_all_by_label("One")
        .find(|node| node.accesskit_node().is_disabled())
        .expect("One plays into Two, so Two cannot play into it")
        .click();
    harness.run();
    assert_eq!(plays_into(&harness, "Two"), "Main");
}

#[test]
fn a_pick_in_the_output_list_routes_the_selected_tracks() {
    let mut harness = launcher_with_outputs();
    run(&mut harness, "bus.add", json!({ "name": "Shared" }));
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::SHIFT);
    harness.run();
    harness.get_by_label_contains("Bass strip output: Main").click();
    harness.run();
    // The menu's row, the only one of the name that is a choice, not a track.
    harness.query_all_by_label("Shared").last().unwrap().click();
    harness.run();
    assert_eq!([plays_into(&harness, "Drums"), plays_into(&harness, "Bass")], ["Shared", "Shared"]);
}

#[test]
fn a_new_bus_is_sent_to_by_no_track_and_has_no_slots() {
    let mut harness = window(demo_app());
    run(&mut harness, "bus.add", json!({}));
    let grid = TrackGrid::build(harness.state().session().unwrap().project(), None);
    let column = |name: &str| grid.columns.iter().find(|c| c.name == name).unwrap();
    let sends = |name: &str| column(name).sends.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    assert_eq!(sends("Drums"), ["A Reverb"], "the one send the track was given");
    assert!(sends("Bus").is_empty());
    assert!(column("Bus").slots.is_empty());
    let order: Vec<&str> = grid.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(order, ["Drums", "Bass", "Keys", "Vox", "Bus", "A Reverb", "B Delay"]);
    assert!(harness.query_by_label("Stop Bus").is_none(), "nothing to stop on a bus");
    assert!(harness.query_by_label("Turn Bus off").is_some(), "its strip has the mixer's controls");
    run(&mut harness, "track.addSend", json!({ "track": "Drums", "return": "Bus" }));
    let grid = TrackGrid::build(harness.state().session().unwrap().project(), None);
    let drums = grid.columns.iter().find(|c| c.name == "Drums").unwrap();
    assert_eq!(drums.sends.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Bus", "A Reverb"]);
}

#[test]
fn hide_buses_takes_their_rows_out_of_the_arrangement_and_show_brings_them_back() {
    let mut harness = arrangement_app();
    assert!(harness.query_by_label("Hide buses").is_none(), "no bus, no button");
    run(&mut harness, "bus.add", json!({}));
    assert!(harness.query_by_label("Track Bus").is_some());
    harness.get_by_label("Hide buses").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Track Bus").is_none());
    assert!(harness.query_by_label("Track Vox").is_some(), "the other tracks stay");
    assert!(harness.state().settings().view.buses_hidden, "kept as a setting");
    harness.get_by_label("Show buses").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Track Bus").is_some());
}
