// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Arrangement view's mixer (`docs/spec/arrangement-mixer.md`): showing and sizing it, how it
//! shares the window with the detail area, its selection and its sideways scroll.

use super::*;
use suhina_ui::settings::view_settings::MIXER_HEIGHTS;

/// The Arrangement view with its mixer on.
fn mixer(app: App) -> Harness<'static, App> {
    mixer_with_step(app, 0.25)
}

/// Like [`mixer`], with `step` seconds a frame: a double-click needs frames closer together.
fn mixer_with_step(mut app: App, step: f32) -> Harness<'static, App> {
    let mut settings = app.settings().clone();
    settings.view.arrangement_mixer = true;
    app.set_settings(&egui::Context::default(), settings);
    let mut harness = window_with_step(app, step);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness
}

/// Whether the mixer is on, and whether it is drawn, as `view.state` says.
fn state(harness: &Harness<'static, App>) -> (bool, bool) {
    harness.state().session().map(|s| s.view_state()).map_or((false, false), |state| (state.mixer, state.mixer_drawn))
}

fn strip(harness: &Harness<'static, App>, track: &str) -> Option<egui::Rect> {
    harness.query_by_label(&format!("{track} channel strip")).map(|node| node.rect())
}

/// Clicks the background of `track`'s strip, beside its controls.
fn click_strip(harness: &mut Harness<'static, App>, track: &str, modifiers: Modifiers) {
    let rect = harness.get_by_label(&format!("{track} channel strip")).rect();
    click_at(harness, egui::pos2(rect.right() - 2.0, rect.center().y), modifiers);
}

fn click_at(harness: &mut Harness<'static, App>, at: egui::Pos2, modifiers: Modifiers) {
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
}

fn selected(harness: &Harness<'static, App>) -> Vec<String> {
    let project = harness.state().session().map(Session::project);
    let name = |id| project?.tracks.iter().find(|t| t.id == id).map(|t| t.name.clone());
    harness.state().selected_tracks().iter().filter_map(|id| name(*id)).collect()
}

/// Scrolls the strips sideways by `points`, the pointer over them.
fn scroll(harness: &mut Harness<'static, App>, points: f32) {
    let main = harness.get_by_label_contains("the mixer's I/O").rect();
    harness.hover_at(egui::pos2(main.left() - 200.0, main.center().y));
    harness.run();
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(points, 0.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
}

/// The demo with `more` MIDI tracks after its own, and the last one's name.
#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn many_tracks(more: usize) -> (App, String) {
    let mut session = Session::new(demo_project());
    for index in 0..more {
        let params = json!({ "kind": "midi", "name": format!("Extra {index}") });
        session.execute("track.add", &params).unwrap();
    }
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    (app, format!("Extra {}", more.saturating_sub(1)))
}

#[test]
fn shift_m_shows_and_hides_it_and_the_setting_keeps_it() {
    let mut harness = arrangement_app();
    assert_eq!(state(&harness), (false, false), "hidden until it is first shown");
    assert!(strip(&harness, "Bass").is_none());

    harness.key_press_modifiers(Modifiers::SHIFT, Key::M);
    harness.run();
    assert_eq!(state(&harness), (true, true));
    for track in ["Drums", "Bass", "Keys", "A Reverb"] {
        assert!(strip(&harness, track).is_some(), "{track} has a strip");
    }
    assert!(harness.state().settings().view.arrangement_mixer);

    harness.key_press_modifiers(Modifiers::SHIFT, Key::M);
    harness.run();
    assert_eq!(state(&harness), (false, false));
    assert!(strip(&harness, "Bass").is_none());
}

/// What the mixer paints is seen: its strips lie under the main view, whose box cuts away all that
/// is painted while it is open.
#[test]
fn its_strips_are_painted_inside_their_panel() {
    let mut harness = mixer(demo_app());
    suhina_ui::kit::element::overflow_cuts();
    harness.run_steps(2);
    assert_eq!(suhina_ui::kit::element::overflow_cuts(), 0, "a region cuts nothing of the mixer");
    let strip = strip(&harness, "Bass").unwrap();
    let seen = |shape: &egui::epaint::ClippedShape| shape.shape.visual_bounding_rect().intersect(shape.clip_rect);
    let painted = harness.output().shapes.iter().filter(|shape| {
        let seen = seen(shape);
        seen.is_positive() && strip.contains_rect(seen)
    });
    assert!(painted.count() > 5, "the strip's fader, meter and buttons");
}

/// The mixer's button and the arrow of its menu are the last things in the window's bottom right
/// corner; a theme can hide them.
#[test]
fn the_button_in_the_corner_shows_and_hides_it() {
    let mut harness = arrangement_app();
    let window = harness.ctx.content_rect();
    let button = harness.get_by_label("Show mixer").rect();
    let options = harness.get_by_label("Mixer options").rect();
    // The harness draws the window 8 points in from its edges, and the bar pads its items by 6.
    assert!(window.right() - options.right() < 16.0 && window.bottom() - button.bottom() < 16.0, "{options:?}");
    assert!((options.left() - button.right()).abs() < 0.5, "{button:?} {options:?}");
    harness.get_by_label("Show mixer").click();
    harness.run();
    assert_eq!(state(&harness), (true, true));
    assert_eq!(harness.get_by_label("Hide mixer").rect(), button, "it stays in its place");
    harness.get_by_label("Hide mixer").click();
    harness.run();
    assert_eq!(state(&harness), (false, false));

    suhina_ui::kit::native_css::set_user_sheet(Some("#status-mixer { display: none; }".into()));
    harness.run();
    let hidden = harness.query_by_label("Show mixer").is_none();
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(hidden, "no input where it is hidden");
}

/// Each view has its own mixer: in the Launcher view the button and the key hide and show the
/// Launcher's, whose slots then have the room, while the command sets what the Arrangement view
/// shows.
#[test]
fn in_the_launcher_view_the_button_and_the_key_hide_the_launchers_mixer() {
    let mut harness = window(demo_app());
    assert!(strip(&harness, "Bass").is_some(), "shown until it is hidden");
    harness.get_by_label("Hide mixer").click();
    harness.run();
    assert!(strip(&harness, "Bass").is_none());
    assert!(!harness.state().settings().view.launcher_mixer);
    assert!(harness.query_by_label("Mixer height").is_none(), "no edge to drag");
    harness.key_press_modifiers(Modifiers::SHIFT, Key::M);
    harness.run();
    assert!(strip(&harness, "Bass").is_some());
    assert_eq!(state(&harness), (false, false), "the Arrangement view's is as it was");
    assert!(harness.state_mut().projects_mut().execute("view.mixer", &json!({ "show": true })).is_ok());
    harness.run();
    assert_eq!(state(&harness), (true, false), "on, and not drawn in this view");
    harness.get_by_label("Arrangement view").click();
    harness.run();
    assert_eq!(state(&harness), (true, true));
}

#[test]
fn a_strip_selects_its_track_in_the_timeline_and_gives_it_the_keys() {
    let mut harness = mixer(demo_app());
    click_strip(&mut harness, "Bass", Modifiers::NONE);
    assert_eq!(selected(&harness), ["Bass"]);
    click_strip(&mut harness, "Drums", Modifiers::COMMAND);
    let mut both = selected(&harness);
    both.sort();
    assert_eq!(both, ["Bass", "Drums"], "Ctrl adds");
    click_strip(&mut harness, "Drums", Modifiers::COMMAND);
    assert_eq!(selected(&harness), ["Bass"], "and takes out");
    // As after a click on the header: Delete takes the track.
    harness.key_press(Key::Delete);
    harness.run();
    assert!(!names(&harness).contains(&"Bass".to_string()), "{:?}", names(&harness));
    assert!(strip(&harness, "Bass").is_none());
}

/// A strip's button runs what it runs in the Launcher view, one undo step a click.
#[test]
fn a_strips_controls_edit_the_project() {
    let mut harness = mixer(demo_app());
    let volume = |h: &Harness<'static, App>| h.state().session().map(|s| s.project().channels[1].volume);
    let before = volume(&harness);
    let strip = strip(&harness, "Bass").unwrap();
    // The track's header has a volume field of the same name.
    let in_strip = |rect: &egui::Rect| strip.contains(rect.center());
    let fader = harness.query_all_by_label("Bass volume").map(|node| node.rect()).find(in_strip).unwrap();
    harness.drag_at(fader.center());
    harness.run_steps(1);
    harness.hover_at(fader.center() + egui::vec2(0.0, 12.0));
    harness.run_steps(1);
    harness.drop_at(fader.center() + egui::vec2(0.0, 12.0));
    harness.run();
    assert!(volume(&harness) < before, "{:?} from {before:?}", volume(&harness));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(volume(&harness), before);
}

#[test]
fn rows_hidden_in_the_timeline_keep_their_strips() {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.returns_hidden = true;
    app.set_settings(&egui::Context::default(), settings);
    let harness = mixer(app);
    assert!(strip(&harness, "A Reverb").is_some());
}

/// Main keeps its place at the right edge however far the others are scrolled, and only the strips
/// in view are laid out.
#[test]
fn the_strips_scroll_sideways_beside_main() {
    let (app, last) = many_tracks(200);
    let mut harness = mixer(app);
    let strips = |h: &Harness<'static, App>| h.query_all_by_label_contains(" channel strip").count();
    let main = |h: &Harness<'static, App>| h.get_by_label("Hide the mixer's I/O").rect();
    harness.get_by_label("Show the mixer's I/O").click();
    harness.run();
    let at = main(&harness);
    assert!(strips(&harness) <= 14, "{} strips laid out of over 200", strips(&harness));
    assert!(strip(&harness, "Drums").is_some() && strip(&harness, &last).is_none());
    scroll(&mut harness, -1000.0);
    assert!(strip(&harness, "Drums").is_none());
    assert!(strips(&harness) <= 14);
    assert_eq!(main(&harness), at);
}

/// Selecting a track whose strip, or whose row, is out of sight brings it into view on the other
/// side.
#[test]
fn a_selection_comes_into_view_on_the_other_side() {
    let (app, last) = many_tracks(20);
    let mut harness = mixer(app);
    let row = |h: &Harness<'static, App>, track: &str, strips: f32| {
        h.query_all_by_label(&format!("Track {track}")).any(|node| node.rect().bottom() < strips)
    };
    let top = strip(&harness, "Drums").unwrap().top() - 30.0;
    assert!(row(&harness, "Drums", top) && !row(&harness, &last, top));
    for _ in 0..8 {
        scroll(&mut harness, -1000.0);
    }
    click_strip(&mut harness, "Extra 19", Modifiers::NONE);
    assert_eq!(selected(&harness), std::slice::from_ref(&last));
    assert!(row(&harness, &last, top), "the timeline scrolled to the strip's track");

    // The other way: the first track visible in the timeline whose strip is scrolled away.
    for _ in 0..8 {
        scroll(&mut harness, 1000.0);
    }
    assert!(strip(&harness, &last).is_none(), "the strips stay where they are scrolled to");
    click_strip(&mut harness, "Drums", Modifiers::NONE);
    assert!(row(&harness, "Drums", top), "and the timeline is back at the first track");
    for _ in 0..8 {
        scroll(&mut harness, -1000.0);
    }
    assert!(strip(&harness, "Bass").is_none());
    // Drums is selected already, so its neighbor.
    let bass = harness.query_all_by_label("Track Bass").map(|n| n.rect()).find(|rect| rect.bottom() < top).unwrap();
    click_at(&mut harness, bass.center(), Modifiers::NONE);
    assert_eq!(selected(&harness), ["Bass"]);
    assert!(strip(&harness, "Bass").is_some(), "its strip came into view");
}

/// In a window that gets lower the detail area keeps its height, the mixer gives way and then
/// goes, saying so, and comes back at the user's height; no setting changes.
#[test]
fn a_low_window_takes_the_mixer_away_and_gives_it_back() {
    let mut harness = mixer(demo_app());
    let height = |h: &Harness<'static, App>| strip(h, "Bass").map(|rect| rect.height());
    let wanted = height(&harness).unwrap();
    assert!((wanted - MIXER_HEIGHTS.1 as f32).abs() < 1.0, "{wanted}");
    let (mut lower, mut gone) = (false, false);
    let mut last = wanted;
    for window in (300..=900).rev().step_by(25) {
        harness.set_size(egui::vec2(SIZE.0, window as f32));
        harness.run();
        match height(&harness) {
            Some(now) => {
                assert!(!gone, "gone, it does not come back in a lower window");
                assert!(now <= last + 0.5 && now >= MIXER_HEIGHTS.0 as f32 - 0.5, "{now} at {window}");
                lower |= now < wanted - 1.0;
                last = now;
            }
            None => {
                if !gone {
                    assert!(
                        matches!(harness.state().status(), Status::Hint(text) if text.contains("too low")),
                        "{:?}",
                        harness.state().status()
                    );
                }
                gone = true;
                assert_eq!(state(&harness), (true, false));
            }
        }
    }
    assert!(lower && gone, "lower first: {lower}, then gone: {gone}");
    harness.set_size(egui::vec2(SIZE.0, SIZE.1));
    harness.run();
    assert_eq!(height(&harness), Some(wanted));
    assert_eq!(harness.state().settings().view.arrangement_mixer_height, MIXER_HEIGHTS.1);
}

/// Its top edge sizes it, apart from the Launcher's mixer, and a double-click gives the default
/// height back.
#[test]
fn its_top_edge_sizes_it_alone() {
    let mut harness = mixer_with_step(demo_app(), 1.0 / 60.0);
    let kept = |h: &Harness<'static, App>| {
        let view = &h.state().settings().view;
        (view.arrangement_mixer_height, view.mixer_height)
    };
    let edge = harness.get_by_label("Mixer height").rect().center();
    harness.drag_at(edge);
    harness.run_steps(1);
    for step in 1..=8 {
        harness.hover_at(edge - egui::vec2(0.0, step as f32 * 10.0));
        harness.run_steps(1);
    }
    harness.drop_at(edge - egui::vec2(0.0, 80.0));
    harness.run();
    assert_eq!(kept(&harness), (MIXER_HEIGHTS.1 + 80, MIXER_HEIGHTS.1));
    let edge = harness.get_by_label("Mixer height").rect().center();
    double_click_at(&mut harness, edge);
    harness.run();
    assert_eq!(kept(&harness), (MIXER_HEIGHTS.1, MIXER_HEIGHTS.1));
}

/// The I/O button shows the sections in both views and grows only the mixer it is in.
#[test]
fn the_io_button_grows_only_this_mixer_and_hiding_gives_the_height_back() {
    let mut harness = mixer(demo_app());
    let kept = |h: &Harness<'static, App>| {
        let view = &h.state().settings().view;
        (view.mixer_io, view.arrangement_mixer_height, view.mixer_height)
    };
    harness.get_by_label("Show the mixer's I/O").click();
    harness.run();
    assert_eq!(kept(&harness), (true, 320, MIXER_HEIGHTS.1));
    harness.get_by_label("Hide the mixer's I/O").click();
    harness.run();
    assert_eq!(kept(&harness), (false, MIXER_HEIGHTS.1, MIXER_HEIGHTS.1));
}

#[test]
fn send_panel_shares_the_send_with_the_return_and_inline_mode() {
    let mut harness = arrangement_app();
    let send = "Drums send to A Reverb";
    assert!(harness.query_by_label(send).is_none());
    harness.get_by_label("Sends on Drums").click();
    harness.run();
    let first = harness.get_by_label(send).rect();
    assert!(first.top() >= harness.get_by_label("Track Drums").rect().bottom());
    // Its name takes the low row whole, and is what a click there selects; the row opened has the mark.
    assert!(harness.query_by_label("From on A Reverb").is_none());
    harness.get_by_label("Expand A Reverb").click();
    harness.run();
    harness.get_by_label("From on A Reverb").click();
    harness.run();
    assert!(harness.get_by_label(send).rect().top() > first.top());
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.send_panel = false;
    app.set_settings(&egui::Context::default(), settings);
    let mut inline = window(app);
    inline.get_by_label("Arrangement view").click();
    inline.run();
    assert!(inline.query_by_label("Sends on Drums").is_none());
    assert!(inline.get_by_label("Track Drums").rect().contains(inline.get_by_label(send).rect().center()));
}

/// A send is set the same from the list under a track, from its return's list, and in the header:
/// the two ways of Settings › Arrangement › Show sends.
#[test]
fn a_send_is_dragged_in_the_panel_and_inline() {
    let level = |harness: &Harness<'static, App>| {
        let project = harness.state().session().unwrap().project();
        let sends = project.channels.iter().flat_map(|channel| &channel.sends);
        sends.map(|send| send.level).fold(f64::NEG_INFINITY, f64::max)
    };
    for panel in [true, false] {
        let mut app = demo_app();
        let mut settings = app.settings().clone();
        settings.view.send_panel = panel;
        app.set_settings(&egui::Context::default(), settings);
        let mut harness = window(app);
        harness.get_by_label("Arrangement view").click();
        harness.run();
        if panel {
            harness.get_by_label("Sends on Drums").click();
            harness.run();
        }
        let before = level(&harness);
        let at = harness.get_by_label("Drums send to A Reverb").rect().center();
        for step in 0..3 {
            match step {
                0 => harness.drag_at(at),
                1 => harness.hover_at(at - egui::vec2(0.0, 24.0)),
                _ => harness.drop_at(at - egui::vec2(0.0, 24.0)),
            }
            harness.run_steps(4);
        }
        assert!(level(&harness) > before, "panel {panel}: {before} to {}", level(&harness));
    }
}

/// Devices picked together in a strip and dragged by one of them all go to the other track, in one
/// undo step, and in their order.
#[test]
#[allow(clippy::unwrap_used)]
fn the_devices_picked_in_a_strip_are_dragged_together() {
    let mut session = Session::new(demo_project());
    for id in ["eq", "delay", "utility"] {
        session.execute("device.add", &json!({ "track": "Bass", "id": id })).unwrap();
    }
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut settings = app.settings().clone();
    settings.view.arrangement_mixer_height = 440;
    app.set_settings(&egui::Context::default(), settings);
    let mut harness = mixer(app);
    let chain = |h: &Harness<'static, App>, name: &str| {
        let p = h.state().session().unwrap().project();
        let track = p.tracks.iter().find(|t| t.name == name).unwrap().id;
        p.channel_of_track(track).unwrap().devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>()
    };
    let (bass, keys) = (chain(&harness, "Bass"), chain(&harness, "Keys"));
    let device = |h: &Harness<'static, App>, at: usize| {
        let name = &bass[bass.len() - 3 + at];
        // The list in the strip, above the detail area.
        h.query_all_by_label(&format!("Show {name} on Bass")).next().unwrap().rect().center()
    };
    let (first, last) = (device(&harness, 0), device(&harness, 2));
    click_at(&mut harness, first, Modifiers::NONE);
    click_at(&mut harness, last, Modifiers::COMMAND);
    let to = strip(&harness, "Keys").unwrap().center();
    harness.hover_at(first);
    harness.run_steps(2);
    harness.drag_at(first);
    harness.run_steps(2);
    for part in [0.3, 0.7, 1.0] {
        harness.hover_at(first + (to - first) * part);
        harness.run_steps(2);
    }
    harness.drop_at(to);
    harness.run_steps(6);
    let count = bass.len();
    let picked = [bass[count - 3].clone(), bass[count - 1].clone()];
    assert_eq!(chain(&harness, "Keys"), [keys.clone(), picked.to_vec()].concat());
    assert_eq!(chain(&harness, "Bass").len(), count - 2);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_steps(6);
    assert_eq!((chain(&harness, "Bass"), chain(&harness, "Keys")), (bass.clone(), keys), "one undo step");
}

/// Beside the knob of a tall strip's pan is the strip: a click there selects the track, and one on
/// the knob does not.
#[test]
fn a_click_beside_the_pans_knob_selects_the_track() {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.arrangement_mixer_height = 440;
    app.set_settings(&egui::Context::default(), settings);
    let mut harness = mixer(app);
    // Without the detail area the strips are tall wherever the window draws its own title bar.
    harness.get_by_label("View").click();
    harness.run();
    harness.get_by_label("Hide detail area").click();
    harness.run();
    click_strip(&mut harness, "Drums", Modifiers::NONE);
    let pan = harness.query_all_by_label("Bass pan").max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    let pan = pan.unwrap().rect();
    let strip = strip(&harness, "Bass").unwrap();
    assert!(pan.width() < strip.width() * 0.6, "{pan:?} in {strip:?}");
    click_at(&mut harness, pan.center(), Modifiers::NONE);
    assert_eq!(selected(&harness), ["Drums"], "the knob leaves the selection");
    click_at(&mut harness, egui::pos2(pan.left() - 8.0, pan.center().y), Modifiers::NONE);
    assert_eq!(selected(&harness), ["Bass"]);
}

/// A return's strip is as wide as a track's, in both views, until the settings make it narrower.
#[test]
fn returns_are_as_wide_as_tracks_unless_set_narrower() {
    let mut harness = mixer(demo_app());
    let widths = |h: &Harness<'static, App>| ["Bass", "A Reverb"].map(|name| strip(h, name).unwrap().width());
    for view in ["Arrangement view", "Launcher view"] {
        harness.get_by_label(view).click();
        harness.run();
        let [track, fx] = widths(&harness);
        assert!((track - fx).abs() < 0.5, "{view}: {track} and {fx}");
    }
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.view.return_width = 84;
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    let [track, fx] = widths(&harness);
    assert!((fx - 84.0).abs() < 0.5 && track > 100.0, "{track} and {fx}");
}

/// Many returns in the Launcher view, where they stay in sight, give way to the tracks.
#[test]
#[allow(clippy::unwrap_used)]
fn many_returns_leave_the_tracks_half_the_launcher() {
    let mut session = Session::new(demo_project());
    for index in 0..6 {
        session.execute("return.add", &json!({ "name": format!("FX {index}") })).unwrap();
    }
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let harness = window(app);
    let width = |name: &str| strip(&harness, name).unwrap().width();
    assert!((width("A Reverb") - 84.0).abs() < 0.5, "{}", width("A Reverb"));
    assert!(width("Drums") > 100.0);
}

/// With a track picked the arrows are its volume and pan, Shift finer, several tracks by as much
/// each and a run of presses one undo step; Ctrl and an arrow steps from track to track.
#[test]
fn the_arrow_keys_mix_the_selected_track_and_step_between_tracks() {
    let mixed = |h: &Harness<'static, App>, name: &str| -> (f64, f64) {
        let p = h.state().session().unwrap().project();
        let track = p.tracks.iter().find(|t| t.name == name).unwrap().id;
        let channel = p.channel_of_track(track).unwrap();
        ((200.0 * channel.volume.log10()).round() / 10.0, (channel.pan * 100.0).round() / 100.0)
    };
    let press = |h: &mut Harness<'static, App>, modifiers: Modifiers, keys: &[Key]| {
        // Each press in one frame, a quarter of a second in a test: a run of them, as a person's.
        for &key in keys {
            h.input_mut().events.push(egui::Event::ModifiersChanged(modifiers));
            for pressed in [true, false] {
                let press = egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
                h.input_mut().events.push(press);
            }
            h.input_mut().events.push(egui::Event::ModifiersChanged(Modifiers::NONE));
            h.step();
        }
        h.step();
    };
    let selected = |h: &Harness<'static, App>| {
        let session = h.state().session().unwrap();
        session.selected_track().map(|t| session.project().shown_track_name(t))
    };
    for arrangement in [true, false] {
        let mut harness = window(demo_app());
        if arrangement {
            harness.get_by_label("Arrangement view").click();
            harness.run_steps(4);
        }
        let (volume, pan) = mixed(&harness, "Bass");
        let keys = mixed(&harness, "Keys");
        harness.get_by_label("Track Bass").click();
        harness.run_steps(4);
        press(&mut harness, Modifiers::NONE, &[Key::ArrowDown, Key::ArrowDown, Key::ArrowUp]);
        press(&mut harness, Modifiers::SHIFT, &[Key::ArrowDown]);
        press(&mut harness, Modifiers::NONE, &[Key::ArrowRight, Key::ArrowRight]);
        let near = |a: f64, b: f64| (a - b).abs() < 0.051;
        let now = mixed(&harness, "Bass");
        assert!(near(now.0, volume - 1.1) && near(now.1, pan + 0.04), "{arrangement}: {now:?}");
        assert_eq!(mixed(&harness, "Keys"), keys, "the others stay");
        press(&mut harness, Modifiers::COMMAND, &[Key::Z]);
        assert_eq!(mixed(&harness, "Bass").1, pan, "the pan's presses are one step");
        press(&mut harness, Modifiers::COMMAND, &[Key::Z]);
        assert_eq!(mixed(&harness, "Bass"), (volume, pan), "and the volume's");

        press(&mut harness, Modifiers::COMMAND, &[Key::ArrowDown]);
        assert_eq!(selected(&harness).as_deref(), Some("Keys"), "{arrangement}");
        press(&mut harness, Modifiers::NONE, &[Key::ArrowDown]);
        assert!(near(mixed(&harness, "Keys").0, keys.0 - 1.0), "the keys are the new track's");
        press(&mut harness, Modifiers::COMMAND, &[Key::ArrowUp, Key::ArrowUp, Key::ArrowUp, Key::ArrowUp]);
        assert_eq!(selected(&harness).as_deref(), Some("Drums"), "it stays at the first");
        let (drums, bass) = (mixed(&harness, "Drums"), mixed(&harness, "Bass"));
        harness.get_by_label("Track Bass").click_modifiers(Modifiers::COMMAND);
        harness.run_steps(4);
        press(&mut harness, Modifiers::NONE, &[Key::ArrowDown]);
        assert!(near(mixed(&harness, "Drums").0, drums.0 - 1.0) && near(mixed(&harness, "Bass").0, bass.0 - 1.0));
    }
}

/// The arrows leave the track alone when a clip on it, or a slot, was picked last.
#[test]
fn the_arrow_keys_leave_the_mixer_alone_with_a_clip_or_a_slot_picked() {
    let channels = |h: &Harness<'static, App>| h.state().session().unwrap().project().channels.clone();
    let mut harness = window(demo_app());
    let before = channels(&harness);
    harness.get_by_label("Track Bass").click();
    harness.run_steps(4);
    harness.get_by_label("Select Beat A on Drums (scene 2)").click();
    harness.run_steps(4);
    for key in [Key::ArrowDown, Key::ArrowUp, Key::ArrowRight, Key::ArrowLeft] {
        harness.key_press(key);
        harness.run_steps(2);
    }
    assert_eq!(channels(&harness), before, "the slot's selection moved instead");
}
