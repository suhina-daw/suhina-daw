// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Splitting and consolidating clips in the Arrangement view (`docs/spec/arrangement-editing.md`
//! › Splitting, Consolidating): the menu entries and the keys become `clip.split` and
//! `clip.consolidate`.

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use suhina_engine::model::Clip;
use suhina_session::Session;
use suhina_ui::demo::demo_project;
use suhina_ui::{App, kit::theme};

/// `harness`'s track headers on the right of the timeline, where these tests drag their edge.
fn headers_right(harness: &mut Harness<'static, App>) {
    let mut settings = harness.state().settings().clone();
    settings.track_headers = Some(suhina_ui::settings::Side::Right);
    // Every button a header can have, the Cue button too (hidden by default).
    settings.view.track_buttons.cue = true;
    let ctx = harness.ctx.clone();
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
}

fn arrangement(session: Session) -> Harness<'static, App> {
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1600.0, 800.0))
        .with_step_dt(0.25)
        .with_max_steps(4)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness
}

fn drums(harness: &Harness<'static, App>) -> Vec<Clip> {
    harness.state().session().map(|s| s.project().arrangement.lanes[0].clips.clone()).unwrap_or_default()
}

#[test]
fn split_here_cuts_a_clip_where_it_was_right_clicked() {
    let mut harness = arrangement(Session::new(demo_project()));
    let before = drums(&harness);
    // Fill is four bars from beat 112; a right-click in its middle is beat 120, on the bar grid.
    harness.get_by_label("Clip Fill on Drums at bar 29").click_secondary();
    harness.run();
    harness.get_by_label("Split here").click();
    harness.run();
    let after = drums(&harness);
    assert_eq!(after.len(), before.len() + 1);
    let parts: Vec<(f64, f64)> =
        after.iter().filter(|c| c.start >= 112.0 && c.start < 128.0).map(|c| (c.start, c.length)).collect();
    assert_eq!(parts, [(112.0, 8.0), (120.0, 8.0)]);
}

/// Ctrl+E splits the selected clip where its body was clicked, never at the playhead (#1186).
#[test]
fn ctrl_e_splits_the_selected_clip_where_it_was_clicked_not_at_the_playhead() {
    let project = demo_project();
    let mut renderer =
        suhina_engine::Renderer::stopped(&project, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .unwrap_or_else(|e| {
                panic!("{e}");
            });
    let mut session = Session::new(project);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut harness = arrangement(session);
    let click = |harness: &mut Harness<'static, App>, renderer: &mut suhina_engine::Renderer, at: egui::Pos2| {
        harness.hover_at(at);
        harness.run();
        harness.drag_at(at);
        harness.drop_at(at);
        harness.run();
        renderer.process(&mut [0.0f32; 2 * 64]);
        harness.run();
    };
    // Fill picked whole by its name bar, and the playhead put inside it from the ruler (bar 30,
    // beat 116): nothing was clicked inside the clip, so nothing is split.
    let fill = harness.get_by_label("Clip Fill on Drums at bar 29").rect();
    click(&mut harness, &mut renderer, fill.center_top() + egui::vec2(0.0, 6.0));
    let ruler = harness.get_by_label("Ruler").rect();
    let beat_width = harness.state().arrangement().beat_width;
    click(&mut harness, &mut renderer, egui::pos2(fill.left() + 4.0 * beat_width, ruler.center().y));
    let before = drums(&harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::E);
    harness.run();
    assert_eq!(drums(&harness), before, "no split at the playhead");

    // A click in its body, 4 beats in (on the grid line at or before it): Ctrl+E cuts there.
    click(&mut harness, &mut renderer, egui::pos2(fill.left() + 4.05 * beat_width, fill.bottom() - 6.0));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::E);
    harness.run();
    let parts: Vec<(f64, f64)> =
        drums(&harness).iter().filter(|c| c.start >= 112.0 && c.start < 128.0).map(|c| (c.start, c.length)).collect();
    assert_eq!(parts, [(112.0, 4.0), (116.0, 12.0)]);
}

#[test]
fn ctrl_j_consolidates_the_selected_clip_and_undo_brings_it_back() {
    let mut harness = arrangement(Session::new(demo_project()));
    let before = drums(&harness);
    harness.get_by_label("Clip Fill on Drums at bar 29").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::J);
    harness.run();
    let after = drums(&harness);
    assert_eq!(after.len(), before.len());
    let fill = |clips: &[Clip]| clips.iter().find(|c| c.start == 112.0).map(|c| (c.content, c.length));
    let (old, new) = (fill(&before), fill(&after));
    assert_eq!(new.map(|(_, length)| length), Some(16.0));
    assert_ne!(old.map(|(content, _)| content), new.map(|(content, _)| content), "a new content");
    // The new clip is selected in place of the old, so its notes stay in the detail area.
    let made = after.iter().find(|c| c.start == 112.0).map(|c| c.id.0);
    assert_eq!(harness.state().arrangement().selected_clip().map(|(_, id)| id.0), made);

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(drums(&harness), before);
}

#[test]
fn a_clips_label_counts_bars_through_the_time_signature_changes() {
    // 3/4 from bar 9 (beat 32): Fill at beat 112 starts in bar 35, not bar 29 as 4/4 throughout.
    let mut session = Session::new(demo_project());
    session.execute("timeSignature.add", &serde_json::json!({ "bar": 9, "numerator": 3, "denominator": 4 })).unwrap();
    let harness = arrangement(session);
    assert!(harness.query_by_label("Clip Fill on Drums at bar 35").is_some());
    assert!(harness.query_by_label("Clip Fill on Drums at bar 29").is_none());
}

#[test]
fn track_type_is_on_the_name_row_and_does_not_change_the_project() {
    let mut project = demo_project();
    project.tracks[0].content.notes = true;
    project.tracks[0].content.audio = false;
    project.tracks[1].content.notes = false;
    project.tracks[1].content.audio = true;
    project.tracks[2].content.notes = true;
    project.tracks[2].content.audio = true;
    let mut harness = arrangement(Session::new(project));
    for (name, kind) in [("Drums", "MIDI track"), ("Bass", "Audio track"), ("Keys", "MIDI and audio track")] {
        let marker = harness.get_by_label(&format!("{name}: {kind}")).rect();
        let mute = harness.get_by_label(&format!("Turn {name} off")).rect();
        assert!(marker.bottom() <= mute.top());
    }
    let before = harness.state().session().map(|s| s.project().clone());
    let marker = harness.get_by_label("Drums: MIDI track").rect();
    harness.hover_at(marker.center());
    harness.run();
    assert_eq!(harness.state().session().map(|s| s.project().clone()), before);
}

#[test]
fn narrow_header_volume_starts_below_automation() {
    let mut harness = arrangement(Session::new(demo_project()));
    headers_right(&mut harness);
    let ruler = harness.get_by_label("Ruler").rect();
    let edge = egui::pos2(ruler.right(), ruler.bottom() + 30.0);
    harness.hover_at(edge);
    harness.run();
    harness.drag_at(edge);
    harness.hover_at(edge + egui::vec2(66.0, 0.0));
    harness.run();
    harness.drop_at(edge + egui::vec2(66.0, 0.0));
    harness.run();
    assert!(harness.state().arrangement().header_width < 300.0);
    let automation = harness.get_by_label("Show automation of Drums").rect();
    let volume = harness.get_by_label("Drums volume").rect();
    let mute = harness.get_by_label("Turn Drums off").rect();
    assert!(volume.top() >= automation.bottom());
    assert!((volume.left() - automation.left()).abs() < 1.0);
    assert!(volume.left() < mute.left());
}

#[test]
fn minimum_width_headers_keep_names_controls_and_meters_separate() {
    for depth in [0, 1, 8] {
        let mut session = Session::new(demo_project());
        for index in 0..depth {
            session
                .execute("track.group", &serde_json::json!({"tracks": [1], "name": format!("Group {index}")}))
                .unwrap();
        }
        let mut harness = arrangement(session);
        headers_right(&mut harness);
        // Keep all eight group rows and the child visible above the detail area.
        harness.set_size(egui::vec2(1600.0, 1200.0));
        harness.run();
        let ruler = harness.get_by_label("Ruler").rect();
        let edge = egui::pos2(ruler.right(), ruler.bottom() + 30.0);
        harness.hover_at(edge);
        harness.run();
        harness.drag_at(edge);
        harness.hover_at(edge + egui::vec2(300.0, 0.0));
        harness.run();
        harness.drop_at(edge + egui::vec2(300.0, 0.0));
        harness.run();
        assert_eq!(harness.state().arrangement().header_width, 160.0);
        let header = harness.get_by_label("Track Drums").rect();
        let controls = [
            harness.get_by_label("Turn Drums off").rect(),
            harness.get_by_label("Solo Drums").rect(),
            harness.get_by_label_contains("Cue Drums").rect(),
            harness.get_by_label_contains("Arm Drums").rect(),
            harness.get_by_label("Drums volume").rect(),
            harness.get_by_label("Show automation of Drums").rect(),
            harness.get_by_label_contains("Drums level:").rect(),
        ];
        for (index, control) in controls.iter().enumerate() {
            assert!(
                control.is_positive() && header.contains_rect(*control),
                "depth {depth}: {control:?} outside {header:?}"
            );
            for other in &controls[index + 1..] {
                assert!(!control.intersects(*other), "depth {depth}: {control:?} overlaps {other:?}");
            }
        }
        let name = harness
            .ctx
            .data(|data| data.get_temp::<suhina_ui::app::NameSpot>(egui::Id::unique(("track-name-rect", 1_u64))))
            .unwrap()
            .rect;
        assert!(name.width() >= 48.0 && header.contains_rect(name), "unusable name: {name:?}");
        for control in controls {
            assert!(!name.intersects(control), "name overlaps {control:?}");
        }
        harness.get_by_label_contains("Arm Drums").click();
        harness.run();
        assert!(harness.state().session().unwrap().is_armed(suhina_engine::model::TrackId(1)));
    }
}

/// Runs command `id` in `harness`'s app, as a click would.
fn run(harness: &mut Harness<'static, App>, id: &'static str, params: serde_json::Value) {
    harness.state_mut().run(&suhina_ui::kit::widgets::Action::new(id, params));
}

#[test]
fn a_paste_while_playing_goes_to_the_start_marker_not_the_playhead() {
    let mut renderer = suhina_engine::Renderer::stopped(
        &demo_project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    let mut session = Session::new(demo_project());
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut harness = arrangement(session);
    let track = harness.state().session().and_then(|s| s.project().arrangement.lanes[0].track).unwrap();
    // A time selection's copy: Beat B's first bar on Drums.
    run(&mut harness, "range.copy", serde_json::json!({ "tracks": [track.0], "start": 64.0, "end": 68.0 }));
    // Playing from beat 8, with the play start marker moved on to beat 400 meanwhile.
    run(&mut harness, "transport.setPosition", serde_json::json!({ "beats": 8.0 }));
    run(&mut harness, "transport.play", serde_json::json!({}));
    renderer.process(&mut [0.0f32; 2 * 64]);
    run(&mut harness, "transport.setStart", serde_json::json!({ "beats": 400.0 }));
    renderer.process(&mut [0.0f32; 2 * 64]);
    // Playing repaints every frame: a few frames, not a wait to settle.
    harness.run_steps(3);
    let mut actions = Vec::new();
    harness.state_mut().do_action("selection.paste", &mut actions);
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0].params["start"], serde_json::json!(400.0), "the start marker, not the playhead");
    for action in &actions {
        harness.state_mut().run(action);
    }
    assert!(drums(&harness).iter().any(|c| c.start == 400.0), "the copy is on Drums at the start marker");
}

#[test]
fn vertical_ruler_drag_zooms_about_the_press_and_reverses() {
    let mut harness = arrangement(Session::new(demo_project()));
    let label = "Clip Fill on Drums at bar 29";
    let before = harness.get_by_label(label).rect();
    let at = egui::pos2(before.center().x, harness.get_by_label("Ruler").rect().center().y);
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.hover_at(at + egui::vec2(2.0, 40.0));
    harness.run();
    assert_eq!(harness.output().platform_output.cursor_icon, egui::CursorIcon::None, "custom zoom cursor");
    let after = harness.get_by_label(label).rect();
    assert!(after.width() > before.width() * 1.4);
    assert!((after.center().x - at.x).abs() < 2.0);
    // Inspect the very next frame: later frames restore the press baseline and hide a jump.
    for event in [
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(-8.0, 0.0),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        },
        egui::Event::Zoom(1.25),
    ] {
        harness.input_mut().events.push(event);
        harness.step();
        let during = harness.get_by_label(label).rect();
        assert_eq!(during.x_range(), after.x_range());
    }
    harness.hover_at(at);
    harness.run();
    harness.drop_at(at);
    harness.run();
    let restored = harness.get_by_label(label).rect();
    assert!((restored.width() - before.width()).abs() < 1.0);
    assert!((restored.center().x - at.x).abs() < 1.0);
}
