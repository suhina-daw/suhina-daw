// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The strip at the bottom of the browser while a preset is selected (`docs/spec/browser.md` ›
//! Preview): what the preset says about itself, and for one of the person's own the fields to
//! change it in. A text is saved as its field is left, with `device.setPresetDetails`.

use egui::{Align2, Id, Key, Pos2, Rect, Sense, Ui, Vec2};
use serde_json::{Value, json};
use suhina_device_registry::{MAX_PRESET_DESCRIPTION, MAX_PRESET_NAME, MAX_PRESET_TAG, MAX_PRESET_TAGS, PresetDetails};
use suhina_library::Item;
use suhina_session::Projects;

use super::browser_view::{BrowserOut, PREVIEW, inks, run_reply};
use crate::browser::BrowserState;
use crate::interaction::drop::BrowserItem;
use crate::kit::theme::{self, PAD};
use crate::kit::widgets;

/// The height of the name's line and of each field.
const LINE: f32 = 22.0;
/// The strip's height while its fields are open.
const OPEN: f32 = LINE * 5.0 + 10.0;
/// The room the fields' names take.
const NAMES: f32 = 72.0;
const BUTTON: Vec2 = Vec2::new(44.0, 18.0);
/// How many edits can be taken back.
const MAX_UNDO: usize = 50;

/// The fields in their order: the command's parameter, the name shown, and the most characters.
const FIELDS: [(&str, &str, usize); 4] = [
    ("author", "Author", MAX_PRESET_NAME),
    ("artist", "Artist name", MAX_PRESET_NAME),
    ("description", "Description", MAX_PRESET_DESCRIPTION),
    ("tags", "Tags", (MAX_PRESET_TAG + 2) * MAX_PRESET_TAGS),
];

/// One text being edited.
#[derive(Debug, Clone, Default)]
pub(super) struct Draft {
    text: String,
    /// The text as the preset has it.
    saved: String,
    /// A text that was refused, so it is not sent again until it changes.
    refused: Option<String>,
}

impl Draft {
    fn new(saved: String) -> Self {
        Self { text: saved.clone(), saved, refused: None }
    }

    /// Takes in what the preset has now, keeping a text the person has changed.
    fn follow(&mut self, now: String) {
        if self.saved != now {
            if self.text == self.saved {
                self.text.clone_from(&now);
            }
            self.saved = now;
        }
    }

    /// A text that was refused and is not yet corrected.
    fn is_refused(&self) -> bool {
        self.text != self.saved && self.refused.as_ref() == Some(&self.text)
    }

    fn waits(&self) -> bool {
        self.text != self.saved && self.refused.as_ref() != Some(&self.text)
    }
}

/// The preset whose fields are open.
#[derive(Debug, Clone)]
pub(super) struct Edit {
    key: String,
    drafts: [Draft; 4],
    /// Something was saved since the fields opened, so a search may list other presets now.
    changed: bool,
}

/// One edit to take back: the preset, and its texts before it.
#[derive(Debug, Clone)]
pub(super) struct Undo {
    key: String,
    before: Value,
}

fn texts(details: &PresetDetails) -> [String; 4] {
    [details.author.clone(), details.artist.clone(), details.description.clone(), details.tags.join(", ")]
}

/// The strip's height: more while the selected preset's fields are open.
pub(super) fn height(state: &BrowserState) -> f32 {
    let open = matches!((state.selected.as_slice(), &state.preset_edit), ([one], Some(edit)) if one.key == edit.key);
    if open { OPEN } else { PREVIEW }
}

/// What a preset says about itself: a stock preset, or a preset file of Suhina's own format.
/// `None` for anything else, a plug-in's preset among it.
fn details_of(projects: &mut Projects, item: &BrowserItem) -> Option<PresetDetails> {
    match item.item()? {
        Item::Stock(key) => suhina_device_registry::stock_preset(&key).map(|stock| stock.details.clone()),
        Item::File(path) if path.to_string_lossy().ends_with(".preset.suhina") => {
            Some(projects.preset_details(&path).clone())
        }
        _ => None,
    }
}

/// Draws the strip when a preset is selected; `false`, and nothing drawn, for anything else.
pub(super) fn show(
    ui: &mut Ui,
    area: Rect,
    state: &mut BrowserState,
    projects: &mut Projects,
    out: &mut BrowserOut,
) -> bool {
    let one = match state.selected.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    };
    // Another item was selected with a text still in its field: it is saved, not lost.
    if state.preset_edit.as_ref().is_some_and(|edit| one.as_ref().is_none_or(|one| one.key != edit.key)) {
        save_waiting(state, projects, out, None);
        close(state);
    }
    let Some(one) = one else { return false };
    let Some(details) = details_of(projects, &one) else { return false };
    let own = state.user_preset(&one).is_some();
    if !own {
        close(state);
    }
    let inside = area.shrink2(Vec2::new(PAD, 4.0));
    if state.preset_edit.is_some() {
        show_fields(ui, inside, &one, &details, state, projects, out);
    } else {
        show_texts(ui, inside, &one, &details, own, state);
    }
    true
}

/// The preset's name and who made it, its description, and its tags. A text cut by the panel's
/// width is read whole by pointing at it.
fn show_texts(
    ui: &mut Ui,
    inside: Rect,
    one: &BrowserItem,
    details: &PresetDetails,
    own: bool,
    state: &mut BrowserState,
) {
    let tier = inks();
    let painter = ui.painter_at(inside);
    let line = inside.height() / 3.0;
    let mut right = inside.right();
    if own {
        let button = Rect::from_min_size(Pos2::new(right - BUTTON.x, inside.top()), BUTTON);
        if widgets::button(ui, ui.painter(), button, "Edit", "Edit preset details") {
            // A text that was refused before is still there to be corrected.
            let kept = state.preset_refused.iter().position(|edit| edit.key == one.key);
            state.preset_edit = Some(match kept {
                Some(index) => state.preset_refused.remove(index),
                None => Edit { key: one.key.clone(), drafts: texts(details).map(Draft::new), changed: false },
            });
            ui.ctx().request_repaint();
        }
        right = button.left() - PAD;
    }
    let font = theme::ui_font(theme::TEXT_SMALL);
    let maker = if details.maker().is_empty() { String::new() } else { format!("by {}", details.maker()) };
    // The name keeps at least half the line beside a long maker's name.
    let maker_width = widgets::text_width(ui, &maker, font.clone()).min((right - inside.left()) * 0.5);
    let show = |index: f32, left: f32, right: f32, label: &str, text: &str, ink: egui::Color32, align: Align2| {
        if text.is_empty() {
            return;
        }
        let top = inside.top() + index * line;
        let rect = Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, top + line));
        widgets::text_in(&painter, rect, align, text, font.clone(), ink);
        let response = ui.interact(rect, Id::unique(("browser-preset", label)), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{label}: {text}")));
        if widgets::text_width(ui, text, font.clone()) > rect.width() {
            response.on_hover_text(text);
        }
    };
    let split = right - maker_width;
    show(0.0, inside.left(), split - PAD, "Preset", &one.name, tier.primary, Align2::LEFT_CENTER);
    show(0.0, split, right, "Made", &maker, tier.secondary, Align2::RIGHT_CENTER);
    let (description, ink) = if details.description.is_empty() {
        ("No description", tier.hint)
    } else {
        (details.description.as_str(), tier.secondary)
    };
    show(1.0, inside.left(), right, "Description", description, ink, Align2::LEFT_CENTER);
    show(2.0, inside.left(), right, "Preset tags", &details.tags.join(", "), tier.hint, Align2::LEFT_CENTER);
}

/// The preset's name with **Undo** and **Done**, and a field for each text.
fn show_fields(
    ui: &mut Ui,
    inside: Rect,
    one: &BrowserItem,
    details: &PresetDetails,
    state: &mut BrowserState,
    projects: &mut Projects,
    out: &mut BrowserOut,
) {
    let Some(edit) = state.preset_edit.as_mut() else { return };
    for (draft, now) in edit.drafts.iter_mut().zip(texts(details)) {
        draft.follow(now);
    }
    let mut focused = None;
    let top = |index: usize| inside.top() + LINE * index as f32;
    for (index, ((param, label, limit), draft)) in FIELDS.iter().zip(edit.drafts.iter_mut()).enumerate() {
        let row = Rect::from_min_size(Pos2::new(inside.left(), top(index + 1)), Vec2::new(inside.width(), LINE));
        let hint = if *param == "tags" { "warm, bass" } else { "" };
        if field_row(ui, row, Id::unique(("preset-field", *param)), label, hint, *limit, draft) {
            focused = Some(index);
        }
    }
    save_waiting(state, projects, out, focused);

    let done = Rect::from_min_size(Pos2::new(inside.right() - BUTTON.x, inside.top()), BUTTON);
    let undo = done.translate(Vec2::new(-BUTTON.x - 4.0, 0.0));
    // The last edit of this preset, whatever was edited after it.
    let last = state.preset_undo.iter().rposition(|undo| undo.key == one.key);
    let name = Rect::from_min_max(inside.min, Pos2::new(undo.left() - PAD, inside.top() + BUTTON.y));
    let font = theme::ui_font(theme::TEXT_SMALL);
    widgets::text_in(ui.painter(), name, Align2::LEFT_CENTER, &one.name, font, inks().primary);
    if let Some(index) = last
        && widgets::button(ui, ui.painter(), undo, "Undo", "Undo preset details")
        && let Some(mut params) = state.preset_undo.get(index).map(|undo| undo.before.clone())
    {
        params["preset"] = json!(one.key);
        if run_reply(projects, "device.setPresetDetails", params, out).is_some()
            && let Some(edit) = state.preset_edit.as_mut()
        {
            state.preset_undo.remove(index);
            edit.changed = true;
            // A text that was refused goes too; the fields take in what the preset has now.
            for draft in &mut edit.drafts {
                *draft = Draft::new(draft.saved.clone());
            }
        }
        ui.ctx().request_repaint();
    }
    if widgets::button(ui, ui.painter(), done, "Done", "Close preset details") {
        // A refused text is tried again, so the reason is said again, and holds the fields open.
        if let Some(edit) = state.preset_edit.as_mut() {
            edit.drafts.iter_mut().for_each(|draft| draft.refused = None);
        }
        save_waiting(state, projects, out, None);
        if state.preset_edit.as_ref().is_some_and(|edit| !edit.drafts.iter().any(Draft::is_refused)) {
            close(state);
        }
        ui.ctx().request_repaint();
    }
}

/// Closes the fields. A refused text is kept for the next time they open on the same preset. What a
/// search lists is found again now, not at each edit, which could take the preset out of the list
/// and close its fields while the person is still writing.
fn close(state: &mut BrowserState) {
    let Some(edit) = state.preset_edit.take() else { return };
    if edit.changed {
        state.refresh();
    }
    if edit.drafts.iter().any(Draft::is_refused) {
        state.preset_refused.push(Edit { changed: false, ..edit });
    }
}

/// Forgets the edits of the preset `key`, which was deleted: another of its name is another preset.
pub(super) fn forget(state: &mut BrowserState, key: &str) {
    state.preset_undo.retain(|undo| undo.key != key);
    state.preset_refused.retain(|edit| edit.key != key);
    if state.preset_edit.as_ref().is_some_and(|edit| edit.key == key) {
        state.preset_edit = None;
    }
}

/// One text's row: its name and its field. Escape puts back the text the preset has. Returns
/// whether the person is in the field, so its text is not to be saved yet.
pub(super) fn field_row(
    ui: &mut Ui,
    row: Rect,
    id: Id,
    label: &str,
    hint: &str,
    limit: usize,
    draft: &mut Draft,
) -> bool {
    let tier = inks();
    let font = theme::ui_font(theme::TEXT_SMALL);
    let (name, field) = row.split_left_right_at_x(row.left() + NAMES);
    widgets::text_in(ui.painter(), name, Align2::LEFT_CENTER, label, font.clone(), tier.secondary);
    let edit = egui::TextEdit::singleline(&mut draft.text)
        .id(id)
        .char_limit(limit)
        .hint_text(egui::RichText::new(hint).color(tier.hint))
        .font(font)
        .desired_width(field.width());
    let response = widgets::text_input_at(ui, field, edit);
    let shown = format!("Preset {}", label.to_lowercase());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &shown));
    if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
        draft.text.clone_from(&draft.saved);
    }
    response.has_focus()
}

/// Saves each text the person has changed and left; `focused` is the field they are in. One edit
/// to take back for each.
fn save_waiting(state: &mut BrowserState, projects: &mut Projects, out: &mut BrowserOut, focused: Option<usize>) {
    let Some(edit) = state.preset_edit.as_mut() else { return };
    for (index, ((param, _, _), draft)) in FIELDS.iter().zip(edit.drafts.iter_mut()).enumerate() {
        if focused == Some(index) || !draft.waits() {
            continue;
        }
        let value = if *param == "tags" {
            json!(draft.text.split(',').map(str::trim).filter(|tag| !tag.is_empty()).collect::<Vec<_>>())
        } else {
            json!(draft.text)
        };
        let mut params = json!({ "preset": edit.key });
        params[*param] = value;
        let Some(reply) = run_reply(projects, "device.setPresetDetails", params, out) else {
            // It stays in the field, to be made shorter.
            draft.refused = Some(draft.text.clone());
            continue;
        };
        // As it was saved: the spaces at the ends and what does not show are gone.
        let saved = match &reply[*param] {
            Value::Array(tags) => tags.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            text => text.as_str().unwrap_or_default().to_owned(),
        };
        let changed = reply[*param] != reply["before"][*param];
        *draft = Draft::new(saved);
        if changed {
            edit.changed = true;
            if state.preset_undo.len() >= MAX_UNDO {
                state.preset_undo.remove(0);
            }
            state.preset_undo.push(Undo { key: edit.key.clone(), before: reply["before"].clone() });
        }
    }
}
