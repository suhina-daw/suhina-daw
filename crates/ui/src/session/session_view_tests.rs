// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A control surface's window counts Launcher columns, not the visible UI columns: a
/// presentation folder between them, a reordered track, or a folded child must not move the
/// outline onto another track.
#[test]
fn a_surface_outline_follows_launcher_columns_not_visible_column_numbers() {
    let surface = suhina_session::ControlSurfaceWindow {
        id: "apc40-mkii".into(),
        name: "APC40 MkII".into(),
        track: 1,
        scene: 0,
        tracks: 2,
        scenes: 5,
    };
    let span = |min, max| egui::Rangef::new(min, max);
    let spans = [
        (None, span(0.0, 10.0)),
        (Some(2), span(10.0, 20.0)),
        (Some(0), span(20.0, 30.0)),
        (Some(1), span(30.0, 40.0)),
        (None, span(40.0, 50.0)),
    ];
    assert_eq!(
        surface_track_runs(&surface, spans),
        [span(10.0, 20.0), span(30.0, 40.0)],
        "a reordered launcher 0 between 2 and 1 is not enclosed"
    );
    let spans = [(None, span(0.0, 10.0)), (Some(2), span(10.0, 20.0)), (Some(0), span(20.0, 30.0))];
    assert_eq!(surface_track_runs(&surface, spans), [span(10.0, 20.0)], "only launcher 2 is visible");
    // A presentation folder has no Launcher index and breaks a run too.
    let folder = [(Some(1), span(0.0, 10.0)), (None, span(10.0, 20.0)), (Some(2), span(20.0, 30.0))];
    assert_eq!(
        surface_track_runs(&surface, folder),
        [span(0.0, 10.0), span(20.0, 30.0)],
        "the folder between launcher 1 and 2 is not enclosed"
    );
    let folded = [(Some(0), span(10.0, 20.0)), (Some(2), span(20.0, 30.0))];
    let surface = suhina_session::ControlSurfaceWindow { track: 0, tracks: 3, ..surface };
    assert_eq!(surface_track_runs(&surface, folded), [span(10.0, 30.0)], "folded launcher 1 leaves no gap");
}

/// The two named surfaces keep their own colors, and further surfaces alternate the accent
/// and the selection color among themselves whatever their positions in the list.
#[test]
fn further_surface_outlines_alternate_apart_from_the_named_ones() {
    let window = |id: &str| suhina_session::ControlSurfaceWindow {
        id: id.into(),
        name: id.into(),
        track: 0,
        scene: 0,
        tracks: 1,
        scenes: 1,
    };
    assert_eq!(surface_outline_color(&window("apc40-mkii"), 0), surface_outline_color(&window("apc40-mkii"), 1));
    assert_eq!(
        surface_outline_color(&window("launchkey-61-mk4"), 0),
        surface_outline_color(&window("launchkey-61-mk4"), 1)
    );
    let first = surface_outline_color(&window("first"), 0);
    let second = surface_outline_color(&window("second"), 1);
    assert_ne!(first, second, "the other surfaces take different colors");
    assert_eq!(surface_outline_color(&window("third"), 0), first, "the pair repeats");
    assert!(named_surface(&window("apc40-mkii")) && named_surface(&window("launchkey-61-mk4")));
    assert!(!named_surface(&window("first")));
}

/// The most the mixer grows leaves the body the slot rows and the room a track column's border and
/// padding add around them, so the stop row under the last scene shows whole (#1336).
#[test]
fn the_mixer_grows_no_higher_than_leaves_the_slot_rows_and_their_insets() {
    let state = SessionViewState { mixer_dragged: Some(10_000.0), ..Default::default() };
    let (view, scenes) = (600.0, 3);
    let plain = mixer_height(&state, view, scenes, 0.0);
    let padded = mixer_height(&state, view, scenes, 14.0);
    assert_eq!(plain - padded, 14.0, "{plain} without insets, {padded} with");
    let body = view - header_height() - 1.0 - padded - 1.0;
    assert_eq!(body, (scenes as f32 + 1.0) * slot_pitch() + 14.0, "the body holds every row and the insets");
}

/// Several slots (#1317): Ctrl-click adds a slot or takes it out, Shift-click takes the rectangle
/// from the slot clicked before across the tracks as the view shows them, and a plain click
/// selects one again.
#[test]
fn ctrl_and_shift_clicks_select_several_slots() {
    use egui::Modifiers;
    let mut state = SessionViewState { slot_order: vec![TrackId(1), TrackId(2), TrackId(3)], ..Default::default() };
    state.click_slot((TrackId(1), 0), Modifiers::NONE);
    assert_eq!(state.picked_slots(), [(TrackId(1), 0)]);
    state.click_slot((TrackId(2), 1), Modifiers::COMMAND);
    assert_eq!(state.picked_slots(), [(TrackId(1), 0), (TrackId(2), 1)]);
    assert_eq!(state.selected_slot, Some((TrackId(2), 1)), "the detail area shows the one clicked last");
    state.click_slot((TrackId(1), 0), Modifiers::COMMAND);
    assert_eq!(state.picked_slots(), [(TrackId(2), 1)], "Ctrl takes a selected one out");

    // Shift: the rectangle from the slot clicked before, empty slots and all.
    state.click_slot((TrackId(1), 0), Modifiers::NONE);
    state.click_slot((TrackId(3), 1), Modifiers::SHIFT);
    let mut block = state.picked_slots();
    block.sort();
    assert_eq!(
        block,
        [(TrackId(1), 0), (TrackId(1), 1), (TrackId(2), 0), (TrackId(2), 1), (TrackId(3), 0), (TrackId(3), 1)]
    );
    assert!(state.slot_picked((TrackId(2), 0)) && !state.slot_picked((TrackId(2), 2)));
    // A second Shift-click goes from the same first slot.
    state.click_slot((TrackId(2), 0), Modifiers::SHIFT);
    assert_eq!(state.picked_slots().len(), 2);

    state.click_slot((TrackId(3), 2), Modifiers::NONE);
    assert_eq!(state.picked_slots(), [(TrackId(3), 2)], "a plain click selects one");
    state.clear_slots();
    assert!(state.picked_slots().is_empty());
}

#[test]
fn the_io_button_grows_a_low_mixer_and_hiding_the_io_puts_its_height_back() {
    let mut state = SessionViewState { mixer_height: 166.0, ..SessionViewState::default() };
    toggle_io(&mut state, 166.0);
    assert!(state.show_io);
    assert_eq!((state.mixer_height, state.io_restore), (IO_MIXER_HEIGHT, Some(166.0)));
    toggle_io(&mut state, IO_MIXER_HEIGHT);
    assert!(!state.show_io);
    assert_eq!((state.mixer_height, state.io_restore), (166.0, None));
}

#[test]
fn the_io_button_leaves_a_mixer_tall_enough_as_it_is() {
    let mut state = SessionViewState { mixer_height: 500.0, ..SessionViewState::default() };
    toggle_io(&mut state, 500.0);
    assert_eq!((state.show_io, state.mixer_height, state.io_restore), (true, 500.0, None));
    toggle_io(&mut state, 500.0);
    assert_eq!((state.show_io, state.mixer_height), (false, 500.0));
}

#[test]
fn with_the_io_shown_the_mixer_may_grow_over_the_slots_to_fit_it() {
    // Many scenes leave the mixer only its default height under the slots.
    let (_, most) = mixer_bounds(900.0, 40, 2.0, false);
    assert!(most < IO_MIXER_HEIGHT, "{most}");
    let (_, most) = mixer_bounds(900.0, 40, 2.0, true);
    assert!(most >= IO_MIXER_HEIGHT, "{most}");
    // A window too low for it keeps the mixer under the header; the section scrolls.
    let (_, most) = mixer_bounds(250.0, 40, 2.0, true);
    assert!(most <= 250.0, "{most}");
}
