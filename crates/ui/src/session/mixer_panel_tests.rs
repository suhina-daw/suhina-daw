// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const PLACE: Place = Place { column: 3, left: 300.0, width: 100.0 };

#[test]
fn a_strip_in_view_does_not_scroll_the_row() {
    for scroll in [0.0, 100.0, 300.0] {
        assert_eq!(revealed(scroll, 400.0, PLACE), scroll);
    }
}

#[test]
fn a_strip_out_of_sight_scrolls_just_into_view() {
    assert_eq!(revealed(350.0, 400.0, PLACE), 300.0, "past the left edge");
    assert_eq!(revealed(0.0, 350.0, PLACE), 50.0, "past the right edge");
    assert_eq!(revealed(0.0, 60.0, PLACE), 300.0, "a row narrower than the strip shows its start");
}

#[test]
fn the_height_is_the_saved_one_within_its_bounds_and_a_drag_goes_before_it() {
    let mut panel = PanelState::default();
    assert_eq!(panel.strips(), MIXER_HEIGHTS.1 as f32);
    panel.height = 1.0;
    assert_eq!(panel.strips(), MIXER_HEIGHTS.0 as f32);
    panel.dragged = Some(250.0);
    assert_eq!(panel.strips(), 250.0);
}
