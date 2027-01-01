// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The preset view (docs/spec/presets.md › The preset view): the browser's Presets place, beside
//! the project or in a window of its own. Here are its bar over the list, the collections among
//! its rows, and what the strip under the list shows of a collection or of several presets. What a
//! preset says is changed by commands (`preset.*`, `collection.*`); trying one and the system's
//! file dialogs are the window's, asked for through [`PresetAsk`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use egui::{Align2, Color32, Id, Key, Pos2, Rect, Ui, Vec2};
use serde_json::{Value, json};
use suhina_session::{Category, ExportFault, ListedCollection, Projects};

use super::browser_view::{BrowserOut, inks, run, run_reply};
use super::{BrowserState, Row, child_node, heading};
use crate::interaction::drop::{BrowserItem, ItemKind};
use crate::interaction::status::Status;
use crate::kit::element::{BUTTON, Checked};
use crate::kit::theme::{self, PAD};
use crate::kit::widgets;

/// The node of the heading the collections are under.
pub(crate) const COLLECTIONS: &str = "group:collections";
/// The node of the heading for presets from elsewhere.
const IMPORTED: &str = "group:imported-presets";
/// What a collection's key starts with; its file's path follows.
const COLLECTION_KEY: &str = "collection:";

/// How tall the bar over the list is, and a line of the forms under it.
pub(super) const BAR: f32 = 20.0;
const LINE: f32 = 19.0;
const GAP: f32 = 3.0;
const LABEL: f32 = 72.0;
/// The most faults of an export shown at once; the rest are scrolled to.
const FAULTS: usize = 4;
/// The most lines of tags shown at once.
const TAG_LINES: usize = 3;

/// What the view needs to know of the project it is beside.
#[derive(Debug, Clone, Default)]
pub struct PresetTools {
    /// The view is in a window of its own.
    pub window: bool,
    /// The track a preset would be tried on, by name; `None` where the selected preset cannot be
    /// tried or would change nothing.
    pub track: Option<String>,
    /// Number of devices in the temporary chain. Zero when no trial is active.
    pub trying: usize,
}

/// What the view asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresetAsk {
    /// Move the view into a window of its own, or back.
    Window,
    /// Try the selected preset.
    Try,
    /// Pick another effect or effect preset to append to the trial.
    AddEffect,
    /// The + beside an effect preset adds it without first browsing over the last sound.
    Append(suhina_library::Item),
    /// Restore the track's original sound.
    Discard,
    /// Put the whole trial chain on the track.
    Keep,
    /// Take back the last change to the details of the preset with this key.
    UndoDetails(String),
    /// Ask where to write a preset or a collection.
    Export(ExportSource),
}

/// Keep the collection a preset was chosen in, even after the selection has moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSource {
    pub path: PathBuf,
    pub from_collection: Option<PathBuf>,
}

impl ExportSource {
    fn collection(path: PathBuf) -> Self {
        Self { path, from_collection: None }
    }

    pub(crate) fn faults(&self, projects: &Projects) -> Result<Vec<ExportFault>, suhina_session::CommandError> {
        projects.export_faults(&self.path, self.from_collection.as_deref())
    }
}

/// What the view keeps of the collections between frames.
#[derive(Debug, Default)]
pub(crate) struct PresetRows {
    pub(crate) collections: Vec<ListedCollection>,
    /// The nodes of the presets that are not where their collection says.
    missing: std::collections::HashSet<String>,
    /// The collection under the pointer while presets are dragged.
    pub(crate) drop: Option<PathBuf>,
    /// Presets are carried that this list did not start the drag of: the window's list is drawn
    /// while the browser holds the drag.
    pub(crate) carried: bool,
    /// Why the last export asked for was not made: of what, and each fault.
    pub(crate) faults: Option<(ExportSource, Vec<ExportFault>)>,
    /// The text being typed in one of the forms, saved when another row takes the form away.
    draft: Option<Draft>,
    /// The presets' revision the list was made at.
    pub(crate) listed_at: u64,
    /// How many lines the tags of the selected presets took when they were last drawn.
    tag_lines: usize,
}

/// A text of a form that is not saved yet.
#[derive(Debug, Clone)]
struct Draft {
    /// The field's draft in the window's memory.
    id: Id,
    /// The form it is in, which goes when the selection changes.
    form: Id,
    text: String,
    /// The change it makes, and its parameters without the text.
    change: Change,
}

/// What a form's field changes.
#[derive(Debug, Clone)]
enum Change {
    /// This detail of the collection at the path.
    Collection(String, &'static str),
    /// The artist of these presets.
    Artist(Vec<String>),
    /// A tag these presets get.
    Tag(Vec<String>),
}

impl Change {
    fn run(&self, text: &str, projects: &mut Projects, out: &mut BrowserOut) -> Option<Value> {
        let (command, params) = match self {
            Self::Collection(key, detail) => ("collection.edit", json!({ "collection": key, *detail: text })),
            Self::Artist(keys) => ("preset.editMany", json!({ "presets": keys, "artist": text })),
            Self::Tag(keys) => ("preset.editMany", json!({ "presets": keys, "addTags": [text] })),
        };
        let reply = run_reply(projects, command, params, out)?;
        said(projects, out);
        Some(reply)
    }
}

impl PresetRows {
    pub(super) fn is_missing(&self, node: &str) -> bool {
        self.missing.contains(node)
    }
}

/// Whether the browser shows the preset view.
pub(crate) fn shown(state: &BrowserState) -> bool {
    state.category == Category::Presets && state.place.is_none()
}

/// The item of a collection's row.
fn collection_item(listed: &ListedCollection) -> BrowserItem {
    let name = match &listed.collection {
        Ok(collection) => collection.name.clone(),
        Err(_) => listed.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    BrowserItem {
        key: format!("{COLLECTION_KEY}{}", listed.path.display()),
        name,
        kind: ItemKind::Collection,
        plugin: false,
    }
}

/// The collection file an item is.
pub(crate) fn collection_path(item: &BrowserItem) -> Option<PathBuf> {
    (item.kind == ItemKind::Collection).then(|| item.key.strip_prefix(COLLECTION_KEY).map(PathBuf::from)).flatten()
}

/// The collection a row is listed in.
fn collection_of(node: &str) -> Option<PathBuf> {
    let mut parts = node.split('\u{1}');
    if parts.next()? != COLLECTIONS {
        return None;
    }
    parts.next()?.strip_prefix(COLLECTION_KEY).map(PathBuf::from)
}

/// Keep names from the files intact. Reserve even a literal "Set 2" before numbering copies.
fn collection_items(listed: &[ListedCollection]) -> Vec<BrowserItem> {
    let mut items: Vec<_> = listed.iter().map(collection_item).collect();
    let mut names: HashSet<_> = items.iter().map(|item| item.name.to_lowercase()).collect();
    let mut counts = HashMap::new();
    for item in &mut items {
        let count = counts.entry(item.name.to_lowercase()).or_insert(0);
        *count += 1;
        if *count > 1 {
            loop {
                let name = format!("{} {count}", item.name);
                if names.insert(name.to_lowercase()) {
                    item.name = name;
                    break;
                }
                *count += 1;
            }
        }
    }
    items
}

fn plain(item: BrowserItem, depth: usize, opens: bool, open: bool, node: String) -> Row {
    Row { item, depth, opens, open, context: None, columns: None, node: Some(node) }
}

impl BrowserState {
    /// Adds the rows of the collections: a heading, each collection and, under an open one, its
    /// devices and presets. Keep the collection's order within each device.
    pub(super) fn collection_rows(&mut self, projects: &Projects, rows: &mut Vec<Row>) {
        self.presets.collections = projects.collections();
        self.presets.missing.clear();
        if self.presets.collections.is_empty() {
            return;
        }
        let open = self.open.contains(COLLECTIONS);
        rows.push(plain(heading(COLLECTIONS, "Collections"), 0, true, open, COLLECTIONS.into()));
        if !open {
            return;
        }
        let Some(base) = self.library.clone() else { return };
        let items = collection_items(&self.presets.collections);
        for (listed, item) in self.presets.collections.iter().zip(items) {
            let node = child_node(COLLECTIONS, &item.key);
            let presets = listed.collection.as_ref().map(|collection| &*collection.presets).unwrap_or_default();
            let open = self.open.contains(&node);
            rows.push(plain(item, 1, !presets.is_empty(), open, node.clone()));
            if !open {
                continue;
            }
            // The same device order as My presets. Keep even a missing or unknown device visible.
            let mut groups = BTreeMap::new();
            for preset in presets {
                let id = preset.device.as_str();
                let order = if id == "drum-kit" {
                    0
                } else {
                    suhina_device_registry::DEVICES
                        .iter()
                        .position(|info| info.id == id)
                        .map_or(usize::MAX, |index| index + 1)
                };
                groups.entry((order, id)).or_insert_with(Vec::new).push(preset);
            }
            for ((_, id), entries) in groups {
                let title = match id {
                    "drum-kit" => "Drum Kit",
                    "" => "Unknown device",
                    _ => suhina_device_registry::info(id).map_or(id, |info| &info.name),
                };
                let group = child_node(&node, id);
                let expanded = self.open.contains(&group);
                rows.push(plain(heading(&group, title), 2, true, expanded, group.clone()));
                for preset in entries.into_iter().filter(|_| expanded) {
                    let Some(path) = preset.path(&base) else { continue };
                    let there = path.is_file();
                    let key = path.display().to_string();
                    let child = child_node(&group, &key);
                    if !there {
                        self.presets.missing.insert(child.clone());
                    }
                    let item = BrowserItem { key, name: preset.name.clone(), kind: ItemKind::Preset, plugin: false };
                    rows.push(plain(item, 3, false, false, child));
                }
            }
        }
    }

    /// A preset may occur in multiple collections and in My presets at the same time.
    fn preset_collection(&self, item: &BrowserItem) -> Option<PathBuf> {
        let node = self.anchor.as_deref()?;
        if node.rsplit('\u{1}').next()? != item.key {
            return None;
        }
        collection_of(node)
    }

    pub(super) fn collection_author(&self, item: &BrowserItem) -> Option<&str> {
        let path = self.preset_collection(item)?;
        let listed = self.presets.collections.iter().find(|listed| listed.path == path)?;
        let author = &listed.collection.as_ref().ok()?.author;
        (!author.is_empty()).then_some(author)
    }

    /// Adds the rows of the presets that came as single files from elsewhere.
    pub(super) fn imported_rows(&self, rows: &mut Vec<Row>) {
        let single = self.library.as_deref().map(suhina_session::imported_presets).unwrap_or_default();
        if single.is_empty() {
            return;
        }
        let open = self.open.contains(IMPORTED);
        rows.push(plain(heading(IMPORTED, "Imported"), 0, true, open, IMPORTED.into()));
        for (path, name) in single.into_iter().filter(|_| open) {
            let item = BrowserItem { key: path.display().to_string(), name, kind: ItemKind::Preset, plugin: false };
            let node = child_node(IMPORTED, &item.key);
            rows.push(plain(item, 1, false, false, node));
        }
    }

    /// Selects the preset at `path` and opens what it is listed under, so it is seen.
    pub(crate) fn reveal_preset(&mut self, path: &Path, device: &str) {
        const MINE: &str = "group:my-presets";
        self.open.insert(MINE.into());
        self.open.insert(child_node(MINE, device));
        self.reveal = Some(path.display().to_string());
        self.rows_key = None;
    }

    /// Selects a preset that came as a single file from elsewhere.
    pub(crate) fn reveal_imported(&mut self, path: &Path) {
        self.open.insert(IMPORTED.into());
        self.reveal = Some(path.display().to_string());
        self.rows_key = None;
    }

    /// Follows the library's folder in a list the app does not set it for.
    pub(crate) fn set_library_if_new(&mut self, base: Option<&Path>) {
        if self.library.as_deref() != base {
            self.set_library(base.map(Path::to_path_buf));
        }
    }

    /// Selects a collection and opens the heading over it.
    pub(crate) fn reveal_collection(&mut self, path: &Path) {
        self.open.insert(COLLECTIONS.into());
        self.reveal = Some(format!("{COLLECTION_KEY}{}", path.display()));
        self.rows_key = None;
    }

    /// Selects what a reveal asked for once its row is listed, and scrolls to it.
    pub(super) fn show_revealed(&mut self, height: f32, row: f32) {
        let Some(key) = &self.reveal else { return };
        // The last of them: a preset is among the person's own after the collections it is in.
        let Some(index) = self.rows.iter().rposition(|row| row.item.key == *key) else { return };
        self.reveal = None;
        let Some((item, node)) = self.rows.get(index).map(|row| (row.item.clone(), row.node().to_owned())) else {
            return;
        };
        self.anchor = Some(node);
        self.select(vec![item]);
        let top = index as f32 * row;
        self.scroll = self.scroll.min(top).max(top + row - height);
    }

    /// The person's own presets among the selected items.
    pub(crate) fn own_selected(&self) -> Vec<BrowserItem> {
        self.selected.iter().filter(|item| self.user_preset(item).is_some()).cloned().collect()
    }
}

/// The one preset that is selected.
pub(crate) fn one_preset(state: &BrowserState) -> Option<&BrowserItem> {
    match state.selected.as_slice() {
        [one] if one.kind == ItemKind::Preset => Some(one),
        _ => None,
    }
}

/// The bar over the list: trying the selected preset at its left; a new collection and the window at
/// its right.
pub(super) fn bar(
    ui: &mut Ui,
    painter: &egui::Painter,
    area: Rect,
    state: &mut BrowserState,
    projects: &mut Projects,
    tools: &PresetTools,
    out: &mut BrowserOut,
) {
    let mut right = area.right() - PAD;
    let place = if tools.window { "Dock" } else { "Window" };
    let hint = if tools.window {
        "Put the presets back beside the project"
    } else {
        "Show the presets in a window of their own"
    };
    if chip(ui, painter, &mut right, area, place, hint, false) {
        out.presets.push(PresetAsk::Window);
    }
    let own = state.own_selected();
    let hint = match own.len() {
        0 => "New collection".to_owned(),
        1 => "New collection with the selected preset".to_owned(),
        n => format!("New collection with the {n} selected presets"),
    };
    if chip(ui, painter, &mut right, area, "+ Collection", &hint, false) {
        let presets: Vec<&str> = own.iter().map(|item| &*item.key).collect();
        let mut params = json!({ "name": free_name(&state.presets.collections) });
        if !presets.is_empty() {
            params["presets"] = json!(presets);
        }
        if let Some(made) = run_reply(projects, "collection.create", params, out) {
            said(projects, out);
            if let Some(path) = made["collection"].as_str() {
                state.reveal_collection(Path::new(path));
            }
        }
    }
    let left = area.left() + PAD;
    let room = right - left;
    if tools.trying > 0 {
        let words = format!("Trying {} · {}", tools.trying, tools.track.as_deref().unwrap_or_default());
        widgets::text_in(
            painter,
            Rect::from_min_max(Pos2::new(left, area.top()), Pos2::new(right, area.bottom())),
            Align2::LEFT_CENTER,
            &words,
            theme::ui_font(theme::TEXT_SMALL),
            inks().primary,
        );
    } else if let Some(track) = &tools.track
        && room > 40.0
    {
        let words = format!("Try on {track}");
        let width = (widgets::text_width(ui, &words, theme::ui_font(theme::TEXT_SMALL)) + PAD * 2.0).min(room);
        let mut at = left + width;
        let hint = format!("Try on {track}. Effects go after the last device");
        if chip_at(ui, painter, &mut at, area, (&words, &words), &hint, false, width) {
            out.presets.push(PresetAsk::Try);
        }
    }
}

/// Keep all three actions visible even in the docked browser.
pub(super) fn trial_bar(ui: &Ui, painter: &egui::Painter, area: Rect, out: &mut BrowserOut) {
    let mut right = area.right() - PAD;
    if chip(ui, painter, &mut right, area, "Keep", "Keep the whole chain on the track", true) {
        out.presets.push(PresetAsk::Keep);
    }
    if chip(ui, painter, &mut right, area, "Discard", "Discard the whole trial chain", false) {
        out.presets.push(PresetAsk::Discard);
    }
    let label = "+ Effect";
    let width =
        (widgets::text_width(ui, label, theme::ui_font(theme::TEXT_SMALL)) + PAD * 2.0).min(right - area.left() - PAD);
    let mut at = area.left() + PAD + width;
    if chip_at(
        ui,
        painter,
        &mut at,
        area,
        (label, "Add an effect to the trial chain"),
        "Try another effect or preset after the last one",
        false,
        width,
    ) {
        out.presets.push(PresetAsk::AddEffect);
    }
}

fn free_name(collections: &[ListedCollection]) -> String {
    let taken = |name: &str| {
        collections
            .iter()
            .any(|listed| listed.collection.as_ref().is_ok_and(|c| c.name.to_lowercase() == name.to_lowercase()))
    };
    std::iter::once("New collection".to_owned())
        .chain((2..=collections.len() + 2).map(|n| format!("New collection {n}")))
        .find(|name| !taken(name))
        .unwrap_or_default()
}

/// A word button whose right edge is at `right`, which moves to its left; whether it was clicked.
fn chip(ui: &Ui, painter: &egui::Painter, right: &mut f32, area: Rect, words: &str, hint: &str, lit: bool) -> bool {
    let width = widgets::text_width(ui, words, theme::ui_font(theme::TEXT_SMALL)) + PAD * 2.0;
    chip_at(ui, painter, right, area, (words, hint), hint, lit, width)
}

#[expect(clippy::too_many_arguments)] // one button's place, words and state
fn chip_at(
    ui: &Ui,
    painter: &egui::Painter,
    right: &mut f32,
    area: Rect,
    (words, label): (&str, &str),
    hint: &str,
    lit: bool,
    width: f32,
) -> bool {
    let rect = Rect::from_min_max(Pos2::new(*right - width, area.top() + 2.0), Pos2::new(*right, area.bottom() - 2.0));
    *right = rect.left() - 2.0;
    let response = widgets::button_area(ui, rect, Id::unique(("preset-view", words)), label).on_hover_text(hint);
    let toggle = widgets::lit_toggle_words(ui, &response, BUTTON.builder(), &[Checked], lit, "chip");
    let (fill, ink) = toggle.colors();
    widgets::toggle_surface(painter, rect, &toggle.el, &response, fill, toggle.toggle.image(toggle.lit), 0.0);
    widgets::text_in(
        painter,
        rect.shrink2(Vec2::new(3.0, 0.0)),
        Align2::CENTER_CENTER,
        words,
        theme::ui_font(theme::TEXT_SMALL),
        ink,
    );
    response.clicked()
}

/// Says in the status line what the last change to the presets did.
fn said(projects: &Projects, out: &mut BrowserOut) {
    if let (Some(label), _) = projects.preset_steps() {
        out.status = Some(Status::Done(label.to_owned()));
    }
}

/// What the strip under the list shows of the selection, when it is a form of this view's.
enum Subject {
    Collection(ListedCollection),
    Several(Vec<BrowserItem>),
}

fn subject(state: &BrowserState) -> Option<Subject> {
    match state.selected.as_slice() {
        [one] => {
            let path = collection_path(one)?;
            state.presets.collections.iter().find(|listed| listed.path == path).cloned().map(Subject::Collection)
        }
        [] => None,
        several => {
            let own = state.own_selected();
            (own.len() > 1 && own.len() == several.len()).then_some(Subject::Several(own))
        }
    }
}

/// The faults to show under the selected preset or collection.
fn faults(state: &BrowserState) -> &[ExportFault] {
    let Some((of, faults)) = &state.presets.faults else { return &[] };
    let [one] = state.selected.as_slice() else { return &[] };
    let path = collection_path(one).or_else(|| one.path());
    if path.as_ref() != Some(&of.path)
        || (one.kind == ItemKind::Preset && state.preset_collection(one) != of.from_collection)
    {
        return &[];
    }
    faults
}

fn faults_height(state: &BrowserState) -> f32 {
    match faults(state).len() {
        0 => 0.0,
        n => n.min(FAULTS) as f32 * LINE + GAP,
    }
}

/// How tall the strip is for the selection, when it is not the browser's own height.
pub(super) fn strip_height(state: &BrowserState, plain: f32) -> f32 {
    let lines = |n: f32| n * (LINE + GAP) + GAP * 2.0;
    faults_height(state)
        + match subject(state) {
            Some(Subject::Collection(_)) => lines(5.0),
            Some(Subject::Several(_)) => lines(2.0 + state.presets.tag_lines.clamp(1, TAG_LINES) as f32),
            // Nothing selected, nothing shown.
            None if one_preset(state).is_none() => 0.0,
            None => plain,
        }
}

/// Draws the strip for a collection or several presets, and the faults of an export under any
/// selection. The room left for the browser's own strip, when the selection is not this view's.
pub(super) fn strip(
    ui: &mut Ui,
    area: Rect,
    state: &mut BrowserState,
    projects: &mut Projects,
    out: &mut BrowserOut,
) -> Option<Rect> {
    save_left(ui, state, projects, out);
    let below = faults_height(state);
    let (form, wrong) = area.split_top_bottom_at_y(area.bottom() - below);
    if below > 0.0 {
        fault_lines(ui, wrong, state);
    }
    match subject(state) {
        Some(Subject::Collection(listed)) => collection_form(ui, form, state, projects, &listed, out),
        Some(Subject::Several(presets)) => several_form(ui, form, state, projects, &presets, out),
        None => return Some(form),
    }
    None
}

/// The form the selection has.
fn form_id(subject: &Subject) -> Id {
    match subject {
        Subject::Collection(listed) => Id::unique(("collection-form", listed.path.display().to_string())),
        Subject::Several(presets) => {
            Id::unique(("several-presets", presets.iter().map(|item| &*item.key).collect::<Vec<_>>()))
        }
    }
}

/// Saves a text left in a form when another selection, or another place of the browser, took the
/// form away before the field could see the click.
pub(super) fn save_left(ui: &Ui, state: &mut BrowserState, projects: &mut Projects, out: &mut BrowserOut) {
    let form = if shown(state) { subject(state).as_ref().map(form_id) } else { None };
    if let Some(draft) = state.presets.draft.take_if(|draft| Some(draft.form) != form) {
        ui.data_mut(|d| d.remove::<String>(draft.id));
        let _ = draft.change.run(&draft.text, projects, out);
    }
}

fn line_at(area: Rect, index: usize) -> Rect {
    Rect::from_min_size(
        Pos2::new(area.left() + PAD, area.top() + GAP * 1.5 + index as f32 * (LINE + GAP)),
        Vec2::new(area.width() - PAD * 2.0, LINE),
    )
}

/// A caption and a text field, saved when it is left or Enter is pressed: the new text, once it
/// changed. Escape leaves it as it was. What is typed is kept in `waiting` until then.
fn field(
    ui: &mut Ui,
    line: Rect,
    (form, id): (Id, Id),
    (caption, value, hint): (&str, &str, &str),
    waiting: &mut Option<Draft>,
    change: Change,
) -> Option<String> {
    let label = Rect::from_min_size(line.min, Vec2::new(LABEL, line.height()));
    widgets::text_in(
        ui.painter(),
        label,
        Align2::LEFT_CENTER,
        caption,
        theme::ui_font(theme::TEXT_SMALL),
        inks().secondary,
    );
    let at = line.with_min_x(label.right());
    let mut draft: String = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| value.to_owned());
    let edit = egui::TextEdit::singleline(&mut draft)
        .id(id.with("field"))
        .hint_text(hint)
        .font(theme::ui_font(theme::TEXT_SMALL));
    let response = widgets::text_input_at(ui, at, edit);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, caption));
    if response.has_focus() {
        let text = draft.trim().to_owned();
        *waiting = (text != value).then_some(Draft { id, form, text, change });
        ui.data_mut(|d| d.insert_temp(id, draft));
        return None;
    }
    if response.lost_focus() {
        waiting.take_if(|waiting| waiting.id == id);
        ui.data_mut(|d| d.remove::<String>(id));
        let kept = !ui.input(|i| i.key_pressed(Key::Escape));
        return (kept && draft.trim() != value).then(|| draft.trim().to_owned());
    }
    None
}

fn collection_form(
    ui: &mut Ui,
    area: Rect,
    state: &mut BrowserState,
    projects: &mut Projects,
    listed: &ListedCollection,
    out: &mut BrowserOut,
) {
    let tier = inks();
    let painter = ui.painter_at(area);
    let small = theme::ui_font(theme::TEXT_SMALL);
    let collection = match &listed.collection {
        Ok(collection) => collection,
        Err(error) => {
            let text = format!("This collection cannot be read: {error}");
            widgets::text_in(&painter, line_at(area, 0), Align2::LEFT_CENTER, &text, small, tier.hint);
            return;
        }
    };
    let key = listed.path.display().to_string();
    let id = form_id(&Subject::Collection(listed.clone()));
    let fields = [
        ("Name", "name", &collection.name, "Name"),
        ("Author", "author", &collection.author, "For presets without an author"),
        ("Artist", "artist", &collection.artist, "Artist name"),
        ("Description", "description", &collection.description, "What it is for"),
    ];
    for (index, (caption, param, value, hint)) in fields.into_iter().enumerate() {
        let line = line_at(area, index);
        if listed.imported {
            let label = Rect::from_min_size(line.min, Vec2::new(LABEL, line.height()));
            widgets::text_in(&painter, label, Align2::LEFT_CENTER, caption, small.clone(), tier.secondary);
            let text = line.with_min_x(label.right());
            widgets::text_in(&painter, text, Align2::LEFT_CENTER, value, small.clone(), tier.value);
            continue;
        }
        let change = Change::Collection(key.clone(), param);
        let texts = (caption, &**value, hint);
        let waiting = &mut state.presets.draft;
        if let Some(text) = field(ui, line, (id, id.with(param)), texts, waiting, change.clone()) {
            let reply = change.run(&text, projects, out);
            if let Some(path) = reply.as_ref().and_then(|reply| reply["collection"].as_str()) {
                // A new name is a new file: the row goes on being the selected one.
                state.reveal_collection(Path::new(path));
            }
        }
    }
    let line = line_at(area, 4);
    let missing = state
        .library
        .as_deref()
        .map_or(0, |base| collection.presets.iter().filter(|p| !p.path(base).is_some_and(|p| p.is_file())).count());
    let mut said_count = match collection.presets.len() {
        0 => "Drag presets here to add them".to_owned(),
        1 => "1 preset".to_owned(),
        n => format!("{n} presets"),
    };
    if missing > 0 {
        said_count.push_str(&format!(", {missing} missing"));
    }
    widgets::text_in(&painter, line, Align2::LEFT_CENTER, &said_count, small, tier.hint);
    let mut right = line.right();
    if chip(
        ui,
        &painter,
        &mut right,
        line.expand2(Vec2::new(0.0, 1.0)),
        "Export…",
        "Export the collection as one file",
        false,
    ) {
        out.presets.push(PresetAsk::Export(ExportSource::collection(listed.path.clone())));
    }
}

fn several_form(
    ui: &mut Ui,
    area: Rect,
    state: &mut BrowserState,
    projects: &mut Projects,
    presets: &[BrowserItem],
    out: &mut BrowserOut,
) {
    let tier = inks();
    let small = theme::ui_font(theme::TEXT_SMALL);
    let paths: Vec<PathBuf> = presets.iter().filter_map(BrowserItem::path).collect();
    let details: Vec<_> = paths.iter().map(|path| projects.preset_details(path).clone()).collect();
    let keys: Vec<String> = presets.iter().map(|item| item.key.clone()).collect();
    // The drafts belong to this selection as it is written now.
    let id = form_id(&Subject::Several(presets.to_vec()));
    let change = |projects: &mut Projects, out: &mut BrowserOut, change: Value| {
        let mut params = change;
        params["presets"] = json!(keys);
        if run(projects, "preset.editMany", params, out) {
            said(projects, out);
        }
    };

    let common = details.first().map(|first| first.artist.clone()).unwrap_or_default();
    let same = details.iter().all(|details| details.artist == common);
    let (value, hint) = if same { (&*common, "Who made them") } else { ("", "Several") };
    let caption = format!("{} presets", presets.len());
    let waiting = &mut state.presets.draft;
    let given = Change::Artist(keys.clone());
    let texts = ("Artist", value, hint);
    if let Some(artist) = field(ui, line_at(area, 0), (id, id.with("artist")), texts, waiting, given.clone())
        && (same || !artist.is_empty())
    {
        given.run(&artist, projects, out);
    }
    let given = Change::Tag(keys.clone());
    let texts = ("Add tag", "", "To all of them");
    if let Some(tag) = field(ui, line_at(area, 1), (id, id.with("tag")), texts, waiting, given.clone()) {
        given.run(&tag, projects, out);
    }

    // Every tag any of them has, the ones only some have dimmer.
    let line = line_at(area, 2);
    let room = line.with_max_y((area.bottom() - GAP).max(line.bottom()));
    let mut tags: Vec<(String, usize)> = Vec::new();
    for tag in details.iter().flat_map(|details| &details.tags) {
        match tags.iter_mut().find(|(other, _)| other.to_lowercase() == tag.to_lowercase()) {
            Some((_, count)) => *count += 1,
            None => tags.push((tag.clone(), 1)),
        }
    }
    if tags.is_empty() {
        state.presets.tag_lines = 1;
        widgets::text_in(&ui.painter_at(line), line, Align2::LEFT_CENTER, &caption, small.clone(), tier.hint);
        return;
    }
    // On as many lines as they need, scrolled past the ones that fit.
    let widths: Vec<f32> =
        tags.iter().map(|(tag, _)| widgets::text_width(ui, tag, small.clone()) + PAD + 14.0).collect();
    let (places, lines) = wrapped(&widths, line.width() - PAD);
    if std::mem::replace(&mut state.presets.tag_lines, lines) != lines {
        ui.ctx().request_repaint();
    }
    scrolled(ui, room, id.with("tags"), lines as f32 * (LINE + GAP) - GAP, |ui, top| {
        let painter = ui.painter().clone();
        for ((tag, count), (row, x, width)) in tags.into_iter().zip(places) {
            let everywhere = count >= details.len();
            let at = Pos2::new(line.left() + x, top + row as f32 * (LINE + GAP));
            let rect = Rect::from_min_size(at, Vec2::new(width, LINE));
            let (name, cross) = rect.split_left_right_at_x(rect.right() - 14.0);
            let label = if everywhere {
                format!("Tag {tag}, on all of them")
            } else {
                format!("Tag {tag}, on {count} of {}: give it to all", details.len())
            };
            let response = widgets::button_area(ui, name, id.with(("tag", &tag)), &label).on_hover_text(&label);
            let ink = match (everywhere, response.hovered()) {
                (true, _) => tier.value,
                (false, true) => tier.secondary,
                (false, false) => tier.hint.gamma_multiply(0.75),
            };
            widgets::text_in(&painter, name, Align2::LEFT_CENTER, &tag, small.clone(), ink);
            if response.clicked() && !everywhere {
                change(projects, out, json!({ "addTags": [tag] }));
            }
            let take = format!("Take tag {tag} off all of them");
            let remove = widgets::button_area(ui, cross, id.with(("untag", &tag)), &take).on_hover_text(&take);
            x_mark(&painter, cross.center(), if remove.hovered() { tier.primary } else { tier.hint });
            if remove.clicked() {
                change(projects, out, json!({ "removeTags": [tag] }));
            }
        }
    });
}

/// Where each of `widths` goes on lines `room` wide: its line and how far from the left, and the
/// width it has there. With them, how many lines there are.
fn wrapped(widths: &[f32], room: f32) -> (Vec<(usize, f32, f32)>, usize) {
    let (mut row, mut x) = (0, 0.0);
    let places = widths
        .iter()
        .map(|&width| {
            let width = width.min(room);
            if x > 0.0 && x + width > room {
                (row, x) = (row + 1, 0.0);
            }
            let place = (row, x, width);
            x += width + 4.0;
            place
        })
        .collect();
    (places, row + 1)
}

/// Draws `rows`, `content` points tall from the top they are given, in `area`, with a scroll bar
/// when they are taller than it.
fn scrolled(ui: &mut Ui, area: Rect, id: Id, content: f32, rows: impl FnOnce(&mut Ui, f32)) {
    let mut offset = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    if ui.rect_contains_pointer(area) {
        offset -= ui.input(|i| i.smooth_scroll_delta().y);
    }
    offset = offset.clamp(0.0, (content - area.height()).max(0.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt(id));
    child.shrink_clip_rect(area);
    rows(&mut child, area.top() - offset);
    crate::kit::scroll::vertical_bar(ui, area, id.with("bar"), content, &mut offset);
    ui.data_mut(|d| d.insert_temp(id, offset));
}

fn x_mark(painter: &egui::Painter, center: Pos2, ink: Color32) {
    let stroke = egui::Stroke::new(1.1, ink);
    painter.line_segment([center + Vec2::new(-2.5, -2.5), center + Vec2::new(2.5, 2.5)], stroke);
    painter.line_segment([center + Vec2::new(-2.5, 2.5), center + Vec2::new(2.5, -2.5)], stroke);
}

/// A fault's field as the view names it.
fn field_name(field: &str) -> &str {
    match field {
        "name" => "Name",
        "author" => "Author",
        "artist" => "Artist",
        "description" => "Description",
        "tags" => "Tags",
        "params" => "Values",
        "presets" => "Presets",
        _ => "File",
    }
}

/// Each fault that kept the selected preset or collection from being exported, by its field; a
/// click on one of a collection's selects its preset.
fn fault_lines(ui: &mut Ui, area: Rect, state: &mut BrowserState) {
    let ink = crate::kit::element::LABEL.attribute("kind", "error").look().color();
    let small = theme::ui_font(theme::TEXT_SMALL);
    let of_collection = state.selected.first().is_some_and(|item| item.kind == ItemKind::Collection);
    let faults = faults(state).to_vec();
    let mut chosen = None;
    let id = Id::unique(("preset-faults", state.selected.first().map(|item| &*item.key)));
    let shown = area.with_max_y(area.bottom() - GAP);
    scrolled(ui, shown, id, faults.len() as f32 * LINE, |ui, top| {
        for (index, fault) in faults.iter().enumerate() {
            let line = Rect::from_min_size(
                Pos2::new(area.left() + PAD, top + index as f32 * LINE),
                Vec2::new(area.width() - PAD * 2.0, LINE),
            );
            let field = field_name(fault.field);
            let text = if of_collection && fault.preset.is_some() {
                format!("{}: {field}: {}", fault.name, fault.reason)
            } else {
                format!("{field}: {}", fault.reason)
            };
            let response = widgets::button_area(ui, line, id.with(index), format!("Cannot export: {text}"));
            widgets::text_in(ui.painter(), line, Align2::LEFT_CENTER, &text, small.clone(), ink);
            if response.on_hover_text(&text).clicked() {
                chosen.clone_from(&fault.preset);
            }
        }
    });
    if let Some(path) = chosen
        && let Some(device) = path.file_name().and_then(|name| {
            let name = name.to_string_lossy().into_owned();
            Some(name.strip_suffix(".preset.suhina")?.rsplit_once('.')?.1.to_owned())
        })
    {
        state.reveal_preset(&path, &device);
    }
}

/// The rows of a preset's or a collection's right-click menu that are this view's.
pub(super) fn menu(
    ui: &mut Ui,
    item: &BrowserItem,
    node: &str,
    state: &mut BrowserState,
    projects: &mut Projects,
    out: &mut BrowserOut,
) {
    use crate::kit::menu;
    if let Some(path) = collection_path(item) {
        let key = path.display().to_string();
        let imported = state.presets.collections.iter().any(|listed| listed.path == path && listed.imported);
        if menu::entry(ui, "Export…", None, true).clicked() {
            state.select(vec![item.clone()]);
            out.presets.push(PresetAsk::Export(ExportSource::collection(path)));
            ui.close();
        }
        let delete = if imported { "Move to the Trash with its presets" } else { "Delete collection" };
        if menu::entry(ui, delete, None, true).clicked() {
            if let Some(gone) = run_reply(projects, "collection.delete", json!({ "collection": key }), out) {
                match imported {
                    true => {
                        let name = gone["name"].as_str().unwrap_or_default();
                        out.status = Some(Status::Done(format!("Moved {name} and its presets to the Trash")));
                    }
                    false => said(projects, out),
                }
            }
            ui.close();
        }
        return;
    }
    let targets: Vec<String> = match state.selected.iter().any(|selected| selected.key == item.key) {
        true => state.selected.iter().filter(|i| i.kind == ItemKind::Preset).map(|i| i.key.clone()).collect(),
        false => vec![item.key.clone()],
    };
    if let Some(collection) = collection_of(node)
        && state.presets.collections.iter().any(|listed| listed.path == collection && !listed.imported)
        && menu::entry(ui, "Take out of the collection", None, true).clicked()
    {
        let params = json!({ "collection": collection.display().to_string(), "presets": targets });
        if run(projects, "collection.remove", params, out) {
            said(projects, out);
        }
        ui.close();
        return;
    }
    let Some(preset) = state.user_preset(item) else { return };
    let own: Vec<(PathBuf, String)> = state
        .presets
        .collections
        .iter()
        .filter(|listed| !listed.imported)
        .filter_map(|listed| Some((listed.path.clone(), listed.collection.as_ref().ok()?.name.clone())))
        .collect();
    if !own.is_empty() {
        menu::submenu(ui, "Add to collection", false, |ui| {
            for (path, name) in &own {
                if menu::entry(ui, name, None, true).clicked() {
                    let params = json!({ "collection": path.display().to_string(), "presets": targets });
                    if run(projects, "collection.add", params, out) {
                        said(projects, out);
                    }
                    ui.close();
                }
            }
        });
    }
    if menu::entry(ui, "Export…", None, true).clicked() {
        state.anchor = Some(node.to_owned());
        state.select(vec![item.clone()]);
        out.presets
            .push(PresetAsk::Export(ExportSource { path: preset.path.clone(), from_collection: collection_of(node) }));
        ui.close();
    }
    // The name, typed here as a clip's or a device's is in its menu.
    let id = Id::unique(("rename-preset", &item.key));
    let mut name: String = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| preset.name.clone());
    let edit = egui::TextEdit::singleline(&mut name).desired_width(140.0);
    let response = widgets::text_input(ui, edit);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("Rename preset {}", preset.name))
    });
    let done = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if done {
        ui.data_mut(|d| d.remove::<String>(id));
        if name.trim() != preset.name
            && let Some(renamed) =
                run_reply(projects, "preset.rename", json!({ "preset": item.key, "name": name.trim() }), out)
        {
            said(projects, out);
            if let Some(path) = renamed["preset"].as_str() {
                state.reveal_preset(Path::new(path), preset.device);
            }
        }
        ui.close();
    } else {
        ui.data_mut(|d| d.insert_temp(id, name));
    }
}
