// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The selection's window side (`docs/spec/selection.md` › The window follows): a command that
//! moves the session's selection during a frame is not undone by the window's older pick, and a
//! click that moves the window's is published.

use super::*;

/// A window on a track with two devices, pointing at the first, with the session agreeing.
fn window_on_two_devices() -> (App, TrackId) {
    let mut app = App::new();
    let mut session = Session::new(crate::demo::demo_project());
    let track = session.project().tracks[0].id;
    session.execute("device.add", &json!({ "track": track.0, "id": "utility" })).unwrap();
    session.execute("device.add", &json!({ "track": track.0, "id": "fm-synth" })).unwrap();
    session.execute("track.select", &json!({ "track": track.0 })).unwrap();
    app.set_session(session, &[]);
    app.arrangement.selected_tracks = vec![track];
    app.view.selected = Some(track);
    app.view.selected_tracks = vec![track];
    app.selected_device = Some((track, detail_view::DeviceAt::at(0)));
    (app, track)
}

/// A controller's `device.selectNext` runs between the frame's start and its end: the window
/// still points at the first device, and its own publish must not put the selection back.
#[test]
fn a_script_selection_is_not_undone_by_the_windows_older_pick() {
    let (mut app, _) = window_on_two_devices();
    let before = app.window_selection();
    app.run(&Action::new("device.selectNext", json!({})));
    assert_eq!(app.session().and_then(Session::selected_device_path), Some(vec![1]), "the command moved it");
    app.publish_session_selection(before);
    assert_eq!(
        app.session().and_then(Session::selected_device_path),
        Some(vec![1]),
        "the window had not changed, so it published nothing"
    );
}

/// A click that picks another device changes the window during the frame; the publish runs the
/// same `device.select` the CLI and scripts run.
#[test]
fn a_click_on_another_device_is_published() {
    let (mut app, track) = window_on_two_devices();
    let before = app.window_selection();
    app.selected_device = Some((track, detail_view::DeviceAt::at(1)));
    app.publish_session_selection(before);
    assert_eq!(app.session().and_then(Session::selected_device_path), Some(vec![1]));
}

/// A command that selects another track leaves no slot of the old one behind: the detail area
/// shows the new track's chain, not a clip on the track the command left.
#[test]
fn a_command_selecting_another_track_clears_the_old_slot() {
    let mut app = App::new();
    let mut session = Session::new(crate::demo::demo_project());
    let first = session.project().tracks[0].id;
    let second = session.project().tracks[1].id;
    session.execute("track.select", &json!({ "track": first.0 })).unwrap();
    app.set_session(session, &[]);
    app.arrangement.selected_tracks = vec![first];
    app.view.selected = Some(first);
    app.view.selected_slot = Some((first, 0));
    app.projects_mut().execute("track.select", &json!({ "track": second.0 })).unwrap();
    app.follow_session_selection();
    assert_eq!(app.view.selected, Some(second));
    assert_eq!(app.view.selected_slot, None, "the old track's slot is gone");
}

/// A device clicked in another track's mixer list publishes its track and its device in the
/// same frame; the track's first device must not replace the click next frame.
#[test]
fn a_device_clicked_with_its_track_is_published_together() {
    let mut app = App::new();
    let mut session = Session::new(crate::demo::demo_project());
    let first = session.project().tracks[0].id;
    let second = session.project().tracks[1].id;
    session.execute("device.add", &json!({ "track": first.0, "id": "utility" })).unwrap();
    session.execute("device.add", &json!({ "track": second.0, "id": "utility" })).unwrap();
    session.execute("track.select", &json!({ "track": first.0 })).unwrap();
    app.set_session(session, &[]);
    app.arrangement.selected_tracks = vec![first];
    app.view.selected = Some(first);
    let before = app.window_selection();
    app.arrangement.selected_tracks = vec![second];
    app.view.selected = Some(second);
    app.view.selected_tracks = vec![second];
    app.selected_device = Some((second, detail_view::DeviceAt::at(0)));
    app.publish_session_selection(before);
    let session = app.session().unwrap();
    assert_eq!(session.selected_track(), Some(second));
    assert_eq!(session.selected_device_path(), Some(vec![0]));
}

/// A presentation folder is a track even without a mixer channel: a window click on it is
/// published, and selecting it again keeps it.
#[test]
fn a_presentation_folder_is_published() {
    let mut app = App::new();
    let mut session = Session::new(crate::demo::demo_project());
    let first = session.project().tracks[0].id;
    let made = session.execute("track.folder", &json!({ "tracks": [first.0], "name": "Folder" })).unwrap();
    let folder = TrackId(made["track"].as_u64().unwrap_or_default() as u32);
    session.execute("track.select", &json!({ "track": first.0 })).unwrap();
    app.set_session(session, &[]);
    app.arrangement.selected_tracks = vec![first];
    app.view.selected = Some(first);
    let before = app.window_selection();
    app.arrangement.selected_tracks = vec![folder];
    app.view.selected = Some(folder);
    app.view.selected_tracks = vec![folder];
    app.publish_session_selection(before);
    assert_eq!(app.session().and_then(Session::selected_track), Some(folder));
}

/// A device a command set on the project becoming active is applied after that project's own
/// view is restored, not overwritten by the pick the view had when it was left.
#[test]
fn a_command_on_the_project_being_shown_wins_over_its_stored_pick() {
    let mut app = App::new();
    let mut first = Session::new(crate::demo::demo_project());
    let track = first.project().tracks[0].id;
    first.execute("device.add", &json!({ "track": track.0, "id": "utility" })).unwrap();
    first.execute("device.add", &json!({ "track": track.0, "id": "fm-synth" })).unwrap();
    first.execute("track.select", &json!({ "track": track.0 })).unwrap();
    let first_id = app.open_project(first, &[], OpenAs::NewTab).unwrap();
    app.arrangement.selected_tracks = vec![track];
    app.view.selected = Some(track);
    app.selected_device = Some((track, detail_view::DeviceAt::at(0)));
    app.open_project(Session::new(crate::demo::demo_project()), &[], OpenAs::NewTab).unwrap();

    // On the inactive first project, a command picks its second device; then the tab switches.
    app.projects_mut().execute_in(Some(first_id), "device.select", &json!({ "track": track.0, "device": 1 })).unwrap();
    app.projects_mut().execute("project.switch", &json!({ "project": first_id.0 })).unwrap();
    app.follow_active(&egui::Context::default());
    app.follow_session_selection();
    assert_eq!(app.session().and_then(Session::selected_device_path), Some(vec![1]));
    assert_eq!(app.selected_device, Some((track, detail_view::DeviceAt::at(1))), "the stored pick did not win");
}

/// A track removed from the session clears the window highlight its empty selection left
/// behind, so an undo that brings the track back does not leave a stale highlight.
#[test]
fn an_empty_session_clears_a_removed_tracks_highlight() {
    let mut app = App::new();
    let mut session = Session::new(crate::demo::demo_project());
    let track = session.project().tracks[0].id;
    session.execute("track.select", &json!({ "track": track.0 })).unwrap();
    app.set_session(session, &[]);
    app.arrangement.selected_tracks = vec![track];
    app.view.selected = Some(track);
    app.projects_mut().execute("track.delete", &json!({ "track": track.0 })).unwrap();
    app.follow_session_selection();
    assert_eq!(app.view.selected, None);
    assert!(app.arrangement.selected_tracks.is_empty());
    assert_eq!(app.selected_device, None);
}

/// A clip clicked in the Launcher is published as the session's selection, and a command that
/// selects another clip moves the window's slot to it.
#[test]
fn a_clip_click_is_published_and_a_command_selects_one_in_the_window() {
    let mut app = App::new();
    let session = Session::new(crate::demo::demo_project());
    let track = session.project().tracks[0].id;
    let first = session.project().launcher.columns[0].slots[0]
        .clip
        .as_ref()
        .map(|clip| clip.id)
        .unwrap_or_else(|| panic!("the demo's first clip"));
    let second = session.project().launcher.columns[0].slots[1]
        .clip
        .as_ref()
        .map(|clip| clip.id)
        .unwrap_or_else(|| panic!("the demo's second clip"));
    app.set_session(session, &[]);
    app.view.selected = Some(track);
    app.view.selected_tracks = vec![track];
    app.view.selected_slot = Some((track, 1));

    // The window clicks the first slot; its pick is what the session takes.
    let before = app.window_selection();
    app.view.selected_slot = Some((track, 0));
    app.publish_session_selection(before);
    assert_eq!(app.session().and_then(Session::selected_clip), Some((track, first)));

    // A command moves the selection; the window follows it to the second slot.
    app.projects_mut().execute("clip.select", &json!({ "track": track.0, "clip": second.0 })).unwrap();
    app.follow_session_selection();
    assert_eq!(app.view.selected_slot, Some((track, 1)));
    assert_eq!(app.session().and_then(Session::selected_clip), Some((track, second)));

    // Clearing the clip keeps the track; the window's pick stays until the window itself
    // changes it, as a track pick does.
    app.projects_mut().execute("clip.select", &json!({ "off": true })).unwrap();
    app.follow_session_selection();
    assert_eq!(app.session().and_then(Session::selected_track), Some(track));
    assert_eq!(app.view.selected_slot, Some((track, 1)), "the window keeps its own pick");
}

/// A device-only click does not republish the window's old clip pick after a command cleared the
/// clip selection: the clear stands until the window picks a clip itself.
#[test]
fn a_device_click_does_not_republish_a_cleared_clip() {
    let (mut app, track) = window_on_two_devices();
    let clip = app
        .session()
        .and_then(|session| session.project().launcher.columns[0].slots[0].clip.as_ref().map(|clip| clip.id))
        .unwrap_or_else(|| panic!("the demo's first clip"));
    app.projects_mut().execute("clip.select", &json!({ "track": track.0, "scene": 0 })).unwrap();
    app.follow_session_selection();
    app.projects_mut().execute("clip.select", &json!({ "off": true })).unwrap();
    app.follow_session_selection();
    assert_eq!(app.session().and_then(Session::selected_clip), None);
    let before = app.window_selection();
    app.selected_device = Some((track, detail_view::DeviceAt::at(1)));
    app.publish_session_selection(before);
    assert_eq!(app.session().and_then(Session::selected_clip), None, "the device click did not bring back {clip:?}");
}

/// A command that moves a clip under the window's selected slot does not make the clip now in
/// that slot the window's pick: the session follows the moved clip, not the slot's new contents.
#[test]
fn a_command_moving_a_clip_is_not_republished_as_the_slots_new_clip() {
    let mut app = App::new();
    let mut session = Session::new(crate::demo::demo_project());
    let track = session.project().tracks[0].id;
    let first = session.project().launcher.columns[0].slots[0]
        .clip
        .as_ref()
        .map(|clip| clip.id)
        .unwrap_or_else(|| panic!("the demo's first clip"));
    let second = session.project().launcher.columns[0].slots[1]
        .clip
        .as_ref()
        .map(|clip| clip.id)
        .unwrap_or_else(|| panic!("the demo's second clip"));
    session.execute("clip.select", &json!({ "track": track.0, "scene": 0 })).unwrap();
    app.set_session(session, &[]);
    app.follow_session_selection();
    let before = app.window_selection();
    app.projects_mut().execute("clip.moveSlot", &json!({ "track": track.0, "scene": 0, "toScene": 1 })).unwrap();
    assert_eq!(app.session().and_then(Session::selected_clip), Some((track, first)));
    app.publish_session_selection(before);
    assert_eq!(
        app.session().and_then(Session::selected_clip),
        Some((track, first)),
        "the slot's new clip {second:?} did not become the selection"
    );
}

/// `view.clip` shows the selected clip's editor: the Launcher for a slot clip, with the detail
/// area open on the piano roll.
#[test]
fn view_clip_opens_the_selected_clips_editor() {
    let mut app = App::new();
    let mut session = Session::new(crate::demo::demo_project());
    let track = session.project().tracks[0].id;
    let clip = session.project().launcher.columns[0].slots[0]
        .clip
        .as_ref()
        .map(|clip| clip.id)
        .unwrap_or_else(|| panic!("the demo's first clip"));
    session.execute("clip.select", &json!({ "track": track.0, "clip": clip.0 })).unwrap();
    app.set_session(session, &[]);
    app.follow_session_selection();
    app.detail_open = false;
    app.detail_showing = detail_view::Showing::Devices;

    app.do_action("view.clip", &mut Vec::new());
    assert_eq!(app.shown, View::Session, "a Launcher clip opens in the Launcher");
    assert!(app.detail_open, "the detail area opens");
    assert_eq!(app.detail_showing, detail_view::Showing::Clip, "the clip editor shows");
    assert!(app.piano_clip(app.shown_clip()).is_some(), "the MIDI clip has a piano roll");
}

/// `view.clip` on an arrangement clip switches to the Arrangement and picks the clip there.
#[test]
fn view_clip_opens_an_arrangement_clip_in_the_arrangement() {
    let mut app = App::new();
    let mut session = Session::new(crate::demo::demo_project());
    let track = session.project().arrangement.lanes[0].track.unwrap_or_else(|| panic!("the demo's first lane"));
    let clip = session.project().arrangement.lanes[0].clips[0].id;
    session.execute("clip.select", &json!({ "clip": clip.0 })).unwrap();
    app.set_session(session, &[]);
    app.follow_session_selection();
    app.shown = View::Session;

    app.do_action("view.clip", &mut Vec::new());
    assert_eq!(app.shown, View::Arrangement, "an arrangement clip opens in the Arrangement");
    assert_eq!(app.arrangement.selected_clip(), Some((track, clip)));
    assert!(app.detail_open, "the detail area opens");
    assert_eq!(app.detail_showing, detail_view::Showing::Clip, "the clip editor shows");
}

/// Switching from the Launcher to the Arrangement keeps the Launcher clip selected: a view switch
/// is not a clip pick, so it publishes nothing for the clip.
#[test]
fn switching_views_keeps_the_selected_clip() {
    let mut app = App::new();
    let mut session = Session::new(crate::demo::demo_project());
    let track = session.project().tracks[0].id;
    let clip = session.project().launcher.columns[0].slots[0]
        .clip
        .as_ref()
        .map(|clip| clip.id)
        .unwrap_or_else(|| panic!("the demo's first clip"));
    session.execute("clip.select", &json!({ "track": track.0, "clip": clip.0 })).unwrap();
    app.set_session(session, &[]);
    app.follow_session_selection();
    let before = app.window_selection();
    app.shown = View::Arrangement;
    app.publish_session_selection(before);
    assert_eq!(app.session().and_then(Session::selected_clip), Some((track, clip)), "the clip stays selected");
}

/// An empty Launcher slot clicked is published as the selected slot (not a clip), and a command
/// selecting one moves the window's slot even though there is no clip to show.
#[test]
fn an_empty_slot_is_published_and_followed() {
    let mut app = App::new();
    let session = Session::new(crate::demo::demo_project());
    let (track, scene) = session
        .project()
        .launcher
        .columns
        .iter()
        .find_map(|column| column.slots.iter().position(|slot| slot.clip.is_none()).map(|scene| (column.track, scene)))
        .unwrap_or_else(|| panic!("the demo has an empty slot"));
    let other = session
        .project()
        .launcher
        .columns
        .iter()
        .find_map(|column| column.slots.iter().position(|slot| slot.clip.is_none()).map(|scene| (column.track, scene)))
        .filter(|key| *key != (track, scene))
        .unwrap_or((track, scene));
    app.set_session(session, &[]);
    app.view.selected = Some(track);
    app.view.selected_tracks = vec![track];
    app.view.selected_slot = Some((track, scene));

    let before = app.window_selection();
    app.projects_mut().execute("slot.select", &json!({ "track": track.0, "scene": scene })).unwrap();
    app.follow_session_selection();
    assert_eq!(app.view.selected_slot, Some((track, scene)), "the command's slot shows");

    app.view.selected_slot = Some(other);
    app.publish_session_selection(before);
    assert_eq!(app.session().and_then(Session::selected_slot), Some(other), "the empty slot is published");
    assert_eq!(app.session().and_then(Session::selected_clip), None, "an empty slot selects no clip");
}
