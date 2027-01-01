// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use egui::Pos2;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::*;

const AREA: Rect = Rect { min: Pos2::new(10.0, 10.0), max: Pos2::new(210.0, 210.0) };

/// A list of rows that each take clicks and drags across the whole width, as the browser's
/// do, with the bar over them.
fn list(offset: f32) -> Harness<'static, f32> {
    Harness::builder().allow_missing_glyphs().with_size(Vec2::new(300.0, 300.0)).build_ui_state(
        |ui, offset: &mut f32| {
            for row in 0..100 {
                let top = AREA.top() + row as f32 * 20.0 - *offset;
                let rect = Rect::from_min_size(Pos2::new(AREA.left(), top), Vec2::new(AREA.width(), 20.0));
                let shown = rect.intersect(AREA);
                if shown.height() > 0.0 {
                    let _ = ui.interact(shown, egui::Id::unique(("row", row)), egui::Sense::click_and_drag());
                }
            }
            vertical_bar(ui, AREA, "test-list", 2000.0, offset);
        },
        offset,
    )
}

#[test]
fn taller_rows_keep_the_new_offset_beyond_the_old_end() {
    let mut h = Harness::builder().with_size(Vec2::splat(300.0)).build_ui_state(
        |ui, (height, offset): &mut (f32, f32)| {
            ui.spacing_mut().scroll.kinetic.rubber_band = true;
            vertical_bar(ui, AREA, "resized", *height, offset);
            assert!(ui.spacing().scroll.kinetic.rubber_band);
        },
        (400.0, 150.0),
    );
    h.run();
    *h.state_mut() = (1600.0, 600.0);
    h.step();
    assert_eq!(h.state().1, 600.0);
    h.run();
    assert_eq!(h.state().1, 600.0);
}

fn bar(harness: &Harness<'static, f32>) -> Rect {
    harness.get_by_role(Role::ScrollBar).rect()
}

#[test]
fn the_bar_drags_the_list_over_rows_that_take_drags() {
    let mut harness = list(0.0);
    harness.run();
    let bar = bar(&harness);
    assert!(bar.right() <= AREA.right() + 0.5 && bar.left() > AREA.center().x, "on the right edge: {bar:?}");
    let from = Pos2::new(bar.center().x, AREA.top() + 5.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    for y in [20.0, 40.0, 60.0, 80.0] {
        harness.hover_at(from + Vec2::new(0.0, y));
        harness.step();
    }
    harness.drop_at(from + Vec2::new(0.0, 80.0));
    harness.run();
    // The thumb is a tenth of the track (200 of 2000 points): 80 points along it are 800.
    let offset = *harness.state();
    assert!((offset - 800.0).abs() < 20.0, "the list follows the thumb: {offset}");
}

#[test]
fn a_click_in_the_track_moves_the_list_towards_it() {
    let mut harness = list(0.0);
    harness.run();
    let bar = bar(&harness);
    let at = Pos2::new(bar.center().x, AREA.bottom() - 5.0);
    harness.hover_at(at);
    harness.step();
    harness.drag_at(at);
    harness.step();
    harness.drop_at(at);
    harness.run();
    assert!(*harness.state() > 0.0, "a click under the thumb scrolls down: {}", harness.state());
}

#[test]
fn content_that_fits_has_no_bar_and_an_offset_past_the_end_is_brought_back() {
    let mut short = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(Vec2::new(300.0, 300.0))
        .build_ui_state(|ui, offset: &mut f32| vertical_bar(ui, AREA, "short", 100.0, offset), 50.0);
    short.run();
    assert!(short.query_by_role(Role::ScrollBar).is_none());
    assert_eq!(*short.state(), 0.0);
    let mut long = list(5000.0);
    long.run();
    assert_eq!(*long.state(), 1800.0);
}

/// A view 1000 by 2000 points large, scrolled by its state, with both bars over it.
fn view() -> Harness<'static, Vec2> {
    Harness::builder().allow_missing_glyphs().with_size(Vec2::new(300.0, 300.0)).build_ui_state(
        |ui, offset: &mut Vec2| bars(ui, AREA, "test-view", Vec2::new(1000.0, 2000.0), offset),
        Vec2::ZERO,
    )
}

fn drag(harness: &mut Harness<'static, Vec2>, from: Pos2, by: Vec2) {
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    for part in [0.25, 0.5, 0.75, 1.0] {
        harness.hover_at(from + by * part);
        harness.step();
    }
    harness.drop_at(from + by);
    harness.run();
}

#[test]
fn the_bar_along_the_bottom_moves_the_view_sideways_only() {
    let mut harness = view();
    harness.run();
    drag(&mut harness, Pos2::new(AREA.left() + 5.0, AREA.bottom() - 5.0), Vec2::new(80.0, 0.0));
    let offset = *harness.state();
    // The thumb is a fifth of the track (200 of 1000 points): 80 points along it are 400.
    assert!((offset.x - 400.0).abs() < 40.0 && offset.y == 0.0, "the view follows the thumb: {offset}");
}

/// A view lower than the 64 points egui gives a scroll area by default scrolls to its end.
#[test]
fn a_low_view_stays_at_its_end_and_its_bar_inside_it() {
    let low = Rect::from_min_size(AREA.min, Vec2::new(200.0, 40.0));
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(300.0, 300.0))
        .build_ui_state(|ui, offset: &mut f32| vertical_bar(ui, low, "low", 200.0, offset), 160.0);
    harness.run();
    assert_eq!(*harness.state(), 160.0);
    let bar = harness.get_by_role(Role::ScrollBar).rect();
    assert!(bar.bottom() <= low.bottom() + 0.5, "{bar:?} in {low:?}");
}

/// Zooming in puts a view further along than its contents reached the frame before.
#[test]
fn a_view_whose_contents_grow_stays_where_it_was_put() {
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(Vec2::new(300.0, 300.0)).build_ui_state(
        |ui, (offset, width): &mut (Vec2, f32)| bars(ui, AREA, "growing", Vec2::new(*width, 0.0), offset),
        (Vec2::new(700.0, 0.0), 1000.0),
    );
    harness.run();
    *harness.state_mut() = (Vec2::new(6000.0, 0.0), 8000.0);
    for _ in 0..5 {
        harness.step();
        assert_eq!(harness.state().0, Vec2::new(6000.0, 0.0));
    }
}

#[test]
fn a_touch_makes_the_bars_wide_enough_for_a_finger() {
    let mut harness = view();
    harness.run();
    let upright = |h: &Harness<'static, Vec2>| {
        h.query_all_by_role(Role::ScrollBar).map(|bar| bar.rect()).find(|bar| bar.height() > bar.width())
    };
    let mouse = upright(&harness).unwrap();
    assert!(mouse.width() < TOUCH_BAR, "the bar a mouse has: {mouse:?}");
    for phase in [egui::TouchPhase::Start, egui::TouchPhase::End] {
        harness.event(egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(1),
            phase,
            pos: AREA.center(),
            force: None,
        });
    }
    harness.run();
    let finger = upright(&harness).unwrap();
    assert!(finger.width() >= TOUCH_BAR, "the bar a finger has: {finger:?}");
    drag(&mut harness, Pos2::new(finger.left() + 1.0, AREA.top() + 5.0), Vec2::new(0.0, 80.0));
    assert!(harness.state().y > 400.0, "its edge takes the finger: {}", harness.state());
}

/// A view an empty spot of which moves it by finger, drawn unless `hidden`.
#[derive(Default)]
struct Panned {
    pan: FingerPan,
    offset: Vec2,
    hidden: bool,
}

/// Its frames are short: a finger held still for 0.8 seconds is a long press.
fn panned() -> Harness<'static, Panned> {
    Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(300.0, 300.0))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            |ui, view: &mut Panned| {
                if !view.hidden {
                    view.offset -= view.pan.moved(ui);
                    let spot = ui.interact(AREA, egui::Id::unique("spot"), egui::Sense::click_and_drag());
                    view.pan.starts(ui, &spot);
                }
            },
            Panned::default(),
        )
}

fn touch(harness: &mut Harness<'static, Panned>, phase: egui::TouchPhase, pos: Pos2) {
    harness.event(egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(1),
        phase,
        pos,
        force: None,
    });
}

/// The finger goes down at `from` and moves to `to` in one go.
fn finger_down_and_over(harness: &mut Harness<'static, Panned>, from: Pos2, to: Pos2) {
    harness.step();
    touch(harness, egui::TouchPhase::Start, from);
    harness.drag_at(from);
    harness.step();
    touch(harness, egui::TouchPhase::Move, to);
    harness.hover_at(to);
    harness.step();
}

fn finger_up(harness: &mut Harness<'static, Panned>, at: Pos2) {
    touch(harness, egui::TouchPhase::End, at);
    harness.drop_at(at);
    harness.event(egui::Event::PointerGone);
    harness.step();
    harness.step();
}

#[test]
fn a_view_follows_a_finger_from_where_it_went_down() {
    let (from, to) = (Pos2::new(100.0, 150.0), Pos2::new(90.0, 90.0));
    let mut harness = panned();
    finger_down_and_over(&mut harness, from, to);
    finger_up(&mut harness, to);
    assert_eq!(harness.state().offset, from - to, "one move and a release scroll by the whole move");
    harness.hover_at(from);
    harness.step();
    assert_eq!(harness.state().offset, from - to, "and the finger is gone");
}

#[test]
fn a_finger_lifted_while_the_view_is_hidden_leaves_nothing_for_the_mouse() {
    let (from, to) = (Pos2::new(100.0, 150.0), Pos2::new(90.0, 90.0));
    let mut harness = panned();
    finger_down_and_over(&mut harness, from, to);
    harness.step();
    let before = harness.state().offset;
    assert_eq!(before, from - to);
    harness.state_mut().hidden = true;
    harness.step();
    finger_up(&mut harness, to);
    harness.hover_at(from);
    harness.drag_at(from);
    harness.step();
    harness.state_mut().hidden = false;
    for y in [140.0, 120.0, 60.0] {
        harness.hover_at(Pos2::new(100.0, y));
        harness.step();
    }
    assert_eq!(harness.state().offset, before, "the mouse's drag moves nothing");
}
