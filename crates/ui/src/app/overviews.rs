// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The right end of the status bar (`docs/spec/status-bar.md`): a small picture of the clip and of
//! the device chain, each with a button that shows it in the detail area, and the mixer's button
//! with the menu of what its strips show.

use super::*;
use crate::detail::audio_editor;
use crate::detail::detail_view::{ChainPicture, ChainShown, Showing};
use crate::kit::element::{BAR_ITEM, BUTTON, Checked, Entered};
use crate::kit::native_css::row::Item;
use crate::kit::waveform;

/// How wide the parts are, in points.
const ARROW: f32 = 18.0;
const CLIP: f32 = 150.0;
const CHAIN: f32 = 190.0;
const NAME: f32 = 84.0;
const MIXER: f32 = 24.0;
const OPTIONS: f32 = 14.0;
const GAP: f32 = 4.0;
/// The bar shows the pictures from this width up: the messages need the rest.
const PICTURES_AT: f32 = 920.0;
/// The devices are drawn again at most this often, in seconds.
const REDRAW: f64 = 0.25;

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

/// What the picture of the devices is of: the project and its state, the track, and the look of the
/// sheets ([`crate::kit::native_css::look`]).
type ChainOf = (Option<ProjectId>, u64, TrackId, u64);

/// What of a plug-in changes its panel without changing the project: whether it runs, how many
/// parameters it lists, and the size of its editor in the panel.
type PluginShown = (Vec<usize>, suhina_session::PluginStatus, usize, Option<(u32, u32)>);

/// The picture of a track's devices, drawn anew when any of what it is `of` changes.
struct DevicesPicture {
    of: ChainOf,
    plugins: Vec<PluginShown>,
    at: f64,
    /// `None` for a track without devices.
    chain: Option<ChainPicture>,
    /// Its shapes where the bar paints them, and the box they were put in.
    placed: Option<(Rect, Vec<egui::epaint::ClippedShape>)>,
}

/// What the status bar's pictures keep between frames.
#[derive(Default)]
pub(super) struct Overviews {
    clip: Option<ClipPicture>,
    devices: Option<DevicesPicture>,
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
    pub(super) fn overview_items(&self, ui: &Ui, width: f32) -> Vec<(Part, Item)> {
        let item = |name, width| Item::named("bar-item", name).width(width);
        let mut items = Vec::new();
        if width >= PICTURES_AT {
            items.push((Part::Clip, item("status-clip", ARROW + CLIP)));
            items.push((Part::Devices, item("status-devices", ARROW + self.overview_name_width(ui) + CHAIN)));
        }
        items.push((Part::Mixer, item("status-mixer", MIXER + OPTIONS)));
        items
    }

    /// The name of the track whose devices are pictured.
    fn overview_name(&self) -> String {
        match (self.overview_track(), self.session()) {
            (Some(TrackId::MAIN), _) => "Main".to_owned(),
            (Some(track), Some(session)) => session.project().shown_track_name(track),
            _ => String::new(),
        }
    }

    /// The room that name takes, with a gap on both its sides: its own width, up to [`NAME`].
    fn overview_name_width(&self, ui: &Ui) -> f32 {
        let name = self.overview_name();
        if name.is_empty() {
            return GAP / 2.0;
        }
        widgets::text_width(ui, &name, theme::ui_font(theme::TEXT_SMALL)).ceil().min(NAME) + 2.0 * GAP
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

    /// Draws the devices of the track on show for their picture, out of sight, when the project, the
    /// track or the theme changed: not while a button is held, as a drag changes the project every
    /// frame. Called with the window's own box open, outside the bar, whose box would cut it.
    pub(super) fn draw_chain_picture(&mut self, ui: &mut Ui) {
        if !self.status_bar_rect.is_some_and(|bar| bar.width() >= PICTURES_AT) {
            return;
        }
        let Some(track) = self.overview_track() else { return };
        let of = (self.projects.active(), self.revision, track, crate::kit::native_css::look());
        let now = ui.input(|i| i.time);
        let mut reports = self.plugin_reports(track);
        let plugins: Vec<PluginShown> = reports
            .iter()
            .map(|(path, r)| {
                (path.clone(), r.status.clone(), r.params.as_ref().map_or(0, |list| list.len()), r.editor_embedded)
            })
            .collect();
        if let Some(devices) = &self.overviews.devices {
            if devices.of == of && devices.plugins == plugins {
                return;
            }
            // Another track or look shows at once; an edit waits.
            if (devices.of.0, devices.of.2, devices.of.3) == (of.0, of.2, of.3) {
                if ui.input(|i| i.pointer.any_down()) {
                    return;
                }
                if now - devices.at < REDRAW {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(REDRAW));
                    return;
                }
            }
        }
        let nam = self.nam_lists();
        let Some(session) = self.session() else { return };
        let chain = detail_view::chain_picture(ui, session.project(), track, &mut |_, path| reports.remove(path), nam);
        self.overviews.devices = Some(DevicesPicture { of, plugins, at: now, chain, placed: None });
        ui.ctx().request_repaint();
    }

    /// Where each plug-in on `track` stands, by its place in the chain, inside device groups too. Asks
    /// for the parameters of one that has not listed them.
    pub(super) fn plugin_reports(
        &mut self,
        track: TrackId,
    ) -> std::collections::BTreeMap<Vec<usize>, suhina_session::PluginReport> {
        let Ok(session) = self.projects.session_mut(None) else { return Default::default() };
        let paths: Vec<Vec<usize>> = session.project().channel_of_track(track).map_or_else(Vec::new, |c| {
            suhina_engine::model::walk_devices(&c.devices).into_iter().map(|(path, _)| path).collect()
        });
        let mut reports = std::collections::BTreeMap::new();
        for path in paths {
            // Its generated panel follows the parameters it lists (#679).
            session.list_plugin_params_at(track, &path);
            if let Some(report) = session.plugin_report_at(track, &path) {
                reports.insert(path, report);
            }
        }
        reports
    }

    fn chain_overview(&mut self, ui: &Ui, painter: &egui::Painter, rect: Rect, ink: egui::Color32) {
        let (arrow, rest) = rect.split_left_right_at_x(rect.left() + ARROW - GAP / 2.0);
        self.overview_arrow(ui, painter, arrow, Showing::Devices);
        let (name, picture) = rest.split_left_right_at_x(rest.right() - CHAIN);
        let track = self.overview_track();
        let words = self.overview_name();
        let font = theme::ui_font(theme::TEXT_SMALL);
        let name = name.shrink2(Vec2::new(GAP, 0.0));
        widgets::text_in(painter, name, Align2::LEFT_CENTER, &words, font, ink);
        let response = ui.interact(picture, Id::unique("chain-overview"), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Device chain overview"));
        let well = picture_box(painter, picture);
        // The part in view, while the detail area draws this chain side by side.
        let pass = ui.ctx().cumulative_pass_nr();
        let on_show = ui
            .data(|d| d.get_temp::<ChainShown>(detail_view::chain_shown_id()))
            .filter(|chain| Some(chain.track) == track && pass.saturating_sub(chain.pass) <= 1);
        let devices = self.overviews.devices.as_mut().filter(|devices| Some(devices.of.2) == track);
        let drawn = devices.and_then(|devices| Some((devices.of.2, devices.chain.as_ref()?, &mut devices.placed)));
        let Some((track, chain, placed)) = drawn else {
            // No devices to go to: the area says so.
            if response.clicked() {
                self.overview_shows(Showing::Devices, false);
            }
            return;
        };
        let room = picture.shrink(2.0);
        let scale = (room.width() / chain.size.x.max(1.0)).min(room.height() / chain.size.y.max(1.0));
        let inside = Align2::LEFT_CENTER.align_size_within_rect(chain.size * scale, room);
        if placed.as_ref().is_none_or(|(at, _)| *at != inside) {
            let place = egui::emath::TSTransform::new(inside.min.to_vec2(), scale);
            let shapes = chain.shapes.iter().cloned().map(|mut entry| {
                entry.transform(place);
                // A line made as thin as the scale has it would hardly be seen.
                match &mut entry.shape {
                    egui::Shape::LineSegment { stroke, .. } if stroke.width > 0.0 => {
                        stroke.width = stroke.width.max(0.5);
                    }
                    egui::Shape::Path(path) if path.stroke.width > 0.0 => {
                        path.stroke.width = path.stroke.width.max(0.5);
                    }
                    _ => {}
                }
                entry
            });
            *placed = Some((inside, shapes.collect()));
        }
        let painter = painter.with_clip_rect(inside.intersect(painter.clip_rect()));
        for entry in placed.iter().flat_map(|(_, shapes)| shapes) {
            painter.with_clip_rect(entry.clip_rect.intersect(painter.clip_rect())).add(entry.shape.clone());
        }
        let hovered = response.hover_pos().and_then(|at| {
            let x = (at.x - inside.left()) / scale;
            chain.panels.iter().find(|panel| (panel.left..=panel.left + panel.width).contains(&x))
        });
        if let Some(panel) = hovered {
            let x = |at: f32| inside.left() + at * scale;
            let rect = Rect::from_x_y_ranges(x(panel.left)..=x(panel.left + panel.width), inside.y_range());
            painter.rect_filled(rect, 1.0, theme::text_on(well).gamma_multiply(0.15));
        }
        let part = on_show.as_ref().filter(|chain| chain.total > chain.view).map(|chain| {
            let total = chain.total.max(1.0);
            (chain.offset / total, (chain.offset + chain.view) / total)
        });
        let clicked = response.clicked().then(|| hovered.map(|panel| panel.at.clone()));
        let hint = hovered.map(|panel| panel.name.clone());
        let names: Vec<_> = if response.secondary_clicked() || response.context_menu_opened() {
            chain.panels.iter().map(|panel| (panel.at.clone(), panel.name.clone())).collect()
        } else {
            Vec::new()
        };
        if let Some(from) = frame_moved(&response, inside, part, &mut self.overviews.grab) {
            let total = on_show.map_or(0.0, |chain| chain.total);
            ui.data_mut(|d| d.insert_temp(detail_view::chain_scroll_id(track), from * total));
            self.detail_redraw = true;
        }
        paint_frame(&painter, inside, part, theme::text_on(well));
        if let Some(at) = clicked {
            self.overview_shows(Showing::Devices, false);
            if let Some(at) = at {
                self.pick_device(track, at, false, false);
            }
        }
        // Every device by name, to go to one.
        let mut picked = None;
        response.context_menu(|ui| {
            for (at, name) in &names {
                if crate::kit::menu::entry(ui, name, None, true).clicked() {
                    picked = Some(at.clone());
                    ui.close();
                }
            }
        });
        if let Some(at) = picked {
            self.overview_shows(Showing::Devices, false);
            self.pick_device(track, at, false, false);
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
        let mixer = crate::kit::element::ICON.attribute("kind", "mixer").attr(Checked, on).look();
        let size = mixer.font_size_or(18.0).clamp(1.0, button.width().min(button.height()).max(1.0));
        crate::kit::skin::paint_icon(
            painter,
            Rect::from_center_size(button.center(), Vec2::splat(size)),
            include_str!("../../../../assets/icons/status/mixer.svg"),
            mixer.own_color_or(ink),
        );
        drop(lit);
        if response.clicked() {
            self.toggle_mixer();
        }

        let options = widgets::button_area(ui, arrow, Id::unique("mixer-options"), "Mixer options")
            .on_hover_text("What the mixer shows");
        let el: Entered = BUTTON.id("mixer-options").response(&options).enter();
        let ink = el.own_color_or(crate::kit::element::value_ink());
        el.paint_with(painter, arrow, crate::kit::element::Native { radius: 2.0, fill: egui::Color32::TRANSPARENT });
        crate::interaction::toolbar::menu_arrow(ui, arrow, ink);
        drop(el);
        let view = &mut self.settings.view;
        let mut shown = [view.mixer_io, view.mixer_inserts, view.mixer_sends];
        let mut numbers = view.mixer_insert_numbers;
        let mut toggled = false;
        egui::Popup::menu(&options).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            toggled = crate::kit::menu::Entry::new("Mixer").check(on).show(ui).clicked();
            crate::kit::menu::separator(ui);
            for (words, shown) in ["Inputs and outputs", "Inserts", "Sends"].into_iter().zip(&mut shown) {
                if crate::kit::menu::Entry::new(words).check(*shown).show(ui).clicked() {
                    *shown = !*shown;
                }
            }
            crate::kit::menu::separator(ui);
            if crate::kit::menu::Entry::new("Insert numbers").check(numbers).show(ui).clicked() {
                numbers = !numbers;
            }
        });
        if numbers != view.mixer_insert_numbers {
            view.mixer_insert_numbers = numbers;
            self.settings_changed = true;
        }
        let view = &mut self.settings.view;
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
