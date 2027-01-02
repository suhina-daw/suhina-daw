// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Mixer controls in both views: track on, solo, cue, arming, faders, pan, sends, returns and inputs.

use super::*;

#[test]
fn track_pan_steps_in_whole_displayed_units_in_both_views() {
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(drums_alone()), &[]);
    let mut h = window(app);
    let pan = |h: &Harness<'static, App>| h.state().session().unwrap().project().channels[0].pan;
    for arrangement in [false, true] {
        if arrangement {
            h.get_by_label("Arrangement view").click();
            h.run();
        }
        h.get_by_label("Drums pan").click();
        h.run();
        for (key, fine, want) in [
            (Key::ArrowUp, false, 0.1),
            (Key::ArrowLeft, true, 0.08),
            (Key::ArrowRight, true, 0.1),
            (Key::ArrowDown, false, 0.),
        ] {
            h.key_press_modifiers(if fine { Modifiers::SHIFT } else { Modifiers::NONE }, key);
            h.run();
            assert_eq!(pan(&h), want, "Arrangement {arrangement}, {key:?}, Shift {fine}");
        }
    }
    let (settings, warnings) = suhina_ui::settings::Settings::from_text("arrow_whole = 3\narrow_whole_shift = 2");
    assert!(warnings.is_empty());
    let ctx = h.ctx.clone();
    h.state_mut().set_settings(&ctx, settings);
    h.run();
    h.get_by_label("Drums pan").click();
    h.run();
    h.key_press(Key::ArrowLeft);
    h.run();
    assert_eq!(pan(&h), -0.06);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.run();
    assert_eq!(pan(&h), -0.02);
}

#[test]
fn return_tracks_have_a_mixer_but_no_slots() {
    let harness = view();
    assert!(harness.query_by_label("Turn A Reverb off").is_some());
    assert!(harness.query_by_label_contains("on A Reverb").is_none());
}

#[test]
fn turning_a_track_off_is_an_edit_that_undoes() {
    let mut harness = window(demo_app());
    let muted = |h: &Harness<'static, App>| h.state().session().map(|s| s.project().channels[1].mute);
    assert_eq!(muted(&harness), Some(false));

    harness.get_by_label("Turn Bass off").click();
    harness.run();
    assert_eq!(muted(&harness), Some(true));
    assert!(harness.query_by_label("Turn Bass on").is_some());

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(muted(&harness), Some(false));
}

/// An audio track's strip, grown past the input block: it carries "Audio From" with what it is,
/// and the three monitor picks with the on one lit; the strip's picks run the same
/// `track.setAudioInput` the track menu's do. A notes track's strip has nothing of it.
#[test]
fn an_audio_tracks_strip_shows_audio_from_and_the_monitor_picks() {
    use suhina_engine::model::{ContentKinds, Monitor};
    let mut project = demo_project();
    project.tracks[0].content = ContentKinds { notes: false, audio: true };
    let name = project.tracks[0].name.clone();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut settings = suhina_ui::settings::Settings::default();
    settings.view.mixer_height = 320;
    app.set_settings(&egui::Context::default(), settings);
    let mut harness = window(app);

    // The rows are there: the source (the test's device has no channels, so eight are offered)
    // and the three monitor buttons.
    assert!(harness.query_by_label_contains(&format!("{name} audio from: No input")).is_some());
    assert!(harness.query_by_label(&format!("{name} monitor In")).is_some());
    assert!(harness.query_by_label(&format!("{name} monitor Auto")).is_some());
    assert!(harness.query_by_label(&format!("{name} monitor Off")).is_some());
    assert!(
        harness.query_by_label_contains("Keys audio from:").is_none(),
        "a track that plays notes has no audio block"
    );

    // The dropdown offers the same list the track menu's does (`audio_input_picks`, and that
    // menu is driven by the track-menu test and the hand check: under kittest's window the
    // strip's popup itself does not open — its picks are the menu's). The monitor's buttons
    // are the strip's own: driven here, with the project as the outcome.
    harness.get_by_label(&format!("{name} monitor In")).click();
    harness.run();
    let heard = |h: &Harness<'static, App>| h.state().session().map(|s| s.project().tracks[0].audio_input);
    assert_eq!(heard(&harness).map(|i| i.monitor), Some(Monitor::In));
    harness.get_by_label(&format!("{name} monitor In")).click();
    harness.run();
    assert_eq!(heard(&harness).map(|i| i.monitor), Some(Monitor::In), "the re-click changes nothing");
    // One undo takes the monitor back; clicking Auto sets it again.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(heard(&harness).map(|i| i.monitor), Some(Monitor::Auto));
    harness.get_by_label(&format!("{name} monitor Auto")).click();
    harness.run();
    assert_eq!(heard(&harness).map(|i| i.monitor), Some(Monitor::Auto));
}

#[test]
fn the_plugin_key_says_when_a_track_has_no_running_plug_in() {
    let mut harness = window(demo_app());
    // No device panel selection and no plug-in on the demo's tracks: the key says so.
    harness.get_by_label("Track Bass").click();
    harness.run();
    harness.key_press(Key::P);
    harness.run();
    assert!(
        matches!(harness.state().status(), Status::Hint(text) if text.contains("no running plug-in")),
        "{:?}",
        harness.state().status()
    );
    // The action is on the Shortcuts page under its default key, mappable like any other
    // (the keymap tests cover the default and the conflicts).
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    harness.run();
    harness.get_by_label("Settings page: Keys").click();
    harness.run();
    assert!(harness.query_by_label_contains("Open or close the selected track's plug-in editor").is_some());
    harness.key_press(Key::Escape);
    harness.run();
}

/// The demo project with only Drums heard, held notes and no sends, so what is heard is one
/// track's pan and volume.
fn drums_alone() -> suhina_engine::model::Project {
    let mut project = demo_project();
    for channel in &mut project.channels {
        channel.sends.clear();
        channel.mute = channel.id.0 != 1 && channel.id.0 <= 4;
    }
    for content in &mut project.contents {
        for lane in &mut content.lanes {
            if let suhina_engine::model::LaneData::Notes(notes) = &mut lane.data {
                notes.iter_mut().for_each(|n| n.duration = 1.0);
            }
        }
    }
    project
}

/// The level of the left and right side over the next quarter of a second of `renderer`.
fn sides(renderer: &mut suhina_engine::Renderer) -> (f64, f64) {
    let mut out = vec![0.0f32; 2 * 12_000];
    for block in out.chunks_mut(2 * 64) {
        renderer.process(block);
    }
    let rms = |side: usize| {
        let sum: f64 = out.iter().skip(side).step_by(2).map(|s| f64::from(*s).powi(2)).sum();
        (sum / 12_000.0).sqrt()
    };
    (rms(0), rms(1))
}

/// Starts playing `renderer` from the window and moves the pointer onto `label`, pressed.
fn press_while_playing(harness: &mut Harness<'static, App>, renderer: &mut suhina_engine::Renderer, label: &str) {
    harness.get_by_label("Play").click();
    // While playing the window repaints on its own: step it instead of running it to rest.
    harness.run_steps(2);
    let at = harness.get_by_label(label).rect().center();
    harness.hover_at(at);
    harness.run_steps(1);
    harness.drag_at(at);
    harness.run_steps(1);
    sides(renderer);
}

#[test]
fn a_pan_drag_is_heard_while_dragging_and_is_one_undo_step() {
    let project = drums_alone();
    let mut renderer =
        suhina_engine::Renderer::stopped(&project, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .unwrap();
    let mut session = Session::new(project);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    // Its MIDI tracks have no instrument: they play the sine tones (#1384).
    app.projects_mut().set_implicit_tones(true);
    app.set_browser_open(false);
    app.set_session(session, &[]);
    // Frames close enough together for a double-click.
    let mut harness = window_with_step(app, 1.0 / 60.0);
    let pan = |h: &Harness<'static, App>| h.state().session().map_or(f64::NAN, |s| s.project().channels[0].pan);

    press_while_playing(&mut harness, &mut renderer, "Drums pan");
    let (left, right) = sides(&mut renderer);
    assert!(left > 0.01 && (left / right - 1.0).abs() < 0.01, "{left} {right}");
    let knob = harness.get_by_label("Drums pan").rect().center();
    // Up raises the pan, 0.01 a point; the button is still held after each step.
    let mut heard = Vec::new();
    for up in [20.0, 40.0, 60.0] {
        harness.hover_at(knob - egui::vec2(0.0, up));
        harness.run_steps(1);
        let (left, right) = sides(&mut renderer);
        heard.push((pan(&harness), right / left));
    }
    for pair in heard.windows(2) {
        assert!(pair[1].0 > pair[0].0 && pair[1].1 > pair[0].1, "louder on the right as it pans: {heard:?}");
    }
    // At a pan of p the sides are cos and sin of (p + 1) * 45 degrees.
    for &(p, ratio) in &heard {
        let want = ((p + 1.0) * std::f64::consts::FRAC_PI_4).tan();
        assert!(p > 0.0 && (ratio - want).abs() < 0.05 * want, "{p}: heard {ratio}, want {want}");
    }
    harness.drop_at(knob - egui::vec2(0.0, 60.0));
    harness.run_steps(2);
    let dropped = pan(&harness);
    assert!((dropped - heard[2].0).abs() < 1e-9, "{dropped} {heard:?}");

    // The whole drag is one step: one undo goes back to the center, and there is nothing older.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_steps(2);
    assert_eq!(pan(&harness), 0.0);
    assert!(harness.state().session().is_some_and(|s| !s.can_undo()));
    // The sound glides there first, as the drag's did.
    sides(&mut renderer);
    let (left, right) = sides(&mut renderer);
    assert!((left / right - 1.0).abs() < 0.01, "{left} {right}");

    // Redo brings the drag's end back; a double-click then centers the knob as a step of its own.
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    harness.run_steps(2);
    assert_eq!(pan(&harness), dropped);
    // Half a second later, as a person would, so the clicks do not count with the drag.
    harness.run_steps(30);
    for _ in 0..2 {
        harness.hover_at(knob);
        harness.drag_at(knob);
        harness.drop_at(knob);
        harness.step();
    }
    harness.run_steps(2);
    assert_eq!(pan(&harness), 0.0);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_steps(2);
    assert_eq!(pan(&harness), dropped);
}

#[test]
fn a_volume_drag_in_the_arrangement_is_heard_while_dragging_and_is_one_undo_step() {
    let project = drums_alone();
    let mut renderer =
        suhina_engine::Renderer::stopped(&project, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .unwrap();
    let mut session = Session::new(project);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    // Its MIDI tracks have no instrument: they play the sine tones (#1384).
    app.projects_mut().set_implicit_tones(true);
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let volume = |h: &Harness<'static, App>| h.state().session().map_or(f64::NAN, |s| s.project().channels[0].volume);

    press_while_playing(&mut harness, &mut renderer, "Drums volume");
    let (before, _) = sides(&mut renderer);
    let field = harness.get_by_label("Drums volume").rect().center();
    // Left lowers the volume, 0.25 dB a point: 24 points is about -6 dB, 48 about -12 dB.
    let mut heard = Vec::new();
    for left in [24.0, 48.0] {
        harness.hover_at(field - egui::vec2(left, 0.0));
        harness.run_steps(1);
        let (left, _) = sides(&mut renderer);
        heard.push((volume(&harness), left / before));
    }
    for &(gain, ratio) in &heard {
        assert!(gain < 0.6 && (ratio - gain).abs() < 0.02, "heard {ratio} at a gain of {gain}: {heard:?}");
    }
    assert!(heard[1].0 < heard[0].0, "{heard:?}");
    harness.drop_at(field - egui::vec2(48.0, 0.0));
    harness.run_steps(2);

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_steps(2);
    assert_eq!(volume(&harness), 1.0);
    assert!(harness.state().session().is_some_and(|s| !s.can_undo()));
}

#[test]
fn solo_is_exclusive_unless_ctrl_is_held() {
    let mut harness = window(demo_app());
    let solos = |h: &Harness<'static, App>| {
        h.state().session().map(|s| s.project().channels.iter().take(4).map(|c| c.solo).collect::<Vec<_>>())
    };
    harness.get_by_label("Solo Drums").click();
    harness.run();
    harness.get_by_label("Solo Keys").click();
    harness.run();
    assert_eq!(solos(&harness), Some(vec![false, false, true, false]));
    harness.get_by_label("Solo Vox").click_modifiers(Modifiers::COMMAND);
    harness.run();
    assert_eq!(solos(&harness), Some(vec![false, false, true, true]));

    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness.get_by_label("End solo on Keys").click();
    harness.run();
    assert_eq!(solos(&harness), Some(vec![false, false, false, true]));
}

#[test]
fn the_cue_button_cues_a_track_in_both_views_and_undoes() {
    let mut harness = window(demo_app());
    let cues = |h: &Harness<'static, App>| {
        h.state().session().map(|s| s.project().channels.iter().take(4).map(|c| c.cue).collect::<Vec<_>>())
    };
    harness.get_by_label("Cue Keys on the headphones").click();
    harness.run();
    harness.get_by_label("Cue Drums on the headphones").click();
    harness.run();
    // Not exclusive: several tracks can be cued at once.
    assert_eq!(cues(&harness), Some(vec![true, false, true, false]));

    // The Arrangement's headers have the button once Settings shows it (hidden by default).
    harness.get_by_label("Arrangement view").click();
    harness.run();
    assert!(harness.query_by_label("Stop cueing Keys").is_none(), "no Cue button in the headers by default");
    let mut settings = harness.state().settings().clone();
    settings.view.track_buttons.cue = true;
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    harness.get_by_label("Stop cueing Keys").click();
    harness.run();
    assert_eq!(cues(&harness), Some(vec![true, false, false, false]));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(cues(&harness), Some(vec![true, false, true, false]));
}

#[test]
fn arming_is_exclusive_unless_ctrl_is_held_and_changes_no_project() {
    let mut harness = window(demo_app());
    let armed = |h: &Harness<'static, App>| {
        h.state().session().map(|s| s.project().tracks.iter().take(4).map(|t| s.is_armed(t.id)).collect::<Vec<_>>())
    };
    harness.get_by_label("Arm Drums for recording").click();
    harness.run();
    harness.get_by_label("Arm Keys for recording").click();
    harness.run();
    assert_eq!(armed(&harness), Some(vec![false, false, true, false]));
    harness.get_by_label("Arm Vox for recording").click_modifiers(Modifiers::COMMAND);
    harness.run();
    assert_eq!(armed(&harness), Some(vec![false, false, true, true]));
    assert!(!harness.state().session().is_some_and(Session::can_undo), "arming is not an edit");

    // The Arrangement headers show it and disarm too.
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness.get_by_label("Disarm Keys").click();
    harness.run();
    assert_eq!(armed(&harness), Some(vec![false, false, false, true]));
    assert!(harness.query_by_label("Disarm Vox").is_some());
    // Return tracks play no notes: nothing to arm.
    assert!(harness.query_by_label("Arm A Reverb for recording").is_none());
}

#[test]
fn a_tracks_menu_chooses_the_midi_port_and_channel_it_hears() {
    use suhina_engine::model::{MidiInput, MidiPort};
    let mut app = demo_app();
    app.projects_mut().set_midi_system(std::sync::Arc::new(StandMidi(vec![
        ("Keys In".into(), "Keys In#1".into()),
        ("Pads In".into(), "Pads In#1".into()),
    ])));
    let mut harness = window(app);
    let input = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .and_then(|s| s.project().tracks.iter().find(|t| t.name == "Keys").map(|t| t.midi_input.clone()))
    };
    harness.get_by_label("Track Keys").click_secondary();
    harness.run();
    harness.get_by_label_contains("MIDI input: All ports").click();
    harness.run();
    harness.get_by_label("Pads In").click();
    harness.run();
    assert_eq!(
        input(&harness),
        Some(MidiInput { port: MidiPort::Named("Pads In".into()), channel: None, ..Default::default() })
    );

    harness.get_by_label("Track Keys").click_secondary();
    harness.run();
    harness.get_by_label_contains("MIDI input: Pads In").click();
    harness.run();
    harness.get_by_label("Ch 10").click();
    harness.run();
    assert_eq!(
        input(&harness),
        Some(MidiInput { port: MidiPort::Named("Pads In".into()), channel: Some(10), ..Default::default() })
    );
    assert!(harness.state().session().is_some_and(Session::can_undo), "an edit, saved with the project");
}

#[test]
fn an_audio_track_is_armed_to_hear_its_input_and_its_menu_chooses_the_channels() {
    use suhina_engine::model::{AudioInput, ContentKinds, InputChannels, Monitor};
    let mut project = demo_project();
    project.tracks[0].content = ContentKinds { notes: false, audio: true };
    let name = project.tracks[0].name.clone();
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label(&format!("Arm {name} for recording")).click();
    harness.run();
    assert!(harness.state().session().is_some_and(|s| s.is_armed(suhina_engine::model::TrackId(1))));

    let input = |h: &Harness<'static, App>| h.state().session().map(|s| s.project().tracks[0].audio_input);
    harness.get_by_label(&format!("Track {name}")).click_secondary();
    harness.run();
    harness.get_by_label_contains("Audio input: No input").click();
    harness.run();
    assert!(harness.query_by_label_contains("No input device").is_some(), "says why only eight are offered");
    harness.get_by_label("In 3/4").click();
    harness.run();
    assert_eq!(input(&harness), Some(AudioInput { channels: InputChannels::Stereo(3), monitor: Monitor::Auto }));
    harness.get_by_label(&format!("Track {name}")).click_secondary();
    harness.run();
    harness.get_by_label_contains("Audio input: In 3/4").click();
    harness.run();
    harness.get_by_label("Monitor in").click();
    harness.run();
    assert_eq!(input(&harness), Some(AudioInput { channels: InputChannels::Stereo(3), monitor: Monitor::In }));
    // A track that plays notes has a MIDI input instead.
    harness.get_by_label("Track Keys").click_secondary();
    harness.run();
    assert!(harness.query_by_label_contains("MIDI input:").is_some());
    assert!(harness.query_by_label_contains("Audio input:").is_none());
}

/// A linear gain in dB, as the engine keeps it.
pub(super) fn gain_of(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

#[test]
fn the_wheel_raises_a_silent_fader_from_the_bottom_of_its_scale() {
    let mut harness = arrangement_app();
    harness.state_mut().run(&Action::new("track.setVolume", json!({ "tracks": [1], "db": "-inf" })));
    harness.run();
    let at = harness.get_by_label("Drums volume").rect().center();
    harness.hover_at(at);
    harness.run();
    // Ctrl and one line of the wheel turned up, which moves a value.
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 1.0),
        modifiers: Modifiers::COMMAND,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    // -inf plus a step stayed -inf: a fader turned all the way down could not be raised.
    let volume = harness.state().session().map(|s| s.project().channels[0].volume).unwrap_or(0.0);
    assert!((volume - gain_of(-69.0)).abs() < 1e-9, "one tick up from the -70 dB floor: {volume}");
}

#[test]
fn dragging_one_fader_of_a_selection_moves_every_track_in_proportion() {
    let mut harness = arrangement_app();
    harness.state_mut().run(&Action::new("track.setVolume", json!({ "tracks": [1], "db": -6.0 })));
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
    harness.run();
    let volumes = |h: &Harness<'static, App>| -> Vec<f64> {
        h.state().session().map(|s| s.project().channels.iter().map(|c| c.volume).collect()).unwrap_or_default()
    };
    let before = volumes(&harness);

    // 20 points left along the field is 5 dB quieter: for the track whose field was dragged, and
    // for the other track of the selection, so what was between them stays.
    let at = harness.get_by_label("Drums volume").rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.step();
    harness.hover_at(at - egui::vec2(20.0, 0.0));
    harness.step();
    harness.step();
    // While it is dragged each field shows its own value moved, not the one being dragged: the
    // other track's is set every frame (#1278).
    for (track, was) in ["Drums", "Bass"].iter().zip(&before) {
        let shown = harness.get_by_label(&format!("{track} volume")).value();
        let wanted = format!("{:.1}", 20.0 * was.log10() - 5.0);
        assert_eq!(shown.as_deref(), Some(wanted.as_str()), "{track}");
    }
    harness.drop_at(at - egui::vec2(20.0, 0.0));
    harness.run();
    let after = volumes(&harness);
    assert!(before.iter().all(|v| *v > 0.0), "{before:?}");
    // Each lands 5 dB below where it was, set to a tenth of a dB as the Launcher view's strips
    // set a selection (`track.setMixerValues`).
    for (track, (was, now)) in ["Drums", "Bass"].iter().zip(before.iter().zip(&after)) {
        let moved = 20.0 * now.log10() - 20.0 * was.log10();
        assert!((moved + 5.0).abs() <= 0.05 + 1e-9, "{track}: {was} -> {now} ({moved:.3} dB)");
    }
}

/// A pan drag on one track of three selected in the Arrangement moves every one of them while the
/// button is held, each by as much as the one dragged and within -1 to 1, and they stay where
/// they were left, also from hard left past the center (#1278).
#[test]
fn dragging_one_pan_of_a_selection_moves_every_track_as_it_moves() {
    let mut harness = arrangement_app();
    let tracks = ["Drums", "Bass", "Keys"];
    let pan_of = |h: &Harness<'static, App>, name: &str| -> f64 {
        let Some(project) = h.state().session().map(Session::project) else { return f64::NAN };
        let channel = project.tracks.iter().find(|t| t.name == name).and_then(|t| t.channel);
        channel.and_then(|c| project.channel(c)).map_or(f64::NAN, |c| c.pan)
    };
    let id = |h: &Harness<'static, App>, name: &str| -> u32 {
        h.state().session().and_then(|s| s.project().tracks.iter().find(|t| t.name == name)).map_or(0, |t| t.id.0)
    };
    for (name, pan) in tracks.iter().zip([-1.0, -0.8, -0.6]) {
        let track = id(&harness, name);
        harness.state_mut().run(&Action::new("track.setPan", json!({ "tracks": [track], "pan": pan })));
    }
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    for name in ["Bass", "Keys"] {
        harness.get_by_label(&format!("Track {name}")).click_modifiers(Modifiers::COMMAND);
        harness.run();
    }

    // Up raises a pan, on a bar and on a knob alike: 150 points is 1.5 to the right.
    let at = harness.get_by_label("Drums pan").rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.step();
    for step in 1..=3 {
        harness.hover_at(at - egui::vec2(0.0, 50.0 * step as f32));
        harness.step();
    }
    harness.step();
    let held: Vec<f64> = tracks.iter().map(|name| pan_of(&harness, name)).collect();
    assert!((held[0] - 0.5).abs() < 0.011, "the dragged track follows the drag while held: {held:?}");
    assert!((held[1] - 0.7).abs() < 0.011 && (held[2] - 0.9).abs() < 0.011, "the others move with it: {held:?}");
    harness.drop_at(at - egui::vec2(0.0, 150.0));
    harness.run();
    let after: Vec<f64> = tracks.iter().map(|name| pan_of(&harness, name)).collect();
    for (was, now) in held.iter().zip(&after) {
        assert!((was - now).abs() < 0.011, "they stay where they were left: {held:?} -> {after:?}");
    }
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    let undone: Vec<f64> = tracks.iter().map(|name| pan_of(&harness, name)).collect();
    assert_eq!(undone, [-1.0, -0.8, -0.6], "the drag is one undo step");
}

/// A track's volume and its send to A Reverb in dB, the bottom of the range for none.
fn levels(harness: &Harness<'static, App>, track: &str) -> (f64, f64) {
    let db = |gain: f64| if gain > 0.0 { (20.0 * gain.log10()).max(-70.0) } else { -70.0 };
    let Some(project) = harness.state().session().map(Session::project) else { return (-70.0, -70.0) };
    let channel_of = |name: &str| project.tracks.iter().find(|t| t.name == name).and_then(|t| t.channel);
    let Some(channel) = channel_of(track).and_then(|c| project.channel(c)) else { return (-70.0, -70.0) };
    let send = channel.sends.iter().find(|s| Some(s.target) == channel_of("A Reverb"));
    (db(channel.volume), send.map_or(-70.0, |s| db(s.level)))
}

/// Drags `label` up by `points` in steps, the pointer still held at the end.
fn drag_up(harness: &mut Harness<'static, App>, label: &str, points: f32) -> egui::Pos2 {
    let at = harness.get_by_label(label).rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.step();
    let to = at - egui::vec2(0.0, points);
    harness.hover_at(to);
    harness.step();
    to
}

#[test]
fn a_send_dragged_on_a_selection_moves_every_track_s_send_in_one_undo_step() {
    let mut harness = window(demo_app());
    let tracks = ["Drums", "Bass"];
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
    harness.run();
    let before = tracks.map(|t| levels(&harness, t).1);

    let to = drag_up(&mut harness, "Bass send to A Reverb", 20.0);
    // Heard while it is dragged, on both.
    let during = tracks.map(|t| levels(&harness, t).1);
    for (was, now) in before.iter().zip(&during) {
        assert!(now > was, "louder while dragged: {was} to {now}");
    }
    harness.drop_at(to);
    harness.step();
    harness.step();
    for (track, was) in tracks.iter().zip(&before) {
        let now = levels(&harness, track).1;
        assert!((now - was - 5.0).abs() < 0.11, "{track}: {was} to {now}");
    }
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(tracks.map(|t| levels(&harness, t).1), before, "one undo takes the whole drag back");
}

#[test]
fn ctrl_and_shift_on_a_channel_strip_select_as_on_a_header() {
    let mut harness = window(demo_app());
    harness.get_by_label("Track Drums").click();
    harness.run();
    let click_strip = |harness: &mut Harness<'static, App>, track: &str, modifiers: Modifiers| {
        // The background padding beside the controls.
        let strip = harness.get_by_label(&format!("{track} channel strip")).rect();
        let at = egui::pos2(strip.right() - 2.0, strip.center().y);
        harness.hover_at(at);
        harness.run();
        harness.event(egui::Event::ModifiersChanged(modifiers));
        harness.step();
        for pressed in [true, false] {
            harness.input_mut().events.push(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            });
            harness.step();
        }
        harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
        harness.run();
    };
    let selected = |harness: &Harness<'static, App>| {
        let project = harness.state().session().map(Session::project);
        let mut names: Vec<String> = harness
            .state()
            .selected_tracks()
            .iter()
            .filter_map(|id| project?.tracks.iter().find(|t| t.id == *id).map(|t| t.name.clone()))
            .collect();
        names.sort();
        names
    };
    click_strip(&mut harness, "Bass", Modifiers::COMMAND);
    assert_eq!(selected(&harness), ["Bass", "Drums"], "Ctrl adds");
    click_strip(&mut harness, "Bass", Modifiers::COMMAND);
    assert_eq!(selected(&harness), ["Drums"], "and takes out");
    click_strip(&mut harness, "Keys", Modifiers::SHIFT);
    assert_eq!(selected(&harness), ["Bass", "Drums", "Keys"], "Shift takes the run of columns");
    click_strip(&mut harness, "Bass", Modifiers::NONE);
    assert_eq!(selected(&harness), ["Bass"], "a plain click selects it alone");
}

#[test]
fn a_send_knob_stops_at_0_db() {
    let mut harness = window(demo_app());
    let to = drag_up(&mut harness, "Bass send to A Reverb", 1000.0);
    harness.drop_at(to);
    harness.step();
    harness.step();
    assert!(levels(&harness, "Bass").1.abs() < 1e-9, "{}", levels(&harness, "Bass").1);
}

#[test]
fn a_launcher_fader_dragged_on_a_selection_keeps_the_tracks_apart() {
    let mut harness = window(demo_app());
    harness.state_mut().run(&Action::new("track.setVolume", json!({ "tracks": [1], "db": -12.0 })));
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
    harness.run();
    let apart = |h: &Harness<'static, App>| levels(h, "Bass").0 - levels(h, "Drums").0;
    let before = apart(&harness);
    let bass_before = levels(&harness, "Bass").0;
    assert!(before.abs() > 1.0, "{before}");
    let to = drag_up(&mut harness, "Bass volume", 10.0);
    assert!(levels(&harness, "Bass").0 > bass_before + 0.11, "Bass moved up from {bass_before}");
    assert!((apart(&harness) - before).abs() < 0.11, "while dragged: {before} to {}", apart(&harness));
    harness.drop_at(to);
    harness.step();
    harness.step();
    assert!((apart(&harness) - before).abs() < 0.11, "after: {before} to {}", apart(&harness));
}

#[test]
fn a_double_click_on_a_selected_fader_sets_every_track_to_its_default() {
    // Frames close enough together for a double-click.
    let mut harness = window_with_step(demo_app(), 1.0 / 60.0);
    harness.state_mut().run(&Action::new("track.setVolume", json!({ "tracks": ["Drums"], "db": -6.0 })));
    harness.state_mut().run(&Action::new("track.setVolume", json!({ "tracks": ["Bass"], "db": -12.0 })));
    harness.run();
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
    harness.run();
    assert!((levels(&harness, "Drums").0 + 6.0).abs() < 0.01 && (levels(&harness, "Bass").0 + 12.0).abs() < 0.01);
    // A second later, as a person would: clicks close together count as more than two.
    harness.run_steps(60);
    let at = harness.get_by_label("Bass volume").rect().center();
    for _ in 0..2 {
        harness.hover_at(at);
        harness.drag_at(at);
        harness.drop_at(at);
        harness.step();
    }
    harness.run_steps(2);
    for track in ["Drums", "Bass"] {
        assert!(levels(&harness, track).0.abs() < 0.01, "{track}: {}", levels(&harness, track).0);
    }
}

#[test]
fn a_selections_track_on_and_solo_buttons_take_the_whole_selection() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
    harness.run();
    harness.get_by_label("Turn Drums off").click();
    harness.run();
    let muted: Vec<bool> =
        harness.state().session().map(|s| s.project().channels.iter().map(|c| c.mute).collect()).unwrap_or_default();
    assert!(muted[0] && muted[1], "both selected tracks went quiet: {muted:?}");

    harness.get_by_label("Solo Drums").click();
    harness.run();
    let soloed: Vec<bool> =
        harness.state().session().map(|s| s.project().channels.iter().map(|c| c.solo).collect()).unwrap_or_default();
    assert!(soloed[0] && soloed[1], "and both soloed together: {soloed:?}");
}

#[test]
fn a_return_in_the_arrangement_has_a_tracks_controls_and_main_a_volume_bar_and_they_grow_upward() {
    let mut harness = arrangement_app();
    let volume = harness.get_by_label("A Reverb volume").rect();
    let pan = harness.get_by_label("A Reverb pan").rect();
    assert!(volume.right() < pan.left() && volume.width() >= 40.0);
    harness.get_by_label("Expand A Reverb").click();
    harness.run();
    // A return's header is a track's: volume and pan, its on switch, its automation lanes.
    for label in ["A Reverb volume", "A Reverb pan", "Turn A Reverb off"] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    assert!(harness.query_by_label("Show automation of A Reverb").is_some(), "its automation lanes button");
    harness.get_by_label("Sends on Drums").click();
    harness.run();
    assert!(harness.query_by_label("Drums send to A Reverb").is_some(), "a track's send knob");
    assert!(harness.query_by_label("A Reverb send to A Reverb").is_none(), "no send on a return");
    // Main: a bar a drag sets, up or across, one undo step.
    let main = |h: &Harness<'static, App>| {
        let p = h.state().session().unwrap().project();
        p.channels.iter().find(|c| c.role == suhina_engine::model::ChannelRole::Master).map(|c| c.volume).unwrap()
    };
    let bar = harness.get_by_label("Main volume").rect().center();
    // A drag through `path`, each point a frame, then undone: the volume it left and the pointer
    // while it was dragged.
    let drag = |harness: &mut Harness<'static, App>, path: &[egui::Vec2]| {
        harness.hover_at(bar);
        harness.step();
        harness.drag_at(bar);
        harness.step();
        for by in path {
            harness.hover_at(bar + *by);
            harness.step();
        }
        let icon = harness.output().platform_output.cursor_icon;
        harness.drop_at(bar + path.last().copied().unwrap_or_default());
        harness.run_steps(3);
        let dragged = main(harness);
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run_steps(3);
        assert!((main(harness) - 1.0).abs() < 1e-9, "one undo step");
        (dragged, icon)
    };
    // The pointer over it stays as it is, and a drag hides it, as every value drag does.
    harness.hover_at(bar);
    harness.step();
    assert_eq!(harness.output().platform_output.cursor_icon, egui::CursorIcon::Default);
    let (hidden, icon) = drag(&mut harness, &[egui::vec2(-10.0, 0.0), egui::vec2(-20.0, 0.0), egui::vec2(-40.0, 0.0)]);
    assert!(hidden < 1.0, "dragged left, quieter: {hidden}");
    assert_eq!(icon, egui::CursorIcon::None, "hidden while dragged, though it chose an axis");
    // Settings › Hide pointer while dragging off: a drag shows the arrow of the way it goes.
    let ctx = harness.ctx.clone();
    let settings = suhina_ui::settings::Settings { drag_hides_pointer: false, ..harness.state().settings().clone() };
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    let (left, icon) = drag(&mut harness, &[egui::vec2(-10.0, 0.0), egui::vec2(-20.0, 0.0), egui::vec2(-40.0, 0.0)]);
    assert!(left < 1.0, "dragged left, quieter: {left}");
    assert_eq!(icon, egui::CursorIcon::ResizeHorizontal);
    let (down, icon) = drag(&mut harness, &[egui::vec2(0.0, 10.0), egui::vec2(0.0, 20.0), egui::vec2(0.0, 40.0)]);
    assert!((down - left).abs() < 1e-9, "dragged down as far, as quiet: {down} and {left}");
    assert_eq!(icon, egui::CursorIcon::ResizeVertical);
    // The axis the drag moves along first stays the drag's: 20 points right is 5 dB louder, and
    // the 40 points down after it move nothing.
    let (right, icon) = drag(&mut harness, &[egui::vec2(10.0, 0.0), egui::vec2(20.0, 0.0), egui::vec2(20.0, 40.0)]);
    assert!((right - 10f64.powf(5.0 / 20.0)).abs() < 1e-3, "right, then down: {right}");
    assert_eq!(icon, egui::CursorIcon::ResizeHorizontal, "the arrow of the axis it chose");
    // Let go of, the pointer is as it was.
    harness.hover_at(bar);
    harness.run_steps(2);
    assert_eq!(harness.output().platform_output.cursor_icon, egui::CursorIcon::Default);

    // The fixed rows grow upward: Main's top edge dragged up 30 points takes its bar and the
    // return above it up as far.
    let (bar_top, reverb_top) =
        (harness.get_by_label("Main volume").rect().top(), harness.get_by_label("A Reverb volume").rect().top());
    let edge = egui::pos2(harness.get_by_label("Main volume").rect().center().x, bar_top - 1.0);
    harness.hover_at(edge);
    harness.step();
    harness.drag_at(edge);
    harness.step();
    for y in [-10.0, -20.0, -30.0] {
        harness.hover_at(edge + egui::vec2(0.0, y));
        harness.step();
    }
    harness.drop_at(edge + egui::vec2(0.0, -30.0));
    harness.run_steps(3);
    assert_eq!(harness.get_by_label("Main volume").rect().top(), bar_top - 30.0);
    assert_eq!(harness.get_by_label("A Reverb volume").rect().top(), reverb_top - 30.0);
}

#[test]
fn hide_returns_takes_the_return_rows_out_of_the_arrangement_and_show_brings_them_back() {
    let mut harness = arrangement_app();
    assert!(harness.query_by_label("A Reverb volume").is_some());
    harness.get_by_label("Hide FX tracks").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("A Reverb volume").is_none(), "the return's row is gone");
    assert!(harness.query_by_label("Main volume").is_some(), "Main stays");
    assert!(harness.state().settings().view.returns_hidden, "kept as a setting");
    harness.get_by_label("Show FX tracks").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("A Reverb volume").is_some(), "back again");
}

/// Bass's send to the A Reverb return in the project: level and before the fader.
fn bass_send(harness: &Harness<'static, App>) -> Option<(f64, bool)> {
    let project = harness.state().session()?.project();
    let bass = project.tracks.iter().find(|t| t.name == "Bass")?.channel?;
    let reverb = project.tracks.iter().find(|t| t.name == "A Reverb")?.channel?;
    let send = project.channel(bass)?.sends.iter().find(|s| s.target == reverb)?;
    Some((send.level, send.pre_fader))
}

#[test]
fn a_send_knob_sets_the_send_level_and_its_menu_the_mode() {
    let mut harness = window(demo_app());
    let before = bass_send(&harness).map(|(level, _)| 20.0 * level.log10()).unwrap_or_default();
    let knob = harness.get_by_label("Bass send to A Reverb").rect().center();
    harness.hover_at(knob);
    harness.run();
    // Stepped: the send is heard while it is dragged, an edit every frame (#705).
    harness.drag_at(knob);
    harness.step();
    harness.hover_at(knob - egui::vec2(0.0, 10.0));
    harness.step();
    let during = bass_send(&harness).map(|(level, _)| 20.0 * level.log10()).unwrap_or_default();
    assert!(during > before, "louder while dragged: {before} to {during}");
    harness.hover_at(knob - egui::vec2(0.0, 20.0));
    harness.step();
    harness.drop_at(knob - egui::vec2(0.0, 20.0));
    harness.step();
    harness.step();
    // 20 points up at 0.25 dB a point: 5 dB louder, rounded to 0.1 dB.
    let after = bass_send(&harness).map(|(level, _)| 20.0 * level.log10()).unwrap_or_default();
    assert!((after - before - 5.0).abs() < 0.11, "{before} to {after}");

    harness.get_by_label("Bass send to A Reverb").click_secondary();
    harness.run();
    harness.get_by_label("Before the fader (pre)").click();
    harness.run();
    assert_eq!(bass_send(&harness).map(|(_, pre)| pre), Some(true));

    // Two undo steps: the mode, then the level.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    let undone = bass_send(&harness).map(|(level, pre)| (20.0 * level.log10(), pre));
    assert!(undone.is_some_and(|(db, pre)| (db - before).abs() < 1e-9 && !pre), "{undone:?}");
}

#[test]
fn a_group_s_menu_recolors_the_tracks_inside_it() {
    let mut harness = window(demo_app());
    harness.state_mut().run(&Action::new("track.group", json!({ "tracks": ["Drums", "Bass"] })));
    harness.run();
    let track = |h: &Harness<'static, App>, name: &str| {
        h.state().session().and_then(|s| s.project().tracks.iter().find(|t| t.name == name).cloned())
    };
    let group = track(&harness, "Drums").and_then(|t| t.parent).unwrap();
    let (name, color) =
        harness.state().session().and_then(|s| s.project().track(group).map(|t| (t.name.clone(), t.color))).unwrap();
    assert_ne!(track(&harness, "Drums").and_then(|t| t.color), color);
    harness.get_by_label(&format!("Track {name}")).click_secondary();
    harness.run();
    harness.get_by_label("Recolor group").click();
    harness.run();
    for inside in ["Drums", "Bass"] {
        assert_eq!(track(&harness, inside).and_then(|t| t.color), color, "{inside}");
    }
}

/// Two drags of one knob are two undo steps: the window ends a drag's gesture when the mouse is
/// let go, though both drags name the same gesture (#1146).
#[test]
fn a_drag_ends_on_mouse_up_and_the_next_drag_is_a_step_of_its_own() {
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(drums_alone()), &[]);
    let mut harness = window_with_step(app, 1.0 / 60.0);
    let pan = |h: &Harness<'static, App>| h.state().session().map_or(f64::NAN, |s| s.project().channels[0].pan);
    let knob = harness.get_by_label("Drums pan").rect().center();
    let drag = |harness: &mut Harness<'static, App>, up: f32| {
        harness.hover_at(knob);
        harness.run_steps(1);
        harness.drag_at(knob);
        harness.run_steps(1);
        for step in 1..=3 {
            harness.hover_at(knob - egui::vec2(0.0, up * step as f32 / 3.0));
            harness.run_steps(1);
        }
        harness.drop_at(knob - egui::vec2(0.0, up));
        harness.run_steps(2);
        // Half a second later, as a person would, so the two drags are not a double-click.
        harness.run_steps(30);
    };
    drag(&mut harness, 20.0);
    let first = pan(&harness);
    drag(&mut harness, 40.0);
    let second = pan(&harness);
    assert!(second > first && first > 0.0, "{first} {second}");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_steps(2);
    assert_eq!(pan(&harness), first, "one undo takes back the second drag only");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_steps(2);
    assert_eq!(pan(&harness), 0.0);
}

/// Main's A–B crossfader: a drag changes the project's value, the value is heard (the command
/// runs), and one drag is one undo step; a double-click centers it.
#[test]
fn the_main_crossfader_drags_and_undoes_as_one_step() {
    // Frames close enough together for the double-click at the end.
    let mut harness = window_with_step(demo_app(), 1.0 / 60.0);
    let value = |h: &Harness<'static, App>| h.state().session().map_or(f64::NAN, |s| s.project().crossfader.0);
    assert_eq!(value(&harness), 0.5);
    let at = harness.get_by_label("Main crossfader").rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.step();
    for i in 1..=10 {
        harness.hover_at(at + egui::vec2(i as f32 * 3.0, 0.0));
        harness.step();
    }
    harness.drop_at(at + egui::vec2(30.0, 0.0));
    harness.run();
    let moved = value(&harness);
    assert!(moved > 0.5, "dragging right moves toward B: {moved}");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(value(&harness), 0.5, "one drag is one undo step");
    // A double-click centers the crossfader, even after a value from elsewhere.
    harness.state_mut().run(&Action::new("mixer.setCrossfader", json!({ "value": 0.8 })));
    harness.run();
    assert!((value(&harness) - 0.8).abs() < 1e-9);
    double_click_at(&mut harness, at);
    assert_eq!(value(&harness), 0.5, "a double-click centers the crossfader");
}

/// Each track strip has one A/B/off button: a click cycles the track's assign, and one undo
/// takes it back.
#[test]
fn a_tracks_crossfade_button_cycles_a_b_off() {
    let mut harness = window(demo_app());
    let assign = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .and_then(|s| s.project().track(suhina_engine::model::TrackId(1)).map(|t| t.crossfade_assign))
    };
    use suhina_engine::model::CrossfadeAssign;
    assert!(harness.query_by_label("Drums crossfade: Off").is_some());
    harness.get_by_label("Drums crossfade: Off").click();
    harness.run();
    assert_eq!(assign(&harness), Some(CrossfadeAssign::A));
    assert!(harness.query_by_label("Drums crossfade: A").is_some());
    harness.get_by_label("Drums crossfade: A").click();
    harness.run();
    assert_eq!(assign(&harness), Some(CrossfadeAssign::B));
    harness.get_by_label("Drums crossfade: B").click();
    harness.run();
    assert_eq!(assign(&harness), Some(CrossfadeAssign::Off));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(assign(&harness), Some(CrossfadeAssign::B), "one click, one step");
}

/// The colors of the edges drawn exactly around `rect`.
fn edges_at(harness: &Harness<'static, App>, rect: egui::Rect) -> Vec<egui::Color32> {
    let around = |shape: &egui::epaint::RectShape| {
        shape.stroke.width > 1.0
            && (shape.rect.min - rect.min).length() < 0.5
            && (shape.rect.max - rect.max).length() < 0.5
    };
    let shapes = &harness.output().shapes;
    shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(shape) if around(shape) => Some(shape.stroke.color),
            _ => None,
        })
        .collect()
}

/// The words drawn inside `rect`.
fn words_in(harness: &Harness<'static, App>, rect: egui::Rect) -> Vec<String> {
    let shapes = &harness.output().shapes;
    shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if rect.contains(text.visual_bounding_rect().center()) => {
                Some(text.galley.text().to_owned())
            }
            _ => None,
        })
        .collect()
}

/// The color of the crossed-out speaker drawn inside `rect`, if one is: its cone.
fn speaker_in(harness: &Harness<'static, App>, rect: egui::Rect) -> Option<egui::Color32> {
    harness.output().shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Path(path) if path.closed && path.points.iter().all(|p| rect.contains(*p)) => Some(path.fill),
        _ => None,
    })
}

/// A track's on switch shows its number on and off, and marks a track its mute silences with a
/// crossed-out speaker in both views: on a strip in red with a red edge, in an Arrangement header, gray
/// already, with no red. Soloed, the track is heard, so the mark goes.
#[test]
fn a_muted_track_keeps_its_number_and_is_marked_silent_in_both_views() {
    let red = suhina_ui::kit::theme::default_color("recording").unwrap();
    for (mut harness, strip) in [(window(demo_app()), true), (arrangement_app(), false)] {
        let on = harness.get_by_label("Turn Keys off").rect();
        assert_eq!(words_in(&harness, on), ["3"]);
        assert_eq!(speaker_in(&harness, on), None, "a track that is on has no mark");
        harness.get_by_label("Turn Keys off").click();
        harness.run();
        let off = harness.get_by_label("Turn Keys on").rect();
        assert_eq!(words_in(&harness, off), ["3"], "its number stays");
        let speaker = speaker_in(&harness, off).expect("a muted track is marked");
        assert_eq!((speaker == red, edges_at(&harness, off).contains(&red)), (strip, strip));
        harness.get_by_label("Solo Keys").click();
        harness.run();
        let soloed = harness.get_by_label("Turn Keys on").rect();
        assert_eq!(speaker_in(&harness, soloed), None, "a solo makes it heard");
    }
}

/// However short the fader, its scale keeps the label of 0 dB.
#[test]
fn the_fader_scale_labels_0_db_at_every_height() {
    for height in [100, 166, 260, 470] {
        let mut app = demo_app();
        let mut settings = app.settings().clone();
        settings.view.mixer_height = height;
        app.set_settings(&egui::Context::default(), settings);
        let harness = window(app);
        let fader = harness.get_by_label("Drums volume").rect();
        let scale = egui::Rect::from_min_max(egui::pos2(fader.left() - 20.0, fader.top()), fader.left_bottom());
        let labels = words_in(&harness, scale);
        assert!(labels.iter().any(|label| label == "0"), "{height}: {labels:?}");
    }
}

/// A pan drawn as a field is filled from its middle to the side it is turned to, in the track's
/// color, over its whole height.
#[test]
fn a_pan_field_is_filled_toward_the_side_it_is_turned_to() {
    let mut harness = arrangement_app();
    let fills = |harness: &Harness<'static, App>| -> Vec<egui::Rect> {
        let pan = harness.get_by_label("Drums pan").rect();
        let shapes = harness.output().shapes.iter();
        let inside = shapes.filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(fill) if fill.fill.a() > 0 && pan.expand(0.5).contains_rect(fill.rect) => Some(fill.rect),
            _ => None,
        });
        inside.filter(|rect| rect.width() < pan.width() - 1.0 && rect.height() > pan.height() - 1.0).collect()
    };
    assert!(fills(&harness).is_empty(), "in the middle there is no fill");
    for (pan, left) in [(-0.6, true), (0.6, false)] {
        let params = serde_json::json!({ "tracks": ["Drums"], "pan": pan });
        harness.state_mut().projects_mut().execute("track.setPan", &params).unwrap();
        harness.state_mut().note_outside_change();
        harness.run_steps(30);
        let middle = harness.get_by_label("Drums pan").rect().center().x;
        let fill = *fills(&harness).first().expect("a fill");
        assert!(fill.width() > 5.0, "{pan}: {fill:?}");
        let (near, far) = if left { (fill.right(), fill.left()) } else { (fill.left(), fill.right()) };
        assert!((near - middle).abs() <= 1.0 && (far < middle) == left, "{pan}: {fill:?} around {middle}");
    }
}

/// The crossfader's button shows nothing on a track that is on neither side until the pointer is on
/// its pan, so no "Off" stands beside a pan; a track with a side always shows it.
#[test]
fn the_crossfader_s_button_shows_only_a_side_or_under_the_pointer() {
    let mut harness = window(demo_app());
    let words = |harness: &Harness<'static, App>, label: &str| {
        let rect = harness.get_by_label(label).rect();
        words_in(harness, rect.expand(1.0))
    };
    assert!(words(&harness, "Drums crossfade: Off").is_empty());
    let at = harness.get_by_label("Drums pan").rect().center();
    harness.hover_at(at);
    harness.run_steps(4);
    assert_eq!(words(&harness, "Drums crossfade: Off"), ["A/B"]);
    harness.get_by_label("Drums crossfade: Off").click();
    harness.run_steps(8);
    harness.event(egui::Event::PointerGone);
    harness.run_steps(8);
    assert_eq!(words(&harness, "Drums crossfade: A"), ["A"]);
}

/// Drags the volume `label` by `points` up in steps of one, with `modifiers`, and lets go; what it
/// was at after each step, and at the end.
#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn drag_volume_up(harness: &mut Harness<'static, App>, label: &str, points: i32, modifiers: Modifiers) -> Vec<f64> {
    let db = |harness: &Harness<'static, App>| {
        20.0 * harness.state().session().unwrap().project().channels[0].volume.log10()
    };
    let at = harness.get_by_label(label).rect().center();
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.drag_at(at);
    harness.run_steps(2);
    let mut seen = Vec::new();
    for step in 1..=points.abs() {
        harness.hover_at(at - egui::vec2(0.0, (step * points.signum()) as f32));
        harness.run_steps(2);
        seen.push(db(harness));
    }
    harness.drop_at(at - egui::vec2(0.0, points as f32));
    harness.run_steps(4);
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    seen.push(db(harness));
    seen
}

/// The window in the Launcher or the Arrangement view, Drums at `db` and the default volume `default`.
#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn at_volume(arrangement: bool, db: f64, default: i16) -> Harness<'static, App> {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.volume_default = default;
    app.set_settings(&egui::Context::default(), settings.clone());
    let mut harness = window_with_step(app, 1.0 / 60.0);
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    if arrangement {
        harness.get_by_label("Arrangement view").click();
        harness.run();
    }
    let params = serde_json::json!({ "tracks": ["Drums"], "db": db });
    harness.state_mut().projects_mut().execute("track.setVolume", &params).unwrap();
    harness.state_mut().note_outside_change();
    harness.run_steps(30);
    harness
}

/// A dragged volume stops at the default level on its way and comes loose as the drag goes on, on
/// a strip's fader and on a header's bar; with Shift it does not stop.
#[test]
fn a_dragged_volume_stops_at_the_default_level_and_comes_loose() {
    for (arrangement, default) in [(false, 0), (true, 0), (false, -60), (true, -60)] {
        let stop = f64::from(default) / 10.0;
        let mut harness = at_volume(arrangement, stop - 3.0, default);
        let seen = drag_volume_up(&mut harness, "Drums volume", 30, Modifiers::NONE);
        // A point is a quarter of a dB on a bar, and more than one on so short a fader.
        let stopped = seen.iter().filter(|db| (**db - stop).abs() < 1e-9).count();
        assert!(stopped >= if arrangement { 6 } else { 1 }, "{arrangement} {stop}: {seen:?}");
        assert!(seen.windows(2).all(|pair| pair[0] <= pair[1]), "never back: {seen:?}");
        assert!(*seen.last().unwrap() > stop + 1.0, "it comes loose: {seen:?}");
    }
    let mut harness = at_volume(true, -0.5, 0);
    let seen = drag_volume_up(&mut harness, "Drums volume", 30, Modifiers::SHIFT);
    assert!(seen.iter().any(|db| db.abs() > 1e-6 && db.abs() < 0.45), "Shift passes it by: {seen:?}");
}

/// Let go at the stop, the volume is the default level to the last digit; a double-click puts it
/// there from anywhere.
#[test]
fn a_volume_let_go_at_the_stop_or_double_clicked_is_the_default_level() {
    for (arrangement, default) in [(false, 0), (true, 0), (true, -60)] {
        let stop = f64::from(default) / 10.0;
        let mut harness = at_volume(arrangement, stop - 3.0, default);
        let seen = drag_volume_up(&mut harness, "Drums volume", 30, Modifiers::NONE);
        let steps = seen.iter().position(|db| (*db - stop).abs() < 1e-9).expect("a stop") as i32 + 1;
        let mut harness = at_volume(arrangement, stop - 3.0, default);
        let seen = drag_volume_up(&mut harness, "Drums volume", steps, Modifiers::NONE);
        assert!((seen.last().unwrap() - stop).abs() < 1e-9, "{seen:?}");
        let mut harness = at_volume(arrangement, -20.0, default);
        let at = harness.get_by_label("Drums volume").rect().center();
        double_click_at(&mut harness, at);
        harness.run_steps(8);
        let db = 20.0 * harness.state().session().unwrap().project().channels[0].volume.log10();
        assert!((db - stop).abs() < 1e-9, "a double-click: {db}");
    }
}

/// A dragged pan stops in the middle on its way across and comes loose as the drag goes on, on a
/// strip and on a header; let go there it is the middle to the last digit. Shift passes it by.
#[test]
fn a_dragged_pan_stops_in_the_middle_and_comes_loose() {
    fn drag(arrangement: bool, from: f64, points: i32, modifiers: Modifiers) -> Vec<f64> {
        let mut harness = at_volume(arrangement, 0.0, 0);
        let params = serde_json::json!({ "tracks": ["Drums"], "pan": from });
        harness.state_mut().projects_mut().execute("track.setPan", &params).unwrap();
        harness.state_mut().note_outside_change();
        harness.run_steps(30);
        let at = harness.get_by_label("Drums pan").rect().center();
        harness.event(egui::Event::ModifiersChanged(modifiers));
        harness.drag_at(at);
        harness.run_steps(2);
        let mut seen = Vec::new();
        for step in 1..=points {
            harness.hover_at(at - egui::vec2(0.0, step as f32));
            harness.run_steps(2);
            seen.push(harness.state().session().unwrap().project().channels[0].pan);
        }
        harness.drop_at(at - egui::vec2(0.0, points as f32));
        harness.run_steps(4);
        seen.push(harness.state().session().unwrap().project().channels[0].pan);
        seen
    }
    for arrangement in [false, true] {
        let seen = drag(arrangement, -0.2, 45, Modifiers::NONE);
        assert!(seen.iter().filter(|pan| **pan == 0.0).count() >= 6, "{arrangement}: {seen:?}");
        assert!(*seen.last().unwrap() > 0.1, "it comes loose: {seen:?}");
        let steps = seen.iter().position(|pan| *pan == 0.0).expect("a stop") as i32 + 2;
        assert_eq!(*drag(arrangement, -0.2, steps, Modifiers::NONE).last().unwrap(), 0.0, "let go at the stop");
        let fine = drag(arrangement, -0.05, 45, Modifiers::SHIFT);
        assert!(fine.iter().any(|pan| *pan != 0.0 && pan.abs() < 0.035), "Shift passes it by: {fine:?}");
    }
}

/// Drags the Inserts heading of Bass to the strip of `to` with `modifiers` held, stopped with
/// Escape when `escape`.
#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn drag_inserts_of_bass(h: &mut Harness<'static, App>, to: &str, modifiers: Modifiers, escape: bool) {
    let from = h.get_by_label("Inserts of Bass").rect().center();
    let to = h.get_by_label(&format!("{to} channel strip")).rect().center();
    h.event(egui::Event::ModifiersChanged(modifiers));
    h.hover_at(from);
    h.run_steps(2);
    h.drag_at(from);
    h.run_steps(2);
    for step in 1..=4 {
        h.hover_at(from + (to - from) * (step as f32 / 4.0));
        h.run_steps(1);
    }
    if escape {
        h.key_press(Key::Escape);
        h.run_steps(2);
    }
    h.event(egui::Event::ModifiersChanged(modifiers));
    h.drop_at(to);
    h.run_steps(4);
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}

/// The Inserts heading dragged to another track's strip takes the whole chain: with Ctrl copied,
/// folded devices as folded, otherwise moved; let go on its own strip or stopped with Escape, nothing.
#[test]
fn the_inserts_heading_drags_every_device_to_another_track() {
    for launcher in [true, false] {
        let mut app = demo_app();
        let mut settings = app.settings().clone();
        settings.view.mixer_height = 440;
        settings.view.arrangement_mixer_height = 440;
        app.set_settings(&egui::Context::default(), settings);
        if let Ok(session) = app.projects_mut().session_mut(None) {
            for _ in 0..2 {
                session.execute("device.add", &json!({ "track": "Bass", "id": "utility" })).unwrap();
            }
            let last = session.project().channels.iter().find(|c| c.name == "Bass").unwrap().devices.len() - 1;
            let fold = json!({ "track": "Bass", "device": last, "collapsed": true });
            session.execute("device.setCollapsed", &fold).unwrap();
        }
        let mut harness = window(app);
        if !launcher {
            harness.get_by_label("Arrangement view").click();
            harness.run_steps(4);
            harness.key_press_modifiers(Modifiers::SHIFT, Key::M);
            harness.run_steps(6);
        }
        // Each device's name on `track`, a folded one's in brackets.
        let chain = |h: &Harness<'static, App>, track: &str| -> Vec<String> {
            let p = h.state().session().unwrap().project();
            let id = p.tracks.iter().find(|t| t.name == track).unwrap().id;
            let shown = |d: &suhina_engine::model::Device| match p.collapsed_devices.contains(&d.id) {
                true => format!("[{}]", d.name),
                false => d.name.clone(),
            };
            p.channel_of_track(id).unwrap().devices.iter().map(shown).collect()
        };
        let (bass, vox) = (chain(&harness, "Bass"), chain(&harness, "Vox"));
        assert!(bass.len() >= 2 && bass.last().unwrap().starts_with('['), "{bass:?}");
        drag_inserts_of_bass(&mut harness, "Bass", Modifiers::NONE, false);
        drag_inserts_of_bass(&mut harness, "Vox", Modifiers::COMMAND, true);
        assert_eq!((chain(&harness, "Bass"), chain(&harness, "Vox")), (bass.clone(), vox.clone()), "nothing yet");
        drag_inserts_of_bass(&mut harness, "Vox", Modifiers::COMMAND, false);
        assert_eq!(chain(&harness, "Bass"), bass, "copied, launcher {launcher}");
        let copied = chain(&harness, "Vox");
        assert!(bass.iter().all(|d| copied.contains(d)), "{bass:?} in {copied:?}");
        harness.state_mut().projects_mut().execute("edit.undo", &json!({})).unwrap();
        harness.state_mut().note_outside_change();
        harness.run_steps(4);
        assert_eq!(chain(&harness, "Vox"), vox, "one undo step");
        drag_inserts_of_bass(&mut harness, "Vox", Modifiers::NONE, false);
        assert!(chain(&harness, "Bass").is_empty(), "moved, launcher {launcher}");
        assert_eq!(chain(&harness, "Vox"), copied);
    }
}

/// Onto a bus only the effects go: the instrument stays where notes play, copied or moved.
#[test]
fn the_inserts_heading_takes_only_the_effects_to_a_bus() {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.mixer_height = 440;
    app.set_settings(&egui::Context::default(), settings);
    let names = |h: &Harness<'static, App>, track: &str| -> Vec<String> {
        let p = h.state().session().unwrap().project();
        let id = p.tracks.iter().find(|t| t.name == track).unwrap().id;
        p.channel_of_track(id).unwrap().devices.iter().map(|d| d.name.clone()).collect()
    };
    if let Ok(session) = app.projects_mut().session_mut(None) {
        let count = session.project().channels.iter().find(|c| c.name == "Bass").unwrap().devices.len();
        for _ in 0..count {
            session.execute("device.remove", &json!({ "track": "Bass", "device": 0 })).unwrap();
        }
        session.execute("device.add", &json!({ "track": "Bass", "id": "sampler" })).unwrap();
        session.execute("bus.add", &json!({ "name": "Glue" })).unwrap();
    }
    let mut harness = window(app);
    let instrument = names(&harness, "Bass");
    assert_eq!(instrument.len(), 1);
    drag_inserts_of_bass(&mut harness, "Glue", Modifiers::COMMAND, false);
    assert!(names(&harness, "Glue").is_empty(), "nothing but an instrument");
    for _ in 0..2 {
        harness.state_mut().projects_mut().execute("device.add", &json!({ "track": "Bass", "id": "utility" })).unwrap();
    }
    harness.state_mut().note_outside_change();
    harness.run_steps(4);
    drag_inserts_of_bass(&mut harness, "Glue", Modifiers::COMMAND, false);
    assert_eq!((names(&harness, "Bass").len(), names(&harness, "Glue").len()), (3, 2), "the effects copied");
    drag_inserts_of_bass(&mut harness, "Glue", Modifiers::NONE, false);
    assert_eq!(names(&harness, "Bass"), instrument, "moved, the instrument left");
    assert_eq!(names(&harness, "Glue").len(), 4);
}

/// A row of a strip's Inserts, or all of them by the heading, dragged along the strip's own list with
/// Ctrl is copied to the place under the pointer and picked there, in one undo step; without Ctrl a
/// row moves. The heading copies the effects alone, as a track holds one instrument. A press on the
/// heading's switch carries nothing.
#[test]
fn devices_are_copied_along_their_own_strip() {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.mixer_height = 560;
    app.set_settings(&egui::Context::default(), settings);
    if let Ok(session) = app.projects_mut().session_mut(None) {
        let count = session.project().channels.iter().find(|c| c.name == "Bass").unwrap().devices.len();
        for _ in 0..count {
            session.execute("device.remove", &json!({ "track": "Bass", "device": 0 })).unwrap();
        }
        for id in ["sampler", "eq", "delay"] {
            session.execute("device.add", &json!({ "track": "Bass", "id": id })).unwrap();
        }
    }
    let mut harness = window(app);
    let chain = |h: &Harness<'static, App>| -> Vec<String> {
        let p = h.state().session().unwrap().project();
        let id = p.tracks.iter().find(|t| t.name == "Bass").unwrap().id;
        p.channel_of_track(id).unwrap().devices.iter().map(|d| d.name.clone()).collect()
    };
    let [sampler, eq, delay] = <[String; 3]>::try_from(chain(&harness)).unwrap();
    let row = |h: &Harness<'static, App>, name: &str| h.get_by_label(&format!("Show {name} on Bass")).rect();
    let carried = |h: &Harness<'static, App>| {
        let id = egui::Id::unique(suhina_ui::interaction::drop::DEVICE_CARRYING);
        h.ctx.data(|d| d.get_temp::<(suhina_engine::model::TrackId, usize)>(id)).is_some()
    };
    let drag = |h: &mut Harness<'static, App>, from: egui::Pos2, to: egui::Pos2, modifiers: Modifiers| {
        h.event(egui::Event::ModifiersChanged(modifiers));
        h.hover_at(from);
        h.run_steps(2);
        h.drag_at(from);
        h.run_steps(2);
        assert!(!carried(h), "a press alone carries nothing");
        for step in 1..=4 {
            h.hover_at(from + (to - from) * (step as f32 / 4.0));
            h.run_steps(1);
        }
        h.event(egui::Event::ModifiersChanged(modifiers));
        h.drop_at(to);
        h.run_steps(4);
        h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
        h.run_steps(2);
    };
    let undo = |h: &mut Harness<'static, App>| {
        h.state_mut().projects_mut().execute("edit.undo", &json!({})).unwrap();
        h.state_mut().note_outside_change();
        h.run_steps(4);
    };
    let names = |list: [&String; 4]| list.map(String::clone).to_vec();
    let end = row(&harness, &delay).center_bottom() - egui::vec2(0.0, 2.0);

    let from = row(&harness, &eq).center();
    drag(&mut harness, from, end, Modifiers::COMMAND);
    assert_eq!(chain(&harness), names([&sampler, &eq, &delay, &eq]), "copied to the end");
    undo(&mut harness);
    assert_eq!(chain(&harness), [&sampler, &eq, &delay].map(String::clone), "one undo step");

    // Right after itself, a place it could not move to.
    let after = row(&harness, &eq).center_bottom() - egui::vec2(0.0, 2.0);
    let grip = row(&harness, &eq).center() - egui::vec2(20.0, 5.0);
    drag(&mut harness, grip, after, Modifiers::COMMAND);
    assert_eq!(chain(&harness), names([&sampler, &eq, &eq, &delay]));
    undo(&mut harness);

    let from = row(&harness, &eq).center();
    drag(&mut harness, from, end, Modifiers::NONE);
    assert_eq!(chain(&harness), [&sampler, &delay, &eq].map(String::clone), "moved without Ctrl");
    undo(&mut harness);

    // A second instrument is refused, and nothing changes.
    let from = row(&harness, &sampler).center();
    drag(&mut harness, from, end, Modifiers::COMMAND);
    assert_eq!(chain(&harness).len(), 3);

    let title = harness.get_by_label("Inserts of Bass").rect().center();
    drag(&mut harness, title, end, Modifiers::NONE);
    assert_eq!(chain(&harness).len(), 3, "all of them have no other place to move to");
    drag(&mut harness, title, end, Modifiers::COMMAND);
    let all = [&sampler, &eq, &delay, &eq, &delay].map(String::clone);
    assert_eq!(chain(&harness), all, "the effects copied, the instrument not");
    undo(&mut harness);

    // Held down, and even dragged off it, the switch takes nothing along.
    let switch = harness.get_by_label("Bypass every device on Bass").rect().center();
    harness.hover_at(switch);
    harness.run_steps(2);
    harness.drag_at(switch);
    harness.run_steps(2);
    assert!(!carried(&harness));
    harness.hover_at(switch + egui::vec2(30.0, 40.0));
    harness.run_steps(2);
    assert!(!carried(&harness));
    harness.drop_at(switch + egui::vec2(30.0, 40.0));
    harness.run_steps(2);
}

/// Devices picked in a strip's Inserts, Ctrl one by one and Shift the run, are lit there as their
/// panels in the detail area are, and the other way round; the list scrolls to one picked below.
#[test]
fn picked_devices_show_in_the_strip_and_the_detail_area_alike() {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.mixer_height = 440;
    app.set_settings(&egui::Context::default(), settings);
    let ids = ["utility", "eq", "delay", "compressor", "limiter", "reverb"];
    if let Ok(session) = app.projects_mut().session_mut(None) {
        let count = session.project().channels.iter().find(|c| c.name == "Bass").unwrap().devices.len();
        for _ in 0..count {
            session.execute("device.remove", &json!({ "track": "Bass", "device": 0 })).unwrap();
        }
        for (at, id) in ids.iter().enumerate() {
            session.execute("device.add", &json!({ "track": "Bass", "id": id })).unwrap();
            session
                .execute("device.setCollapsed", &json!({ "track": "Bass", "device": at, "collapsed": true }))
                .unwrap();
        }
    }
    let mut harness = window(app);
    let names: Vec<String> = {
        let p = harness.state().session().unwrap().project();
        let id = p.tracks.iter().find(|t| t.name == "Bass").unwrap().id;
        p.channel_of_track(id).unwrap().devices.iter().map(|d| d.name.clone()).collect()
    };
    let row = |h: &Harness<'static, App>, at: usize| {
        h.query_by_label(&format!("Show {} on Bass", names[at])).map(|node| node.rect())
    };
    // The rows with an edge in the selection's color.
    let edge = suhina_ui::kit::theme::default_color("selection").unwrap();
    let lit = |h: &Harness<'static, App>| -> Vec<usize> {
        let edges: Vec<egui::Rect> = h
            .output()
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.stroke.color == edge && rect.stroke.width > 0.0 => Some(rect.rect),
                _ => None,
            })
            .collect();
        let shown =
            |at: usize| row(h, at).is_some_and(|r| edges.iter().any(|e| e.contains(r.center()) && e.height() < 24.0));
        (0..names.len()).filter(|at| shown(*at)).collect()
    };
    let click = |h: &mut Harness<'static, App>, at: egui::Pos2, modifiers: Modifiers| {
        h.event(egui::Event::ModifiersChanged(modifiers));
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(1);
        h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
        h.run_steps(3);
    };
    let at = |h: &Harness<'static, App>, i: usize| row(h, i).unwrap().center();
    let first = at(&harness, 0);
    click(&mut harness, first, Modifiers::NONE);
    assert_eq!(lit(&harness), [0]);
    let third = at(&harness, 2);
    click(&mut harness, third, Modifiers::COMMAND);
    assert_eq!(lit(&harness), [0, 2], "Ctrl adds one");
    click(&mut harness, first, Modifiers::NONE);
    click(&mut harness, third, Modifiers::SHIFT);
    assert_eq!(lit(&harness), [0, 1, 2], "Shift takes the run");
    // Below, the last panel, whose row the strip has no room for until it is picked.
    assert!(row(&harness, 5).is_none(), "more devices than fit");
    let panel = harness.get_by_label(&format!("Device {}", names[5])).rect().center();
    click(&mut harness, panel, Modifiers::NONE);
    assert_eq!(lit(&harness), [5]);
}

/// Several devices picked and dragged to another track's strip are picked there, moved or copied, so
/// the next key acts on them; an undo takes the picks back with them, and a refused drag leaves
/// them where they are.
#[test]
fn dragged_devices_stay_picked_on_the_track_they_land_on() {
    for launcher in [true, false] {
        let mut app = demo_app();
        let mut settings = app.settings().clone();
        settings.view.mixer_height = 560;
        settings.view.arrangement_mixer_height = 560;
        // A low fader, and below a higher window: every row of Bass shows, also where Suhina draws the
        // title bar (Windows) and the views are that much lower.
        settings.view.strip_fader = 100;
        app.set_settings(&egui::Context::default(), settings);
        if let Ok(session) = app.projects_mut().session_mut(None) {
            for (track, ids) in
                [("Bass", ["sampler", "eq", "delay", "limiter"].as_slice()), ("Vox", &["utility", "reverb"])]
            {
                let count = session.project().channels.iter().find(|c| c.name == track).unwrap().devices.len();
                for _ in 0..count {
                    session.execute("device.remove", &json!({ "track": track, "device": 0 })).unwrap();
                }
                for id in ids {
                    session.execute("device.add", &json!({ "track": track, "id": id })).unwrap();
                }
            }
            session.execute("track.add", &json!({ "kind": "audio", "name": "Wave" })).unwrap();
        }
        let mut harness = window(app);
        harness.set_size(egui::vec2(SIZE.0, SIZE.1 + 200.0));
        harness.run_steps(4);
        if !launcher {
            harness.get_by_label("Arrangement view").click();
            harness.run_steps(4);
            harness.key_press_modifiers(Modifiers::SHIFT, Key::M);
            harness.run_steps(6);
        }
        // Its label counts the devices that do not fit.
        assert!(harness.query_by_label("Inserts menu of Bass").is_some(), "every row shows: launcher {launcher}");
        let chain = |h: &Harness<'static, App>, track: &str| -> Vec<String> {
            let p = h.state().session().unwrap().project();
            let id = p.tracks.iter().find(|t| t.name == track).unwrap().id;
            p.channel_of_track(id).unwrap().devices.iter().map(|d| d.name.clone()).collect()
        };
        let bass = chain(&harness, "Bass");
        let vox = chain(&harness, "Vox");
        let click = |h: &mut Harness<'static, App>, device: &str, track: &str, modifiers: Modifiers| {
            h.get_by_label(&format!("Show {device} on {track}")).click_modifiers(modifiers);
            h.run_steps(4);
        };
        let drag = |h: &mut Harness<'static, App>, device: &str, to: &str, modifiers: Modifiers| {
            let from = h.get_by_label(&format!("Show {device} on Bass")).rect().center();
            let to = h.get_by_label(&format!("{to} channel strip")).rect().center();
            h.event(egui::Event::ModifiersChanged(modifiers));
            h.hover_at(from);
            h.run_steps(2);
            h.drag_at(from);
            h.run_steps(2);
            for step in 1..=4 {
                h.hover_at(from + (to - from) * (step as f32 / 4.0));
                h.run_steps(1);
            }
            h.event(egui::Event::ModifiersChanged(modifiers));
            h.drop_at(to);
            h.run_steps(4);
            h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
            h.run_steps(4);
        };
        let delete = |h: &mut Harness<'static, App>| {
            h.key_press(Key::Delete);
            h.run_steps(4);
        };
        let undo = |h: &mut Harness<'static, App>| {
            h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
            h.run_steps(4);
        };
        // The equalizer and the limiter, not the delay between them.
        let picked = [bass[1].clone(), bass[3].clone()];
        let landed = [vox.clone(), picked.to_vec()].concat();
        for copy in [false, true] {
            click(&mut harness, &picked[0], "Bass", Modifiers::NONE);
            click(&mut harness, &picked[1], "Bass", Modifiers::COMMAND);
            drag(&mut harness, &picked[0], "Vox", if copy { Modifiers::COMMAND } else { Modifiers::NONE });
            assert_eq!(chain(&harness, "Vox"), landed, "launcher {launcher}, copy {copy}");
            delete(&mut harness);
            assert_eq!(chain(&harness, "Vox"), vox, "both are still picked: launcher {launcher}, copy {copy}");
            undo(&mut harness);
            undo(&mut harness);
            assert_eq!((chain(&harness, "Bass"), chain(&harness, "Vox")), (bass.clone(), vox.clone()));
        }
        // Undone, the picks go back with the devices, and Delete takes those.
        click(&mut harness, &picked[0], "Bass", Modifiers::NONE);
        click(&mut harness, &picked[1], "Bass", Modifiers::COMMAND);
        drag(&mut harness, &picked[0], "Vox", Modifiers::NONE);
        undo(&mut harness);
        delete(&mut harness);
        assert_eq!(chain(&harness, "Vox"), vox, "launcher {launcher}");
        assert_eq!(chain(&harness, "Bass"), [bass[0].clone(), bass[2].clone()], "launcher {launcher}");
        undo(&mut harness);
        // Refused: an instrument on an audio track. It stays picked where it is.
        click(&mut harness, &bass[0], "Bass", Modifiers::NONE);
        drag(&mut harness, &bass[0], "Wave", Modifiers::NONE);
        assert_eq!((chain(&harness, "Bass"), chain(&harness, "Wave")), (bass.clone(), vec![]));
        delete(&mut harness);
        assert_eq!(chain(&harness, "Bass"), bass[1..], "launcher {launcher}");
    }
}

/// With a track selected and its menu open, the arrows move through the menu's entries and Enter runs
/// the one they are on; the track's volume behind it stays. Closed, they mix the track again.
#[test]
fn the_arrows_move_in_an_open_menu_and_not_the_volume_behind_it() {
    use egui_kittest::kittest::NodeT;
    let mut harness = window(demo_app());
    harness.get_by_label("Arrangement view").click();
    harness.run_steps(4);
    harness.get_by_label("Track Drums").click();
    harness.run_steps(4);
    let volume = |h: &Harness<'static, App>| h.state().session().unwrap().project().channels[0].volume;
    let tracks = |h: &Harness<'static, App>| h.state().session().unwrap().project().tracks.len();
    let (level, count) = (volume(&harness), tracks(&harness));
    harness.get_by_label("Track Drums").click_secondary();
    harness.run_steps(4);
    let on = |h: &Harness<'static, App>| {
        h.query_by_label("Insert FX track").is_some_and(|entry| entry.accesskit_node().is_focused())
    };
    for _ in 0..80 {
        if on(&harness) {
            break;
        }
        harness.key_press(Key::ArrowDown);
        harness.run_steps(3);
    }
    assert!(on(&harness), "the arrows reach the entry");
    assert_eq!(volume(&harness), level, "and leave the volume");
    harness.key_press(Key::Enter);
    harness.run_steps(6);
    assert_eq!(tracks(&harness), count + 1, "Enter runs it");
    assert!(harness.query_by_label("Insert FX track").is_none(), "and the menu closed");
    harness.get_by_label("Track Drums").click();
    harness.run_steps(4);
    harness.key_press(Key::ArrowDown);
    harness.run_steps(4);
    assert!(volume(&harness) < level, "closed, the arrows mix the track again");
}
