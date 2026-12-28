// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A clip slot's launch button, pressed and released, and its menu of launch settings
//! (`docs/spec/ui-session-view.md` › Launch settings). A press sends `clip.launch` at once,
//! without waiting for the click to end, so the launch is as close to the beat as the hand was;
//! the release sends `clip.release` for a clip in gate or repeat mode, which listens for it.

use egui::{Response, Ui};
use serde_json::json;
use suhina_engine::model::{LaunchMode, LaunchQuantization, LaunchSettings, TrackId};

use crate::kit::menu;
use crate::kit::widgets::Action;

/// Turns the pointer going down and up on a slot's launch button into `clip.launch` and
/// `clip.release`. A click without the pointer (a keyboard or an accessibility tool) launches.
/// `scene` counts from 0, as the commands do. `launch` is the slot clip's settings, `None` for an empty slot.
/// `playing`: the slot's clip is playing, so a press or click on a trigger clip (one that
/// listens for no release) stops it instead — the mark is the stop square then.
/// Returns whether it acted (launched, or stopped).
pub fn press_and_release(
    ui: &Ui,
    response: &Response,
    track: TrackId,
    scene: usize,
    launch: Option<LaunchSettings>,
    playing: bool,
    actions: &mut Vec<Action>,
) -> bool {
    let key = response.id.with("held");
    let was_down = ui.ctx().data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    let down = response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    let params = json!({ "track": track.0, "scene": scene });
    // A clip in gate, toggle or repeat mode listens for the release; its button keeps its own
    // press-and-release meaning even while it plays.
    let stopping = playing && !launch.is_some_and(|l| l.mode.uses_release());
    let mut acted = false;
    if down && !was_down {
        if stopping {
            actions.push(Action::new("track.stop", json!({ "track": track.0 })));
        } else {
            actions.push(Action::new("clip.launch", params.clone()));
        }
        acted = true;
    } else if !down && was_down {
        if launch.is_some_and(|l| l.mode.uses_release()) {
            actions.push(Action::new("clip.release", params));
        }
    } else if response.clicked() && !was_down {
        if stopping {
            actions.push(Action::new("track.stop", json!({ "track": track.0 })));
        } else {
            actions.push(Action::new("clip.launch", params));
        }
        acted = true;
    }
    if down != was_down {
        ui.ctx().data_mut(|d| d.insert_temp(key, down));
    }
    acted
}

/// An empty slot's stop button under a finger: it stops the track when the finger is lifted from a
/// tap, not as it goes down, so a finger that drags the view along stops nothing. Returns whether a
/// finger has the button, and [`press_and_release`] is to leave it alone.
pub fn finger_tap(ui: &Ui, response: &Response, track: TrackId, scene: usize, actions: &mut Vec<Action>) -> bool {
    let key = response.id.with("finger");
    let now = ui.ctx().cumulative_frame_nr();
    // Held in the frame before this one: a finger lifted while the slot was not drawn is gone, and
    // the next press there is its own.
    let was_held = ui.ctx().data(|d| d.get_temp::<u64>(key)).is_some_and(|seen| seen + 1 >= now);
    let (down, pressed, touched) =
        ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_pressed(), i.any_touches()));
    let held = response.is_pointer_button_down_on() && down && (touched || (was_held && !pressed));
    if was_held && !held && response.clicked() {
        actions.push(Action::new("clip.launch", json!({ "track": track.0, "scene": scene })));
    }
    if held {
        ui.ctx().data_mut(|d| d.insert_temp(key, now));
    } else if was_held {
        ui.ctx().data_mut(|d| d.remove::<u64>(key));
    }
    held || was_held
}

/// What a menu calls a launch mode.
fn mode_label(mode: LaunchMode) -> &'static str {
    match mode {
        LaunchMode::Trigger => "Trigger",
        LaunchMode::Gate => "Gate",
        LaunchMode::Toggle => "Toggle",
        LaunchMode::Repeat => "Repeat",
    }
}

/// What a menu calls a launch quantisation.
fn quantization_label(quantization: LaunchQuantization) -> &'static str {
    match quantization {
        LaunchQuantization::Global => "Global",
        LaunchQuantization::None => "None",
        other => other.name(),
    }
}

/// The right-click menu of a slot's clip: its launch mode, legato and launch quantisation.
/// `scene` counts from 0, as the commands do.
pub fn launch_menu(ui: &mut Ui, track: TrackId, scene: usize, launch: LaunchSettings, actions: &mut Vec<Action>) {
    ui.set_min_width(160.0);
    let slot = |extra: serde_json::Value| {
        let mut params = json!({ "track": track.0, "scene": scene });
        if let (Some(params), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
            params.extend(extra.clone());
        }
        params
    };
    menu::submenu(ui, &format!("Launch mode: {}", mode_label(launch.mode)), false, |ui| {
        for mode in LaunchMode::ALL {
            if menu::item(ui, mode_label(mode), launch.mode == mode).clicked() {
                actions.push(Action::new("clip.setLaunchMode", slot(json!({ "mode": mode.name() }))));
                ui.close();
            }
        }
    });
    menu::submenu(ui, &format!("Launch quantisation: {}", quantization_label(launch.quantization)), false, |ui| {
        for quantization in LaunchQuantization::ALL {
            if menu::item(ui, quantization_label(quantization), launch.quantization == quantization).clicked() {
                actions.push(Action::new("clip.setQuantization", slot(json!({ "value": quantization.name() }))));
                ui.close();
            }
        }
    });
    // Checked while on; a click turns it the other way.
    if menu::toggle(ui, "Legato", launch.legato).clicked() {
        actions.push(Action::new("clip.setLegato", slot(json!({ "on": !launch.legato }))));
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;

    use super::*;

    #[derive(Default)]
    struct Button {
        hidden: bool,
        /// Whether a finger had the button in the last frame it was drawn.
        finger: bool,
        actions: Vec<Action>,
    }

    /// A finger lifted while the slot is not drawn (the view was switched under it) must not make
    /// the mouse's next press wait for its release.
    #[test]
    fn a_press_after_a_finger_lifted_out_of_sight_is_the_mouses() {
        let mut harness = Harness::builder().with_step_dt(1.0 / 60.0).build_ui_state(
            |ui, button: &mut Button| {
                if !button.hidden {
                    let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(100.0, 40.0));
                    let response = ui.interact(rect, egui::Id::unique("stop"), egui::Sense::click_and_drag());
                    button.finger = finger_tap(ui, &response, TrackId(1), 0, &mut button.actions);
                }
            },
            Button::default(),
        );
        let at = egui::pos2(50.0, 30.0);
        let touch = |phase| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(1),
            phase,
            pos: at,
            force: None,
        };
        harness.step();
        harness.event(touch(egui::TouchPhase::Start));
        harness.drag_at(at);
        harness.step();
        assert!(harness.state().finger, "the finger has the button");
        harness.state_mut().hidden = true;
        harness.step();
        harness.event(touch(egui::TouchPhase::End));
        harness.drop_at(at);
        harness.step();
        harness.state_mut().hidden = false;
        harness.drag_at(at);
        harness.step();
        assert!(!harness.state().finger, "the mouse's press is its own");
        assert_eq!(harness.state().actions, []);
    }
}
