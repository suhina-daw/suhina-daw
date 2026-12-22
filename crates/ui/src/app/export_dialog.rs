// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! File › Export…: renders the mix to the audio file the user chose — the basic dialog of
//! [`docs/spec/export.md`](../../docs/spec/export.md) › In the app: the file (typed or
//! browsed), the format, the sample rate, the depth, normalize, dither and overwrite. The
//! export itself is the shared `project.export` command, so the dialog only gathers its
//! params; the source and range of the render matrix are the slices after this one.

use std::path::Path;

use egui::{Align2, Id, Key, Pos2, Rect, Sense, Ui, Vec2};
use serde_json::{Value, json};
use suhina_session::{ExportProgressSnapshot, ExportStage};

use crate::app::project_dialog::{BUTTON, CloseChoice, LINE, SAVE_WIDTH, panel};
use crate::kit::dialog;
use crate::kit::theme::{self, PAD};
use crate::kit::widgets::{self, button};

/// The formats the dialog offers, in its order; `From the file name` leaves `format` out, so
/// the file name's extension decides, as the command does.
const FORMATS: [(&str, Option<&str>); 5] = [
    ("From the file name", None),
    ("WAV", Some("wav")),
    ("FLAC", Some("flac")),
    ("Ogg Vorbis", Some("ogg")),
    ("MP3", Some("mp3")),
];

/// The sample rates the dialog offers, in hertz.
const SAMPLE_RATES: [u64; 4] = [44_100, 48_000, 88_200, 96_000];

/// The rates the MP3 encoder writes: MPEG 1's 32, 44.1 and 48 kHz.
const MP3_SAMPLE_RATES: [u64; 3] = [32_000, 44_100, 48_000];

/// The depths the dialog offers, with the words the command knows.
const DEPTHS: [(&str, &str); 3] = [("32-bit float", "32f"), ("24-bit PCM", "24"), ("16-bit PCM", "16")];

/// The MP3 rates the dialog offers, with the words the command knows: the constant ones in
/// kbps and the two variable qualities, V0 the best and V2 the well-used middle.
const MP3_RATES: [(&str, &str); 6] = [
    ("320 kbps", "320"),
    ("256 kbps", "256"),
    ("192 kbps", "192"),
    ("128 kbps", "128"),
    ("VBR V0", "v0"),
    ("VBR V2", "v2"),
];

/// How tall the progress bar is, and the room its row adds to the dialog while an export runs.
const PROGRESS_BAR: f32 = 4.0;
const PROGRESS_ROW: f32 = PROGRESS_BAR + 6.0;

/// What the export dialog keeps between frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportDialog {
    /// The file to write, as text; Browse… fills it from the system's dialog.
    pub path: String,
    /// An index into [`FORMATS`].
    pub format: usize,
    /// The sample rate chosen, in hertz. Kept as the rate, not as a place in a list, so a
    /// format whose list is another (mp3's) keeps it where it can and comes back to it after.
    pub rate: u64,
    /// An index into [`MP3_RATES`].
    pub mp3_rate: usize,
    /// An index into [`DEPTHS`].
    pub depth: usize,
    pub normalize: bool,
    pub dither: bool,
    pub overwrite: bool,
    /// The export is running on its worker: the dialog shows its progress, with Cancel and
    /// Continue in background.
    pub busy: bool,
    /// The export's state reads are being gathered over the frames before its worker starts:
    /// the progress shows Preparing, Continue in background hides the dialog while the gather
    /// goes on, and Cancel (or the close button) cancels the gather.
    pub gathering: bool,
    /// How far the running export got; only meaningful while `busy`.
    pub progress: ExportProgressSnapshot,
    /// The file field takes the keys when the dialog appears.
    pub focus: bool,
}

impl ExportDialog {
    /// A dialog for `path`, whose extension decides the format until the user picks one.
    pub fn new(path: std::path::PathBuf) -> Self {
        Self {
            path: path.display().to_string(),
            format: 0,
            rate: 48_000,
            mp3_rate: 0,
            depth: 0,
            normalize: false,
            // The command's and the spec's default: dither is on for a reduced depth, and the
            // checkbox only shows where it applies.
            dither: true,
            overwrite: false,
            busy: false,
            gathering: false,
            progress: ExportProgressSnapshot::default(),
            focus: true,
        }
    }

    /// The format the export will run as: the one chosen, else the file name's extension's;
    /// none when neither names one the command knows.
    fn resolved_format(&self) -> Option<&'static str> {
        if let Some((_, Some(name))) = FORMATS.get(self.format) {
            return Some(name);
        }
        let ext = Path::new(self.path.trim()).extension()?.to_str()?.to_ascii_lowercase();
        ["wav", "flac", "ogg", "mp3"].into_iter().find(|known| *known == ext.as_str())
    }

    /// The sample rates offered for the format: MP3 takes the rates its encoder writes, the
    /// others the dialog's own list.
    fn rates(&self) -> &'static [u64] {
        if self.resolved_format() == Some("mp3") { &MP3_SAMPLE_RATES } else { &SAMPLE_RATES }
    }

    /// The rate the export runs at: the one chosen when the format's list has it, else the
    /// list's nearest (the lower on a tie), so 96 000 becomes mp3's 48 000.
    fn sample_rate(&self) -> u64 {
        let rates = self.rates();
        if rates.contains(&self.rate) {
            return self.rate;
        }
        rates.iter().copied().min_by_key(|hz| hz.abs_diff(self.rate)).unwrap_or(48_000)
    }

    /// The depth the export will run at, when the format takes one: ogg and mp3 do not.
    fn resolved_depth(&self) -> Option<&'static str> {
        match self.resolved_format() {
            Some("ogg") | Some("mp3") => None,
            _ => Some(DEPTHS[self.depth].1),
        }
    }

    /// Whether the depth reduces the mix to PCM, so dither applies and is asked for.
    fn dither_applies(&self) -> bool {
        self.resolved_depth().is_some_and(|depth| depth != "32f")
    }

    /// A file picked from the system's dialog: the file field takes it, and the format and the
    /// depth follow the picked file's extension, the way the Format row's own choice would —
    /// the picked file names the format, and a flac cannot take the float depth (the command's
    /// own default for it is 24). An extension neither the format row nor the command knows
    /// leaves both as they stand, for the command to refuse in its own words.
    pub fn accept_pick(&mut self, path: &Path) {
        self.path = path.display().to_string();
        let Some(ext) = Path::new(&self.path).extension().and_then(|ext| ext.to_str()) else { return };
        let ext = ext.to_ascii_lowercase();
        let Some((index, _)) = FORMATS.iter().enumerate().find(|(_, (_, known))| *known == Some(ext.as_str())) else {
            return;
        };
        self.format = index;
        if ext == "flac" && self.depth == 0 {
            self.depth = 1;
        }
    }

    /// Why the export would be refused as the settings stand, shown in the dialog's note
    /// before the click; the command refuses with its own texts.
    fn refusal(&self) -> Option<&'static str> {
        if self.resolved_format() == Some("flac") && self.depth == 0 {
            return Some("flac is written at 24 or 16 bits, not 32f");
        }
        None
    }

    /// The job the dialog's settings make, when the file is named at all.
    fn job(&self) -> Option<ExportJob> {
        let path = Path::new(self.path.trim());
        (!path.as_os_str().is_empty()).then(|| ExportJob {
            path: path.to_path_buf(),
            format: FORMATS[self.format].1,
            sample_rate: self.sample_rate(),
            bit_depth: self.resolved_depth(),
            mp3_rate: (self.resolved_format() == Some("mp3")).then(|| MP3_RATES[self.mp3_rate].1),
            normalize: self.normalize,
            // Asked for only when the depth takes it; left out, the command's default is the
            // same: on for a reduced depth, off at 32f.
            dither: self.dither_applies().then_some(self.dither),
            overwrite: self.overwrite,
        })
    }
}

/// The export the dialog gathered: the pieces `project.export` takes, with the ones its own
/// defaults already carry left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportJob {
    pub path: std::path::PathBuf,
    pub format: Option<&'static str>,
    pub sample_rate: u64,
    pub bit_depth: Option<&'static str>,
    /// The MP3 rate, asked for only with mp3.
    pub mp3_rate: Option<&'static str>,
    pub normalize: bool,
    /// `Some(checked)` when the depth takes dither, `None` where the command takes no `dither`.
    pub dither: Option<bool>,
    pub overwrite: bool,
}

impl ExportJob {
    /// The command's params.
    pub fn params(&self) -> Value {
        let mut params = json!({
            "path": self.path.display().to_string(),
            "sampleRate": self.sample_rate,
        });
        if let Some(format) = self.format {
            params["format"] = json!(format);
        }
        if let Some(rate) = self.mp3_rate {
            params["mp3Rate"] = json!(rate);
        }
        if let Some(depth) = self.bit_depth {
            params["bitDepth"] = json!(depth);
        }
        if let Some(dither) = self.dither {
            params["dither"] = json!(dither);
        }
        if self.normalize {
            params["normalize"] = json!(true);
        }
        if self.overwrite {
            params["overwrite"] = json!(true);
        }
        params
    }
}

/// What the user did with the export dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportChoice {
    /// Export with the settings the dialog shows.
    Export(ExportJob),
    /// Browse… beside the file: the system's dialog for it; the dialog stays.
    Browse,
    /// Cancel the running export (or close an idle dialog).
    Cancel,
    /// Continue the running export in the background: the dialog closes and the worker goes on.
    Background,
}

impl CloseChoice for ExportChoice {
    fn close() -> Self {
        ExportChoice::Cancel
    }
}

/// Draws the export dialog over `area`. Returns what was chosen, or `None` while it stays open.
pub fn show_export(ui: &Ui, area: Rect, state: &mut ExportDialog) -> Option<ExportChoice> {
    let style_class = dialog::enter("export");
    crate::kit::floating::area(ui.ctx(), Id::unique("export-dialog"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            // The sheet's generic `button` and `text-input` rules reach the dialog's own widgets.
            let mut styled_ui = style_class.ui(ui);
            let ui = &mut *styled_ui;
            ui.set_min_size(area.size());
            draw_export(ui, &style_class, area, state)
        })
        .inner
}

fn draw_export(
    ui: &mut Ui,
    dialog: &crate::kit::element::Entered,
    area: Rect,
    state: &mut ExportDialog,
) -> Option<ExportChoice> {
    let mut closed: Option<ExportChoice> = None;
    // Title row, then file, format, rate, depth, the mp3 rate when the format is mp3, the
    // checkboxes, the note (and the progress bar while an export runs), and the buttons.
    let mp3 = state.resolved_format() == Some("mp3");
    let busy = state.busy;
    let enabled = !busy;
    let mut rows = if mp3 { 7.0 * LINE + LINE + 4.0 } else { 7.0 * LINE };
    if busy {
        rows += PROGRESS_ROW;
    }
    let size = Vec2::new(SAVE_WIDTH, rows + PAD + dialog::BUTTON_HEIGHT);
    let panel = panel(ui, dialog, area, size, "Export audio", &mut closed);
    let painter = ui.painter_at(area);
    let small = theme::ui_font(theme::TEXT_SMALL);
    let label_width = 76.0;
    let mut y = panel.top();
    let mut entered = false;
    let (caption, hint, fault) =
        (crate::kit::element::caption_ink(), crate::kit::element::hint_ink(), crate::kit::element::error_ink());

    // The file, with Browse… beside it.
    let file_row = Rect::from_min_size(Pos2::new(panel.left(), y), Vec2::new(panel.width(), LINE));
    widgets::text_in(&painter, file_row, Align2::LEFT_CENTER, "File", small.clone(), caption);
    let browse =
        Rect::from_min_size(Pos2::new(file_row.right() - 64.0, file_row.top() + 1.0), Vec2::new(64.0, BUTTON.y));
    let browse_cell = widgets::cell(ui, browse, enabled);
    let browse_clicked = button(&browse_cell, &painter, browse, "Browse…", "Browse for the file to export to");
    let input = Rect::from_min_max(
        Pos2::new(file_row.left() + label_width, file_row.top()),
        Pos2::new(browse.left() - 4.0, file_row.bottom()),
    );
    let focus = std::mem::take(&mut state.focus);
    let mut file_cell = widgets::cell(ui, input, enabled);
    let edit = file_cell.put(input, egui::TextEdit::singleline(&mut state.path).font(small.clone()));
    edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, enabled, "File to export to"));
    if focus && enabled {
        edit.request_focus();
    }
    entered |= enabled && edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    y += LINE + 4.0;

    // A label on the left; the widget goes over the rest of the row, in a scoped `Ui`.
    let label_row = |y: &mut f32, label: &str| {
        let whole = Rect::from_min_size(Pos2::new(panel.left(), *y), Vec2::new(panel.width(), LINE));
        widgets::text_in(&painter, whole, Align2::LEFT_CENTER, label, small.clone(), caption);
        let widget = Rect::from_min_max(
            Pos2::new(whole.left() + label_width, whole.top() + 1.0),
            Pos2::new(whole.left() + label_width + 170.0, whole.bottom() - 1.0),
        );
        *y += LINE + 4.0;
        widget
    };

    // The format, whose choice decides the depth's and dither's rows.
    let format_at = label_row(&mut y, "Format");
    let shown = FORMATS[state.format].0;
    ui.scope_builder(egui::UiBuilder::new().max_rect(format_at), |ui| {
        if !enabled {
            ui.disable();
        }
        let response = widgets::combo_box(
            ui,
            egui::ComboBox::from_id_salt("export-format")
                .selected_text(egui::RichText::new(shown).font(small.clone()))
                .width(170.0),
            |ui| {
                for (index, (name, ext)) in FORMATS.iter().enumerate() {
                    if enabled && crate::kit::menu::item(ui, name, state.format == index).clicked() {
                        ui.close();
                        state.format = index;
                        // The file name follows the choice, as the spec's dialog does; from
                        // the file name it does not touch it. And flac cannot take the float
                        // depth: the command's own default for it is 24.
                        if let Some(ext) = ext.as_deref() {
                            state.path = with_extension(&state.path, ext);
                            if ext == "flac" && state.depth == 0 {
                                state.depth = 1;
                            }
                        }
                    }
                }
            },
        )
        .response;
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, enabled, format!("Format {shown}")));
    });

    // The sample rate; mp3 offers the rates its encoder writes.
    let rate_at = label_row(&mut y, "Sample rate");
    let rates = state.rates();
    let rate = state.sample_rate();
    let rate_shown = format!("{rate} Hz");
    let mut chosen_rate = state.rate;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rate_at), |ui| {
        if !enabled {
            ui.disable();
        }
        let response = widgets::combo_box(
            ui,
            egui::ComboBox::from_id_salt("export-rate")
                .selected_text(egui::RichText::new(&rate_shown).font(small.clone()))
                .width(170.0),
            |ui| {
                for hz in rates {
                    if enabled && crate::kit::menu::item(ui, &format!("{hz} Hz"), rate == *hz).clicked() {
                        chosen_rate = *hz;
                        ui.close();
                    }
                }
            },
        )
        .response;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::ComboBox, enabled, format!("Sample rate {rate_shown}"))
        });
    });
    state.rate = chosen_rate;

    // The depth; ogg and mp3 take none, so their row says why and holds nothing.
    let depth_at = label_row(&mut y, "Bit depth");
    let depth = DEPTHS[state.depth];
    if let Some(format) = state.resolved_format()
        && matches!(format, "ogg" | "mp3")
    {
        let why = if format == "mp3" { "mp3 takes no bit depth" } else { "ogg takes no bit depth" };
        widgets::text_in(&painter, depth_at, Align2::LEFT_CENTER, why, small.clone(), hint);
    } else {
        let depth_shown = depth.0;
        let mut chosen_depth = state.depth;
        ui.scope_builder(egui::UiBuilder::new().max_rect(depth_at), |ui| {
            if !enabled {
                ui.disable();
            }
            let response = widgets::combo_box(
                ui,
                egui::ComboBox::from_id_salt("export-depth")
                    .selected_text(egui::RichText::new(depth_shown).font(small.clone()))
                    .width(170.0),
                |ui| {
                    for (index, (name, _)) in DEPTHS.iter().enumerate() {
                        if enabled && crate::kit::menu::item(ui, name, state.depth == index).clicked() {
                            chosen_depth = index;
                            ui.close();
                        }
                    }
                },
            )
            .response;
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ComboBox, enabled, format!("Bit depth {depth_shown}"))
            });
        });
        state.depth = chosen_depth;
    }

    // The mp3 rate: the constant bitrates and the two variable qualities, only with mp3.
    if mp3 {
        let mp3_at = label_row(&mut y, "MP3 rate");
        let mp3_shown = MP3_RATES[state.mp3_rate.min(MP3_RATES.len() - 1)].0;
        let mut chosen_mp3 = state.mp3_rate;
        ui.scope_builder(egui::UiBuilder::new().max_rect(mp3_at), |ui| {
            if !enabled {
                ui.disable();
            }
            let response = widgets::combo_box(
                ui,
                egui::ComboBox::from_id_salt("export-mp3-rate")
                    .selected_text(egui::RichText::new(mp3_shown).font(small.clone()))
                    .width(170.0),
                |ui| {
                    for (index, (name, _)) in MP3_RATES.iter().enumerate() {
                        if enabled && crate::kit::menu::item(ui, name, state.mp3_rate == index).clicked() {
                            chosen_mp3 = index;
                            ui.close();
                        }
                    }
                },
            )
            .response;
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ComboBox, enabled, format!("MP3 rate {mp3_shown}"))
            });
        });
        state.mp3_rate = chosen_mp3;
    }

    // Normalize, dither and overwrite on one row; dither grays out where the depth takes none.
    let checks = Rect::from_min_size(Pos2::new(panel.left(), y), Vec2::new(panel.width(), LINE));
    let at = |left: f32, width: f32| {
        Rect::from_min_size(Pos2::new(checks.left() + left, checks.top() + 1.0), Vec2::new(width, LINE - 2.0))
    };
    let check = |ui: &mut Ui, rect: Rect, label: (&str, &str), on: bool, enabled: bool| {
        let cell = widgets::cell(ui, rect, enabled);
        crate::kit::widgets::check_box_named(
            &cell,
            &painter,
            rect,
            egui::Id::unique(("export-check", label.0)),
            label,
            on,
        )
        .clicked()
    };
    if check(ui, at(0.0, 96.0), ("Normalize", "Normalize"), state.normalize, enabled) {
        state.normalize = !state.normalize;
    }
    let dither_applies = state.dither_applies();
    let dither_label = if dither_applies { "Dither" } else { "Dither does not apply" };
    if check(ui, at(100.0, 84.0), ("Dither", dither_label), dither_applies && state.dither, dither_applies && enabled) {
        state.dither = !state.dither;
    }
    if check(ui, at(188.0, 120.0), ("Overwrite", "Overwrite"), state.overwrite, enabled) {
        state.overwrite = !state.overwrite;
    }
    y += LINE + 8.0;

    // What the export will run as, or why it will not; while it runs, how far it got.
    let note = Rect::from_min_size(Pos2::new(panel.left(), y), Vec2::new(panel.width(), LINE));
    let path = Path::new(state.path.trim());
    let empty = path.as_os_str().is_empty();
    let (text, color, fraction) = if state.busy {
        let (text, fraction) = busy_text(state);
        (text, hint, Some(fraction))
    } else if let Some(said) = state.refusal().filter(|_| !empty) {
        (said.to_string(), fault, None)
    } else if empty {
        ("Name the file to write".to_string(), hint, None)
    } else if state.resolved_format().is_none() {
        ("The file name decides: .wav, .flac, .ogg or .mp3".to_string(), hint, None)
    } else if path.exists() && !state.overwrite {
        (format!("{} is there already; overwrite replaces it", path.display()), fault, None)
    } else {
        let format = state.resolved_format().unwrap_or_default();
        let rate = state.sample_rate();
        let what = if state.resolved_depth().is_some() {
            format!(", {}", DEPTHS[state.depth].0)
        } else if format == "mp3" {
            format!(", {}", MP3_RATES[state.mp3_rate].0)
        } else {
            String::new()
        };
        (format!("{} at {} Hz{}", format.to_uppercase(), rate, what), hint, None)
    };
    widgets::text_in(&painter, note, Align2::LEFT_CENTER, &text, small, color);
    let note_response = ui.interact(note, Id::unique("export-note"), Sense::hover());
    note_response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
    if let Some(fraction) = fraction {
        let fraction = fraction.clamp(0.0, 1.0);
        let bar =
            Rect::from_min_size(Pos2::new(panel.left(), note.bottom() + 2.0), Vec2::new(panel.width(), PROGRESS_BAR));
        let percent = (fraction * 100.0).floor() as u32;
        let response = ui.interact(bar, Id::unique("export-progress"), Sense::hover());
        response.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, "Export progress");
            info.value = Some(f64::from(percent));
            info
        });
        // `progress` (its background and radius) and `progress-fill` (its background) style the bar.
        let track = crate::kit::element::PROGRESS.enter();
        let radius = track.radius_or(0.0);
        painter.rect_filled(bar, radius, track.background());
        let fill = crate::kit::element::PROGRESS_FILL.enter().background();
        painter.rect_filled(
            Rect::from_min_size(bar.min, Vec2::new(bar.width() * fraction, PROGRESS_BAR)),
            radius,
            fill,
        );
        drop(track);
    }

    // While the export runs the dialog offers Cancel and Continue in background; an idle form
    // offers Cancel and Export instead.
    let mut buttons = vec![dialog::Action::new("Cancel", "Cancel exporting")];
    if state.busy {
        buttons.push(dialog::Action::new("Continue in background", "Continue in background").wide(150.0));
    } else {
        buttons.push(dialog::Action::new("Export", "Export the mix to the file"));
    }
    let clicked = dialog::actions(ui, &painter, panel, &buttons).and_then(|index| buttons.get(index)).map(|b| b.text);
    if clicked == Some("Continue in background") {
        return Some(ExportChoice::Background);
    }
    if clicked == Some("Cancel") {
        return Some(ExportChoice::Cancel);
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        // Escape while a rendering export runs hides the dialog like Continue in background;
        // while its states are gathered (or idle) it cancels, as the close button does.
        return Some(if state.busy && !state.gathering { ExportChoice::Background } else { ExportChoice::Cancel });
    }
    if closed.is_some() {
        // The close button over a rendering export continues in the background (the worker goes
        // on); over a gathering export or an idle form it cancels/closes.
        return Some(if state.busy && !state.gathering { ExportChoice::Background } else { ExportChoice::Cancel });
    }
    if browse_clicked {
        return Some(ExportChoice::Browse);
    }
    if state.busy {
        return None;
    }
    let chosen = state.job().filter(|_| clicked == Some("Export") || entered);
    chosen.map(ExportChoice::Export)
}

/// The line the dialog shows while an export runs, with the bar's fraction: Preparing… before
/// the render knows its length, the rendered percentage while it renders, and the encoded
/// percentage while the file is written.
fn busy_text(state: &ExportDialog) -> (String, f32) {
    if state.gathering {
        return ("Exporting…".to_string(), 0.0);
    }
    let snapshot = state.progress;
    let fraction = snapshot.fraction().clamp(0.0, 1.0);
    let text = match snapshot.stage {
        ExportStage::Preparing => "Exporting…".to_string(),
        ExportStage::Rendering => format!("Exporting… rendering {}%", snapshot.percent()),
        ExportStage::Encoding => format!("Exporting… encoding {}%", snapshot.percent()),
        ExportStage::Finished => "Exporting… 100%".to_string(),
    };
    (text, fraction)
}

/// `path` with its extension swapped for `ext`, keeping the folder and the rest of the name —
/// the text the user sees stays theirs, its separators included (a rebuild through `Path` would
/// swap them for this platform's own, showing a Windows path differently than it went in); a
/// path with no file name ("", "/", a folder's own, ".") stays as it is.
fn with_extension(path: &str, ext: &str) -> String {
    let path = path.trim();
    // The file's part starts after the last separator of either kind.
    let file_at = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let file = &path[file_at..];
    if file.is_empty() {
        return path.to_string();
    }
    match file.rfind('.') {
        Some(dot) if !file[..dot].chars().all(|c| c == '.') => format!("{}.{}", &path[..file_at + dot], ext),
        Some(_) => path.to_string(), // ".", "..": no stem to keep an extension off.
        None => format!("{path}.{ext}"),
    }
}

#[cfg(test)]
#[path = "export_dialog_tests.rs"]
mod tests;
