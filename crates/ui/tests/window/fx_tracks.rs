// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! FX tracks (returns) and buses moved and grouped as any track is (`docs/spec/fx-tracks.md`), and
//! the one order the mixer, the Arrangement and the Launcher show.

use super::*;

/// The demo in the Arrangement view with its mixer, tall enough for the strips' headers.
fn mixer() -> Harness<'static, App> {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.arrangement_mixer = true;
    app.set_settings(&egui::Context::default(), settings);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run_steps(6);
    harness
}

/// The tracks' names in the project's order.
fn order(harness: &Harness<'static, App>) -> Vec<String> {
    harness.state().session().map_or_else(Vec::new, |s| s.project().tracks.iter().map(|t| t.name.clone()).collect())
}

/// `names` as `across` (left to right) or down the view, by where `label` puts each on screen.
fn seen(harness: &Harness<'static, App>, names: &[&str], label: &str, across: bool) -> Vec<String> {
    let at = |name: &str| {
        let label = label.replace('*', name);
        let rects = harness.query_all_by_label(&label).map(|node| node.rect());
        let place = |r: egui::Rect| if across { r.left() } else { r.top() };
        rects.map(place).fold(f32::INFINITY, f32::min)
    };
    let mut sorted: Vec<String> = names.iter().map(|n| (*n).to_string()).collect();
    sorted.sort_by(|a, b| at(a).total_cmp(&at(b)));
    sorted
}

/// The header of `track` under the mixer's strips.
#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn strip_header(harness: &Harness<'static, App>, track: &str) -> egui::Rect {
    let strip = harness.get_by_label(&format!("{track} channel strip")).rect();
    let label = format!("Track {track}");
    let headers = harness.query_all_by_label(&label).map(|node| node.rect());
    headers
        .min_by(|a, b| {
            let from = |r: &egui::Rect| (r.center().x - strip.center().x).abs() + (r.top() - strip.bottom()).abs();
            from(a).total_cmp(&from(b))
        })
        .unwrap()
}

fn drag(harness: &mut Harness<'static, App>, from: egui::Pos2, to: egui::Pos2) {
    harness.hover_at(from);
    harness.run_steps(2);
    harness.drag_at(from);
    harness.run_steps(2);
    for part in [0.4, 0.8, 1.0] {
        harness.hover_at(from + (to - from) * part);
        harness.run_steps(2);
    }
    harness.drop_at(to);
    harness.run_steps(8);
}

const ALL: [&str; 6] = ["Drums", "Bass", "Keys", "Vox", "A Reverb", "B Delay"];

#[test]
fn an_fx_track_dragged_in_the_mixer_moves_in_every_view() {
    let mut harness = mixer();
    assert_eq!(order(&harness), ALL);
    let from = strip_header(&harness, "A Reverb").center();
    let to = strip_header(&harness, "Bass").left_center() + egui::vec2(4.0, 0.0);
    drag(&mut harness, from, to);
    let moved = ["Drums", "A Reverb", "Bass", "Keys", "Vox", "B Delay"];
    assert_eq!(order(&harness), moved);
    assert_eq!(seen(&harness, &ALL, "* channel strip", true), moved, "the mixer");
    assert_eq!(seen(&harness, &ALL, "Track *", false), moved, "the Arrangement");
    harness.get_by_label("Launcher view").click();
    harness.run_steps(6);
    assert_eq!(seen(&harness, &ALL, "* channel strip", true), moved, "the Launcher");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_steps(6);
    assert_eq!(order(&harness), ALL, "one undo step");
}

/// The FX tracks picked in the mixer and grouped with Ctrl+G are a group with one fader, in the
/// mixer and in the Arrangement, whose list then has no fixed rows left.
#[test]
fn fx_tracks_picked_in_the_mixer_are_grouped() {
    let mut harness = mixer();
    for (track, modifiers) in [("A Reverb", Modifiers::NONE), ("B Delay", Modifiers::COMMAND)] {
        let at = strip_header(&harness, track).center();
        harness.hover_at(at);
        harness.event(egui::Event::ModifiersChanged(modifiers));
        harness.step();
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            harness.input_mut().events.push(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
            harness.step();
        }
        harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
        harness.run_steps(4);
    }
    harness.key_press_modifiers(Modifiers::COMMAND, Key::G);
    harness.run_steps(8);
    assert_eq!(order(&harness), ["Drums", "Bass", "Keys", "Vox", "Group", "A Reverb", "B Delay"]);
    let project = harness.state().session().unwrap().project();
    let channel = |name: &str| project.tracks.iter().find(|t| t.name == name).and_then(|t| t.channel).unwrap();
    for name in ["A Reverb", "B Delay"] {
        assert_eq!(project.channel(channel(name)).unwrap().output, Some(channel("Group")), "{name}");
    }
    assert!(harness.query_by_label("Group channel strip").is_some(), "a strip of its own");
    let names = ["Vox", "Group", "A Reverb", "B Delay"];
    assert_eq!(seen(&harness, &names, "Track *", false), names);
}

/// Settings › Arrangement › FX tracks at end: at the view's edge, or right after the other tracks.
#[test]
fn fx_tracks_at_the_end_scroll_with_the_others_when_set_so() {
    let mut harness = window(demo_app());
    harness.get_by_label("Arrangement view").click();
    harness.run_steps(6);
    let top = |h: &Harness<'static, App>, name: &str| h.get_by_label(&format!("Track {name}")).rect().top();
    assert!(top(&harness, "A Reverb") > top(&harness, "Vox") + 60.0, "along the bottom");
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.view.fx_docked = false;
    harness.state_mut().set_settings(&ctx, settings);
    harness.run_steps(6);
    let after = harness.get_by_label("Track Vox").rect().bottom();
    assert!((top(&harness, "A Reverb") - after).abs() < 8.0, "{} after {after}", top(&harness, "A Reverb"));
}

/// A track shows the sends it was given and no others: the demo's tracks send to A Reverb alone. The
/// plus lists what it can send to, a pick adds the send or takes it away, and so does the menu of a
/// send.
#[test]
fn a_track_shows_only_its_own_sends_and_the_plus_adds_one() {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.view.mixer_height = 440;
    app.set_settings(&egui::Context::default(), settings);
    let mut harness = window(app);
    let has = |h: &Harness<'static, App>, to: &str| h.query_by_label(&format!("Bass send to {to}")).is_some();
    assert!(has(&harness, "A Reverb") && !has(&harness, "B Delay"));
    let pick = |h: &mut Harness<'static, App>, entry: &str| {
        h.get_by_label("Add a send to Bass").click();
        h.run_steps(4);
        h.query_all_by_label(entry).last().unwrap().click();
        h.run_steps(6);
    };
    pick(&mut harness, "B Delay");
    assert!(has(&harness, "B Delay") && !harness.query_by_label("Keys send to B Delay").is_some(), "Bass alone");
    pick(&mut harness, "A Reverb");
    assert!(!has(&harness, "A Reverb"), "a ticked one is taken away");
    harness.get_by_label("Bass send to B Delay").click_secondary();
    harness.run_steps(4);
    harness.get_by_label("Remove send").click();
    harness.run_steps(6);
    assert!(!has(&harness, "B Delay"));
    pick(&mut harness, "New FX track");
    assert!(has(&harness, "C FX"), "a new one with a send to it");
}

/// The same under a track's header in the Arrangement, whose list is there with no send in it.
#[test]
fn a_send_is_added_from_the_list_under_a_track() {
    let mut app = demo_app();
    if let Ok(session) = app.projects_mut().session_mut(None) {
        session.execute("track.removeSend", &json!({ "track": "Bass", "return": "A Reverb" })).ok();
    }
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run_steps(6);
    harness.get_by_label("Sends on Bass").click();
    harness.run_steps(4);
    assert!(harness.query_by_label("Bass send to A Reverb").is_none());
    harness.get_by_label("Add a send to Bass").click();
    harness.run_steps(4);
    harness.query_all_by_label("B Delay").last().unwrap().click();
    harness.run_steps(6);
    assert!(harness.query_by_label("Bass send to B Delay").is_some());
    let list = harness.get_by_label("Bass send to B Delay").rect();
    let add = harness.get_by_label("Add a send to Bass").rect();
    assert!((add.top() - list.bottom()).abs() < 6.0, "the row under it: {list:?} {add:?}");
}
