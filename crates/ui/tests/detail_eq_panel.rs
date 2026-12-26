// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The EQ's panel (docs/spec/eq.md › The panel): the response display with the bands' dots,
//! the selected band's strips, the type menus and numbered selectors, the globals' column and
//! the Edit switch — every edit the same `device.setParam` command a generated list writes.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers outside #[test] functions

use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use suhina_engine::model::{Device, DeviceKind, DeviceParam, Extensions, Project, TrackId};
use suhina_session::Session;
use suhina_ui::{App, kit::theme};

const SIZE: (f32, f32) = (1280.0, 900.0);
const CLIP: &str = "Clip Beat B on Drums at bar 17";

/// The EQ with its parameters at its defaults, as `device.add` leaves it.
fn eq_device() -> Device {
    let params = suhina_device_registry::info("eq")
        .map(|info| info.params.iter().map(|p| DeviceParam::new(&*p.id, p.default)).collect())
        .unwrap_or_default();
    Device {
        instrument: false,
        inputs: Vec::new(),
        id: Default::default(),
        name: "EQ".into(),
        kind: DeviceKind::Builtin("eq".into()),
        clip_host: false,
        enabled: true,
        state: None,
        params,
        hidden_params: Vec::new(),
        knob_params: Vec::new(),
        automation: Vec::new(),
        extensions: Extensions::default(),
    }
}

fn project() -> Project {
    let mut project = suhina_ui::demo::demo_project();
    project.channels[0].devices.push(eq_device());
    project
}

/// The window with the EQ's panel showing in the detail area's device chain.
fn window() -> Harness<'static, App> {
    window_with(project())
}

/// The window with `project`'s clip opened (a double-click) and its device chain showing in the
/// detail area.
fn window_with(project: Project) -> Harness<'static, App> {
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(SIZE)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    harness.get_by_label("Arrangement view").click();
    harness.run();
    crate::window::open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    harness
}

fn parameter(harness: &Harness<'static, App>, id: &str) -> f64 {
    harness.state().session().unwrap().project().channels[0].devices[0]
        .params
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.value)
        .expect("the parameter is on the device")
}

/// A parameter of the EQ inside the grouped project's group: the group is the track's first
/// device, the EQ its branch 1's first.
fn grouped_parameter(harness: &Harness<'static, App>, id: &str) -> f64 {
    let project = harness.state().session().unwrap().project();
    let group = project.channels[0].devices[0].as_group().expect("the track's first device is the group");
    group.branches[0].devices[0]
        .params
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.value)
        .expect("the grouped EQ has the parameter")
}

/// The demo project with an EQ on Drums' channel.
fn eq_project() -> Project {
    let mut project = suhina_ui::demo::demo_project();
    project.channels[0].devices.push(eq_device());
    project
}

/// The EQ panel's analyser end to end: with the session's player a real renderer and the
/// transport playing, the panel's watch reaches the engine and the device's output lands in
/// its ring, and the panel keeps the ring's moving count and asks for the next frame while
/// the engine appends (docs/spec/eq.md › The panel › The analyser).
#[test]
fn the_eq_panels_analyser_receives_the_playing_output() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &eq_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .expect("a renderer");
    let mut session = Session::new(eq_project());
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    // Its MIDI tracks have no instrument: they play the sine tones (#1384).
    app.projects_mut().set_implicit_tones(true);
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size((1280.0, 900.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    crate::window::open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    // The panel is drawn: it claims its watch row through the frame's monitor.
    assert!(harness.query_by_label("EQ response display").is_some());
    let mut played = |harness: &mut Harness<'static, App>| {
        harness.get_by_label("Play").click();
        harness.run_steps(2);
        let mut block = [0.0f32; 2 * 256];
        for _ in 0..47 {
            renderer.process(&mut block);
        }
        harness.run_steps(2);
        harness
            .ctx
            .data(|d| d.get_temp::<std::sync::Arc<suhina_engine::MeterMonitor>>(egui::Id::unique("eq-spectrum")))
            .and_then(|monitor| monitor.spectrum().samples(TrackId(1), 0))
            .unwrap_or_else(|| panic!("the EQ's ring holds the playing output"))
    };
    let (samples, valid) = played(&mut harness);
    assert!(valid > 0, "the engine appended to the ring");
    assert!(
        samples.iter().any(|&s| s.abs() > 0.01),
        "the playing output is in the ring, peak {}",
        samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    );
    // The panel drew its analyser from the ring and asked for the next frame while the
    // engine appends: the count it keeps moved with the engine's blocks.
    let cursor = harness.ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("eq-spectrum-cursor", 1u32, 0usize))));
    assert!(cursor.is_some_and(|cursor| cursor > 0), "the panel follows the ring while it plays");
}

/// Drums with one device: a group whose first branch holds the EQ — a grouped EQ's panel.
fn grouped_eq_project() -> Project {
    let mut project = suhina_ui::demo::demo_project();
    let mut grouped = eq_device();
    grouped.name = "EQ B".into();
    let mut branch = suhina_engine::model::Branch::new("Branch 1");
    branch.devices.push(grouped);
    let group = Device {
        instrument: false,
        inputs: Vec::new(),
        id: Default::default(),
        name: "Group".into(),
        kind: DeviceKind::Group(Box::new(suhina_engine::model::DeviceGroup::with_branches(vec![branch]))),
        clip_host: false,
        enabled: true,
        state: None,
        params: suhina_engine::GROUP_PARAMS.iter().map(|&(id, _, _, default)| DeviceParam::new(id, default)).collect(),
        hidden_params: Vec::new(),
        knob_params: Vec::new(),
        automation: Vec::new(),
        extensions: Extensions::default(),
    };
    project.channels[0].devices.push(group);
    project
}

/// A grouped EQ's panel watches the grouped EQ by its path's key, so its analyser shows: never by
/// its branch-local index, which would name a top-level device's row and show that device's
/// spectrum as its own (docs/spec/eq.md › The panel › The analyser).
#[test]
fn a_grouped_eqs_panel_watches_it_by_its_path() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &grouped_eq_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .expect("a renderer");
    let mut session = Session::new(grouped_eq_project());
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size((1280.0, 900.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    crate::window::open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    assert!(harness.query_by_label("EQ response display").is_some(), "the grouped EQ's panel is drawn");
    let monitor = harness
        .ctx
        .data(|d| d.get_temp::<std::sync::Arc<suhina_engine::MeterMonitor>>(egui::Id::unique("eq-spectrum")))
        .expect("the frame carries the monitor");
    // The grouped EQ's branch-local index is 0: no row may watch that, or a top-level device at
    // index 0 would be tapped into that row and show as the grouped EQ's own spectrum.
    assert!(monitor.spectrum().appended(TrackId(1), 0).is_none(), "not by its index in the branch");
    let key = suhina_engine::spectrum::device_key(&[0, 0, 0]);
    assert!(monitor.spectrum().appended(TrackId(1), key).is_some(), "by its path's key");
}

/// A grouped EQ's panel edits the grouped EQ: every `device.setParam` it writes carries the
/// device's full path ("0/0/0"), not its branch-local index, which would name whatever device
/// sits at that index on the track instead.
#[test]
fn a_grouped_eqs_panel_edits_the_grouped_device() {
    let mut harness = window_with(grouped_eq_project());
    assert!(harness.query_by_label("EQ response display").is_some(), "the grouped EQ's panel is drawn");
    assert!(!grouped_parameter(&harness, "a5On").ge(&0.5), "the grouped EQ's band 5 is off at the defaults");
    harness.get_by_label_contains("Band 5: ").click();
    harness.run();
    harness.get_by_label("Band 5").click();
    harness.run();
    assert!(grouped_parameter(&harness, "a5On").ge(&0.5), "the click switched the grouped EQ's band 5 on");
    // One undo takes the switching back.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(!grouped_parameter(&harness, "a5On").ge(&0.5), "undo takes the switching back");
}

/// A session without a player drops the previous session's meter monitor from the frame's
/// temp data: a monitor belongs to one engine, and a panel of the next session must not read
/// the previous engine's spectrum as its own.
#[test]
fn a_session_without_a_player_drops_the_previous_sessions_monitor() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &eq_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .expect("a renderer");
    let mut session = Session::new(eq_project());
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(SIZE)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    let monitor_id = egui::Id::unique("eq-spectrum");
    assert!(
        harness.ctx.data(|d| d.get_temp::<std::sync::Arc<suhina_engine::MeterMonitor>>(monitor_id)).is_some(),
        "the frame carries the player's monitor"
    );
    // A session without a player takes over: the previous session's monitor must not stay in
    // the frame's data for the next session's panels to read as their own.
    harness.state_mut().set_session(Session::new(eq_project()), &[]);
    harness.run();
    assert!(
        harness.ctx.data(|d| d.get_temp::<std::sync::Arc<suhina_engine::MeterMonitor>>(monitor_id)).is_none(),
        "the stale monitor is gone"
    );
}

#[test]
fn the_panel_shows_the_display_the_bands_and_the_globals() {
    let mut harness = window();
    assert!(harness.query_by_label("EQ response display").is_some(), "the display is there");
    for band in 1..=8 {
        assert!(harness.query_by_label_contains(&format!("Band {band}: ")).is_some(), "band {band}'s dot");
    }
    assert!(harness.query_by_label_contains("Band 9: ").is_none(), "a slot not in use has no dot");
    // No band is selected at first; a click on a dot selects it and its column shows.
    assert!(harness.query_by_label("Band 3 Frequency").is_none());
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    for field in ["Frequency", "Gain", "Q"] {
        assert!(harness.query_by_label(&format!("Band 3 {field}")).is_some(), "the dial {field}");
        assert!(harness.query_by_label(&format!("Band 2 {field}")).is_none(), "only the selected band's {field}");
    }
    assert!(harness.query_by_label("Band 3 type").is_some());
    assert!(harness.query_by_label("Band 3 placement").is_some());
    for label in ["Adaptive Q", "Scale", "Output"] {
        assert!(harness.query_by_label(label).is_some(), "the global {label}");
    }
    assert!(harness.query_by_label("Mode").is_none(), "the placements replaced the mode");
}

#[test]
fn the_column_switches_its_band() {
    let mut harness = window();
    assert!(!parameter(&harness, "a5On").ge(&0.5), "band 5 is off at the defaults");
    harness.get_by_label_contains("Band 5: ").click();
    harness.run();
    harness.get_by_label("Band 5").click();
    harness.run();
    assert!(parameter(&harness, "a5On").ge(&0.5), "the click switched band 5 on");
    assert!(harness.query_by_label("Band 5 Frequency").is_some(), "it stays selected");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(!parameter(&harness, "a5On").ge(&0.5), "undo takes it back");
}

#[test]
fn a_double_click_on_the_display_makes_a_band_in_the_first_free_slot() {
    let mut harness = window();
    assert!(!parameter(&harness, "a9InUse").ge(&0.5));
    let display = harness.get_by_label("EQ response display").rect();
    let at = display.min + vec2(display.width() * 0.55, display.height() * 0.3);
    harness.hover_at(at);
    harness.run();
    for _ in 0..2 {
        harness.drag_at(at);
        harness.run();
        harness.drop_at(at);
        harness.run();
    }
    assert!(parameter(&harness, "a9InUse").ge(&0.5), "band 9 is in use");
    assert!(parameter(&harness, "a9On").ge(&0.5), "and on");
    assert_eq!(parameter(&harness, "a9Type"), 2.0, "a bell, in the middle of the display");
    assert!(parameter(&harness, "a9Gain") > 1.0, "at the pointer's gain, above 0 dB");
    assert!(harness.query_by_label("Band 9 Frequency").is_some(), "the new band is selected");
    // One undo takes the whole band back.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(!parameter(&harness, "a9InUse").ge(&0.5), "undo frees the slot again");
}

/// In draw mode a click is a click, not a stroke: it makes no band and frees none, and a
/// double-click makes the one band it makes off draw mode. Each press moves a few points before it
/// is let go, as a hand does: still a click (under egui's 6 points), but a path a stroke would
/// make a band of.
#[test]
fn a_click_in_draw_mode_draws_nothing_and_a_double_click_makes_one_band() {
    let mut harness = window();
    let in_use = |harness: &Harness<'static, App>| {
        (1..=24).filter(|n| parameter(harness, &format!("a{n}InUse")) >= 0.5).collect::<Vec<_>>()
    };
    let before = in_use(&harness);
    harness.get_by_label("Draw a curve: a drag on the display makes bands that follow it").click();
    harness.run();
    let display = harness.get_by_label("EQ response display").rect();
    let at = display.min + vec2(display.width() * 0.55, display.height() * 0.3);
    let click = |harness: &mut Harness<'static, App>| {
        harness.drag_at(at);
        harness.run();
        harness.hover_at(at + vec2(4.0, 0.0));
        harness.run();
        harness.drop_at(at + vec2(4.0, 0.0));
        harness.run();
    };
    // Half a second of frames between, so one click never counts toward the next one's double.
    harness.run_steps(30);
    harness.hover_at(at);
    harness.run();
    click(&mut harness);
    assert_eq!(in_use(&harness), before, "a click draws no band");
    harness.run_steps(30);
    click(&mut harness);
    click(&mut harness);
    let after = in_use(&harness);
    let made: Vec<usize> = after.iter().copied().filter(|n| !before.contains(n)).collect();
    assert_eq!(made.len(), 1, "one band made: before {before:?}, after {after:?}");
    assert!(before.iter().all(|n| after.contains(n)), "and none freed: {after:?}");
}

/// A Dynamic band whose range ends under its dot has its range handle just outside the dot, so a
/// press on the dot takes the band, not the handle.
#[test]
fn a_small_range_keeps_its_handle_off_the_dot() {
    let mut project = project();
    if let Some(eq) = project.channels[0].devices.last_mut() {
        for (id, value) in [("a3Mode", 1.0), ("a3Range", -0.5)] {
            if let Some(param) = eq.params.iter_mut().find(|p| p.id == id) {
                param.value = value;
            }
        }
    }
    let harness = window_with(project);
    let dot = harness.get_by_label_contains("Band 3: ").rect();
    let handle = harness.get_by_label("Band 3 range handle").rect();
    assert!(!handle.contains(dot.center()), "the handle {handle:?} is off the dot {dot:?}");
    assert!(handle.center().y > dot.center().y, "below it, where a cut goes");
}

/// Without a player nothing is heard, and holding a band to listen sends nothing: the press and
/// the release leave no error (#1747).
#[test]
fn listening_without_a_player_sends_nothing() {
    let mut harness = window();
    // Opening the clip without a player leaves its own error: start from a plain hint.
    harness.state_mut().set_status(suhina_ui::Status::Hint(String::new()));
    harness.get_by_label("Audition: while it is on, holding a band's dot plays that band alone").click();
    harness.run();
    let dot = harness.get_by_label_contains("Band 3: ").rect().center();
    harness.hover_at(dot);
    harness.run();
    harness.drag_at(dot);
    harness.run();
    harness.drop_at(dot);
    harness.run();
    assert!(
        !matches!(harness.state().status(), suhina_ui::Status::Error(_)),
        "no error: {:?}",
        harness.state().status()
    );
}

/// A double-click on a dot readies the band's Frequency on its card: what is typed next and Enter
/// set it, and the band stays on (#1745).
#[test]
fn a_double_click_on_a_dot_readies_its_frequency_for_typing() {
    let mut harness = window();
    let dot = harness.get_by_label_contains("Band 3: ").rect().center();
    harness.hover_at(dot);
    harness.run();
    for _ in 0..2 {
        harness.drag_at(dot);
        harness.run();
        harness.drop_at(dot);
        harness.run();
    }
    harness.event(egui::Event::Text("440".into()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!((parameter(&harness, "a3Frequency") - 440.0).abs() < 0.01, "{}", parameter(&harness, "a3Frequency"));
    assert!(parameter(&harness, "a3On") >= 0.5, "a double-click no longer switches the band off");
}

/// Tab sets what is typed into a card's value and goes on to the next: Frequency, Gain, Q (#1745).
#[test]
fn tab_steps_through_a_cards_values() {
    let mut harness = window();
    let dot = harness.get_by_label_contains("Band 3: ").rect().center();
    harness.hover_at(dot);
    harness.run();
    for _ in 0..2 {
        harness.drag_at(dot);
        harness.run();
        harness.drop_at(dot);
        harness.run();
    }
    for (typed, last) in [("500", false), ("3", false), ("2", true)] {
        harness.event(egui::Event::Text(typed.into()));
        harness.run();
        harness.key_press(if last { Key::Enter } else { Key::Tab });
        harness.run();
    }
    assert!((parameter(&harness, "a3Frequency") - 500.0).abs() < 0.01);
    assert!((parameter(&harness, "a3Gain") - 3.0).abs() < 1e-9, "{}", parameter(&harness, "a3Gain"));
    assert!((parameter(&harness, "a3Q") - 2.0).abs() < 1e-9, "{}", parameter(&harness, "a3Q"));
}

/// Alt+click on a dot switches its band off and on again (#1745).
#[test]
fn alt_click_switches_a_band_on_or_off() {
    let mut harness = window();
    assert!(parameter(&harness, "a3On") >= 0.5);
    harness.get_by_label_contains("Band 3: ").click_modifiers(Modifiers::ALT);
    harness.run();
    assert!(parameter(&harness, "a3On") < 0.5, "off");
    harness.get_by_label_contains("Band 3: ").click_modifiers(Modifiers::ALT);
    harness.run();
    assert!(parameter(&harness, "a3On") >= 0.5, "on again");
}

/// Scale and Output take a typed value in the unit they show: 50 on Scale is 50 %, −6 on Output
/// −6 dB (#1745).
#[test]
fn scale_and_output_take_typed_values() {
    let mut harness = window();
    for (label, typed, id, wanted) in [("Scale", "50", "scale", 0.5), ("Output", "-6", "output", -6.0)] {
        harness.get_by_label(label).click();
        harness.run();
        harness.event(egui::Event::Text(typed.into()));
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        assert!((parameter(&harness, id) - wanted).abs() < 1e-9, "{label}: {}", parameter(&harness, id));
    }
}

/// While the strip is open, the band list's Freq, Gain and Q cells take a typed value as every
/// value does: a click, the digits, Enter (#1745).
#[test]
fn the_band_lists_cells_take_typed_values() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    for (label, typed, id, wanted) in [
        ("Band 3 Frequency in the list", "2k", "a3Frequency", 2000.0),
        ("Band 3 Gain in the list", "-4.5", "a3Gain", -4.5),
        ("Band 3 Q in the list", "1.5", "a3Q", 1.5),
    ] {
        harness.get_by_label(label).click();
        harness.run();
        harness.event(egui::Event::Text(typed.into()));
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        assert!((parameter(&harness, id) - wanted).abs() < 1e-6, "{label}: {}", parameter(&harness, id));
    }
}

/// With the piano axis shown a dot dragged sideways lands on a note (#1745).
#[test]
fn a_dot_dragged_on_the_piano_axis_lands_on_a_note() {
    let mut harness = window();
    harness.get_by_label("Show the frequency axis as piano keys").click();
    harness.run();
    let dot = harness.get_by_label_contains("Band 3: ").rect().center();
    harness.hover_at(dot);
    harness.run();
    harness.drag_at(dot);
    harness.run();
    for step in 1..=4 {
        harness.hover_at(dot + vec2(7.0 * step as f32, 0.0));
        harness.run();
    }
    harness.drop_at(dot + vec2(28.0, 0.0));
    harness.run();
    let frequency = parameter(&harness, "a3Frequency");
    let midi = 69.0 + 12.0 * (frequency / 440.0).log2();
    assert!((midi - midi.round()).abs() < 1e-6, "{frequency} Hz is a note");
    assert!(frequency > 1_000.0, "it moved up: {frequency}");
}

/// The detail area dragged taller (the devices of a clip) gives the EQ a taller display: the
/// panel follows its room rather than leaving it empty (#1745).
#[test]
fn a_taller_detail_area_gives_a_taller_display() {
    let mut harness = window();
    let before = harness.get_by_label("EQ response display").rect();
    let splitter = harness.get_by_label("Detail area splitter").rect().center();
    harness.hover_at(splitter);
    harness.run();
    harness.drag_at(splitter);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(splitter - vec2(0.0, 25.0 * step as f32));
        harness.run();
    }
    harness.drop_at(splitter - vec2(0.0, 150.0));
    harness.run();
    let after = harness.get_by_label("EQ response display").rect();
    assert!(after.height() > before.height() + 100.0, "{before:?} grew to {after:?}");
    assert!((after.width() - before.width()).abs() < 0.5, "as wide as before");
}

/// The open strip dragged taller grows its display with it, and the display stays inside the
/// window: the strip is scaled to its room once, not grown and then scaled again (#1745).
#[test]
fn a_taller_strip_keeps_its_display_inside_it() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    let before = harness.get_by_label("EQ response display").rect();
    // The strip's header, its handle, sits just over the display.
    let header = egui::pos2(before.center().x, before.top() - 19.0);
    harness.hover_at(header);
    harness.run();
    harness.drag_at(header);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(header - vec2(0.0, 25.0 * step as f32));
        harness.run();
    }
    harness.drop_at(header - vec2(0.0, 150.0));
    harness.run();
    let after = harness.get_by_label("EQ response display").rect();
    let window = harness.ctx.content_rect();
    assert!(after.height() > before.height() + 50.0, "{before:?} grew to {after:?}");
    assert!(after.height() < before.height() + 200.0, "{before:?} grew once, to {after:?}");
    assert!(after.bottom() <= window.bottom() + 0.5, "{after:?} inside {window:?}");
}

/// The strip opens tall enough to read its display, and its header dragged down stops there
/// rather than squeezing the display to a line (#1745).
#[test]
fn the_strip_keeps_a_readable_height() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    let opened = harness.get_by_label("EQ response display").rect();
    assert!(opened.height() >= 190.0, "it opens readable: {opened:?}");
    let header = egui::pos2(opened.center().x, opened.top() - 19.0);
    harness.hover_at(header);
    harness.run();
    harness.drag_at(header);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(header + vec2(0.0, 40.0 * step as f32));
        harness.run();
    }
    harness.drop_at(header + vec2(0.0, 240.0));
    harness.run();
    let after = harness.get_by_label("EQ response display").rect();
    assert!(after.height() >= 190.0, "dragged down, it stops readable: {after:?}");
}

/// Drags a band list cell up by `up` points in steps, Shift held for the last `fine` of them.
fn drag_cell(harness: &mut Harness<'static, App>, label: &str, up: usize, fine: usize) {
    let at = harness.get_by_label(label).rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.run();
    for step in 1..=up {
        if step == up - fine + 1 {
            harness.event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
        }
        harness.hover_at(at - vec2(0.0, step as f32));
        harness.run();
    }
    harness.drop_at(at - vec2(0.0, up as f32));
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
}

/// Shift held for part of one drag of a band list cell does not offset the next drag.
#[test]
fn a_cells_shift_drag_leaves_the_next_drag_as_it_is() {
    let plain = {
        let mut harness = window();
        harness.get_by_label("Expand EQ").click();
        harness.run();
        let before = parameter(&harness, "a3Gain");
        drag_cell(&mut harness, "Band 3 Gain in the list", 20, 0);
        parameter(&harness, "a3Gain") - before
    };
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    drag_cell(&mut harness, "Band 3 Gain in the list", 20, 10);
    let before = parameter(&harness, "a3Gain");
    drag_cell(&mut harness, "Band 3 Gain in the list", 20, 0);
    let second = parameter(&harness, "a3Gain") - before;
    assert!(plain.abs() > 0.1, "a plain drag moves the gain: {plain}");
    assert!((second - plain).abs() < 1e-6, "the second drag moved {second}, a plain one {plain}");
}

/// Escape closes a band's menu open in the strip, not the strip with it.
#[test]
fn escape_closes_the_strips_menu_before_the_strip() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    harness.get_by_label_contains("Band 3: ").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Delete").is_some(), "the band's menu is open");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Delete").is_none(), "Escape closed the menu");
    assert!(harness.query_by_label("Close expanded panel").is_some(), "and left the strip open");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Close expanded panel").is_none(), "a second Escape closes the strip");
}

/// With one EQ open as the strip, Escape on a band's menu of another EQ in the chain closes that
/// menu, not the strip with it: the menu is drawn, and closed by the Escape, before the strip.
#[test]
fn escape_closes_another_eqs_menu_before_the_strip() {
    let mut project = project();
    let mut second = eq_device();
    second.name = "EQ Two".into();
    project.channels[0].devices.push(second);
    let mut harness = window_with(project);
    harness.get_by_label("Expand EQ").click();
    harness.run();
    let other = harness.get_by_label("Device EQ Two").rect();
    let dot = harness
        .get_all_by_label_contains("Band 3: ")
        .find(|node| other.contains(node.rect().center()))
        .expect("the second EQ's band 3 in the chain")
        .rect()
        .center();
    harness.hover_at(dot);
    harness.run();
    harness.event(egui::Event::PointerButton {
        pos: dot,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.event(egui::Event::PointerButton {
        pos: dot,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.run();
    assert!(harness.query_by_label("Delete").is_some(), "the second EQ's band menu is open");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Delete").is_none(), "Escape closed the menu");
    assert!(harness.query_by_label("Close expanded panel").is_some(), "and left the strip open");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Close expanded panel").is_none(), "a second Escape closes the strip");
}

/// The header's expand button closes the strip too, without drawing the compact display and the
/// strip's display in the same frame (the same widget id in two layers, #1745).
#[test]
fn closing_the_expanded_eq_from_its_header_keeps_one_display() {
    let mut harness = window();
    let compact = harness.get_by_label("EQ response display").rect();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    let strip = harness.get_by_label("EQ response display").rect();
    assert!(strip.width() > compact.width() + 100.0, "the strip's display is wider: {compact:?} to {strip:?}");
    assert_eq!(harness.query_all_by_label("EQ response display").count(), 1);
    harness.get_by_label("Close EQ's expanded panel").click();
    harness.run();
    assert!(harness.query_by_label("Close expanded panel").is_none(), "the strip closed");
    assert_eq!(harness.query_all_by_label("EQ response display").count(), 1, "the compact display is back");
    let back = harness.get_by_label("EQ response display").rect();
    assert!((back.width() - compact.width()).abs() < 1.0, "the compact display draws again: {back:?}");
    // The compact display still edits a band after the strip closes.
    let before = parameter(&harness, "a3Frequency");
    drag_dot(&mut harness, vec2(72.0, 0.0), Modifiers::NONE);
    assert!(parameter(&harness, "a3Frequency") > before * 1.05, "the compact display's dot dragged");
    // And reopening the strip draws its display alone and edits there too.
    harness.get_by_label("Expand EQ").click();
    harness.run();
    assert!(harness.query_by_label("Close expanded panel").is_some(), "the strip reopened");
    assert_eq!(harness.query_all_by_label("EQ response display").count(), 1);
    let before = parameter(&harness, "a3Gain");
    drag_dot(&mut harness, vec2(0.0, 24.0), Modifiers::NONE);
    assert!(parameter(&harness, "a3Gain") < before - 1.0, "the strip's dot dragged");
}

/// Escape while a value of the strip's card is typed into cancels the typing, not the strip.
#[test]
fn escape_cancels_typing_in_the_strip_before_closing_it() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    let frequency = parameter(&harness, "a3Frequency");
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.get_by_label("Band 3 Frequency on its card").click();
    harness.run();
    harness.event(egui::Event::Text("440".into()));
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Close expanded panel").is_some(), "the strip stays open");
    assert_eq!(parameter(&harness, "a3Frequency"), frequency, "nothing typed was set");
}

/// A drag on band 3's dot by `by` with `modifiers` held throughout, in steps.
fn drag_dot(harness: &mut Harness<'static, App>, by: egui::Vec2, modifiers: Modifiers) {
    let dot = harness.get_by_label_contains("Band 3: ").rect().center();
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.hover_at(dot);
    harness.run();
    harness.event(egui::Event::PointerButton {
        pos: dot,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers,
    });
    harness.run();
    for step in 1..=4 {
        harness.hover_at(dot + by * (step as f32 / 4.0));
        harness.run();
    }
    harness.event(egui::Event::PointerButton {
        pos: dot + by,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers,
    });
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
}

/// The dot's key map (#1745): Ctrl and the wheel set the gain, an Alt drag keeps to one axis, a
/// Ctrl drag sets Q, and Ctrl+Alt+click steps the shape.
#[test]
fn the_dots_modifiers_set_gain_q_and_shape() {
    let mut harness = window();
    let (frequency, gain, q) =
        (parameter(&harness, "a3Frequency"), parameter(&harness, "a3Gain"), parameter(&harness, "a3Q"));
    // Ctrl and the wheel: half a dB a notch.
    let dot = harness.get_by_label_contains("Band 3: ").rect().center();
    harness.hover_at(dot);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 2.0),
        modifiers: Modifiers::COMMAND,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    assert!((parameter(&harness, "a3Gain") - (gain + 1.0)).abs() < 1e-9, "{}", parameter(&harness, "a3Gain"));
    assert!((parameter(&harness, "a3Q") - q).abs() < 1e-9, "the wheel alone sets Q, not with Ctrl");
    // An Alt drag mostly sideways moves the frequency alone.
    let gain = parameter(&harness, "a3Gain");
    drag_dot(&mut harness, vec2(40.0, 10.0), Modifiers::ALT);
    assert!(parameter(&harness, "a3Frequency") > frequency * 1.05, "the frequency moved");
    assert!((parameter(&harness, "a3Gain") - gain).abs() < 1e-9, "the gain stayed: {}", parameter(&harness, "a3Gain"));
    // A Ctrl drag up narrows Q and leaves the frequency and gain.
    let frequency = parameter(&harness, "a3Frequency");
    drag_dot(&mut harness, vec2(0.0, -60.0), Modifiers::COMMAND);
    assert!((parameter(&harness, "a3Q") - q * 2.0).abs() < 0.05, "an octave of Q: {}", parameter(&harness, "a3Q"));
    assert!((parameter(&harness, "a3Frequency") - frequency).abs() < 1e-9);
    assert!((parameter(&harness, "a3Gain") - gain).abs() < 1e-9);
    // Ctrl+Alt+click steps the shape to the next type.
    let kind = parameter(&harness, "a3Type");
    harness.get_by_label_contains("Band 3: ").click_modifiers(Modifiers::COMMAND | Modifiers::ALT);
    harness.run();
    assert_eq!(parameter(&harness, "a3Type"), kind + 1.0);
    assert!(parameter(&harness, "a3On") >= 0.5, "and stays on");
}

/// A band's right-click menu copies and deletes it, and the background's pastes the copy into the
/// first free slot (#1745).
#[test]
fn a_bands_menu_copies_and_deletes_and_the_background_pastes() {
    let mut harness = window();
    let frequency = parameter(&harness, "a2Frequency");
    harness.get_by_label_contains("Band 2: ").click_secondary();
    harness.run();
    harness.get_by_label("Copy").click();
    harness.run();
    harness.get_by_label_contains("Band 3: ").click_secondary();
    harness.run();
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(parameter(&harness, "a3InUse") < 0.5, "band 3 deleted");
    let display = harness.get_by_label("EQ response display").rect();
    harness.hover_at(display.min + vec2(display.width() * 0.5, display.height() * 0.5));
    harness.run();
    harness.event(egui::Event::PointerButton {
        pos: display.min + vec2(display.width() * 0.5, display.height() * 0.5),
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.event(egui::Event::PointerButton {
        pos: display.min + vec2(display.width() * 0.5, display.height() * 0.5),
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.run();
    harness.get_by_label("Paste band").click();
    harness.run();
    assert!(parameter(&harness, "a3InUse") >= 0.5, "pasted into the free slot 3");
    assert!(
        (parameter(&harness, "a3Frequency") - frequency).abs() < 1e-9,
        "as band 2: {}",
        parameter(&harness, "a3Frequency")
    );
}

/// Outside draw mode a drag that begins with Alt held draws one stroke: its bands follow it, as in
/// draw mode, where a plain drag draws a box (#1745).
#[test]
fn an_alt_drag_draws_one_stroke_outside_draw_mode() {
    let mut harness = window();
    let bands = |harness: &Harness<'static, App>| {
        (1..=24)
            .map(|n| {
                ["InUse", "Type", "Frequency", "Gain"]
                    .map(|field| parameter(harness, &format!("a{n}{field}")).to_bits())
            })
            .collect::<Vec<_>>()
    };
    let before = bands(&harness);
    let display = harness.get_by_label("EQ response display").rect();
    let at = |x: f32, y: f32| display.min + vec2(display.width() * x, display.height() * y);
    harness.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    harness.hover_at(at(0.35, 0.5));
    harness.run();
    harness.event(egui::Event::PointerButton {
        pos: at(0.35, 0.5),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::ALT,
    });
    harness.run();
    for (x, y) in [(0.4, 0.3), (0.45, 0.15), (0.5, 0.15), (0.55, 0.3), (0.6, 0.5)] {
        harness.hover_at(at(x, y));
        harness.run();
    }
    harness.event(egui::Event::PointerButton {
        pos: at(0.6, 0.5),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::ALT,
    });
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    assert_ne!(bands(&harness), before, "the stroke made bands");
    // A plain drag after it draws a box again: it changes no band.
    let after = bands(&harness);
    harness.hover_at(at(0.3, 0.9));
    harness.run();
    harness.drag_at(at(0.3, 0.9));
    harness.run();
    harness.hover_at(at(0.7, 0.8));
    harness.run();
    harness.drop_at(at(0.7, 0.8));
    harness.run();
    assert_eq!(bands(&harness), after, "a plain drag is a box");
}

/// A cut's slope (#1745): the wheel over its dot steps it, Alt+Shift+click steps it round, and the
/// column shows a Slope dial in the Gain's place.
#[test]
fn a_cuts_slope_follows_the_wheel_and_alt_shift_click() {
    let mut project = project();
    if let Some(eq) = project.channels[0].devices.last_mut()
        && let Some(param) = eq.params.iter_mut().find(|p| p.id == "a1Type")
    {
        param.value = 0.0;
    }
    let mut harness = window_with(project);
    assert_eq!(parameter(&harness, "a1Slope"), 1.0, "12 dB/octave at first");
    let dot = harness.get_by_label_contains("Band 1: ").rect().center();
    harness.hover_at(dot);
    harness.run();
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 2.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    assert_eq!(parameter(&harness, "a1Slope"), 3.0, "two notches up: 24 dB/octave");
    harness.get_by_label_contains("Band 1: ").click_modifiers(Modifiers::ALT | Modifiers::SHIFT);
    harness.run();
    assert_eq!(parameter(&harness, "a1Slope"), 4.0, "Alt+Shift+click: 30 dB/octave");
    harness.get_by_label_contains("Band 1: ").click();
    harness.run();
    assert!(harness.query_by_label("Band 1 Slope").is_some(), "the column's Slope dial");
    assert!(harness.query_by_label_contains("Band 1: Low Cut 30").is_some(), "the dot names its slope");
}

/// The window with a player, the EQ's clip opened and its devices showing, so listening reaches
/// an engine; and the engine's renderer, kept while the test runs.
fn window_with_a_player() -> (Harness<'static, App>, suhina_engine::Renderer) {
    window_with_a_player_for(eq_project())
}

/// [`window_with_a_player`] for `project`, whose first channel's first device is an EQ.
fn window_with_a_player_for(project: Project) -> (Harness<'static, App>, suhina_engine::Renderer) {
    let mut renderer =
        suhina_engine::Renderer::stopped(&project, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .expect("a renderer");
    let mut session = Session::new(project);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(SIZE)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    harness.get_by_label("Arrangement view").click();
    harness.run();
    crate::window::open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    (harness, renderer)
}

/// The strongest colour a circle outline painted around `at` has, to tell a dimmed dot.
fn ring_alpha_at(harness: &Harness<'static, App>, at: egui::Pos2) -> u8 {
    fn walk(shape: &egui::Shape, at: egui::Pos2, most: &mut u8) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, at, most)),
            egui::Shape::Circle(circle) if circle.center.distance(at) < 1.0 => {
                *most = (*most).max(circle.stroke.color.a()).max(circle.fill.a());
            }
            _ => {}
        }
    }
    let mut most = 0;
    harness.output().shapes.iter().for_each(|clipped| walk(&clipped.shape, at, &mut most));
    most
}

/// While a band is heard alone, the other bands' dots dim (#1745).
#[test]
fn the_other_bands_dim_while_one_is_heard() {
    let (mut harness, _renderer) = window_with_a_player();
    harness.get_by_label("Audition: while it is on, holding a band's dot plays that band alone").click();
    harness.run();
    let other = harness.get_by_label_contains("Band 2: ").rect().center();
    let before = ring_alpha_at(&harness, other);
    let held = harness.get_by_label_contains("Band 3: ").rect().center();
    harness.hover_at(held);
    harness.run();
    harness.drag_at(held);
    harness.run();
    let during = ring_alpha_at(&harness, other);
    assert!(during < before, "band 2's dot dims while band 3 is heard: {during} against {before}");
    harness.drop_at(held);
    harness.run();
    assert_eq!(ring_alpha_at(&harness, other), before, "let go, it is as it was");
}

/// Whether text `wanted` was painted in the last frame.
fn painted_text(harness: &Harness<'static, App>, wanted: &str) -> bool {
    fn walk(shape: &egui::Shape, wanted: &str) -> bool {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().any(|s| walk(s, wanted)),
            egui::Shape::Text(text) => text.galley.text() == wanted,
            _ => false,
        }
    }
    harness.output().shapes.iter().any(|clipped| walk(&clipped.shape, wanted))
}

/// Dragged up, a band's listen button raises the level the band is heard at, a tenth of a dB a
/// point, shown at the top of the range heard; sideways it moves the band, not its gain (#1745).
#[test]
fn a_listen_drag_up_raises_the_listening_level() {
    let (mut harness, _renderer) = window_with_a_player();
    let gain = parameter(&harness, "a3Gain");
    let dot = harness.get_by_label_contains("Band 3: ").rect().center();
    harness.hover_at(dot);
    harness.run();
    let listen = harness.get_by_label("Hold to hear band 3 alone; drag to move it while it plays").rect().center();
    harness.hover_at(listen);
    harness.run();
    harness.drag_at(listen);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(listen - vec2(0.0, 10.0 * step as f32));
        harness.run();
    }
    assert!(painted_text(&harness, "+6.0 dB"), "the level shows at the top of the range heard");
    harness.drop_at(listen - vec2(0.0, 60.0));
    harness.run();
    assert!((parameter(&harness, "a3Gain") - gain).abs() < 1e-9, "the band's gain is left as it was");
}

#[test]
fn delete_frees_the_bands_slot() {
    let mut harness = window();
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.get_by_label("Delete the band").click();
    harness.run();
    assert!(!parameter(&harness, "a3InUse").ge(&0.5), "band 3's slot is free");
    assert!(harness.query_by_label_contains("Band 3: ").is_none(), "its dot is gone");
    assert!(harness.query_by_label_contains("Band 4: ").is_some(), "the others keep their numbers");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(parameter(&harness, "a3InUse").ge(&0.5), "undo brings it back");
}

#[test]
fn the_placement_menu_places_the_band() {
    let mut harness = window();
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.get_by_label("Band 3 placement").click();
    harness.run();
    harness.get_by_label("Side").click();
    harness.run();
    assert_eq!(parameter(&harness, "a3Place"), 4.0, "the menu placed band 3 on the side");
}

#[test]
fn a_dots_drag_moves_its_bands_frequency_and_gain() {
    let mut harness = window();
    let before = (parameter(&harness, "a3Frequency"), parameter(&harness, "a3Gain"));
    let dot = harness.get_by_label_contains("Band 3: ").rect().center();
    harness.hover_at(dot);
    harness.run();
    harness.drag_at(dot);
    harness.run();
    for step in 1..=12 {
        harness.hover_at(dot + vec2(step as f32 * 6.0, step as f32 * 2.0));
        harness.run();
    }
    harness.drop_at(dot + vec2(72.0, 24.0));
    harness.run();
    let frequency = parameter(&harness, "a3Frequency");
    let gain = parameter(&harness, "a3Gain");
    assert!(frequency > before.0 * 2.0, "dragging right raised the frequency, {before:.0?} to {frequency:.0}");
    assert!(gain < before.1 - 1.0, "dragging down lowered the gain, {before:.1?} to {gain:.2}");
    // One undo takes the whole drag back.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!((parameter(&harness, "a3Frequency") - before.0).abs() < 1.0e-6, "undo takes the drag back");
}

#[test]
fn the_type_menu_sets_the_bands_type() {
    let mut harness = window();
    assert_eq!(parameter(&harness, "a1Type"), 1.0, "band 1 is a low shelf at the defaults");
    harness.get_by_label_contains("Band 1: ").click();
    harness.run();
    harness.get_by_label("Band 1 type").click();
    harness.run();
    harness.get_by_label("Low Cut").click();
    harness.run();
    assert_eq!(parameter(&harness, "a1Type"), 0.0, "the menu picked Low Cut");
    // A cut's menu lists its slopes too.
    harness.get_by_label("Band 1 type").click();
    harness.run();
    harness.get_by_label("96 dB/oct").click();
    harness.run();
    assert_eq!(parameter(&harness, "a1Slope"), 8.0, "the menu picked 96 dB/octave");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(parameter(&harness, "a1Type"), 1.0, "undo takes the slope and then the type back");
}

/// Renders the window with the EQ's panel showing to `target/ui-snapshots/eq-panel.png`,
/// `eq-panel-selected.png` (band 3 selected, its shape menu open) and `eq-panel-spectrum.png`
/// (the transport playing through the EQ, so the analyser's gray area shows behind the curve),
/// to look the display, the dots, the column and the analyser over. Needs a GPU
/// adapter, so it runs only when asked:
/// `cargo test -p suhina-ui --test main detail_eq_panel -- --ignored render_the_panel`.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_the_panel() {
    let mut harness = window();
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&folder).unwrap();
    let save = |harness: &mut Harness<'static, App>, name: &str| {
        let image = harness.render().expect("render failed");
        image.save(folder.join(name)).expect("save failed");
    };
    save(&mut harness, "eq-panel.png");
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.get_by_label("Band 3 type").click();
    harness.run();
    save(&mut harness, "eq-panel-selected.png");

    // With a real renderer playing through the EQ, the analyser's gray line behind the curve.
    let mut renderer = suhina_engine::Renderer::stopped(
        &eq_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .expect("a renderer");
    let mut session = Session::new(eq_project());
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size((1280.0, 900.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    crate::window::open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    save(&mut harness, "eq-panel-idle.png");
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    let mut block = [0.0f32; 2 * 256];
    for _ in 0..47 {
        renderer.process(&mut block);
    }
    harness.run_steps(2);
    save(&mut harness, "eq-panel-spectrum.png");
}

#[test]
fn a_dots_card_switches_its_band_and_deletes_it() {
    let mut harness = window();
    let was = parameter(&harness, "a3On");
    harness.get_by_label_contains("Band 3: ").hover();
    harness.run();
    assert!(harness.query_by_label_contains("Band 3 shape: ").is_some(), "the card shows the band's shape");
    // The pointer moves from the dot onto the card, and the card stays to be clicked.
    harness.get_by_label("Band 3 on or off").click();
    harness.run();
    assert_ne!(parameter(&harness, "a3On") >= 0.5, was >= 0.5, "the card's switch turns the band on or off");
    harness.get_by_label("Delete band 3").click();
    harness.run();
    assert!(parameter(&harness, "a3InUse") < 0.5, "the card's delete frees the band's slot");
    assert!(parameter(&harness, "a4InUse") >= 0.5, "the others stay");
}

#[test]
fn delete_with_a_band_selected_deletes_the_band_not_the_eq() {
    let mut harness = window();
    // Pressing band 3 selects it and picks the EQ as the selected device.
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    // The pointer leaves the panel: Delete reaches the window's keys, which would take the EQ.
    harness.hover_at(egui::pos2(5.0, 5.0));
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    let devices = &harness.state().session().unwrap().project().channels[0].devices;
    assert_eq!(devices.len(), 1, "the EQ stays");
    assert!(parameter(&harness, "a3InUse") < 0.5, "its selected band is gone");
    assert!(parameter(&harness, "a4InUse") >= 0.5, "the others stay");
}

/// A band pressed in the open strip picks the EQ as one pressed in the chain does: Delete and
/// the mute key then act on the EQ and its band, never on the clip the detail area shows.
#[test]
fn keys_after_a_press_in_the_strip_act_on_the_eq_not_the_clip() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    let clips = |harness: &Harness<'static, App>| {
        harness.state().session().unwrap().project().arrangement.lanes.iter().map(|l| l.clips.len()).sum::<usize>()
    };
    let before = clips(&harness);
    let dots: Vec<egui::Rect> = harness.query_all_by_label_contains("Band 3: ").map(|n| n.rect()).collect();
    let strip_dot = dots.iter().copied().max_by(|a, b| a.width().total_cmp(&b.width())).expect("band 3's dot");
    harness.hover_at(strip_dot.center());
    harness.run();
    harness.drag_at(strip_dot.center());
    harness.run();
    harness.drop_at(strip_dot.center());
    harness.run();
    harness.hover_at(egui::pos2(5.0, 5.0));
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(clips(&harness), before, "the clip stays");
    assert!(parameter(&harness, "a3InUse") < 0.5, "the band is gone");
    harness.key_press(Key::Num0);
    harness.run();
    assert!(
        !harness.state().session().unwrap().project().channels[0].devices[0].enabled,
        "the mute key turned the EQ off"
    );
}

/// A press on the strip's display where no band is picks the EQ too: the mute key turns the EQ
/// off, not the clip the detail area shows.
#[test]
fn the_mute_key_after_a_press_on_the_strips_background_turns_the_eq_off() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    let displays: Vec<egui::Rect> = harness.query_all_by_label("EQ response display").map(|n| n.rect()).collect();
    let strip = displays.iter().copied().max_by(|a, b| a.width().total_cmp(&b.width())).expect("the strip's display");
    let empty = egui::pos2(strip.left() + 40.0, strip.top() + 12.0);
    harness.hover_at(empty);
    harness.run();
    harness.drag_at(empty);
    harness.run();
    harness.drop_at(empty);
    harness.run();
    harness.hover_at(egui::pos2(5.0, 5.0));
    harness.run();
    harness.key_press(Key::Num0);
    harness.run();
    let project = harness.state().session().unwrap().project();
    assert!(!project.channels[0].devices[0].enabled, "the EQ is off");
    let muted = project.arrangement.lanes.iter().flat_map(|l| &l.clips).filter(|c| !c.enabled).count();
    assert_eq!(muted, 0, "no clip was muted");
}

/// With the devices on show and the EQ selected, a click on a clip gives the mute key back to
/// the clip: it turns the clip off, not the EQ that stays selected.
#[test]
fn the_mute_key_after_a_click_on_a_clip_turns_the_clip_off_not_the_device() {
    let mut harness = window();
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.get_by_label(CLIP).click();
    harness.run();
    harness.key_press(Key::Num0);
    harness.run();
    let project = harness.state().session().unwrap().project();
    assert!(project.channels[0].devices[0].enabled, "the EQ stays on");
    let off = project.arrangement.lanes.iter().flat_map(|l| &l.clips).filter(|c| !c.enabled).count();
    assert_eq!(off, 1, "the clip is off");
}

/// A pick in a menu the strip opened keeps the keys with the EQ: Delete after it deletes the
/// band, not the clip the detail area shows.
#[test]
fn a_menu_the_strip_opened_keeps_the_keys_with_the_eq() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    let clips = |harness: &Harness<'static, App>| {
        harness.state().session().unwrap().project().arrangement.lanes.iter().map(|l| l.clips.len()).sum::<usize>()
    };
    let before = clips(&harness);
    let dots: Vec<egui::Rect> = harness.query_all_by_label_contains("Band 3: ").map(|n| n.rect()).collect();
    let strip_dot = dots.iter().copied().max_by(|a, b| a.width().total_cmp(&b.width())).expect("band 3's dot");
    harness.hover_at(strip_dot.center());
    harness.run();
    harness.drag_at(strip_dot.center());
    harness.run();
    harness.drop_at(strip_dot.center());
    harness.run();
    harness.event(egui::Event::PointerButton {
        pos: strip_dot.center(),
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.event(egui::Event::PointerButton {
        pos: strip_dot.center(),
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.run();
    harness.get_by_label("Copy").click();
    harness.run();
    harness.hover_at(egui::pos2(5.0, 5.0));
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(clips(&harness), before, "the clip stays");
    assert!(parameter(&harness, "a3InUse") < 0.5, "the band is gone");
}

/// The demo project with a Utility, then the EQ, on Drums' channel.
fn project_with_a_utility_first() -> Project {
    let mut project = suhina_ui::demo::demo_project();
    let mut utility = eq_device();
    utility.name = "Utility".into();
    utility.kind = DeviceKind::Builtin("utility".into());
    utility.params = vec![DeviceParam::new("gain", -3.0)];
    project.channels[0].devices.push(utility);
    project.channels[0].devices.push(eq_device());
    project
}

/// A parameter of the EQ, the channel's last device.
fn last_parameter(harness: &Harness<'static, App>, id: &str) -> f64 {
    let devices = &harness.state().session().unwrap().project().channels[0].devices;
    devices.last().and_then(|d| d.params.iter().find(|p| p.id == id)).map_or(f64::NAN, |p| p.value)
}

fn device_names(harness: &Harness<'static, App>) -> Vec<String> {
    harness.state().session().unwrap().project().channels[0].devices.iter().map(|d| d.name.clone()).collect()
}

/// One route decides what Delete takes, the window's (#1747): with another device picked, the
/// pointer resting over an EQ that has a band selected, Delete takes that device alone and the
/// EQ keeps its band.
#[test]
fn delete_over_an_eq_takes_the_picked_device_alone() {
    let mut harness = window_with(project_with_a_utility_first());
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.get_by_label("Device Utility").click();
    harness.run();
    harness.hover_at(harness.get_by_label_contains("Band 4: ").rect().center());
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(device_names(&harness), ["EQ"], "the Utility went");
    assert!(last_parameter(&harness, "a3InUse") >= 0.5, "the EQ's band stays");
}

/// A band picked from the column, not its dot, picks its EQ again after another device was
/// picked, so Delete then frees the band and leaves the other device.
#[test]
fn a_band_picked_from_the_column_picks_its_eq_for_delete() {
    let mut harness = window_with(project_with_a_utility_first());
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.get_by_label("Device Utility").click();
    harness.run();
    harness.get_by_label("Next band").click();
    harness.run();
    harness.hover_at(egui::pos2(5.0, 5.0));
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(device_names(&harness), ["Utility", "EQ"], "both devices stay");
    let freed = (1..=24).filter(|n| last_parameter(&harness, &format!("a{n}InUse")) < 0.5).count();
    let defaults = eq_device().params.iter().filter(|p| p.id.ends_with("InUse") && p.value < 0.5).count();
    assert_eq!(freed, defaults + 1, "one band was freed");
}

/// Delete walks the bands one by one; once the last one is gone, the next Delete holds back
/// rather than taking the EQ, until the EQ is picked again (#1747).
#[test]
fn delete_after_the_last_band_holds_back_until_the_eq_is_picked_again() {
    let mut project = project();
    for param in &mut project.channels[0].devices[0].params {
        if param.id.ends_with("InUse") {
            param.value = if param.id == "a3InUse" { 1.0 } else { 0.0 };
        }
    }
    let mut harness = window_with(project);
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.hover_at(egui::pos2(5.0, 5.0));
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(parameter(&harness, "a3InUse") < 0.5, "the last band went");
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(device_names(&harness), ["EQ"], "a Delete once too often keeps the EQ");
    harness.get_by_label("Device EQ").click();
    harness.run();
    harness.hover_at(egui::pos2(5.0, 5.0));
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(device_names(&harness).is_empty(), "picked again, Delete takes the EQ");
}

#[test]
fn a_new_eq_starts_with_adaptive_q_off() {
    assert_eq!(suhina_device_registry::new_device_params("eq"), &[("adaptiveQ", 0.0)]);
    let info = suhina_device_registry::info("eq").unwrap();
    let default = info.params.iter().find(|p| p.id == "adaptiveQ").map(|p| p.default);
    assert_eq!(default, Some(1.0), "a project without the value keeps the sound it had");
}

#[test]
fn a_click_where_two_dots_meet_picks_the_band_that_is_on() {
    // A new EQ's band 4 (on) and band 7 (off) both sit at 5 kHz and 0 dB.
    let mut harness = window();
    harness.get_by_label_contains("Band 4: ").click();
    harness.run();
    assert!(harness.query_by_label("Band 4 Frequency").is_some(), "band 4 is selected, not band 7");
}

#[test]
fn ctrl_click_selects_several_bands_and_delete_removes_them_together() {
    let mut harness = window();
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    // Ctrl (Cmd) held over the click, as a hand holds it: down a frame before, up a frame after.
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.run();
    harness.get_by_label_contains("Band 2: ").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    assert!(harness.query_by_label("Band 2 Frequency").is_some(), "the column follows the band clicked last");
    harness.get_by_label("Delete the band").click();
    harness.run();
    assert!(!parameter(&harness, "a3InUse").ge(&0.5), "band 3 is gone");
    assert!(!parameter(&harness, "a2InUse").ge(&0.5), "band 2 went with it");
    assert!(parameter(&harness, "a4InUse").ge(&0.5), "a band not selected stays");
    // One undo brings both back.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(parameter(&harness, "a3InUse").ge(&0.5) && parameter(&harness, "a2InUse").ge(&0.5));
}

#[test]
fn a_typed_frequency_moves_the_band() {
    let mut harness = window();
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.get_by_label("Band 3 Frequency").click();
    harness.run();
    harness.event(egui::Event::Text("6k3".into()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!((parameter(&harness, "a3Frequency") - 6300.0).abs() < 0.5, "6k3 is 6.3 kHz");
    harness.get_by_label("Band 3 Frequency").click();
    harness.run();
    harness.event(egui::Event::Text("A4".into()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!((parameter(&harness, "a3Frequency") - 440.0).abs() < 0.01, "A4 is 440 Hz");
}

#[test]
fn a_split_makes_a_left_and_right_pair() {
    let mut harness = window();
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.get_by_label("Band 3 placement").click();
    harness.run();
    harness.get_by_label("Split into L/R").click();
    harness.run();
    assert_eq!(parameter(&harness, "a3Place"), 1.0, "band 3 is the left");
    assert!(parameter(&harness, "a9InUse").ge(&0.5), "its copy took the first free slot");
    assert_eq!(parameter(&harness, "a9Place"), 2.0, "and is the right");
    assert_eq!(parameter(&harness, "a9Frequency"), parameter(&harness, "a3Frequency"));
    assert_eq!(parameter(&harness, "a9Type"), parameter(&harness, "a3Type"));
}

#[test]
fn the_dynamics_button_makes_a_band_dynamic_and_shows_its_dials() {
    let mut harness = window();
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    assert_eq!(parameter(&harness, "a3Mode"), 0.0, "Static at the defaults");
    harness.get_by_label("Band 3 mode").click();
    harness.run();
    harness.get_by_label("Dynamic").click();
    harness.run();
    assert_eq!(parameter(&harness, "a3Mode"), 1.0, "the click made band 3 Dynamic");
    for field in ["Range", "Threshold", "Attack"] {
        assert!(harness.query_by_label(&format!("Band 3 {field}")).is_some(), "the dynamics' {field}");
    }
    harness.get_by_label("Band 3 mode").click();
    harness.run();
    harness.get_by_label("Spectral").click();
    harness.run();
    assert_eq!(parameter(&harness, "a3Mode"), 2.0, "the Spectral button");
    assert!(harness.query_by_label("Band 3 Detail").is_some(), "a spectral band shows its Detail");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(parameter(&harness, "a3Mode"), 1.0, "undo takes the mode back");
}

/// The mode's menu switches a band's automatic threshold and times, its free detector range, and
/// a Spectral band's tilt and Soft way. A value the band does not use reads "Auto" or "Soft", a
/// free range adds its Low and High dials, and the column pages through the dials it has no room
/// for (#1746).
#[test]
fn the_mode_menu_switches_the_dynamics_settings() {
    let mut harness = window();
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    let pick = |harness: &mut Harness<'static, App>, entry: &str| {
        harness.get_by_label("Band 3 mode").click();
        harness.run();
        harness.get_by_label(entry).click();
        harness.run();
    };
    pick(&mut harness, "Dynamic");
    pick(&mut harness, "Auto threshold");
    assert_eq!(parameter(&harness, "a3AutoThreshold"), 1.0);
    assert_eq!(harness.get_by_label("Band 3 Threshold").value().as_deref(), Some("Auto"));
    pick(&mut harness, "Auto attack and release");
    assert_eq!(parameter(&harness, "a3AutoTimes"), 1.0);
    assert_eq!(harness.get_by_label("Band 3 Attack").value().as_deref(), Some("Auto"));
    pick(&mut harness, "Free detector range");
    assert_eq!(parameter(&harness, "a3Detector"), 1.0);
    // Range, Threshold and Attack on the first page; Release, Low and High on the second.
    assert!(harness.query_by_label("Band 3 Detector Low").is_none());
    harness.get_by_label("Band 3 dynamics").click();
    harness.run();
    assert!(harness.query_by_label("Band 3 Detector Low").is_some(), "the second page");
    assert!(harness.query_by_label("Band 3 Detector High").is_some());
    harness.get_by_label("Band 3 dynamics").click();
    harness.run();
    assert!(harness.query_by_label("Band 3 Frequency").is_some(), "then back to the main dials");
    pick(&mut harness, "Spectral");
    pick(&mut harness, "Soft");
    assert_eq!(parameter(&harness, "a3Soft"), 1.0);
    pick(&mut harness, "Tilt");
    assert_eq!(parameter(&harness, "a3Tilt"), 0.0, "the tilt, on at first, goes off");
}

/// The settings page sets the Spectral bands' way and resolution, the device's own parameters,
/// each choice an undo step (#1746).
#[test]
fn the_settings_page_sets_the_spectral_way_and_resolution() {
    let mut harness = window();
    harness.get_by_label("Settings").click();
    harness.run();
    assert_eq!(parameter(&harness, "spectralWay"), 2.0, "Linear Phase at first");
    harness.get_by_label("Spectral way: Look-ahead").click();
    harness.run();
    assert_eq!(parameter(&harness, "spectralWay"), 1.0);
    harness.get_by_label("Spectral resolution: 4096 points").click();
    harness.run();
    assert_eq!(parameter(&harness, "spectralResolution"), 2.0);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(parameter(&harness, "spectralResolution"), 1.0, "undo takes the resolution back");
}

/// A double-click on the display with `modifiers` held, as a hand presses them.
fn double_click_with(harness: &mut Harness<'static, App>, at: egui::Pos2, modifiers: Modifiers) {
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.hover_at(at);
    harness.run();
    for _ in 0..2 {
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            });
            harness.run();
        }
    }
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
}

/// A double-click with Alt makes a Dynamic band and with Alt and Shift a Spectral one, its
/// dynamics shown; a cut made so stays Static (#1746).
#[test]
fn a_band_made_with_alt_is_dynamic_and_with_alt_shift_spectral() {
    let mut harness = window();
    let display = harness.get_by_label("EQ response display").rect();
    let at = |x: f32, y: f32| display.min + vec2(display.width() * x, display.height() * y);
    double_click_with(&mut harness, at(0.5, 0.3), Modifiers::ALT);
    assert!(parameter(&harness, "a9InUse") >= 0.5, "band 9 is made");
    assert_eq!(parameter(&harness, "a9Mode"), 1.0, "Dynamic with Alt");
    assert!(harness.query_by_label("Band 9 Range").is_some(), "its dynamics show");
    double_click_with(&mut harness, at(0.65, 0.3), Modifiers::ALT | Modifiers::SHIFT);
    assert_eq!(parameter(&harness, "a10Mode"), 2.0, "Spectral with Alt and Shift");
    double_click_with(&mut harness, at(0.02, 0.5), Modifiers::ALT);
    assert_eq!(parameter(&harness, "a11Type"), 0.0, "a low cut at the far left");
    assert_eq!(parameter(&harness, "a11Mode"), 0.0, "which stays Static");
}

/// The listen button's own menu picks what a band heard alone plays, and the switch then carries
/// its mark; the mode's menu holds the modes and a Dynamic band's switches, nothing of listening
/// (#1746).
#[test]
fn the_listen_menu_picks_what_a_band_heard_alone_plays() {
    let mut harness = window();
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.get_by_label("Band 3 mode").click();
    harness.run();
    assert!(harness.query_by_label("Auto threshold").is_none(), "a Static band's menu has no dynamics");
    harness.get_by_label("Dynamic").click();
    harness.run();
    harness.get_by_label("Band 3 mode").click();
    harness.run();
    assert!(harness.query_by_label("Auto threshold").is_some(), "a Dynamic band's switches");
    assert!(harness.query_by_label("Tilt").is_none(), "Tilt is a Spectral band's");
    assert!(harness.query_by_label("What it removes (Delta)").is_none(), "listening is not the mode's");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!painted_text(&harness, "Δ"), "no mark while it plays the range");
    harness.get_by_label("Listen to").click();
    harness.run();
    harness.get_by_label("What it removes (Delta)").click();
    harness.run();
    assert!(painted_text(&harness, "Δ"), "the listen switch's mark");
    harness.get_by_label("Listen to").click();
    harness.run();
    harness.get_by_label("What its detector hears").click();
    harness.run();
    assert!(painted_text(&harness, "D") && !painted_text(&harness, "Δ"));
}

/// The frame's meter monitor, as the EQ panels read it.
fn monitor(harness: &Harness<'static, App>) -> std::sync::Arc<suhina_engine::MeterMonitor> {
    harness
        .ctx
        .data(|d| d.get_temp::<std::sync::Arc<suhina_engine::MeterMonitor>>(egui::Id::unique("eq-spectrum")))
        .expect("the frame carries the player's meter monitor")
}

const ANALYSER: &str = "Show the spectrum; right-click for its settings";

/// A right click on the analyser's switch opens its settings in a popup over the display, which
/// stays open while its choices are clicked; its Input switch has the engine append the EQ's
/// input to the input ring while the transport plays (#1745).
#[test]
fn the_analysers_popup_switches_the_input_spectrum_on() {
    let (mut harness, mut renderer) = window_with_a_player();
    assert!(harness.query_by_label("Analyser spectrum: Input").is_none(), "no settings before the right click");
    harness.get_by_label(ANALYSER).click_secondary();
    harness.run();
    harness.get_by_label("Analyser spectrum: Input").click();
    harness.run();
    harness.get_by_label("Analyser resolution: 2048 points").click();
    harness.run();
    assert!(harness.query_by_label("Analyser range: 90 dB").is_some(), "the popup stays open");
    assert!(monitor(&harness).spectrum().input_samples(TrackId(1), 0).is_none(), "nothing played yet");
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    let mut block = [0.0f32; 2 * 256];
    for _ in 0..8 {
        renderer.process(&mut block);
    }
    harness.run_steps(2);
    let (_, valid) = monitor(&harness).spectrum().input_samples(TrackId(1), 0).expect("the EQ's input ring");
    assert!(valid >= 8 * 256, "the engine appended the input of every block: {valid}");
}

/// Drums' EQ first, and a second EQ on another track: the external spectrum's choice; the second
/// EQ's track, its index and its name in the settings.
fn two_eqs() -> (Project, TrackId, usize, String) {
    let mut project = eq_project();
    let first = project.channels[0].id;
    let other = project
        .tracks
        .iter()
        .find(|t| t.channel.is_some_and(|c| c != first) && !t.folder)
        .cloned()
        .expect("another track with a channel");
    let channel = project.channels.iter_mut().find(|c| Some(c.id) == other.channel).expect("its channel");
    let mut eq = eq_device();
    eq.name = "EQ Two".into();
    channel.devices.push(eq);
    let index = channel.devices.len() - 1;
    (project, other.id, index, format!("{} · EQ Two", other.name))
}

/// The External row steps to another track's EQ: the external row of the spectrum rings watches
/// it, so its output is drawn as an outline over the panel's own (#1745).
#[test]
fn the_analysers_external_spectrum_watches_another_eq() {
    let (project, other, device, name) = two_eqs();
    let (mut harness, _renderer) = window_with_a_player_for(project);
    harness.get_by_label(ANALYSER).click_secondary();
    harness.run();
    assert!(harness.query_by_label("Analyser external: None").is_some());
    assert!(monitor(&harness).spectrum().appended(other, device).is_none(), "nothing watches it yet");
    harness.get_by_label("Analyser external: next").click();
    harness.run();
    assert!(harness.query_by_label(&format!("Analyser external: {name}")).is_some(), "the other EQ is chosen");
    assert!(monitor(&harness).spectrum().appended(other, device).is_some(), "the external row watches it");
    harness.get_by_label("Analyser external: next").click();
    harness.run();
    assert!(harness.query_by_label("Analyser external: None").is_some(), "around to None");
}

/// In the strip, a right click on the analyser's switch opens its settings at the display's
/// right, and another closes it (#1745); in a strip too low for its rows they go on in columns
/// beside, every one inside the display, none past its bottom.
#[test]
fn the_strips_analyser_settings_are_a_column_at_the_displays_right() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    harness.get_by_label(ANALYSER).click_secondary();
    harness.run();
    let display = harness.get_by_label("EQ response display").rect();
    for label in
        ["Analyser spectrum: Output", "Analyser range: 120 dB", "Analyser freeze: Off", "Analyser external: None"]
    {
        let row = harness.get_by_label(label).rect();
        assert!(display.contains_rect(row), "{label}: {row:?} in {display:?}");
    }
    let range = harness.get_by_label("Analyser range: 120 dB").rect();
    assert!(range.right() <= display.right() - 6.0, "{range:?} in {display:?}");
    harness.get_by_label("Analyser range: 120 dB").click();
    harness.run();
    assert!(harness.query_by_label("Analyser range: 120 dB").is_some(), "the column stays open");
    harness.get_by_label(ANALYSER).click_secondary();
    harness.run();
    assert!(harness.query_by_label("Analyser range: 120 dB").is_none(), "a second right click closes it");
}

/// A playing EQ's compact panel, with Dynamic and Spectral bands and the analyser on, draws its
/// frame within a budget of triangle indices: the analyser at most a point to a pixel, not its
/// thousand smoothed points, so a few open EQs stay far from what the graphics card's staging
/// buffers take (#1745).
#[test]
fn a_playing_eqs_panel_draws_within_its_budget() {
    let mut project = eq_project();
    for (band, mode) in [(3, 2.0), (4, 2.0), (2, 1.0)] {
        for (field, value) in [("Mode", mode), ("Range", -12.0)] {
            let id = format!("a{band}{field}");
            if let Some(param) = project.channels[0]
                .devices
                .iter_mut()
                .find(|d| d.name == "EQ")
                .and_then(|d| d.params.iter_mut().find(|p| p.id == id))
            {
                param.value = value;
            }
        }
    }
    let (mut harness, mut renderer) = window_with_a_player_for(project);
    harness.state_mut().projects_mut().set_implicit_tones(true);
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    let display = harness.get_by_label("EQ response display").rect().expand(16.0);
    let mut block = [0.0f32; 2 * 256];
    let mut most = 0;
    for _ in 0..20 {
        for _ in 0..8 {
            renderer.process(&mut block);
        }
        harness.step();
        let shapes = harness.output().shapes.clone();
        let indices: usize = harness
            .ctx
            .tessellate(shapes, harness.ctx.pixels_per_point())
            .iter()
            .filter(|p| display.contains_rect(p.clip_rect))
            .map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(mesh) => mesh.indices.len(),
                egui::epaint::Primitive::Callback(_) | egui::epaint::Primitive::Clear(_) => 0,
            })
            .sum();
        most = most.max(indices);
    }
    assert!(most > 10_000, "the panel drew its analyser and curves: {most} indices");
    assert!(most < 45_000, "the panel's frame takes {most} indices");
}

/// The bands in use, by number.
fn bands_in_use(harness: &Harness<'static, App>) -> Vec<usize> {
    (1..=24).filter(|n| parameter(harness, &format!("a{n}InUse")) >= 0.5).collect()
}

/// The clips in the Arrangement, all lanes together.
fn clip_count(harness: &Harness<'static, App>) -> usize {
    harness.state().session().unwrap().project().arrangement.lanes.iter().map(|l| l.clips.len()).sum()
}

/// Band 3 pressed (it is selected and its EQ has the keys), then the pointer away from the panel.
fn select_band_3(harness: &mut Harness<'static, App>) {
    harness.get_by_label_contains("Band 3: ").click();
    harness.run();
    harness.hover_at(egui::pos2(5.0, 5.0));
    harness.run();
}

/// With a band selected, Ctrl+X cuts the band, not the EQ or the clip, and Ctrl+V pastes it back,
/// as the piano roll's keys act on its notes.
#[test]
fn ctrl_x_cuts_the_selected_band_and_ctrl_v_pastes_it() {
    let mut harness = window();
    let (before, clips) = (bands_in_use(&harness), clip_count(&harness));
    select_band_3(&mut harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    assert_eq!(harness.state().session().unwrap().project().channels[0].devices.len(), 1, "the EQ stays");
    assert_eq!(clip_count(&harness), clips, "the clips stay");
    assert!(parameter(&harness, "a3InUse") < 0.5, "band 3 is cut");
    let frequency = parameter(&harness, "a3Frequency");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    assert_eq!(bands_in_use(&harness), before, "pasted into the free slot 3");
    assert!((parameter(&harness, "a3Frequency") - frequency).abs() < 1e-9, "as it was");
}

/// With a band selected, Ctrl+D copies the band, not the EQ; Ctrl+A selects every band, so
/// Delete then takes them all and leaves the EQ.
#[test]
fn ctrl_d_duplicates_the_band_and_ctrl_a_selects_every_band() {
    let mut harness = window();
    let before = bands_in_use(&harness);
    select_band_3(&mut harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::D);
    harness.run();
    assert_eq!(harness.state().session().unwrap().project().channels[0].devices.len(), 1, "one EQ");
    assert_eq!(bands_in_use(&harness).len(), before.len() + 1, "one band more");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(bands_in_use(&harness).is_empty(), "every band is gone");
    assert_eq!(harness.state().session().unwrap().project().channels[0].devices.len(), 1, "the EQ stays");
}

/// With the EQ's expanded panel open and pressed where no band is, the edit keys have nothing to
/// act on: Ctrl+X, Ctrl+D and Delete leave the EQ and the clip as they are.
#[test]
fn the_expanded_eqs_edit_keys_reach_nothing_behind_it() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    let displays: Vec<egui::Rect> = harness.query_all_by_label("EQ response display").map(|n| n.rect()).collect();
    let strip = displays.iter().copied().max_by(|a, b| a.width().total_cmp(&b.width())).expect("the strip's display");
    let empty = egui::pos2(strip.left() + 40.0, strip.top() + 12.0);
    harness.hover_at(empty);
    harness.run();
    harness.drag_at(empty);
    harness.run();
    harness.drop_at(empty);
    harness.run();
    harness.hover_at(egui::pos2(5.0, 5.0));
    harness.run();
    let (bands, clips) = (bands_in_use(&harness), clip_count(&harness));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::D);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(harness.state().session().unwrap().project().channels[0].devices.len(), 1, "one EQ");
    assert_eq!(clip_count(&harness), clips, "the clips stay");
    assert_eq!(bands_in_use(&harness), bands, "no band was selected, none is taken");
}

/// The arrow beside the analyser's switch opens its settings with a plain click, in the compact
/// panel and in the strip, as the right click on the switch does.
#[test]
fn the_arrow_beside_the_analyser_opens_its_settings() {
    let mut harness = window();
    assert!(harness.query_by_label("Analyser range: 90 dB").is_none());
    harness.get_by_label("Analyser settings").click();
    harness.run();
    assert!(harness.query_by_label("Analyser range: 90 dB").is_some(), "the compact panel's popup");
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    harness.get_by_label("Analyser settings").click();
    harness.run();
    assert!(harness.query_by_label("Analyser range: 90 dB").is_some(), "the strip's column");
    harness.get_by_label("Analyser settings").click();
    harness.run();
    assert!(harness.query_by_label("Analyser range: 90 dB").is_none(), "a second click closes it");
}

/// A click on the External row's name lists None and the other EQs; picking one watches it, as
/// the arrows do, with the analyser's settings left open (#1745).
#[test]
fn the_external_rows_list_picks_another_eq() {
    let (project, other, device, name) = two_eqs();
    let (mut harness, _renderer) = window_with_a_player_for(project);
    harness.get_by_label("Analyser settings").click();
    harness.run();
    harness.get_by_label("Analyser external: None").click();
    harness.run();
    harness.get_by_label(&name).click();
    harness.run();
    assert!(monitor(&harness).spectrum().appended(other, device).is_some(), "the external row watches it");
    assert!(harness.query_by_label(&format!("Analyser external: {name}")).is_some(), "the settings stay open");
}

/// With the EQ's expanded panel open, a band selected in it, a pick of the EQ in the chain (its
/// panel's header) gives the edit keys back to the devices: Ctrl+X cuts the EQ, as for any device,
/// without closing the expanded panel first.
#[test]
fn a_pick_in_the_chain_gives_the_expanded_eqs_keys_back_to_the_devices() {
    let mut harness = window();
    harness.get_by_label("Expand EQ").click();
    harness.run();
    select_band_3(&mut harness);
    // A click on the panel's header in the chain, by its name: the device, not its display.
    let panel = harness.get_by_label("Device EQ").rect();
    let header = egui::pos2(panel.center().x, panel.top() + 6.0);
    harness.hover_at(header);
    harness.run();
    harness.drag_at(header);
    harness.run();
    harness.drop_at(header);
    harness.run();
    harness.hover_at(egui::pos2(5.0, 5.0));
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    assert_eq!(harness.state().session().unwrap().project().channels[0].devices.len(), 0, "Ctrl+X cut the EQ");
}
