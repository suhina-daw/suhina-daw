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

/// A track has the same number on its on switch in its row's header as on its strip, with an FX
/// track before it and after a folded group.
#[test]
fn a_track_has_one_number_in_every_view() {
    // What is written on each on switch of `track`: its row's, then its strip's.
    let written = |h: &Harness<'static, App>, track: &str| -> Vec<String> {
        let mut switches: Vec<egui::Rect> =
            h.query_all_by_label(&format!("Turn {track} off")).map(|n| n.rect()).collect();
        switches.sort_by(|a, b| a.top().total_cmp(&b.top()));
        let on = |at: egui::Rect| {
            h.output().shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if at.contains(t.visual_bounding_rect().center()) => {
                    Some(t.galley.text().to_owned())
                }
                _ => None,
            })
        };
        switches.into_iter().filter_map(on).collect()
    };
    let act = |h: &mut Harness<'static, App>, id: &str, params: serde_json::Value| {
        h.state_mut().projects_mut().execute(id, &params).unwrap();
        h.state_mut().note_outside_change();
        h.run_steps(6);
    };
    let mut harness = mixer();
    act(&mut harness, "track.move", json!({ "track": "B Delay", "to": 0 }));
    assert_eq!(order(&harness)[0], "B Delay");
    assert_eq!(written(&harness, "Drums"), ["1", "1"]);
    assert_eq!(written(&harness, "Bass"), ["2", "2"]);
    // Drums and Bass in a folded group: Keys is still the fourth, after the group and those two.
    act(&mut harness, "track.group", json!({ "tracks": ["Drums", "Bass"] }));
    assert_eq!(written(&harness, "Keys"), ["4", "4"]);
    harness.get_all_by_label("Fold Group").next().unwrap().click();
    harness.run_steps(6);
    assert!(written(&harness, "Bass").is_empty(), "folded");
    assert_eq!(written(&harness, "Keys"), ["4", "4"]);
}

/// A low FX track's volume and pan are as wide as the tracks' and in their columns, whatever its name.
#[test]
fn a_low_fx_tracks_volume_and_pan_are_the_tracks_own_size() {
    for names in [["A FX", "B FX"], ["A Long hall reverb", "B Delay"]] {
        let mut app = demo_app();
        for (from, to) in ["A Reverb", "B Delay"].into_iter().zip(names) {
            app.projects_mut().execute("track.rename", &json!({ "track": from, "name": to })).unwrap();
        }
        let mut harness = window(app);
        harness.get_by_label("Arrangement view").click();
        harness.run_steps(6);
        for field in ["volume", "pan"] {
            let at = |track: &str| harness.get_by_label(&format!("{track} {field}")).rect().x_range();
            for track in names.into_iter().chain(["Bass", "Keys", "Vox"]) {
                let (found, drums) = (at(track), at("Drums"));
                assert!((found.min - drums.min).abs() < 0.6 && (found.max - drums.max).abs() < 0.6, "{track} {field}");
            }
        }
    }
}

/// The names of the FX tracks at the views' edge.
fn at_edge(harness: &Harness<'static, App>) -> Vec<String> {
    let Some(session) = harness.state().session() else { return Vec::new() };
    let p = session.project();
    p.tracks.iter().filter(|t| p.at_the_edge(t.id)).map(|t| t.name.clone()).collect()
}

/// A strip is moved by its background too, where it has no control; its faders and buttons keep their
/// own drags.
#[test]
fn a_strip_is_dragged_by_its_background() {
    let mut harness = mixer();
    let strip = |h: &Harness<'static, App>, name: &str| h.get_by_label(&format!("{name} channel strip")).rect();
    // The line between the buttons and what is over them.
    let button = harness.get_all_by_label("Turn Drums off").map(|n| n.rect());
    let button = button.filter(|r| strip(&harness, "Drums").contains(r.center())).last().unwrap();
    let from = egui::pos2(strip(&harness, "Drums").center().x, button.top() - 3.0);
    let to = strip(&harness, "Bass").right_center() - egui::vec2(6.0, 0.0);
    drag(&mut harness, from, egui::pos2(to.x, from.y));
    assert_eq!(order(&harness)[..3], ["Bass", "Drums", "Keys"]);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_steps(6);
    assert_eq!(order(&harness), ALL, "one undo step");
    harness.drag_at(from);
    harness.run_steps(2);
    harness.drop_at(from);
    harness.run_steps(4);
    assert_eq!(order(&harness), ALL, "a click moves nothing");
}

/// An FX track is put last among the tracks, with the others still at the edge, from the mixer and from
/// the Arrangement, and back at the edge with a drop on Main; each is one undo step.
#[test]
fn an_fx_track_stands_last_among_the_tracks_or_at_the_edge() {
    let mut harness = mixer();
    assert_eq!(at_edge(&harness), ["A Reverb", "B Delay"]);
    let from = strip_header(&harness, "A Reverb").center();
    let to = strip_header(&harness, "Vox").right_center() - egui::vec2(6.0, 0.0);
    drag(&mut harness, from, to);
    assert_eq!(order(&harness), ALL);
    assert_eq!(at_edge(&harness), ["B Delay"], "beside Vox");
    let gap = |h: &Harness<'static, App>, a: &str, b: &str| strip_header(h, b).left() - strip_header(h, a).right();
    assert!(
        gap(&harness, "Vox", "A Reverb") < 3.0 && gap(&harness, "A Reverb", "B Delay") > 3.0,
        "the gap is after it"
    );
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_steps(6);
    assert_eq!(at_edge(&harness), ["A Reverb", "B Delay"], "one undo step");
    // A new track goes after it, not before.
    drag(&mut harness, from, to);
    harness.state_mut().projects_mut().execute("track.add", &json!({ "kind": "midi", "name": "New" })).unwrap();
    harness.state_mut().note_outside_change();
    harness.run_steps(6);
    assert_eq!(order(&harness), ["Drums", "Bass", "Keys", "Vox", "A Reverb", "New", "B Delay"]);
    // Past the last strip is the edge.
    let from = strip_header(&harness, "A Reverb").center();
    let last = strip_header(&harness, "B Delay");
    drag(&mut harness, from, last.right_center() + egui::vec2(20.0, 0.0));
    assert_eq!(at_edge(&harness), ["B Delay", "A Reverb"]);
}

/// The same in the Arrangement: the empty space under the last row, and Main at the bottom.
#[test]
fn an_fx_track_is_dropped_under_the_last_row_and_on_main() {
    let mut harness = window(demo_app());
    harness.get_by_label("Arrangement view").click();
    harness.run_steps(6);
    let row = |h: &Harness<'static, App>, name: &str| h.get_by_label(&format!("Track {name}")).rect();
    let x = row(&harness, "Vox").left() + 60.0;
    for (track, left) in [("A Reverb", vec!["B Delay"]), ("B Delay", vec![])] {
        let from = egui::pos2(x, row(&harness, track).top() + 4.0);
        let under = if track == "A Reverb" { row(&harness, "Vox") } else { row(&harness, "A Reverb") };
        drag(&mut harness, from, egui::pos2(x, under.bottom() + 30.0));
        assert_eq!(at_edge(&harness), left, "{track}");
        assert!((row(&harness, track).top() - under.bottom()).abs() < 8.0, "{track} right under the last");
    }
    assert_eq!(order(&harness), ALL);
    // None is left at the bottom to drop it beside: Main is.
    let main = harness.get_by_label("Main volume").rect();
    let from = egui::pos2(x, row(&harness, "A Reverb").top() + 4.0);
    drag(&mut harness, from, egui::pos2(x, main.center().y));
    assert_eq!(at_edge(&harness), ["A Reverb"]);
    assert_eq!(order(&harness), ["Drums", "Bass", "Keys", "Vox", "B Delay", "A Reverb"]);
}
