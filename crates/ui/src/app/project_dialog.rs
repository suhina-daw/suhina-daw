// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The project dialog (File › New or open, Ctrl+N): a new blank project, a new one from a
//! template, or a project to open, typed as a path or picked from the recent ones. And the save
//! prompt, which asks for a name and a folder when a project is saved for the first time, saved
//! under another name, or saved as a template. And the question asked before a project with
//! unsaved changes is closed, replaced or the app quits. And the offer, on start, of a backup a
//! crash left (`docs/spec/backups.md`). And Help › About Suhina, which says which build this is
//! (docs/spec/about.md). All are drawn over the window; Escape closes them.

use std::path::{Path, PathBuf};

use egui::{Align2, Id, Key, Pos2, Rect, Sense, Ui, Vec2};

use crate::kit::dialog;
use crate::kit::element::{LIST_ROW, Look, caption_ink, error_ink, hint_ink, name_ink, row_line};
use crate::kit::theme::{self, PAD};
use crate::kit::widgets::{self, button};

/// The New or open dialog's contents: how wide and how tall.
const WIDTH: f32 = 604.0;
const HEIGHT: f32 = 344.0;
/// How wide the contents of the save prompt and of the dialogs as narrow as it are.
pub(crate) const SAVE_WIDTH: f32 = 404.0;
pub(crate) const LINE: f32 = 20.0;
pub(crate) const BUTTON: Vec2 = Vec2::new(96.0, 18.0);
/// The logo's width at the top of Help › About Suhina, the splash's own.
const ABOUT_LOGO_WIDTH: f32 = 200.0;

/// What the project dialog keeps between frames.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DialogState {
    /// The path typed into the open field.
    pub path: String,
    /// The open field takes the keys when the dialog appears (File › Open, Ctrl+O).
    pub focus_path: bool,
}

/// What the dialog lists: the recent projects, the templates and where they are kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lists {
    pub recent: Vec<PathBuf>,
    /// When each recent project was last saved, where it could be read.
    pub saved: Vec<Option<std::time::SystemTime>>,
    pub templates: Vec<PathBuf>,
    pub templates_folder: String,
    /// A new blank project gets the A and B returns (Settings › Arrangement › Returns in new
    /// projects): the first New row follows it, the second offers the other (#898).
    pub new_returns: bool,
}

/// What the user chose in the project dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Open(PathBuf),
    /// A blank project, with the A and B returns when `returns`.
    NewBlank {
        returns: bool,
    },
    NewFromTemplate(PathBuf),
    /// Browse…: the system's dialog for a project to open.
    Browse,
    Close,
}

/// Draws the project dialog over `area`, above everything else.
pub fn show(ui: &Ui, area: Rect, state: &mut DialogState, lists: &Lists) -> Option<Choice> {
    let style_class = dialog::enter("project");
    crate::kit::floating::area(ui.ctx(), Id::unique("project-dialog"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            // The sheet's generic `button` and `text-input` rules reach the dialog's own widgets.
            let mut styled_ui = style_class.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            draw(ui, &style_class, area, state, lists)
        })
        .inner
}

fn draw(
    ui: &mut Ui,
    dialog: &crate::kit::element::Entered,
    area: Rect,
    state: &mut DialogState,
    lists: &Lists,
) -> Option<Choice> {
    let mut choice = None;
    let panel = panel(ui, dialog, area, Vec2::new(WIDTH, HEIGHT), "New or open a project", &mut choice);
    let painter = ui.painter_at(area);
    let small = theme::ui_font(theme::TEXT_SMALL);
    let half = (panel.width() - PAD) / 2.0;
    let left = Rect::from_min_size(Pos2::new(panel.left(), panel.top()), Vec2::new(half, 0.0));
    let right = Rect::from_min_size(Pos2::new(left.right() + PAD, left.top()), Vec2::new(half, 0.0));
    let bottom = panel.bottom();

    // New: blank, or from a template.
    heading(&painter, left, "New");
    let mut y = left.top() + LINE;
    // The first row as Settings › Arrangement › Returns in new projects says, the second the other
    // way, for this project only (#898).
    let detail =
        |returns: bool| if returns { "4 tracks, 2 returns, 8 scenes" } else { "4 tracks, no returns, 8 scenes" };
    let blank = Rect::from_min_size(Pos2::new(left.left(), y), Vec2::new(half, LINE));
    let returns = lists.new_returns;
    let note_ink = hint_ink();
    let blank_row = ("New blank project", detail(returns));
    if row(ui, &painter, blank, "blank", blank_row, ("New blank project", note_ink)).clicked() {
        choice = Some(Choice::NewBlank { returns });
    }
    let other = Rect::from_min_size(Pos2::new(left.left(), blank.bottom()), Vec2::new(half, LINE));
    let other_name = if returns { "New blank project without returns" } else { "New blank project with returns" };
    if row(ui, &painter, other, "other", (other_name, detail(!returns)), (other_name, note_ink)).clicked() {
        choice = Some(Choice::NewBlank { returns: !returns });
    }
    y = other.bottom() + PAD;
    heading(&painter, Rect::from_min_size(Pos2::new(left.left(), y), Vec2::new(half, 0.0)), "From a template");
    y += LINE;
    let note = Rect::from_min_max(Pos2::new(left.left(), bottom - 28.0), Pos2::new(left.right(), bottom));
    let list = Rect::from_min_max(Pos2::new(left.left(), y), Pos2::new(left.right(), note.top() - 4.0));
    if lists.templates.is_empty() {
        let empty = Rect::from_min_size(list.min, Vec2::new(half, LINE));
        let text = "No templates yet: File › Save as template";
        widgets::text_in(&painter, empty, Align2::LEFT_CENTER, text, small.clone(), hint_ink());
    } else {
        scrolled(ui, list, "templates", |ui| {
            for path in &lists.templates {
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), LINE), Sense::hover());
                let painter = ui.painter().clone();
                let label = format!("Template {}", stem(path));
                if row(ui, &painter, r, path, (&stem(path), &kind(path)), (&label, note_ink)).clicked() {
                    choice = Some(Choice::NewFromTemplate(path.clone()));
                }
            }
        });
    }
    let folder =
        format!("Templates in {}; the folder is set in Settings › Projects and backups", lists.templates_folder);
    let lines = widgets::fitted(&painter, &folder, small.clone(), hint_ink(), note.width());
    widgets::paint_text(&painter, Pos2::new(note.left(), note.center().y - lines.size().y / 2.0), lines, hint_ink());

    // Open: a path, or a recent project.
    heading(&painter, right, "Open");
    let y = right.top() + LINE;
    let open_button = Rect::from_min_size(Pos2::new(right.right() - 56.0, y + 1.0), Vec2::new(56.0, BUTTON.y));
    let browse = Rect::from_min_size(Pos2::new(open_button.left() - 4.0 - 64.0, y + 1.0), Vec2::new(64.0, BUTTON.y));
    if button(ui, &painter, browse, "Browse…", "Browse for a project") {
        choice = Some(Choice::Browse);
    }
    let field = Rect::from_min_max(Pos2::new(right.left(), y), Pos2::new(browse.left() - 4.0, y + 20.0));
    let edit = crate::kit::widgets::text_input_at(
        ui,
        field,
        egui::TextEdit::singleline(&mut state.path)
            .hint_text("Path to a .suhina, .als, .flp or .dawproject file, or a zip holding one")
            .font(small.clone()),
    );
    edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Project path"));
    if std::mem::take(&mut state.focus_path) {
        edit.request_focus();
    }
    let entered = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if button(ui, &painter, open_button, "Open", "Open the project at the path") || entered {
        let path = state.path.trim().trim_matches('"');
        if !path.is_empty() {
            choice = Some(Choice::Open(PathBuf::from(path)));
        }
    }
    let recent_top = field.bottom() + PAD;
    heading(&painter, Rect::from_min_size(Pos2::new(right.left(), recent_top), Vec2::new(half, 0.0)), "Recent");
    let list = Rect::from_min_max(Pos2::new(right.left(), recent_top + LINE), Pos2::new(right.right(), bottom));
    if lists.recent.is_empty() {
        let empty = Rect::from_min_size(list.min, Vec2::new(half, LINE));
        widgets::text_in(&painter, empty, Align2::LEFT_CENTER, "Nothing opened yet", small, hint_ink());
    } else {
        let note_ink = hint_ink();
        scrolled(ui, list, "recent", |ui| {
            for path in &lists.recent {
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), LINE), Sense::hover());
                let painter = ui.painter().clone();
                let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                let label = format!("Recent {}", stem(path));
                if row(ui, &painter, r, path, (&stem(path), &folder), (&label, note_ink)).clicked() {
                    choice = Some(Choice::Open(path.clone()));
                }
            }
        });
    }
    if choice.is_none() && ui.input(|i| i.key_pressed(Key::Escape)) {
        choice = Some(Choice::Close);
    }
    choice
}

/// The project formats the save prompt can write. Import-only formats such as `.als` and `.flp`
/// are not here until they have a writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SaveFormat {
    #[default]
    Suhina,
    Dawproject,
}

impl SaveFormat {
    pub const ALL: [Self; 2] = [Self::Suhina, Self::Dawproject];

    /// The extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Suhina => suhina_session::PROJECT_EXTENSION,
            Self::Dawproject => "dawproject",
        }
    }

    /// The words in the type field.
    pub fn label(self) -> &'static str {
        match self {
            Self::Suhina => "Suhina project (.suhina)",
            Self::Dawproject => "DAWproject (.dawproject)",
        }
    }
}

/// What the save prompt keeps between frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavePrompt {
    /// A template is a copy in the templates folder; the project stays with its own file.
    pub template: bool,
    pub name: String,
    pub folder: String,
    /// The name field takes the keys when the prompt appears.
    pub focus: bool,
    /// Collect and save: the audio from outside the folder is copied into it first.
    pub collect: bool,
    /// The format the save writes; the name's extension follows it.
    pub format: SaveFormat,
    /// Write the launcher's scenes beside the arrangement. Off by default: most importing hosts
    /// have no session view, and Cubase reads the scene clips instead of the arrangement.
    pub scenes: bool,
    /// Set once Save was pressed on a file that is here already: the prompt asks before it
    /// replaces it.
    pub replace: Option<PathBuf>,
}

/// What the user did with the save prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveChoice {
    Save(PathBuf),
    /// Browse… beside the folder: the system's dialog for it; the prompt stays.
    BrowseFolder,
    Cancel,
}

/// Draws the save prompt over `area`.
pub fn show_save(ui: &Ui, area: Rect, prompt: &mut SavePrompt) -> Option<SaveChoice> {
    let style_class = dialog::enter("save");
    crate::kit::floating::area(ui.ctx(), Id::unique("save-prompt"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            // The sheet's generic `button` and `text-input` rules reach the dialog's own widgets.
            let mut styled_ui = style_class.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            draw_save(ui, &style_class, area, prompt)
        })
        .inner
}

/// The file a save prompt writes: the name with the chosen format's extension. A name that
/// already ends in another project format's extension has it replaced, so the type field and
/// the path always agree.
fn save_path(folder: &str, name: &str, format: SaveFormat) -> Option<std::path::PathBuf> {
    if name.is_empty() || name.contains(['/', '\\', ':']) {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let selected = format!(".{}", format.extension());
    let file = if lower.ends_with(&selected) {
        name.to_string()
    } else if let Some(suffix) = [".suhina", ".dawproject"].into_iter().find(|s| lower.ends_with(s)) {
        format!("{}{selected}", &name[..name.len() - suffix.len()])
    } else {
        format!("{name}{selected}")
    };
    Some(Path::new(folder).join(file))
}

/// A name whose extension names a project format follows the type field.
fn retarget_name(name: &mut String, format: SaveFormat) {
    let lower = name.to_ascii_lowercase();
    let Some(suffix) = [".suhina", ".dawproject"].into_iter().find(|s| lower.ends_with(s)) else {
        return;
    };
    *name = format!("{}.{}", &name[..name.len() - suffix.len()], format.extension());
}

fn draw_save(
    ui: &mut Ui,
    dialog: &crate::kit::element::Entered,
    area: Rect,
    prompt: &mut SavePrompt,
) -> Option<SaveChoice> {
    if prompt.replace.is_some() {
        return draw_replace(ui, dialog, area, prompt);
    }
    let mut closed: Option<SaveChoice> = None;
    let title = if prompt.template { "Save as template" } else { "Save project" };
    let scenes_row = !prompt.template && prompt.format == SaveFormat::Dawproject;
    let rows = if prompt.template { 2.0 } else { 3.0 + if scenes_row { 1.0 } else { 0.0 } };
    let panel = panel(
        ui,
        dialog,
        area,
        Vec2::new(SAVE_WIDTH, rows * (LINE + 4.0) + LINE + PAD + dialog::BUTTON_HEIGHT),
        title,
        &mut closed,
    );
    let painter = ui.painter_at(area);
    let small = theme::ui_font(theme::TEXT_SMALL);
    let label_width = 52.0;
    let mut y = panel.top();
    let mut browse_folder = false;
    let caption = caption_ink();
    let mut field = |ui: &mut Ui, label: &str, value: &mut String, focus: bool| {
        let r = Rect::from_min_size(Pos2::new(panel.left(), y), Vec2::new(panel.width(), LINE));
        widgets::text_in(&painter, r, Align2::LEFT_CENTER, label, small.clone(), caption);
        let mut input = Rect::from_min_max(Pos2::new(r.left() + label_width, r.top()), r.max);
        if label == "Folder" {
            let browse = Rect::from_min_size(Pos2::new(r.right() - 64.0, r.top() + 1.0), Vec2::new(64.0, BUTTON.y));
            browse_folder = button(ui, &painter, browse, "Browse…", "Browse for the folder");
            input.max.x = browse.left() - 4.0;
        }
        let edit = crate::kit::widgets::text_input_at(ui, input, egui::TextEdit::singleline(value).font(small.clone()));
        edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, label));
        if focus {
            edit.request_focus();
        }
        y += LINE + 4.0;
        edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
    };
    let focus = std::mem::take(&mut prompt.focus);
    let mut entered = field(ui, "Name", &mut prompt.name, focus);
    entered |= field(ui, "Folder", &mut prompt.folder, false);
    if !prompt.template {
        let shown = prompt.format.label();
        let row = Rect::from_min_size(Pos2::new(panel.left(), y), Vec2::new(panel.width(), LINE));
        widgets::text_in(&painter, row, Align2::LEFT_CENTER, "Type", small.clone(), caption);
        let field_rect = Rect::from_min_max(
            Pos2::new(row.left() + label_width, row.top() + 1.0),
            Pos2::new(row.left() + label_width + 220.0, row.bottom() - 1.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(field_rect), |ui| {
            let response = widgets::combo_box(
                ui,
                egui::ComboBox::from_id_salt("save-format")
                    .selected_text(egui::RichText::new(shown).font(small.clone()))
                    .width(field_rect.width()),
                |ui| {
                    for format in SaveFormat::ALL {
                        if crate::kit::menu::item(ui, format.label(), prompt.format == format).clicked() {
                            ui.close();
                            prompt.format = format;
                            retarget_name(&mut prompt.name, format);
                        }
                    }
                },
            )
            .response;
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, format!("Type {shown}")));
        });
        y += LINE + 4.0;
    }
    if scenes_row {
        let check = Rect::from_min_size(Pos2::new(panel.left(), y + 1.0), Vec2::new(panel.width(), LINE - 2.0));
        let label =
            ("Include session view (scenes)", "Include session view; without it the file holds only the arrangement");
        let response = crate::kit::widgets::check_box_named(
            ui,
            &painter,
            check,
            egui::Id::unique("save-scenes"),
            label,
            prompt.scenes,
        );
        if response.clicked() {
            prompt.scenes = !prompt.scenes;
        }
        y += LINE + 4.0;
    }
    let path = save_path(prompt.folder.trim(), prompt.name.trim(), prompt.format);
    let note = Rect::from_min_size(Pos2::new(panel.left(), y), Vec2::new(panel.width(), LINE));
    let text = match &path {
        Some(path) if path.exists() => format!("{} is here already", path.display()),
        Some(path) => path.display().to_string(),
        None => "A name without / \\ or :".to_string(),
    };
    let color = if path.as_ref().is_some_and(|p| p.exists()) { error_ink() } else { hint_ink() };
    widgets::text_in(&painter, note, Align2::LEFT_CENTER, &text, small, color);
    let clicked = dialog::actions(
        ui,
        &painter,
        panel,
        &[dialog::Action::new("Cancel", "Cancel saving"), dialog::Action::new("Save", "Save")],
    );
    let saved = clicked == Some(1);
    if clicked == Some(0) || ui.input(|i| i.key_pressed(Key::Escape)) {
        return Some(SaveChoice::Cancel);
    }
    if closed.is_some() {
        return Some(SaveChoice::Cancel);
    }
    if browse_folder {
        return Some(SaveChoice::BrowseFolder);
    }
    if saved || entered {
        let path = path?;
        if path.exists() {
            prompt.replace = Some(path);
            return None;
        }
        return Some(SaveChoice::Save(path));
    }
    None
}

/// Asks, over the save prompt, before a file that is here already is written over.
fn draw_replace(
    ui: &mut Ui,
    dialog: &crate::kit::element::Entered,
    area: Rect,
    prompt: &mut SavePrompt,
) -> Option<SaveChoice> {
    let path = prompt.replace.clone()?;
    let mut closed: Option<SaveChoice> = None;
    let panel = panel(
        ui,
        dialog,
        area,
        Vec2::new(SAVE_WIDTH, 2.0 * LINE + PAD + dialog::BUTTON_HEIGHT),
        "Replace file?",
        &mut closed,
    );
    let painter = ui.painter_at(area);
    let small = theme::ui_font(theme::TEXT_SMALL);
    let here = Rect::from_min_size(Pos2::new(panel.left(), panel.top()), Vec2::new(panel.width(), LINE));
    widgets::text_in(
        &painter,
        here,
        Align2::LEFT_CENTER,
        &format!("{} is here already", path.display()),
        small.clone(),
        error_ink(),
    );
    let question = Rect::from_min_size(Pos2::new(panel.left(), panel.top() + LINE), Vec2::new(panel.width(), LINE));
    widgets::text_in(&painter, question, Align2::LEFT_CENTER, "Replace it with this project?", small, hint_ink());
    let clicked = dialog::actions(
        ui,
        &painter,
        panel,
        &[dialog::Action::new("Cancel", "Cancel replacing"), dialog::Action::new("Replace", "Replace file")],
    );
    if clicked == Some(1) {
        prompt.replace = None;
        return Some(SaveChoice::Save(path));
    }
    if clicked == Some(0) || ui.input(|i| i.key_pressed(Key::Escape)) {
        prompt.replace = None;
        return None;
    }
    if closed.is_some() {
        return Some(SaveChoice::Cancel);
    }
    None
}

/// What the user answered when asked about a project's unsaved changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChoice {
    Save,
    DontSave,
    Cancel,
}

/// Asks whether to save `name`'s changes before `doing` ("closing it", "quitting"), over `area`.
pub fn show_unsaved(ui: &Ui, area: Rect, name: &str, doing: &str) -> Option<UnsavedChoice> {
    let style_class = dialog::enter("unsaved");
    crate::kit::floating::area(ui.ctx(), Id::unique("unsaved-prompt"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            // The sheet's generic `button` and `text-input` rules reach the dialog's own widgets.
            let mut styled_ui = style_class.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            draw_unsaved(ui, &style_class, area, name, doing)
        })
        .inner
}

/// The version of this build: the workspace version, which a nightly sets to its own,
/// `0.0.1-nightly.20261013+a15ad35` (docs/releasing.md › Nightly).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What this build was, from `build.rs`: `20261016+a15ad35`, the checked-out commit's date and
/// abbreviated hash; a build with no git says `unknown` unless the release set the environment.
pub const BUILD: &str = env!("SUHINA_BUILD");

/// What was chosen in the About dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AboutChoice {
    /// Copy [`version_line`] to the clipboard; the dialog stays open.
    Copy,
    Close,
}

/// One line that names this build, to paste into a bug report:
/// `Suhina 0.0.1 build 20261016+a15ad35 (linux x86_64)`.
pub fn version_line() -> String {
    format!("Suhina {VERSION} build {BUILD} ({})", platform())
}

fn platform() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Draws the About dialog over `area`. Returns what was chosen, or `None` while it stays open.
pub fn show_about(ui: &Ui, area: Rect) -> Option<AboutChoice> {
    let style_class = dialog::enter("about");
    crate::kit::floating::area(ui.ctx(), Id::unique("about-dialog"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            // The sheet's generic `button` and `text-input` rules reach the dialog's own widgets.
            let mut styled_ui = style_class.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            draw_about(ui, &style_class, area)
        })
        .inner
}

fn draw_about(ui: &mut Ui, dialog: &crate::kit::element::Entered, area: Rect) -> Option<AboutChoice> {
    let mut closed: Option<AboutChoice> = None;
    let platform = platform();
    let facts = [
        ("Version", VERSION),
        ("Build", BUILD),
        ("Platform", platform.as_str()),
        ("License", "GPL-3.0-or-later, free software"),
    ];
    let logo_height = ABOUT_LOGO_WIDTH / crate::kit::logo::aspect();
    let facts_top = PAD + logo_height + PAD;
    let height = facts_top + facts.len() as f32 * LINE + PAD + dialog::BUTTON_HEIGHT;
    let panel = panel(ui, dialog, area, Vec2::new(SAVE_WIDTH, height), "About Suhina", &mut closed);
    let painter = ui.painter_at(area);
    // The logo, as on the splash, above what names the build.
    let logo = Rect::from_center_size(
        Pos2::new(panel.center().x, panel.top() + PAD + logo_height / 2.0),
        Vec2::new(ABOUT_LOGO_WIDTH, logo_height),
    );
    crate::kit::logo::paint(ui, &painter, logo, theme::ui_font(theme::TEXT + 2.0), 1.0);
    let font = theme::ui_font(theme::TEXT);
    let (hint, ink) = (hint_ink(), name_ink());
    for (i, (name, value)) in facts.iter().enumerate() {
        let line = Rect::from_min_size(
            Pos2::new(panel.left(), panel.top() + facts_top + i as f32 * LINE),
            Vec2::new(panel.width(), LINE),
        );
        widgets::text_in(&painter, line, Align2::LEFT_CENTER, name, font.clone(), hint);
        let value_at = Rect::from_min_max(Pos2::new(line.left() + 80.0, line.top()), line.max);
        widgets::text_in(&painter, value_at, Align2::LEFT_CENTER, value, font.clone(), ink);
    }
    // The label carries the line itself, so a screen reader reads the version too.
    let label = format!("Copy version: {}", version_line());
    if dialog::actions(ui, &painter, panel, &[dialog::Action::new("Copy version", &label)]).is_some() {
        return Some(AboutChoice::Copy);
    }
    if ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter)) {
        return Some(AboutChoice::Close);
    }
    closed
}

fn draw_unsaved(
    ui: &mut Ui,
    dialog: &crate::kit::element::Entered,
    area: Rect,
    name: &str,
    doing: &str,
) -> Option<UnsavedChoice> {
    let mut closed: Option<UnsavedChoice> = None;
    // The question wraps over as many lines as it needs (a long project name, a long action),
    // never cut short; the dialog grows with it, two lines at least.
    let message = format!("Save the changes to {name} before {doing}?");
    let font = theme::ui_font(theme::TEXT);
    let galley = ui.painter().layout(message.clone(), font, name_ink(), SAVE_WIDTH);
    let text_height = galley.size().y.max(2.0 * LINE);
    let panel = panel(
        ui,
        dialog,
        area,
        Vec2::new(SAVE_WIDTH, text_height + PAD + dialog::BUTTON_HEIGHT),
        "Unsaved changes",
        &mut closed,
    );
    let painter = ui.painter_at(area);
    let text = Rect::from_min_size(panel.min, Vec2::new(panel.width(), text_height));
    let galley = painter.layout(message.clone(), theme::ui_font(theme::TEXT), name_ink(), text.width());
    let at = Pos2::new(text.left(), text.center().y - galley.size().y / 2.0);
    widgets::paint_text(&painter, at, galley, name_ink());
    // Read whole by a screen reader and the tests, as the line it was.
    let label = ui.interact(text, Id::unique("unsaved-changes-question"), Sense::hover());
    label.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &message));
    let clicked = dialog::actions(
        ui,
        &painter,
        panel,
        &[
            dialog::Action::new("Cancel", "Cancel and keep the project open"),
            dialog::Action::new("Don't save", "Don't save the changes"),
            dialog::Action::new("Save", "Save the changes"),
        ],
    );
    if clicked == Some(2) || ui.input(|i| i.key_pressed(Key::Enter)) {
        return Some(UnsavedChoice::Save);
    }
    if clicked == Some(1) {
        return Some(UnsavedChoice::DontSave);
    }
    if clicked == Some(0) || ui.input(|i| i.key_pressed(Key::Escape)) {
        return Some(UnsavedChoice::Cancel);
    }
    closed
}

/// What the user answered when clips a plug-in edits go to another track (ADR 0033 step 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AraEditsChoice {
    /// Their edits go along; the plug-in is put on that track when it has none.
    Keep,
    /// They start there without the edits.
    New,
    Cancel,
}

/// Asks whether clips `plugin` edits keep their edits on the track they go to, over `area`.
pub fn show_ara_edits(ui: &Ui, area: Rect, plugin: &str) -> Option<AraEditsChoice> {
    let style_class = dialog::enter("ara-edits");
    crate::kit::floating::area(ui.ctx(), Id::unique("ara-edits-prompt"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            // The sheet's generic `button` and `text-input` rules reach the dialog's own widgets.
            let mut styled_ui = style_class.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            draw_ara_edits(ui, &style_class, area, plugin)
        })
        .inner
}

fn draw_ara_edits(
    ui: &mut Ui,
    dialog: &crate::kit::element::Entered,
    area: Rect,
    plugin: &str,
) -> Option<AraEditsChoice> {
    let mut closed: Option<AraEditsChoice> = None;
    let panel = panel(
        ui,
        dialog,
        area,
        Vec2::new(SAVE_WIDTH, 2.0 * LINE + PAD + dialog::BUTTON_HEIGHT),
        "Another track",
        &mut closed,
    );
    let painter = ui.painter_at(area);
    let (first, rest) = (name_ink(), caption_ink());
    for (i, line) in [
        format!("Keep the {plugin} edits on the track the clips go to?"),
        format!("Keep edits puts {plugin} on that track when it has none."),
    ]
    .iter()
    .enumerate()
    {
        let at =
            Rect::from_min_size(Pos2::new(panel.left(), panel.top() + i as f32 * LINE), Vec2::new(panel.width(), LINE));
        let color = if i == 0 { first } else { rest };
        widgets::text_in(&painter, at, Align2::LEFT_CENTER, line, theme::ui_font(theme::TEXT), color);
    }
    let clicked = dialog::actions(
        ui,
        &painter,
        panel,
        &[
            dialog::Action::new("Cancel", "Leave the clips where they are"),
            dialog::Action::new("Copy as new", "Start the clips there without their edits"),
            dialog::Action::new("Keep edits", "Keep the clips' edits on that track"),
        ],
    );
    if clicked == Some(2) || ui.input(|i| i.key_pressed(Key::Enter)) {
        return Some(AraEditsChoice::Keep);
    }
    if clicked == Some(1) {
        return Some(AraEditsChoice::New);
    }
    if clicked == Some(0) || ui.input(|i| i.key_pressed(Key::Escape)) {
        return Some(AraEditsChoice::Cancel);
    }
    closed
}

/// What the user chose for a backup offered on start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryChoice {
    /// Open it as an unsaved project tied to its project file.
    Open,
    /// Show it in the file manager; the offer stays.
    ShowFolder,
    /// Leave it in its folder and do not offer it again.
    Ignore,
}

/// How wide the contents of the backup offer and of the dialogs as wide as it are.
const RECOVERY_WIDTH: f32 = 504.0;
/// How wide the backup offer's buttons are.
const RECOVERY_BUTTON: f32 = 120.0;

/// Offers the backup of `name` written at `written` (local time) that is newer than its project
/// file, over `area`; `saved` says whether the project has a file at all.
pub fn show_recovery(ui: &Ui, area: Rect, name: &str, written: &str, saved: bool) -> Option<RecoveryChoice> {
    let style_class = dialog::enter("backup");
    crate::kit::floating::area(ui.ctx(), Id::unique("recovery-prompt"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            // The sheet's generic `button` and `text-input` rules reach the dialog's own widgets.
            let mut styled_ui = style_class.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            draw_recovery(ui, &style_class, area, name, written, saved)
        })
        .inner
}

fn draw_recovery(
    ui: &mut Ui,
    dialog: &crate::kit::element::Entered,
    area: Rect,
    name: &str,
    written: &str,
    saved: bool,
) -> Option<RecoveryChoice> {
    let mut closed: Option<RecoveryChoice> = None;
    let size = Vec2::new(RECOVERY_WIDTH, 3.0 * LINE + PAD + dialog::BUTTON_HEIGHT);
    let panel = panel(ui, dialog, area, size, "Backup found", &mut closed);
    let painter = ui.painter_at(area);
    let lines = [
        format!("Suhina closed before {name} was saved."),
        if saved {
            format!("A backup from {written} is newer than the project file.")
        } else {
            format!("A backup from {written} is all there is of it.")
        },
    ];
    let ink = name_ink();
    for (n, line) in lines.iter().enumerate() {
        let text =
            Rect::from_min_size(Pos2::new(panel.left(), panel.top() + n as f32 * LINE), Vec2::new(panel.width(), LINE));
        widgets::text_in(&painter, text, Align2::LEFT_CENTER, line, theme::ui_font(theme::TEXT), ink);
    }
    let clicked = dialog::actions(
        ui,
        &painter,
        panel,
        &[
            dialog::Action::new("Ignore", "Ignore the backup").wide(RECOVERY_BUTTON),
            dialog::Action::new("Show the folder", "Show the backup's folder").wide(RECOVERY_BUTTON),
            dialog::Action::new("Open the backup", "Open the backup").wide(RECOVERY_BUTTON),
        ],
    );
    if clicked == Some(2) || ui.input(|i| i.key_pressed(Key::Enter)) {
        return Some(RecoveryChoice::Open);
    }
    if clicked == Some(1) {
        return Some(RecoveryChoice::ShowFolder);
    }
    if clicked == Some(0) || ui.input(|i| i.key_pressed(Key::Escape)) {
        return Some(RecoveryChoice::Ignore);
    }
    closed
}

/// The person's answer to an agent that connected (ADR 0028).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentChoice {
    Allow,
    Deny,
}

/// Asks whether to let `client`, an agent that has just connected, work on the open projects,
/// over `area`.
pub fn show_agent(ui: &Ui, area: Rect, client: &str) -> Option<AgentChoice> {
    let style_class = dialog::enter("agent");
    crate::kit::floating::area(ui.ctx(), Id::unique("agent-prompt"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            // The sheet's generic `button` and `text-input` rules reach the dialog's own widgets.
            let mut styled_ui = style_class.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            draw_agent(ui, &style_class, area, client)
        })
        .inner
}

fn draw_agent(ui: &mut Ui, dialog: &crate::kit::element::Entered, area: Rect, client: &str) -> Option<AgentChoice> {
    let mut closed: Option<AgentChoice> = None;
    let size = Vec2::new(RECOVERY_WIDTH, 3.0 * LINE + PAD + dialog::BUTTON_HEIGHT);
    let panel = panel(ui, dialog, area, size, "An agent wants to connect", &mut closed);
    let painter = ui.painter_at(area);
    let lines = [
        format!("{client} wants to work on your open projects."),
        "You see every change it makes and can undo it; it cannot close tabs or change settings.".to_string(),
        "The name is what the agent says it is.".to_string(),
    ];
    let (first, rest) = (name_ink(), hint_ink());
    for (n, line) in lines.iter().enumerate() {
        let text =
            Rect::from_min_size(Pos2::new(panel.left(), panel.top() + n as f32 * LINE), Vec2::new(panel.width(), LINE));
        let color = if n == 0 { first } else { rest };
        widgets::text_in(&painter, text, Align2::LEFT_CENTER, line, theme::ui_font(theme::TEXT), color);
    }
    let (deny, allow) = (format!("Deny {client}"), format!("Allow {client}"));
    let clicked = dialog::actions(
        ui,
        &painter,
        panel,
        &[dialog::Action::new("Deny", &deny), dialog::Action::new("Allow", &allow)],
    );
    if clicked == Some(1) {
        return Some(AgentChoice::Allow);
    }
    // Enter does not allow: letting an agent in takes a click.
    if clicked == Some(0) || ui.input(|i| i.key_pressed(Key::Escape)) {
        return Some(AgentChoice::Deny);
    }
    closed
}

/// Asks whether to move Suhina's `what` to the folder `to`, a backup made first. `Some(true)` to
/// move, `Some(false)` to leave them.
pub fn show_folder_move(ui: &Ui, area: Rect, what: &str, to: &str) -> Option<bool> {
    let style_class = dialog::enter("move-folder");
    crate::kit::floating::area(ui.ctx(), Id::unique("folder-move"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            let mut styled_ui = style_class.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            let mut closed: Option<AgentChoice> = None;
            let size = Vec2::new(RECOVERY_WIDTH, 3.0 * LINE + PAD + dialog::BUTTON_HEIGHT);
            let panel = panel(ui, &style_class, area, size, "Move the folder?", &mut closed);
            let painter = ui.painter_at(area);
            let lines = [
                format!("Move your {what} to {to}?"),
                "A backup of them is made first, beside the folder they are in now.".to_string(),
                "Files the new folder has already are kept.".to_string(),
            ];
            let (first, rest) = (name_ink(), hint_ink());
            for (n, line) in lines.iter().enumerate() {
                let text = Rect::from_min_size(
                    Pos2::new(panel.left(), panel.top() + n as f32 * LINE),
                    Vec2::new(panel.width(), LINE),
                );
                let color = if n == 0 { first } else { rest };
                widgets::text_in(&painter, text, Align2::LEFT_CENTER, line, theme::ui_font(theme::TEXT), color);
            }
            let move_label = format!("Move your {what}");
            let clicked = dialog::actions(
                ui,
                &painter,
                panel,
                &[dialog::Action::new("Cancel", "Leave them where they are"), dialog::Action::new("Move", &move_label)],
            );
            if clicked == Some(1) {
                return Some(true);
            }
            if clicked == Some(0) || ui.input(|i| i.key_pressed(Key::Escape)) || closed.is_some() {
                return Some(false);
            }
            None
        })
        .inner
}

/// The answer to a theme package whose theme is here already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportChoice {
    Replace,
    Copy,
    Cancel,
}

impl CloseChoice for ImportChoice {
    fn close() -> Self {
        ImportChoice::Cancel
    }
}

/// Asks what to do with a theme package whose theme, `name`, is here already: replace it, bring
/// it in as a copy, or leave it.
pub fn show_theme_import(ui: &Ui, area: Rect, name: &str) -> Option<ImportChoice> {
    let style_class = dialog::enter("theme-exists");
    crate::kit::floating::area(ui.ctx(), Id::unique("theme-import"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            let mut styled_ui = style_class.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            let mut closed: Option<ImportChoice> = None;
            let size = Vec2::new(RECOVERY_WIDTH, 2.0 * LINE + PAD + dialog::BUTTON_HEIGHT);
            let panel = panel(ui, &style_class, area, size, "The theme is here already", &mut closed);
            let painter = ui.painter_at(area);
            let lines = [
                format!("{name} is one of your themes already."),
                "Replace it with this one, or bring this one in as a copy.".to_string(),
            ];
            let (first, rest) = (name_ink(), hint_ink());
            for (n, line) in lines.iter().enumerate() {
                let text = Rect::from_min_size(
                    Pos2::new(panel.left(), panel.top() + n as f32 * LINE),
                    Vec2::new(panel.width(), LINE),
                );
                let color = if n == 0 { first } else { rest };
                widgets::text_in(&painter, text, Align2::LEFT_CENTER, line, theme::ui_font(theme::TEXT), color);
            }
            let (copy, replace) = (format!("Bring in {name} as a copy"), format!("Replace {name}"));
            let clicked = dialog::actions(
                ui,
                &painter,
                panel,
                &[dialog::Action::new("Copy", &copy), dialog::Action::new("Replace", &replace)],
            );
            if clicked == Some(1) {
                return Some(ImportChoice::Replace);
            }
            if clicked == Some(0) {
                return Some(ImportChoice::Copy);
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                return Some(ImportChoice::Cancel);
            }
            closed
        })
        .inner
}

/// A dialog's box over `area`, the window dimmed behind it: `content` big inside its padding,
/// with its title row and a Close button along its top. Where its contents go: the content box,
/// under the title row and inside the padding. A click on Close sets `closed`.
pub(crate) fn panel<T: CloseChoice>(
    ui: &Ui,
    dialog: &crate::kit::element::Entered,
    area: Rect,
    content: Vec2,
    title: &str,
    closed: &mut Option<T>,
) -> Rect {
    let behind = ui.interact(area, Id::unique(("dialog-behind", title)), Sense::click_and_drag());
    let _swallowed = behind.clicked();
    let painter = ui.painter_at(area);
    painter.rect_filled(
        area,
        0.0,
        crate::kit::style_class::opaque_surface_or(crate::kit::element::app_fill("window")).gamma_multiply(0.6),
    );
    let outer = Rect::from_center_size(area.center(), dialog::size(dialog, area, content, true));
    let (painted, title_row) = dialog::paint(&painter, dialog, outer, Some(title));
    let response = dialog::close_button(ui, &painter, painted.title, Id::unique(("dialog-close", title)), title);
    drop(title_row);
    if response.clicked() {
        *closed = Some(T::close());
    }
    painted.content
}

/// The choice that closes a dialog.
pub(crate) trait CloseChoice {
    fn close() -> Self;
}

impl CloseChoice for Choice {
    fn close() -> Self {
        Choice::Close
    }
}

impl CloseChoice for SaveChoice {
    fn close() -> Self {
        SaveChoice::Cancel
    }
}

impl CloseChoice for RecoveryChoice {
    fn close() -> Self {
        RecoveryChoice::Ignore
    }
}

impl CloseChoice for AboutChoice {
    fn close() -> Self {
        AboutChoice::Close
    }
}

impl CloseChoice for AgentChoice {
    fn close() -> Self {
        AgentChoice::Deny
    }
}

impl CloseChoice for UnsavedChoice {
    fn close() -> Self {
        UnsavedChoice::Cancel
    }
}

impl CloseChoice for AraEditsChoice {
    fn close() -> Self {
        AraEditsChoice::Cancel
    }
}

pub(crate) fn heading(painter: &egui::Painter, at: Rect, text: &str) {
    let r = Rect::from_min_size(at.min, Vec2::new(at.width(), LINE));
    widgets::text_in(painter, r, Align2::LEFT_CENTER, text, theme::ui_font(theme::TEXT_SMALL), hint_ink());
    painter.hline(r.x_range(), r.bottom() - 2.5, theme::hairline(row_line()));
}

/// A row to click: a name, and a note on the right in `note_ink`. `key` tells it from the rows
/// around it: a project's path, as two projects of the same name in different folders share their
/// label (#1229). It is a `list-row`; its caller reads the note's ink once, outside its loop.
pub(crate) fn row(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    key: impl std::hash::Hash + std::fmt::Debug,
    (name, note): (&str, &str),
    (label, note_ink): (&str, egui::Color32),
) -> egui::Response {
    let response = widgets::button_area(ui, rect, Id::unique(("dialog-row", key, label)), label);
    // Over the dialog's own background: only the hover paints.
    let el = LIST_ROW.attribute("kind", "dialog").response(&response).enter();
    painter.rect_filled(rect, 0.0, el.hover_fade(widgets::hover(ui, &response), Look::background));
    let inner = rect.shrink2(Vec2::new(PAD, 0.0));
    let font = theme::ui_font(theme::TEXT);
    let name_width = widgets::text_width(ui, name, font.clone()).min(inner.width() * 0.6);
    widgets::text_in(painter, inner, Align2::LEFT_CENTER, name, font, el.color());
    let rest = Rect::from_min_max(Pos2::new(inner.left() + name_width + 8.0, inner.top()), inner.max);
    let small = theme::ui_font(theme::TEXT_SMALL);
    widgets::text_in(painter, rest, Align2::RIGHT_CENTER, note, small, note_ink);
    response
}

pub(crate) fn scrolled(ui: &mut Ui, rect: Rect, salt: &str, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
        });
    });
}

pub(crate) fn stem(path: &Path) -> String {
    path.file_stem().map_or_else(|| path.display().to_string(), |s| s.to_string_lossy().into_owned())
}

/// What a template file is, by its extension.
pub(crate) fn kind(path: &Path) -> String {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("als") => "Live Set".into(),
        Some("flp") => "FLP project".into(),
        Some("dawproject") => "DAWproject".into(),
        _ => "Suhina project".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    fn dialog(lists: Lists) -> Harness<'static, (DialogState, Option<Choice>)> {
        Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 600.0)).build_ui_state(
            move |ui, (state, chosen): &mut (DialogState, Option<Choice>)| {
                let area = ui.max_rect();
                if let Some(choice) = show(ui, area, state, &lists) {
                    *chosen = Some(choice);
                }
            },
            (DialogState::default(), None),
        )
    }

    #[test]
    fn the_dialog_makes_new_projects_and_opens_recent_ones() {
        let lists = Lists {
            recent: vec![PathBuf::from("songs/Night.suhina")],
            templates: vec![
                PathBuf::from("templates/Beat.suhina"),
                PathBuf::from("templates/Groove.suhina"),
                PathBuf::from("templates/Old.als"),
            ],
            templates_folder: "templates".into(),
            new_returns: true,
            ..Lists::default()
        };
        let mut harness = dialog(lists);
        harness.run();
        harness.get_by_label("New blank project").click();
        harness.run();
        assert_eq!(harness.state().1, Some(Choice::NewBlank { returns: true }));
        // The other way, for this project only (#898).
        harness.get_by_label("New blank project without returns").click();
        harness.run();
        assert_eq!(harness.state().1, Some(Choice::NewBlank { returns: false }));
        harness.get_by_label("Template Beat").click();
        harness.run();
        assert_eq!(harness.state().1, Some(Choice::NewFromTemplate("templates/Beat.suhina".into())));
        harness.get_by_label("Template Groove").click();
        harness.run();
        assert_eq!(harness.state().1, Some(Choice::NewFromTemplate("templates/Groove.suhina".into())));
        harness.get_by_label("Recent Night").click();
        harness.run();
        assert_eq!(harness.state().1, Some(Choice::Open("songs/Night.suhina".into())));
    }

    /// Projects and templates of the same name: each row opens its own (#1229).
    #[test]
    fn rows_of_the_same_name_open_their_own_project() {
        let lists = Lists {
            recent: vec![PathBuf::from("a/Song.suhina"), PathBuf::from("b/Song.suhina")],
            templates: vec![PathBuf::from("templates/Song.suhina"), PathBuf::from("templates/Song.als")],
            templates_folder: "templates".into(),
            ..Lists::default()
        };
        let mut harness = dialog(lists);
        harness.run();
        for (label, at, choice) in [
            ("Recent Song", 0, Choice::Open("a/Song.suhina".into())),
            ("Recent Song", 1, Choice::Open("b/Song.suhina".into())),
            ("Template Song", 0, Choice::NewFromTemplate("templates/Song.suhina".into())),
            ("Template Song", 1, Choice::NewFromTemplate("templates/Song.als".into())),
        ] {
            let mut rows: Vec<_> = harness.query_all_by_label(label).collect();
            assert_eq!(rows.len(), 2, "{label}");
            rows.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
            rows[at].click();
            harness.run();
            assert_eq!(harness.state().1, Some(choice));
        }
    }

    #[test]
    fn a_typed_path_is_opened_and_escape_closes() {
        let mut harness = dialog(Lists::default());
        harness.run();
        harness.get_by_label("Project path").click();
        harness.run();
        harness.get_by_label("Project path").type_text("\"C:/songs/a.als\"");
        harness.run();
        harness.get_by_label("Open the project at the path").click();
        harness.run();
        assert_eq!(harness.state().1, Some(Choice::Open("C:/songs/a.als".into())));
        harness.state_mut().1 = None;
        harness.key_press(Key::Escape);
        harness.run();
        assert_eq!(harness.state().1, Some(Choice::Close));
    }

    #[test]
    fn the_type_field_decides_the_save_names_extension() {
        assert_eq!(
            save_path("songs", "Night drive", SaveFormat::Suhina),
            Some(Path::new("songs").join("Night drive.suhina"))
        );
        assert_eq!(
            save_path("songs", "Night drive.dawproject", SaveFormat::Suhina),
            Some(Path::new("songs").join("Night drive.suhina"))
        );
        assert_eq!(
            save_path("songs", "Night drive", SaveFormat::Dawproject),
            Some(Path::new("songs").join("Night drive.dawproject"))
        );
        assert_eq!(
            save_path("songs", "Night drive.suhina", SaveFormat::Dawproject),
            Some(Path::new("songs").join("Night drive.dawproject"))
        );
        assert_eq!(
            save_path("songs", "Night drive.SUHINA", SaveFormat::Suhina),
            Some(Path::new("songs").join("Night drive.SUHINA"))
        );
        assert_eq!(
            save_path("songs", "Night drive.dawproject", SaveFormat::Dawproject),
            Some(Path::new("songs").join("Night drive.dawproject"))
        );
        assert_eq!(save_path("songs", "a/b", SaveFormat::Suhina), None);
        assert_eq!(save_path("songs", "", SaveFormat::Suhina), None);
        let mut name = "Night drive.dawproject".to_string();
        retarget_name(&mut name, SaveFormat::Suhina);
        assert_eq!(name, "Night drive.suhina");
        let mut plain = "Night drive".to_string();
        retarget_name(&mut plain, SaveFormat::Dawproject);
        assert_eq!(plain, "Night drive");
    }

    #[test]
    fn the_save_prompt_makes_the_path_from_name_and_folder() {
        let prompt = SavePrompt {
            template: false,
            name: String::new(),
            folder: "songs".into(),
            focus: true,
            collect: false,
            format: SaveFormat::Suhina,
            scenes: false,
            replace: None,
        };
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 600.0)).build_ui_state(
            |ui, (prompt, chosen): &mut (SavePrompt, Option<SaveChoice>)| {
                let area = ui.max_rect();
                if let Some(choice) = show_save(ui, area, prompt) {
                    *chosen = Some(choice);
                }
            },
            (prompt, None),
        );
        harness.run();
        // Without a name there is nothing to save.
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(harness.state().1, None);
        harness.get_by_label("Name").click();
        harness.run();
        harness.get_by_label("Name").type_text("Night drive");
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(harness.state().1, Some(SaveChoice::Save(Path::new("songs").join("Night drive.suhina"))));
        harness.get_by_label("Cancel saving").click();
        harness.run();
        assert_eq!(harness.state().1, Some(SaveChoice::Cancel));
    }

    #[test]
    fn the_type_field_saves_a_dawproject() {
        let prompt = SavePrompt {
            template: false,
            name: "Night drive".into(),
            folder: "songs".into(),
            focus: true,
            collect: false,
            format: SaveFormat::Suhina,
            scenes: false,
            replace: None,
        };
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 600.0)).build_ui_state(
            |ui, (prompt, chosen): &mut (SavePrompt, Option<SaveChoice>)| {
                let area = ui.max_rect();
                if let Some(choice) = show_save(ui, area, prompt) {
                    *chosen = Some(choice);
                }
            },
            (prompt, None),
        );
        harness.run();
        harness.get_by_label("Type Suhina project (.suhina)").click();
        harness.run();
        harness.get_by_label("DAWproject (.dawproject)").click();
        harness.run();
        assert_eq!(harness.state().0.format, SaveFormat::Dawproject);
        // The arrangement alone is the default; the session view is for a host that has one.
        assert!(!harness.state().0.scenes);
        harness.get_by_label("Include session view; without it the file holds only the arrangement").click();
        harness.run();
        assert!(harness.state().0.scenes);
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(harness.state().1, Some(SaveChoice::Save(Path::new("songs").join("Night drive.dawproject"))));
    }

    #[test]
    fn an_existing_file_asks_before_it_is_replaced() {
        let dir = std::env::temp_dir().join(format!("suhina-save-replace-{}", std::process::id()));
        let _fresh = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Night drive.suhina");
        std::fs::write(&file, b"already here").unwrap();
        let prompt = SavePrompt {
            template: false,
            name: "Night drive".into(),
            folder: dir.display().to_string(),
            focus: true,
            collect: false,
            format: SaveFormat::Suhina,
            scenes: false,
            replace: None,
        };
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 600.0)).build_ui_state(
            |ui, (prompt, chosen): &mut (SavePrompt, Option<SaveChoice>)| {
                let area = ui.max_rect();
                if let Some(choice) = show_save(ui, area, prompt) {
                    *chosen = Some(choice);
                }
            },
            (prompt, None),
        );
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(harness.state().1, None, "the file is not replaced yet");
        assert_eq!(harness.state().0.replace.as_deref(), Some(file.as_path()));
        // Cancelling the question goes back to the name and folder.
        harness.get_by_label("Cancel replacing").click();
        harness.run();
        assert_eq!(harness.state().0.replace, None);
        assert_eq!(harness.state().1, None);
        harness.get_by_label("Save").click();
        harness.run();
        harness.get_by_label("Replace file").click();
        harness.run();
        assert_eq!(harness.state().1, Some(SaveChoice::Save(file.clone())));
        let _clean = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_offer_of_a_backup_opens_shows_or_ignores_it() {
        for (label, choice) in [
            ("Open the backup", RecoveryChoice::Open),
            ("Show the backup's folder", RecoveryChoice::ShowFolder),
            ("Ignore the backup", RecoveryChoice::Ignore),
            ("Close Backup found", RecoveryChoice::Ignore),
        ] {
            let mut harness =
                Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 600.0)).build_ui_state(
                    |ui, chosen: &mut Option<RecoveryChoice>| {
                        let area = ui.max_rect();
                        if let Some(choice) = show_recovery(ui, area, "Song", "2026-10-15 14:05", true) {
                            *chosen = Some(choice);
                        }
                    },
                    None,
                );
            harness.run();
            harness.get_by_label(label).click();
            harness.run();
            assert_eq!(*harness.state(), Some(choice), "{label}");
        }
    }
}
