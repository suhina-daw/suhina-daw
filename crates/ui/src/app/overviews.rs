// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The right end of the status bar (`docs/spec/status-bar.md`): a small picture of the clip and of
//! the device chain, each with a button that shows it in the detail area, and the mixer's button
//! with the menu of what its strips show.

use super::*;
use crate::detail::audio_editor;
use crate::detail::detail_view::{ChainPanel, ChainShown, DeviceAt, Showing};
use crate::kit::element::{BAR_ITEM, BUTTON, Checked, DEVICE_ROW, Entered};
use crate::kit::native_css::row::Item;
use crate::kit::waveform;

/// How wide the parts are, in points.
const ARROW: f32 = 18.0;
const CLIP: f32 = 150.0;
const CHAIN: f32 = 130.0;
const NAME: f32 = 84.0;
const MIXER: f32 = 24.0;
const OPTIONS: f32 = 14.0;
const GAP: f32 = 4.0;
/// The bar shows the pictures from this width up: the messages need the rest.
const PICTURES_AT: f32 = 860.0;

/// What the clip's picture is drawn from, kept until the project or the clip changes.
struct ClipPicture {
    of: (Option<ProjectId>, u64, ClipRef),
    color: egui::Color32,
    kind: Kind,
}

enum Kind {
    /// Each note's start and end along the picture and its height from the bottom, all 0 to 1.
    Notes(Vec<[f32; 3]>),
    Audio(Box<audio_editor::AudioClip>),
}

/// What the status bar's pictures keep between frames.
#[derive(Default)]
pub(super) struct Overviews {
    clip: Option<ClipPicture>,
    /// How far from its left edge the frame in a picture was taken, as a part of the picture.
    grab: f32,
}

/// Which of the status bar's items a rect is for.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Part {
    Clip,
    Devices,
    Mixer,
}

impl App {
    /// The items at the right end of a status bar `width` wide.
    pub(super) fn overview_items(&self, width: f32) -> Vec<(Part, Item)> {
        let item = |name, width| Item::named("bar-item", name).width(width);
        let mut items = Vec::new();
        if width >= PICTURES_AT {
            items.push((Part::Clip, item("status-clip", ARROW + CLIP)));
            items.push((Part::Devices, item("status-devices", ARROW + NAME + GAP + CHAIN)));
        }
        items.push((Part::Mixer, item("status-mixer", MIXER + OPTIONS)));
        items
    }

    /// Draws `part` in `rect`, its item's whole box.
    pub(super) fn overview(&mut self, ui: &mut Ui, painter: &egui::Painter, part: Part, rect: Rect) {
        let name = match part {
            Part::Clip => "status-clip",
            Part::Devices => "status-devices",
            Part::Mixer => "status-mixer",
        };
        let item = BAR_ITEM.id(name).attribute("kind", name).enter();
        let content = item.paint(painter, rect).content.shrink2(Vec2::new(0.0, 2.0));
        match part {
            Part::Clip => self.clip_overview(ui, painter, content),
            Part::Devices => {
                self.chain_overview(ui, painter, content, item.color_or(theme::text_on(item.background())))
            }
            Part::Mixer => self.mixer_buttons(ui, painter, content),
        }
    }

    /// Whether the detail area shows `showing` now.
    fn detail_shows(&self, showing: Showing) -> bool {
        self.detail_open && self.detail_showing == showing
    }

    /// Shows the clip's editor or the track's devices in the detail area, or, where it shows
    /// already and this `toggles`, hides the area.
    fn overview_shows(&mut self, showing: Showing, toggles: bool) {
        if self.detail_shows(showing) {
            if toggles {
                self.hide_editor();
            }
        } else {
            self.show_editor();
            self.detail_showing = showing;
            self.track_devices = showing == Showing::Devices;
            self.clip_opened |= showing == Showing::Clip;
        }
        self.detail_redraw = true;
    }

    /// The button with an arrow before a picture, lit while the detail area shows what it is of.
    fn overview_arrow(&mut self, ui: &Ui, painter: &egui::Painter, rect: Rect, showing: Showing) {
        let on = self.detail_shows(showing);
        let (name, what) = match showing {
            Showing::Clip => ("clip-view-toggle", "the clip view"),
            Showing::Devices => ("device-view-toggle", "the device view"),
        };
        let label = format!("{} {what}", if on { "Hide" } else { "Show" });
        let response = widgets::button_area(ui, rect, Id::unique(name), &label).on_hover_text(&label);
        let lit = widgets::lit_toggle(ui, &response, BUTTON.id(name), &[Checked], on);
        let (fill, ink) = lit.colors();
        widgets::toggle_surface(painter, rect, &lit.el, &response, fill, lit.toggle.image(lit.lit), 2.0);
        let up = if on { -1.0 } else { 1.0 };
        let point = |x: f32, y: f32| rect.center() + Vec2::new(x, y * up);
        let arrow = vec![point(-3.5, 2.0), point(3.5, 2.0), point(0.0, -2.5)];
        painter.add(egui::Shape::convex_polygon(arrow, ink, egui::Stroke::NONE));
        if response.clicked() {
            self.overview_shows(showing, true);
        }
    }

    fn clip_overview(&mut self, ui: &Ui, painter: &egui::Painter, rect: Rect) {
        let (arrow, picture) = rect.split_left_right_at_x(rect.left() + ARROW - GAP / 2.0);
        self.overview_arrow(ui, painter, arrow, Showing::Clip);
        let picture = picture.with_min_x(picture.left() + GAP / 2.0);
        self.read_clip();
        let shown = self.detail_shows(Showing::Clip);
        let response = ui.interact(picture, Id::unique("clip-overview"), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Clip overview"));
        let well = picture_box(painter, picture);
        let Some(clip) = &self.overviews.clip else { return };
        let inside = picture.shrink(2.0);
        let painter = painter.with_clip_rect(inside.intersect(painter.clip_rect()));
        let ink = motion::mix(well, clip.color, 0.85);
        let part = match &clip.kind {
            Kind::Notes(notes) => {
                for [from, to, height] in notes {
                    let x = |part: f32| inside.left() + inside.width() * part;
                    let y = inside.bottom() - 1.0 - (inside.height() - 2.0) * height;
                    let mark = Rect::from_x_y_ranges(x(*from)..=x(*to).max(x(*from) + 1.0), y - 0.5..=y + 1.0);
                    painter.rect_filled(mark, 0.0, ink);
                }
                self.piano_roll.shown_part()
            }
            Kind::Audio(clip) => {
                if let Some(peaks) = self.waveforms.get(&clip.view.file) {
                    let view = audio_editor::readable(&clip.view);
                    let seconds = peaks.frames as f64 / f64::from(peaks.sample_rate.max(1));
                    let (first, last) = (audio_editor::beat_at(&view, 0.0), audio_editor::beat_at(&view, seconds));
                    let count = inside.width().ceil().max(1.0);
                    let at = |x: f32| audio_editor::seconds_at(&view, first + (last - first) * f64::from(x / count));
                    let columns: Vec<waveform::Column> = (0..count as usize)
                        .map(|i| {
                            let x = i as f32;
                            waveform::Column { x: inside.left() + x + 0.5, from: at(x), to: at(x + 1.0), gain: 1.0 }
                        })
                        .collect();
                    let shape = waveform::geometry(peaks, inside, &columns, waveform::scale(ui.ctx()));
                    waveform::paint(&painter, &shape, waveform::Colors::from(ink));
                }
                self.audio_editor.shown_part()
            }
        };
        let audio = matches!(clip.kind, Kind::Audio(_));
        let part = part.filter(|_| shown);
        if let Some(from) = frame_moved(&response, inside, part, &mut self.overviews.grab) {
            if audio {
                self.audio_editor.show_from(from);
            } else {
                self.piano_roll.show_from(from);
            }
            self.detail_redraw = true;
        } else if response.clicked() {
            self.overview_shows(Showing::Clip, false);
        }
        paint_frame(&painter, inside, part, theme::text_on(well));
    }

    /// Reads the clip selected in the view on show for its picture, when it or the project is new.
    fn read_clip(&mut self) {
        let Some(shown) = self.shown_clip() else {
            self.overviews.clip = None;
            return;
        };
        let of = (self.projects.active(), self.revision, shown);
        if self.overviews.clip.as_ref().is_some_and(|clip| clip.of == of) {
            return;
        }
        self.overviews.clip = if let Some(clip) = self.piano_clip(Some(shown)) {
            let keys = clip.notes.iter().map(|n| f32::from(n.key));
            let (low, high) = keys.fold((f32::MAX, f32::MIN), |(low, high), key| (low.min(key), high.max(key)));
            // One pitch alone stands in the middle.
            let height = |key: f32| if high > low { (key - low) / (high - low) } else { 0.5 };
            let part = |beat: f64| (beat / clip.length.max(1e-6)) as f32;
            let notes = clip.notes.iter().filter(|n| n.time < clip.length);
            let notes = notes.map(|n| [part(n.time), part(n.time + n.duration), height(f32::from(n.key))]).collect();
            Some(ClipPicture { of, color: clip.color, kind: Kind::Notes(notes) })
        } else {
            let clip = self.audio_clip(Some(shown));
            clip.map(|clip| ClipPicture { of, color: clip.color, kind: Kind::Audio(Box::new(clip)) })
        };
    }

    /// The track whose devices the detail area shows, or would show.
    fn overview_track(&self) -> Option<TrackId> {
        self.shown_clip().map(ClipRef::track).or_else(|| match self.shown {
            View::Session => self.view.selected,
            View::Arrangement => self.arrangement.selected_tracks.first().copied(),
        })
    }

    fn chain_overview(&mut self, ui: &Ui, painter: &egui::Painter, rect: Rect, ink: egui::Color32) {
        let (arrow, rest) = rect.split_left_right_at_x(rect.left() + ARROW - GAP / 2.0);
        self.overview_arrow(ui, painter, arrow, Showing::Devices);
        let (name, picture) = rest.split_left_right_at_x(rest.right() - CHAIN);
        let track = self.overview_track();
        let session = self.session();
        let words = match (track, session) {
            (Some(TrackId::MAIN), _) => "Main".to_owned(),
            (Some(track), Some(session)) => session.project().shown_track_name(track),
            _ => String::new(),
        };
        let font = theme::ui_font(theme::TEXT_SMALL);
        let name = name.shrink2(Vec2::new(GAP, 0.0));
        widgets::text_in(painter, name, Align2::LEFT_CENTER, &words, font, ink);
        // The chain as it is drawn in the detail area, else its devices all as wide.
        let pass = ui.ctx().cumulative_pass_nr();
        let drawn = ui
            .data(|d| d.get_temp::<ChainShown>(detail_view::chain_shown_id()))
            .filter(|chain| Some(chain.track) == track && pass.saturating_sub(chain.pass) <= 1);
        let on_show = drawn.is_some();
        let chain = drawn.or_else(|| {
            let track = track?;
            let devices = &session?.project().channel_of_track(track)?.devices;
            let devices = devices.iter().enumerate().filter(|(_, device)| !device.clip_host);
            let panels: Vec<ChainPanel> = devices
                .enumerate()
                .map(|(place, (index, device))| ChainPanel {
                    at: DeviceAt::at(index),
                    name: device.name.clone(),
                    on: device.enabled,
                    left: place as f32,
                    width: 0.92,
                })
                .collect();
            // Few devices keep a device's look instead of filling the picture.
            let total = panels.len().max(4) as f32;
            Some(ChainShown { pass, track, offset: 0.0, view: total, total, panels })
        });
        let response = ui.interact(picture, Id::unique("chain-overview"), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Device chain overview"));
        let well = picture_box(painter, picture);
        let Some(chain) = chain else { return };
        let inside = picture.shrink(2.0);
        let painter = painter.with_clip_rect(inside.intersect(painter.clip_rect()));
        // A chain narrower than the area leaves the same room at its end.
        let total = chain.total.max(chain.view).max(1.0);
        let row = DEVICE_ROW.look();
        let place = |panel: &ChainPanel| {
            let x = |at: f32| inside.left() + inside.width() * at / total;
            let right = (x(panel.left + panel.width) - 1.0).max(x(panel.left) + 1.0);
            Rect::from_x_y_ranges(x(panel.left)..=right, inside.y_range())
        };
        let pointer = response.hover_pos();
        let hovered = pointer.and_then(|at| chain.panels.iter().find(|panel| place(panel).x_range().contains(at.x)));
        for panel in &chain.panels {
            let rect = place(panel);
            let lit = hovered.is_some_and(|over| over.at == panel.at);
            let strength = if panel.on { 0.45 } else { 0.15 } + if lit { 0.2 } else { 0.0 };
            painter.rect_filled(rect, 1.0, motion::mix(well, row.color(), strength));
            // Its title bar, so it reads as a device's panel.
            let title = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.0));
            painter.rect_filled(title, 0.0, motion::mix(well, row.color(), (strength + 0.3).min(1.0)));
        }
        let part = (on_show && chain.total > chain.view)
            .then_some((chain.offset / total, (chain.offset + chain.view) / total));
        let clicked = response.clicked().then(|| hovered.map(|panel| panel.at.clone()));
        let hint = hovered.map(|panel| panel.name.clone());
        if let Some(from) = frame_moved(&response, inside, part, &mut self.overviews.grab) {
            ui.data_mut(|d| d.insert_temp(detail_view::chain_scroll_id(chain.track), from * total));
            self.detail_redraw = true;
        }
        paint_frame(&painter, inside, part, theme::text_on(well));
        if let Some(at) = clicked {
            self.overview_shows(Showing::Devices, false);
            if let Some(at) = at {
                self.pick_device(chain.track, at, false, false);
            }
        }
        // Every device by name, to go to one.
        let mut picked = None;
        response.context_menu(|ui| {
            for panel in &chain.panels {
                if crate::kit::menu::entry(ui, &panel.name, None, true).clicked() {
                    picked = Some(panel.at.clone());
                    ui.close();
                }
            }
        });
        if let Some(at) = picked {
            self.overview_shows(Showing::Devices, false);
            self.pick_device(chain.track, at, false, false);
        }
        if let Some(name) = hint {
            response.on_hover_text(name);
        }
    }

    /// The button that shows or hides the mixer of the view on show (`#control-mixer-toggle`), lit
    /// while it is on, and the arrow beside it that opens the menu of what the strips show.
    fn mixer_buttons(&mut self, ui: &Ui, painter: &egui::Painter, rect: Rect) {
        let (button, arrow) = rect.split_left_right_at_x(rect.right() - OPTIONS);
        let on = self.mixer_on();
        let label = if on { "Hide mixer" } else { "Show mixer" };
        let response = widgets::button_area(ui, button, Id::unique("mixer-toggle"), label);
        let response = match self.keymap.binding_text("view.mixer") {
            Some(keys) => response.on_hover_text(format!("{label} ({keys})")),
            None => response.on_hover_text(label),
        };
        let lit = widgets::lit_toggle(ui, &response, BUTTON.id("mixer-toggle"), &[Checked], on);
        let (fill, ink) = lit.colors();
        widgets::toggle_surface(painter, button, &lit.el, &response, fill, lit.toggle.image(lit.lit), 2.0);
        // Three faders, their caps at different heights.
        for (x, cap) in [(-5.0, 2.0), (0.0, -2.5), (5.0, 0.5)] {
            let at = button.center() + Vec2::new(x, 0.0);
            painter.vline(at.x, at.y - 5.0..=at.y + 5.0, egui::Stroke::new(1.0, ink));
            painter.rect_filled(Rect::from_center_size(at + Vec2::new(0.0, cap), Vec2::new(4.0, 2.5)), 0.5, ink);
        }
        drop(lit);
        if response.clicked() {
            self.toggle_mixer();
        }

        let options = widgets::button_area(ui, arrow, Id::unique("mixer-options"), "Mixer options")
            .on_hover_text("What the mixer shows");
        let el: Entered = BUTTON.id("mixer-options").response(&options).enter();
        let ink = el.own_color_or(theme::text_on(crate::kit::element::STATUS_BAR.look().background()));
        el.paint_with(painter, arrow, crate::kit::element::Native { radius: 2.0, fill: egui::Color32::TRANSPARENT });
        crate::interaction::toolbar::menu_arrow(ui, arrow, ink);
        drop(el);
        let view = &mut self.settings.view;
        let mut shown = [view.mixer_io, view.mixer_inserts, view.mixer_sends];
        let mut toggled = false;
        egui::Popup::menu(&options).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            toggled = crate::kit::menu::toggle(ui, "Mixer", on).clicked();
            crate::kit::menu::separator(ui);
            for (words, shown) in ["Inputs and outputs", "Inserts", "Sends"].into_iter().zip(&mut shown) {
                if crate::kit::menu::toggle(ui, words, *shown).clicked() {
                    *shown = !*shown;
                }
            }
        });
        if shown != [view.mixer_io, view.mixer_inserts, view.mixer_sends] {
            let [io, inserts, sends] = shown;
            (view.mixer_inserts, view.mixer_sends) = (inserts, sends);
            self.settings_changed = true;
            if io != self.settings.view.mixer_io {
                self.toggle_mixer_io();
            }
        }
        if toggled {
            self.toggle_mixer();
        }
    }
}

/// A picture's box in `rect`: a well in the window's own fill, with a thin edge. Returns its fill.
fn picture_box(painter: &egui::Painter, rect: Rect) -> egui::Color32 {
    let fill = crate::kit::element::app_fill("window");
    painter.rect_filled(rect, 2.0, fill);
    painter.rect_stroke(
        rect,
        2.0,
        theme::hairline(motion::mix(fill, theme::text_on(fill), 0.18)),
        egui::StrokeKind::Inside,
    );
    fill
}

/// The frame round the `part` of a picture that is in view.
fn paint_frame(painter: &egui::Painter, inside: Rect, part: Option<(f32, f32)>, ink: egui::Color32) {
    let Some((from, to)) = part else { return };
    let x = |part: f32| inside.left() + inside.width() * part.clamp(0.0, 1.0);
    let frame = Rect::from_x_y_ranges(x(from)..=x(to), inside.y_range());
    painter.rect_filled(frame, 1.0, ink.gamma_multiply(0.12));
    painter.rect_stroke(frame, 1.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Inside);
}

/// Where a drag in a picture moves the frame's left edge to, as a part of the picture: with the
/// pointer from where it was taken, or its middle to the pointer where it was taken outside it.
fn frame_moved(response: &egui::Response, inside: Rect, part: Option<(f32, f32)>, grab: &mut f32) -> Option<f32> {
    let (from, to) = part?;
    let at = |x: f32| (x - inside.left()) / inside.width().max(1.0);
    let wide = to - from;
    if response.drag_started() {
        let pressed = at(response.ctx.input(|i| i.pointer.press_origin())?.x);
        *grab = if (from..=to).contains(&pressed) { pressed - from } else { wide / 2.0 };
    }
    if !response.dragged() {
        return None;
    }
    let pointer = at(response.interact_pointer_pos()?.x);
    // A pointer held still asks for nothing.
    Some((pointer - *grab).clamp(0.0, (1.0 - wide).max(0.0))).filter(|to| (to - from).abs() > 1e-3)
}
