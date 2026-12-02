// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A device's parameters and the macros of the device groups it sits in
//! (`docs/spec/device-groups.md` › The device panel): right-clicking a parameter's control offers
//! **Map to macro ▸ Macro 1 … 8** of the group holding the device, a mapped parameter is marked
//! and offers its unmapping instead, and a mapped parameter's own drags send nothing, since it
//! follows its macro (`device.setParam` refuses it).
//!
//! The chain publishes each device's [`MacroTargets`] for the frame before it draws the device's
//! panel, and the controls read them by the track and the device's place, so the canvases and
//! the parameter list need no new arguments.

use std::sync::Arc;

use egui::{Color32, Id, Pos2, Rect};
use serde_json::{Value, json};
use suhina_engine::model::TrackId;

use crate::detail::detail_view::DeviceAt;
use crate::kit::menu;
use crate::kit::widgets::Action;

/// One parameter a macro maps.
#[derive(Debug, Clone, PartialEq)]
pub struct Mapped {
    /// The parameter's id, as `device.setParam` names it.
    pub param: String,
    /// The group whose macro it is, as the commands name it.
    pub group: Value,
    /// The device's path relative to that group, as `macro.unmap` takes it.
    pub target: String,
    /// The macro, 1 … 8, and its name.
    pub number: usize,
    pub name: String,
}

/// What a device's controls know of the macros around it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MacroTargets {
    /// The nearest group holding the device: its path as the commands name it, the device's path
    /// relative to it, and its eight macros' names. `None` for a device on the track itself.
    pub group: Option<(Value, String, Vec<String>)>,
    /// The device's parameters a macro maps, of this group or one around it.
    pub mapped: Vec<Mapped>,
}

impl MacroTargets {
    /// The mapping of parameter `param`, if a macro maps it.
    pub fn mapping(&self, param: &str) -> Option<&Mapped> {
        self.mapped.iter().find(|m| m.param == param)
    }

    /// Whether there is anything to offer or mark: the device sits in a group.
    pub fn any(&self) -> bool {
        self.group.is_some() || !self.mapped.is_empty()
    }
}

fn key(track: TrackId, at: &DeviceAt) -> Id {
    Id::unique(("macro-targets", track.0, at))
}

/// Keeps `targets` for the device at `at` on `track` for the controls its panel draws.
pub(crate) fn publish(ctx: &egui::Context, track: TrackId, at: &DeviceAt, targets: &MacroTargets) {
    let id = key(track, at);
    if !targets.any() {
        ctx.data_mut(|d| d.remove::<Arc<MacroTargets>>(id));
        return;
    }
    let same = ctx.data(|d| d.get_temp::<Arc<MacroTargets>>(id)).is_some_and(|kept| *kept == *targets);
    if !same {
        ctx.data_mut(|d| d.insert_temp(id, Arc::new(targets.clone())));
    }
}

/// What the chain published for the device at `at` on `track`.
pub(crate) fn of(ctx: &egui::Context, track: TrackId, at: &DeviceAt) -> Option<Arc<MacroTargets>> {
    ctx.data(|d| d.get_temp::<Arc<MacroTargets>>(key(track, at)))
}

/// Marks a mapped parameter's control in `bounds`: a dot in its top right corner, in `accent`.
pub(crate) fn mark(painter: &egui::Painter, bounds: Rect, accent: Color32) {
    let radius = 2.5;
    let at = Pos2::new(bounds.right() - radius - 1.0, bounds.top() + radius + 1.0);
    painter.circle_filled(at, radius, accent);
}

/// The menu a right-click on parameter `param`'s control opens: **Map to macro ▸ Macro 1 … 8**,
/// or for a mapped one **Unmap from** its macro.
pub(crate) fn menu(
    response: &egui::Response,
    track: TrackId,
    targets: &MacroTargets,
    param: &str,
    actions: &mut Vec<Action>,
) {
    if !targets.any() {
        return;
    }
    response.context_menu(|ui| {
        if let Some(mapped) = targets.mapping(param) {
            if menu::entry(ui, &format!("Unmap from {}", mapped.name), None, true).clicked() {
                actions.push(Action::new(
                    "macro.unmap",
                    json!({ "track": track.0, "device": mapped.group, "macro": mapped.number, "target": mapped.target, "param": param }),
                ));
                ui.close();
            }
        } else if let Some((group, target, names)) = &targets.group {
            menu::submenu(ui, "Map to macro", false, |ui| {
                for (index, name) in names.iter().enumerate() {
                    if menu::item(ui, name, false).clicked() {
                        actions.push(Action::new(
                            "macro.map",
                            json!({ "track": track.0, "device": group, "macro": index + 1, "target": target, "param": param }),
                        ));
                        ui.close();
                    }
                }
            });
        }
    });
}
