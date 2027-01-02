// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The LFO device's mapping tools and live display (`docs/spec/lfo.md`): the host-drawn scrolling
//! output history, the eight mapping slots with Map, Unmap, range and polarity fields, the armed
//! mapping mode that lets the next click on another device's parameter map it, and the secondary
//! modulation indicators on mapped controls and in the mapping list.

use egui::{Align2, Color32, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::json;

use crate::detail::detail_view::{DeviceAt, GraphParameter, ParamModulation};
use crate::detail::device_widgets::PanelState;
use crate::kit::menu::icons;
use crate::kit::theme;
use crate::kit::widgets::{self, Action};

/// The mapping currently armed: the next click on a target parameter of another device maps it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Armed {
    pub track: suhina_engine::model::TrackId,
    pub source: DeviceAt,
    /// The armed source LFO's stable device id, so replacing it at the same address cancels Map
    /// mode instead of arming the new device.
    pub source_id: suhina_engine::model::DeviceId,
    /// The mapping slot, 1 to 8.
    pub slot: u8,
    /// The project that was active when the slot was armed, when a window published it.
    project: Option<u32>,
}

fn armed_id() -> Id {
    Id::unique("lfo-mapping-armed")
}

fn project_id() -> Id {
    Id::unique("lfo-map-project")
}

/// Publishes the active project's identity so an armed mapping is canceled when it changes.
pub(crate) fn set_project(ctx: &egui::Context, project: Option<u32>) {
    ctx.data_mut(|d| match project {
        Some(project) => {
            d.insert_temp(project_id(), project);
        }
        None => {
            d.remove::<u32>(project_id());
        }
    });
}

fn current_project(ctx: &egui::Context) -> Option<u32> {
    ctx.data(|d| d.get_temp::<u32>(project_id()))
}

pub(crate) fn armed(ctx: &egui::Context) -> Option<Armed> {
    let armed = ctx.data(|d| d.get_temp::<Armed>(armed_id()))?;
    if armed.project != current_project(ctx) {
        disarm(ctx);
        return None;
    }
    Some(armed)
}

pub(crate) fn disarm(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<Armed>(armed_id()));
    ctx.request_repaint();
}

pub(crate) fn arm(
    ctx: &egui::Context,
    track: suhina_engine::model::TrackId,
    source: &DeviceAt,
    source_id: suhina_engine::model::DeviceId,
    slot: u8,
) {
    let project = current_project(ctx);
    ctx.data_mut(|d| d.insert_temp(armed_id(), Armed { track, source: source.clone(), source_id, slot, project }));
    ctx.request_repaint();
}

pub(crate) fn toggle_arm(
    ctx: &egui::Context,
    track: suhina_engine::model::TrackId,
    source: &DeviceAt,
    source_id: suhina_engine::model::DeviceId,
    slot: u8,
) {
    let wanted = Armed { track, source: source.clone(), source_id, slot, project: current_project(ctx) };
    if armed(ctx).as_ref() == Some(&wanted) {
        disarm(ctx);
    } else {
        arm(ctx, track, source, source_id, slot);
    }
}

/// Cancels an armed mapping whose source LFO is gone or no longer an LFO on its track.
pub(crate) fn validate_armed(ctx: &egui::Context, project: Option<&suhina_engine::model::Project>) {
    let Some(armed) = armed(ctx) else { return };
    let Some(project) = project else {
        disarm(ctx);
        return;
    };
    let valid = project.channel_of_track(armed.track).is_some_and(|channel| {
        suhina_engine::model::device_at(&channel.devices, &armed.source.0).is_some_and(|device| {
            device.id == armed.source_id
                && matches!(&device.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "lfo")
        })
    });
    if !valid {
        disarm(ctx);
    }
}

/// Escape cancels an armed mapping mode, unless a popup, value edit or text field owns the key;
/// the press is consumed so it does not also close a panel or run another Escape action. A
/// focused button or canvas control does not own Escape by itself.
pub(crate) fn handle_escape(ctx: &egui::Context) {
    if armed(ctx).is_none()
        || crate::kit::widgets::text_edit_owns_keyboard(ctx)
        || egui::Popup::is_any_open(ctx)
        || crate::kit::widgets::value_active(ctx)
    {
        return;
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        disarm(ctx);
    }
}

/// The armed mapping when `parameter` of the device at `at` on `track` can take it as a target:
/// another top-level non-LFO device's continuous or whole-number parameter, presented as a knob,
/// slider or number control. Works the same for built-in, `.sd` and hosted plug-in parameters.
pub(crate) fn target_mode(
    ctx: &egui::Context,
    track: suhina_engine::model::TrackId,
    at: &DeviceAt,
    builtin: Option<&str>,
    parameter: &GraphParameter,
    mappable_control: bool,
) -> Option<Armed> {
    if !mappable_control || builtin == Some("lfo") || !parameter.modulatable {
        return None;
    }
    let armed = armed(ctx)?;
    if armed.track != track || !at.top() || armed.source == *at {
        return None;
    }
    Some(armed)
}

/// The LFO whose Map mode is active for a control on `track`, when `target` is a top-level device
/// other than that LFO. Used to tell the active LFO's mappings from another modulator's.
pub(crate) fn active_for(
    ctx: &egui::Context,
    track: suhina_engine::model::TrackId,
    target: &DeviceAt,
) -> Option<Armed> {
    let active = armed(ctx)?;
    (active.track == track && target.top() && active.source != *target).then_some(active)
}

/// How a mapped control is marked while Map mode is active on an LFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MapMarker {
    /// The control is mapped to the LFO whose Map mode is active; carries the mapping's slot.
    Active(u8),
    /// The control is mapped to another LFO and must read differently from the active LFO's.
    Other,
}

/// The Map-mode marker for a mapped control, when any LFO's Map mode is active on its track.
pub(crate) fn map_marker(
    ctx: &egui::Context,
    track: suhina_engine::model::TrackId,
    target: &DeviceAt,
    mapped: &crate::detail::detail_view::ModulatedParamBox,
) -> Option<MapMarker> {
    let active = active_for(ctx, track, target)?;
    Some(if mapped.source == active.source { MapMarker::Active(mapped.slot) } else { MapMarker::Other })
}

/// Whether a custom canvas control is a knob, dial, slider, number or stepper bound to one
/// parameter, so a mapping click can target it. Handles are graph elements (envelope points,
/// crossover lines and the like), not parameter controls, and are never mapping targets.
pub(crate) fn canvas_control_mappable(control: &suhina_device_sdk::ui::CustomControl) -> bool {
    use suhina_device_sdk::ui::{UiGesture, Widget};
    if control.x.is_some() == control.y.is_some() {
        return false;
    }
    match &control.widget {
        Some(Widget::Knob { .. } | Widget::Dial { .. } | Widget::Number { .. } | Widget::Stepper { .. }) => true,
        Some(_) => false,
        None => matches!(control.gesture, UiGesture::Drag | UiGesture::Slide | UiGesture::Position),
    }
}

/// Whether a generated-list parameter control is a knob, slider or number field.
pub(crate) fn generated_control_mappable(control: suhina_device_sdk::ParameterControl) -> bool {
    matches!(
        control,
        suhina_device_sdk::ParameterControl::Slider
            | suhina_device_sdk::ParameterControl::LogSlider
            | suhina_device_sdk::ParameterControl::Integer
            | suhina_device_sdk::ParameterControl::Knob
            | suhina_device_sdk::ParameterControl::LogKnob
            | suhina_device_sdk::ParameterControl::Number
            | suhina_device_sdk::ParameterControl::VerticalSlider
    )
}

/// A light wash under a mapping target, so its label and value stay readable.
pub(crate) fn paint_target_fill(painter: &egui::Painter, bounds: Rect, accent: Color32) {
    painter.rect_filled(bounds, 3.0, accent.gamma_multiply(0.12));
}

/// The accent frame around a mapping target.
pub(crate) fn paint_target_frame(painter: &egui::Painter, bounds: Rect, accent: Color32) {
    painter.rect_stroke(bounds, 3.0, Stroke::new(1.5, accent), StrokeKind::Inside);
}

/// Handles the click on one mapping target: maps it to the armed slot and disarms.
#[allow(clippy::too_many_arguments)]
pub(crate) fn target_click(
    ui: &mut Ui,
    bounds: Rect,
    id: Id,
    track: suhina_engine::model::TrackId,
    at: &DeviceAt,
    param: &str,
    name: &str,
    armed: &Armed,
    actions: &mut Vec<Action>,
) {
    let label = format!("Map {name} to LFO slot {}", armed.slot);
    let response = ui
        .interact(bounds, id, Sense::click())
        .on_hover_text(format!("{label} — click to map; Esc cancels"))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
    if response.clicked() {
        actions.push(Action::new(
            "lfo.map",
            json!({
                "track": track.0,
                "device": armed.source.value(),
                "slot": armed.slot,
                "target": at.value(),
                "param": param,
            }),
        ));
        disarm(ui.ctx());
    }
}

/// One LFO mapping as its menu shows and edits it.
struct MappingMenu<'a> {
    track: suhina_engine::model::TrackId,
    source: &'a DeviceAt,
    source_id: suhina_engine::model::DeviceId,
    slot: u8,
    param_name: &'a str,
    min: f64,
    max: f64,
    bipolar: bool,
}

impl MappingMenu<'_> {
    /// The `lfo.setRange` that gives the mapping this range and polarity.
    fn set_range(&self, min: f64, max: f64, bipolar: bool) -> Action {
        Action::new(
            "lfo.setRange",
            json!({
                "track": self.track.0,
                "device": self.source.value(),
                "slot": self.slot,
                "min": min,
                "max": max,
                "bipolar": bipolar,
            }),
        )
    }

    /// The mapping's rows: its range and polarity, which leave the menu open, then a new target
    /// for the slot and Delete, which close it.
    fn show(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        use crate::kit::menu;
        let of = format!("{} from LFO slot {}", self.param_name, self.slot);
        for (caption, word, end, low) in [("Min", "Minimum", self.min, true), ("Max", "Maximum", self.max, false)] {
            let mut percent = (end * 100.0).clamp(0.0, 100.0) as f32;
            let name = format!("{word} of {of}");
            let shown = |v: f32| format!("{v:.0} %");
            let response = menu::named_slider(ui, (caption, name.as_str()), &mut percent, 0.0..=100.0, 1.0, shown)
                .on_hover_text(
                    "How far along the parameter's travel the LFO reaches. Min above Max turns it upside down.",
                );
            if response.changed() {
                let set = (f64::from(percent) / 100.0).clamp(0.0, 1.0);
                // Only the end that moved is written, so the other keeps what it holds between steps.
                let (min, max) = if low { (set, self.max) } else { (self.min, set) };
                let mut action = self.set_range(min, max, self.bipolar);
                // A drag is one undo step, which the window ends when the button is let go of.
                if response.dragged() {
                    action.params["gesture"] =
                        json!(format!("lfo-menu-range:{}:{}:{}:{word}", self.track.0, self.source.value(), self.slot));
                }
                actions.push(action);
            }
        }
        let bipolar =
            menu::Entry::new("Bipolar").check(self.bipolar).named(&format!("Bipolar modulation of {of}")).show(ui);
        if bipolar
            .on_hover_text("On: the LFO swings around the parameter's own value. Off: it adds the range to it.")
            .clicked()
        {
            actions.push(self.set_range(self.min, self.max, !self.bipolar));
        }
        menu::separator(ui);
        let target = menu::Entry::new("Choose another target")
            .icon(icons::MAP)
            .named(&format!("Choose another target for LFO slot {}", self.slot))
            .show(ui)
            .on_hover_text("Click another parameter to move the mapping to it. Esc cancels.");
        if target.clicked() {
            arm(ui.ctx(), self.track, self.source, self.source_id, self.slot);
            ui.close();
        }
        if menu::Entry::new("Delete").icon(icons::DELETE).named(&format!("Unmap {of}")).show(ui).clicked() {
            actions.push(Action::new(
                "lfo.unmap",
                json!({ "track": self.track.0, "device": self.source.value(), "slot": self.slot }),
            ));
            ui.close();
        }
    }
}

/// The menu a click on a mapped parameter opens: who drives it, the mapping's range and polarity,
/// another target for its slot, and Delete. A control moving several mapped parameters shows the
/// rows of each.
pub(crate) fn mapped_popups(
    response: &egui::Response,
    mappings: &[(&crate::detail::detail_view::ModulatedParamBox, &str)],
    track: suhina_engine::model::TrackId,
    actions: &mut Vec<Action>,
) {
    if mappings.is_empty() {
        return;
    }
    let popup = egui::Popup::menu(response).gap(4.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    crate::kit::menu::show(popup, |ui| {
        ui.set_min_width(190.0);
        for (index, (mapping, param_name)) in mappings.iter().enumerate() {
            if index > 0 {
                crate::kit::menu::separator(ui);
            }
            crate::kit::menu::heading(ui, &format!("{} · LFO slot {}", mapping.source_name, mapping.slot));
            crate::kit::menu::hint(ui, &format!("{param_name} is driven by the LFO"));
            crate::kit::menu::separator(ui);
            MappingMenu {
                track,
                source: &mapping.source,
                source_id: mapping.source_id,
                slot: mapping.slot,
                param_name,
                min: mapping.min,
                max: mapping.max,
                bipolar: mapping.bipolar,
            }
            .show(ui, actions);
        }
    });
}

/// The menu for one mapped parameter ([`mapped_popups`]).
pub(crate) fn mapped_popup(
    response: &egui::Response,
    mapping: &crate::detail::detail_view::ModulatedParamBox,
    param_name: &str,
    track: suhina_engine::model::TrackId,
    actions: &mut Vec<Action>,
) {
    mapped_popups(response, &[(mapping, param_name)], track, actions);
}

/// The theme-accent dot at a mapped parameter's control.
pub(crate) fn paint_dot(painter: &egui::Painter, bounds: Rect, color: Color32) {
    let radius = 3.0_f32.min(bounds.width().min(bounds.height()) * 0.2);
    if radius < 1.0 {
        return;
    }
    let center = Pos2::new(bounds.right() - radius - 2.0, bounds.top() + radius + 2.0);
    painter.circle_filled(center, radius, color);
}

/// Draws the active Map-mode marker over a mapped control. Exiting Map mode stops drawing these,
/// returning the control to its ordinary accent mapping dot. A control mapped to the active LFO
/// gets a solid accent ring; one mapped to another LFO gets a hollow, muted ring.
pub(crate) fn paint_map_mode_marker(
    painter: &egui::Painter,
    bounds: Rect,
    marker: MapMarker,
    accent: Color32,
    muted: Color32,
    background: Color32,
) {
    let center = Pos2::new(bounds.right() - 5.0, bounds.top() + 5.0);
    match marker {
        MapMarker::Active(_) => {
            painter.circle_stroke(center, 4.5, Stroke::new(1.6, accent));
        }
        MapMarker::Other => {
            painter.circle_filled(center, 4.6, background);
            painter.circle_stroke(center, 3.6, Stroke::new(1.4, muted));
        }
    }
}

/// The modulation feedback previewed at a dragged base value: the engine keeps the LFO's
/// normalized delta, so moving the base shifts the effective value by the same amount and
/// re-clamps it to the parameter's bounds. Used only while the pointer changes the base in the
/// current frame; the engine's own monitor value takes over again next frame.
pub(crate) fn modulation_at_base(
    shape: suhina_device_api::ParamShape,
    modulation: Option<ParamModulation>,
    old_base: f64,
    new_base: f64,
) -> Option<ParamModulation> {
    let modulation = modulation?;
    if new_base == old_base
        || !new_base.is_finite()
        || !old_base.is_finite()
        || shape.max <= shape.min
        || shape.min.is_nan()
        || shape.max.is_nan()
    {
        return Some(modulation);
    }
    let new_position = shape.to_normalized(new_base);
    let normalized_delta = modulation.normalized_delta;
    if !normalized_delta.is_finite() {
        return Some(modulation);
    }
    let raw = new_position + normalized_delta;
    if !raw.is_finite() {
        return Some(modulation);
    }
    let (clamped, position) = if raw < 0.0 {
        (1, 0.0)
    } else if raw > 1.0 {
        (2, 1.0)
    } else {
        (0, raw)
    };
    let effective = match shape.kind {
        suhina_device_api::ShapeKind::Integer => shape.played(shape.min + position * (shape.max - shape.min)),
        _ => shape.from_normalized(position),
    };
    Some(ParamModulation { effective, delta: effective - new_base, normalized_delta, clamped })
}

/// The host-drawn LFO scope: the watched device's ring samples scroll right to left, newest at
/// the right edge, with a horizontal baseline at the offset-shifted center. Each drawing pixel
/// averages the ring samples that fall in its column (decimation for fast rates), without
/// changing any DSP output.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_scope(
    ui: &mut Ui,
    painter: &egui::Painter,
    bounds: Rect,
    parameters: &[GraphParameter],
    track: suhina_engine::model::TrackId,
    device_id: suhina_engine::model::DeviceId,
    at: &DeviceAt,
    accent: Color32,
    ink: Color32,
    border: Color32,
    fill: Color32,
    name: &str,
) {
    let response = ui
        .interact(bounds, ui.scope_id().with("lfo-scope"), Sense::hover())
        .on_hover_text("The LFO's output history, scrolling left with its newest value at the right edge");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
    painter.rect_filled(bounds, 4.0, fill);
    painter.rect_stroke(bounds, 4.0, Stroke::new(1.0, border), StrokeKind::Inside);
    let field = bounds.shrink(8.0);
    if field.width() <= 1.0 || field.height() <= 1.0 {
        return;
    }
    let value = |id: &str| parameters.iter().find(|p| p.id == id).map(|p| p.value);
    let offset = value("offset").unwrap_or(0.0).clamp(-1.0, 1.0);
    let held = value("hold").unwrap_or(0.0) >= 0.5;
    // The scope history scrolls while the transport plays or the stopped live waveform runs;
    // only Hold stops it, so keep asking for frames at the display tick rate.
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(if held { 100 } else { 33 }));
    // The horizontal reference baseline at the offset-shifted center.
    let center = (0.5 + 0.5 * offset).clamp(0.0, 1.0) as f32;
    let baseline = field.bottom() - center * field.height();
    painter.line_segment(
        [Pos2::new(field.left(), baseline), Pos2::new(field.right(), baseline)],
        Stroke::new(1.0, border),
    );
    let y = |output: f32| field.bottom() - output.clamp(0.0, 1.0) * field.height();
    let monitor =
        ui.ctx().data(|d| d.get_temp::<std::sync::Arc<suhina_engine::MeterMonitor>>(Id::unique("lfo-scope-monitor")));
    let ring = monitor.and_then(|monitor| {
        let scope = monitor.scope();
        let key = suhina_engine::spectrum::device_key(&at.0);
        scope.watch_at(track, device_id, key, ui.ctx().cumulative_frame_nr());
        scope.samples(track, key).map(|(samples, count)| (samples, count, key))
    });
    let mut newest = None;
    if let Some((samples, count, _)) = ring
        && count > 0
    {
        let columns = (field.width().ceil() as usize).clamp(16, 256);
        let dx = field.width() / columns as f32;
        let window = (suhina_engine::scope::RING - 1) as f64;
        let mut points: Vec<Pos2> = Vec::with_capacity(columns + 1);
        for column in 0..columns {
            let t0 = column as f64 / columns as f64;
            let t1 = (column + 1) as f64 / columns as f64;
            // Ages measured back from the newest sample; only real samples count.
            let age_low = (1.0 - t1) * window;
            let age_high = (1.0 - t0) * window;
            let first = age_low.ceil() as isize;
            let last = age_high.floor() as isize;
            let mut sum = 0.0f64;
            let mut used = 0usize;
            for age in first..=last {
                if age < 0 || age as usize >= count {
                    continue;
                }
                let index = count - 1 - age as usize;
                sum += f64::from(samples[index]);
                used += 1;
            }
            if used > 0 {
                let x = field.left() + (column as f32 + 0.5) * dx;
                points.push(Pos2::new(x, y((sum / used as f64) as f32)));
            }
        }
        let last = samples[count - 1];
        if let Some(point) = points.last_mut() {
            *point = Pos2::new(field.right(), y(last));
        } else {
            points.push(Pos2::new(field.right(), y(last)));
        }
        painter.add(egui::Shape::line(points, Stroke::new(1.6, accent)));
        newest = Some(last);
    }
    // Without a live ring yet (no player or before the first samples), show the held output as
    // a flat line.
    let shown = newest.or_else(|| value("#r0").map(|v| v as f32));
    if let Some(output) = shown {
        if newest.is_none() {
            let line_y = y(output);
            painter.line_segment(
                [Pos2::new(field.left(), line_y), Pos2::new(field.right(), line_y)],
                Stroke::new(1.6, accent),
            );
        }
        let center = Pos2::new(field.right(), y(output));
        painter.circle_filled(center, 4.0, accent);
        painter.circle_filled(center, 1.6, ink);
    }
}

/// A thin delta bar along the bottom of a mapped control or slot: the base is a small tick, the
/// effective value an accent marker, and a clamp draws a cap at the edge it reached.
pub(crate) fn paint_delta_bar(
    painter: &egui::Painter,
    rect: Rect,
    base: Option<f32>,
    effective: f32,
    clamped: u8,
    accent: Color32,
    border: Color32,
) {
    paint_delta_bar_row(painter, rect, base, effective, clamped, accent, border, 0.0);
}

#[allow(clippy::too_many_arguments)]
fn paint_delta_bar_row(
    painter: &egui::Painter,
    rect: Rect,
    base: Option<f32>,
    effective: f32,
    clamped: u8,
    accent: Color32,
    border: Color32,
    offset: f32,
) {
    let rect = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.bottom() - 5.0 - offset),
        Pos2::new(rect.right() - 1.0, rect.bottom() - 1.0 - offset),
    );
    if rect.width() <= 2.0 {
        return;
    }
    let y = rect.center().y;
    painter.line_segment(
        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
        Stroke::new(1.0, border.gamma_multiply(0.6)),
    );
    let span = rect.width();
    let at = |value: f32| rect.left() + value.clamp(0.0, 1.0) * span;
    if let Some(base) = base {
        let base_x = at(base);
        let eff_x = at(effective);
        let (from, to) = if eff_x < base_x { (eff_x, base_x) } else { (base_x, eff_x) };
        if to - from > 0.25 {
            painter.line_segment([Pos2::new(from, y), Pos2::new(to, y)], Stroke::new(3.0, accent));
        }
        painter.line_segment(
            [Pos2::new(base_x, y - 2.5), Pos2::new(base_x, y + 2.5)],
            Stroke::new(1.2, crate::detail::device_canvas::colors().text_secondary),
        );
    }
    let eff_x = at(effective);
    painter.circle_filled(Pos2::new(eff_x, y), 2.6, accent);
    if clamped == 1 {
        painter.line_segment(
            [Pos2::new(rect.left(), rect.top()), Pos2::new(rect.left(), rect.bottom())],
            Stroke::new(3.0, accent),
        );
    } else if clamped == 2 {
        painter.line_segment(
            [Pos2::new(rect.right(), rect.top()), Pos2::new(rect.right(), rect.bottom())],
            Stroke::new(3.0, accent),
        );
    }
}

/// The circle an accent modulation arc follows around a knob or dial. Callers derive it from
/// the control's drawn knob circle, so a tall dial (such as Subtractive's Filter Freq) gets the
/// same curved live indicator as a square knob rather than falling back to text and a delta bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KnobArc {
    pub center: Pos2,
    pub radius: f32,
}

impl KnobArc {
    /// An arc just outside a knob of `circle_radius` at `center`, kept inside `bounds` when a
    /// narrow dial leaves little horizontal room.
    pub(crate) fn around(center: Pos2, circle_radius: f32, bounds: Rect) -> Option<Self> {
        if !center.is_finite() || !circle_radius.is_finite() || !bounds.is_positive() {
            return None;
        }
        let room = (bounds.width().min(bounds.height()) * 0.5 - 0.75).max(4.0);
        let radius = (circle_radius.max(2.0) + 5.0).min(room).max(4.0);
        (radius.is_finite() && radius >= 4.0).then_some(Self { center, radius })
    }
}

/// Draws the accent dot and, when live feedback exists, the secondary modulation indicator on a
/// mapped parameter without changing its base value. `arc` is present for knobs and dials and
/// absent for sliders and rows, which keep only the delta bar.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_modulation_indicator(
    painter: &egui::Painter,
    bounds: Rect,
    shape: suhina_device_api::ParamShape,
    base: f64,
    modulation: Option<ParamModulation>,
    arc: Option<KnobArc>,
    row: usize,
    accent: Color32,
    border: Color32,
) {
    paint_dot(painter, bounds, accent);
    let Some(modulation) = modulation else { return };
    if !(shape.max.is_finite() && shape.min.is_finite()) || shape.max <= shape.min {
        return;
    }
    let norm = |value: f64| shape.to_normalized(value) as f32;
    let base_norm = norm(base);
    let effective_norm = norm(modulation.effective);
    // A knob/dial gets an accent arc and effective marker around its drawn circle; sliders and
    // rows keep the delta bar below. Both are drawn over the base control, never replacing it.
    if let Some(KnobArc { center, radius }) = arc {
        let radius = radius + row as f32 * 2.5;
        let start = std::f32::consts::PI * 0.75;
        let sweep = std::f32::consts::PI * 1.5;
        let angle = |n: f32| start + sweep * n.clamp(0.0, 1.0);
        let point = |a: f32, r: f32| Pos2::new(center.x + a.cos() * r, center.y + a.sin() * r);
        let base_angle = angle(base_norm);
        let eff_angle = angle(effective_norm);
        if (base_norm - effective_norm).abs() > 0.002 {
            let steps = 20usize;
            let points: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let t = i as f32 / steps as f32;
                    point(base_angle + (eff_angle - base_angle) * t, radius)
                })
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(2.4, accent)));
        }
        // Base marker stays at the base/automated position.
        let base_color = crate::detail::device_canvas::colors().text_secondary;
        painter.line_segment(
            [point(base_angle, radius - 2.0), point(base_angle, radius + 2.0)],
            Stroke::new(1.4, base_color),
        );
        let effective_point = point(eff_angle, radius);
        painter.circle_filled(effective_point, 3.0, accent);
        painter.circle_filled(effective_point, 1.2, crate::detail::device_canvas::colors().panel_background);
        if modulation.clamped == 1 {
            let bound = point(angle(0.0), radius);
            painter.line_segment(
                [point(angle(0.0), radius - 3.5), point(angle(0.0), radius + 3.5)],
                Stroke::new(3.0, accent),
            );
            painter.circle_filled(bound, 2.0, accent);
        } else if modulation.clamped == 2 {
            let bound = point(angle(1.0), radius);
            painter.line_segment(
                [point(angle(1.0), radius - 3.5), point(angle(1.0), radius + 3.5)],
                Stroke::new(3.0, accent),
            );
            painter.circle_filled(bound, 2.0, accent);
        }
    }
    paint_delta_bar_row(
        painter,
        bounds,
        Some(base_norm),
        effective_norm,
        modulation.clamped,
        accent,
        border,
        row as f32 * 4.0,
    );
}

fn paint_live_pill(
    painter: &egui::Painter,
    rect: Rect,
    modulation: ParamModulation,
    unit: &str,
    accent: Color32,
    background: Color32,
) {
    let Some(rect) = rect.intersect(painter.clip_rect()).is_positive().then_some(rect) else { return };
    let text = live_readout_text(Some(modulation.effective), modulation.clamped, unit);
    if text.is_empty() {
        return;
    }
    let font = theme::ui_font(theme::TEXT_TINY);
    painter.rect_filled(rect, 2.0, background);
    let clipped = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    widgets::text_in(&clipped, rect, Align2::CENTER_CENTER, &text, font, accent);
}

fn live_pill_width(text: &str, bounds: Rect) -> f32 {
    (text.chars().count() as f32 * 4.7 + 6.0).min(bounds.width())
}

/// Draws the labeled live readout pill right-aligned in `area`, centered vertically. Callers use
/// this when the layout reserved a dedicated line or strip for the readout.
pub(crate) fn paint_live_readout_in(
    painter: &egui::Painter,
    area: Rect,
    modulation: Option<ParamModulation>,
    unit: &str,
    accent: Color32,
    background: Color32,
) {
    let Some(modulation) = modulation.filter(|m| m.effective.is_finite()) else { return };
    if area.width() < 34.0 || area.height() < 11.0 {
        return;
    }
    let text = live_readout_text(Some(modulation.effective), modulation.clamped, unit);
    if text.is_empty() {
        return;
    }
    let width = live_pill_width(&text, area);
    let height = 11.0_f32.min(area.height());
    let rect = Rect::from_min_size(
        Pos2::new((area.right() - width - 2.0).max(area.left() + 1.0), area.center().y - height / 2.0),
        Vec2::new(width, height),
    );
    paint_live_pill(painter, rect, modulation, unit, accent, background);
}

/// A live effective-value readout pill drawn over a mapped control, or just outside a short field
/// so its base value text stays readable. `row` stacks readouts for a dual-axis control. Shows the
/// current effective value and a bound marker when clamped.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_live_readout(
    painter: &egui::Painter,
    bounds: Rect,
    modulation: Option<ParamModulation>,
    unit: &str,
    accent: Color32,
    background: Color32,
    row: usize,
) {
    let Some(modulation) = modulation.filter(|m| m.effective.is_finite()) else { return };
    if bounds.width() < 34.0 || bounds.height() < 13.0 {
        return;
    }
    let text = live_readout_text(Some(modulation.effective), modulation.clamped, unit);
    if text.is_empty() {
        return;
    }
    let width = live_pill_width(&text, bounds);
    let height = 11.0;
    let x = (bounds.right() - width - 2.0).max(bounds.left() + 1.0);
    let rect = if bounds.height() < 22.0 && row == 0 {
        // A short control has no room beside its value text; place the pill just outside it,
        // preferring the side with room inside the current clip.
        let clip = painter.clip_rect();
        let above = bounds.top() - height - 2.0;
        let below = bounds.bottom() + 2.0;
        let y = if above >= clip.top() {
            above
        } else if below + height <= clip.bottom() {
            below
        } else {
            (bounds.bottom() - height - 2.0).max(bounds.top())
        };
        Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height))
    } else {
        let y = (bounds.bottom() - height - 5.0 - row as f32 * (height + 2.0)).max(bounds.top() + 1.0);
        Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height))
    };
    paint_live_pill(painter, rect, modulation, unit, accent, background);
}

/// A labeled live-effective readout ("live 0.75" with a clamp mark), or empty when no finite
/// effective value is available.
pub(crate) fn live_readout_text(effective: Option<f64>, clamped: u8, unit: &str) -> String {
    let Some(effective) = effective.filter(|v| v.is_finite()) else { return String::new() };
    let number = format!("{:.2}", effective);
    let number =
        if number.contains('.') { number.trim_end_matches('0').trim_end_matches('.').to_string() } else { number };
    let unit = if unit.is_empty() { String::new() } else { format!(" {unit}") };
    let clamp = match clamped {
        1 => " min",
        2 => " max",
        _ => "",
    };
    format!("live {number}{unit}{clamp}")
}

/// A live-effective text suffix for a mapping slot, with its clamp mark.
pub(crate) fn live_suffix(effective: Option<f64>, clamped: u8, unit: &str) -> String {
    let text = live_readout_text(effective, clamped, unit);
    if text.is_empty() { String::new() } else { format!(" · {text}") }
}

/// The host-drawn eight mapping slots. In the compact panel they form two columns of four rows;
/// in the expanded panel one column with the range fields and polarity of every mapped target.
pub(crate) fn show_mappings(
    ui: &mut Ui,
    painter: &egui::Painter,
    bounds: Rect,
    state: &PanelState<'_>,
    track: suhina_engine::model::TrackId,
    source_at: &DeviceAt,
    actions: &mut Vec<Action>,
) {
    let colors = crate::detail::device_canvas::colors();
    if !source_at.top() {
        widgets::text_in(
            painter,
            bounds,
            Align2::CENTER_CENTER,
            "Move the LFO onto the track's chain to map parameters",
            theme::ui_font(theme::TEXT_SMALL),
            colors.text_secondary,
        );
        return;
    }
    let slots = state.lfo_slots;
    let expanded = state.expanded;
    let (columns, rows) = if expanded { (1usize, 8usize) } else { (2usize, 4usize) };
    let col_width = bounds.width() / columns as f32;
    let row_height = (bounds.height() / rows as f32).max(14.0);
    let current = armed(ui.ctx());
    for ordinal in 1..=8u8 {
        let index = usize::from(ordinal - 1);
        let (column, row) = if expanded { (0, index) } else { (index / 4, index % 4) };
        let rect = Rect::from_min_size(
            Pos2::new(bounds.left() + column as f32 * col_width, bounds.top() + row as f32 * row_height),
            Vec2::new(col_width, row_height),
        )
        .shrink2(Vec2::new(1.5, 1.0));
        let mapping = slots.iter().find(|s| s.slot == ordinal).and_then(|s| s.mapping.as_ref());
        let row_fill = if mapping.is_some() { colors.control_background } else { colors.panel_background };
        painter.rect_filled(rect, 2.0, row_fill);
        let font = theme::ui_font(theme::TEXT_TINY);
        let number_rect = Rect::from_min_size(rect.min + Vec2::new(4.0, 0.0), Vec2::new(12.0, rect.height()));
        widgets::text_in(
            painter,
            number_rect,
            Align2::CENTER_CENTER,
            &ordinal.to_string(),
            font.clone(),
            colors.text_secondary,
        );

        let right = rect.right() - 3.0;
        let cy = rect.center().y;
        let mut left_after_buttons = right;
        // Unmap button, when there is a mapping.
        if mapping.is_some() {
            let unmap = Rect::from_center_size(Pos2::new(left_after_buttons - 6.0, cy), Vec2::splat(12.0));
            left_after_buttons = unmap.left() - 3.0;
            let label = format!("Unmap LFO slot {ordinal}");
            let response = widgets::button_area(
                ui,
                unmap,
                ui.scope_id().with(("lfo-unmap", track.0, &source_at.0, ordinal)),
                &label,
            )
            .on_hover_text(&label);
            let ink = if response.hovered() { colors.accent } else { colors.text_secondary };
            widgets::text_in(painter, unmap, Align2::CENTER_CENTER, "×", font.clone(), ink);
            if response.clicked() {
                actions.push(Action::new(
                    "lfo.unmap",
                    json!({ "track": track.0, "device": source_at.value(), "slot": ordinal }),
                ));
            }
        }
        // Map button: arms this slot or cancels it.
        let active = current.as_ref().is_some_and(|a| {
            a.track == track && a.source == *source_at && a.source_id == state.device && a.slot == ordinal
        });
        let map_width = if expanded { 44.0 } else { 30.0 };
        let map_rect = Rect::from_center_size(
            Pos2::new(left_after_buttons - map_width / 2.0, cy),
            Vec2::new(map_width, (rect.height() - 4.0).max(12.0)),
        );
        left_after_buttons = map_rect.left() - 4.0;
        let label =
            if active { format!("Cancel mapping LFO slot {ordinal}") } else { format!("Map LFO slot {ordinal}") };
        let response =
            widgets::button_area(ui, map_rect, ui.scope_id().with(("lfo-map", track.0, &source_at.0, ordinal)), &label)
                .on_hover_text(&label);
        let map_fill = if active {
            colors.accent
        } else if response.hovered() {
            colors.control_active
        } else {
            colors.control_background
        };
        painter.rect_filled(map_rect, 2.0, map_fill);
        let map_ink = if active { colors.text_inverse } else { colors.text_primary };
        widgets::text_in(
            painter,
            map_rect,
            Align2::CENTER_CENTER,
            if active { "Cancel" } else { "Map" },
            font.clone(),
            map_ink,
        );
        if response.clicked() {
            toggle_arm(ui.ctx(), track, source_at, state.device, ordinal);
        }

        // Mapped range fields and bipolar polarity in the expanded panel, percent of min and
        // max. These are the mapping's relative 0..1 travel bounds: dragging the mapped control
        // edits only its base anchor through `device.setParam` and never rewrites these fields,
        // while dragging here emits `lfo.setRange` and never touches the base. Both feed the
        // same mapping formula, so the fields and the knob's operating window stay in step.
        if expanded && let Some(mapping) = mapping {
            let field_width = 46.0;
            let max_rect = Rect::from_center_size(
                Pos2::new(left_after_buttons - field_width / 2.0, cy),
                Vec2::new(field_width, rect.height() - 4.0),
            );
            left_after_buttons = max_rect.left() - 4.0;
            let min_rect = Rect::from_center_size(
                Pos2::new(left_after_buttons - field_width / 2.0, cy),
                Vec2::new(field_width, rect.height() - 4.0),
            );
            left_after_buttons = min_rect.left() - 4.0;
            let toggle_rect =
                Rect::from_center_size(Pos2::new(left_after_buttons - 18.0, cy), Vec2::new(36.0, rect.height() - 4.0));
            left_after_buttons = toggle_rect.left() - 4.0;
            let mut min_pct = (mapping.min * 100.0).clamp(0.0, 100.0);
            let mut max_pct = (mapping.max * 100.0).clamp(0.0, 100.0);
            let min_changed = {
                let response = widgets::number_input_at(
                    ui,
                    min_rect,
                    egui::DragValue::new(&mut min_pct).range(0.0..=100.0).speed(0.5).fixed_decimals(0).suffix("%"),
                );
                let changed = response.changed() || response.drag_stopped();
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::SpinButton, true, format!("LFO slot {ordinal} minimum"))
                });
                response
                    .on_hover_text(format!("LFO slot {ordinal}: the low end of its mapping range (min > max inverts)"));
                changed
            };
            let max_changed = {
                let response = widgets::number_input_at(
                    ui,
                    max_rect,
                    egui::DragValue::new(&mut max_pct).range(0.0..=100.0).speed(0.5).fixed_decimals(0).suffix("%"),
                );
                let changed = response.changed() || response.drag_stopped();
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::SpinButton, true, format!("LFO slot {ordinal} maximum"))
                });
                response.on_hover_text(format!("LFO slot {ordinal}: the high end of its mapping range"));
                changed
            };
            if min_changed || max_changed {
                let (min, max) = ((min_pct / 100.0).clamp(0.0, 1.0), (max_pct / 100.0).clamp(0.0, 1.0));
                let gesture = format!(
                    "lfo-range:{}:{}:{}:{}",
                    track.0,
                    source_at.value(),
                    ordinal,
                    if min_changed { "min" } else { "max" }
                );
                actions.push(Action::new(
                    "lfo.setRange",
                    json!({
                        "track": track.0,
                        "device": source_at.value(),
                        "slot": ordinal,
                        "min": min,
                        "max": max,
                        "bipolar": mapping.bipolar,
                        "gesture": gesture,
                    }),
                ));
            }
            let polarity = if mapping.bipolar { "bipolar" } else { "unipolar" };
            let bipolar_label = format!("LFO slot {ordinal} polarity: {polarity}");
            let response = widgets::button_area(
                ui,
                toggle_rect,
                ui.scope_id().with(("lfo-bipolar", track.0, &source_at.0, ordinal)),
                &bipolar_label,
            )
            .on_hover_text(if mapping.bipolar {
                "Bipolar: the LFO swings symmetrically around the base value"
            } else {
                "Unipolar: the LFO adds its min..max span directly"
            });
            painter.rect_filled(toggle_rect, 2.0, colors.control_background);
            widgets::text_in(
                painter,
                toggle_rect,
                Align2::CENTER_CENTER,
                if mapping.bipolar { "Bi" } else { "Uni" },
                font.clone(),
                if response.hovered() { colors.accent } else { colors.text_secondary },
            );
            if response.clicked() {
                actions.push(Action::new(
                    "lfo.setRange",
                    json!({
                        "track": track.0,
                        "device": source_at.value(),
                        "slot": ordinal,
                        "min": mapping.min,
                        "max": mapping.max,
                        "bipolar": !mapping.bipolar,
                        "gesture": format!("lfo-polarity:{}:{}:{}", track.0, source_at.value(), ordinal),
                    }),
                ));
            }
        }

        let text_rect = Rect::from_min_max(
            Pos2::new(number_rect.right() + 2.0, rect.top()),
            Pos2::new(left_after_buttons.max(number_rect.right() + 2.0), rect.bottom()),
        );
        let text = mapping.map_or_else(
            || "Empty".to_owned(),
            |m| format!("{} · {}{}", m.target_name, m.param_name, live_suffix(m.effective, m.clamped, &m.unit)),
        );
        let ink = if mapping.is_some() { colors.text_primary } else { crate::detail::detail_view::hint_ink() };
        let clipped = painter.with_clip_rect(text_rect.intersect(painter.clip_rect()));
        widgets::text_in(&clipped, text_rect, Align2::LEFT_CENTER, &text, font.clone(), ink);
        if let Some(mapping) = mapping {
            let response = ui.interact(
                text_rect,
                ui.scope_id().with(("lfo-slot-target", track.0, &source_at.0, ordinal)),
                Sense::click(),
            );
            let name = format!("LFO slot {ordinal} drives {} of {}", mapping.param_name, mapping.target_name);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name.as_str()));
            let popup =
                egui::Popup::context_menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
            crate::kit::menu::show(popup, |ui| {
                ui.set_min_width(190.0);
                crate::kit::menu::heading(ui, &format!("{} · {}", mapping.target_name, mapping.param_name));
                MappingMenu {
                    track,
                    source: source_at,
                    source_id: state.device,
                    slot: ordinal,
                    param_name: &mapping.param_name,
                    min: mapping.min,
                    max: mapping.max,
                    bipolar: mapping.bipolar,
                }
                .show(ui, actions);
            });
            let clamp = match mapping.clamped {
                1 => " · clamped at minimum",
                2 => " · clamped at maximum",
                _ => "",
            };
            let live = mapping.effective.map_or_else(String::new, |v| {
                format!(
                    " · live {v:.2}{}",
                    if mapping.unit.is_empty() { String::new() } else { format!(" {}", mapping.unit) }
                )
            });
            let tip = format!(
                "LFO slot {ordinal}: {} · {} (range {}% to {}%, {}){live}{clamp}",
                mapping.target_name,
                mapping.param_name,
                (mapping.min * 100.0).round(),
                (mapping.max * 100.0).round(),
                if mapping.bipolar { "bipolar" } else { "unipolar" },
            );
            response.on_hover_text(tip);
            if let Some(effective) = mapping.effective {
                let fraction = mapping.shape.to_normalized(effective) as f32;
                let bar = Rect::from_min_max(
                    Pos2::new(text_rect.left(), text_rect.bottom() - 2.0),
                    Pos2::new(text_rect.right(), text_rect.bottom()),
                );
                paint_delta_bar(
                    painter,
                    bar.expand2(Vec2::new(0.0, 2.0)),
                    None,
                    fraction,
                    mapping.clamped,
                    colors.accent,
                    colors.border,
                );
            }
        }
    }
}
