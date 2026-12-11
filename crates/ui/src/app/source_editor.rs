// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Faust source editor: a device's `.dsp` text in a dialog, with a small highlighter, Save
//! and reload, and Revert. The file is read and written through `device.faustSource` and
//! `device.setFaustSource`, so the app, the CLI and MCP see the same text.

use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Ui, Vec2};

use crate::app::project_dialog::{self, CloseChoice};
use crate::kit::dialog;
use crate::kit::element::{accent_ink, caption_ink, error_ink, hint_ink, name_ink, value_ink};
use crate::kit::theme::{self, PAD};
use crate::kit::{controls, widgets};

/// What the dialog's buttons chose this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceChoice {
    Save,
    Close,
}

impl CloseChoice for SourceChoice {
    fn close() -> Self {
        Self::Close
    }
}

/// The editor while it is open.
pub(crate) struct SourceEditor {
    pub track: suhina_engine::model::TrackId,
    /// The device path, as the device commands take it.
    pub device: serde_json::Value,
    pub name: String,
    pub path: String,
    /// The text in the field.
    pub text: String,
    /// What the file held when it was opened, for Revert.
    pub original: String,
    pub notice: Option<String>,
    pub error: Option<String>,
    /// A save whose reload is still being watched: the track and device path to ask about.
    pub reload: Option<(suhina_engine::model::TrackId, serde_json::Value)>,
}

/// The device path a command carries (an index, or an index path for a device in a group).
pub(crate) fn device_path(value: &serde_json::Value) -> Option<Vec<usize>> {
    match value {
        serde_json::Value::Number(number) => usize::try_from(number.as_u64()?).ok().map(|index| vec![index]),
        serde_json::Value::Array(items) => items.iter().map(|item| usize::try_from(item.as_u64()?).ok()).collect(),
        _ => None,
    }
}

/// Draws the editor over the window. `None` keeps it open; a choice closes it or saves.
pub(crate) fn show(ui: &Ui, area: Rect, state: &mut SourceEditor) -> Option<SourceChoice> {
    let style = dialog::enter("faust-source");
    crate::kit::floating::area(ui.ctx(), Id::unique("faust-source-dialog"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            let mut styled_ui = style.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            draw(ui, &style, area, state)
        })
        .inner
}

fn draw(
    ui: &mut Ui,
    style: &crate::kit::element::Entered,
    area: Rect,
    state: &mut SourceEditor,
) -> Option<SourceChoice> {
    let mut closed = None;
    let title = format!("Faust source: {}", state.name);
    let content = project_dialog::panel(ui, style, area, Vec2::new(720.0, 560.0), &title, &mut closed);
    let small = theme::ui_font(theme::TEXT_SMALL);
    let path = Rect::from_min_size(content.min, Vec2::new(content.width(), 16.0));
    widgets::text_in(&ui.painter_at(content), path, Align2::LEFT_TOP, &state.path, small, hint_ink());

    let status_height = 18.0;
    let buttons_height = 22.0;
    let body = Rect::from_min_max(
        Pos2::new(content.left(), path.bottom() + PAD / 2.0),
        Pos2::new(content.right(), (content.bottom() - buttons_height - status_height - PAD).max(path.bottom() + 60.0)),
    );
    let mut choice = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        egui::ScrollArea::vertical().id_salt("faust-source-scroll").auto_shrink([false, false]).show(ui, |ui| {
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let colors = Colors::of();
            let mut layouter = move |ui: &Ui, buffer: &dyn egui::TextBuffer, wrap_width: f32| {
                let job = highlight(buffer.as_str(), font.clone(), &colors, wrap_width);
                ui.painter().layout_job(job)
            };
            let response = crate::kit::widgets::text_area(
                ui,
                egui::TextEdit::multiline(&mut state.text)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(24)
                    .layouter(&mut layouter),
            );
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Faust source"));
        });
    });

    let status =
        Rect::from_min_size(Pos2::new(content.left(), body.bottom() + 2.0), Vec2::new(content.width(), status_height));
    let (text, ink) = if let Some(error) = &state.error {
        (error.as_str(), error_ink())
    } else if let Some(notice) = &state.notice {
        (notice.as_str(), hint_ink())
    } else {
        ("", hint_ink())
    };
    if !text.is_empty() {
        widgets::text_in(
            &ui.painter_at(content),
            status,
            Align2::LEFT_TOP,
            text,
            theme::ui_font(theme::TEXT_SMALL),
            ink,
        );
    }

    let buttons = Rect::from_min_size(
        Pos2::new(content.left(), content.bottom() - buttons_height),
        Vec2::new(content.width(), buttons_height),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(buttons), |ui| {
        ui.horizontal(|ui| {
            if controls::button(ui, "Save and reload").clicked() {
                choice = Some(SourceChoice::Save);
            }
            if controls::button(ui, "Revert").clicked() {
                state.text.clone_from(&state.original);
                state.notice = None;
                state.error = None;
            }
            if controls::button(ui, "Close").clicked() {
                choice = Some(SourceChoice::Close);
            }
        });
    });
    closed.or(choice)
}

/// The colors the highlighter gives the language: the plain text and its comments, strings,
/// numbers, keywords, a `declare`'s key and operators, from the theme.
#[derive(Debug, Clone, Copy)]
struct Colors {
    plain: Color32,
    comment: Color32,
    string: Color32,
    number: Color32,
    keyword: Color32,
    declaration: Color32,
    operator: Color32,
}

impl Colors {
    fn of() -> Self {
        Self {
            plain: name_ink(),
            comment: hint_ink(),
            // Strings and keywords take the accent, numbers the value color: a theme keeps them
            // apart from the text, so the highlighter reads even in a dialog.
            string: accent_ink(),
            number: value_ink(),
            keyword: accent_ink(),
            declaration: caption_ink(),
            operator: hint_ink(),
        }
    }
}

/// A Faust program as a highlighted layout. A lexical highlighter: comments, strings, numbers,
/// keywords, the key after `declare`, and operators; everything else is plain. It never changes
/// the text, so the cursor and selections keep their places.
fn highlight(text: &str, font: FontId, colors: &Colors, wrap_width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let mut push = |part: &str, color: Color32| {
        job.append(part, 0.0, TextFormat { font_id: font.clone(), color, ..Default::default() });
    };
    let mut at = 0usize;
    let mut after_declare = false;
    while at < text.len() {
        let rest = &text[at..];
        let Some(ch) = rest.chars().next() else { break };
        let len = ch.len_utf8();
        if ch == '/' && rest.starts_with("//") {
            let end = rest.find('\n').map_or(text.len(), |newline| at + newline);
            push(&text[at..end], colors.comment);
            at = end;
            after_declare = false;
        } else if ch == '/' && rest.starts_with("/*") {
            let end = rest[2..].find("*/").map_or(text.len(), |close| at + 2 + close + 2);
            push(&text[at..end], colors.comment);
            at = end;
            after_declare = false;
        } else if ch == '"' {
            let mut end = at + 1;
            while end < text.len() {
                let Some(inner) = text[end..].chars().next() else { break };
                if inner == '\\' {
                    end += inner.len_utf8();
                    if let Some(escaped) = text[end..].chars().next() {
                        end += escaped.len_utf8();
                    }
                } else if inner == '"' {
                    end += inner.len_utf8();
                    break;
                } else {
                    end += inner.len_utf8();
                }
            }
            push(&text[at..end], colors.string);
            at = end;
            after_declare = false;
        } else if ch.is_ascii_digit() || (ch == '.' && rest.chars().nth(1).is_some_and(|next| next.is_ascii_digit())) {
            let mut end = at;
            while end < text.len() {
                let Some(inner) = text[end..].chars().next() else { break };
                if inner.is_ascii_digit() || inner == '.' {
                    end += inner.len_utf8();
                } else {
                    break;
                }
            }
            push(&text[at..end], colors.number);
            at = end;
            after_declare = false;
        } else if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let mut end = at;
            while end < text.len() {
                let Some(inner) = text[end..].chars().next() else { break };
                if inner.is_ascii_alphanumeric() || inner == '_' || inner == '$' {
                    end += inner.len_utf8();
                } else {
                    break;
                }
            }
            let word = &text[at..end];
            if word == "declare" {
                push(word, colors.keyword);
                after_declare = true;
            } else if after_declare {
                push(word, colors.declaration);
                after_declare = false;
            } else {
                push(word, if keyword(word) { colors.keyword } else { colors.plain });
            }
            at = end;
        } else if "=:+-*/^~@!?;(),<>".contains(ch) {
            push(&text[at..at + len], colors.operator);
            at += len;
        } else {
            push(&text[at..at + len], colors.plain);
            at += len;
        }
    }
    job
}

/// The words of the Faust language, not the names of its libraries.
fn keyword(word: &str) -> bool {
    matches!(
        word,
        "declare"
            | "import"
            | "process"
            | "with"
            | "letrec"
            | "case"
            | "environment"
            | "library"
            | "component"
            | "waveform"
            | "route"
            | "inputs"
            | "outputs"
            | "soundfile"
            | "par"
            | "seq"
            | "sum"
            | "prod"
            | "effect"
            | "instrument"
            | "midi"
            | "control"
            | "enable"
            | "define"
            | "undefine"
            | "if"
            | "else"
            | "when"
            | "lambda"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_editor_shows_its_source_and_buttons() {
        use egui_kittest::kittest::Queryable;
        let state = SourceEditor {
            track: suhina_engine::model::TrackId(1),
            device: serde_json::json!(0),
            name: "gain".into(),
            path: "/tmp/gain.dsp".into(),
            text: "process = _ * 0.5;\n".into(),
            original: "process = _ * 0.5;\n".into(),
            notice: None,
            error: None,
            reload: None,
        };
        let mut harness = egui_kittest::Harness::builder().with_size(Vec2::new(900.0, 700.0)).build_ui_state(
            |ui, state: &mut SourceEditor| {
                let area = ui.max_rect();
                show(ui, area, state);
            },
            state,
        );
        harness.run();
        assert!(harness.query_by_label("Save and reload").is_some());
        assert!(harness.query_by_label("Revert").is_some());
    }

    #[test]
    fn a_faust_source_is_highlighted_without_changing_its_text() {
        let colors = Colors {
            plain: Color32::WHITE,
            comment: Color32::GRAY,
            string: Color32::GREEN,
            number: Color32::RED,
            keyword: Color32::BLUE,
            declaration: Color32::YELLOW,
            operator: Color32::LIGHT_GRAY,
        };
        let source = "declare role \"instrument\"; // a note\nfreq = 440;\n";
        let job = highlight(source, FontId::monospace(12.0), &colors, 100.0);
        assert_eq!(job.text, source);
        let color_at = |needle: &str| {
            let at = job.text.find(needle).unwrap_or_default();
            job.sections
                .iter()
                .find(|section| section.byte_range.start.0 <= at && at < section.byte_range.end.0)
                .map(|section| section.format.color)
        };
        assert_eq!(color_at("declare"), Some(colors.keyword));
        assert_eq!(color_at("role"), Some(colors.declaration));
        assert_eq!(color_at("instrument"), Some(colors.string));
        assert_eq!(color_at("// a note"), Some(colors.comment));
        assert_eq!(color_at("440"), Some(colors.number));
        assert_eq!(color_at("="), Some(colors.operator));
    }
}
