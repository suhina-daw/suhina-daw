// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The detail area's Clip / Devices switch and the double-click on a track that shows its devices
//! (`docs/spec/ui-clip-editor.md` › Where it opens): from an Arrangement header, a Launcher column's
//! name and its channel strip, Main's header and strip, opening a hidden detail area, and never
//! changing the project.

#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use egui::{Key, Modifiers, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use suhina_engine::model::{Device, DeviceKind, DeviceParam, Extensions, Project, TrackId};
use suhina_session::Session;
use suhina_ui::demo::demo_project;
use suhina_ui::{App, kit::theme};

use crate::window::{double_click_at, open_clip};

const SIZE: (f32, f32) = (1280.0, 900.0);
/// A MIDI clip on Drums in the Arrangement view, and one in a Launcher slot.
const CLIP: &str = "Clip Beat B on Drums at bar 17";
const SLOT: &str = "Select Beat B on Drums (scene 3)";

fn device(name: &str) -> Device {
    Device {
        instrument: false,
        inputs: Vec::new(),
        id: Default::default(),
        name: name.into(),
        kind: DeviceKind::Builtin(name.to_lowercase()),
        enabled: true,
        state: None,
        params: Vec::new(),
        hidden_params: Vec::new(),
        knob_params: Vec::new(),
        automation: Vec::new(),
        clip_host: false,
        extensions: Extensions::default(),
    }
}

/// The demo project with a Utility on Drums and a Limiter on Bass.
fn project() -> Project {
    let mut project = demo_project();
    project.channels[0].devices.push(device("Utility"));
    project.channels[1].devices.push(device("Limiter"));
    project
}

/// The window with the project in the Launcher view, frames close enough for a double-click.
fn window() -> Harness<'static, App> {
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project()), &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(SIZE)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    harness
}

fn arrangement() -> Harness<'static, App> {
    let mut harness = window();
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness
}

/// A spot below the ordinary track's compact-height button, clear of the meter,
/// color strip and splitter on either side of the header.
fn header_spot(harness: &Harness<'static, App>, track: &str) -> Pos2 {
    let header = harness.get_by_label(&format!("Track {track}")).rect();
    let fold = harness.get_by_label(&format!("Collapse {track}")).rect();
    Pos2::new(fold.center().x, header.center().y)
}

/// What the detail area shows: the piano roll (its toolbar's ×), a named device, the Clip / Devices
/// switch.
fn piano(harness: &Harness<'static, App>) -> bool {
    harness.query_by_label_contains("Piano roll,").is_some()
}

fn shows_device(harness: &Harness<'static, App>, name: &str) -> bool {
    harness.query_by_label(&format!("Device {name}")).is_some()
}

fn switch(harness: &Harness<'static, App>) -> bool {
    harness.query_by_label("Show Clip").is_some() && harness.query_by_label("Show Devices").is_some()
}

fn project_now(harness: &Harness<'static, App>) -> Project {
    harness.state().session().unwrap().project().clone()
}

fn hide_detail_area(harness: &mut Harness<'static, App>) {
    harness.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    harness.run();
    assert!(harness.query_by_label("Show Clip").is_none() && !piano(harness), "the detail area is hidden");
}

/// The device chain in the detail area shows a MIDI effect first, then the instrument, then the
/// audio effects.
#[test]
fn a_midi_effect_shows_before_the_instrument_in_the_chain() {
    let mut project = project();
    let synth = Device { name: "FM Synth".into(), kind: DeviceKind::Builtin("fm-synth".into()), ..device("Pitch") };
    project.channels[0].devices = vec![device("Pitch"), synth, device("Utility")];
    let mut harness = arrangement();
    harness.state_mut().set_session(Session::new(project), &[]);
    harness.run();
    open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    // A device past the area's right edge is not drawn: a wide panel can push the last one out.
    let x =
        |name: &str| harness.query_by_label(&format!("Device {name}")).map_or(f32::INFINITY, |n| n.rect().center().x);
    assert!(x("Pitch") < x("FM Synth") && x("FM Synth") < x("Utility"), "MIDI effect, instrument, effect");
    assert!(x("FM Synth").is_finite(), "the instrument is shown");
}

/// The + after a chain's last device is a button: it opens quick add for that track, listing
/// only devices (instruments, effects and presets, not samples), and adds what is chosen to the
/// chain in its place.
#[test]
fn the_chain_plus_opens_device_only_quick_add_for_its_track() {
    let mut harness = window();
    harness.get_by_label("Track Drums").click();
    harness.run();
    assert!(shows_device(&harness, "Utility"));
    harness.get_by_label("Add a device to Drums").click();
    harness.run();
    assert!(harness.state().quick_add_open(), "the + opens quick add");
    assert_eq!(harness.state().quick_add_target().and_then(|(track, _)| track), Some(TrackId(1)));
    assert!(harness.query_by_label("Track: Drums · Add a device").is_some(), "the header names the track");
    for kind in ["Instruments", "Effects", "Presets"] {
        assert!(harness.query_by_label(&format!("Quick add: {kind}")).is_some(), "{kind} is offered");
    }
    assert!(harness.query_by_label("Quick add: Samples").is_none(), "samples are not devices");
    let chain = |harness: &Harness<'static, App>| -> Vec<String> {
        project_now(harness).channels[0].devices.iter().map(|d| d.name.clone()).collect()
    };
    // An effect goes last on the chain.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.input_mut().events.push(egui::Event::Text("reverb".into()));
    harness.run();
    assert!(harness.query_by_label("Add Reverb").is_some());
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().quick_add_open(), "Enter adds and closes");
    assert_eq!(chain(&harness), ["Utility", "Reverb"]);
    // One undo takes the added effect back out, and the + is back for another device.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(chain(&harness), ["Utility"]);
    harness.get_by_label("Add a device to Drums").click();
    harness.run();
    assert_eq!(harness.state().quick_add_target().and_then(|(track, _)| track), Some(TrackId(1)));
    // An instrument goes before the effects.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.input_mut().events.push(egui::Event::Text("fm synth".into()));
    harness.run();
    assert!(harness.query_by_label("Add FM Synth").is_some());
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(chain(&harness), ["FM Synth", "Utility"]);
}

#[test]
fn the_switch_goes_from_the_clip_to_its_tracks_devices_and_back() {
    let mut harness = arrangement();
    let before = project_now(&harness);
    open_clip(&mut harness, CLIP);
    assert!(piano(&harness) && switch(&harness), "a MIDI clip shows its piano roll and the switch");
    assert!(!shows_device(&harness, "Utility"));

    harness.get_by_label("Show Devices").click();
    harness.run();
    assert!(!piano(&harness), "the devices take the piano roll's place");
    assert!(shows_device(&harness, "Utility"), "Drums' chain shows");
    assert!(switch(&harness), "the clip column stays, with the switch to go back");
    assert!(harness.query_by_label("Clip Beat B, start 17.1").is_some());

    harness.get_by_label("Show Clip").click();
    harness.run();
    assert!(piano(&harness) && !shows_device(&harness, "Utility"), "the piano roll is back");

    // The key does the same, both ways.
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::D);
    harness.run();
    assert!(!piano(&harness) && shows_device(&harness, "Utility"));
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::D);
    harness.run();
    assert!(piano(&harness) && !shows_device(&harness, "Utility"));

    // On the devices, a click on the selected clip only selects it: the devices stay. A
    // double-click shows its editor again.
    harness.get_by_label("Show Devices").click();
    harness.run();
    assert!(!piano(&harness));
    harness.get_by_label(CLIP).click();
    harness.run();
    assert!(!piano(&harness) && shows_device(&harness, "Utility"), "a click on a clip keeps the devices");
    open_clip(&mut harness, CLIP);
    assert!(piano(&harness) && !shows_device(&harness, "Utility"), "a double-click on a clip edits it");

    // Window state only: the project never changed, and there is nothing to undo.
    assert_eq!(project_now(&harness), before);
    assert!(!harness.state().session().unwrap().can_undo());
}

#[test]
fn the_key_opens_a_hidden_detail_area_on_the_devices_and_needs_a_clip_with_an_editor() {
    let mut harness = arrangement();
    // No clip selected: the key does nothing.
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::D);
    harness.run();
    assert!(!switch(&harness) && !piano(&harness));

    harness.get_by_label(CLIP).click();
    harness.run();
    hide_detail_area(&mut harness);
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::D);
    harness.run();
    assert!(shows_device(&harness, "Utility") && !piano(&harness), "opened on the devices");
}

#[test]
fn a_double_click_on_an_arrangement_header_shows_that_tracks_devices() {
    let mut harness = arrangement();
    let before = project_now(&harness);
    open_clip(&mut harness, CLIP);
    assert!(piano(&harness));

    // Drums' own header: the clip stays selected, and the track's devices show on their own,
    // without the clip's column and its switch (`docs/spec/ui-clip-editor.md` › Where it opens).
    let spot = header_spot(&harness, "Drums");
    double_click_at(&mut harness, spot);
    assert!(!piano(&harness) && shows_device(&harness, "Utility"), "Drums' devices in place of the notes");
    assert!(!switch(&harness), "the track's devices on their own");
    assert!(harness.state().selected_clip().is_some(), "the clip on that track stays selected");
    assert_eq!(harness.state().arrangement().selected_tracks.first(), Some(&TrackId(1)));

    // Another track's header: its devices, and the clip on Drums is no longer selected.
    let spot = header_spot(&harness, "Bass");
    double_click_at(&mut harness, spot);
    assert!(shows_device(&harness, "Limiter") && !shows_device(&harness, "Utility"));
    assert_eq!(harness.state().selected_clip(), None);
    assert!(!switch(&harness), "no clip, no switch");

    // A single click on a clip only selects it: the devices stay, those of the clip's track. A
    // double-click edits it.
    harness.get_by_label(CLIP).click();
    harness.run();
    assert!(!piano(&harness) && shows_device(&harness, "Utility"), "a click keeps Drums' devices in view");
    assert!(harness.state().selected_clip().is_some(), "the click selected the clip");
    open_clip(&mut harness, CLIP);
    assert!(piano(&harness), "a double-click edits the clip");
    assert_eq!(project_now(&harness), before);
}

#[test]
fn a_double_click_on_a_header_opens_the_hidden_detail_area() {
    let mut harness = arrangement();
    hide_detail_area(&mut harness);
    assert!(!shows_device(&harness, "Limiter"));
    let spot = header_spot(&harness, "Bass");
    double_click_at(&mut harness, spot);
    assert!(shows_device(&harness, "Limiter"), "the detail area opened on Bass' devices");
}

#[test]
fn a_double_click_on_a_session_column_name_shows_its_devices() {
    let mut harness = window();
    open_clip(&mut harness, SLOT);
    assert!(piano(&harness), "the slot's MIDI clip shows its piano roll");
    hide_detail_area(&mut harness);

    let name = harness.get_by_label("Track Bass").rect().center();
    double_click_at(&mut harness, name);
    assert!(shows_device(&harness, "Limiter"), "the detail area opened on Bass' devices");
    assert!(!piano(&harness) && !switch(&harness), "the click on the name cleared the slot selection");
}

#[test]
fn a_double_click_on_the_channel_strip_shows_its_devices_and_keeps_the_slot_on_that_track() {
    let mut harness = window();
    let before = project_now(&harness);
    open_clip(&mut harness, SLOT);
    assert!(piano(&harness));

    // The strip's name row is its own background for clicks.
    let strip = harness.get_by_label("Drums strip").rect().center();
    double_click_at(&mut harness, strip);
    assert!(!piano(&harness) && shows_device(&harness, "Utility"), "Drums' devices");
    assert!(!switch(&harness), "the track's devices on their own, without the slot's column");
    open_clip(&mut harness, SLOT);
    assert!(piano(&harness), "and opening the slot's clip brings its notes back");

    // Bass' strip, with the detail area hidden: it opens, and the slot on Drums is let go.
    hide_detail_area(&mut harness);
    let strip = harness.get_by_label("Bass strip").rect().center();
    double_click_at(&mut harness, strip);
    assert!(shows_device(&harness, "Limiter") && !switch(&harness));
    assert_eq!(project_now(&harness), before);
}

#[test]
fn a_double_click_on_a_strip_control_is_the_controls_own() {
    let mut harness = window();
    let fader = harness.get_by_label("Drums volume").rect().center();
    hide_detail_area(&mut harness);
    double_click_at(&mut harness, fader);
    assert!(!shows_device(&harness, "Utility"), "the fader's double-click resets it, nothing more");
}

/// The window on [`project`] with a Saturator on Main and Main's volume at half its gain, in the
/// Arrangement view or the Launcher view.
fn with_main_device(arrangement_view: bool) -> Harness<'static, App> {
    let mut project = project();
    let main = project.channel_of_track_mut(TrackId::MAIN).unwrap();
    main.devices.push(device("Saturator"));
    main.volume = 0.5;
    let mut harness = if arrangement_view { arrangement() } else { window() };
    harness.state_mut().set_session(Session::new(project), &[]);
    harness.run();
    harness
}

fn main_volume(harness: &Harness<'static, App>) -> f64 {
    project_now(harness).main_channel().unwrap().volume
}

/// Main's header in the Arrangement: one click selects Main and leaves a hidden detail area
/// hidden (#950); a double-click opens it on Main's devices, as a track's header does (#1800).
#[test]
fn a_double_click_on_mains_arrangement_header_opens_its_devices() {
    let mut harness = with_main_device(true);
    let before = project_now(&harness);
    hide_detail_area(&mut harness);
    // Main's name, at the header's left, clear of its volume field, meter and envelope button.
    let header = harness.get_by_label("Select Main").rect();
    let spot = Pos2::new(header.left() + 30.0, harness.get_by_label("Main volume").rect().center().y);
    harness.hover_at(spot);
    harness.run();
    harness.drag_at(spot);
    harness.run();
    harness.drop_at(spot);
    harness.run();
    assert_eq!(harness.state().arrangement().selected_tracks.first(), Some(&TrackId::MAIN));
    assert!(!shows_device(&harness, "Saturator"), "one click leaves the detail area hidden");

    double_click_at(&mut harness, spot);
    assert!(shows_device(&harness, "Saturator"), "the detail area opened on Main's devices");
    assert_eq!(harness.state().arrangement().selected_tracks.first(), Some(&TrackId::MAIN));
    assert_eq!(project_now(&harness), before);
}

/// Main's header and strip in the Launcher do the same, and a double-click on Main's volume is
/// the control's own: it resets the volume and opens nothing (#1800).
#[test]
fn a_double_click_on_mains_launcher_header_or_strip_opens_its_devices() {
    let mut harness = with_main_device(false);
    hide_detail_area(&mut harness);
    let volume = harness.get_by_label("Main volume").rect().center();
    double_click_at(&mut harness, volume);
    assert!(!shows_device(&harness, "Saturator"), "the volume's double-click opens nothing");
    assert_eq!(main_volume(&harness), 1.0, "and resets Main's volume to 0 dB");

    let header = harness.get_all_by_label("Select Main").next().unwrap().rect().center();
    double_click_at(&mut harness, header);
    assert!(shows_device(&harness, "Saturator"), "the header's double-click opened Main's devices");

    hide_detail_area(&mut harness);
    let strip = harness.get_all_by_label("Select Main").nth(1).unwrap().rect();
    double_click_at(&mut harness, Pos2::new(strip.left() + 4.0, strip.top() + 4.0));
    assert!(shows_device(&harness, "Saturator"), "the strip's double-click opened Main's devices");
}

/// The demo project's Drums track with the two NAM devices on its channel, each with its
/// default parameters, as `device.add` leaves them.
fn nam_project() -> Project {
    let mut project = demo_project();
    for (name, id) in [("NAM Amp Modeler", "nam-amp-modeler"), ("NAM Cab Loader", "nam-cab-loader")] {
        let params = suhina_device_registry::info(id)
            .map(|info| info.params.iter().map(|p| DeviceParam::new(&*p.id, p.default)).collect())
            .unwrap_or_default();
        let device = Device { name: name.into(), kind: DeviceKind::Builtin(id.into()), params, ..device("nam") };
        project.channels[0].devices.push(device);
    }
    project
}

/// A NAM device's panel in the detail area: the knobs, the toggles and the file row's labels are
/// there, and the device is the header's ([docs/spec/nam-amp-and-cab.md] › The panels).
#[test]
fn a_nam_devices_panel_shows_its_controls_and_files() {
    let dir = std::env::temp_dir().join(format!("suhina-ui-nam-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (models, irs) = (dir.join("NAM models"), dir.join("IRs"));
    std::fs::create_dir_all(&models).unwrap();
    std::fs::create_dir_all(&irs).unwrap();
    // The packs: a NAM folder keeps one amp's captures in a subfolder of it; loose files form
    // the "(entered directly)" pack.
    let pack = models.join("Test amp");
    std::fs::create_dir_all(&pack).unwrap();
    let model_path = pack.join("test amp.nam");
    std::fs::write(&model_path, r#"{"version":"0.5.4","architecture":"WaveNet","config":{"layers":[{"input_size":1,"condition_size":1,"channels":1,"head_size":1,"kernel_size":1,"dilations":[1],"activation":"ReLU","gated":false,"head_bias":false}],"head":null,"head_scale":1.0},"weights":[1.0,2.0,0.0,0.0,1.0,0.0,1.0,1.0],"metadata":{"name":"Test amp"}}"#).unwrap();
    let ir_path = irs.join("cab.wav");
    std::fs::write(&ir_path, b"RIFF").unwrap();

    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(nam_project()), &[]);
    app.set_nam_default_folders(models.clone(), irs.clone());
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(SIZE)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.get_by_label("Launcher view").click();
    // The column name's double-click shows the track's devices directly.
    let name = harness.get_by_label("Track Drums").rect().center();
    double_click_at(&mut harness, name);
    assert!(shows_device(&harness, "NAM Amp Modeler"), "the amp's panel header is there");
    for label in [
        "Amp Modeler: gain",
        "Amp Modeler: bass",
        "Amp Modeler: mid",
        "Amp Modeler: treble",
        "Amp Modeler: volume",
        "Amp Modeler: mid freq",
        "Amp Modeler: delay",
    ] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    // The device is switched off from its header, as other devices are: the panel's body has no
    // power button of its own.
    assert!(harness.query_by_label("Amp Modeler: device on").is_none(), "no power button in the body");
    for label in ["Amp Modeler: eq", "Amp Modeler: hq", "Amp Modeler: mono"] {
        assert!(harness.query_by_label(label).is_some(), "missing {label} toggle");
    }
    // At the width the panel gets, no control is drawn over another (PR #727, a tester's
    // screenshot: Delay over Mid, HQ beside Treble).
    let controls: Vec<(&str, egui::Rect)> = [
        "Amp Modeler: pack",
        "Amp Modeler: model file",
        "Amp Modeler: previous file",
        "Amp Modeler: next file",
        "Amp Modeler: gain",
        "Amp Modeler: bass",
        "Amp Modeler: mid",
        "Amp Modeler: treble",
        "Amp Modeler: volume",
        "Amp Modeler: mid freq",
        "Amp Modeler: delay",
        "Amp Modeler: eq",
        "Amp Modeler: hq",
        "Amp Modeler: mono",
    ]
    .into_iter()
    .map(|label| (label, harness.get_by_label(label).rect()))
    .collect();
    for (i, (a, ra)) in controls.iter().enumerate() {
        for (b, rb) in &controls[i + 1..] {
            assert!(!ra.shrink(1.0).intersects(rb.shrink(1.0)), "{a} {ra:?} is drawn over {b} {rb:?}");
        }
    }
    // One row on top: the pack, the model file cut short beside its steppers (never under
    // them), and the steppers, which step through the pack's models; the pack is chosen from
    // its dropdown alone.
    let file = harness.get_by_label("Amp Modeler: model file").rect();
    let stepper = harness.get_by_label("Amp Modeler: previous file").rect();
    assert!(file.right() <= stepper.left() + 1.0, "the file row {file:?} runs under its stepper {stepper:?}");
    let top = |label: &str| harness.get_by_label(label).rect().top();
    for label in ["Amp Modeler: model file", "Amp Modeler: previous file", "Amp Modeler: next file"] {
        assert_eq!(top(label), top("Amp Modeler: pack"), "{label} is not on the pack's row");
    }
    for label in ["Amp Modeler: previous pack", "Amp Modeler: next pack"] {
        assert!(harness.query_by_label(label).is_none(), "{label}: the pack has no steppers");
    }

    assert!(shows_device(&harness, "NAM Cab Loader"), "the cab's panel header is there");
    for label in [
        "Cab Loader: bass",
        "Cab Loader: mid",
        "Cab Loader: treble",
        "Cab Loader: mid freq",
        "Cab Loader: delay",
        "Cab Loader: volume",
    ] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    // The cab is switched off from its header, as other devices are; it has no bypass of its own.
    assert!(harness.query_by_label("Cab Loader: bypass").is_none(), "no bypass toggle");
    for label in ["Cab Loader: phase", "Cab Loader: hp"] {
        assert!(harness.query_by_label(label).is_some(), "missing {label} toggle");
    }
    let controls: Vec<(&str, egui::Rect)> = [
        "Cab Loader: phase",
        "Cab Loader: hp",
        "Cab Loader: bass",
        "Cab Loader: mid",
        "Cab Loader: treble",
        "Cab Loader: mid freq",
        "Cab Loader: delay",
        "Cab Loader: volume",
    ]
    .into_iter()
    .map(|label| (label, harness.get_by_label(label).rect()))
    .collect();
    for (i, (a, ra)) in controls.iter().enumerate() {
        for (b, rb) in &controls[i + 1..] {
            assert!(!ra.shrink(1.0).intersects(rb.shrink(1.0)), "{a} {ra:?} is drawn over {b} {rb:?}");
        }
    }
    // A knob is a control one can see and turn: its cell is a dial's movements wide — the ring
    // 42, its label and its value bands clear of it — and high, not the squeezed ring the
    // first panels drew (a tester's screenshot). The buttons and the Volume lane are their own
    // shapes — they get no floor. Both NAM panels' knobs sit on their artwork's plate, their
    // captions over them: a face of 28 and the value under it, the cell 60 wide and 52 high.
    for label in [
        "Amp Modeler: gain",
        "Amp Modeler: bass",
        "Amp Modeler: mid",
        "Amp Modeler: treble",
        "Amp Modeler: delay",
        "Amp Modeler: volume",
        "Cab Loader: bass",
        "Cab Loader: mid",
        "Cab Loader: treble",
        "Cab Loader: mid freq",
        "Cab Loader: delay",
    ] {
        let rect = harness.get_by_label(label).rect();
        assert!(rect.width() >= 58.0 && rect.height() >= 50.0, "{label} {rect:?} is too small to read");
        assert_eq!(rect.top(), top("Amp Modeler: gain"), "{label} is not on the panels' knob row");
    }
    // The Volume lane is a fader, not a knob: its rail is the cell a drag moves, so it is
    // shorter than a knob's cell; its readout sits under it at a knob's value level.
    let volume = harness.get_by_label("Cab Loader: volume").rect();
    assert!(volume.width() >= 58.0, "the Volume lane {volume:?} is too narrow");
    assert_eq!(volume.top(), top("Amp Modeler: gain"), "the Volume lane is not on the panels' knob row");
    // The rows they sit on: Mid Freq shares the buttons' row, and each panel's knobs one row.
    assert_eq!(top("Amp Modeler: mid freq"), top("Amp Modeler: eq"), "Mid Freq is not on the buttons' row");
    let row = top("Cab Loader: bass");
    for label in ["Cab Loader: mid", "Cab Loader: treble", "Cab Loader: mid freq", "Cab Loader: delay"] {
        assert_eq!(top(label), row, "{label} is not on the cab's knob row");
    }
    for label in [
        "Cab Loader: pack",
        "Cab Loader: previous pack",
        "Cab Loader: next pack",
        "Cab Loader: cab file",
        "Cab Loader: previous file",
        "Cab Loader: next file",
    ] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }

    // One click on the EQ's button turns it on through device.setParam.
    harness.get_by_label("Amp Modeler: eq").click();
    harness.run();
    let project = project_now(&harness);
    let driver = project.channels[0].devices[0].params.iter().find(|p| p.id == "eqOn").unwrap();
    assert_eq!(driver.value, 0.0, "the eq click turned it off (it is on by default)");
    // The pack row's dropdown lists the folder's packs; picking one loads its first file.
    harness.get_by_label("Amp Modeler: pack").click();
    harness.run();
    assert!(
        harness.query_by_label_contains("Amp Modeler: pack: Test amp").is_some(),
        "the open pack row lists the folder's pack"
    );
    harness.get_by_label("Amp Modeler: pack: Test amp").click();
    harness.run();
    assert_eq!(channel_device_state(&harness, 0), model_path.display().to_string());
    // Choosing the executable's pack moves from the folder's pack into it: its first file is a
    // shipped one (`builtin:<device id>/<file name>`; the pack rides the executable, the state
    // holds its key, [ADR 0036]).
    harness.get_by_label("Amp Modeler: pack").click();
    harness.run();
    harness.get_by_label("Amp Modeler: pack: Suhina").click();
    harness.run();
    let stepped = channel_device_state(&harness, 0);
    assert!(stepped.starts_with("builtin:nam-amp-modeler/"), "{stepped}");
    // One undo takes the pack's file choice back into the folder's pack (the Edit › Undo key,
    // Ctrl+Z).
    harness.key_combination_modifiers(Modifiers::COMMAND, &[Key::Z]);
    harness.run();
    assert_eq!(channel_device_state(&harness, 0), model_path.display().to_string());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Renders the two NAM panels to `target/ui-snapshots/nam-panels.png`, for looking at:
/// `cargo test -p suhina-ui --test main -- --ignored a_nam_panels_render_for_the_hand_check`.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn a_nam_panels_render_for_the_hand_check() {
    let dir = std::env::temp_dir().join(format!("suhina-ui-nam-snap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (models, irs) = (dir.join("NAM models"), dir.join("IRs"));
    std::fs::create_dir_all(&models).unwrap();
    std::fs::create_dir_all(&irs).unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(nam_project()), &[]);
    app.set_nam_default_folders(models.clone(), irs.clone());
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(SIZE)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.get_by_label("Launcher view").click();
    harness.get_by_label("Track Drums").click();
    harness.run();
    let image = harness.render().unwrap_or_else(|e| panic!("render failed: {e}"));
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&out).unwrap_or_else(|e| panic!("{e}"));
    image.save(out.join("nam-panels.png")).unwrap_or_else(|e| panic!("{e}"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Renders the Compressor's panel in each of its display's views to
/// `target/ui-snapshots/compressor-<view>.png`, for looking at:
/// `cargo test -p suhina-ui --test main -- --ignored the_compressor_views_render_for_the_hand_check`.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn the_compressor_views_render_for_the_hand_check() {
    let mut project = demo_project();
    let params = suhina_device_registry::info("compressor")
        .map(|info| info.params.iter().map(|p| DeviceParam::new(&*p.id, p.default)).collect())
        .unwrap_or_default();
    project.channels[0].devices.push(Device { params, ..device("Compressor") });
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(SIZE)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.get_by_label("Launcher view").click();
    harness.get_by_label("Track Drums").click();
    harness.run();
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&out).unwrap_or_else(|e| panic!("{e}"));
    for view in ["Curve", "Activity", "Meters"] {
        harness.get_by_label(view).click();
        harness.run();
        let image = harness.render().unwrap_or_else(|e| panic!("render failed: {e}"));
        image.save(out.join(format!("compressor-{}.png", view.to_lowercase()))).unwrap_or_else(|e| panic!("{e}"));
    }
}

/// A channel device's state as the project holds it, by its index.
fn channel_device_state(harness: &Harness<'static, App>, index: usize) -> String {
    harness.state().session().unwrap().project().channels[0]
        .devices
        .get(index)
        .and_then(|d| d.state.as_deref().map(|state| String::from_utf8_lossy(state).into_owned()))
        .unwrap_or_default()
}

/// A built-in effect and a MIDI effect show their parameters as controls a click changes, each
/// change one `device.setParam` that undo takes back (#679).
#[test]
fn a_built_in_devices_generated_panel_edits_its_parameters() {
    let mut project = project();
    project.channels[0].devices = vec![device("Pitch"), device("Utility")];
    let mut harness = arrangement();
    harness.state_mut().set_session(Session::new(project), &[]);
    harness.run();
    open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    let value = |harness: &Harness<'static, App>, device: usize, id: &str| {
        project_now(harness).channels[0].devices[device].params.iter().find(|p| p.id == id).map(|p| p.value)
    };
    for (device, label, id) in [(0, "Follow Scale", "followScale"), (1, "Mono", "mono")] {
        assert_eq!(value(&harness, device, id), None, "{id} starts at its default");
        harness.get_by_label(label).click();
        harness.run();
        assert_eq!(value(&harness, device, id), Some(1.0), "{label} turned on");
    }
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_ne!(value(&harness, 1, "mono"), Some(1.0), "undo takes the last change back");
    assert_eq!(value(&harness, 0, "followScale"), Some(1.0));
}

/// A press at `at`, the primary button down and up in one frame.
fn press_at(harness: &mut Harness<'static, App>, at: Pos2) {
    harness.hover_at(at);
    harness.run();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
}

/// Whether a text shape reading `text` was drawn in the last frame.
fn drew_text(harness: &Harness<'static, App>, text: &str) -> usize {
    harness
        .output()
        .shapes
        .iter()
        .filter(|shape| matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == text))
        // Not the status bar's picture of the devices, whose words are too small to read.
        .filter(|shape| shape.shape.visual_bounding_rect().height() > 4.0)
        .count()
}

/// Ctrl+R with a device's panel pressed last types on its name where it reads, as it reads: the
/// field has nothing behind it, the panel leaves its own name out (so the name is drawn once),
/// and the cursor goes after it, nothing selected. Enter renames the device (`device.rename`),
/// Escape and an emptied name leave it as it was.
#[test]
fn ctrl_r_renames_the_device_pressed_last() {
    let mut harness = arrangement();
    open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    let name = |harness: &Harness<'static, App>| project_now(harness).channels[0].devices[0].name.clone();
    let open = |harness: &mut Harness<'static, App>, label: &str| {
        let panel = harness.get_by_label(&format!("Device {label}")).rect();
        press_at(harness, Pos2::new(panel.left() + 40.0, panel.top() + 6.0));
        harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
        harness.run();
        harness.run();
        let field = harness.get_by_label("Device name");
        assert_eq!(field.value().as_deref(), Some(label), "the name as it reads");
        let field = field.rect();
        // On the name, not over the rest of the header nor the picked panel's outline above it.
        assert!(field.top() > panel.top() + 1.0, "under the outline: {field:?} in {panel:?}");
        assert!(field.width() < panel.width() / 2.0, "the name's width: {field:?} in {panel:?}");
        assert_eq!(drew_text(harness, label), 1, "the name drawn once, by the field");
        assert!(
            !harness.output().shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Rect(rect) if rect.fill.a() == u8::MAX && rect.rect.contains_rect(field)
                    && rect.rect.width() < field.width() + 8.0)),
            "nothing behind the field"
        );
    };
    open(&mut harness, "Utility");
    // The cursor is after the name, nothing selected: what is typed goes on the end.
    harness.event(egui::Event::Text(" Two".into()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(name(&harness), "Utility Two", "Enter renames the device");
    assert!(harness.query_by_label("Device name").is_none(), "and closes the field");
    open(&mut harness, "Utility Two");
    harness.event(egui::Event::Text(" Gone".into()));
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(name(&harness), "Utility Two", "Escape leaves the name");
    harness.run();
    assert_eq!(drew_text(&harness, "Utility Two"), 1, "and the panel draws it again");
    open(&mut harness, "Utility Two");
    for _ in 0.."Utility Two".len() {
        harness.key_press(Key::Backspace);
    }
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(name(&harness), "Utility Two", "an emptied name leaves it too");
}

/// An `.sd` effect with an expanded panel: a gain node, its Power toggle in both panels.
fn expanded_device() -> Device {
    use suhina_device_sdk::ui::{CustomControl, DeviceUi, UiBinding, UiGesture};
    use suhina_device_sdk::{Connection, DeviceGraph, DeviceRole, Node, Parameter, ParameterControl};
    let mut graph = DeviceGraph::new("org.example.big", "Big Gain", DeviceRole::Effect);
    graph.parameters = vec![
        Parameter::new("gain", "Gain", (0.0, 2.0), 1.0),
        Parameter::new("power", "Power", (0.0, 1.0), 0.0).control(ParameterControl::Toggle),
    ];
    graph.nodes = vec![Node::audio_input("in"), Node::gain("g", "gain"), Node::audio_output("out")];
    graph.connections = vec![Connection::new("in", "g"), Connection::new("g", "out")];
    let mut big = DeviceUi { size: [600.0, 300.0], ..DeviceUi::default() };
    big.controls.push(CustomControl {
        active_when: None,
        widget: None,
        visible_when: None,
        id: "power".into(),
        name: "Big power switch".into(),
        tooltip: String::new(),
        bounds: [20.0, 20.0, 80.0, 40.0],
        gesture: UiGesture::Toggle,
        x: Some(UiBinding::new("power")),
        y: None,
        drawing: vec![],
    });
    graph.expanded = Some(big);
    Device { state: Some(graph.to_sd().unwrap().into_bytes().into()), ..Device::new("Big Gain", DeviceKind::Sd) }
}

/// A device with an expanded panel has a button in its header that opens it over the main area;
/// a control in it is the same `device.setParam` as in the compact panel, and the close button
/// and Escape close it (#679).
#[test]
fn an_expanded_panel_opens_from_the_header_and_edits_the_same_parameters() {
    let mut project = project();
    project.channels[0].devices = vec![device("Utility"), expanded_device()];
    let mut harness = arrangement();
    harness.state_mut().set_session(Session::new(project), &[]);
    harness.run();
    open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    assert!(harness.query_by_label("Expand Utility").is_none(), "a device without one has no button");
    assert!(harness.query_by_label("Big power switch").is_none());
    harness.get_by_label("Expand Big Gain").click();
    harness.run();
    let switch = harness.get_by_label("Big power switch").rect();
    assert!(switch.top() < harness.get_by_label("Device Big Gain").rect().top(), "over the main area, above the chain");
    harness.get_by_label("Big power switch").click();
    harness.run();
    let power = |harness: &Harness<'static, App>| {
        project_now(harness).channels[0].devices[1].params.iter().find(|p| p.id == "power").map(|p| p.value)
    };
    assert_eq!(power(&harness), Some(1.0));
    harness.get_by_label("Close expanded panel").click();
    harness.run();
    assert!(harness.query_by_label("Big power switch").is_none(), "the close button closes it");
    harness.get_by_label("Expand Big Gain").click();
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Big power switch").is_none(), "Escape closes it");
    // A panel whose device goes away closes with it.
    harness.get_by_label("Expand Big Gain").click();
    harness.run();
    harness.get_by_label("Remove Big Gain").click();
    harness.run();
    assert!(harness.query_by_label("Close expanded panel").is_none());
}

/// Subtractive's Parameter Map button opens the full editor numbered with controller dials;
/// clicking a parameter and typing a number reorders it, named configurations can be saved and
/// chosen from the dropdown, and edits update the chosen configuration.
#[test]
fn subtectives_parameter_mapping_mode_edits_its_controller_dial_map() {
    let mut project = project();
    let synth =
        Device { name: "Subtractive".into(), kind: DeviceKind::Builtin("subtractive".into()), ..device("Subtractive") };
    project.channels[0].devices = vec![synth];
    let base = std::env::temp_dir().join(format!("suhina-ui-parameter-maps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut harness = arrangement();
    harness.state_mut().set_library_base(base.clone());
    harness.state_mut().set_session(Session::new(project), &[]);
    harness.run();
    open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    let state = |harness: &Harness<'static, App>| project_now(harness).channels[0].devices[0].parameter_map_state();
    let mapped = |harness: &Harness<'static, App>| {
        state(harness)
            .map(|state| state.current)
            .unwrap_or_else(|| suhina_device_registry::dial_candidates("subtractive"))
    };
    harness.get_by_label("Map parameters for Subtractive").click();
    harness.run();
    assert!(harness.query_by_label("Close expanded panel").is_some(), "mapping opens the full editor");
    assert!(harness.query_by_label("Finish parameter mapping for Subtractive").is_some());
    // Closing the expanded panel from the compact header leaves mapping mode too.
    harness.get_by_label("Close Subtractive's expanded panel").click();
    harness.run();
    assert!(harness.query_by_label("Close expanded panel").is_none());
    assert!(harness.query_by_label("Map parameter Frequency").is_none(), "the compact overlay is off again");
    harness.get_by_label("Map parameters for Subtractive").click();
    harness.run();
    assert!(harness.query_by_label("Finish parameter mapping for Subtractive").is_some());
    let click_control = |harness: &mut Harness<'static, App>, name: &str, compact: bool| {
        let label = format!("Map parameter {name}");
        let rects: Vec<egui::Rect> = harness.get_all_by_label(&label).map(|node| node.rect()).collect();
        assert_eq!(rects.len(), 2, "the compact and expanded panels both show {label}: {rects:?}");
        let at = rects
            .iter()
            .map(|rect| rect.center())
            .min_by(|a, b| {
                let order = a.y.total_cmp(&b.y);
                if compact { order.reverse() } else { order }
            })
            .unwrap();
        press_at(harness, at);
    };
    // The compact panel mirrors the numbers and can be clicked and typed in directly too.
    click_control(&mut harness, "Frequency", true);
    harness.run();
    assert_eq!(
        harness.get_by_label("Mapped").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True),
        "a mapped parameter starts enabled"
    );
    assert!(harness.get_by_label("Dial order").is_focused(), "clicking a parameter focuses its order field");
    harness.get_by_label("Dial order").type_text("2");
    harness.run();
    assert_eq!(mapped(&harness)[1], "filter_freq", "compact panel click and typed order apply");
    // Type directly in the expanded panel: no click on the order field is needed.
    click_control(&mut harness, "Frequency", false);
    harness.run();
    harness.get_by_label("Dial order").type_text("1");
    harness.run();
    let reordered = mapped(&harness);
    assert_eq!(reordered.first().map(String::as_str), Some("filter_freq"), "{reordered:?}");
    assert_eq!(reordered.len(), 54, "{reordered:?}");
    harness.get_by_label("Mapped").click();
    harness.run();
    let without = mapped(&harness);
    assert!(!without.iter().any(|id| id == "filter_freq"), "{without:?}");
    assert_eq!(without.len(), 53, "{without:?}");
    assert_eq!(harness.get_by_label("Mapped").accesskit_node().toggled(), Some(egui::accesskit::Toggled::False));
    harness.get_by_label("Mapped").click();
    harness.run();
    let again = mapped(&harness);
    assert_eq!(again.len(), 54, "{again:?}");
    assert_eq!(again.last().map(String::as_str), Some("filter_freq"), "enabling adds it at the end");

    // Save the current mapping under a name and find it in the configuration dropdown.
    harness.get_by_label("Mapping configuration name").click();
    harness.run();
    harness.get_by_label("Mapping configuration name").type_text("Live");
    harness.run();
    harness.get_by_label("Save mapping configuration").click();
    harness.run();
    let saved = state(&harness).unwrap();
    assert_eq!(saved.active.as_deref(), Some("Live"));
    assert_eq!(saved.configs.len(), 1);
    assert_eq!(saved.configs[0].0, "Live");
    assert_eq!(saved.configs[0].1, again);
    assert!(harness.query_by_label("Mapping configuration: Live").is_some());
    assert!(
        !harness.get_by_label("Delete mapping configuration").accesskit_node().is_disabled(),
        "Delete is enabled while a saved configuration is active"
    );
    assert!(
        harness.get_by_label("Save mapping configuration").accesskit_node().is_disabled(),
        "Save is inactive until a parameter changes"
    );

    // Changing a mapped parameter activates Save and leaves the saved configuration intact
    // until Save is pressed; saving with no new name overrides the chosen configuration.
    click_control(&mut harness, "Resonance", false);
    harness.run();
    harness.get_by_label("Dial order").type_text("1");
    harness.run();
    let edited = state(&harness).unwrap();
    assert_eq!(edited.active.as_deref(), Some("Live"));
    assert_eq!(edited.current[0], "filter_res");
    assert_eq!(edited.configs[0].1, again, "the saved configuration waits for Save");
    assert!(
        !harness.get_by_label("Save mapping configuration").accesskit_node().is_disabled(),
        "changing a parameter activates Save"
    );
    harness.get_by_label("Save mapping configuration").click();
    harness.run();
    let saved_over = state(&harness).unwrap();
    assert_eq!(saved_over.active.as_deref(), Some("Live"));
    assert_eq!(saved_over.configs[0].1.first().map(String::as_str), Some("filter_res"));
    assert!(
        harness.get_by_label("Save mapping configuration").accesskit_node().is_disabled(),
        "Save is inactive again once the configuration matches the map"
    );
    harness.get_by_label("Mapping configuration: Live").click();
    harness.run();
    harness.get_by_label("Default").click();
    harness.run();
    let default = state(&harness).unwrap();
    assert_eq!(default.active, None);
    assert_eq!(default.current[0], "osc1_oct", "Default is the panel order");
    assert_eq!(default.configs.len(), 1, "saved configurations stay");
    assert_eq!(default.configs[0].1.first().map(String::as_str), Some("filter_res"));
    click_control(&mut harness, "Frequency", false);
    harness.run();
    harness.get_by_label("Dial order").type_text("1");
    harness.run();
    assert!(
        !harness.get_by_label("Save mapping configuration").accesskit_node().is_disabled(),
        "changing an unsaved mapping activates Save too"
    );
    harness.get_by_label("Mapping configuration name").click();
    harness.run();
    harness.get_by_label("Mapping configuration name").type_text("Studio");
    harness.run();
    harness.get_by_label("Save mapping configuration").click();
    harness.run();
    let both = state(&harness).unwrap();
    assert_eq!(both.active.as_deref(), Some("Studio"));
    assert_eq!(both.configs.len(), 2);
    assert_eq!(both.current[0], "filter_freq");
    // Choosing Live from the dropdown restores its order; Studio still has its own.
    harness.get_by_label("Mapping configuration: Studio").click();
    harness.run();
    harness.get_by_label("Live").click();
    harness.run();
    let live = state(&harness).unwrap();
    assert_eq!(live.active.as_deref(), Some("Live"));
    assert_eq!(live.current[0], "filter_res");
    harness.get_by_label("Mapping configuration: Live").click();
    harness.run();
    harness.get_by_label("Studio").click();
    harness.run();
    assert_eq!(mapped(&harness)[0], "filter_freq");
    harness.get_by_label("Finish parameter mapping for Subtractive").click();
    harness.run();
    assert!(harness.query_by_label("Map parameter Frequency").is_none());
    harness.get_by_label("Close expanded panel").click();
    harness.run();
    // Reopened fully expanded, Parameter Map numbers every expanded control too.
    harness.get_by_label("Expand Subtractive").click();
    harness.run();
    harness.get_by_label("Map parameters for Subtractive").click();
    harness.run();
    assert!(harness.query_by_label("Map parameter Filter Freq Mod 1 Amount").is_some());
    assert!(harness.query_by_label("Map parameter Mix").is_none(), "toggles and choices are not dials");
    assert!(harness.query_by_label("Mapping configuration: Studio").is_some(), "configurations persist");
    let on_disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(base.join("Parameter Maps").join("subtractive.json")).unwrap())
            .unwrap();
    let names: Vec<&str> = on_disk["maps"].as_array().unwrap().iter().filter_map(|map| map["name"].as_str()).collect();
    assert_eq!(names, ["Live", "Studio"], "{on_disk}");
    assert_eq!(on_disk["maps"][0]["parameters"][0], "filter_res", "{on_disk}");
    assert_eq!(on_disk["maps"][1]["parameters"][0], "filter_freq", "{on_disk}");
    // Deleting the active saved configuration removes it from the device and library file but
    // keeps the current map as Custom.
    harness.get_by_label("Delete mapping configuration").click();
    harness.run();
    assert!(harness.query_by_label("Mapping configuration: Custom").is_some());
    let deleted = state(&harness).unwrap();
    assert_eq!(deleted.active, None);
    assert_eq!(deleted.configs.len(), 1);
    assert_eq!(deleted.configs[0].0, "Live");
    assert_eq!(deleted.current[0], "filter_freq", "the current map stays as Custom");
    assert!(harness.get_by_label("Delete mapping configuration").accesskit_node().is_disabled());
    let on_disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(base.join("Parameter Maps").join("subtractive.json")).unwrap())
            .unwrap();
    let names: Vec<&str> = on_disk["maps"].as_array().unwrap().iter().filter_map(|map| map["name"].as_str()).collect();
    assert_eq!(names, ["Live"], "deleting removes the entry from the library file: {on_disk}");
    // Undo restores the deleted configuration and file.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(state(&harness).unwrap().configs.len(), 2, "undo restores the deleted config");
    assert!(harness.query_by_label("Mapping configuration: Studio").is_some());
    harness.get_by_label("Finish parameter mapping for Subtractive").click();
    harness.run();
    harness.get_by_label("Close expanded panel").click();
    let _ = std::fs::remove_dir_all(&base);
}

/// The compact panel stays drawn under an expanded one, and both have a Level dial per operator:
/// the expanded one must still drag.
#[test]
fn a_dial_in_the_expanded_panel_drags_though_the_compact_panel_has_one_of_the_same_id() {
    let mut project = project();
    let synth = Device { name: "FM Synth".into(), kind: DeviceKind::Builtin("fm-synth".into()), ..device("Pitch") };
    project.channels[0].devices = vec![synth];
    let mut harness = arrangement();
    harness.state_mut().set_session(Session::new(project), &[]);
    harness.run();
    open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    harness.get_by_label("Expand FM Synth").click();
    harness.run();
    let level = harness.get_all_by_label("Level").next().unwrap().rect().center();
    harness.hover_at(level);
    harness.run();
    harness.drag_at(level);
    harness.step();
    for i in 1..=40 {
        harness.hover_at(level + vec2(0.0, i as f32));
        harness.step();
    }
    harness.drop_at(level + vec2(0.0, 40.0));
    harness.run();
    let value =
        project_now(&harness).channels[0].devices[0].params.iter().find(|p| p.id == "op1.level").map(|p| p.value);
    assert!(value.is_some_and(|v| v < 99.0), "dragging Level down lowers it, got {value:?}");
}

/// Every color a shape paints, inside groups too.
fn colors(shape: &egui::Shape, out: &mut Vec<egui::Color32>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| colors(s, out)),
        egui::Shape::Rect(rect) => out.extend([rect.fill, rect.stroke.color]),
        egui::Shape::Circle(circle) => out.extend([circle.fill, circle.stroke.color]),
        egui::Shape::LineSegment { stroke, .. } => out.push(stroke.color),
        egui::Shape::Path(path) => {
            out.push(path.fill);
            if let egui::epaint::ColorMode::Solid(color) = path.stroke.color {
                out.push(color);
            }
        }
        egui::Shape::Mesh(mesh) => out.extend(mesh.vertices.iter().map(|v| v.color)),
        _ => {}
    }
}

/// A theme's `--device-*` tokens reach the panels' drawings: one on `:root` every device's, one on
/// `#device-multiband` only Multiband's (#1236).
#[test]
fn the_device_tokens_reach_the_panels_from_the_root_and_from_one_device() {
    let mut project = demo_project();
    for (name, id) in [("Multiband", "multiband"), ("FM Synth", "fm-synth")] {
        let params = suhina_device_registry::info(id)
            .map(|info| info.params.iter().map(|p| DeviceParam::new(&*p.id, p.default)).collect())
            .unwrap_or_default();
        let device = Device { name: name.into(), kind: DeviceKind::Builtin(id.into()), params, ..device(name) };
        project.channels[0].devices.push(device);
    }
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size((2400.0, 900.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.get_by_label("Launcher view").click();
    let name = harness.get_by_label("Track Drums").rect().center();
    double_click_at(&mut harness, name);
    assert!(shows_device(&harness, "Multiband") && shows_device(&harness, "FM Synth"));
    let painted = |harness: &mut Harness<'static, App>, css: &str| {
        suhina_ui::kit::native_css::set_user_sheet(Some(css.into()));
        harness.run();
        let mut out = Vec::new();
        harness.output().shapes.iter().for_each(|s| colors(&s.shape, &mut out));
        out
    };
    let (green, magenta) = (egui::Color32::from_rgb(0, 0xFF, 0), egui::Color32::from_rgb(0xFF, 0, 0xFF));
    // `--device-series-1`'s default.
    let default = egui::Color32::from_rgb(0xF2, 0xA6, 0x5A);
    let root = painted(&mut harness, ":root { --device-series-1: #00ff00; }");
    let one = painted(&mut harness, "#device-multiband { --device-series-1: #ff00ff; }");
    // Any CSS color, its alpha too.
    let translucent = painted(&mut harness, ":root { --device-series-1: rgb(0 255 0 / 50%); }");
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(
        translucent.iter().any(|c| {
            let [r, g, b, a] = c.to_srgba_unmultiplied();
            r <= 2 && g >= 240 && b <= 2 && (1..=128).contains(&a)
        }),
        "an rgb() token with an alpha reaches the drawings translucent"
    );
    assert!(root.contains(&green), "a rule on :root reaches the drawings");
    assert!(!root.contains(&default), "on both devices");
    assert!(one.contains(&magenta), "a rule on #device-multiband reaches Multiband's drawings");
    assert!(one.contains(&default), "and leaves the FM Synth's as they were");
    // The expanded panel is in the device's scope too: opening it adds drawings in the device's
    // own `--device-display`, not in the default.
    let count = |colors: &[egui::Color32], color| colors.iter().filter(|c| **c == color).count();
    let display = egui::Color32::from_rgb(10, 17, 23);
    let css = "#device-fm-synth { --device-display: #ff00ff; }";
    let compact = painted(&mut harness, css);
    harness.get_by_label("Expand FM Synth").click();
    let expanded = painted(&mut harness, css);
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(harness.query_by_label("Close expanded panel").is_some());
    assert!(count(&expanded, magenta) > count(&compact, magenta), "the expanded canvas takes #device-fm-synth's");
    assert_eq!(count(&expanded, display), count(&compact, display), "and none of the default");
}

/// Multiband's strip dragged down stops while its crossover display is as tall as it was drawn,
/// so it can still be read and dragged on (#1772).
#[test]
fn multibands_strip_keeps_its_display_readable() {
    let mut project = project();
    let params = suhina_device_registry::info("multiband")
        .map(|info| info.params.iter().map(|p| DeviceParam::new(&*p.id, p.default)).collect())
        .unwrap_or_default();
    project.channels[0].devices = vec![Device {
        name: "Multiband".into(),
        kind: DeviceKind::Builtin("multiband".into()),
        params,
        ..device("Multiband")
    }];
    let mut harness = arrangement();
    harness.state_mut().set_session(Session::new(project), &[]);
    harness.run();
    open_clip(&mut harness, CLIP);
    harness.get_by_label("Show Devices").click();
    harness.run();
    harness.get_by_label("Expand Multiband").click();
    harness.run();
    let opened = harness.get_by_label("Close expanded panel").rect();
    let header = opened.center() - vec2(200.0, 0.0);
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
    let after = harness.get_by_label("Close expanded panel").rect();
    assert!(after.top() > opened.top(), "the header still drags: {opened:?} to {after:?}");
    let display =
        harness.get_all_by_label("Low crossover").map(|handle| handle.rect().height()).fold(0.0_f32, f32::max);
    assert!(display >= 159.0, "the display stays readable: {display} points tall");
}

/// The LFO panel's graph moves while the real engine renders and the window shows it.
#[test]
fn the_lfo_graph_moves_in_the_window_while_the_engine_plays() {
    let mut project = demo_project();
    project.channels[0].devices = vec![device("Subtractive"), device("LFO")];
    let mut renderer =
        suhina_engine::Renderer::stopped(&project, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut session = Session::new(project);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size((1900.0, 900.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    // The Subtractive panel has an LFO scope of its own; the LFO device's graph is the larger one.
    let scope = harness
        .query_all_by_label("LFO waveform")
        .map(|node| node.rect())
        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .expect("the LFO device's panel is shown");
    assert!(scope.width() > 100.0 && scope.height() > 60.0, "the LFO graph is drawn: {scope:?}");
    harness.get_by_label("Play").click();
    harness.run_steps(2);
    let trace = |harness: &Harness<'static, App>, scope: egui::Rect| -> Vec<egui::Pos2> {
        let mut points = Vec::new();
        fn walk(shape: &egui::Shape, scope: egui::Rect, points: &mut Vec<egui::Pos2>) {
            match shape {
                egui::Shape::Path(path)
                    if path.points.len() > 4 && path.points.iter().all(|p| scope.expand(2.0).contains(*p)) =>
                {
                    points.extend_from_slice(&path.points);
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, scope, points)),
                _ => {}
            }
        }
        for clipped in &harness.output().shapes {
            walk(&clipped.shape, scope, &mut points);
        }
        points
    };
    let mut block = vec![0.0f32; 480 * 2];
    let mut traces = Vec::new();
    for _ in 0..4 {
        for _ in 0..40 {
            renderer.process(&mut block);
        }
        let readouts = monitor.readouts(TrackId(1), &[1]).expect("the engine published the LFO's readouts");
        assert_eq!(readouts[6], 1.0, "the LFO reports playing");
        harness.step();
        traces.push(trace(&harness, scope));
    }
    assert!(traces.iter().all(|trace| trace.len() > 8), "the graph is drawn every frame");
    assert!(traces.windows(2).any(|w| w[0] != w[1]), "the graph moves while the engine plays");
    // The expanded panel's graph has live readouts too. The playing panel keeps asking for
    // frames, so step rather than run to settle.
    harness.get_by_label("Expand LFO").click();
    harness.run_steps(4);
    let expanded = harness
        .query_all_by_label("LFO waveform")
        .map(|node| node.rect())
        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .expect("the expanded LFO graph is drawn");
    assert!(expanded.width() > 200.0 && expanded.height() > 100.0, "the expanded graph: {expanded:?}");
    let mut expanded_traces = Vec::new();
    for _ in 0..3 {
        for _ in 0..40 {
            renderer.process(&mut block);
        }
        harness.step();
        expanded_traces.push(trace(&harness, expanded));
    }
    assert!(expanded_traces.windows(2).any(|w| w[0] != w[1]), "the expanded graph moves while the engine plays");
}
