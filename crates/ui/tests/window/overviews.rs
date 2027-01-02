// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The status bar's pictures of the clip and of the device chain, and the mixer's menu
//! (`docs/spec/status-bar.md`).

use super::*;

fn drag(harness: &mut Harness<'static, App>, from: egui::Pos2, to: egui::Pos2) {
    harness.hover_at(from);
    harness.run_steps(3);
    harness.drag_at(from);
    harness.run_steps(3);
    harness.hover_at(to);
    harness.run_steps(3);
    harness.drop_at(to);
    harness.run_steps(3);
}

/// How far `track`'s chain is scrolled, in points.
fn chain_scroll(harness: &Harness<'static, App>, track: TrackId) -> f32 {
    harness.ctx.data(|d| d.get_temp::<f32>(egui::Id::unique(("chain-scroll", track.0)))).unwrap_or(0.0)
}

#[test]
fn the_arrows_show_the_clip_or_the_devices_and_hide_them_again() {
    let mut harness = arrangement_app();
    harness.get_by_label("Track Bass").click();
    harness.run();
    let state = |h: &Harness<'static, App>| {
        h.state().session().map(|s| s.view_state()).map(|state| (state.detail_open, state.detail_devices))
    };
    if state(&harness) == Some((true, true)) {
        harness.get_by_label("Hide the device view").click();
        harness.run();
    }
    harness.get_by_label("Show the device view").click();
    harness.run();
    assert_eq!(state(&harness), Some((true, true)));
    harness.get_by_label("Show the clip view").click();
    harness.run();
    assert_eq!(state(&harness), Some((true, false)));
    harness.get_by_label("Hide the clip view").click();
    harness.run();
    assert_eq!(state(&harness), Some((false, false)));
    // A picture shows what it is of, and does not hide it.
    for _ in 0..2 {
        harness.get_by_label("Device chain overview").click();
        harness.run();
        assert_eq!(state(&harness), Some((true, true)));
    }
}

#[test]
#[allow(clippy::unwrap_used)]
fn dragging_the_frame_scrolls_the_device_chain_and_a_click_goes_to_a_device() {
    let mut session = Session::new(demo_project());
    for id in ["eq", "compressor", "limiter", "utility", "delay", "reverb"] {
        session.execute("device.add", &json!({ "track": "Bass", "id": id })).unwrap();
    }
    let track = session.project().tracks.iter().find(|t| t.name == "Bass").unwrap().id;
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run_steps(10);
    harness.get_by_label("Track Bass").click();
    harness.run_steps(10);
    harness.get_by_label("Device chain overview").click();
    harness.run_steps(10);
    let picture = harness.get_by_label("Device chain overview").rect();
    // The devices themselves, made small, and nothing left where they were drawn for it.
    let seen = |shape: &egui::epaint::ClippedShape| shape.shape.visual_bounding_rect().intersect(shape.clip_rect);
    let inside = harness.output().shapes.iter().map(seen).filter(|at| at.is_positive() && picture.contains_rect(*at));
    assert!(inside.count() > 100, "the panels' knobs, curves and words");
    assert!(harness.output().shapes.iter().all(|shape| !(seen(shape).is_positive() && seen(shape).top() < -1000.0)));
    let at = |part: f32| egui::pos2(picture.left() + picture.width() * part, picture.center().y);
    drag(&mut harness, at(0.05), at(0.9));
    let far = chain_scroll(&harness, track);
    assert!(far > 200.0, "scrolled to the end: {far}");
    drag(&mut harness, at(0.95), at(0.0));
    assert!(chain_scroll(&harness, track) < 1.0, "and back: {}", chain_scroll(&harness, track));
    // A click on the last device scrolls to it and picks it.
    harness.hover_at(at(0.97));
    harness.run_steps(10);
    harness.drag_at(at(0.97));
    harness.drop_at(at(0.97));
    harness.run_steps(10);
    assert!(chain_scroll(&harness, track) > 200.0);
}

/// The clip's picture shows its notes, and its frame follows the piano roll's view and moves it.
#[test]
fn the_clips_picture_frames_what_its_editor_shows() {
    let mut harness = arrangement_app();
    let clip = harness.get_by_label("Clip Beat B on Drums at bar 17").rect();
    let at = egui::pos2(clip.left() + 16.0, clip.top() + 6.0);
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run();
    let picture = harness.get_by_label("Clip overview").rect();
    let inside = |h: &Harness<'static, App>| {
        let marks = h.output().shapes.iter().filter(|shape| {
            let seen = shape.shape.visual_bounding_rect().intersect(shape.clip_rect);
            seen.is_positive() && picture.contains_rect(seen) && seen.width() < picture.width() * 0.5
        });
        marks.count()
    };
    assert!(inside(&harness) > 3, "its notes: {}", inside(&harness));
    harness.get_by_label("Show the clip view").click();
    harness.run();
    let from = harness.state().piano_roll().scroll.x;
    // Zoomed in, so a part of the clip is in view.
    harness.state_mut().piano_roll_mut().beat_width = 600.0;
    harness.run();
    drag(&mut harness, picture.left_center() + egui::vec2(4.0, 0.0), picture.right_center() - egui::vec2(4.0, 0.0));
    let to = harness.state().piano_roll().scroll.x;
    assert!(to > from + 100.0, "{from} to {to}");
}

#[test]
fn the_mixers_menu_leaves_out_the_strips_sections() {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.mixer_height = 440;
    app.set_settings(&egui::Context::default(), settings);
    let mut harness = window(app);
    let sends = |h: &Harness<'static, App>| h.query_by_label("Bass send to A Reverb").is_some();
    assert!(sends(&harness));
    harness.get_by_label("Mixer options").click();
    harness.run();
    harness.get_by_label("Sends").click();
    harness.run();
    assert!(!sends(&harness));
    harness.get_by_label("Inserts").click();
    harness.run();
    let view = &harness.state().settings().view;
    assert_eq!((view.mixer_sends, view.mixer_inserts, view.mixer_io), (false, false, false));
    harness.get_by_label("Inputs and outputs").click();
    harness.run();
    assert!(harness.state().settings().view.mixer_io);
    harness.get_by_label("Sends").click();
    harness.run();
    assert!(harness.state().settings().view.mixer_sends && sends(&harness));
    harness.get_by_label("Insert numbers").click();
    harness.run();
    assert!(harness.state().settings().view.mixer_insert_numbers);
}

/// The room before the devices' picture is the track's name's own, whatever its length.
#[test]
fn the_picture_stands_right_after_the_tracks_name() {
    let mut harness = arrangement_app();
    let mut lefts = Vec::new();
    for track in ["Track Bass", "Track A Reverb"] {
        harness.get_by_label(track).click();
        harness.run();
        let arrow = harness.get_by_label_contains("the device view").rect();
        let picture = harness.get_by_label("Device chain overview").rect();
        lefts.push(picture.left() - arrow.right());
    }
    assert!(lefts[0] > 15.0 && lefts[1] > lefts[0] + 8.0 && lefts[1] < 70.0, "{lefts:?}");
}

/// The arrow beside the mixer's button reads on the status bar in a light theme as in a dark one.
#[test]
fn the_mixers_arrow_shows_in_light_and_dark_themes() {
    for id in ["suhina-studio", "suhina-light", "catppuccin-latte"] {
        let mut harness = window(demo_app());
        let ctx = harness.ctx.clone();
        harness.state_mut().use_theme(&ctx, id);
        harness.run();
        let at = harness.get_by_label("Mixer options").rect();
        let arrow = harness.output().shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Path(path) if path.points.len() == 3 && path.points.iter().all(|p| at.contains(*p)) => {
                Some(path.fill)
            }
            _ => None,
        });
        let themes = suhina_ui::kit::theme::built_in_themes();
        let panel = themes.into_iter().find(|(name, _)| *name == id).unwrap().1.color("panel-background");
        let contrast = suhina_ui::kit::theme::text_contrast(arrow.unwrap(), panel);
        assert!(contrast >= 4.5, "{id}: {arrow:?} on {panel:?} reads at {contrast}");
    }
}
