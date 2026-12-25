// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_engine::model::{
    Clip, ContentId, ControllerMapping, LaunchMode, LaunchSettings, LauncherColumn, Scene, Slot, TrackId,
};

/// One column of one slot, its clip in `mode`, and Q mapped to it.
fn project(mode: LaunchMode) -> Project {
    let mut project = Project::default();
    let clip =
        Clip { launch: LaunchSettings { mode, ..LaunchSettings::default() }, ..Clip::new(ContentId(1), 0.0, 1.0) };
    project.launcher.scenes.push(Scene::default());
    project
        .launcher
        .columns
        .push(LauncherColumn { track: TrackId(1), slots: vec![Slot { clip: Some(clip), has_stop: true }] });
    project.controller_mappings.push(ControllerMapping {
        source: MappingSource::key("Q").unwrap(),
        target: MappingTarget::Slot { track: TrackId(1), scene: 0 },
    });
    project
}

fn key(key: Key, pressed: bool) -> KeyEvent {
    KeyEvent { key, pressed, repeat: false, modifiers: false }
}

fn ids(actions: &[Action]) -> Vec<&str> {
    actions.iter().map(|a| a.id).collect()
}

#[test]
fn a_mapped_key_presses_and_releases_and_ignores_repeats() {
    let project = project(LaunchMode::Gate);
    let mut keys = LaunchKeys::default();
    let mut actions = Vec::new();
    assert_eq!(keys.handle(&project, &key(Key::Q, true), &mut actions), Outcome::Taken);
    let repeat = KeyEvent { repeat: true, ..key(Key::Q, true) };
    assert_eq!(keys.handle(&project, &repeat, &mut actions), Outcome::Taken);
    assert_eq!(keys.handle(&project, &key(Key::Q, false), &mut actions), Outcome::Taken);
    assert_eq!(ids(&actions), ["clip.launch", "clip.release"]);
    assert_eq!(actions[0].params, json!({ "track": 1, "scene": 0 }));
    // Unmapped keys and keys with a modifier are the shortcuts'.
    assert_eq!(keys.handle(&project, &key(Key::W, true), &mut actions), Outcome::Pass);
    let ctrl = KeyEvent { modifiers: true, ..key(Key::Q, true) };
    assert_eq!(keys.handle(&project, &ctrl, &mut actions), Outcome::Pass);
    assert_eq!(keys.handle(&project, &key(Key::W, false), &mut actions), Outcome::Pass);
    assert_eq!(actions.len(), 2);
}

#[test]
fn a_held_key_is_released_when_the_window_loses_the_keyboard() {
    let project = project(LaunchMode::Gate);
    let mut keys = LaunchKeys::default();
    let mut actions = Vec::new();
    keys.handle(&project, &key(Key::Q, true), &mut actions);
    keys.release_all(&project, &mut actions);
    assert_eq!(ids(&actions), ["clip.launch", "clip.release"]);
    // The key up that comes later finds nothing held.
    assert_eq!(keys.handle(&project, &key(Key::Q, false), &mut actions), Outcome::Pass);
    assert_eq!(actions.len(), 2);
    // A trigger clip has no release to send.
    let project = super::tests::project(LaunchMode::Trigger);
    keys.handle(&project, &key(Key::Q, true), &mut actions);
    keys.release_all(&project, &mut actions);
    assert_eq!(ids(&actions), ["clip.launch", "clip.release", "clip.launch"]);
}

#[test]
fn the_mapping_mode_maps_the_next_key_to_the_picked_control() {
    let project = project(LaunchMode::Trigger);
    let mut keys = LaunchKeys::default();
    let mut actions = Vec::new();
    keys.toggle_mode();
    // Nothing picked: keys go on to the shortcuts, and a mapped key does not launch.
    assert_eq!(keys.handle(&project, &key(Key::W, true), &mut actions), Outcome::Pass);
    assert_eq!(keys.handle(&project, &key(Key::Q, true), &mut actions), Outcome::Pass);
    assert!(actions.is_empty());
    keys.pick(MappingTarget::Scene { scene: 0 });
    assert_eq!(keys.handle(&project, &key(Key::W, true), &mut actions), Outcome::Taken);
    assert_eq!(keys.handle(&project, &key(Key::Delete, true), &mut actions), Outcome::Taken);
    assert_eq!(ids(&actions), ["mapping.add", "mapping.remove"]);
    let target = json!({ "command": "scene.launch", "scene": 0 });
    assert_eq!(actions[0].params, json!({ "target": target, "source": "key:W" }));
    assert_eq!(actions[1].params, json!({ "target": target }));
    // Picking it again drops it; Escape leaves the mode.
    keys.pick(MappingTarget::Scene { scene: 0 });
    assert_eq!(keys.mode.selected, None);
    keys.pick(MappingTarget::Stop { track: TrackId(1) });
    assert_eq!(keys.handle(&project, &key(Key::Escape, true), &mut actions), Outcome::Taken);
    assert_eq!(keys.mode, MapMode::default());
}

fn note(note: u8, pressed: bool) -> MappedNote {
    MappedNote { channel: 10, note, pressed }
}

/// [`project`] with the pad `note:10:36` mapped to the slot as well.
fn project_with_pad(mode: LaunchMode) -> Project {
    let mut project = project(mode);
    project.controller_mappings.push(ControllerMapping {
        source: MappingSource::note(10, 36).unwrap(),
        target: MappingTarget::Slot { track: TrackId(1), scene: 0 },
    });
    project
}

#[test]
fn the_projects_note_sources_are_what_the_live_input_takes() {
    let project = project_with_pad(LaunchMode::Trigger);
    assert_eq!(mapped_notes(&project), [(10, 36)].into_iter().collect());
    assert!(mapped_notes(&super::tests::project(LaunchMode::Trigger)).is_empty(), "a key is not a note");
}

#[test]
fn a_mapped_note_presses_and_releases() {
    let project = project_with_pad(LaunchMode::Gate);
    let mut keys = LaunchKeys::default();
    let mut actions = Vec::new();
    keys.handle_notes(&project, &[note(36, true), note(36, false)], &mut actions);
    assert_eq!(ids(&actions), ["clip.launch", "clip.release"]);
    assert_eq!(actions[1].params, json!({ "track": 1, "scene": 0 }));
    // A release with no press before it, and a note nothing maps, run nothing.
    keys.handle_notes(&project, &[note(36, false), note(40, true), note(40, false)], &mut actions);
    assert_eq!(actions.len(), 2);
    // A note held when its project left is forgotten: its release runs nothing here.
    keys.handle_notes(&project, &[note(36, true)], &mut actions);
    keys.forget_notes();
    keys.handle_notes(&project, &[note(36, false)], &mut actions);
    assert_eq!(ids(&actions), ["clip.launch", "clip.release", "clip.launch"]);
}

#[test]
fn the_mapping_mode_maps_the_next_note_to_the_picked_control_and_launches_nothing() {
    let project = project_with_pad(LaunchMode::Gate);
    let mut keys = LaunchKeys::default();
    let mut actions = Vec::new();
    keys.toggle_mode();
    // Nothing picked: a mapped pad does not launch, and nothing is mapped.
    keys.handle_notes(&project, &[note(36, true), note(36, false)], &mut actions);
    assert!(actions.is_empty());
    keys.pick(MappingTarget::Scene { scene: 0 });
    keys.handle_notes(&project, &[note(37, true), note(37, false)], &mut actions);
    assert_eq!(ids(&actions), ["mapping.add"]);
    let target = json!({ "command": "scene.launch", "scene": 0 });
    assert_eq!(actions[0].params, json!({ "target": target, "source": "note:10:37" }));
    // A pad that went down before the mode came on still gets its release.
    keys.toggle_mode();
    keys.handle_notes(&project, &[note(36, true)], &mut actions);
    keys.toggle_mode();
    keys.handle_notes(&project, &[note(36, false)], &mut actions);
    assert_eq!(ids(&actions), ["mapping.add", "clip.launch", "clip.release"]);
}

#[test]
fn targets_give_the_commands_their_parameters() {
    assert_eq!(
        target_params(MappingTarget::Slot { track: TrackId(3), scene: 1 }),
        json!({ "command": "clip.launch", "track": 3, "scene": 1 })
    );
    assert_eq!(target_params(MappingTarget::Scene { scene: 2 }), json!({ "command": "scene.launch", "scene": 2 }));
    assert_eq!(
        target_params(MappingTarget::Stop { track: TrackId(3) }),
        json!({ "command": "track.stop", "track": 3 })
    );
}
