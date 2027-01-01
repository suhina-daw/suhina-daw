// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The preset controls in a device's header (docs/spec/presets.md › Saving from the device): one
//! for every built-in device and the drum kit. They follow the name; where
//! their words leave the name too little, each is an icon with the words as its label.

use egui::{Align2, Color32, Id, Key, Pos2, Rect, Ui, Vec2};
use serde_json::json;
use suhina_engine::model::{DeviceId, TrackId};

use super::DeviceAt;
use super::model::DeviceBox;
use crate::kit::theme;
use crate::kit::widgets::{self, Action};

/// The least room the name keeps before the words give way to icons.
const NAME_LEAST: f32 = 64.0;
/// The least room the name keeps at all: past it, a header that has no more shows no controls.
const NAME_SHORTEST: f32 = 24.0;
const ICON: f32 = 14.0;
const GAP: f32 = 4.0;
/// How wide the name's field is where the header has the room.
const FIELD: f32 = 180.0;

/// Typing a preset's name in a header.
#[derive(Clone, Default)]
struct Naming {
    text: String,
    /// The name in use that was asked about, while the field still says it.
    taken: Option<String>,
    /// The field has taken the keyboard once.
    focused: bool,
    /// The device the name is for: another one that takes its place is not saved by it.
    device: DeviceId,
    /// What the save is made with besides the name, such as keeping the sample with the preset.
    params: serde_json::Value,
}

/// A name to ask for in a device's header.
pub(crate) struct AskName {
    pub(crate) track: TrackId,
    pub(crate) at: DeviceAt,
    pub(crate) device: DeviceId,
    /// The parameters of the `device.savePreset` it is for; the field starts with its `name`.
    pub(crate) params: serde_json::Value,
    /// The preset that has the name, when it is asked whether to replace it.
    pub(crate) taken: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Save,
    Update,
    New,
}

impl Kind {
    fn words(self) -> &'static str {
        match self {
            Self::Save => "Save preset",
            Self::Update => "Update preset",
            Self::New => "Save as new",
        }
    }

    fn label(self, device: &DeviceBox) -> String {
        match (self, &device.preset) {
            (Self::Update, Some(held)) => format!("Update preset {}", held.name),
            (Self::New, _) => format!("Save {} as a new preset", device.name),
            _ => format!("Save {} as a preset", device.name),
        }
    }
}

fn naming_id(track: TrackId, at: &DeviceAt) -> Id {
    Id::unique(("preset-naming", track.0, at))
}

/// Opens the name's field in the device's header.
pub(crate) fn ask_name(ctx: &egui::Context, ask: AskName) {
    let AskName { track, at, device, params, taken } = ask;
    let text = params["name"].as_str().unwrap_or_default().trim().to_owned();
    let naming = Naming { text, taken, focused: false, device, params };
    ctx.data_mut(|d| d.insert_temp(naming_id(track, &at), naming));
}

/// What the header offers for the device now.
fn offered(device: &DeviceBox) -> &'static [Kind] {
    match &device.preset {
        None => &[Kind::Save],
        Some(held) if !held.changed => &[],
        Some(held) if held.own => &[Kind::Update, Kind::New],
        Some(_) => &[Kind::New],
    }
}

/// Draws the controls in `room`, the header's room for the device's name, and answers with the
/// room left for the name; `None` while the name's field stands there instead.
pub(super) fn show(
    ui: &mut Ui,
    painter: &egui::Painter,
    room: Rect,
    track: TrackId,
    device: &DeviceBox,
    (bright, dim): (Color32, Color32),
    actions: &mut Vec<Action>,
) -> Option<Rect> {
    if !device.saves_presets() {
        return Some(room);
    }
    let id = naming_id(track, &device.at);
    if let Some(naming) = ui.data(|d| d.get_temp::<Naming>(id)).filter(|naming| naming.device == device.id) {
        name_field(ui, painter, room, track, device, naming, (bright, dim), actions);
        return None;
    }
    let font = theme::ui_font(theme::TEXT_TINY);
    let kinds = offered(device);
    let widths: Vec<f32> = kinds.iter().map(|k| widgets::text_width(ui, k.words(), font.clone()) + 6.0).collect();
    let gaps = GAP * kinds.len() as f32;
    let whole = widgets::text_width(ui, &device.name, theme::ui_font(theme::TEXT)) + GAP * 2.0;
    let words = widths.iter().sum::<f32>() + gaps + whole.min(NAME_LEAST) <= room.width();
    let icons = ICON * kinds.len() as f32 + gaps + NAME_SHORTEST <= room.width();
    if !words && !icons {
        return Some(room);
    }
    // Right after the name, or at the end of the room when the name is cut short for them.
    let taken = if words { widths.iter().sum::<f32>() } else { ICON * kinds.len() as f32 } + gaps;
    let mut right = (room.left() + whole + taken).min(room.right());
    for (kind, width) in kinds.iter().zip(&widths).rev() {
        let width = if words { *width } else { ICON };
        let button = Rect::from_center_size(Pos2::new(right - width / 2.0, room.center().y), Vec2::new(width, ICON));
        right = button.left() - GAP;
        let label = kind.label(device);
        let response = widgets::button_area(ui, button, id.with(kind.words()), &label).on_hover_text(match kind {
            Kind::Update => format!("{label}: its artist, description and tags stay"),
            _ => label.clone(),
        });
        let ink = if response.hovered() || response.has_focus() { bright } else { dim };
        if words {
            painter.text(button.center(), Align2::CENTER_CENTER, kind.words(), font.clone(), ink);
        } else {
            icon(painter, button.center(), *kind, ink);
        }
        if response.clicked() {
            match kind {
                Kind::Update => actions
                    .push(Action::new("device.updatePreset", json!({ "track": track.0, "device": device.at.value() }))),
                // A new device's own name is no name for a preset; one that holds a preset starts
                // from the preset's.
                Kind::Save | Kind::New => {
                    let name = if *kind == Kind::New { &*device.name } else { "" };
                    let params = json!({ "track": track.0, "device": device.at.value(), "name": name });
                    let (at, device) = (device.at.clone(), device.id);
                    ask_name(ui.ctx(), AskName { track, at, device, params, taken: None });
                }
            }
            ui.ctx().request_repaint();
        }
    }
    Some(room.with_max_x((right - GAP).max(room.left())))
}

#[expect(clippy::too_many_arguments)] // the header's room, the device and what it is drawn with
fn name_field(
    ui: &mut Ui,
    painter: &egui::Painter,
    room: Rect,
    track: TrackId,
    device: &DeviceBox,
    mut naming: Naming,
    (bright, dim): (Color32, Color32),
    actions: &mut Vec<Action>,
) {
    let id = naming_id(track, &device.at);
    let font = theme::ui_font(theme::TEXT_TINY);
    let replace_width = widgets::text_width(ui, "Replace", font.clone()) + 6.0;
    let asks = naming.taken.is_some();
    let side = if asks { replace_width + GAP } else { 0.0 };
    let field = Rect::from_min_size(
        Pos2::new(room.left(), room.top() + 2.0),
        Vec2::new((room.width() - side).clamp(0.0, FIELD), room.height() - 4.0),
    );
    let edit = egui::TextEdit::singleline(&mut naming.text)
        .id(id.with("field"))
        .hint_text("Preset name")
        .font(theme::ui_font(theme::TEXT_SMALL));
    let response = widgets::text_input_at(ui, field, edit);
    let label = match &naming.taken {
        Some(name) => format!("You already have a preset called {name}: type another name, or replace it"),
        None => format!("New preset of {}: its name", device.name),
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, label.clone()));
    if !naming.focused {
        response.request_focus();
        naming.focused = true;
    }
    if response.changed() {
        naming.taken = None;
    }
    let given = naming.params.clone();
    let save = |replace: bool, text: &str| {
        let mut params = given.clone();
        params["name"] = json!(text.trim());
        params["replace"] = json!(replace);
        Action::new("device.savePreset", params)
    };
    let mut done = false;
    let mut over_replace = false;
    if asks {
        let button = Rect::from_center_size(
            Pos2::new(field.right() + GAP + replace_width / 2.0, room.center().y),
            Vec2::new(replace_width, ICON),
        );
        let replace = format!("Replace preset {}", naming.taken.as_deref().unwrap_or(&naming.text));
        let answer = widgets::button_area(ui, button, id.with("replace"), &replace)
            .on_hover_text(format!("{replace}: its artist, description and tags stay"));
        let ink = if answer.hovered() || answer.has_focus() { bright } else { dim };
        painter.text(button.center(), Align2::CENTER_CENTER, "Replace", font, ink);
        over_replace = answer.contains_pointer() || answer.has_focus();
        if answer.clicked() {
            actions.push(save(true, &naming.text));
            done = true;
        }
        if response.has_focus() {
            response.clone().show_tooltip_text(label);
        }
    }
    if response.lost_focus() && !done {
        if ui.input(|i| i.key_pressed(Key::Enter)) {
            // The app asks when the name is in use; the field stays for the answer.
            if naming.text.trim().is_empty() || naming.taken.is_some() {
                naming.focused = false;
            } else {
                actions.push(save(false, &naming.text));
                done = true;
            }
        } else if ui.input(|i| i.key_pressed(Key::Escape)) || !over_replace {
            done = true;
        }
    }
    ui.ctx().data_mut(|d| {
        if done {
            d.remove::<Naming>(id);
        } else {
            d.insert_temp(id, naming);
        }
    });
}

/// Suhina's own strokes for the three: a tray with an arrow into it, a turning arrow, a plus.
fn icon(painter: &egui::Painter, center: Pos2, kind: Kind, ink: Color32) {
    let stroke = egui::Stroke::new(1.2, ink);
    let line = |from: (f32, f32), to: (f32, f32)| {
        painter.line_segment([center + Vec2::new(from.0, from.1), center + Vec2::new(to.0, to.1)], stroke);
    };
    match kind {
        Kind::Save => {
            for (from, to) in [
                ((-4.5, 1.0), (-4.5, 4.0)),
                ((-4.5, 4.0), (4.5, 4.0)),
                ((4.5, 4.0), (4.5, 1.0)),
                ((0.0, -4.5), (0.0, 1.5)),
                ((-2.5, -1.0), (0.0, 1.5)),
                ((2.5, -1.0), (0.0, 1.5)),
            ] {
                line(from, to);
            }
        }
        Kind::Update => {
            let arc: Vec<Pos2> = (0..=12)
                .map(|step| {
                    let angle = std::f32::consts::TAU * (0.05 + 0.75 * step as f32 / 12.0);
                    center + Vec2::new(angle.cos(), angle.sin()) * 4.0
                })
                .collect();
            painter.add(egui::Shape::line(arc, stroke));
            line((1.2, -3.8), (4.2, -3.8));
            line((4.2, -3.8), (4.2, -0.8));
        }
        Kind::New => {
            line((-4.0, 0.0), (4.0, 0.0));
            line((0.0, -4.0), (0.0, 4.0));
        }
    }
}
