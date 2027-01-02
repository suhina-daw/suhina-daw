// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Launcher view's channel strip in the window: what each mixer height shows, resizing it from
//! its top edge, the fader (one undo step, a double-click for 0 dB), the output dropdown and the
//! device list
//! (`docs/spec/ui-session-view.md` › Mixer); the detail area's two layouts; and the setting that
//! turns off making a clip with a double-click.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers outside #[test] functions

use egui::{Key, Modifiers, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use suhina_engine::model::{Device, DeviceKind, Extensions};
use suhina_session::Session;
use suhina_ui::demo::demo_project;
use suhina_ui::session::mixer_strip::{DEVICES_AT, FADER_AT, NAME_AT, OUTPUT_AT, PAN_AT, SENDS_AT};
use suhina_ui::settings::Settings;
use suhina_ui::settings::view_settings::{DetailLayout, MIXER_HEIGHTS};
use suhina_ui::{App, kit::theme};

const SIZE: (f32, f32) = (1280.0, 900.0);

/// The demo project with two devices on Drums, the second one off.
fn project() -> suhina_engine::model::Project {
    let mut project = demo_project();
    for (name, enabled) in [("Utility", true), ("Limiter", false)] {
        project.channels[0].devices.push(Device {
            instrument: false,
            inputs: Vec::new(),
            id: Default::default(),
            name: name.into(),
            kind: DeviceKind::Builtin(name.to_lowercase()),
            enabled,
            state: None,
            params: Vec::new(),
            hidden_params: Vec::new(),
            knob_params: Vec::new(),
            automation: Vec::new(),
            clip_host: false,
            extensions: Extensions::default(),
        });
    }
    project
}

/// The window with the project, `settings` applied, frames close enough for a double-click.
fn window_with(settings: Settings, browser: bool) -> Harness<'static, App> {
    let mut app = App::new();
    app.set_browser_open(browser);
    app.set_session(Session::new(project()), &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(SIZE)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    harness
}

fn window_at(height: f32) -> Harness<'static, App> {
    let mut settings = Settings::default();
    settings.view.mixer_height = height as u32;
    window_with(settings, false)
}

#[test]
fn the_insert_switch_bypasses_the_device_without_opening_it() {
    let mut harness = window_at(350.0);
    let switch = harness.get_by_label("Bypass Utility on Drums");
    assert!(switch.rect().right() <= harness.get_by_label("Show Utility on Drums").rect().left());
    switch.click();
    harness.run();
    assert!(!harness.state().session().unwrap().project().channels[0].devices[0].enabled);
    harness.get_by_label("Enable Utility on Drums").click();
    harness.run();
    assert!(harness.state().session().unwrap().project().channels[0].devices[0].enabled);
}

/// Which parts Drums' strip shows.
fn parts(harness: &Harness<'static, App>) -> Vec<&'static str> {
    let mut shown = Vec::new();
    if harness.query_by_label("Drums strip").is_some() {
        shown.push("name");
    }
    if harness.query_by_label_contains("Drums strip output:").is_some() {
        shown.push("output");
    }
    if harness.query_by_label("Show Utility on Drums").is_some() {
        shown.push("devices");
    }
    if harness.query_by_label("Drums send to A Reverb").is_some() {
        shown.push("sends");
    }
    if harness.query_by_label("Drums pan").is_some() {
        shown.push("pan");
    }
    let volume = harness.get_by_label("Drums volume").rect().height();
    shown.push(if volume > 40.0 { "fader" } else { "compact" });
    if harness.query_by_label_contains("Drums level:").is_some() {
        shown.push("meter");
    }
    shown
}

fn volume(harness: &Harness<'static, App>) -> f64 {
    harness.state().session().map_or(f64::NAN, |s| s.project().channels[0].volume)
}

#[test]
fn each_mixer_height_shows_its_parts_and_the_toggles_are_always_there() {
    let least = MIXER_HEIGHTS.0 as f32;
    let steps: [(f32, &[&str]); 8] = [
        (least, &["compact"]),
        (FADER_AT - 1.0, &["compact"]),
        (FADER_AT, &["fader", "meter"]),
        (PAN_AT, &["pan", "fader", "meter"]),
        (SENDS_AT, &["sends", "pan", "fader", "meter"]),
        (NAME_AT, &["name", "sends", "pan", "fader", "meter"]),
        (OUTPUT_AT, &["name", "output", "sends", "pan", "fader", "meter"]),
        (DEVICES_AT, &["name", "output", "devices", "sends", "pan", "fader", "meter"]),
    ];
    for (height, expected) in steps {
        let harness = window_at(height);
        assert_eq!(parts(&harness), expected, "at {height} px");
        for always in ["Turn Drums off", "Solo Drums", "Cue Drums"] {
            assert!(harness.query_by_label_contains(always).is_some(), "{always} at {height} px");
        }
        assert!(harness.query_by_label_contains("Arm Drums").is_some(), "arm at {height} px");
    }
}

#[test]
fn the_default_height_shows_the_whole_strip_but_the_device_list() {
    let harness = window_with(Settings::default(), false);
    assert_eq!(parts(&harness), ["name", "sends", "pan", "fader", "meter"]);
    // The fader and its meter stand side by side, the same height.
    let fader = harness.get_by_label("Drums volume").rect();
    let meter = harness.get_by_label_contains("Drums level:").rect();
    assert!(meter.right() < fader.left() && (meter.bottom() - fader.bottom()).abs() < 1.0, "{fader:?} {meter:?}");
}

#[test]
fn the_mixers_top_edge_resizes_it_saves_the_height_and_a_double_click_gives_the_default_back() {
    let mut harness = window_with(Settings::default(), false);
    let edge = harness.get_by_label("Mixer height").rect().center();
    // Up by 100 points: the device list shows.
    harness.drag_at(edge);
    harness.run_steps(1);
    for step in 1..=10 {
        harness.hover_at(edge - vec2(0.0, step as f32 * 10.0));
        harness.run_steps(1);
    }
    harness.drop_at(edge - vec2(0.0, 100.0));
    harness.run();
    assert_eq!(harness.state().settings().view.mixer_height, MIXER_HEIGHTS.1 + 100);
    assert!(parts(&harness).contains(&"devices"));

    // Far down: the least height, the compact volume.
    let edge = harness.get_by_label("Mixer height").rect().center();
    harness.drag_at(edge);
    harness.run_steps(1);
    harness.hover_at(edge + vec2(0.0, 600.0));
    harness.run_steps(1);
    harness.drop_at(edge + vec2(0.0, 600.0));
    harness.run();
    assert_eq!(harness.state().settings().view.mixer_height, MIXER_HEIGHTS.0);
    assert_eq!(parts(&harness), ["compact"]);

    // Far up: it stops under the stop row of the last scene, every slot still in view.
    let edge = harness.get_by_label("Mixer height").rect().center();
    harness.drag_at(edge);
    harness.run_steps(1);
    harness.hover_at(Pos2::new(edge.x, 0.0));
    harness.run_steps(1);
    harness.drop_at(Pos2::new(edge.x, 0.0));
    harness.run();
    let stop = harness.get_by_label("Stop Drums").rect();
    let edge = harness.get_by_label("Mixer height").rect().center();
    assert!(edge.y >= stop.bottom() && edge.y <= stop.bottom() + 4.0, "{edge:?} under {stop:?}");

    // A double-click on the edge: the default height again.
    let ready = harness.ctx.input(|i| i.time) + 1.0;
    while harness.ctx.input(|i| i.time) < ready {
        harness.step();
    }
    for _ in 0..2 {
        harness.hover_at(edge);
        harness.drag_at(edge);
        harness.drop_at(edge);
        harness.step();
    }
    harness.run();
    assert_eq!(harness.state().settings().view.mixer_height, MIXER_HEIGHTS.1);
}

#[test]
fn a_fader_drag_is_one_undo_step_and_a_double_click_resets_it_to_0_db() {
    let mut harness = window_with(Settings::default(), false);
    let fader = harness.get_by_label("Drums volume").rect().center();
    harness.hover_at(fader);
    harness.run_steps(1);
    harness.drag_at(fader);
    harness.run_steps(1);
    // Down lowers the volume, the cap moving as far as the pointer.
    for down in [3.0, 6.0, 12.0] {
        harness.hover_at(fader + vec2(0.0, down));
        harness.run_steps(1);
    }
    harness.drop_at(fader + vec2(0.0, 12.0));
    harness.run();
    let lowered = volume(&harness);
    assert!(lowered < 0.95 && lowered > 0.1, "lower, not silent: {lowered}");

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(volume(&harness), 1.0, "one undo takes the whole drag back");
    assert!(harness.state().session().is_some_and(|s| !s.can_undo()));

    // Lowered again by the wheel, then a double-click: 0 dB.
    harness
        .state_mut()
        .projects_mut()
        .execute("track.setVolume", &serde_json::json!({ "tracks": [1], "db": -9.0 }))
        .unwrap();
    harness.run();
    let ready = harness.ctx.input(|i| i.time) + 1.0;
    while harness.ctx.input(|i| i.time) < ready {
        harness.step();
    }
    for _ in 0..2 {
        harness.hover_at(fader);
        harness.drag_at(fader);
        harness.drop_at(fader);
        harness.step();
    }
    harness.run();
    assert!((volume(&harness) - 1.0).abs() < 1e-9, "{}", volume(&harness));
}

/// A number typed into the fader shows on its dB readout over it, not over the fader, which stays
/// in sight; Enter sets it.
#[test]
fn a_number_typed_into_the_fader_shows_on_its_readout() {
    let mut harness = window_with(Settings::default(), false);
    let fader = harness.get_by_label("Drums volume").rect();
    let readout = harness.get_by_label("Drums volume readout").rect();
    harness.get_by_label("Drums volume").click();
    harness.run();
    harness.event(egui::Event::Text("-15".into()));
    harness.run();
    let shown: Vec<Pos2> = harness
        .output()
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "-15" => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
        .collect();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(readout.contains(shown[0]), "{shown:?} on the readout {readout:?}");
    assert!(!fader.contains(shown[0]), "{shown:?} not on the fader {fader:?}");
    harness.key_press(Key::Enter);
    harness.run();
    let db = 20.0 * volume(&harness).log10();
    assert!((db + 15.0).abs() < 1e-6, "{db}");
}

#[test]
fn the_output_dropdown_routes_the_track_into_a_group_as_one_undo_step() {
    let mut harness = window_at(OUTPUT_AT);
    harness
        .state_mut()
        .projects_mut()
        .execute("track.group", &serde_json::json!({ "tracks": ["Keys"], "name": "Synths" }))
        .unwrap();
    harness.run();
    let channel_of = |h: &Harness<'static, App>, name: &str| {
        let p = h.state().session().unwrap().project();
        p.tracks.iter().find(|t| t.name == name).and_then(|t| t.channel)
    };
    let output = |h: &Harness<'static, App>| {
        let p = h.state().session().unwrap().project();
        p.channels.iter().find(|c| Some(c.id) == channel_of(h, "Drums")).and_then(|c| c.output)
    };
    let synths = channel_of(&harness, "Synths");
    assert!(synths.is_some());
    // Drums plays into the main channel.
    let main = output(&harness);
    assert_ne!(main, synths);

    harness.get_by_label("Drums strip output: Main").click();
    harness.run();
    // The menu offers Main and every group but the track itself.
    assert!(harness.query_by_label("Main").is_some());
    harness.get_by_label("Synths").click();
    harness.run();
    assert_eq!(output(&harness), synths);
    assert!(harness.query_by_label("Drums strip output: Synths").is_some(), "the dropdown names the group");
    // A group is not offered as its own output.
    let named = harness.query_all_by_label("Synths").count();
    harness.get_by_label("Synths strip output: Main").click();
    harness.run();
    assert!(harness.query_by_label("Main").is_some());
    assert_eq!(harness.query_all_by_label("Synths").count(), named);
    harness.key_press(Key::Escape);
    harness.run();

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(output(&harness), main, "one undo takes the route back");
    assert!(harness.query_by_label("Drums strip output: Main").is_some());
}

#[test]
fn a_device_in_the_strip_selects_its_track_and_opens_the_detail_area_on_it() {
    let mut harness = window_at(DEVICES_AT + 40.0);
    assert!(harness.query_by_label("Show Limiter on Drums").is_some(), "every device has a row");
    assert!(harness.query_by_label("Show Utility on Bass").is_none());
    // Hidden first, so the click is what opens it.
    harness.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_none());
    harness.get_by_label("Show Utility on Drums").click();
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_some(), "the detail area shows Drums' chain");
    assert!(harness.query_by_label("Device Limiter").is_some());
}

#[test]
fn the_detail_area_sits_beside_the_browser_or_spans_the_full_width() {
    let mut harness = window_with(Settings::default(), true);
    harness.get_by_label("Track Drums").click();
    harness.run();
    let left = harness.get_by_label("Detail area splitter").rect().left();
    let search = harness.get_by_label("Show MIDI").rect();
    assert!(left > search.right(), "beside the browser by default: {left} after {search:?}");

    let mut settings = Settings::default();
    settings.view.detail_layout = DetailLayout::FullWidth;
    let mut harness = window_with(settings, true);
    harness.get_by_label("Track Drums").click();
    harness.run();
    let splitter = harness.get_by_label("Detail area splitter").rect();
    assert!(splitter.left() < 20.0 && splitter.right() > SIZE.0 - 20.0, "across the whole window: {splitter:?}");
    // The browser ends above the detail area, and the view is right of the browser.
    let search = harness.get_by_label("Show MIDI").rect();
    assert!(search.bottom() < splitter.top());
    assert!(harness.get_by_label("Track Drums").rect().left() > search.right());
    assert!(harness.query_by_label("Device Utility").is_some(), "the chain still shows");
}

/// A double-click on the detail area's splitter closes the area; one on the closed splitter opens
/// it again at its default size.
#[test]
fn a_double_click_on_the_splitter_closes_the_detail_area_and_opens_it_again() {
    let mut harness = window_with(Settings::default(), false);
    harness.get_by_label("Track Drums").click();
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_some(), "the chain shows");
    let splitter = harness.get_by_label("Detail area splitter").rect().center();
    double_click_at(&mut harness, splitter);
    assert!(harness.query_by_label("Device Utility").is_none(), "closed");
    let closed = harness.get_by_label("Detail area splitter").rect().center();
    double_click_at(&mut harness, closed);
    assert!(harness.query_by_label("Device Utility").is_some(), "open again");
}

/// A double-click at `at`, after a second without clicks.
fn double_click_at(harness: &mut Harness<'static, App>, at: Pos2) {
    harness.hover_at(at);
    harness.run();
    let ready = harness.ctx.input(|i| i.time) + 1.0;
    while harness.ctx.input(|i| i.time) < ready {
        harness.step();
    }
    for _ in 0..2 {
        harness.hover_at(at);
        harness.drag_at(at);
        harness.drop_at(at);
        harness.step();
    }
    harness.run();
}

/// How many clips Keys has, in its slots and on its lane.
fn keys_clips(harness: &Harness<'static, App>) -> (usize, usize) {
    let session = harness.state().session().unwrap();
    let p = session.project();
    let keys = p.tracks.iter().find(|t| t.name == "Keys").map(|t| t.id);
    let slots = p
        .launcher
        .columns
        .iter()
        .filter(|c| Some(c.track) == keys)
        .flat_map(|c| &c.slots)
        .filter(|s| s.clip.is_some())
        .count();
    let lane = p.arrangement.lanes.iter().filter(|l| l.track == keys).map(|l| l.clips.len()).sum();
    (slots, lane)
}

/// A spot of Keys' lane that no clip covers.
fn empty_spot(harness: &Harness<'static, App>) -> Pos2 {
    let lane = harness.get_by_label("Lane Keys").rect();
    let clips: Vec<egui::Rect> = harness.query_all_by_label_contains(" on Keys at bar ").map(|n| n.rect()).collect();
    (0..200)
        .map(|i| egui::pos2(lane.right() - 12.0 - i as f32 * 8.0, lane.center().y))
        .find(|p| lane.contains(*p) && !clips.iter().any(|c| c.expand(2.0).contains(*p)))
        .unwrap()
}

#[test]
fn a_double_click_makes_a_clip_only_while_the_setting_is_on() {
    for on in [true, false] {
        let mut settings = Settings::default();
        settings.view.double_click_clip = on;
        let mut harness = window_with(settings, false);
        let (slots, lane) = keys_clips(&harness);
        let made = usize::from(on);

        let at = harness.get_by_label("Stop Keys (scene 1)").rect().center();
        double_click_at(&mut harness, at);
        assert_eq!(keys_clips(&harness), (slots + made, lane), "Launcher view, setting on: {on}");

        harness.get_by_label("Arrangement view").click();
        harness.run();
        let at = empty_spot(&harness);
        double_click_at(&mut harness, at);
        assert_eq!(keys_clips(&harness), (slots + made, lane + made), "Arrangement view, setting on: {on}");
    }
}

/// Renders the Launcher view with a tall mixer to `target/ui-snapshots/mixer-strip.png`, for
/// looking at: `cargo test -p suhina-ui --test mixer_strip -- --ignored`.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_the_strip() {
    for (height, file) in
        [(MIXER_HEIGHTS.1, "mixer-strip.png"), (320, "mixer-strip-tall.png"), (70, "mixer-strip-least.png")]
    {
        let mut app = App::new();
        app.set_browser_open(false);
        app.set_session(Session::new(project()), &[]);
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
        let mut settings = Settings::default();
        settings.view.mixer_height = height;
        let ctx = harness.ctx.clone();
        harness.state_mut().set_settings(&ctx, settings);
        harness.run();
        harness
            .state_mut()
            .projects_mut()
            .execute("track.setVolume", &serde_json::json!({ "tracks": [2], "db": -12.0 }))
            .unwrap();
        harness.run();
        harness.remove_cursor();
        harness.run();
        let image = harness.render().unwrap_or_else(|e| panic!("render failed: {e}"));
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
        std::fs::create_dir_all(&out).unwrap_or_else(|e| panic!("{e}"));
        image.save(out.join(file)).unwrap_or_else(|e| panic!("{e}"));
    }
}

/// The names of the devices on Drums, in chain order.
fn drums_devices(harness: &Harness<'static, App>) -> Vec<String> {
    let p = harness.state().session().unwrap().project();
    let channel = p.tracks.iter().find(|t| t.name == "Drums").and_then(|t| t.channel).unwrap();
    p.channel(channel).unwrap().devices.iter().map(|d| d.name.clone()).collect()
}

#[test]
fn devices_picked_in_the_strip_are_copied_pasted_and_deleted_together() {
    let mut harness = window_at(DEVICES_AT + 40.0);
    let before = drums_devices(&harness);
    assert!(before.len() >= 2, "{before:?}");
    // A click picks one; Ctrl (Cmd) adds another.
    harness.get_by_label("Show Utility on Drums").click();
    harness.run();
    harness.get_by_label("Show Limiter on Drums").click_modifiers(Modifiers::COMMAND);
    harness.run();
    // The chain in the detail area lights the same two.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    let pasted = drums_devices(&harness);
    assert_eq!(pasted.len(), before.len() + 2, "both pasted: {pasted:?}");
    // Delete takes the two picked ones out in one step (the first of each name: the originals).
    harness.query_all_by_label("Show Utility on Drums").next().unwrap().click();
    harness.run();
    harness.query_all_by_label("Show Limiter on Drums").next().unwrap().click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(drums_devices(&harness).len(), pasted.len() - 2);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(drums_devices(&harness), pasted, "one undo brings both back");
}

/// A device copied and another track picked by its name: Ctrl+V puts the device at the end of
/// that track's chain, with no device of it picked, instead of pasting a copy of a track or a
/// clip (#871).
#[test]
fn devices_copied_last_paste_into_the_track_picked_after_the_copy() {
    let mut harness = window_at(DEVICES_AT + 40.0);
    let tracks = |h: &Harness<'static, App>| h.state().session().unwrap().project().tracks.len();
    let count = tracks(&harness);
    let bass = chain_of(&harness, "Bass").len();
    harness.get_by_label("Show Utility on Drums").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    harness.get_by_label("Track Bass").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    let pasted = chain_of(&harness, "Bass");
    assert_eq!(pasted.len(), bass + 1, "{pasted:?}");
    assert_eq!(pasted.last().map(String::as_str), Some("Utility"), "at the end of the chain");
    assert_eq!(tracks(&harness), count, "no track pasted");
}

/// The devices on Drums.
fn drums(harness: &Harness<'static, App>) -> Vec<Device> {
    let p = harness.state().session().unwrap().project();
    let channel = p.tracks.iter().find(|t| t.name == "Drums").and_then(|t| t.channel).unwrap();
    p.channel(channel).unwrap().devices.clone()
}

#[test]
fn ctrl_g_groups_the_picked_devices_and_the_group_panel_edits_its_branches() {
    let mut harness = window_at(DEVICES_AT + 40.0);
    let before = drums_devices(&harness);
    harness.get_by_label("Show Utility on Drums").click();
    harness.run();
    harness.get_by_label("Show Limiter on Drums").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run();
    let grouped = drums(&harness);
    assert_eq!(grouped.len(), before.len() - 1, "two devices became one group");
    let group = grouped.iter().find_map(Device::as_group).expect("a device group");
    let inside: Vec<&str> = group.branches[0].devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(inside, ["Utility", "Limiter"]);
    // The strip lists the group with how many devices it holds.
    assert!(harness.query_by_label("Show Group on Drums").is_some());

    // The group's panel in the detail area: add a branch, mute and solo it.
    harness.get_by_label("Show Group on Drums").click();
    harness.run();
    harness.get_by_label("Add a branch to Group").click();
    harness.run();
    harness.get_by_label("Mute branch Branch 2").click();
    harness.run();
    harness.get_by_label("Solo branch Branch 1").click();
    harness.run();
    let group = drums(&harness).iter().find_map(Device::as_group).cloned().expect("a device group");
    assert_eq!(group.branches.len(), 2);
    assert!(group.branches[1].mute && group.branches[0].solo);
    // The first branch's devices follow the panel in the chain.
    assert!(harness.query_by_label("Device Utility").is_some());

    // Ctrl+Shift+G takes a group of one branch apart; this one has two.
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::G);
    harness.run();
    assert!(drums(&harness).iter().any(|d| d.as_group().is_some()), "two branches stay a group");
    for _ in 0..3 {
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run();
    }
    harness.get_by_label("Show Group on Drums").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::G);
    harness.run();
    assert_eq!(drums_devices(&harness), before, "ungrouped, the chain is as it was");
}

/// The devices on `track`'s channel, by name.
fn chain_of(harness: &Harness<'static, App>, track: &str) -> Vec<String> {
    let project = harness.state().session().unwrap().project();
    let channel = project.tracks.iter().find(|t| t.name == track).and_then(|t| t.channel).unwrap();
    project.channel(channel).unwrap().devices.iter().map(|d| d.name.clone()).collect()
}

fn drag_device(harness: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    // Stepped: the label beside the pointer repaints while it is dragged.
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from + (to - from) * 0.5);
    harness.step();
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.step();
    harness.drop_at(to);
    harness.step();
    harness.run();
}

#[test]
fn a_device_dragged_onto_another_track_moves_there_and_with_ctrl_is_copied() {
    let mut harness = window_at(DEVICES_AT + 40.0);
    let (drums, bass) = (chain_of(&harness, "Drums"), chain_of(&harness, "Bass"));
    let from = harness.get_by_label("Show Limiter on Drums").rect().center();
    let to = harness.get_by_label("Bass channel strip").rect().center();
    drag_device(&mut harness, from, to);
    assert!(!chain_of(&harness, "Drums").contains(&"Limiter".to_string()), "moved away");
    assert_eq!(chain_of(&harness, "Bass").len(), bass.len() + 1);
    assert_eq!(chain_of(&harness, "Bass").last().map(String::as_str), Some("Limiter"));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!((chain_of(&harness, "Drums"), chain_of(&harness, "Bass")), (drums.clone(), bass.clone()), "one undo");
    // With Ctrl held it is copied: Drums keeps it.
    let from = harness.get_by_label("Show Limiter on Drums").rect().center();
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    drag_device(&mut harness, from, to);
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    assert_eq!(chain_of(&harness, "Drums"), drums);
    assert_eq!(chain_of(&harness, "Bass").len(), bass.len() + 1);
}

#[test]
fn a_clicked_volume_takes_a_typed_number_and_the_arrow_keys() {
    let mut harness = window_at(DEVICES_AT + 40.0);
    let db = |h: &Harness<'static, App>| 20.0 * volume(h).log10();
    let name = harness.state().session().unwrap().project().channels[0].name.clone();
    harness.get_by_label(&format!("{name} volume")).click();
    harness.run();
    harness.event(egui::Event::Text("-12".into()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!((db(&harness) + 12.0).abs() < 0.05, "typed: {}", db(&harness));
    // Clicked again, later than a double-click: Up is 1 dB louder, Shift and Down 0.1 dB quieter.
    harness.run_steps(60);
    harness.get_by_label(&format!("{name} volume")).click();
    harness.run();
    harness.key_press(Key::ArrowUp);
    harness.run();
    assert!((db(&harness) + 11.0).abs() < 0.05, "{}", db(&harness));
    harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    harness.run();
    assert!((db(&harness) + 11.1).abs() < 0.05, "{}", db(&harness));
    // With Ctrl held the arrow is the window's shortcut's, not a step of the value.
    let before = volume(&harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::ArrowUp);
    harness.run();
    assert_eq!(volume(&harness), before, "Ctrl+Up does not step the volume");
}

/// A device inside a group is picked with a click on its panel and deleted from its branch;
/// Ctrl+A picks every device of the chain, so Delete takes them all in one step (#916).
#[test]
fn a_device_inside_a_group_is_picked_and_ctrl_a_picks_the_whole_chain() {
    let mut harness = window_at(DEVICES_AT + 40.0);
    harness.get_by_label("Show Utility on Drums").click();
    harness.run();
    harness.get_by_label("Show Limiter on Drums").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run();
    harness.get_by_label("Show Group on Drums").click();
    harness.run();
    // On the panel's header, clear of the controls that take a click in its middle.
    let panel = harness.get_by_label("Device Limiter").rect();
    let header = Pos2::new(panel.left() + panel.width() / 2.0, panel.top() + 8.0);
    harness.hover_at(header);
    harness.run();
    harness.drag_at(header);
    harness.run();
    harness.drop_at(header);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    let group = drums(&harness).iter().find_map(Device::as_group).cloned().expect("a device group");
    let inside: Vec<&str> = group.branches[0].devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(inside, ["Utility"], "the Limiter inside the group went");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    let grouped = drums(&harness);
    // Ctrl+A on the chain, then Delete: every device goes in one step, and one undo brings them.
    harness.get_by_label("Show Group on Drums").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(drums(&harness).is_empty(), "{:?}", drums(&harness).iter().map(|d| d.name.clone()).collect::<Vec<_>>());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(drums(&harness), grouped);
}

/// Gives Drums, which sends to A Reverb in the demo, a send to B Delay as well.
#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn drums_sends_to_b_delay(harness: &mut Harness<'static, App>) {
    let send = serde_json::json!({ "track": "Drums", "return": "B Delay" });
    harness.state_mut().projects_mut().execute("track.addSend", &send).unwrap();
    harness.state_mut().note_outside_change();
    harness.run();
}

#[test]
fn session_pan_spans_the_strip_and_sends_have_room_for_values() {
    let mut harness = window_at(320.0);
    drums_sends_to_b_delay(&mut harness);
    let pan = harness.get_by_label("Drums pan").rect();
    let name = harness.get_by_label("Drums strip").rect();
    // The name is a bar out to the strip's edges (#1487 L12), the pan inside its padding.
    assert!(name.left() < pan.left() && pan.right() < name.right(), "{name:?} {pan:?}");
    let a = harness.get_by_label("Drums send to A Reverb").rect();
    let b = harness.get_by_label("Drums send to B Delay").rect();
    assert!(a.width() >= 22.0 && b.width() >= 22.0);
    assert_eq!(a.top(), b.top());
    assert!(a.right() < b.left());
    assert!(b.right() <= pan.right());
    let volume = harness.get_by_label("Drums volume").rect();
    let meter = harness.get_by_label_contains("Drums level:").rect();
    // The level group is centered, with the name below the send controls.
    assert!(((meter.left() + volume.right()) / 2.0 - pan.center().x).abs() <= 0.5, "{volume:?} {pan:?}");
    assert!(name.top() >= a.bottom());
    assert_eq!(a.left(), pan.left());
    assert!(a.top() > meter.bottom());
}

#[test]
fn scrolling_the_send_grid_reaches_later_returns_without_moving_the_fader() {
    let mut harness = window_at(SENDS_AT);
    drums_sends_to_b_delay(&mut harness);
    for name in ["C Return", "D Return", "E Return", "F Return", "G Return", "H Return"] {
        harness
            .state_mut()
            .projects_mut()
            .execute("return.add", &serde_json::json!({"name": name, "tracks": ["Drums"]}))
            .unwrap();
    }
    harness.run();
    let fader = harness.get_by_label("Drums volume").rect();
    let before = volume(&harness);
    assert!(harness.query_by_label("Drums send to G Return").is_none());
    let area = harness.get_by_label("Drums send to A Reverb").rect();
    harness.hover_at(area.center());
    harness.step();
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -1000.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    assert!(harness.query_by_label("Drums send to G Return").is_some());
    assert_eq!(harness.get_by_label("Drums volume").rect(), fader);
    assert_eq!(volume(&harness), before);
}

#[test]
fn further_sends_continue_horizontally_and_shift_wheel_reaches_them() {
    let mut harness = window_at(320.0);
    drums_sends_to_b_delay(&mut harness);
    for name in ["C Return", "D Return", "E Return"] {
        harness
            .state_mut()
            .projects_mut()
            .execute("return.add", &serde_json::json!({"name": name, "tracks": ["Drums"]}))
            .unwrap();
    }
    harness.run();
    let a = harness.get_by_label("Drums send to A Reverb").rect();
    let b = harness.get_by_label("Drums send to B Delay").rect();
    assert_eq!(a.top(), b.top());
    assert!(a.right() < b.left());
    assert!(harness.query_by_label("Drums send to E Return").is_none());
    harness.hover_at(a.center());
    harness.step();
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -1000.0),
        modifiers: Modifiers::SHIFT,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    let d = harness.get_by_label("Drums send to D Return").rect();
    let e = harness.get_by_label("Drums send to E Return").rect();
    assert_eq!(d.top(), a.top());
    assert_eq!(d.top(), e.top());
    assert!(d.right() < e.left());
}

#[test]
fn session_track_type_stays_in_the_header_with_the_mixer_collapsed() {
    let mut harness = window_at(46.0);
    let marker = harness.get_by_label("Drums: MIDI track").rect();
    let header = harness.get_by_label("Track Drums").rect();
    assert!(header.contains_rect(marker));
    let before = harness.state().session().map(|s| s.project().clone());
    harness.hover_at(marker.center());
    harness.run();
    assert_eq!(harness.state().session().map(|s| s.project().clone()), before);
    harness.get_by_label("Track Drums").click();
    harness.run();
    assert_eq!(harness.state().session().map(|s| s.project().clone()), before);
}

/// A branch's volume sends each frame of its drag, so a playing group follows it, and the drag is
/// one undo step (#763 › 4).
#[test]
fn a_branch_volume_drag_is_sent_while_it_lasts_and_is_one_undo_step() {
    let mut harness = window_at(DEVICES_AT + 40.0);
    harness.get_by_label("Show Utility on Drums").click();
    harness.run();
    harness.get_by_label("Show Limiter on Drums").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run();
    harness.get_by_label("Show Group on Drums").click();
    harness.run();
    let volume = |h: &Harness<'static, App>| {
        drums(h).iter().find_map(Device::as_group).map(|g| g.branches[0].volume).expect("a device group")
    };
    let row = harness.get_by_label(" 0.0 dB").rect().center();
    harness.hover_at(row);
    harness.run();
    harness.drag_at(row);
    harness.step();
    harness.hover_at(row + egui::vec2(20.0, 0.0));
    harness.step();
    harness.step();
    let during = volume(&harness);
    assert!(during > 1.0, "heard while the drag lasts: {during}");
    harness.hover_at(row + egui::vec2(40.0, 0.0));
    harness.step();
    harness.step();
    harness.drop_at(row + egui::vec2(40.0, 0.0));
    harness.step();
    harness.run();
    let after = volume(&harness);
    assert!(after > during, "{during} -> {after}");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(volume(&harness), 1.0, "the drag was one undo step");
}

/// A drag that starts against the branch volume's limit is its own undo step: what it sends first
/// opens a step rather than continuing the previous drag's.
#[test]
fn a_branch_volume_drag_from_its_limit_is_its_own_undo_step() {
    let mut harness = window_at(DEVICES_AT + 40.0);
    harness.get_by_label("Show Utility on Drums").click();
    harness.run();
    harness.get_by_label("Show Limiter on Drums").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run();
    harness.get_by_label("Show Group on Drums").click();
    harness.run();
    let volume = |h: &Harness<'static, App>| {
        drums(h).iter().find_map(Device::as_group).map(|g| g.branches[0].volume).expect("a device group")
    };
    let row = harness.get_by_label(" 0.0 dB").rect().center();
    let drag = |harness: &mut Harness<'static, App>, moves: &[f32]| {
        harness.hover_at(row);
        harness.run();
        harness.drag_at(row);
        harness.step();
        for &x in moves {
            harness.hover_at(row + vec2(x, 0.0));
            harness.step();
            harness.step();
        }
        harness.drop_at(row + vec2(*moves.last().unwrap_or(&0.0), 0.0));
        harness.step();
        harness.run();
    };
    drag(&mut harness, &[100.0, 300.0]);
    let top = volume(&harness);
    assert_eq!(top, suhina_engine::model::automation::MAX_VOLUME, "the first drag reaches the limit");
    // Pushed further against the limit first, so its first frame sends nothing, then pulled back.
    drag(&mut harness, &[20.0, -20.0]);
    assert!(volume(&harness) < top);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(volume(&harness), top, "the second drag was an undo step of its own");
}

/// The window with Utility and Limiter on Main as well as on Drums.
fn with_main_devices() -> Harness<'static, App> {
    let mut project = project();
    let devices = project.channels[0].devices.clone();
    let main = project.channels.iter_mut().find(|c| c.role == suhina_engine::model::ChannelRole::Master).unwrap();
    main.devices = devices;
    let mut harness = window_at(DEVICES_AT + 40.0);
    harness.state_mut().set_session(Session::new(project), &[]);
    harness.run();
    harness
}

fn main_chain(harness: &Harness<'static, App>) -> Vec<String> {
    let project = harness.state().session().unwrap().project();
    project.main_channel().unwrap().devices.iter().map(|d| d.name.clone()).collect()
}

/// Main's device list takes the clicks, keys and drags a track's does (#683), and Delete
/// removes the device picked there (#690).
#[test]
fn mains_device_list_picks_deletes_and_drags_as_a_tracks_does() {
    let mut harness = with_main_devices();
    assert_eq!(main_chain(&harness), ["Utility", "Limiter"]);
    harness.get_by_label("Show Utility on Main").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(main_chain(&harness), ["Limiter"], "Delete removes the device picked on Main");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(main_chain(&harness), ["Utility", "Limiter"]);

    // Ctrl adds a pick on Main's list too, and Delete takes both in one step.
    harness.get_by_label("Show Utility on Main").click();
    harness.run();
    harness.get_by_label("Show Limiter on Main").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(main_chain(&harness).is_empty());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(main_chain(&harness), ["Utility", "Limiter"], "one undo brings both back");

    // Dragged onto a track's strip, a device of Main moves there.
    let bass = chain_of(&harness, "Bass");
    let from = harness.get_by_label("Show Limiter on Main").rect().center();
    let to = harness.get_by_label("Bass channel strip").rect().center();
    drag_device(&mut harness, from, to);
    assert_eq!(main_chain(&harness), ["Utility"]);
    assert_eq!(chain_of(&harness, "Bass").len(), bass.len() + 1);
    assert_eq!(chain_of(&harness, "Bass").last().map(String::as_str), Some("Limiter"));
}

/// With several devices picked, a panel's X on one of them removes them all, in one undo step
/// (#686). Picks are always on one track: a Ctrl-click on another track's device starts them
/// over there, so X never reaches a device on a track other than its own.
#[test]
fn x_on_one_of_several_picked_devices_removes_them_all() {
    let mut harness = with_main_devices();
    let before = chain_of(&harness, "Drums");
    harness.get_by_label("Show Utility on Drums").click();
    harness.run();
    harness.get_by_label("Show Limiter on Drums").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.get_by_label("Remove Limiter").click();
    harness.run();
    assert_eq!(chain_of(&harness, "Drums").len(), before.len() - 2, "both picks went");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(chain_of(&harness, "Drums"), before, "one undo brings both back");

    // A pick on Drums, then Ctrl on Main's Limiter: the picks start over on Main.
    harness.get_by_label("Show Utility on Drums").click();
    harness.run();
    harness.get_by_label("Show Limiter on Main").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.get_by_label("Remove Limiter").click();
    harness.run();
    assert_eq!(main_chain(&harness), ["Utility"]);
    assert_eq!(chain_of(&harness, "Drums"), before, "Drums keeps its devices");
}

/// A device picked in a strip's device list takes the duplicate key of either keymap preset
/// (Ctrl+D with Select first, Ctrl+B with Draw first): a copy after it, one undo step (#1355).
#[test]
fn ctrl_d_duplicates_a_device_picked_in_a_strips_list() {
    use suhina_ui::settings::keymap::{Keymap, Preset};
    let devices = |h: &Harness<'static, App>| {
        h.state().session().map(|s| s.project().channels[0].devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>())
    };
    for (preset, key) in [(Preset::SelectFirst, Key::D), (Preset::DrawFirst, Key::B)] {
        let mut harness = window_at(DEVICES_AT + 40.0);
        let mut keymap = Keymap::default();
        keymap.set_preset(preset);
        harness.state_mut().set_keymap(keymap);
        harness.run();
        harness.get_by_label("Show Utility on Drums").click();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, key);
        harness.run();
        let after = devices(&harness).unwrap_or_default();
        assert_eq!(after.len(), 3, "{preset:?}: {after:?}");
        assert_eq!(after.first().map(String::as_str), Some("Utility"), "{preset:?}");
        assert!(
            after.get(1).is_some_and(|name| name.starts_with("Utility")),
            "{preset:?}: the copy after it: {after:?}"
        );
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run();
        assert_eq!(devices(&harness).map(|d| d.len()), Some(2), "{preset:?}: one undo step");
    }
}

/// The I/O button over Main's strip shows each strip's I/O section: a MIDI track's MIDI From,
/// its channel, its monitoring and MIDI To, which routes it to another track as
/// `track.setMidiOutput` does (`docs/spec/ui-session-view.md` › Mixer › I/O).
#[test]
fn the_io_section_routes_a_midi_track_to_another() {
    let mut harness = window_at(600.0);
    assert!(harness.query_by_label_contains("Drums MIDI to:").is_none(), "hidden until the button shows it");
    harness.get_by_label("Show the mixer's I/O").click();
    harness.run();
    assert!(harness.query_by_label("Drums MIDI from: All ins").is_some());
    assert!(harness.query_by_label("Drums MIDI from channel: All channels").is_some());
    assert!(harness.query_by_label("Drums monitor Auto").is_some());
    harness.get_by_label("Drums MIDI to: No output").click();
    harness.run();
    // The list: no output, the other tracks, the track itself grayed, then the ports.
    assert!(harness.query_by_label("No output").is_some());
    harness.get_by_label("Keys").click();
    harness.run();
    assert!(harness.query_by_label("Drums MIDI to: Keys").is_some(), "the field names the track");
    let target = {
        let p = harness.state().session().unwrap().project();
        let drums = p.tracks.iter().find(|t| t.name == "Drums").unwrap();
        let keys = p.tracks.iter().find(|t| t.name == "Keys").unwrap();
        (drums.midi_output.target.clone(), keys.id)
    };
    assert_eq!(target.0, suhina_engine::model::MidiTarget::Track(target.1));
    // The channel, from its own list.
    harness.get_by_label("Drums MIDI to channel: All channels").click();
    harness.run();
    harness.get_by_label("Ch 3").click();
    harness.run();
    assert!(harness.query_by_label("Drums MIDI to channel: Ch 3").is_some());
    harness.get_by_label("Hide the mixer's I/O").click();
    harness.run();
    assert!(harness.query_by_label_contains("Drums MIDI to:").is_none());
}

/// The Inserts switch turns off the devices that are on, and back on only those; one left off by
/// hand stays off. Each is one command, so one undo step.
#[test]
fn the_inserts_switch_brings_back_only_the_devices_it_turned_off() {
    let mut harness = window_at(640.0);
    let add = serde_json::json!({ "track": "Drums", "id": "eq" });
    harness.state_mut().projects_mut().execute("device.add", &add).unwrap();
    harness.state_mut().note_outside_change();
    harness.run();
    let on = |harness: &Harness<'static, App>| -> Vec<bool> {
        harness.state().session().unwrap().project().channels[0].devices.iter().map(|d| d.enabled).collect()
    };
    let all = on(&harness).len();
    harness.get_by_label("Bypass Utility on Drums").click();
    harness.run();
    let before = on(&harness);
    assert!(before.contains(&true) && before.contains(&false), "{before:?}");
    harness.get_by_label("Bypass every device on Drums").click();
    harness.run();
    assert_eq!(on(&harness), vec![false; all]);
    harness.get_by_label("Turn the devices on Drums back on").click();
    harness.run();
    assert_eq!(on(&harness), before, "Utility was off already and stays off");
}

/// A tall strip's sections have controls that work: a device row's menu removes the device, the
/// plus of Sends adds a return, and a return's Sends has no control, as it sends nowhere.
#[test]
fn a_tall_strips_sections_have_menus_and_add_a_return() {
    let mut harness = window_at(640.0);
    assert!(harness.query_by_label("Add a send to A Reverb").is_none());
    let returns = |harness: &Harness<'static, App>| {
        let project = harness.state().session().unwrap().project();
        project.tracks.iter().filter(|t| t.name.ends_with("FX") || t.name.ends_with("Reverb")).count()
    };
    let had = returns(&harness);
    harness.get_by_label("Add a send to Drums").click();
    harness.run();
    harness.get_by_label("New FX track").click();
    harness.run();
    assert_eq!(returns(&harness), had + 1);
    let devices =
        |harness: &Harness<'static, App>| harness.state().session().unwrap().project().channels[0].devices.len();
    let had = devices(&harness);
    harness.get_by_label("Menu of Utility on Drums").click();
    harness.run();
    harness.get_by_label("Remove device").click();
    harness.run();
    assert_eq!(devices(&harness), had - 1);
}

/// The strip's menu of the Instrument saves a collected preset, as its panel's does; another
/// device's does not.
#[test]
fn a_strips_device_menu_saves_a_collected_preset_of_the_instrument_only() {
    let mut harness = window_at(640.0);
    let add = serde_json::json!({ "track": "Keys", "id": "instrument" });
    harness.state_mut().projects_mut().execute("device.add", &add).unwrap();
    harness.state_mut().note_outside_change();
    harness.run();
    harness.get_by_label("Menu of Instrument (experimental) on Keys").click();
    harness.run();
    assert!(harness.query_by_label("Save collected preset…").is_some());
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label("Menu of Utility on Drums").click();
    harness.run();
    assert!(harness.query_by_label("Save as preset…").is_some());
    assert!(harness.query_by_label("Save collected preset…").is_none());
}

/// A strip whose list has room for one device keeps its Inserts heading, which says how many more
/// there are and lists every one: each with its switch, and its name, which picks it.
#[test]
fn a_short_insert_list_says_how_many_more_devices_there_are_and_lists_them() {
    let mut settings = Settings::default();
    settings.view.mixer_height = 440;
    settings.view.strip_fader = 400;
    let mut harness = window_with(settings, false);
    for id in ["eq", "limiter", "delay"] {
        let add = serde_json::json!({ "track": "Drums", "id": id });
        harness.state_mut().projects_mut().execute("device.add", &add).unwrap();
    }
    harness.state_mut().note_outside_change();
    harness.run();
    let devices = |harness: &Harness<'static, App>| -> Vec<(String, bool)> {
        let project = harness.state().session().unwrap().project();
        project.channels[0].devices.iter().map(|d| (d.name.clone(), d.enabled)).collect()
    };
    let all = devices(&harness);
    let label = format!("Inserts menu of Drums, {} more than fit", all.len() - 1);
    harness.get_by_label(&label).click();
    harness.run();
    for (name, _) in &all {
        assert!(harness.query_all_by_label(&format!("Show {name} from the menu")).next().is_some(), "{name} is listed");
    }
    harness.get_by_label("Turn Delay off in the menu").click();
    harness.run();
    assert!(devices(&harness).iter().any(|(name, on)| name == "Delay" && !on));
    assert!(harness.query_by_label("Turn Delay on in the menu").is_some(), "the menu stays open");
    harness.get_by_label("Show Delay from the menu").click();
    harness.run();
    assert!(harness.query_by_label("Show Delay from the menu").is_none(), "picking one closes it");
    assert!(harness.query_by_label("Device Delay").is_some(), "its panel shows");
}
