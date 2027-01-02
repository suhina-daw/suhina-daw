// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Automation lanes in the Arrangement view (#420), driven like a user would: points added,
//! moved and deleted with the pointer and the keyboard become `automation.*` commands that
//! change the project through the session, with undo.

#![allow(clippy::expect_used)] // test helpers outside #[test] functions

use egui::{Key, Modifiers, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use suhina_engine::model::automation::{self, Curve};
use suhina_engine::model::{
    AutomationLane, AutomationPoint, ChannelRole, Device, DeviceKind, DeviceParam, Extensions, Project, TrackId,
};
use suhina_session::Session;
use suhina_ui::demo::demo_project;
use suhina_ui::{App, kit::theme};

/// The window the tests draw in, in points.
const SIZE: (f32, f32) = (1280.0, 800.0);

/// `project` open in the app, in the Arrangement view, with the browser closed, and a click
/// anywhere on a lane adding a point (Settings › Arrangement › Automation), which these tests
/// place points with.
fn arrangement(project: Project) -> Harness<'static, App> {
    let mut harness = arrangement_sized(project, SIZE);
    click_anywhere(&mut harness, true);
    harness
}

/// Turns Settings › Arrangement › Automation › Click anywhere adds on or off.
fn click_anywhere(harness: &mut Harness<'static, App>, on: bool) {
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.view.automation_click_anywhere = on;
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
}

/// [`arrangement`] in a window of `size`.
fn arrangement_sized(project: Project, size: (f32, f32)) -> Harness<'static, App> {
    session_sized(Session::new(project), size)
}

/// [`arrangement_sized`], for `session` as it is (with a player, say).
fn session_sized(session: Session, size: (f32, f32)) -> Harness<'static, App> {
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    // These tests place points on a bar grid: set once the project is open, as a project shown for
    // the first time starts on Settings' default grid.
    app.set_arrangement_grid(suhina_ui::arrangement::arrangement_view::PianoGrid::from_value("1 bar"));
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(size)
        .with_step_dt(0.05)
        .with_max_steps(20)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness
}

/// The demo project in the Arrangement view with the Drums track's lanes shown.
fn with_lanes() -> Harness<'static, App> {
    let mut harness = arrangement(demo_project());
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    harness
}

/// [`with_lanes`], with the top lane showing the pan when the lanes open (Settings ›
/// Arrangement › Automation › Top lane shows).
fn with_pan_on_top() -> Harness<'static, App> {
    let mut harness = arrangement(demo_project());
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.view.automation_top_lane = suhina_ui::arrangement::automation_lanes::TopLane::Pan;
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    harness
}

/// The points of the Drums track's volume lane, and whether it plays.
fn volume(harness: &Harness<'static, App>) -> (Vec<AutomationPoint>, bool) {
    let Some(session) = harness.state().session() else { return (Vec::new(), true) };
    let project = session.project();
    let channel = project.tracks.iter().find(|t| t.name == "Drums").and_then(|t| t.channel);
    let lane = project.channels.iter().find(|c| Some(c.id) == channel).and_then(|c| c.lane("volume"));
    lane.map_or((Vec::new(), true), |l| (l.points.to_vec(), l.enabled))
}

/// The points of the Drums track's pan lane.
fn pan(harness: &Harness<'static, App>) -> (Vec<AutomationPoint>, bool) {
    let Some(session) = harness.state().session() else { return (Vec::new(), true) };
    let project = session.project();
    let channel = project.tracks.iter().find(|t| t.name == "Drums").and_then(|t| t.channel);
    let lane = project.channels.iter().find(|c| Some(c.id) == channel).and_then(|c| c.lane("pan"));
    lane.map_or((Vec::new(), true), |l| (l.points.to_vec(), l.enabled))
}

/// A press and release of the left button at `pos`.
fn click_at(harness: &mut Harness<'static, App>, pos: Pos2) {
    harness.hover_at(pos);
    harness.run();
    harness.drag_at(pos);
    harness.run();
    harness.drop_at(pos);
    harness.run();
}

/// A drag with the left button from `from` by `by`, through its middle.
fn drag(harness: &mut Harness<'static, App>, from: Pos2, by: egui::Vec2) {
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

/// Where the volume lane is on screen.
fn lane(harness: &Harness<'static, App>) -> egui::Rect {
    harness.get_by_label("Volume automation on Drums").rect()
}

/// A click on the volume lane `x` points from its left, half-way up.
fn add_point(harness: &mut Harness<'static, App>, x: f32) {
    let rect = lane(harness);
    click_at(harness, Pos2::new(rect.left() + x, rect.center().y));
}

/// The envelope button in a track header shows its lanes under it and hides them again.
#[test]
fn the_envelope_button_shows_and_hides_a_tracks_lanes() {
    let mut harness = arrangement(demo_project());
    assert!(harness.query_by_label("Volume automation on Drums").is_none());
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    assert!(harness.query_by_label("Volume automation on Drums").is_some());
    // The next track moved down to make room.
    harness.get_by_label("Hide automation of Drums").click();
    harness.run();
    assert!(harness.query_by_label("Volume automation on Drums").is_none());
}

/// The key that shows every track's lanes shows Main's too, and hides them with the rest (#1798).
#[test]
fn the_automation_key_shows_and_hides_mains_lanes_with_the_tracks() {
    let mut harness = arrangement(demo_project());
    let press = |harness: &mut Harness<'static, App>| {
        harness.key_press(Key::A);
        harness.run();
    };
    press(&mut harness);
    assert!(harness.query_by_label("Hide automation of Main").is_some(), "Main's lanes open");
    assert!(harness.query_by_label("Hide automation of Drums").is_some(), "and a track's");
    press(&mut harness);
    assert!(harness.query_by_label("Show automation of Main").is_some(), "Main's lanes close");
    assert!(harness.query_by_label("Show automation of Drums").is_some(), "and a track's");
    // Main's opened by hand: the key opens the tracks' and leaves Main's open, then closes all.
    harness.get_by_label("Show automation of Main").click();
    harness.run();
    press(&mut harness);
    assert!(harness.query_by_label("Hide automation of Main").is_some(), "Main's lanes stay open");
    assert!(harness.query_by_label("Hide automation of Drums").is_some(), "a track's open");
    press(&mut harness);
    assert!(harness.query_by_label("Show automation of Main").is_some(), "all close");
}

/// Main's volume lane in a tall window, with points at beats 4, 12 and 24, the middle one lower, and
/// the tracks' lanes open too, so the next A closes them all.
fn with_mains_volume_drawn() -> Harness<'static, App> {
    let mut project = suhina_session::blank_project();
    let main = project.channel_of_track_mut(TrackId::MAIN).expect("Main's channel");
    let mut volume = AutomationLane::new("volume");
    for (beat, value) in [(4.0, 0.0), (12.0, -20.0), (24.0, 0.0)] {
        volume.insert(AutomationPoint::new(beat, value));
    }
    main.automation.push(volume);
    let mut harness = arrangement_sized(project, (1280.0, 1000.0));
    harness.key_press(Key::A);
    harness.run();
    harness
}

/// The beats of the volume points on `track`.
fn volume_beats(harness: &Harness<'static, App>, track: TrackId) -> Vec<f64> {
    let project = harness.state().session().expect("a session").project();
    let lane = project.channel_of_track(track).and_then(|c| c.lane("volume"));
    lane.map_or_else(Vec::new, |l| l.points.iter().map(|p| p.beat).collect())
}

/// A range painted on a lane goes with it when the lane closes: Delete then leaves the envelope
/// that is not on screen alone (#1798). While the lane shows, Delete edits the range.
#[test]
fn delete_leaves_a_painted_range_alone_once_its_lane_is_closed() {
    for hidden in [false, true] {
        let mut harness = with_mains_volume_drawn();
        assert_eq!(volume_beats(&harness, TrackId::MAIN), [4.0, 12.0, 24.0]);
        let rect = harness.get_by_label("Volume automation on Main").rect();
        let beat = harness.state().arrangement().beat_width;
        let from = Pos2::new(rect.left() + 8.0 * beat, rect.top() + rect.height() * 0.45);
        drag(&mut harness, from, vec2(12.0 * beat, 0.0));
        assert!(harness.state().arrangement().automation.range.is_some(), "a range is painted");
        if hidden {
            harness.key_press(Key::A);
            harness.run();
            assert!(harness.query_by_label("Volume automation on Main").is_none(), "Main's lane is closed");
        }
        harness.key_press(Key::Delete);
        harness.run();
        let left = volume_beats(&harness, TrackId::MAIN);
        if hidden {
            assert_eq!(left, [4.0, 12.0, 24.0], "nothing changes out of sight");
        } else {
            assert!(!left.contains(&12.0), "the range on screen is deleted: {left:?}");
        }
    }
}

/// The lane a paste goes to is let go of with its lanes too, and another track's stays (#1798).
#[test]
fn closing_a_tracks_lanes_lets_go_of_what_the_edit_keys_act_on_there() {
    let mut harness = with_mains_volume_drawn();
    let rect = harness.get_by_label("Volume automation on Main").rect();
    let beat = harness.state().arrangement().beat_width;
    let from = Pos2::new(rect.left() + 8.0 * beat, rect.top() + rect.height() * 0.45);
    drag(&mut harness, from, vec2(12.0 * beat, 0.0));
    harness.get_by_label("Hide automation of 1 MIDI").click();
    harness.run();
    let lanes = &harness.state().arrangement().automation;
    assert!(lanes.range.is_some() && lanes.takes_point_keys("paste"), "another track's lanes closed");
    harness.get_by_label("Hide automation of Main").click();
    harness.run();
    let lanes = &harness.state().arrangement().automation;
    assert!(lanes.range.is_none() && !lanes.takes_point_keys("paste"), "Main's lanes closed");
}

/// In a short view the returns' lanes and Main's have areas of their own: none lies over another,
/// the wheel brings a return's lane that has no room into view, and a click edits the lane it is
/// on (#1798).
#[test]
fn in_a_short_view_no_returns_lane_lies_over_mains() {
    let mut harness = arrangement_sized(suhina_session::blank_project(), (1280.0, 600.0));
    click_anywhere(&mut harness, true);
    harness.key_press(Key::A);
    harness.run();
    let area = |h: &Harness<'static, App>, name: &str| {
        h.query_by_label(&format!("Volume automation on {name}")).map(|lane| lane.rect())
    };
    let apart = |h: &Harness<'static, App>| {
        let main = area(h, "Main").expect("Main's lane shows");
        for name in ["A FX", "B FX"] {
            let shared = area(h, name).map_or(0.0, |r| r.intersect(main).height().max(0.0));
            assert_eq!(shared, 0.0, "{name}'s lane lies over Main's");
        }
        main
    };
    let main = apart(&harness);
    let returns = harness.get_by_label("Track A FX").rect();
    harness.hover_at(returns.center());
    harness.run();
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -500.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    assert_eq!(apart(&harness), main, "Main stays where it is");
    let b = area(&harness, "B FX").expect("the wheel brings B FX's lane into view");
    assert!(b.height() > 20.0, "with room to edit it: {b:?}");
    let tracks: Vec<TrackId> = {
        let project = harness.state().session().expect("a session").project();
        project.tracks.iter().filter(|t| t.name == "B FX").map(|t| t.id).collect()
    };
    click_at(&mut harness, Pos2::new(b.left() + 200.0, b.center().y));
    assert_eq!((volume_beats(&harness, tracks[0]).len(), volume_beats(&harness, TrackId::MAIN).len()), (1, 0));
    click_at(&mut harness, Pos2::new(main.left() + 200.0, main.center().y));
    assert_eq!((volume_beats(&harness, tracks[0]).len(), volume_beats(&harness, TrackId::MAIN).len()), (1, 1));
}

/// A click on a lane adds a point on the grid at the pointer's height, and undo removes it.
#[test]
fn a_click_on_a_lane_adds_a_point_on_the_grid_and_undo_removes_it() {
    let mut harness = with_lanes();
    // 8 points a beat by default, where the grid is a bar: 100 points in is beat 12.5, bar 4.
    add_point(&mut harness, 100.0);
    let (points, enabled) = volume(&harness);
    assert_eq!(points.len(), 1, "{points:?}");
    assert_eq!(points[0].beat, 12.0);
    assert!(enabled);
    // Half-way up the lane is below 0 dB (0 dB sits at 85 %).
    assert!(points[0].value > 0.0 && points[0].value < 1.0, "{}", points[0].value);
    assert!(harness.query_by_label("Volume point 1 on Drums").is_some());

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(volume(&harness).0.is_empty());
}

/// A click with Alt (Option on macOS) adds a point where the pointer is, off the grid.
#[test]
fn alt_adds_a_point_off_the_grid() {
    let mut harness = with_lanes();
    let rect = lane(&harness);
    let pos = Pos2::new(rect.left() + 100.0, rect.center().y);
    harness.hover_at(pos);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    harness.drag_at(pos);
    harness.run();
    harness.drop_at(pos);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    let (points, _) = volume(&harness);
    assert_eq!(points.len(), 1, "{points:?}");
    assert!((points[0].beat - 12.5).abs() < 0.2, "{}", points[0].beat);
}

/// Dragging a point moves it on the grid and up, in one undo step.
#[test]
fn dragging_a_point_moves_it_on_the_grid_in_one_undo_step() {
    let mut harness = with_lanes();
    add_point(&mut harness, 100.0);
    let before = volume(&harness).0;
    let point = harness.get_by_label("Volume point 1 on Drums").rect().center();
    // Two bars later (64 points) and up.
    drag(&mut harness, point, vec2(64.0, -10.0));
    let (points, _) = volume(&harness);
    assert_eq!(points.len(), 1);
    assert_eq!(points[0].beat, 20.0);
    assert!(points[0].value > before[0].value, "{points:?} {before:?}");

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(volume(&harness).0, before);
}

/// Escape mid-drag lets go of an automation point: it stays where it was, and the rest of the
/// press moves nothing (#1158).
#[test]
fn escape_cancels_a_point_drag() {
    let mut harness = with_lanes();
    add_point(&mut harness, 100.0);
    let before = volume(&harness).0;
    let point = harness.get_by_label("Volume point 1 on Drums").rect().center();
    harness.hover_at(point);
    harness.run();
    harness.drag_at(point);
    harness.run();
    harness.hover_at(point + vec2(32.0, -5.0));
    harness.run();
    assert!(harness.state().arrangement().gesture_under_way(), "the point is held");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().arrangement().gesture_under_way(), "Escape let go of it");
    harness.hover_at(point + vec2(64.0, -10.0));
    harness.run();
    harness.drop_at(point + vec2(64.0, -10.0));
    harness.run();
    assert_eq!(volume(&harness).0, before, "the point did not move");
}

/// A press on the line adds its point at once; Escape during the drag that follows leaves the
/// point where the press put it (#1158).
#[test]
fn escape_during_a_drag_from_the_line_keeps_the_point_where_it_was_made() {
    let mut harness = with_lanes();
    let rect = lane(&harness);
    click_at(&mut harness, Pos2::new(rect.left() + 100.0, rect.bottom() - 10.0));
    click_at(&mut harness, Pos2::new(rect.left() + 300.0, rect.top() + 20.0));
    let a = harness.get_by_label("Volume point 1 on Drums").rect().center();
    let b = harness.get_by_label("Volume point 2 on Drums").rect().center();
    let on = a.lerp(b, 0.25);
    harness.hover_at(on);
    harness.run();
    harness.drag_at(on);
    harness.run();
    harness.hover_at(on + vec2(0.0, 6.0));
    harness.run();
    let made = volume(&harness).0;
    assert_eq!(made.len(), 3, "the press made a point: {made:?}");
    harness.key_press(Key::Escape);
    harness.run();
    harness.hover_at(on + vec2(0.0, 12.0));
    harness.run();
    harness.drop_at(on + vec2(0.0, 12.0));
    harness.run();
    assert_eq!(volume(&harness).0, made, "the made point stays where the press put it");
}

/// A press on the line adds its point; Escape before the button comes up, with no drag, adds
/// no second point when it does (#1158).
#[test]
fn escape_then_a_release_on_the_line_adds_no_second_point() {
    let mut harness = with_lanes();
    let rect = lane(&harness);
    click_at(&mut harness, Pos2::new(rect.left() + 100.0, rect.bottom() - 10.0));
    click_at(&mut harness, Pos2::new(rect.left() + 300.0, rect.top() + 20.0));
    let a = harness.get_by_label("Volume point 1 on Drums").rect().center();
    let b = harness.get_by_label("Volume point 2 on Drums").rect().center();
    let on = a.lerp(b, 0.25);
    harness.hover_at(on);
    harness.run();
    harness.drag_at(on);
    harness.run();
    let made = volume(&harness).0;
    assert_eq!(made.len(), 3, "the press made a point: {made:?}");
    harness.key_press(Key::Escape);
    harness.run();
    harness.drop_at(on);
    harness.run();
    assert_eq!(volume(&harness).0, made, "the release added nothing");
}

/// A selected point goes with Delete, another with a double-click, and the lane stays shown.
#[test]
fn a_double_click_or_delete_removes_points() {
    let mut harness = with_lanes();
    add_point(&mut harness, 100.0);
    add_point(&mut harness, 200.0);
    assert_eq!(volume(&harness).0.len(), 2);

    // A click selects a point and Delete removes it.
    let point = harness.get_by_label("Volume point 2 on Drums").rect().center();
    click_at(&mut harness, point);
    harness.key_press(Key::Delete);
    harness.run();
    let (points, _) = volume(&harness);
    assert_eq!(points.iter().map(|p| p.beat).collect::<Vec<_>>(), [12.0]);

    // A double-click removes the last, and the lane goes with it.
    let at = harness.get_by_label("Volume point 1 on Drums").rect().center();
    harness.hover_at(at);
    harness.run();
    for _ in 0..2 {
        harness.hover_at(at);
        harness.drag_at(at);
        harness.drop_at(at);
        harness.step();
    }
    harness.run();
    assert!(volume(&harness).0.is_empty());
    // The lane stays shown, ready for a new point.
    assert!(harness.query_by_label("Volume automation on Drums").is_some());
}

/// Points selected with a box or Shift-click move together and are deleted in one step.
#[test]
fn selected_points_move_and_delete_together() {
    let mut harness = with_lanes();
    for x in [100.0, 200.0, 300.0] {
        add_point(&mut harness, x);
    }
    // A box around the first two selects them.
    let rect = lane(&harness);
    drag(&mut harness, Pos2::new(rect.left() + 60.0, rect.top() + 2.0), vec2(180.0, rect.height() - 4.0));
    let first = harness.get_by_label("Volume point 1 on Drums").rect().center();
    drag(&mut harness, first, vec2(32.0, 0.0));
    let beats: Vec<f64> = volume(&harness).0.iter().map(|p| p.beat).collect();
    assert_eq!(beats, [16.0, 28.0, 36.0]);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    let beats: Vec<f64> = volume(&harness).0.iter().map(|p| p.beat).collect();
    assert_eq!(beats, [12.0, 24.0, 36.0]);

    // Shift-click adds a point to the selection; Delete removes both in one step.
    let one = harness.get_by_label("Volume point 1 on Drums").rect().center();
    let three = harness.get_by_label("Volume point 3 on Drums").rect().center();
    click_at(&mut harness, one);
    harness.event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
    click_at(&mut harness, three);
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.key_press(Key::Delete);
    harness.run();
    let beats: Vec<f64> = volume(&harness).0.iter().map(|p| p.beat).collect();
    assert_eq!(beats, [24.0]);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(volume(&harness).0.len(), 3);
}

/// A lane a manual change turned off turns on again from its header's toggle.
#[test]
fn a_lane_turned_off_by_a_manual_change_turns_on_again_from_its_header() {
    let mut project = demo_project();
    let channel = project.tracks.iter().find(|t| t.name == "Drums").and_then(|t| t.channel);
    if let Some(channel) = project.channels.iter_mut().find(|c| Some(c.id) == channel) {
        let mut lane = suhina_engine::model::AutomationLane::new("volume");
        lane.insert(AutomationPoint::new(0.0, 0.5));
        lane.insert(AutomationPoint::new(8.0, 1.0));
        lane.enabled = false;
        channel.automation.push(lane);
    }
    let mut harness = arrangement(project);
    // The lane with points is the one shown first.
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    assert!(!volume(&harness).1);
    harness.get_by_label("Turn on again Volume automation on Drums").click();
    harness.run();
    assert!(volume(&harness).1);
    assert!(harness.query_by_label("Turn off Volume automation on Drums").is_some());
}

/// The top lane's **+** mounts its parameter (the volume) under it and leaves the top lane
/// empty, not showing the pan; its **×** clears it (#1322).
#[test]
fn a_lane_shows_another_parameter_and_more_lanes_are_added() {
    let mut harness = with_lanes();
    harness.get_by_label("Mount Volume lane on Drums").click();
    harness.run();
    assert!(harness.query_by_label("Choose a parameter on Drums").is_some(), "the top lane is empty");
    assert!(harness.query_by_label("Pan automation on Drums").is_none());
    assert!(harness.query_by_label("Volume automation on Drums").is_some(), "the volume is mounted");

    let mut harness = with_pan_on_top();
    assert!(harness.query_by_label("Pan automation on Drums").is_some(), "the setting's parameter");
    harness.get_by_label("Clear the top lane on Drums").click();
    harness.run();
    assert!(harness.query_by_label("Pan automation on Drums").is_none());
    assert!(harness.query_by_label("Choose a parameter on Drums").is_some());
}

/// Dragging the line between two points up bends the first point's curve, in one undo step.
#[test]
fn dragging_a_segment_up_bends_its_curve() {
    // The pan's lane: its values are spread evenly up the lane.
    let mut harness = with_pan_on_top();
    let rect = harness.get_by_label("Pan automation on Drums").rect();
    click_at(&mut harness, Pos2::new(rect.left() + 100.0, rect.bottom() - 8.0));
    click_at(&mut harness, Pos2::new(rect.left() + 228.0, rect.top() + 8.0));
    let (points, _) = pan(&harness);
    assert_eq!(points.len(), 2);
    assert!(points[1].value > points[0].value);
    // The middle of the straight line between them, dragged up: a rising segment moves fast first.
    let a = harness.get_by_label("Pan point 1 on Drums").rect().center();
    let b = harness.get_by_label("Pan point 2 on Drums").rect().center();
    let middle = Pos2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    drag(&mut harness, middle, vec2(0.0, -20.0));
    let (points, _) = pan(&harness);
    assert!(points[0].curve.shape(0.5) > 0.55, "{points:?}");
    assert!(points[1].curve.is_straight());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(pan(&harness).0[0].curve.is_straight());
}

/// The demo project with a rising pan segment on Drums whose curve is a split's half outside the
/// unit square, and the Drums lanes shown; with where the segment's line is half-way along.
fn with_a_split_half() -> (Harness<'static, App>, Curve, Pos2) {
    let outside =
        Curve { x1: 1.195_800_352_596_018_6, y1: 0.0, x2: 0.246_692_986_530_421_18, y2: 0.828_981_542_001_562_4 };
    let mut project = demo_project();
    let drums = project.tracks.iter().find(|t| t.name == "Drums").and_then(|t| t.channel);
    let channel = project.channels.iter_mut().find(|c| Some(c.id) == drums).expect("the Drums channel");
    let mut pan = AutomationLane::new("pan");
    pan.insert(AutomationPoint { beat: 0.0, value: -1.0, curve: outside });
    pan.insert(AutomationPoint::new(16.0, 1.0));
    channel.automation.push(pan);
    let mut harness = arrangement(project);
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    let rect = harness.get_by_label("Pan automation on Drums").rect();
    let a = harness.get_by_label("Pan point 1 on Drums").rect().center();
    let b = harness.get_by_label("Pan point 2 on Drums").rect().center();
    let x = (a.x + b.x) / 2.0;
    let y = envelope_y_at(&harness, rect, x).expect("the envelope is drawn");
    (harness, outside, Pos2::new(x, y))
}

/// A drag of a split half's line shorter than one step still holds its control points in the
/// unit square, each coordinate on its own, and moves nothing else, as measured.
#[test]
fn a_drag_under_a_step_holds_a_split_half_in_the_square() {
    let (mut harness, outside, middle) = with_a_split_half();
    assert_eq!(pan(&harness).0[0].curve, outside);
    // Sideways only: the drag starts but moves no step.
    drag(&mut harness, middle, vec2(12.0, 0.0));
    let held = pan(&harness).0[0].curve;
    let want = outside.boxed();
    assert!(held.to_array().iter().zip(want.to_array()).all(|(a, b)| (a - b).abs() < 1e-9), "{held:?}");
    assert_eq!(held.x1, 1.0);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(pan(&harness).0[0].curve, outside, "undo brings the split half back");
}

/// A longer drag holds the curve first, then moves it along the paths from the held curve.
#[test]
fn a_drag_of_a_split_half_moves_from_the_held_curve() {
    let (mut harness, outside, middle) = with_a_split_half();
    drag(&mut harness, middle, vec2(0.0, -20.0));
    let got = pan(&harness).0[0].curve;
    let paths = automation::CurveDrag::new(&outside);
    let steps = (-40..=-1)
        .find(|&n| paths.dragged(n).to_array().iter().zip(got.to_array()).all(|(a, b)| (a - b).abs() < 1e-12));
    assert!(steps.is_some(), "{got:?} is not the held curve dragged up");
    assert!(got.to_array().iter().all(|v| (0.0..=1.0).contains(v)));
}

/// The height of the envelope line painted last frame at `x`, from the longest line inside `lane`.
fn envelope_y_at(harness: &Harness<'static, App>, lane: egui::Rect, x: f32) -> Option<f32> {
    fn walk(shape: &egui::Shape, out: &mut Vec<Vec<Pos2>>) {
        match shape {
            egui::Shape::Vec(inner) => inner.iter().for_each(|s| walk(s, out)),
            egui::Shape::Path(path) => out.push(path.points.clone()),
            _ => {}
        }
    }
    let mut lines = Vec::new();
    for clipped in &harness.output().shapes {
        if clipped.clip_rect.intersects(lane) {
            walk(&clipped.shape, &mut lines);
        }
    }
    let inside = |line: &Vec<Pos2>| line.iter().all(|p| lane.expand(1.0).contains(*p));
    let line = lines.into_iter().filter(inside).max_by_key(Vec::len)?;
    line.iter().min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs())).map(|p| p.y)
}

/// The frame the mouse is let go in already draws the new bend: the lane no longer goes back to
/// the segment's old shape for a frame until the command has run.
#[test]
fn a_bent_segment_keeps_its_new_shape_when_the_mouse_is_let_go() {
    let mut harness = with_pan_on_top();
    let rect = harness.get_by_label("Pan automation on Drums").rect();
    click_at(&mut harness, Pos2::new(rect.left() + 100.0, rect.bottom() - 8.0));
    click_at(&mut harness, Pos2::new(rect.left() + 228.0, rect.top() + 8.0));
    let a = harness.get_by_label("Pan point 1 on Drums").rect().center();
    let b = harness.get_by_label("Pan point 2 on Drums").rect().center();
    let middle = Pos2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    let straight = envelope_y_at(&harness, rect, middle.x).expect("the envelope is drawn");
    // Drag the middle up, as `drag` does, but look at the frame the button is let go in.
    let by = vec2(0.0, -60.0);
    harness.hover_at(middle);
    harness.run();
    harness.drag_at(middle);
    harness.run();
    harness.hover_at(middle + by * 0.5);
    harness.run();
    harness.hover_at(middle + by);
    harness.run();
    let dragging = envelope_y_at(&harness, rect, middle.x).expect("the envelope is drawn");
    assert!(dragging < straight - 3.0, "bent while dragging: {dragging} against {straight}");
    // The release alone, so this step is the one frame it is handled in (`drop_at` queues more
    // events, and the frame of the last one would be the one looked at).
    harness.event(egui::Event::PointerButton {
        pos: middle + by,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.step();
    let released = envelope_y_at(&harness, rect, middle.x).expect("the envelope is drawn");
    assert!((released - dragging).abs() < 0.5, "on release: {released}, while dragging: {dragging}");
    harness.run();
    let after = envelope_y_at(&harness, rect, middle.x).expect("the envelope is drawn");
    assert!((after - dragging).abs() < 0.5, "after: {after}, while dragging: {dragging}");
    assert!(pan(&harness).0[0].curve.shape(0.5) > 0.55);
}

/// The demo project with the FM synth, which has over a hundred parameters, on the Drums
/// channel and its lanes shown; the volume lane's parameter menu is open.
fn with_the_menu_open() -> (Harness<'static, App>, String) {
    let info = suhina_device_registry::info("fm-synth").expect("the FM synth is built in");
    let last = info.params.last().expect("the FM synth has parameters").name.to_string();
    (menu_with(&[("fm-synth", "FM Synth")]), last)
}

/// The demo project with built-in `devices` (id and name) on the Drums channel and its lanes
/// shown; the volume lane's parameter menu is open.
fn menu_with(devices: &[(&str, &str)]) -> Harness<'static, App> {
    menu_in(devices, SIZE)
}

/// [`menu_with`] in a window of `size`.
fn menu_in(devices: &[(&str, &str)], size: (f32, f32)) -> Harness<'static, App> {
    menu_on(devices, size, 0, true)
}

/// [`menu_in`], on the demo's track `track` (counting from 0) rather than the Drums, and with
/// the detail area under the arrangement shown or not (`detail`).
fn menu_on(devices: &[(&str, &str)], size: (f32, f32), track: usize, detail: bool) -> Harness<'static, App> {
    let mut project = demo_project();
    let name = project.tracks[track].name.clone();
    let channel = project.tracks[track].channel;
    let channel = project.channels.iter_mut().find(|c| Some(c.id) == channel).expect("the track has a channel");
    for (id, device) in devices {
        let info = suhina_device_registry::info(id).expect("a built-in device");
        let params = info.params.iter().map(|p| DeviceParam::new(&*p.id, p.default)).collect();
        channel.devices.push(Device {
            instrument: false,
            inputs: Vec::new(),
            id: Default::default(),
            name: (*device).into(),
            kind: DeviceKind::Builtin((*id).into()),
            enabled: true,
            state: None,
            params,
            hidden_params: Vec::new(),
            knob_params: Vec::new(),
            automation: Vec::new(),
            clip_host: false,
            extensions: Extensions::default(),
        });
    }
    let mut harness = arrangement_sized(project, size);
    if !detail {
        harness.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
        harness.run();
    }
    harness.get_by_label(&format!("Show automation of {name}")).click();
    harness.run();
    harness.get_by_label(&format!("Parameter of Volume lane on {name}")).click();
    harness.run();
    harness
}

/// A long list scrolls inside the window and opens on the lane's own parameter.
#[test]
fn the_parameter_menu_of_a_device_with_many_parameters_scrolls_to_the_current_one() {
    let (harness, _) = with_the_menu_open();
    let search = harness.get_by_label("Search parameters").rect();
    assert!(search.bottom() < SIZE.1, "{search:?}");
    // The list is longer than the window and the rows below it are clipped, not pushed out of
    // the window; the lane's own parameter, the volume, is scrolled into view.
    let on_screen = harness.get_all_by_label("Volume").filter(|n| n.rect().bottom() < SIZE.1).count();
    assert!(on_screen >= 1);
}

/// A search finds the last parameter of a long device, and choosing it shows it in the lane.
#[test]
fn searching_the_parameter_menu_reaches_the_last_parameter_of_a_long_device() {
    let (mut harness, last) = with_the_menu_open();
    harness.get_by_label("Search parameters").type_text(&last);
    harness.run();
    let label = format!("FM Synth: {last}");
    harness.get_by_label(&label).click();
    harness.run();
    assert!(harness.query_by_label(&format!("{label} automation on Drums")).is_some());
    assert!(harness.query_by_label("Volume automation on Drums").is_none(), "the lane showed another parameter");
}

/// Enter takes the first match as listed: a device's parameters without a group come first.
#[test]
fn enter_takes_the_first_match() {
    let (mut harness, _) = with_the_menu_open();
    // The first listed: the device's parameters without a group (its volume) come before its
    // groups, though the operators come first in the device's own order.
    harness.get_by_label("Search parameters").type_text("fm synth");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.query_by_label("FM Synth: Volume automation on Drums").is_some());
}

/// Enter takes the first match inside a group that a search by its name finds.
#[test]
fn enter_takes_the_first_match_inside_a_group() {
    let (mut harness, _) = with_the_menu_open();
    // A group's name finds its parameters.
    harness.get_by_label("Search parameters").type_text("lfo");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.query_by_label("FM Synth: LFO Speed automation on Drums").is_some());
}

/// A search that matches nothing says so.
#[test]
fn a_search_with_no_match_says_so() {
    let (mut harness, _) = with_the_menu_open();
    harness.get_by_label("Search parameters").type_text("no such parameter");
    harness.run();
    assert!(harness.query_by_label("No parameter matches").is_some());
}

/// A device's grouped parameters sit under closed group headings.
#[test]
fn the_parameter_menu_gathers_a_devices_parameters_into_closed_groups() {
    let (harness, _) = with_the_menu_open();
    // Each operator is a group heading; its parameters stay hidden until it opens.
    assert!(harness.query_by_label("Op 3").is_some());
    assert!(harness.query_by_label("LFO").is_some());
    assert!(harness.query_by_label("FM Synth: Op 3 Rate 1").is_none());
    // A parameter without a group is listed under the device's name.
    assert!(harness.query_by_label("FM Synth: Volume").is_some());
}

/// A search opens only the groups with matches, and a row there chooses its parameter.
#[test]
fn a_search_opens_the_groups_it_finds_and_shows_names_under_their_group() {
    let (mut harness, _) = with_the_menu_open();
    harness.get_by_label("Search parameters").type_text("op 3 coarse");
    harness.run();
    assert!(harness.query_by_label("Op 3").is_some());
    assert!(harness.query_by_label("Op 1").is_none(), "a group without a match is left out");
    // The row reads "Coarse" under the "Op 3" heading; its accessible label is the whole name.
    assert!(harness.query_by_label("FM Synth: Op 3 Fine").is_none());
    harness.get_by_label("FM Synth: Op 3 Coarse").click();
    harness.run();
    assert!(harness.query_by_label("FM Synth: Op 3 Coarse automation on Drums").is_some());
}

/// The menu keeps its own width rather than filling the window.
#[test]
fn the_parameter_menu_stays_narrow() {
    let (harness, _) = with_the_menu_open();
    let search = harness.get_by_label("Search parameters").rect();
    assert!(search.width() <= 260.0, "{search:?}");
    assert!(harness.get_by_label("Op 3").rect().width() <= 260.0);
}

/// A click in the search field leaves the menu open.
#[test]
fn clicking_the_search_field_keeps_the_menu_open() {
    let (mut harness, _) = with_the_menu_open();
    harness.get_by_label("Search parameters").click();
    harness.run();
    assert!(harness.query_by_label("Search parameters").is_some());
    assert!(harness.query_by_label("Op 3").is_some());
}

/// A group heading opens and closes with a click while the menu stays open; choosing a
/// parameter closes it.
#[test]
fn a_click_on_a_group_heading_opens_and_closes_it_and_keeps_the_menu_open() {
    let (mut harness, _) = with_the_menu_open();
    harness.get_by_label("Op 3").click();
    harness.run();
    assert!(harness.query_by_label("Search parameters").is_some(), "the menu closed");
    assert!(harness.query_by_label("FM Synth: Op 3 Rate 1").is_some());
    harness.get_by_label("Op 3").click();
    harness.run();
    assert!(harness.query_by_label("Search parameters").is_some(), "the menu closed");
    assert!(harness.query_by_label("FM Synth: Op 3 Rate 1").is_none());
    // Choosing a parameter still closes it.
    harness.get_by_label("FM Synth: Volume").click();
    harness.run();
    assert!(harness.query_by_label("Search parameters").is_none());
    assert!(harness.query_by_label("FM Synth: Volume automation on Drums").is_some());
}

/// A click outside the menu closes it.
#[test]
fn a_click_outside_closes_the_parameter_menu() {
    let (mut harness, _) = with_the_menu_open();
    // The status bar, far from the menu.
    click_at(&mut harness, Pos2::new(5.0, SIZE.1 - 5.0));
    assert!(harness.query_by_label("Search parameters").is_none());
}

/// Several devices each fold under their name, and a device closed and opened again keeps its
/// groups as they were.
#[test]
fn with_several_devices_each_folds_under_its_name() {
    let mut harness = menu_with(&[("fm-synth", "FM Synth"), ("utility", "Utility")]);
    // The lane shows the volume, so both devices start closed.
    assert!(harness.query_by_label("FM Synth").is_some());
    assert!(harness.query_by_label("Op 3").is_none());
    assert!(harness.query_by_label("Utility: Gain").is_none());
    harness.get_by_label("Utility").click();
    harness.run();
    assert!(harness.query_by_label("Utility: Gain").is_some());
    // Closed again, so what follows fits in the list without scrolling.
    harness.get_by_label("Utility").click();
    harness.run();
    assert!(harness.query_by_label("Utility: Gain").is_none());
    // A device closed and opened again keeps its open groups.
    harness.get_by_label("FM Synth").click();
    harness.run();
    harness.get_by_label("Op 3").click();
    harness.run();
    harness.get_by_label("FM Synth").click();
    harness.run();
    assert!(harness.query_by_label("FM Synth: Op 3 Rate 1").is_none());
    harness.get_by_label("FM Synth").click();
    harness.run();
    assert!(harness.query_by_label("FM Synth: Op 3 Rate 1").is_some());
    assert!(harness.query_by_label("Search parameters").is_some(), "the menu closed");
}

/// The menu opens on the device and group of the lane's parameter, and a search opens the
/// devices closed around it.
#[test]
fn the_menu_opens_the_device_and_group_of_the_lanes_parameter_and_a_search_opens_the_rest() {
    let mut harness = menu_with(&[("fm-synth", "FM Synth"), ("utility", "Utility")]);
    harness.get_by_label("Search parameters").type_text("op 3 coarse");
    harness.run();
    harness.get_by_label("FM Synth: Op 3 Coarse").click();
    harness.run();
    harness.get_by_label("Parameter of FM Synth: Op 3 Coarse lane on Drums").click();
    harness.run();
    // Its device and group are open, the other device closed, and the search is empty again.
    assert!(harness.query_by_label("FM Synth: Op 3 Coarse").is_some());
    assert!(harness.query_by_label("FM Synth: Op 1 Rate 1").is_none());
    assert!(harness.query_by_label("Utility: Gain").is_none());
    harness.get_by_label("Search parameters").type_text("gain");
    harness.run();
    assert!(harness.query_by_label("Utility: Gain").is_some());
}

/// A lane switched to another parameter and back opens its menu afresh: no search left over,
/// and only the lane's own device and group open.
#[test]
fn a_lane_switched_back_opens_its_menu_afresh() {
    let mut harness = menu_with(&[("fm-synth", "FM Synth"), ("utility", "Utility")]);
    harness.get_by_label("Search parameters").type_text("op 3 coarse");
    harness.run();
    harness.get_by_label("FM Synth: Op 3 Coarse").click();
    harness.run();
    harness.get_by_label("Parameter of FM Synth: Op 3 Coarse lane on Drums").click();
    harness.run();
    // The list opens on the coarse tuning, the mixer's volume scrolled out of view above it.
    harness.get_by_label("Search parameters").type_text("volume");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    harness.get_by_label("Parameter of Volume lane on Drums").click();
    harness.run();
    // Left over, the search the volume lane chose with would show the coarse tuning again.
    assert!(harness.query_by_label("FM Synth: Op 3 Coarse").is_none());
    assert!(harness.query_by_label("Op 3").is_none(), "the FM synth was left open");
    assert!(harness.query_by_label("Utility").is_some());
}

/// As headings open, the menu grows in place under its dropdown and stays inside the window.
#[test]
fn the_parameter_menu_stays_where_it_opened_as_it_grows() {
    // A window short enough that the opened list is taller than the room under the dropdown.
    let size = (1280.0, 500.0);
    let mut harness = menu_in(&[("fm-synth", "FM Synth"), ("utility", "Utility"), ("reverb", "Reverb")], size);
    let search = harness.get_by_label("Search parameters").rect();
    let menu = |harness: &Harness<'static, App>| {
        let layer = harness.ctx.layer_id_at(search.center());
        layer.and_then(|l| harness.ctx.memory(|m| m.area_rect(l.id))).expect("the menu is open")
    };
    let dropdown = harness.get_by_label("Parameter of Volume lane on Drums").rect();
    assert!(menu(&harness).top() >= dropdown.bottom() - 1.0, "the menu opens under the dropdown");
    // Each opened from the last up, so the next heading stays in view.
    for heading in ["Reverb", "Utility", "FM Synth"] {
        harness.get_by_label(heading).click();
        harness.run();
        assert_eq!(harness.get_by_label("Search parameters").rect(), search, "the menu moved after {heading} opened");
        let menu = menu(&harness);
        assert!(menu.bottom() <= size.1, "the menu runs past the window: {menu:?}");
    }
}

/// Over its dropdown, the menu stays open and against the dropdown in every frame as the
/// device of the lane's parameter closes.
#[test]
fn over_the_dropdown_the_menu_stays_open_and_in_place_as_the_lanes_device_closes() {
    // A window so short, without the detail area, that the Keys lane's menu opens over its
    // dropdown.
    let mut harness = menu_on(&[("fm-synth", "FM Synth"), ("utility", "Utility")], (1280.0, 480.0), 2, false);
    harness.get_by_label("Search parameters").type_text("utility gain");
    harness.run();
    harness.get_by_label("Utility: Gain").click();
    harness.run();
    let dropdown = "Parameter of Utility: Gain lane on Keys";
    harness.get_by_label(dropdown).click();
    harness.run();
    let top = harness.get_by_label(dropdown).rect().top();
    let menu = |harness: &Harness<'static, App>| {
        let search = harness.get_by_label("Search parameters").rect().center();
        let layer = harness.ctx.layer_id_at(search);
        layer.and_then(|l| harness.ctx.memory(|m| m.area_rect(l.id))).expect("the menu is open")
    };
    assert!((menu(&harness).bottom() - top).abs() <= 1.0, "the menu opens over the dropdown");
    assert!(harness.query_by_label("Utility: Gain").is_some());
    let heading = harness.get_by_label("Utility").rect();
    assert!(menu(&harness).contains_rect(heading), "the device's heading is in view");

    // Closing the device of the lane's parameter shrinks the menu from under the click: it
    // stays open, and each frame shows it against the dropdown, not first in the old place.
    harness.get_by_label("Utility").click();
    for _ in 0..4 {
        harness.step();
        assert!(harness.query_by_label("Search parameters").is_some(), "the menu closed");
        assert!((menu(&harness).bottom() - top).abs() <= 1.0, "the menu was drawn away from the dropdown");
    }
    assert!(harness.query_by_label("Utility: Gain").is_none());
    // The lane still shows its parameter.
    assert!(harness.query_by_label(dropdown).is_some());
}

/// The demo project with the FM synth and the utility on the Drums channel, its volume and the
/// utility's gain automated, and its lanes shown: those two mounted, as they have points, under
/// the top lane, which is empty, the volume being mounted (#1322).
fn with_automation() -> Harness<'static, App> {
    with_automation_of(&[])
}

/// [`with_automation`], with the FM synth's parameters `fm` (by id) automated as well.
fn with_automation_of(fm: &[&str]) -> Harness<'static, App> {
    let mut project = demo_project();
    let channel = project.tracks.iter().find(|t| t.name == "Drums").and_then(|t| t.channel);
    let channel = project.channel_mut(channel.expect("Drums has a channel"));
    let channel = channel.expect("the Drums channel");
    let points = |id: &str, values: [f64; 2]| {
        let mut lane = suhina_engine::model::AutomationLane::new(id);
        lane.insert(AutomationPoint::new(0.0, values[0]));
        lane.insert(AutomationPoint::new(8.0, values[1]));
        lane
    };
    channel.automation.push(points("volume", [0.5, 1.0]));
    for (id, name) in [("fm-synth", "FM Synth"), ("utility", "Utility")] {
        let info = suhina_device_registry::info(id).expect("a built-in device");
        let params = info.params.iter().map(|p| DeviceParam::new(&*p.id, p.default)).collect();
        let automation = match id {
            "utility" => vec![points("gain", [-6.0, 0.0])],
            _ => fm.iter().map(|p| points(p, [0.0, 1.0])).collect(),
        };
        channel.devices.push(Device {
            instrument: false,
            inputs: Vec::new(),
            id: Default::default(),
            name: name.into(),
            kind: DeviceKind::Builtin(id.into()),
            enabled: true,
            state: None,
            params,
            hidden_params: Vec::new(),
            knob_params: Vec::new(),
            automation,
            clip_host: false,
            extensions: Extensions::default(),
        });
    }
    let mut harness = arrangement(project);
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    harness
}

/// Every automated parameter of the track is listed again at the top under "Automated", a
/// device's with its device's name, while its device stays closed.
#[test]
fn the_parameter_menu_lists_the_automated_parameters_first() {
    let mut harness = with_automation();
    harness.get_by_label("Choose a parameter on Drums").click();
    harness.run();
    let heading = harness.get_by_label("Automated").rect();
    let volume = harness.get_by_label("Volume (automated)").rect();
    let gain = harness.get_by_label("Utility: Gain (automated)").rect();
    let pan = harness.get_by_label("Pan").rect();
    assert!(heading.bottom() <= volume.top() && volume.bottom() <= gain.top(), "{heading:?} {volume:?} {gain:?}");
    assert!(gain.bottom() <= pan.top(), "the section comes before the mixer's parameters");
    // The FM synth has no points, and the utility stays closed: its gain is not listed twice.
    assert!(harness.query_by_label("FM Synth: Volume (automated)").is_none());
    assert!(harness.query_by_label("Utility: Gain").is_none());
    assert!(harness.query_by_label("Utility").is_some());
}

/// A search narrows the "Automated" section like the rest, and leaves it out when none of its
/// parameters match.
#[test]
fn a_search_narrows_the_automated_parameters() {
    let mut harness = with_automation();
    harness.get_by_label("Choose a parameter on Drums").click();
    harness.run();
    harness.get_by_label("Search parameters").type_text("gain");
    harness.run();
    assert!(harness.query_by_label("Utility: Gain (automated)").is_some());
    assert!(harness.query_by_label("Volume (automated)").is_none());
    // Its place in its device is listed as well.
    assert!(harness.query_by_label("Utility: Gain").is_some());
    harness.get_by_label("Search parameters").type_text(" coarse");
    harness.run();
    assert!(harness.query_by_label("Automated").is_none());
}

/// Choosing a parameter in the "Automated" section shows it in the lane.
#[test]
fn choosing_an_automated_parameter_at_the_top_switches_the_lane() {
    let mut harness = with_automation();
    // The gain's own lane is unmounted, so the top lane may show it.
    harness.get_by_label("Hide Utility: Gain lane on Drums").click();
    harness.run();
    harness.get_by_label("Choose a parameter on Drums").click();
    harness.run();
    harness.get_by_label("Utility: Gain (automated)").click();
    harness.run();
    assert!(harness.query_by_label("Search parameters").is_none(), "the menu stayed open");
    assert!(harness.query_by_label("Utility: Gain automation on Drums").is_some());
    assert!(harness.query_by_label("Choose a parameter on Drums").is_none(), "the top lane shows the gain");
}

/// The open parameter menu's own area.
fn menu_area(harness: &Harness<'static, App>) -> egui::Rect {
    let search = harness.get_by_label("Search parameters").rect().center();
    let layer = harness.ctx.layer_id_at(search);
    layer.and_then(|l| harness.ctx.memory(|m| m.area_rect(l.id))).expect("the menu is open")
}

/// Whether the row labelled `label` is in the open menu's list, not scrolled out of it.
fn in_view(harness: &Harness<'static, App>, label: &str) -> bool {
    let list_top = harness.get_by_label("Search parameters").rect().bottom();
    let row = harness.get_by_label(label).rect();
    row.top() >= list_top && row.bottom() <= menu_area(harness).bottom()
}

/// The FM synth's first operator's last parameter automated, and its lane unmounted, so the
/// top lane may show it; the top lane's menu open.
fn op_1_on_automated() -> Harness<'static, App> {
    let mut harness = with_automation_of(&["op1.on"]);
    harness.get_by_label("Hide FM Synth: Op 1 On lane on Drums").click();
    harness.run();
    harness.get_by_label("Choose a parameter on Drums").click();
    harness.run();
    harness
}

/// A parameter chosen under "Automated" opens the menu there again, with its device and group
/// open below.
#[test]
fn the_menu_opens_on_the_automated_copy_it_was_chosen_from() {
    let mut harness = op_1_on_automated();
    harness.get_by_label("FM Synth: Op 1 On (automated)").click();
    harness.run();
    let dropdown = "Parameter of FM Synth: Op 1 On lane on Drums";
    harness.get_by_label(dropdown).click();
    harness.run();
    assert!(in_view(&harness, "FM Synth: Op 1 On (automated)"));
    // Its own row is listed too, in its open group, below the list's end.
    assert!(harness.query_by_label("FM Synth: Op 1 On").is_some());
    assert!(!in_view(&harness, "FM Synth: Op 1 On"), "the list scrolled to the parameter's own row");
}

/// A parameter chosen in its device opens the menu on its own row again, though it is
/// automated.
#[test]
fn the_menu_opens_on_the_row_in_its_device_it_was_chosen_from() {
    let mut harness = op_1_on_automated();
    harness.get_by_label("Search parameters").type_text("op 1 on");
    harness.run();
    harness.get_by_label("FM Synth: Op 1 On").click();
    harness.run();
    let dropdown = "Parameter of FM Synth: Op 1 On lane on Drums";
    harness.get_by_label(dropdown).click();
    harness.run();
    assert!(in_view(&harness, "FM Synth: Op 1 On"));
    assert!(!in_view(&harness, "FM Synth: Op 1 On (automated)"), "the list scrolled to the top");
}

/// With nothing automated, the menu has no "Automated" section.
#[test]
fn without_automation_the_menu_has_no_automated_section() {
    let harness = menu_with(&[("utility", "Utility")]);
    assert!(harness.query_by_label("Search parameters").is_some());
    assert!(harness.query_by_label("Automated").is_none());
    assert!(harness.query_by_label("Volume (automated)").is_none());
}

/// Renders the Arrangement view with lanes shown to `target/ui-snapshots/automation-lanes.png`,
/// for looking at: `cargo test -p suhina-ui --test automation_lanes -- --ignored`.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_the_lanes() {
    let mut project = demo_project();
    let channel = project.tracks.iter().find(|t| t.name == "Drums").and_then(|t| t.channel);
    if let Some(channel) = project.channels.iter_mut().find(|c| Some(c.id) == channel) {
        let mut volume = suhina_engine::model::AutomationLane::new("volume");
        for (beat, value, curve) in [(0.0, 0.3, 0.0), (16.0, 1.0, 0.6), (48.0, 0.5, -0.5), (64.0, 0.9, 0.0)] {
            volume.insert(AutomationPoint { beat, value, curve: suhina_engine::model::automation::Curve::bend(curve) });
        }
        let mut pan = suhina_engine::model::AutomationLane::new("pan");
        pan.insert(AutomationPoint::new(8.0, -0.6));
        pan.insert(AutomationPoint::new(40.0, 0.6));
        pan.enabled = false;
        channel.automation.extend([volume, pan]);
    }
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    // These tests place points on a bar grid, set once the project is open.
    app.set_arrangement_grid(suhina_ui::arrangement::arrangement_view::PianoGrid::from_value("1 bar"));
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(SIZE)
        .with_pixels_per_point(2.0)
        .with_step_dt(0.05)
        .with_max_steps(40)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    // The volume mounted under the empty top lane.
    if let Some(add) = harness.get_all_by_label("Mount Volume lane on Drums").last() {
        add.click();
    }
    harness.run();
    let one = harness.get_by_label("Volume point 2 on Drums").rect().center();
    click_at(&mut harness, one);
    harness.remove_cursor();
    harness.run();
    let image = harness.render().unwrap_or_else(|e| panic!("render failed: {e}"));
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&out).unwrap_or_else(|e| panic!("{e}"));
    image.save(out.join("automation-lanes.png")).unwrap_or_else(|e| panic!("{e}"));
}

/// A click near the envelope adds a point on it, keeping a level segment level; a click away
/// from it adds the point at the pointer's height.
#[test]
fn a_click_near_the_envelope_adds_a_point_on_it() {
    let mut harness = with_lanes();
    // A level segment: the second point, added on the line held after the first, keeps its value.
    add_point(&mut harness, 100.0);
    add_point(&mut harness, 300.0);
    let (points, _) = volume(&harness);
    assert_eq!(points.len(), 2, "{points:?}");
    assert_eq!(points[0].value, points[1].value);
    // A click a little under the line, between them, adds a point on it: still level.
    let rect = lane(&harness);
    click_at(&mut harness, Pos2::new(rect.left() + 200.0, rect.center().y + 3.0));
    let (points, _) = volume(&harness);
    assert_eq!(points.len(), 3, "{points:?}");
    assert!(points.iter().all(|p| p.value == points[0].value), "{points:?}");
    // Further from the line, a point goes where the pointer is.
    click_at(&mut harness, Pos2::new(rect.left() + 400.0, rect.top() + 6.0));
    let (points, _) = volume(&harness);
    assert!(points[3].value > points[0].value, "{points:?}");
}

/// A click near the faint line of a lane without points adds a point at the parameter's value.
#[test]
fn a_lane_without_points_adds_one_on_the_parameters_value() {
    let mut harness = with_pan_on_top();
    let set = {
        let project = harness.state().session().map(|s| s.project().clone());
        let channel = project.as_ref().and_then(|p| {
            let id = p.tracks.iter().find(|t| t.name == "Drums").and_then(|t| t.channel);
            p.channels.iter().find(|c| Some(c.id) == id).cloned()
        });
        channel.map_or(0.0, |c| c.pan)
    };
    // The faint line sits at the pan's value; a click just off it adds a point on it.
    let rect = harness.get_by_label("Pan automation on Drums").rect();
    let y = rect.bottom() - 4.0 - ((set as f32 + 1.0) / 2.0) * (rect.height() - 8.0);
    click_at(&mut harness, Pos2::new(rect.left() + 100.0, y + 3.0));
    let (points, _) = pan(&harness);
    assert_eq!(points.len(), 1, "{points:?}");
    assert_eq!(points[0].value, set);
}

/// A drag with Alt (Option on macOS) moves a point off the grid.
#[test]
fn alt_drags_a_point_off_the_grid() {
    let mut harness = with_lanes();
    add_point(&mut harness, 100.0);
    let point = harness.get_by_label("Volume point 1 on Drums").rect().center();
    // 36 points is four and a half beats: the grid (a bar) would take it to beat 16.
    harness.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    drag(&mut harness, point, vec2(36.0, 0.0));
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    let (points, _) = volume(&harness);
    assert_eq!(points.len(), 1);
    assert!((points[0].beat - 16.5).abs() < 0.2, "{points:?}");
}

/// A lane dragged taller past the bottom of the view scrolls the view with its edge, so the whole
/// lane stays in sight and the edge stays under the pointer to drag it back up (#1322).
#[test]
fn a_lane_dragged_taller_past_the_bottom_scrolls_the_view_with_it() {
    let mut harness = arrangement(demo_project());
    // More tracks than the view holds, the last with its lanes open, scrolled to the end: its
    // lane's bottom edge is above the bottom of the view by the room the lanes scroll on past
    // the last track.
    for params in
        [serde_json::json!({ "kind": "midi", "count": 12 }), serde_json::json!({ "kind": "midi", "name": "Last" })]
    {
        harness.state_mut().run(&suhina_ui::kit::widgets::Action::new("track.add", params));
        harness.run();
    }
    let to_the_end = |h: &mut Harness<'static, App>| {
        h.hover_at(Pos2::new(640.0, 300.0));
        h.step();
        h.input_mut().events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -100_000.0),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        });
        h.run();
    };
    to_the_end(&mut harness);
    harness.get_by_label("Show automation of Last").click();
    harness.run();
    to_the_end(&mut harness);
    let lane = |h: &Harness<'static, App>| h.get_by_label("Volume automation on Last").rect();
    let scrolled = harness.state().arrangement().scroll.y;
    assert!(scrolled > 0.0, "the tracks fill more than the view");
    let before = lane(&harness).height();
    let mut at = Pos2::new(lane(&harness).center().x, lane(&harness).bottom() - 1.0);
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.run();
    // Through that room first, then past the bottom of the view.
    for _ in 0..16 {
        at.y += 20.0;
        harness.hover_at(at);
        harness.run();
    }
    let followed = harness.state().arrangement().scroll.y;
    assert!(followed > scrolled + 50.0, "the view followed the edge: {scrolled} -> {followed}");
    // The edge stayed under the pointer: dragged back up, the lane gets shorter again.
    for _ in 0..5 {
        at.y -= 20.0;
        harness.hover_at(at);
        harness.run();
    }
    harness.drop_at(at);
    harness.run();
    let height = lane(&harness).height();
    assert!((height - (before + 100.0)).abs() < 2.0, "{before} -> {height}");
}

/// The line under a lane drags it taller, the height stays while the lanes are hidden, and a
/// double-click on the line puts it back (#818).
#[test]
fn a_lanes_bottom_edge_drags_its_height_and_a_double_click_resets_it() {
    let mut harness = with_lanes();
    let before = lane(&harness).height();
    let edge = Pos2::new(lane(&harness).center().x, lane(&harness).bottom());
    drag(&mut harness, edge, vec2(0.0, 60.0));
    let taller = lane(&harness).height();
    assert!((taller - (before + 60.0)).abs() < 2.0, "{before} -> {taller}");
    harness.get_by_label("Hide automation of Drums").click();
    harness.run();
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    assert!((lane(&harness).height() - taller).abs() < 0.5);
    let edge = Pos2::new(lane(&harness).center().x, lane(&harness).bottom());
    harness.hover_at(edge);
    harness.run();
    for _ in 0..2 {
        harness.hover_at(edge);
        harness.drag_at(edge);
        harness.drop_at(edge);
        harness.step();
    }
    harness.run();
    assert!((lane(&harness).height() - before).abs() < 0.5, "{}", lane(&harness).height());
}

/// A drag on a lane paints a time range: Ctrl+C copies it, Ctrl+D copies it right after itself,
/// and Ctrl+V pastes it at the start of a range painted elsewhere (#916).
#[test]
fn a_painted_range_copies_duplicates_and_pastes() {
    let mut harness = with_lanes();
    for x in [100.0, 200.0] {
        add_point(&mut harness, x);
    }
    let beats = |h: &Harness<'static, App>| -> Vec<f64> { volume(h).0.iter().map(|p| p.beat).collect() };
    assert_eq!(beats(&harness), [12.0, 24.0]);
    // Bars 3 to 8 (beats 8 to 32), on the grid, painted from the lane's upper half.
    let rect = lane(&harness);
    drag(&mut harness, Pos2::new(rect.left() + 60.0, rect.top() + rect.height() * 0.25), vec2(180.0, 0.0));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::D);
    harness.run();
    let after = beats(&harness);
    assert!(after.contains(&36.0) && after.contains(&48.0), "the copy is right after the range: {after:?}");
    // A range painted at beat 48: Ctrl+V pastes the copied range from there.
    drag(&mut harness, Pos2::new(rect.left() + 392.0, rect.top() + rect.height() * 0.25), vec2(32.0, 0.0));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    let after = beats(&harness);
    assert!(after.contains(&52.0) && after.contains(&64.0), "pasted from beat 48: {after:?}");
    // Delete clears a range (beats 48 to 72), keeping the values at its edges.
    let pasted = beats(&harness);
    drag(&mut harness, Pos2::new(rect.left() + 392.0, rect.top() + rect.height() * 0.25), vec2(192.0, 0.0));
    harness.key_press(Key::Delete);
    harness.run();
    let deleted = beats(&harness);
    assert!(!deleted.iter().any(|b| *b > 48.0 && *b < 72.0), "{deleted:?}");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(beats(&harness), pasted);
}

/// Ctrl+D moves the range onto its copy, and Ctrl+Z brings it back with each copy it takes back,
/// one at a time; Ctrl+Y takes it on again (#1322). An undo of another edit leaves it.
#[test]
fn undoing_a_duplicate_brings_the_range_back() {
    let mut harness = with_lanes();
    for x in [100.0, 200.0] {
        add_point(&mut harness, x);
    }
    let span = |h: &Harness<'static, App>| h.state().arrangement().automation.range.as_ref().map(|r| (r.start, r.end));
    // Bars 3 to 8 (beats 8 to 32), on the grid, painted from the lane's upper half.
    let rect = lane(&harness);
    drag(&mut harness, Pos2::new(rect.left() + 60.0, rect.top() + rect.height() * 0.25), vec2(180.0, 0.0));
    assert_eq!(span(&harness), Some((8.0, 32.0)));
    for _ in 0..2 {
        harness.key_press_modifiers(Modifiers::COMMAND, Key::D);
        harness.run();
    }
    assert_eq!(span(&harness), Some((56.0, 80.0)), "on the second copy");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(span(&harness), Some((32.0, 56.0)), "back on the first copy");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(span(&harness), Some((8.0, 32.0)), "back where it was painted");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Y);
    harness.run();
    assert_eq!(span(&harness), Some((32.0, 56.0)), "a redo takes it on again");
    // The copy taken back again, then the undo of a point added before the range: it stays.
    for _ in 0..2 {
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run();
    }
    assert_eq!(span(&harness), Some((8.0, 32.0)), "an undo of a point leaves the range");
}

/// A range painted on a lane and dragged out of the track's lanes goes on as one time selection:
/// up onto the track's clips it is on the track, down onto the next track on both, the lanes'
/// own range let go (#1322).
#[test]
fn a_range_dragged_off_the_lanes_becomes_a_time_selection_over_the_tracks() {
    let mut harness = with_lanes();
    let selection = |h: &Harness<'static, App>| {
        let time = h.state().arrangement().time_selection().map(|s| s.tracks.iter().map(|t| t.0).collect::<Vec<_>>());
        (time, h.state().arrangement().automation.range.is_some())
    };
    // From the lane's upper half, below the faint line of the volume at 0 dB near the top, which
    // a drag on it would bend instead.
    let rect = lane(&harness);
    let from = Pos2::new(rect.left() + 60.0, rect.top() + rect.height() * 0.45);
    // Up onto the track's own clips.
    drag(&mut harness, from, vec2(180.0, rect.top() - 20.0 - from.y));
    assert_eq!(selection(&harness), (Some(vec![1]), false));
    // Down onto the next track.
    let rect = lane(&harness);
    drag(&mut harness, from, vec2(180.0, rect.bottom() + 40.0 - from.y));
    assert_eq!(selection(&harness), (Some(vec![1, 2]), false));
    // Kept within the lane, it is the lane's own range again.
    drag(&mut harness, from, vec2(180.0, 0.0));
    assert_eq!(selection(&harness), (None, true));
}

/// Ctrl+L loops a range painted on the lanes, its span exactly, and turns the loop off again
/// (#1322).
#[test]
fn ctrl_l_loops_a_painted_range() {
    let mut harness = with_lanes();
    let looped = |h: &Harness<'static, App>| {
        h.state().session().map(|s| {
            let transport = &s.project().transport;
            (transport.loop_enabled, transport.loop_range.map(|r| (r.start, r.end)))
        })
    };
    // Bars 3 to 8 (beats 8 to 32), on the grid, painted from the lane's upper half (the lower half
    // draws a selection box), just above its middle, away from the faint line of the volume at
    // 0 dB near the top, which a drag on it would move instead.
    let rect = lane(&harness);
    drag(&mut harness, Pos2::new(rect.left() + 60.0, rect.top() + rect.height() * 0.45), vec2(180.0, 0.0));
    assert!(harness.state().arrangement().automation.range.is_some(), "a range is painted");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::L);
    harness.run();
    assert_eq!(looped(&harness), Some((true, Some((8.0, 32.0)))));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::L);
    harness.run();
    assert_eq!(looped(&harness).map(|l| l.0), Some(false), "the same key takes the loop away");
}

/// A range painted on a lane moves the play start marker to its start, as a time selection on
/// the clips' lanes does, so the lane's controls show the value there and Play starts there (#811).
#[test]
fn a_painted_range_moves_the_play_start_marker_to_its_start() {
    let project = demo_project();
    let mut renderer =
        suhina_engine::Renderer::stopped(&project, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .unwrap();
    let monitor = renderer.monitor();
    let mut session = Session::new(project);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut harness = session_sized(session, SIZE);
    click_anywhere(&mut harness, true);
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    // Two points low on the lane, so its upper half is away from the line.
    for x in [100.0, 200.0] {
        add_point(&mut harness, x);
    }
    // Bars 3 to 8 (beats 8 to 32), on the grid, painted from the lane's upper half.
    let rect = lane(&harness);
    drag(&mut harness, Pos2::new(rect.left() + 60.0, rect.top() + rect.height() * 0.25), vec2(180.0, 0.0));
    renderer.process(&mut [0.0f32; 2 * 64]);
    assert_eq!(monitor.start_beat(), 8.0);
    // Painted again from its end leftwards, the start is still its earlier edge.
    drag(&mut harness, Pos2::new(rect.left() + 392.0, rect.top() + rect.height() * 0.25), vec2(-96.0, 0.0));
    renderer.process(&mut [0.0f32; 2 * 64]);
    assert_eq!(monitor.start_beat(), 36.0);
}

/// Moving the Drums track's pan by hand shows its pan in the lanes when they are open, in the
/// top lane's place, ready to draw on; with the lanes closed nothing opens (#1205).
#[test]
fn a_pan_moved_by_hand_shows_in_the_open_lanes() {
    let mut harness = with_lanes();
    let drums = harness
        .state()
        .session()
        .and_then(|s| s.project().tracks.iter().find(|t| t.name == "Drums").map(|t| t.id))
        .unwrap();
    assert!(harness.query_by_label("Volume automation on Drums").is_some());
    let pan =
        suhina_ui::kit::widgets::Action::new("track.setPan", serde_json::json!({ "tracks": [drums.0], "pan": 0.5 }));
    harness.state_mut().run(&pan);
    harness.run();
    assert!(harness.query_by_label("Pan automation on Drums").is_some(), "the pan shows");
    assert!(harness.query_by_label("Volume automation on Drums").is_none(), "in the top lane's place");
    // Closed lanes stay closed.
    harness.get_by_label("Hide automation of Drums").click();
    harness.run();
    let mute =
        suhina_ui::kit::widgets::Action::new("track.setMute", serde_json::json!({ "tracks": [drums.0], "mute": true }));
    harness.state_mut().run(&mute);
    harness.run();
    assert!(harness.query_by_label("Mute automation on Drums").is_none());
}

/// A right-click at `at`.
fn right_click_at(harness: &mut Harness<'static, App>, at: Pos2) {
    harness.hover_at(at);
    harness.run();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.run();
}

/// The lane's menu inside a painted range fills it with a shape; away from a range it chooses the
/// shape the next points' segments take, and draws nothing (#916).
#[test]
fn the_lane_menu_fills_a_range_or_chooses_the_shape_for_new_points() {
    let mut harness = with_lanes();
    let rect = lane(&harness);
    // Beats 32 to 64, painted.
    drag(&mut harness, Pos2::new(rect.left() + 256.0, rect.top() + rect.height() * 0.4), vec2(256.0, 0.0));
    right_click_at(&mut harness, Pos2::new(rect.left() + 384.0, rect.center().y));
    harness.get_by_label("Insert sine").click();
    harness.run();
    let points = volume(&harness).0;
    assert!(points.len() > 10, "{}", points.len());
    assert!(points.iter().all(|p| (32.0..=64.0).contains(&p.beat)), "{points:?}");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(volume(&harness).0.is_empty());

    // Away from the range: nothing is drawn, the triangle is the shape for new points.
    right_click_at(&mut harness, Pos2::new(rect.left() + 700.0, rect.center().y));
    harness.get_by_label("Insert triangle").click();
    harness.run();
    assert!(volume(&harness).0.is_empty(), "choosing it drew nothing");
    add_point(&mut harness, 100.0);
    add_point(&mut harness, 200.0);
    let beats: Vec<f64> = volume(&harness).0.iter().map(|p| p.beat).collect();
    assert!(beats.len() > 2 && beats.first() == Some(&12.0) && beats.last() == Some(&24.0), "{beats:?}");
}

/// A point's menu gives the segment from the point before it a shape, between their heights; the
/// round handle half-way along a segment bends it and a double-click straightens it (#916).
#[test]
fn a_points_menu_shapes_its_segment_and_the_handle_bends_it() {
    let mut harness = with_lanes();
    let rect = lane(&harness);
    click_at(&mut harness, Pos2::new(rect.left() + 100.0, rect.bottom() - 6.0));
    click_at(&mut harness, Pos2::new(rect.left() + 300.0, rect.top() + 6.0));
    assert_eq!(volume(&harness).0.len(), 2);
    // The handle half-way: up bends the rising line up.
    let handle = harness.get_by_label("Volume curve 1 on Drums").rect().center();
    drag(&mut harness, handle, vec2(0.0, -20.0));
    let curve = volume(&harness).0.first().map(|p| p.curve);
    assert!(curve.is_some_and(|c| !c.is_straight()), "{curve:?}");
    let handle = harness.get_by_label("Volume curve 1 on Drums").rect().center();
    harness.hover_at(handle);
    harness.run();
    for pressed in [true, false, true, false] {
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: handle,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
    let straight = volume(&harness).0.first().map_or(1.0, |p| p.curve.bend_of().unwrap_or(1.0));
    assert!(straight.abs() < 1e-9, "{straight}");
    // The second point's menu: the segment from the first takes the square.
    harness.get_by_label("Volume point 2 on Drums").click_secondary();
    harness.run();
    harness.get_by_label("Insert square").click();
    harness.run();
    let points = volume(&harness).0;
    assert!(points.len() > 4, "{points:?}");
    assert!(points.iter().all(|p| (12.0..=36.0).contains(&p.beat)), "{points:?}");
}

/// By default a click away from the line takes nothing, a click on the line adds a point on it
/// and a double-click adds one anywhere (#916).
#[test]
fn by_default_only_a_click_on_the_line_adds_a_point() {
    let mut harness = with_lanes();
    click_anywhere(&mut harness, false);
    let rect = lane(&harness);
    // Half-way up is away from the faint line at 0 dB (85 % up).
    click_at(&mut harness, Pos2::new(rect.left() + 100.0, rect.center().y));
    assert!(volume(&harness).0.is_empty(), "a click away from the line adds nothing");
    let line = rect.bottom() - 0.85 * (rect.height() - 2.0 * 4.0) - 4.0;
    click_at(&mut harness, Pos2::new(rect.left() + 100.0, line));
    assert_eq!(volume(&harness).0.len(), 1, "a click on the line adds a point");
}

/// A grid value in a lane's menu is the Arrangement's: the launch quantisation stays.
#[test]
fn a_lanes_grid_menu_leaves_the_launch_quantisation_alone() {
    let mut harness = with_lanes();
    let rect = lane(&harness);
    let before = harness.state().session().map(|s| s.quantization());
    right_click_at(&mut harness, Pos2::new(rect.left() + 700.0, rect.center().y));
    harness.get_by_label("1/8").click_accesskit();
    harness.run();
    assert_eq!(harness.state().arrangement().grid.label(), "1/8");
    assert_eq!(harness.state().session().map(|s| s.quantization()), before);
}

/// A right-click on the line offers Add value; a point's menu has Edit value, whose field sets the
/// value typed; Snap to grid off in the menu lets a point land off the grid (#916).
#[test]
fn add_value_edit_value_and_snap_to_grid_from_the_menus() {
    let mut harness = with_lanes();
    click_anywhere(&mut harness, false);
    let rect = lane(&harness);
    // The faint line at 0 dB is 85 % up the lane's plot.
    let line = rect.bottom() - 4.0 - 0.85 * (rect.height() - 8.0);
    right_click_at(&mut harness, Pos2::new(rect.left() + 100.0, line));
    harness.get_by_label("Add value").click();
    harness.run();
    let points = volume(&harness).0;
    assert_eq!(points.iter().map(|p| p.beat).collect::<Vec<_>>(), [12.0], "on the grid");
    // Edit value: type -6 and Enter.
    harness.get_by_label("Volume point 1 on Drums").click_secondary();
    harness.run();
    harness.get_by_label("Edit value").click();
    harness.run();
    harness.run();
    harness.input_mut().events.push(egui::Event::Text("-6".into()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    let gain = volume(&harness).0.first().map_or(0.0, |p| p.value);
    assert!((20.0 * gain.log10() + 6.0).abs() < 0.01, "{gain}");
    // Snap to grid off: a point lands where the pointer is.
    harness.get_by_label("Volume point 1 on Drums").click_secondary();
    harness.run();
    harness.get_by_label_contains("Snap to grid").click();
    harness.run();
    click_anywhere(&mut harness, true);
    click_at(&mut harness, Pos2::new(rect.left() + 303.0, rect.center().y));
    let beats: Vec<f64> = volume(&harness).0.iter().map(|p| p.beat).collect();
    assert!(beats.iter().any(|b| (b - 37.875).abs() < 0.01), "off the grid: {beats:?}");
}

/// A drag from the line makes a point there and moves it; with Shift it moves the segment's two
/// points up or down together; with Alt it bends the segment (#916).
#[test]
fn a_drag_from_the_line_makes_a_point_shift_moves_the_segment_alt_bends_it() {
    let mut harness = with_lanes();
    let rect = lane(&harness);
    click_at(&mut harness, Pos2::new(rect.left() + 100.0, rect.bottom() - 10.0));
    click_at(&mut harness, Pos2::new(rect.left() + 300.0, rect.top() + 20.0));
    let before = volume(&harness).0;
    let a = harness.get_by_label("Volume point 1 on Drums").rect().center();
    let b = harness.get_by_label("Volume point 2 on Drums").rect().center();
    // A quarter of the way along the line, away from the curve handle in the middle.
    let on = a.lerp(b, 0.25);
    // A plain drag: a point made at once where the press was, on the grid, then moved to where the
    // drag ends.
    drag(&mut harness, on, vec2(0.0, 12.0));
    let made = volume(&harness).0;
    assert_eq!(made.len(), 3, "{made:?}");
    assert_eq!((made[0].beat, made[2].beat), (before[0].beat, before[1].beat), "the others stay");
    // The press added it at once (one step), the drag moved it (another).
    for _ in 0..2 {
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run();
    }
    assert_eq!(volume(&harness).0.len(), 2);
    // With Shift: the segment's two points move down together.
    harness.event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
    drag(&mut harness, on, vec2(0.0, 8.0));
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    let after = volume(&harness).0;
    assert_eq!(after.len(), 2);
    assert!(after[0].value < before[0].value && after[1].value < before[1].value, "{before:?} -> {after:?}");
    assert_eq!((after[0].beat, after[1].beat), (before[0].beat, before[1].beat), "up and down only");
    // With Alt the drag bends the segment.
    let a = harness.get_by_label("Volume point 1 on Drums").rect().center();
    let b = harness.get_by_label("Volume point 2 on Drums").rect().center();
    harness.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    drag(&mut harness, a.lerp(b, 0.25), vec2(0.0, -20.0));
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    assert!(volume(&harness).0.first().is_some_and(|p| !p.curve.is_straight()));
}

/// From the lane's lower half, away from the line, a drag draws a box that selects the points in
/// it, painting no range (#916).
#[test]
fn a_drag_from_the_lower_half_selects_points_with_a_box() {
    let mut harness = with_lanes();
    let rect = lane(&harness);
    let low = rect.center().y + 4.0;
    for (x, y) in [(100.0, low), (200.0, low), (300.0, rect.top() + 8.0)] {
        click_at(&mut harness, Pos2::new(rect.left() + x, y));
    }
    assert_eq!(volume(&harness).0.len(), 3);
    // A box from near the bottom (above the lane's resize edge), well below the line, up over the
    // two low points only.
    let from = Pos2::new(rect.left() + 60.0, rect.bottom() - 6.0);
    drag(&mut harness, from, vec2(300.0, rect.center().y + 1.0 - from.y));
    harness.key_press(Key::Delete);
    harness.run();
    let left: Vec<f64> = volume(&harness).0.iter().map(|p| p.beat).collect();
    assert_eq!(left, [36.0], "the high point stays");
}

/// Selected points cut with Ctrl+X come back with Ctrl+V from the play position, on the lane
/// clicked last (#916).
#[test]
fn selected_points_cut_and_paste_from_the_play_position() {
    let mut harness = with_lanes();
    let rect = lane(&harness);
    let low = rect.center().y + 4.0;
    for x in [200.0, 300.0] {
        click_at(&mut harness, Pos2::new(rect.left() + x, low));
    }
    let beats = |h: &Harness<'static, App>| -> Vec<f64> { volume(h).0.iter().map(|p| p.beat).collect() };
    assert_eq!(beats(&harness), [24.0, 36.0]);
    let from = Pos2::new(rect.left() + 150.0, rect.bottom() - 6.0);
    drag(&mut harness, from, vec2(200.0, rect.center().y + 1.0 - from.y));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    assert!(beats(&harness).is_empty(), "cut");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    let play = harness.state().session().and_then(|s| s.player().map(|p| p.monitor().start_beat())).unwrap_or(0.0);
    let pasted = beats(&harness);
    assert_eq!(pasted.len(), 2, "{pasted:?}");
    assert!((pasted[1] - pasted[0] - 12.0).abs() < 1e-9 && pasted[0] >= play - 1e-9, "{pasted:?} from {play}");
}

/// The arrows move selected points: Left and Right a grid step, Up and Down a decibel (#916).
#[test]
fn the_arrow_keys_move_selected_points() {
    let mut harness = with_lanes();
    add_point(&mut harness, 100.0);
    let point = harness.get_by_label("Volume point 1 on Drums").rect().center();
    click_at(&mut harness, point);
    let before = volume(&harness).0[0];
    harness.key_press(Key::ArrowRight);
    harness.run();
    let moved = volume(&harness).0[0];
    assert!(moved.beat > before.beat, "{before:?} -> {moved:?}");
    harness.key_press(Key::ArrowUp);
    harness.run();
    let up = volume(&harness).0[0];
    let db = |g: f64| 20.0 * g.log10();
    assert!((db(up.value) - db(moved.value) - 1.0).abs() < 0.01, "{moved:?} -> {up:?}");
}

/// In a range's menu, Depth puts the shape put in last in again, swinging less
/// (#916).
#[test]
fn depth_puts_the_last_shape_in_again_with_less_swing() {
    let mut harness = with_lanes();
    let rect = lane(&harness);
    let y = rect.top() + rect.height() * 0.4;
    drag(&mut harness, Pos2::new(rect.left() + 256.0, y), vec2(256.0, 0.0));
    right_click_at(&mut harness, Pos2::new(rect.left() + 384.0, y));
    harness.get_by_label("Insert square").click();
    harness.run();
    // The swing in decibels, the quietest held at -70 dB.
    let swing = |h: &Harness<'static, App>| {
        let db: Vec<f64> = volume(h)
            .0
            .iter()
            .filter(|p| (32.0..=64.0).contains(&p.beat))
            .map(|p| if p.value > 0.0 { (20.0 * p.value.log10()).max(-70.0) } else { -70.0 })
            .collect();
        db.iter().copied().fold(f64::NEG_INFINITY, f64::max) - db.iter().copied().fold(f64::INFINITY, f64::min)
    };
    let full = swing(&harness);
    right_click_at(&mut harness, Pos2::new(rect.left() + 384.0, y));
    let slider =
        harness.query_all_by_label("Depth").map(|n| n.rect()).max_by(|a, b| a.width().total_cmp(&b.width())).unwrap();
    drag(&mut harness, slider.center(), vec2(-slider.width() * 0.3, 0.0));
    let less = swing(&harness);
    assert!(less < full * 0.9, "{full} -> {less}");
}

/// A selection box begun on a track, over no clip, picks the automation points it covers on the
/// lanes under the track (#916).
#[test]
fn a_box_from_the_track_picks_its_lanes_points() {
    // Drums with no clips, so the box goes over none.
    let mut project = demo_project();
    let drums = project.tracks.iter().find(|t| t.name == "Drums").map(|t| t.id);
    for lane in project.arrangement.lanes.iter_mut().filter(|l| l.track == drums) {
        lane.clips.clear();
    }
    let mut harness = arrangement(project);
    harness.get_by_label("Show automation of Drums").click();
    harness.run();
    for x in [600.0, 700.0] {
        add_point(&mut harness, x);
    }
    let rect = lane(&harness);
    // From the lower part of the track's row above the lane, down over both points.
    drag(&mut harness, Pos2::new(rect.left() + 560.0, rect.top() - 6.0), vec2(200.0, rect.height()));
    harness.key_press(Key::Delete);
    harness.run();
    assert!(volume(&harness).0.is_empty(), "both points were picked and deleted: {:?}", volume(&harness).0);
}

/// A click on a whole-number lane's slope adds a point on it, holding the value between two
/// numbers, so the envelope keeps its shape (the engine plays it with the fraction cut off).
#[test]
fn a_click_on_a_whole_number_slope_adds_a_point_between_numbers() {
    let mut harness = with_automation_of(&["op1.rate1"]);
    let rate = |harness: &Harness<'static, App>| {
        let session = harness.state().session().expect("a session");
        let project = session.project();
        let channel = project.tracks.iter().find(|t| t.name == "Drums").and_then(|t| t.channel);
        let channel = project.channels.iter().find(|c| Some(c.id) == channel).expect("the Drums channel");
        let device = channel.devices.iter().find(|d| d.name == "FM Synth").expect("the FM synth");
        device.automation.iter().find(|l| l.param == "op1.rate1").map(|l| l.points.clone()).unwrap_or_default()
    };
    let lane = harness.get_by_label("FM Synth: Op 1 Rate 1 automation on Drums").rect();
    let a = harness.get_by_label("FM Synth: Op 1 Rate 1 point 1 on Drums").rect().center();
    let b = harness.get_by_label("FM Synth: Op 1 Rate 1 point 2 on Drums").rect().center();
    // A quarter of the way along, clear of the curve handle in the middle; the point snaps to
    // the grid at beat 4.
    let x = a.x + (b.x - a.x) / 4.0;
    let y = envelope_y_at(&harness, lane, x).expect("the envelope is drawn");
    click_at(&mut harness, Pos2::new(x, y));
    let points = rate(&harness);
    assert_eq!(points.len(), 3, "{points:?}");
    assert_eq!((points[1].beat, points[1].value), (4.0, 0.5), "{points:?}");
}

/// How many circles the window painted filled with `color`.
fn circles_filled(harness: &Harness<'static, App>, color: egui::Color32) -> usize {
    fn walk(shape: &egui::Shape, color: egui::Color32, found: &mut usize) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, color, found)),
            egui::Shape::Circle(circle) if circle.fill == color => *found += 1,
            _ => {}
        }
    }
    let mut found = 0;
    harness.output().shapes.iter().for_each(|shape| walk(&shape.shape, color, &mut found));
    found
}

/// A rule for every automation point does not hide which are picked: the picked one keeps its
/// native color unless a `[selected]` rule gives it one (#1428 review).
#[test]
fn a_rule_for_every_point_keeps_the_picked_one_apart() {
    let mut harness = with_lanes();
    for x in [100.0, 200.0, 300.0] {
        add_point(&mut harness, x);
    }
    let two = harness.get_by_label("Volume point 2 on Drums").rect().center();
    click_at(&mut harness, two);
    let points = |harness: &mut Harness<'static, App>, css: &str, color: egui::Color32| {
        suhina_ui::kit::native_css::set_user_sheet(Some(css.to_owned().into()));
        for _ in 0..4 {
            harness.step();
        }
        let filled = circles_filled(harness, color);
        suhina_ui::kit::native_css::set_user_sheet(None);
        filled
    };
    let every = egui::Color32::from_rgb(0x13, 0x57, 0x51);
    assert_eq!(points(&mut harness, "automation-point { color: #135751; }", every), 2, "the picked one stays apart");
    let picked = egui::Color32::from_rgb(0x13, 0x57, 0x52);
    let css = "automation-point { color: #135751; } automation-point[selected] { color: #135752; }";
    assert_eq!(points(&mut harness, css, picked), 1, "a `[selected]` rule recolors it");
}

/// The demo project with a volume lane of two points on Drums and on Bass, `bass_on` saying
/// whether Bass' plays, both tracks' lanes shown.
fn with_two_envelopes(bass_on: bool) -> Harness<'static, App> {
    let mut project = demo_project();
    for (name, on) in [("Drums", true), ("Bass", bass_on)] {
        let channel = project.tracks.iter().find(|t| t.name == name).and_then(|t| t.channel);
        let channel = project.channel_mut(channel.expect("a channel")).expect("the channel");
        let mut lane = AutomationLane::new("volume");
        lane.insert(AutomationPoint::new(0.0, 0.5));
        lane.insert(AutomationPoint::new(8.0, 1.0));
        lane.enabled = on;
        channel.automation.push(lane);
    }
    let mut harness = arrangement(project);
    for name in ["Drums", "Bass"] {
        harness.get_by_label(&format!("Show automation of {name}")).click();
        harness.run();
    }
    harness
}

/// Sets Settings › Arrangement › Automation › Automation color, with its line and point colors.
fn automation_color(
    harness: &mut Harness<'static, App>,
    mode: suhina_ui::settings::view_settings::AutomationColor,
    line: Option<egui::Color32>,
    point: Option<egui::Color32>,
) {
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.view.automation = suhina_ui::settings::view_settings::AutomationAppearance { mode, line, point };
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
}

/// How many lines the window painted in `color`.
fn paths_stroked(harness: &Harness<'static, App>, color: egui::Color32) -> usize {
    fn walk(shape: &egui::Shape, color: egui::Color32, found: &mut usize) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, color, found)),
            egui::Shape::Path(path) if path.stroke.color == egui::epaint::ColorMode::Solid(color) => *found += 1,
            _ => {}
        }
    }
    let mut found = 0;
    harness.output().shapes.iter().for_each(|shape| walk(&shape.shape, color, &mut found));
    found
}

/// With Automation color Fixed, the envelopes of tracks of different colors are drawn in the
/// same line color and the same point color, the ones chosen in Settings at once; Track color
/// draws neither (#1518).
#[test]
fn fixed_automation_colors_draw_every_envelope_alike() {
    use suhina_ui::settings::view_settings::AutomationColor;
    let mut harness = with_two_envelopes(true);
    let (line, point) = (egui::Color32::from_rgb(0xF0, 0x11, 0x22), egui::Color32::from_rgb(0x11, 0xF0, 0x33));
    assert_eq!((paths_stroked(&harness, line), circles_filled(&harness, point)), (0, 0), "Track color");
    automation_color(&mut harness, AutomationColor::Fixed, Some(line), Some(point));
    assert!(paths_stroked(&harness, line) >= 2, "both tracks' lines");
    assert_eq!(circles_filled(&harness, point), 4, "both tracks' points");
    // Without colors of its own, Fixed takes the theme's: its accent by default.
    automation_color(&mut harness, AutomationColor::Fixed, None, None);
    let accent = suhina_ui::kit::native_css::root_color("--accent").expect("the accent");
    assert!(paths_stroked(&harness, accent) >= 2, "the theme's line color");
    assert!(circles_filled(&harness, accent) >= 4, "the theme's point color");
}

/// With Automation color Fixed, a lane that is off keeps its `[muted]` look, points included, and
/// a picked point keeps `[selected]`'s (#1518).
#[test]
fn fixed_automation_colors_keep_a_lane_off_and_a_picked_point_apart() {
    use suhina_ui::settings::view_settings::AutomationColor;
    let mut harness = with_two_envelopes(false);
    let (line, point) = (egui::Color32::from_rgb(0xF0, 0x11, 0x22), egui::Color32::from_rgb(0x11, 0xF0, 0x33));
    automation_color(&mut harness, AutomationColor::Fixed, Some(line), Some(point));
    assert_eq!(circles_filled(&harness, point), 2, "only the lane that plays takes the fixed colors");
    let one = harness.get_by_label("Volume point 1 on Drums").rect().center();
    click_at(&mut harness, one);
    // Away from the lanes, so no dot marks where a click would add a point.
    harness.hover_at(Pos2::new(4.0, 4.0));
    harness.run();
    assert_eq!(circles_filled(&harness, point), 1, "the picked point is drawn apart");
}

#[test]
fn automation_menu_values_accept_typed_numbers_and_note_lengths() {
    use egui_kittest::kittest::NodeT;
    let mut h = with_lanes();
    let rect = lane(&h);
    let y = rect.top() + rect.height() * 0.4;
    drag(&mut h, Pos2::new(rect.left() + 256.0, y), vec2(256.0, 0.0));
    right_click_at(&mut h, Pos2::new(rect.left() + 384.0, y));
    for (name, text, expected) in [
        ("Depth", "41.7", 42.0),
        ("Depth", "101", 42.0),
        ("Depth", "bad", 42.0),
        ("Rate", "1/16", 9.0),
        ("Rate", "1/8T", 8.0),
        ("Rate", "3", 3.0),
        ("Scale", "130", 130.0),
        ("Smooth", "25", 25.0),
        ("Simplify", "20", 20.0),
    ] {
        let field = format!("{name} value");
        h.get_by_label(&field).click();
        h.run();
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        h.run();
        h.get_by_label(&field).type_text(text);
        h.run();
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(
            h.get_by_role_and_label(egui::accesskit::Role::Slider, name).accesskit_node().numeric_value(),
            Some(expected),
            "{name} {text}"
        );
    }
}

/// The returns and Main take at most half the room under the rulers, however many returns there are
/// and however low the window is, and the clock shows only where they still fit clear of each other.
#[test]
fn returns_and_main_leave_half_the_room_to_the_tracks_and_the_clock_clears_them() {
    for added in [0, 2, 4] {
        let mut session = Session::new(suhina_session::blank_project());
        for _ in 0..added {
            session.execute("return.add", &serde_json::json!({})).unwrap();
        }
        let project = session.project();
        let is_return = |id| project.channel_of_track(id).is_some_and(|c| c.role == ChannelRole::Effect);
        let returns: Vec<String> = project.tracks.iter().filter(|t| is_return(t.id)).map(|t| t.name.clone()).collect();
        let (first, last) = (returns.first().unwrap().clone(), returns.last().unwrap().clone());
        let mut h = session_sized(session, (1280., 900.));
        for automation in [false, true] {
            if automation {
                h.key_press(Key::A);
                h.run();
            }
            let last_row = if automation { format!("Volume automation on {last}") } else { format!("Track {last}") };
            for height in [900., 800., 765., 764., 660., 641., 640., 517., 516., 490., 485., 480., 900.] {
                h.set_size(vec2(1280., height));
                h.run();
                let at = format!("{} returns, automation {automation}, height {height}", returns.len());
                let main = h.get_by_label("Select Main").rect();
                // Main's own lanes are under its row.
                let main_lane = h.query_by_label("Volume automation on Main").map(|lane| lane.rect().bottom());
                let fixed_bottom = main_lane.unwrap_or(main.bottom()).max(main.bottom());
                let fixed_top = h.get_by_label(&format!("Track {first}")).rect().top();
                let tracks = fixed_top - h.get_by_label("Markers").rect().bottom();
                assert!(tracks + 1.0 >= fixed_bottom - fixed_top, "{at}: the tracks have {tracks} points");
                let clock = h.query_by_label("Elapsed time").is_some();
                if clock {
                    assert!(h.get_by_label(&last_row).rect().bottom() <= main.top(), "{at}: a return lies over Main");
                }
                if height == 900. && !automation {
                    assert!(clock, "{at}: the clock shows");
                }
            }
        }
    }
}
