// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! SDK drawing programs are evaluated only on the UI thread.
use crate::detail::detail_view::{GraphParameter, ParameterTravel};
use crate::kit::menu;
use crate::kit::widgets::{Action, fixed};
use egui::{Color32, Pos2, Rect, Stroke, Vec2};
use serde_json::json;
use std::{cell::RefCell, sync::Arc};
use suhina_device_sdk::{ArrowUnit, DeviceGraph, ui::*};
use suhina_engine::model::TrackId;

/// An `.sd` device's state read into its graph, kept per state so a panel parses it once.
pub(crate) struct Parsed {
    /// The graph, without its panels (they are the fields below).
    pub graph: DeviceGraph,
    /// Its compact panel, shared so the canvas's images can be cached.
    pub canvas: Option<Arc<DeviceUi>>,
    /// Its expanded panel, opened from the device's header.
    pub expanded: Option<Arc<DeviceUi>>,
}
thread_local! {static GRAPHS:RefCell<Vec<(u64,Option<Arc<Parsed>>)>>=const{RefCell::new(Vec::new())};}
pub(crate) fn graph(bytes: &[u8]) -> Option<Arc<Parsed>> {
    if bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hash);
    let key = hash.finish();
    if let Some(found) = GRAPHS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let index = cache.iter().position(|(hash, _)| *hash == key)?;
        let entry = cache.remove(index);
        let found = entry.1.clone();
        cache.push(entry);
        Some(found)
    }) {
        return found;
    }
    let parsed = std::str::from_utf8(bytes).ok().and_then(|text| DeviceGraph::from_sd(text).ok()).map(|mut graph| {
        let canvas = graph.ui.take().map(Arc::new);
        let expanded = graph.expanded.take().map(Arc::new);
        Arc::new(Parsed { graph, canvas, expanded })
    });
    GRAPHS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 64 {
            cache.remove(0);
        }
        cache.push((key, parsed.clone()));
    });
    parsed
}
#[derive(Clone)]
struct Loaded {
    source: Arc<DeviceUi>,
    palette: WidgetPalette,
    images: Vec<Result<egui::TextureHandle, String>>,
    /// Each image's color where a dial's pointer crosses it ([`face_color`]), by asset.
    faces: Vec<Option<Color32>>,
    controls: Vec<Vec<Draw>>,
}

/// The mean color of the round middle of an RGBA image, out to 62% of its half-size where a
/// dial's pointer ends, weighted by alpha: what a pointer line drawn over a device's own knob face
/// must stand out from. `None` for an image with no opaque pixel there.
fn face_color(pixels: &[u8], [width, height]: [usize; 2]) -> Option<Color32> {
    let (cx, cy) = (width as f32 / 2.0, height as f32 / 2.0);
    let reach = cx.min(cy) * 0.62;
    let mut sum = [0.0f64; 4];
    for (i, px) in pixels.as_chunks::<4>().0.iter().enumerate().take(width.saturating_mul(height)) {
        let (x, y) = ((i % width) as f32 + 0.5 - cx, (i / width) as f32 + 0.5 - cy);
        if x * x + y * y > reach * reach {
            continue;
        }
        let alpha = f64::from(px[3]);
        for (total, channel) in sum.iter_mut().zip(&px[..3]) {
            *total += f64::from(*channel) * alpha;
        }
        sum[3] += alpha;
    }
    let mean = |total: f64| (total / sum[3]).round().clamp(0.0, 255.0) as u8;
    (sum[3] > 0.0).then(|| Color32::from_rgb(mean(sum[0]), mean(sum[1]), mean(sum[2])))
}

fn visible_sample_peaks(source: &suhina_engine::AudioData, range: (usize, usize)) -> Vec<f32> {
    sample_channel_peaks(source, range, None)
}

fn sample_channel_peaks(source: &suhina_engine::AudioData, range: (usize, usize), channel: Option<usize>) -> Vec<f32> {
    let range = (range.0.min(source.frames()), range.1.min(source.frames()));
    let mut peaks = vec![0f32; 1024];
    let channels = usize::from(source.channels.max(1));
    let span = range.1.saturating_sub(range.0).max(1);
    for (i, frame) in source
        .samples
        .get(range.0.saturating_mul(channels)..range.1.saturating_mul(channels))
        .unwrap_or_default()
        .chunks(channels)
        .enumerate()
    {
        let bin = i.saturating_mul(1024) / span;
        if let Some(peak) = peaks.get_mut(bin) {
            for (_, &sample) in
                frame.iter().enumerate().filter(|(index, _)| channel.is_none_or(|channel| channel == *index))
            {
                if sample.is_finite() {
                    *peak = peak.max(sample.abs().min(1.));
                }
            }
        }
    }
    if span < peaks.len() {
        let bins = peaks.len();
        for (i, peak) in peaks.iter_mut().enumerate() {
            if let Some(frame) = source
                .samples
                .get(range.0.saturating_add(i.saturating_mul(span) / bins).saturating_mul(channels)..)
                .and_then(|samples| samples.get(..channels))
            {
                *peak = frame
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| channel.is_none_or(|channel| channel == *index))
                    .map(|(_, value)| *value)
                    .filter(|v| v.is_finite())
                    .fold(0f32, |p, v| p.max(v.abs().min(1.)));
            }
        }
    }
    peaks
}

/// A Sampler's waveform under the pointer while a sample is dragged, with the device's path on
/// the track (a Sampler inside a group is named by the path, not its last step).
pub(crate) type SampleTarget = (Rect, TrackId, Vec<usize>);
pub(crate) fn sample_targets_id() -> egui::Id {
    egui::Id::unique("sampler-drop-targets")
}

/// A drum kit's pad under the pointer while a sample is dragged, with the group's path on the
/// track and the pad's index.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PadTarget {
    pub rect: Rect,
    pub track: TrackId,
    /// The drum kit's index on the track: a nested kit's pads are filled from its Sampler panel.
    pub device: usize,
    pub pad: usize,
}
pub(crate) fn pad_targets_id() -> egui::Id {
    egui::Id::unique("drum-pad-drop-targets")
}
#[cfg(test)]
pub(crate) fn sample_source_id(track: TrackId, device: usize) -> egui::Id {
    sample_source_id_at(track, &[device])
}

/// The source id for a Sampler at its full path on the track, so a Sampler inside a drum kit
/// or another group has a source of its own.
pub(crate) fn sample_source_id_at(track: TrackId, path: &[usize]) -> egui::Id {
    egui::Id::unique(("sampler-source", track.0, path))
}

fn keyboard_owner_id() -> egui::Id {
    egui::Id::unique("device-editor-keyboard-controls")
}

/// Register only controls drawn in the expanded canvas, including the next Tab destination.
pub(super) fn collect_editor_keyboard(ctx: &egui::Context, collecting: bool) {
    ctx.data_mut(|data| {
        data.insert_temp(keyboard_owner_id().with("collecting"), collecting);
        if collecting {
            data.get_temp_mut_or_default::<Vec<egui::Id>>(keyboard_owner_id()).clear();
        }
    });
}

/// Focused native editor controls retain keys across frames, instead of launching the grid
/// behind them. Closing the editor or focusing another part of the app restores its shortcuts.
pub(crate) fn owns_keyboard(ctx: &egui::Context) -> bool {
    crate::detail::detail_view::expanded(ctx).is_some()
        && ctx.memory(|memory| memory.focused()).is_some_and(|focused| {
            ctx.data(|data| data.get_temp::<Vec<egui::Id>>(keyboard_owner_id()))
                .is_some_and(|ids| ids.contains(&focused))
        })
}

pub(super) fn remember_keyboard_owner(response: &egui::Response) {
    let in_editor = response.ctx.data_mut(|data| {
        let collecting = data.get_temp::<bool>(keyboard_owner_id().with("collecting")).unwrap_or(false);
        if collecting {
            data.get_temp_mut_or_default::<Vec<egui::Id>>(keyboard_owner_id()).push(response.id);
        }
        collecting
    });
    if in_editor && response.has_focus() {
        response.scroll_to_me(None);
    }
}

pub(crate) fn finish_sample_audition(
    ctx: &egui::Context,
    project: Option<suhina_session::ProjectId>,
    actions: &mut Vec<Action>,
) {
    let id = egui::Id::unique("sample-audition");
    let changed_project = ctx.data_mut(|data| {
        let old = data.get_temp::<Option<suhina_session::ProjectId>>(id.with("project")).flatten();
        data.insert_temp(id.with("project"), project);
        old != project
    });
    if changed_project {
        // Switching project closes the old player; never release a note on the new one.
        ctx.data_mut(|data| data.remove::<(TrackId, u8, f64)>(id));
        return;
    }
    if let Some((track, key, until)) = ctx.data(|d| d.get_temp::<(TrackId, u8, f64)>(id)) {
        let now = ctx.input(|i| i.time);
        if now >= until {
            actions.push(Action::new("preview.noteOff", json!({"track":track.0,"key":key})));
            ctx.data_mut(|d| d.remove::<(TrackId, u8, f64)>(id));
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((until - now).min(0.25)));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SampleView {
    start: f64,
    span: f64,
}
impl Default for SampleView {
    fn default() -> Self {
        Self { start: 0., span: 1. }
    }
}
impl SampleView {
    fn zoomed(self, anchor: f32, factor: f32, field: Rect, frames: usize) -> Self {
        if !factor.is_finite() || factor <= 0. || field.width() <= 0. {
            return self;
        }
        let fraction = f64::from((anchor - field.left()) / field.width()).clamp(0., 1.);
        let span = (self.span / f64::from(factor)).clamp(1. / frames.max(1) as f64, 1.);
        let start = (self.point(anchor, field) - fraction * span).clamp(0., 1. - span);
        Self { start, span }
    }

    fn panned(self, pixels: f32, field: Rect) -> Self {
        if !pixels.is_finite() || field.width() <= 0. {
            return self;
        }
        Self { start: (self.start - f64::from(pixels / field.width()) * self.span).clamp(0., 1. - self.span), ..self }
    }

    fn x(self, point: f64, field: Rect) -> f32 {
        field.left() + ((point - self.start) / self.span) as f32 * field.width()
    }
    fn point(self, x: f32, field: Rect) -> f64 {
        self.start + f64::from((x - field.left()) / field.width()) * self.span
    }
    fn dragged(self, anchor: Pos2, delta: Vec2, field: Rect, frames: usize) -> Self {
        let fraction = f64::from((anchor.x - field.left()) / field.width());
        // Down zooms in, up out.
        let span = (self.span * (f64::from(-delta.y) / 120.).exp()).clamp(1. / frames.max(1) as f64, 1.);
        let start = (self.point(anchor.x, field) - fraction * span - f64::from(delta.x / field.width()) * self.span)
            .clamp(0., 1. - span);
        Self { start, span }
    }
}
#[derive(Clone)]
struct SampleDrag {
    view: SampleView,
    anchor: Pos2,
    selected: Option<usize>,
    points: Arc<[f64]>,
    delta: Vec2,
}
#[derive(Clone)]
struct SamplePeaks {
    source: Arc<suhina_engine::AudioData>,
    range: (usize, usize),
    peaks: Arc<Vec<f32>>,
    right: Option<Arc<Vec<f32>>>,
}
fn nearest_slice(points: &[f64], view: SampleView, field: Rect, pointer: Pos2, start: f64, end: f64) -> Option<usize> {
    let index = points.partition_point(|p| *p < view.point(pointer.x, field));
    [index.checked_sub(1), Some(index)]
        .into_iter()
        .flatten()
        .filter(|&i| {
            points.get(i).is_some_and(|p| *p > start && *p < end && (view.x(*p, field) - pointer.x).abs() <= 6.)
        })
        .min_by(|&a, &b| {
            (view.x(points[a], field) - pointer.x).abs().total_cmp(&(view.x(points[b], field) - pointer.x).abs())
        })
}
fn slice_edit(actions: &mut Vec<Action>, track: TrackId, device: &serde_json::Value, points: Vec<f64>, dragged: bool) {
    let mut params = json!({"track":track.0,"device":device,"points":points});
    if dragged {
        params["gesture"] = crate::interaction::commands::gesture(format_args!("slices:{}:{device}", track.0));
    }
    actions.push(Action::new("device.setSampleSlices", params));
}

fn sample_marker(painter: &egui::Painter, x: f32, top: f32, bottom: f32, marker_color: Color32) {
    let line = [Pos2::new(x, top), Pos2::new(x, bottom)];
    painter.line_segment(line, Stroke::new(2., marker_color));
}

/// The color of slice lines: the waveform's accent turned to the opposite hue, fully saturated
/// and bright, so the lines stand apart from the waveform in any theme.
fn slice_line(accent: Color32) -> Color32 {
    let hsva = egui::ecolor::Hsva::from(accent);
    let hue = if hsva.s < 0.15 { 0.5 } else { (hsva.h + 0.5).fract() };
    Color32::from(egui::ecolor::Hsva::new(hue, 0.85, 1.0, 1.0))
}

/// A time in a source as minutes, seconds and, when it has them, milliseconds: `0:00`,
/// `0:00.480`, `1:02.500`.
fn clock(seconds: f64) -> String {
    let millis = (seconds.max(0.) * 1000.).round().min(f64::from(u32::MAX)) as u32;
    let (minutes, rest, fraction) = (millis / 60_000, millis / 1000 % 60, millis % 1000);
    if fraction == 0 { format!("{minutes}:{rest:02}") } else { format!("{minutes}:{rest:02}.{fraction:03}") }
}

/// The share of a canvas's background artwork under `bounds` (canvas units): its texture and the
/// texture coordinates there, for a host widget that covers what is under it with the canvas's own
/// surface. The background is the canvas's first control when that is one image over the whole
/// canvas; `None` without one.
fn canvas_ground(canvas: &DeviceUi, loaded: &Loaded, [x, y, w, h]: [f32; 4]) -> Option<(egui::TextureId, Rect)> {
    let Some(Widget::Graphic { drawing }) = &canvas.controls.first()?.widget else { return None };
    let [Draw::Image { asset, rect, uv, .. }] = drawing.as_slice() else { return None };
    let [rx, ry, rw, rh] = rect.clone().map(|v| v.evaluate(&|_, _, _| 0.0));
    let [width, height] = canvas.size;
    if rx.abs() > 0.5 || ry.abs() > 0.5 || (rw - width).abs() > 0.5 || (rh - height).abs() > 0.5 {
        return None;
    }
    let index = loaded.source.assets.iter().position(|a| a.id == *asset)?;
    let texture = loaded.images.get(index)?.as_ref().ok()?;
    let [u0, v0, u1, v1] = *uv;
    let u = |at: f32| u0 + (u1 - u0) * at / width.max(1.0);
    let v = |at: f32| v0 + (v1 - v0) * at / height.max(1.0);
    Some((texture.id(), Rect::from_min_max(Pos2::new(u(x), v(y)), Pos2::new(u(x + w), v(y + h)))))
}

/// Plays a slice's note for a moment, as a click on the slice does.
fn audition(ui: &egui::Ui, actions: &mut Vec<Action>, track: TrackId, key: u8) {
    let id = egui::Id::unique("sample-audition");
    if let Some((track, key, _)) = ui.ctx().data(|d| d.get_temp::<(TrackId, u8, f64)>(id)) {
        actions.push(Action::new("preview.noteOff", json!({"track":track.0,"key":key})));
    }
    actions.push(Action::new("preview.noteOn", json!({"track":track.0,"key":key,"velocity":100})));
    let until = ui.input(|i| i.time) + 0.25;
    ui.ctx().data_mut(|d| d.insert_temp(id, (track, key, until)));
}

#[allow(clippy::too_many_arguments)]
fn sample_waveform(
    ui: &mut egui::Ui,
    bounds: Rect,
    parameters: &[GraphParameter],
    track: TrackId,
    at: &crate::detail::detail_view::DeviceAt,
    device: usize,
    path: &[usize],
    address: serde_json::Value,
    actions: &mut Vec<Action>,
    inline_recording: bool,
    style: Option<&crate::kit::element::Computed>,
    inactive: Option<&str>,
) {
    let sample_marker_color = || color(styled_palette(widget_palette(), style).accent);
    let targets = crate::detail::macro_map::of(ui.ctx(), track, at);
    let visible = bounds.intersect(ui.clip_rect());
    if visible.is_positive() {
        // MIDI can start a voice while the transport and read head are idle.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
    }
    let fallback = [device];
    let path = if path.is_empty() { &fallback[..] } else { path };
    let source_id = sample_source_id_at(track, path);
    ui.ctx().data_mut(|data| {
        data.get_temp_mut_or_default::<Vec<SampleTarget>>(sample_targets_id()).push((visible, track, path.to_vec()))
    });
    let source = ui.ctx().data(|data| data.get_temp::<Arc<suhina_engine::AudioData>>(source_id));
    let painter = ui.painter_at(visible);
    let mut look = colors();
    let scoped = styled_palette(widget_palette(), style);
    look.accent = color(scoped.accent);
    look.text_primary = color(scoped.text);
    look.border = color(scoped.border);
    painter.rect_filled(bounds, 0., color(scoped.control));
    let compact = bounds.height() < 100. && inline_recording;
    let field = if compact {
        Rect::from_min_max(
            bounds.min + Vec2::new(8., 8.),
            bounds.max - Vec2::new(8., if inline_recording { 26. } else { 8. }),
        )
    } else {
        // The waveform fills the control; its times sit on the grid lines along its bottom.
        Rect::from_min_max(bounds.min + Vec2::new(6., 4.), bounds.max - Vec2::new(6., 4.))
    };
    let value = |id: &str| parameters.iter().find(|p| p.id == id).map_or(0., |p| p.value) as f32;
    let edit_loop = value("mode") == 0. && value("playback") == 2.;
    // Of a crossed pair the marker further right is the end (`docs/spec/sampler.md`).
    let (first, second) = (
        f64::from(value(if edit_loop { "loop_start" } else { "start" })),
        f64::from(value(if edit_loop { "loop_end" } else { "end" })),
    );
    let (active_start, active_end) = (first.min(second), first.max(second));
    let (source_start, source_end) = {
        let (a, b) = (value("start"), value("end"));
        (a.min(b), a.max(b))
    };
    // Where a boundary can be moved to, kept off the edges: the values here are rounded to f32.
    let boundary_low = active_start + 1e-6;
    let boundary_high = (active_end - 1e-6).max(boundary_low);
    let view_id = source_id.with("view");
    let old = ui.ctx().data(|d| d.get_temp::<(Option<Arc<suhina_engine::AudioData>>, SampleView)>(view_id));
    let mut view = old
        .filter(|(old, _)| match (old.as_ref(), source.as_ref()) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        })
        .map_or(SampleView::default(), |(_, v)| v);
    let slicing = value("mode") == 2. || value("mode") == 0. && value("playback") == 3.;
    let manual = slicing && value("slice_by") == 3.;
    let mut manual_points =
        ui.ctx().data(|d| d.get_temp::<Arc<[f64]>>(source_id.with("manual-points"))).unwrap_or_else(|| {
            let mut points: Vec<_> = parameters
                .iter()
                .filter(|p| {
                    p.id.strip_prefix("slice_").is_some_and(|suffix| suffix.parse::<u8>().is_ok())
                        && p.value > 0.
                        && p.value < 1.
                })
                .map(|p| p.value)
                .collect();
            points.sort_unstable_by(f64::total_cmp);
            points.dedup();
            Arc::from(points)
        });
    let correction_mode = value("mode") == 2.;
    let edits = ui
        .ctx()
        .data(|d| d.get_temp::<Arc<suhina_device_api::sample_edits::SampleEdits>>(source_id.with("slice-edits")));
    let params: Vec<_> = suhina_device_sdk::sample_instrument::PARAMS
        .iter()
        .map(|p| parameters.iter().find(|v| v.id == p.id).map_or(p.default, |v| v.value))
        .collect();
    let mut automatic_points = Vec::new();
    if slicing && let Some(source) = &source {
        let cache_id = source_id.with("slices");
        let cached = ui.ctx().data(|d| {
            d.get_temp::<(Arc<suhina_engine::AudioData>, suhina_device_sdk::sample_instrument::SliceAnalysis)>(cache_id)
        });
        let analysis = if let Some((_, analysis)) = cached.filter(|(old, _)| Arc::ptr_eq(old, source)) {
            analysis
        } else {
            let analysis = suhina_device_sdk::sample_instrument::SliceAnalysis::new(
                &source.samples,
                usize::from(source.channels),
                f64::from(source.sample_rate),
            );
            ui.ctx().data_mut(|d| d.insert_temp(cache_id, (source.clone(), analysis.clone())));
            analysis
        };
        let tempo = ui.ctx().data(|d| d.get_temp::<f64>(egui::Id::unique("sampler-tempo"))).unwrap_or(120.);
        automatic_points = analysis
            .points(&params, source.frames(), f64::from(source.sample_rate), tempo)
            .into_iter()
            .filter(|point| *point > active_start && *point < active_end)
            .collect();
        if let Some(edits) = edits.as_ref().filter(|_| correction_mode) {
            manual_points = Arc::from(
                analysis
                    .edited_points(&params, source.frames(), f64::from(source.sample_rate), tempo, edits)
                    .collect::<Vec<_>>(),
            );
        } else if !manual {
            manual_points = Arc::from(
                analysis
                    .points(&params, source.frames(), f64::from(source.sample_rate), tempo)
                    .into_iter()
                    .filter(|point| *point > active_start && *point < active_end)
                    .collect::<Vec<_>>(),
            );
        }
    }
    let edit_boundary = |actions: &mut Vec<Action>, operation: &str, previous: Option<f64>, point: Option<f64>| {
        let mut params_json = json!({"track":track.0,"device":address,"operation":operation});
        if let Some(point) = point {
            params_json["point"] = json!(point);
        }
        if let Some(previous) = previous {
            params_json["previous"] = json!(previous);
            if !manual
                && automatic_points.contains(&previous)
                && let Some(source) = &source
            {
                params_json["identity"] = json!(suhina_device_sdk::sample_instrument::SliceAnalysis::identity(
                    &params,
                    source.frames(),
                    f64::from(source.sample_rate),
                    previous
                ));
            }
        }
        actions.push(Action::new("device.editSampleSlice", params_json));
    };
    let axis = source.as_ref().and_then(|source| {
        suhina_device_sdk::sample_axis::SampleAxis::new(
            source.frames(),
            f64::from(source.sample_rate),
            f64::from(value("source_bpm")),
            f64::from(value("first_beat")),
        )
    });
    let division =
        [0., 1., 0.5, 0.25, 0.125, 1. / 3., 1. / 6.].get(value("grid_division") as usize).copied().unwrap_or(0.);
    let snap_enabled = value("grid_snap") > 0. && !ui.input(|i| i.modifiers.alt);
    let snap = |point: f64| {
        if snap_enabled { axis.and_then(|axis| axis.snap(point, division)).unwrap_or(point) } else { point }
    };
    let response =
        ui.interact(field, ui.scope_id().with(source_id.with("wave-navigation")), egui::Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Sample waveform"));
    let selected_id = source_id.with("selected-slice");
    let mut selected = ui.ctx().data(|d| d.get_temp::<f64>(selected_id)).unwrap_or(active_start);
    if slicing
        && response.clicked()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let point = view.point(pointer.x, field);
        selected =
            manual_points.iter().copied().take_while(|boundary| *boundary <= point).last().unwrap_or(active_start);
        ui.ctx().data_mut(|d| d.insert_temp(selected_id, selected));
    }
    let selection_start = manual_points
        .iter()
        .copied()
        .rfind(|point| *point > active_start && *point <= selected)
        .unwrap_or(active_start);
    let selection_end =
        manual_points.iter().copied().find(|point| *point > selection_start).unwrap_or(active_end).min(active_end);
    let selected_index =
        manual_points.iter().filter(|point| **point > active_start && **point <= selection_start).count();
    let selected_key =
        (value("root") as usize).checked_add(selected_index).filter(|key| *key <= 127).map(|key| key as u8);
    // A click on a slice picks it and plays it.
    if slicing
        && response.clicked()
        && let Some(key) = selected_key
    {
        audition(ui, actions, track, key);
    }
    let hovered = ui.input(|i| i.pointer.hover_pos()).filter(|p| field.intersect(visible).contains(*p));
    if let Some(pointer) = hovered {
        let (zoom, wheel, shift) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta(), i.modifiers.shift));
        if let Some(source) = &source {
            if zoom != 1. {
                view = view.zoomed(pointer.x, zoom, field, source.frames());
            } else {
                let horizontal = if shift && wheel.x == 0. { wheel.y } else { wheel.x };
                view = view.panned(horizontal, field);
            }
        }
    }
    let pan_id = ui.scope_id().with(source_id.with("middle-pan"));
    let (middle_pressed, middle_down, delta) = ui.input(|i| {
        (
            i.pointer.button_pressed(egui::PointerButton::Middle),
            i.pointer.button_down(egui::PointerButton::Middle),
            i.pointer.delta(),
        )
    });
    let mut panning = ui.ctx().data(|d| d.get_temp::<bool>(pan_id)).unwrap_or(false);
    if middle_pressed {
        panning = hovered.is_some();
    }
    if !middle_down {
        panning = false;
    }
    if panning {
        view = view.panned(delta.x, field);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    ui.ctx().data_mut(|d| d.insert_temp(pan_id, panning));
    response.context_menu(|ui| {
        if slicing {
            if let Some(key) = selected_key {
                let name = crate::interaction::key_name::key_name(key);
                menu::heading(ui, &format!("Slice {} · {name} (MIDI {key})", selected_index + 1));
            }
            if menu::entry(ui, "Zoom to selected slice", None, true).clicked() {
                if let Some(source) = &source {
                    let span = (selection_end - selection_start).clamp(1. / source.frames().max(1) as f64, 1.);
                    view = SampleView { start: selection_start.clamp(0., 1. - span), span };
                }
                ui.close();
            }
            if correction_mode && selection_start > active_start {
                let numeric_id = source_id.with("slice-number");
                let mut position = ui
                    .ctx()
                    .data(|d| d.get_temp::<(f64, f64)>(numeric_id))
                    .filter(|(old, _)| *old == selection_start)
                    .map_or(selection_start, |(_, value)| value);
                // Its place is typed inside, then applied: a click in it keeps it open.
                menu::Entry::new("Move boundary").keep_open().submenu(ui, |ui| {
                    ui.horizontal(|ui| {
                        crate::kit::controls::text(ui, "Boundary (source fraction)");
                        let number =
                            egui::DragValue::new(&mut position).speed(0.0001).range(boundary_low..=boundary_high);
                        crate::kit::widgets::number_input(ui, None, number);
                    });
                    if menu::entry(ui, "Apply boundary", None, true).clicked() {
                        edit_boundary(actions, "move", Some(selection_start), Some(position));
                        ui.close();
                    }
                });
                ui.ctx().data_mut(|d| d.insert_temp(numeric_id, (selection_start, position)));
                if menu::entry(ui, "Delete boundary", None, true).clicked() {
                    edit_boundary(actions, "delete", Some(selection_start), None);
                    ui.close();
                }
            }
        }
        if correction_mode && menu::entry(ui, "Regenerate slices", None, true).clicked() {
            edit_boundary(actions, "regenerate", None, None);
            ui.close();
        }
        // Shared waveform clients expose only commands their parameter contract supports.
        if parameters.iter().any(|p| p.id == "grid_division") {
            menu::submenu(ui, "Grid", false, |ui| {
                for (index, label) in
                    ["Off", "1/4", "1/8", "1/16", "1/32", "1/8 triplet", "1/16 triplet"].iter().enumerate()
                {
                    if menu::item(ui, label, value("grid_division") as usize == index).clicked() {
                        actions.push(Action::new(
                            "device.setParam",
                            json!({"track":track.0,"device":address,"param":"grid_division","value":index}),
                        ));
                        ui.close();
                    }
                }
            });
        }
        if ["source_numerator", "source_denominator"].iter().all(|id| parameters.iter().any(|p| p.id == *id)) {
            // Its count and its note value are set inside, then applied: a click in it keeps it open.
            menu::Entry::new("Source time signature").keep_open().submenu(ui, |ui| {
                let meter_id = source_id.with("meter-edit");
                let mut meter = ui
                    .ctx()
                    .data(|d| d.get_temp::<(f64, usize)>(meter_id))
                    .unwrap_or((f64::from(value("source_numerator")).max(1.), value("source_denominator") as usize));
                ui.horizontal(|ui| {
                    crate::kit::controls::text(ui, "Beats");
                    let number = egui::DragValue::new(&mut meter.0).range(1. ..=16.).speed(1.);
                    crate::kit::widgets::number_input(ui, None, number);
                });
                menu::heading(ui, "Note value");
                for (index, label) in ["2", "4", "8", "16"].iter().enumerate() {
                    if menu::item(ui, label, meter.1 == index).clicked() {
                        meter.1 = index;
                    }
                }
                ui.ctx().data_mut(|d| d.insert_temp(meter_id, meter));
                menu::separator(ui);
                if menu::entry(ui, "Apply time signature", None, true).clicked() {
                    // One undo step: both values in one gesture.
                    for (param, value) in
                        [("source_numerator", meter.0.round()), ("source_denominator", meter.1 as f64)]
                    {
                        actions.push(Action::new(
                        "device.setParam",
                        json!({"track":track.0,"device":address,"param":param,"value":value,"gesture":"source_meter"}),
                    ));
                    }
                    ui.close();
                }
            });
        }
        if parameters.iter().any(|p| p.id == "grid_snap") {
            let snapping = value("grid_snap") > 0.;
            if menu::toggle(ui, "Snap to grid (Alt bypasses)", snapping).clicked() {
                actions.push(Action::new(
                    "device.setParam",
                    json!({"track":track.0,"device":address,"param":"grid_snap","value":u8::from(!snapping)}),
                ));
            }
        }
        if menu::entry(ui, "Show whole sample", None, true).clicked() {
            view = SampleView::default();
            ui.close();
        }
        if menu::entry(ui, "Zoom to source region", None, true).clicked() {
            if let Some(source) = &source {
                let minimum = 1. / source.frames().max(1) as f64;
                let span = (active_end - active_start).clamp(minimum, 1.);
                view = SampleView { start: active_start.clamp(0., 1. - span), span };
            }
            ui.close();
        }
    });
    let nearest = if correction_mode || manual {
        hovered.and_then(|p| nearest_slice(&manual_points, view, field, p, active_start, active_end))
    } else {
        None
    };
    let drag_id = ui.scope_id().with(source_id.with("wave-drag"));
    if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) {
        ui.ctx().data_mut(|d| {
            if d.get_temp::<SampleDrag>(drag_id).is_none() {
                let anchor = response.interact_pointer_pos().unwrap_or(field.center());
                d.insert_temp(
                    drag_id,
                    SampleDrag { view, anchor, selected: nearest, points: manual_points.clone(), delta: Vec2::ZERO },
                );
            }
        });
    }
    let mut drag = ui.ctx().data(|d| d.get_temp::<SampleDrag>(drag_id));
    let click_id = ui.scope_id().with(source_id.with("manual-click"));
    let double_click = if (correction_mode || manual)
        && response.clicked()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let time = ui.input(|i| i.time);
        let options = ui.ctx().options(|o| o.input_options);
        ui.ctx().data_mut(|d| {
            let paired = d.get_temp::<(f64, Pos2)>(click_id).is_some_and(|(last, pos)| {
                time - last <= options.max_double_click_delay && pos.distance(pointer) <= options.max_click_dist
            });
            if paired {
                d.remove::<(f64, Pos2)>(click_id);
            } else {
                d.insert_temp(click_id, (time, pointer));
            }
            paired
        })
    } else {
        false
    };
    if response.dragged() {
        ui.ctx().data_mut(|d| d.remove::<(f64, Pos2)>(click_id));
    }
    if double_click && slicing && source.is_some() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let mut points = manual_points.to_vec();
            if let Some(index) = nearest {
                if correction_mode {
                    edit_boundary(actions, "delete", points.get(index).copied(), None);
                } else {
                    points.remove(index);
                    slice_edit(actions, track, &address, points, false);
                }
            } else {
                let point = snap(view.point(pointer.x, field));
                if point > active_start && point < active_end && point > 0. && point < 1. {
                    if correction_mode {
                        edit_boundary(actions, "add", None, Some(point));
                    } else {
                        points.push(point);
                        slice_edit(actions, track, &address, points, false);
                    }
                }
            }
        }
    } else if (response.dragged_by(egui::PointerButton::Primary)
        || response.drag_stopped_by(egui::PointerButton::Primary))
        && let Some(state) = &mut drag
    {
        let delta = response.interact_pointer_pos().map_or(state.delta, |p| p - state.anchor);
        state.delta = delta;
        if let Some(index) = state.selected {
            let mut points = state.points.to_vec();
            if let Some(point) = points.get_mut(index) {
                *point = snap(state.points[index] + f64::from(delta.x / field.width()) * state.view.span)
                    .max(boundary_low)
                    .min(boundary_high)
                    .clamp(f64::EPSILON, 1. - f64::EPSILON);
                let destination = *point;
                points.sort_unstable_by(f64::total_cmp);
                points.dedup();
                // Preparing the audio graph on each pointer move stalls the UI.
                if response.drag_stopped() && points.as_slice() != state.points.as_ref() {
                    if correction_mode {
                        edit_boundary(actions, "move", state.points.get(index).copied(), Some(destination));
                    } else {
                        slice_edit(actions, track, &address, points.clone(), false);
                    }
                }
                manual_points = Arc::from(points);
            }
        } else if let Some(source) = &source {
            // Away from a boundary, dragging zooms the view, up and down, and moves it sideways.
            view = state.view.dragged(state.anchor, delta, field, source.frames());
        }
    }
    let cursor = if panning {
        egui::CursorIcon::Grabbing
    } else if nearest.is_some() || drag.as_ref().is_some_and(|d| d.selected.is_some()) {
        egui::CursorIcon::ResizeHorizontal
    } else {
        egui::CursorIcon::Default
    };
    response.on_hover_cursor(cursor).on_hover_text(inactive_tooltip(
        if slicing {
            "Drag down to zoom in, up to zoom out, sideways to move. Ctrl+wheel: zoom at pointer. Shift+wheel or middle drag: pan. Click a slice to play it. Right-click: fit or edit. Slice: double-click to add/remove a boundary; drag a line to move it. Alt bypasses snap."
        } else {
            "Drop a local sample. Drag down to zoom in, up to zoom out, sideways to move. Ctrl+wheel: zoom at pointer. Shift+wheel or middle drag: pan. Right-click: fit the view. Drag S/E to set source or loop boundaries."
        },
        inactive,
    ));
    let pointer_down = ui.input(|i| i.pointer.primary_down());
    ui.ctx().data_mut(|d| {
        d.insert_temp(view_id, (source.clone(), view));
        if pointer_down {
            if let Some(state) = drag {
                d.insert_temp(drag_id, state);
            }
        } else {
            d.remove::<SampleDrag>(drag_id);
        }
    });
    let wave_painter = ui.painter_at(field.intersect(visible));
    let active_rect = Rect::from_min_max(
        Pos2::new(view.x(active_start, field), field.top()),
        Pos2::new(view.x(active_end, field), field.bottom()),
    )
    .intersect(field);
    if active_rect.is_positive() {
        wave_painter.rect_filled(active_rect, 0., look.accent.gamma_multiply(0.06));
    }
    if slicing && selection_end > selection_start {
        let selected_rect = Rect::from_min_max(
            Pos2::new(view.x(selection_start, field), field.top()),
            Pos2::new(view.x(selection_end, field), field.bottom()),
        )
        .intersect(field);
        if selected_rect.is_positive() {
            wave_painter.rect_filled(selected_rect, 0., look.accent.gamma_multiply(0.28));
            wave_painter.line_segment(
                [selected_rect.left_bottom(), selected_rect.right_bottom()],
                Stroke::new(3., look.accent),
            );
        }
    }
    let label_y = field.bottom() - 7.;
    if let Some(axis) = axis.filter(|_| division > 0.) {
        // Bound work by the available screen width, even for long sources at high BPM.
        let mut step = division;
        let visible_beats = axis.beat(view.start + view.span) - axis.beat(view.start);
        while visible_beats / step > f64::from(field.width().max(1.) / 12.) {
            step *= 2.;
        }
        let first = (axis.beat(view.start) / step).ceil();
        let mut last_label = field.left() - 140.;
        for index in 0..1024 {
            let beat = (first + f64::from(index)) * step;
            let point = axis.point(beat);
            if point > view.start + view.span {
                break;
            }
            let x = view.x(point, field);
            wave_painter.line_segment(
                [Pos2::new(x, field.top()), Pos2::new(x, field.bottom())],
                Stroke::new(1., look.text_primary.gamma_multiply(0.09)),
            );
            if !compact && x >= last_label + 70. && x <= field.right() - 40. {
                last_label = x;
                let numerator = f64::from(value("source_numerator")).round().clamp(1., 16.);
                let denominator = [2., 4., 8., 16.].get(value("source_denominator") as usize).copied().unwrap_or(4.);
                let source_beat = beat * denominator / 4.;
                let bar = (source_beat / numerator).floor() as i64 + 1;
                let within = source_beat.rem_euclid(numerator) + 1.;
                painter.text(
                    Pos2::new(x + 2., label_y),
                    egui::Align2::LEFT_CENTER,
                    // Bar, beat and, between beats, the sixteenth: 5, 5.3, 5.3.2.
                    match (within.floor(), ((within.fract() * 4.).round() as i64 + 1).min(4)) {
                        (1., 1) => format!("{bar}"),
                        (beat, 1) => format!("{bar}.{beat}"),
                        (beat, sixteenth) => format!("{bar}.{beat}.{sixteenth}"),
                    },
                    crate::kit::theme::ui_font(10.),
                    look.text_primary,
                );
            }
        }
    } else if let Some(source) = &source {
        let duration = source.frames() as f64 / f64::from(source.sample_rate.max(1));
        let visible_seconds = duration * view.span;
        let target_step = visible_seconds / f64::from((field.width() / 64.).max(1.));
        let magnitude = 10f64.powf(target_step.max(f64::MIN_POSITIVE).log10().floor());
        let step = [1., 2., 5., 10.]
            .into_iter()
            .map(|factor| factor * magnitude)
            .find(|step| *step >= target_step)
            .unwrap_or(visible_seconds);
        let first = (duration * view.start / step).ceil();
        let mut last_label = field.left() - 100.;
        for index in 0..1024 {
            let seconds = (first + f64::from(index)) * step;
            if !seconds.is_finite() || duration <= 0. || seconds > duration * (view.start + view.span) {
                break;
            }
            let point = seconds / duration;
            let x = view.x(point, field);
            wave_painter.line_segment(
                [Pos2::new(x, field.top()), Pos2::new(x, field.bottom())],
                Stroke::new(1., look.text_primary.gamma_multiply(0.09)),
            );
            if !compact && x >= last_label + 90. && x <= field.right() - 50. {
                last_label = x;
                painter.text(
                    Pos2::new(view.x(point, field) + 2., label_y),
                    egui::Align2::LEFT_CENTER,
                    clock(seconds),
                    crate::kit::theme::ui_font(10.),
                    look.text_primary,
                );
            }
        }
    }
    let loop_area = Rect::from_min_max(
        Pos2::new(view.x(active_start, field), field.top()),
        Pos2::new(view.x(active_end, field), field.bottom()),
    )
    .intersect(field);
    if edit_loop && loop_area.is_positive() {
        wave_painter.rect_filled(loop_area, 0., look.accent.gamma_multiply(0.12));
    }
    if let Some(source) = &source {
        let frames = source.frames();
        let range = ((view.start * frames as f64) as usize, ((view.start + view.span) * frames as f64).ceil() as usize);
        let cache_id = source_id.with("visible-peaks");
        let cached = ui.ctx().data(|d| d.get_temp::<SamplePeaks>(cache_id));
        let cached = if let Some(cached) = cached.filter(|c| Arc::ptr_eq(&c.source, source) && c.range == range) {
            cached
        } else {
            let peaks = Arc::new(if source.channels > 1 {
                sample_channel_peaks(source, range, Some(0))
            } else {
                visible_sample_peaks(source, range)
            });
            let right = (source.channels > 1).then(|| Arc::new(sample_channel_peaks(source, range, Some(1))));
            let cached = SamplePeaks { source: source.clone(), range, peaks, right };
            ui.ctx().data_mut(|d| d.insert_temp(cache_id, cached.clone()));
            cached
        };
        let lanes = if cached.right.is_some() { 2. } else { 1. };
        for (lane, peaks) in std::iter::once(&cached.peaks).chain(cached.right.iter()).enumerate() {
            let height = field.height() / lanes;
            let center = field.top() + (lane as f32 + 0.5) * height;
            for (i, peak) in peaks.iter().enumerate() {
                let x = field.left() + i as f32 / 1024. * field.width();
                let point = view.point(x, field);
                let color = if point < f64::from(source_start) || point > f64::from(source_end) {
                    look.text_primary.gamma_multiply(0.18)
                } else {
                    look.accent
                };
                let h = peak * height * 0.44;
                wave_painter.line_segment([Pos2::new(x, center - h), Pos2::new(x, center + h)], Stroke::new(1., color));
            }
        }
        if slicing {
            // Each slice from Start to End: every other one on a lighter band, so neighbours stand
            // apart, and the ones past the last key (127) dimmed, with no line: no note plays them.
            let inside = manual_points.iter().copied().filter(|p| *p > active_start && *p < active_end);
            let edges: Vec<f64> =
                std::iter::once(active_start).chain(inside).chain(std::iter::once(active_end)).collect();
            let playable = 128usize.saturating_sub(value("root").max(0.) as usize);
            let line = slice_line(look.accent);
            for (index, pair) in edges.windows(2).enumerate() {
                let [from, to] = [pair[0], pair[1]];
                if to < view.start || from > view.start + view.span {
                    continue;
                }
                let band = Rect::from_min_max(
                    Pos2::new(view.x(from, field), field.top()),
                    Pos2::new(view.x(to, field), field.bottom()),
                )
                .intersect(field);
                if index >= playable {
                    wave_painter.rect_filled(
                        band,
                        0.,
                        crate::kit::style_class::surface_or(colors().panel_background).gamma_multiply(0.6),
                    );
                    continue;
                }
                if index % 2 == 1 {
                    wave_painter.rect_filled(band, 0., look.text_primary.gamma_multiply(0.05));
                }
                if index == 0 {
                    continue;
                }
                let x = view.x(from, field);
                let pinned = manual || edits.as_ref().is_some_and(|edits| edits.pins().contains(&from));
                // A bright line in a color of its own over a dark edge, so it shows over the
                // waveform and over silence, with a tab at its top; one placed by hand is thicker,
                // with a round tab.
                let width = if pinned { 2.5 } else { 1.5 };
                wave_painter.line_segment(
                    [Pos2::new(x, field.top()), Pos2::new(x, field.bottom())],
                    Stroke::new(width + 2., Color32::from_black_alpha(150)),
                );
                wave_painter
                    .line_segment([Pos2::new(x, field.top()), Pos2::new(x, field.bottom())], Stroke::new(width, line));
                if pinned {
                    wave_painter.circle_filled(Pos2::new(x, field.top() + 4.), 4., line);
                } else {
                    wave_painter.add(egui::Shape::convex_polygon(
                        vec![
                            Pos2::new(x - 4., field.top()),
                            Pos2::new(x + 4., field.top()),
                            Pos2::new(x, field.top() + 6.),
                        ],
                        line,
                        Stroke::NONE,
                    ));
                }
            }
        }
    } else {
        wave_painter.text(
            field.center(),
            egui::Align2::CENTER_CENTER,
            "Drop a sample here",
            crate::kit::theme::ui_font(12.),
            look.text_primary,
        );
    }
    let positions =
        ui.ctx().data(|d| d.get_temp::<[Option<f32>; 32]>(source_id.with("position"))).unwrap_or([None; 32]);
    for position in positions.into_iter().flatten() {
        let x = view.x(f64::from(position.clamp(0., 1.)), field);
        wave_painter.line_segment(
            [Pos2::new(x, field.top()), Pos2::new(x, field.bottom())],
            Stroke::new(1., look.text_primary),
        );
    }
    let (start_id, end_id) = if edit_loop { ("loop_start", "loop_end") } else { ("start", "end") };
    let crossed = value(start_id) > value(end_id);
    // The left marker reads S and the right one E, also while one is dragged over the other.
    for (id, caption, offset) in [
        (start_id, if crossed { "E" } else { "S" }, 0.),
        (end_id, if crossed { "S" } else { "E" }, 0.),
        ("position", "G", 40.),
    ] {
        if id == "position" && value("mode") != 1. {
            continue;
        }
        let (origin, span) =
            if id == "position" { (source_start, (source_end - source_start).max(1e-6)) } else { (0., 1.) };
        let x = view.x(f64::from(origin + value(id) * span), field);
        if x < field.left() || x > field.right() {
            continue;
        }
        let y = if compact {
            bounds.top() + 8. + offset * 0.7
        } else {
            field.top() + 6. + offset.min(field.height() * 0.5)
        };
        let marker = Rect::from_center_size(Pos2::new(x, y), Vec2::new(12., if compact { 12. } else { 13. }));
        sample_marker(&painter, x, y, field.bottom(), sample_marker_color());
        painter.rect_filled(marker, 0., sample_marker_color());
        painter.text(
            marker.center(),
            egui::Align2::CENTER_CENTER,
            caption,
            crate::kit::theme::ui_font(10.),
            color(accent_text(sample_marker_color())),
        );
        let response = ui
            .interact(marker, ui.scope_id().with(("sample-marker", track.0, device, id)), egui::Sense::click_and_drag())
            .on_hover_text(format!("Drag {}", id.replace('_', " ")))
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if let Some(p) = parameters.iter().find(|p| p.id == id)
            && let Some(targets) = &targets
        {
            crate::detail::macro_map::menu(&response, track, targets, &[(&p.id, &p.name)], actions);
            if targets.mapping(&p.id).is_some() {
                crate::detail::macro_map::mark(&painter, marker, crate::detail::device_canvas::colors().accent);
            }
        }
        if response.double_clicked() {
            if let Some(p) = parameters.iter().find(|p| p.id == id) {
                actions.push(Action::new(
                    "device.setParam",
                    json!({"track":track.0,"device":address,"param":id,"value":p.default}),
                ));
            }
        } else if (response.dragged() || response.drag_stopped())
            && let Some(pos) = response.interact_pointer_pos()
        {
            let dropped = ((snap(view.point(pos.x, field)) - f64::from(origin)) / f64::from(span)).clamp(0., 1.);
            let gesture = crate::interaction::commands::gesture(format_args!("param:{}:{address}:{id}", track.0));
            actions.push(Action::new(
                "device.setParam",
                json!({"track": track.0, "device": address, "param": id, "value": dropped, "gesture": gesture}),
            ));
            // A drag that ends past the other marker swaps the pair in the same undo step, so the
            // marker on the right is the end in the fields too.
            if response.drag_stopped() && id != "position" {
                let other = if id == start_id { end_id } else { start_id };
                let other_value = f64::from(value(other));
                let (start_value, end_value) =
                    if id == start_id { (dropped, other_value) } else { (other_value, dropped) };
                if start_value > end_value {
                    for (param, value) in [(start_id, end_value), (end_id, start_value)] {
                        actions.push(Action::new(
                            "device.setParam",
                            json!({"track": track.0, "device": address, "param": param, "value": value, "gesture": gesture}),
                        ));
                    }
                }
            }
        }
    }
    if inline_recording {
        sample_recording(
            ui,
            Rect::from_min_size(bounds.right_bottom() - Vec2::new(324., 24.), Vec2::new(316., 22.)),
            track,
            &address,
            source_id,
            actions,
        );
    }
}
fn sample_recording(
    ui: &mut egui::Ui,
    bounds: Rect,
    track: TrackId,
    address: &serde_json::Value,
    source_id: egui::Id,
    actions: &mut Vec<Action>,
) {
    let recording = ui.ctx().data(|d| d.get_temp::<bool>(source_id.with("recording"))).unwrap_or(false);
    let (input, channels, armed) = ui
        .ctx()
        .data(|d| d.get_temp::<(suhina_engine::model::AudioInput, u16, bool)>(source_id.with("input")))
        .unwrap_or_default();
    let record_x = bounds.right() - if recording { 152. } else { 78. };
    let menu = Rect::from_min_size(Pos2::new(record_x - 164., bounds.top()), Vec2::new(160., bounds.height()));
    // A dropdown, as the toolbars' are: its words the input, its menu the input's choices.
    let text = format!("Input: {}", crate::interaction::menus::audio_input_text(&input));
    let id = source_id.with("input-menu");
    let response = crate::kit::widgets::button_area(ui, menu, id, &text);
    // Its ink is picked against the device panel's surface it sits on.
    let surface = crate::kit::style_class::surface_or(colors().panel_background);
    crate::kit::widgets::subtle_dropdown(ui, ui.painter(), menu, &response, &text, surface);
    egui::Popup::menu(&response).show(|ui| {
        if menu::toggle(ui, "Arm track", armed).clicked() {
            actions.push(Action::new("track.setArm", json!({"track":track.0, "armed":!armed})));
        }
        crate::interaction::menus::audio_input_choices(ui, track, &input, channels, actions);
    });
    for (text, on, x) in [(if recording { "Recording" } else { "Record" }, true, 8.), ("Stop", false, 90.)] {
        if !on && !recording {
            continue;
        }
        let button = Rect::from_min_size(
            Pos2::new(record_x + x - 8., bounds.top()),
            Vec2::new(if on { 78. } else { 70. }, bounds.height()),
        );
        // The kit's button, lit (its primary look) while recording; the record dot sits left of
        // its words.
        let words = if on { format!("   {text}") } else { text.to_owned() };
        let id = source_id.with(("record-button", on));
        let response = crate::kit::widgets::button_with_id(ui, ui.painter(), button, id, &words, text, on && recording);
        if on {
            ui.painter().circle_filled(
                Pos2::new(button.left() + 10., button.center().y),
                3.5,
                Color32::from_rgb(225, 72, 86),
            );
        }
        if response.clicked() {
            actions.push(Action::new("device.recordSample", json!({"track": track.0, "device": address, "on": on})));
        }
    }
}
struct EnvelopePlot {
    points: [Pos2; 5],
    field: Rect,
    time_width: f32,
    hold: f32,
    max_time: f64,
}
impl EnvelopePlot {
    fn new(bounds: Rect, values: [f64; 4], max_time: f64, adsr: bool) -> Self {
        let field = bounds.shrink(8.);
        let hold = if adsr { field.width() * 0.25 } else { 0. };
        let mut plot =
            Self { points: [field.left_bottom(); 5], field, time_width: field.width() - hold, hold, max_time };
        let baseline = if adsr { field.bottom() } else { field.center().y };
        let level = field.bottom() - values[2] as f32 * field.height();
        plot.points = [
            Pos2::new(field.left(), baseline),
            Pos2::new(plot.x(values[0]), if adsr { field.top() } else { level }),
            Pos2::new(plot.x(values[0] + values[1]), if adsr { level } else { baseline }),
            Pos2::new(plot.x(values[0] + values[1]) + hold, level),
            Pos2::new(plot.x(values[0] + values[1] + values[3]) + hold, baseline),
        ];
        plot
    }
    fn x(&self, time: f64) -> f32 {
        self.field.left() + ((time.max(0.) / 0.01).ln_1p() / (self.max_time / 0.01).ln_1p()) as f32 * self.time_width
    }
    fn time(&self, x: f32) -> f64 {
        (((x - self.field.left()) / self.time_width).clamp(0., 1.) as f64 * (self.max_time / 0.01).ln_1p()).exp_m1()
            * 0.01
    }
}

/// An envelope's points, each dragging the parameters it stands for, on the device at `at` on
/// `track`, inside a device group too; a right-click on a point maps or unmaps them (`macro_map`).
#[allow(clippy::too_many_arguments)] // the control, where it is drawn and what dispatches for it
fn envelope(
    ui: &mut egui::Ui,
    bounds: Rect,
    control: &CustomControl,
    parameters: &[GraphParameter],
    (track, at): (TrackId, &crate::detail::detail_view::DeviceAt),
    actions: &mut Vec<Action>,
    style: Option<&crate::kit::element::Computed>,
    inactive: Option<&str>,
) {
    let targets = crate::detail::macro_map::of(ui.ctx(), track, at);
    let Some(Widget::Envelope { attack, decay, level, release }) = &control.widget else { return };
    let find = |id: &str| parameters.iter().find(|p| p.id == id);
    let (Some(a), Some(d), Some(l)) = (find(attack), find(decay), find(level)) else { return };
    let r = release.as_deref().and_then(find);
    let adsr = r.is_some();
    // The drawn graph follows live effective values, while drag edits stay anchored to the
    // stored base values so dragging never writes a modulated effective value back as a base.
    let base_values = [a.value, d.value, normalized(l, false), r.map_or(0., |p| p.value)];
    let live_level = live_value(l);
    let live_values = [live_value(a), live_value(d), normalized_value(l, live_level, false), r.map_or(0., live_value)];
    let max_time = (a.max + d.max + r.map_or(0., |p| p.max)).max(0.01);
    let plot = EnvelopePlot::new(bounds, live_values, max_time, adsr);
    let mut palette = colors();
    let scoped = styled_palette(widget_palette(), style);
    palette.accent = color(scoped.accent);
    palette.border = color(scoped.border);
    let painter = ui.painter_at(bounds.intersect(ui.clip_rect()));
    painter.line_segment(
        [plot.points[0], Pos2::new(plot.field.right(), plot.points[0].y)],
        Stroke::new(1., palette.border),
    );
    let count = if adsr { 5 } else { 3 };
    painter.add(egui::Shape::line(plot.points[..count].to_vec(), Stroke::new(1.2, palette.accent)));
    painter.circle_filled(plot.points[0], 2.5, palette.accent);
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let nearest = pointer.and_then(|pos| {
        (1..count)
            .filter(|i| plot.points[*i].distance(pos) <= 11.)
            .min_by(|i, j| plot.points[*i].distance_sq(pos).total_cmp(&plot.points[*j].distance_sq(pos)))
    });
    for index in 1..count {
        let id = ui.scope_id().with(("sd-envelope", track.0, &at.0, &control.id, index));
        let state_id = id.with("press");
        let state = ui.ctx().data(|data| data.get_temp::<([f64; 4], [f64; 4])>(state_id));
        let sense = if nearest == Some(index) || state.is_some() {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::focusable_noninteractive()
        };
        let response = ui.interact(Rect::from_center_size(plot.points[index], Vec2::splat(22.)), id, sense);
        let (time_param, level_param) = match index {
            1 => (Some(a), (!adsr).then_some(l)),
            2 => (Some(d), adsr.then_some(l)),
            3 => (None, Some(l)),
            _ => (r, None),
        };
        let caption = [time_param.map(|p| p.name.as_str()), level_param.map(|p| p.name.as_str())]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" + ");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, &caption));
        let response = response
            .on_hover_text(inactive_tooltip(
                &format!("{caption}: drag point; Shift for precision; double-click resets"),
                inactive,
            ))
            .on_hover_cursor(egui::CursorIcon::Grab);
        if let Some(targets) = &targets {
            let bound: Vec<(&str, &str)> =
                [time_param, level_param].into_iter().flatten().map(|p| (p.id.as_str(), p.name.as_str())).collect();
            crate::detail::macro_map::menu(&response, track, targets, &bound, actions);
        }
        if response.is_pointer_button_down_on() {
            response.request_focus();
            if state.is_none() {
                ui.ctx().data_mut(|data| data.insert_temp(state_id, (base_values, base_values)));
            }
        }
        let focused = response.has_focus();
        let (keys, fine) = ui.input(|i| {
            (
                if focused {
                    Vec2::new(
                        f32::from(i.key_pressed(egui::Key::ArrowRight))
                            - f32::from(i.key_pressed(egui::Key::ArrowLeft)),
                        f32::from(i.key_pressed(egui::Key::ArrowDown)) - f32::from(i.key_pressed(egui::Key::ArrowUp)),
                    )
                } else {
                    Vec2::ZERO
                },
                if i.modifiers.shift { 0.1 } else { 1. },
            )
        });
        let (start, mut next) = state.unwrap_or((base_values, base_values));
        if response.dragged() {
            let initial = EnvelopePlot::new(bounds, start, max_time, adsr);
            let delta = response.total_drag_delta().unwrap_or_default() * fine;
            let point = initial.points[index] + delta;
            match index {
                1 => next[0] = initial.time(point.x).clamp(a.min, a.max),
                2 => next[1] = (initial.time(point.x) - start[0]).clamp(d.min, d.max),
                4 => {
                    if let Some(r) = r {
                        next[3] = (initial.time(point.x - initial.hold) - start[0] - start[1]).clamp(r.min, r.max);
                    }
                }
                _ => {}
            }
            if level_param.is_some() {
                next[2] = (start[2] - f64::from(delta.y / initial.field.height())).clamp(0., 1.);
            }
            ui.ctx().data_mut(|data| data.insert_temp(state_id, (start, next)));
        }
        if response.dragged() || response.drag_stopped() || response.double_clicked() || keys != Vec2::ZERO {
            let mut edits = Vec::new();
            if let Some(p) = time_param {
                let value = next[if index == 1 {
                    0
                } else if index == 2 {
                    1
                } else {
                    3
                }];
                edits.push((
                    p,
                    (value + f64::from(keys.x) * (p.max - p.min) * 0.01 * f64::from(fine)).clamp(p.min, p.max),
                ));
            }
            if let Some(p) = level_param {
                let share = key_share(p, next[2], -f64::from(keys.y) * 0.01 * f64::from(fine));
                edits.push((p, value_at_share(p, share, false)));
            }
            for (p, value) in edits {
                actions.push(Action::new("device.setParam", json!({"track":track.0,"device":at.value(),"param":p.id,"value":if response.double_clicked() { p.default } else { value },"gesture":format!("envelope:{}:{}:{}_{}", track.0, at.value(), control.id, index)})));
            }
        }
        if response.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
            ui.ctx().data_mut(|data| data.remove::<([f64; 4], [f64; 4])>(state_id));
        }
        let active = nearest == Some(index) || response.has_focus() || response.dragged();
        painter.circle_filled(plot.points[index], if active { 5. } else { 4.5 }, palette.accent);
        painter.circle_stroke(
            plot.points[index],
            if active { 5. } else { 4.5 },
            Stroke::new(0.75, palette.panel_background),
        );
    }
}

/// Draws a theme-aware dark scope surface and returns its inner field.
fn scope_surface(
    painter: &egui::Painter,
    bounds: Rect,
    tokens: &Tokens,
    style: Option<&crate::kit::element::Computed>,
) -> Option<Rect> {
    if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
        return None;
    }
    let palette = styled_palette(widget_palette(), style);
    painter.rect_filled(bounds, 3.0, tokens.color([3, 0, 1, 255]));
    painter.rect_stroke(bounds, 3.0, Stroke::new(1.0, color(palette.border)), egui::StrokeKind::Inside);
    let field = bounds.shrink(3.0);
    (field.width() > 1.0 && field.height() > 1.0).then_some(field)
}

/// The value a live graph or scope should draw for `parameter`: the effective modulated value
/// when the engine publishes one, else its base or automated value. Editable controls keep using
/// `GraphParameter::value`, so their base markers and readouts stay anchored while graphs move.
pub(super) fn live_value(parameter: &GraphParameter) -> f64 {
    parameter.modulation.filter(|m| m.effective.is_finite()).map_or(parameter.value, |m| m.effective)
}

fn oscillator_waveform(p: &GraphParameter) -> suhina_dsp::oscillator::Waveform {
    use suhina_dsp::oscillator::Waveform;
    let index = live_value(p).round().max(0.0) as usize;
    let by_name = p.ui.options.get(index).and_then(|label| {
        Some(match label.to_ascii_lowercase().as_str() {
            "sine" => Waveform::Sine,
            "triangle" => Waveform::Triangle,
            "shark tooth" => Waveform::SharkTooth,
            "saturated" => Waveform::Saturated,
            "saw" => Waveform::Saw,
            "pulse" => Waveform::Pulse,
            "rectangle" => Waveform::Rectangle,
            _ => return None,
        })
    });
    by_name.unwrap_or_else(|| {
        if p.max >= 6.0 {
            Waveform::osc1(index).unwrap_or(Waveform::Sine)
        } else {
            Waveform::osc2(index).unwrap_or(Waveform::Sine)
        }
    })
}

fn scope_parameter<'a>(parameters: &'a [GraphParameter], id: &str) -> Option<&'a GraphParameter> {
    parameters.iter().find(|p| p.id == id)
}

/// Two cycles of an oscillator waveform for a scope. `dt` is zero (the ideal edge) because
/// PolyBLEP's edge samples sit halfway between the two levels and a plotted line renders them as
/// a one-sample spike at every discontinuity.
fn oscillator_preview(waveform: suhina_dsp::oscillator::Waveform, shape: f64, samples: usize) -> Vec<f64> {
    let cycles = 2.0;
    let samples = samples.max(1);
    (0..=samples)
        .map(|i| {
            let t = i as f64 / samples as f64;
            suhina_dsp::oscillator::sample(waveform, t * cycles, shape, 0.0)
        })
        .collect()
}

fn oscillator_scope(
    painter: &egui::Painter,
    bounds: Rect,
    wave: &str,
    shape: Option<&str>,
    parameters: &[GraphParameter],
    tokens: &Tokens,
    style: Option<&crate::kit::element::Computed>,
) {
    let Some(field) = scope_surface(painter, bounds, tokens, style) else { return };
    let Some(wave) = scope_parameter(parameters, wave) else { return };
    let waveform = oscillator_waveform(wave);
    let shape_value =
        shape.and_then(|id| scope_parameter(parameters, id)).map_or(0.0, |p| live_value(p).clamp(0.0, 1.0));
    let mid = field.center().y;
    painter.line_segment(
        [Pos2::new(field.left(), mid), Pos2::new(field.right(), mid)],
        Stroke::new(1.0, color([3, 1, 4, 80])),
    );
    let values = oscillator_preview(waveform, shape_value, 160);
    let amplitude = field.height() * 0.42;
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, value)| {
            let t = i as f32 / (values.len() - 1) as f32;
            Pos2::new(field.left() + t * field.width(), mid - *value as f32 * amplitude)
        })
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.6, tokens.color([3, 0, 2, 240]))));
}

fn mix_gain(db: f64) -> f64 {
    let db = if db.is_finite() { db.clamp(-80.0, 12.0) } else { -80.0 };
    10f64.powf(db / 20.0)
}

/// Deterministic white noise for a mix scope sample, in -1..=1.
fn mix_noise_sample(index: usize) -> f64 {
    let mut x = (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(0xD1B5_4A32_D192_ED03);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    ((x >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
}

/// The summed oscillator mix sampled over two cycles of the first source, clamped to -1..=1.
fn oscillator_mix_preview(
    sources: &[OscillatorMixSource],
    noise: Option<&NoiseMixSource>,
    parameters: &[GraphParameter],
    samples: usize,
) -> Vec<f64> {
    let cycles = 2.0;
    let samples = samples.max(1);
    let enabled = |id: &Option<String>| {
        id.as_deref().and_then(|id| scope_parameter(parameters, id)).is_none_or(|p| live_value(p) >= 0.5)
    };
    let pitch = |source: &OscillatorMixSource| {
        let octave = source.octave.as_deref().and_then(|id| scope_parameter(parameters, id)).map_or(0.0, live_value);
        let detune = source.detune.as_deref().and_then(|id| scope_parameter(parameters, id)).map_or(0.0, live_value);
        octave + detune / 12.0
    };
    let reference = sources.first().map(pitch).unwrap_or(0.0);
    let active: Vec<_> = sources
        .iter()
        .filter_map(|source| {
            if !enabled(&source.enabled) {
                return None;
            }
            let wave = oscillator_waveform(scope_parameter(parameters, &source.wave)?);
            let shape = source
                .shape
                .as_deref()
                .and_then(|id| scope_parameter(parameters, id))
                .map_or(0.0, |p| live_value(p).clamp(0.0, 1.0));
            let gain = scope_parameter(parameters, &source.gain).map_or(0.0, |p| mix_gain(live_value(p)));
            let ratio = 2f64.powf(pitch(source) - reference);
            Some((wave, shape, gain, ratio))
        })
        .collect();
    let noise_gain = noise.filter(|noise| enabled(&noise.enabled)).and_then(|noise| {
        let gain = scope_parameter(parameters, &noise.gain).map_or(0.0, |p| mix_gain(live_value(p)));
        (gain > 0.0).then_some(gain)
    });
    (0..=samples)
        .map(|i| {
            let t = i as f64 / samples as f64;
            let mut sum = 0.0;
            for &(waveform, shape, gain, ratio) in &active {
                sum += gain * suhina_dsp::oscillator::sample(waveform, t * cycles * ratio, shape, 0.0);
            }
            if let Some(gain) = noise_gain {
                sum += gain * mix_noise_sample(i);
            }
            sum.clamp(-1.0, 1.0)
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn oscillator_mix_scope(
    painter: &egui::Painter,
    bounds: Rect,
    sources: &[OscillatorMixSource],
    noise: Option<&NoiseMixSource>,
    parameters: &[GraphParameter],
    tokens: &Tokens,
    style: Option<&crate::kit::element::Computed>,
) {
    let Some(field) = scope_surface(painter, bounds, tokens, style) else { return };
    let mid = field.center().y;
    painter.line_segment(
        [Pos2::new(field.left(), mid), Pos2::new(field.right(), mid)],
        Stroke::new(1.0, color([3, 1, 4, 80])),
    );
    let values = oscillator_mix_preview(sources, noise, parameters, 160);
    let amplitude = field.height() * 0.42;
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, value)| {
            let t = i as f32 / (values.len() - 1) as f32;
            Pos2::new(field.left() + t * field.width(), mid - *value as f32 * amplitude)
        })
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.6, tokens.color([3, 0, 2, 240]))));
}

#[allow(clippy::too_many_arguments)]
fn modulation_scope(
    painter: &egui::Painter,
    bounds: Rect,
    shape: &str,
    amount: Option<&str>,
    enabled: Option<&str>,
    parameters: &[GraphParameter],
    tokens: &Tokens,
    style: Option<&crate::kit::element::Computed>,
) {
    let Some(field) = scope_surface(painter, bounds, tokens, style) else { return };
    let Some(shape_param) = scope_parameter(parameters, shape) else { return };
    let index = live_value(shape_param).round().max(0.0) as usize;
    let wave = suhina_dsp::lfo::ModShape::from_index(index).unwrap_or(suhina_dsp::lfo::ModShape::Sine);
    let on = enabled.and_then(|id| scope_parameter(parameters, id)).is_none_or(|p| live_value(p) >= 0.5);
    let level = if on {
        amount.and_then(|id| scope_parameter(parameters, id)).map_or(1.0, |p| live_value(p).clamp(0.0, 1.0))
    } else {
        0.0
    };
    let mid = field.center().y;
    painter.line_segment(
        [Pos2::new(field.left(), mid), Pos2::new(field.right(), mid)],
        Stroke::new(1.0, color([3, 1, 4, 80])),
    );
    let samples = 160;
    let cycles = if wave.is_one_shot() { 1.0 } else { 2.0 };
    let amplitude = field.height() * 0.44;
    let points: Vec<Pos2> = (0..=samples)
        .map(|i| {
            let t = i as f64 / samples as f64;
            let value = suhina_dsp::lfo::mod_wave(wave, t * cycles, 7) * level;
            Pos2::new(field.left() + (t as f32) * field.width(), mid - value as f32 * amplitude)
        })
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.6, tokens.color([3, 0, 3, 240]))));
}

#[allow(clippy::too_many_arguments)]
fn filter_scope(
    painter: &egui::Painter,
    bounds: Rect,
    mode: &str,
    cutoff: &str,
    resonance: Option<&str>,
    parameters: &[GraphParameter],
    tokens: &Tokens,
    style: Option<&crate::kit::element::Computed>,
) {
    let Some(field) = scope_surface(painter, bounds, tokens, style) else { return };
    let Some(mode) = scope_parameter(parameters, mode) else { return };
    let Some(cutoff) = scope_parameter(parameters, cutoff) else { return };
    let kind = suhina_dsp::synth_filter::FilterKind::from_index(live_value(mode).round().max(0.0) as usize)
        .unwrap_or(suhina_dsp::synth_filter::FilterKind::LowPass);
    let cutoff_hz = live_value(cutoff).clamp(20.0, 20_000.0);
    let resonance = resonance.and_then(|id| scope_parameter(parameters, id)).map_or(0.0, live_value);
    let grid = color([3, 1, 4, 60]);
    for hz in [50.0f64, 100.0, 200.0, 500.0, 1_000.0, 2_000.0, 5_000.0, 10_000.0] {
        let t = ((hz / 20.0).ln() / (20_000.0f64 / 20.0).ln()) as f32;
        let x = field.left() + t * field.width();
        painter.vline(x, field.y_range(), Stroke::new(0.7, grid));
    }
    let zero_db = filter_scope_y(field, 0.0);
    painter.hline(field.x_range(), zero_db, Stroke::new(0.8, grid));
    let cutoff_share = ((cutoff_hz.max(20.0).ln() - 20.0f64.ln()) / (20_000.0f64.ln() - 20.0f64.ln())) as f32;
    let cutoff_x = field.left() + cutoff_share.clamp(0.0, 1.0) * field.width();
    painter.vline(cutoff_x, field.y_range(), Stroke::new(0.8, color([3, 1, 4, 110])));
    let points = filter_scope_points(kind, cutoff_hz, resonance, field, 128);
    let curve = painter.with_clip_rect(field.intersect(painter.clip_rect()));
    curve.add(egui::Shape::line(points, Stroke::new(1.6, tokens.color([3, 0, 5, 240]))));
}

/// Vertical position in the filter response plot for gain `db`, without clamping: curves past the
/// top or bottom leave the plot and are clipped there rather than flat-lining on its edge.
fn filter_scope_y(field: Rect, db: f64) -> f32 {
    let (max_db, min_db) = (18.0f64, -48.0f64);
    let share = ((max_db - db) / (max_db - min_db)) as f32;
    field.top() + share * field.height()
}

/// The filter response curve over 20 Hz to 20 kHz at `samples` intervals, in plot pixels.
fn filter_scope_points(
    kind: suhina_dsp::synth_filter::FilterKind,
    cutoff_hz: f64,
    resonance: f64,
    field: Rect,
    samples: usize,
) -> Vec<Pos2> {
    (0..=samples)
        .map(|i| {
            let t = i as f64 / samples as f64;
            let hz = 20.0 * (20_000.0f64 / 20.0).powf(t);
            let magnitude =
                suhina_dsp::synth_filter::response_magnitude(kind, cutoff_hz, resonance, 48_000.0, hz).max(1e-6);
            let db = 20.0 * magnitude.log10();
            Pos2::new(field.left() + (t as f32) * field.width(), filter_scope_y(field, db))
        })
        .collect()
}

/// The Tilt and Hold values for a pointer position over a cycling-envelope scope.
fn cycling_values(tilt: &GraphParameter, hold: &GraphParameter, bounds: Rect, pointer: Pos2) -> (f64, f64) {
    let nx = f64::from(((pointer.x - bounds.left()) / bounds.width().max(1.0)).clamp(0.0, 1.0));
    let ny = f64::from((1.0 - (pointer.y - bounds.top()) / bounds.height().max(1.0)).clamp(0.0, 1.0));
    (tilt.min + nx * (tilt.max - tilt.min), hold.min + ny * (hold.max - hold.min))
}

/// The Tilt and Hold values for a pointer drag from `press` over a cycling-envelope scope,
/// starting from the `start` base values: a modulated axis moves by the pointer's travel from its
/// base share, so pressing the live curve never snaps the base to the effective value. An
/// unmodulated axis follows the pointer position as before.
fn cycling_values_anchored(
    tilt: &GraphParameter,
    hold: &GraphParameter,
    bounds: Rect,
    pointer: Pos2,
    press: Pos2,
    start: (f64, f64),
) -> (f64, f64) {
    let (absolute_tilt, absolute_hold) = cycling_values(tilt, hold, bounds, pointer);
    let dx = f64::from((pointer.x - press.x) / bounds.width().max(1.0));
    let dy = -f64::from((pointer.y - press.y) / bounds.height().max(1.0));
    let modulated = |p: &GraphParameter| p.modulation.is_some_and(|m| m.effective.is_finite());
    let tilt_value =
        if modulated(tilt) { (start.0 + dx * (tilt.max - tilt.min)).clamp(tilt.min, tilt.max) } else { absolute_tilt };
    let hold_value =
        if modulated(hold) { (start.1 + dy * (hold.max - hold.min)).clamp(hold.min, hold.max) } else { absolute_hold };
    (tilt_value, hold_value)
}

#[allow(clippy::too_many_arguments)]
fn cycling_scope(
    ui: &mut egui::Ui,
    bounds: Rect,
    control: &CustomControl,
    tilt_id: &str,
    hold_id: &str,
    parameters: &[GraphParameter],
    track: TrackId,
    at: &crate::detail::detail_view::DeviceAt,
    actions: &mut Vec<Action>,
    tokens: &Tokens,
    style: Option<&crate::kit::element::Computed>,
) -> Option<egui::Response> {
    let (Some(tilt), Some(hold)) = (scope_parameter(parameters, tilt_id), scope_parameter(parameters, hold_id)) else {
        return None;
    };
    let response = ui.interact(
        bounds,
        ui.scope_id().with(("sd-cycling", track.0, &at.0, &control.id)),
        egui::Sense::click_and_drag(),
    );
    let response = if control.tooltip.is_empty() {
        response.on_hover_text("Horizontal: Tilt; vertical: Hold; double-click resets")
    } else {
        response.on_hover_text(format!("{}; double-click resets", control.tooltip))
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &control.name));
    let painter = ui.painter_at(bounds.intersect(ui.clip_rect()));
    if let Some(field) = scope_surface(&painter, bounds, tokens, style) {
        let samples = 160;
        let live_tilt = live_value(tilt).clamp(0.0, 1.0);
        let live_hold = live_value(hold).clamp(0.0, 1.0);
        let points: Vec<Pos2> = (0..=samples)
            .map(|i| {
                let t = i as f64 / samples as f64;
                let value = suhina_dsp::envelope::cycling(live_tilt, live_hold, t) as f32;
                Pos2::new(
                    field.left() + (i as f32 / samples as f32) * field.width(),
                    field.bottom() - value * field.height(),
                )
            })
            .collect();
        painter.line_segment(
            [Pos2::new(field.left(), field.bottom()), Pos2::new(field.right(), field.bottom())],
            Stroke::new(1.0, color([3, 1, 4, 80])),
        );
        painter.add(egui::Shape::line(points, Stroke::new(1.6, tokens.color([3, 0, 4, 240]))));
    }
    let gesture = crate::interaction::commands::gesture(format_args!("{}_cycling", control.id));
    let mut send = |param: &GraphParameter, value: f64| {
        actions.push(Action::new(
            "device.setParam",
            json!({
                "track": track.0, "device": at.value(), "param": param.id, "value": value,
                "gesture": gesture.clone()
            }),
        ));
    };
    let start_id = response.id.with("cycling-start");
    if response.drag_started() {
        ui.data_mut(|data| data.insert_temp(start_id, (tilt.value, hold.value)));
    } else if !ui.input(|i| i.pointer.primary_down()) {
        ui.data_mut(|data| data.remove::<(f64, f64)>(start_id));
    }
    let start = ui.data(|data| data.get_temp::<(f64, f64)>(start_id)).unwrap_or((tilt.value, hold.value));
    let modulated = tilt.modulation.is_some_and(|m| m.effective.is_finite())
        || hold.modulation.is_some_and(|m| m.effective.is_finite());
    if response.double_clicked() {
        send(tilt, tilt.default);
        send(hold, hold.default);
    } else if (response.clicked() || response.dragged())
        && let Some(pointer) = ui.input(|i| i.pointer.interact_pos())
    {
        let (tilt_value, hold_value) = if modulated {
            let press = ui.input(|i| i.pointer.press_origin()).unwrap_or(pointer);
            cycling_values_anchored(tilt, hold, bounds, pointer, press, start)
        } else {
            cycling_values(tilt, hold, bounds, pointer)
        };
        if (tilt_value - tilt.value).abs() > 1e-12 || (response.clicked() && !modulated) {
            send(tilt, tilt_value);
        }
        if (hold_value - hold.value).abs() > 1e-12 || (response.clicked() && !modulated) {
            send(hold, hold_value);
        }
    }
    if response.clicked() || response.dragged() {
        response.request_focus();
    }
    Some(response)
}

fn rgba(color: egui::Color32) -> [u8; 4] {
    color.to_srgba_unmultiplied()
}
/// The ink that reads on `fill`: dark on a light color, white on a dark one.
pub(crate) fn ink_on(fill: egui::Color32) -> egui::Color32 {
    let [r, g, b, a] = accent_text(fill);
    egui::Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn accent_text(accent: egui::Color32) -> [u8; 4] {
    let [r, g, b, _] = accent.to_srgba_unmultiplied();
    let luminance = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    if luminance > 145.0 { [29, 28, 26, 255] } else { [255, 255, 255, 255] }
}
/// The colors a device's canvas draws with, read from the `device-canvas` element in the scope of
/// the device's panel: its `color` the text, its `background-color` the controls, its
/// `border-color` the lines and its `accent-color` the accent; its kinds `secondary`, `value` and
/// `inverse` (`color`) the other texts, `panel`, `window` and `active` (`background-color`) the
/// other fills. A canvas reads them once a frame ([`Colors::enter`]), so its drawings take them
/// from one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Colors {
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_value: Color32,
    pub text_inverse: Color32,
    pub window_background: Color32,
    pub panel_background: Color32,
    pub control_background: Color32,
    pub control_active: Color32,
    pub border: Color32,
    pub accent: Color32,
}

thread_local! {
    /// The colors of the canvas being drawn, while one is.
    static COLORS: std::cell::Cell<Option<Colors>> = const { std::cell::Cell::new(None) };
}

impl Colors {
    /// What the sheet gives a canvas drawn here.
    fn look() -> Self {
        use crate::kit::element::DEVICE_CANVAS;
        let kind = |kind| DEVICE_CANVAS.attribute("kind", kind).look();
        let canvas = DEVICE_CANVAS.look();
        Self {
            text_primary: canvas.color(),
            text_secondary: kind("secondary").color(),
            text_value: kind("value").color(),
            text_inverse: kind("inverse").color(),
            window_background: kind("window").background(),
            panel_background: kind("panel").background(),
            control_background: canvas.background(),
            control_active: kind("active").background(),
            border: canvas.border(),
            accent: canvas.accent(),
        }
    }

    /// Reads the colors for the canvas about to be drawn, and keeps them until the value is
    /// dropped.
    fn enter() -> ColorsScope {
        ColorsScope(COLORS.with(|colors| colors.replace(Some(Self::look()))))
    }
}

/// Puts back the colors of the canvas that was being drawn before.
struct ColorsScope(Option<Colors>);

impl Drop for ColorsScope {
    fn drop(&mut self) {
        COLORS.with(|colors| colors.set(self.0));
    }
}

/// The colors of the canvas being drawn; read afresh where none is.
pub(crate) fn colors() -> Colors {
    COLORS.with(std::cell::Cell::get).unwrap_or_else(Colors::look)
}

fn widget_palette() -> WidgetPalette {
    let colors = colors();
    WidgetPalette {
        text: rgba(colors.text_primary),
        panel: rgba(colors.panel_background),
        control: rgba(colors.control_background),
        border: rgba(colors.border),
        accent: rgba(colors.accent),
        accent_text: accent_text(colors.accent),
    }
}
/// The widget palette of a control with `style`, its element's: colors its CSS writes
/// (`color`, `background-color`, `border-color`, `accent-color`) replace the theme's.
fn styled_palette(mut palette: WidgetPalette, style: Option<&crate::kit::element::Computed>) -> WidgetPalette {
    let Some(style) = style else { return palette };
    if style.authored.color {
        palette.text = rgba(style.color);
    }
    if style.authored.background {
        palette.control = rgba(style.background);
    }
    if style.authored.border {
        palette.border = rgba(style.border);
    }
    if style.authored.accent {
        palette.accent = rgba(style.accent);
        palette.accent_text = accent_text(style.accent);
    }
    palette
}

/// A control's drawings in a palette other than the panel's, kept so a styled control is not
/// rebuilt every frame. Bounded; cleared when full.
fn styled_drawings(
    ctx: &egui::Context,
    loaded: &Loaded,
    control: &CustomControl,
    palette: WidgetPalette,
) -> Arc<[Draw]> {
    type Cache = std::collections::HashMap<(usize, usize, [[u8; 4]; 6]), Arc<[Draw]>>;
    let key = egui::Id::unique("sd-styled-drawings");
    let index = loaded.source.controls.iter().position(|c| std::ptr::eq(c, control)).unwrap_or(usize::MAX);
    let colors = [palette.text, palette.panel, palette.control, palette.border, palette.accent, palette.accent_text];
    let cache_key = (Arc::as_ptr(&loaded.source) as usize, index, colors);
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<std::sync::Mutex<Cache>>>(key).clone());
    let Ok(mut cache) = cache.lock() else { return control.drawings_with_palette(&palette).into_owned().into() };
    if let Some(found) = cache.get(&cache_key) {
        return found.clone();
    }
    let drawings: Arc<[Draw]> = control.drawings_with_palette(&palette).into_owned().into();
    if cache.len() >= 512 {
        cache.clear();
    }
    cache.insert(cache_key, drawings.clone());
    drawings
}

fn images(ctx: &egui::Context, source: &Arc<DeviceUi>) -> Arc<Loaded> {
    let palette = widget_palette();
    let key = egui::Id::unique("sd-image-cache");
    let mut cache = ctx.data_mut(|d| d.get_temp::<Vec<Arc<Loaded>>>(key)).unwrap_or_default();
    if let Some(found) = cache.iter().find(|v| Arc::ptr_eq(&v.source, source) && v.palette == palette) {
        return found.clone();
    }
    let mut faces = Vec::with_capacity(source.assets.len());
    let images = source
        .assets
        .iter()
        .map(|a| {
            a.decode_rgba()
                .map(|(pixels, size)| {
                    faces.push(face_color(&pixels, size));
                    ctx.load_texture(
                        &a.id,
                        egui::ColorImage::from_rgba_unmultiplied(size, &pixels),
                        // Mipmapped, so an image larger than it is drawn (a panel's artwork at
                        // three times its points, for a high-DPI screen) stays smooth when drawn
                        // smaller.
                        egui::TextureOptions {
                            wrap_mode: egui::TextureWrapMode::Repeat,
                            mipmap_mode: Some(egui::TextureFilter::Linear),
                            ..egui::TextureOptions::LINEAR
                        },
                    )
                })
                .map_err(|e| {
                    faces.push(None);
                    e.to_string()
                })
        })
        .collect();
    let controls = source.controls.iter().map(|c| c.drawings_with_palette(&palette).into_owned()).collect();
    let loaded = Arc::new(Loaded { source: source.clone(), palette, images, faces, controls });
    cache.push(loaded.clone());
    if cache.len() > 8 {
        cache.remove(0);
    }
    ctx.data_mut(|d| d.insert_temp(key, cache));
    loaded
}
/// A canvas's parameters by id. A large panel holds thousands of controls, most of them hidden, and
/// each asks after its parameters every frame.
struct Values<'a> {
    by_id: std::collections::HashMap<&'a str, &'a GraphParameter>,
    /// What `#time` reads, in seconds.
    time: f64,
}

impl<'a> Values<'a> {
    /// The first of a name wins, as a search through the list would have it.
    fn new(parameters: &'a [GraphParameter]) -> Self {
        Self { by_id: parameters.iter().rev().map(|p| (p.id.as_str(), p)).collect(), time: 0.0 }
    }

    fn get(&self, id: &str) -> Option<&'a GraphParameter> {
        self.by_id.get(id).copied()
    }

    /// What an expression reads for `id`.
    fn read(&self, id: &str, norm: bool, log: bool) -> f64 {
        self.read_with(id, norm, log, false)
    }

    /// What a live display or graph expression reads for `id`: its effective modulated value
    /// when the engine publishes one, else its base or automated value.
    fn read_live(&self, id: &str, norm: bool, log: bool) -> f64 {
        self.read_with(id, norm, log, true)
    }

    fn read_with(&self, id: &str, norm: bool, log: bool, live: bool) -> f64 {
        match self.get(id) {
            Some(p) => {
                let value = if live { live_value(p) } else { p.value };
                if norm { normalized_value(p, value, log) } else { value }
            }
            None if id == suhina_device_sdk::ui::TIME_ID => self.time,
            None => 0.0,
        }
    }
}

/// One axis of a handle: the binding and the parameter it moves.
#[derive(Clone, Copy)]
struct HandleAxis<'a> {
    logarithmic: bool,
    drag_scale: f32,
    parameter: &'a GraphParameter,
}

impl HandleAxis<'_> {
    /// How far along its travel the stored base value is. A negative drag scale runs the travel
    /// the other way (a rate: further along is slower).
    fn share(self) -> f64 {
        let share = normalized(self.parameter, self.logarithmic);
        if self.drag_scale < 0.0 { 1.0 - share } else { share }
    }

    /// How far along its travel the live effective value is, for drawing and hit testing.
    fn live_share(self) -> f64 {
        let share = normalized_value(self.parameter, live_value(self.parameter), self.logarithmic);
        if self.drag_scale < 0.0 { 1.0 - share } else { share }
    }

    /// Whether LFO modulation currently gives this axis a live effective value to draw.
    fn modulated(self) -> bool {
        self.parameter.modulation.is_some_and(|m| m.effective.is_finite())
    }

    /// The value at `share` of its travel.
    fn value_at(self, share: f64) -> f64 {
        let share = share.clamp(0.0, 1.0);
        let t = if self.drag_scale < 0.0 { 1.0 - share } else { share };
        value_at_share(self.parameter, t, self.logarithmic)
    }
}

/// How a [`Widget::Handle`] looks and moves, read from its widget.
struct HandleStyle<'a> {
    color: [u8; 4],
    span: Option<&'a [suhina_device_sdk::ui::UiValue; 2]>,
    offset: Option<&'a suhina_device_sdk::ui::UiValue>,
    dot: bool,
    relative: bool,
    hollow: bool,
}

/// A line or a point on a drawing, dragged directly ([`Widget::Handle`]).
#[allow(clippy::too_many_arguments)]
fn handle(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    (canvas, bounds, stretch): (Rect, Rect, Vec2),
    control: &suhina_device_sdk::ui::CustomControl,
    style: HandleStyle<'_>,
    parameters: &[GraphParameter],
    (track, at): (TrackId, &crate::detail::detail_view::DeviceAt),
    actions: &mut Vec<Action>,
) -> Option<egui::Response> {
    let HandleStyle { color: line_color, span, offset, dot, relative, hollow } = style;
    /// How far from its line or dot a handle is grabbed, in points.
    const GRAB: f32 = 7.0;
    let axis = |binding: Option<&'_ suhina_device_sdk::ui::UiBinding>| {
        binding.and_then(|binding| {
            let parameter = parameters.iter().find(|p| p.id == binding.parameter)?;
            Some((binding.logarithmic, binding.drag_scale, parameter))
        })
    };
    let (x_axis, y_axis) = (axis(control.x.as_ref()), axis(control.y.as_ref()));
    let x_axis = x_axis.map(|(logarithmic, drag_scale, parameter)| HandleAxis { logarithmic, drag_scale, parameter });
    let y_axis = y_axis.map(|(logarithmic, drag_scale, parameter)| HandleAxis { logarithmic, drag_scale, parameter });
    // The handle's position and line follow live effective values, including the offset and
    // span expressions that place a point on a moving graph, while its drag edits stay anchored
    // to the stored base values.
    let lookup = |id: &str, norm: bool, log: bool| {
        parameters.iter().find(|p| p.id == id).map_or(0.0, |p| {
            let value = live_value(p);
            if norm { normalized_value(p, value, log) } else { value }
        })
    };
    let bounds = offset.map_or(bounds, |by| {
        let by = by.evaluate(&lookup);
        bounds.translate(if x_axis.is_some() { Vec2::new(by * stretch.x, 0.0) } else { Vec2::new(0.0, by * stretch.y) })
    });
    let across = |origin: f32, scale: f32, whole: (f32, f32)| {
        span.map_or(whole, |[a, b]| (origin + a.evaluate(&lookup) * scale, origin + b.evaluate(&lookup) * scale))
    };
    let at_x = x_axis.map(|a| bounds.left() + a.live_share() as f32 * bounds.width());
    let at_y = y_axis.map(|a| bounds.bottom() - a.live_share() as f32 * bounds.height());
    // What is drawn and grabbed: a point at both values, or a line across the other axis.
    let (line, center, grab) = match (at_x, at_y) {
        (Some(x), Some(y)) => {
            let center = Pos2::new(x, y);
            (None, center, Rect::from_center_size(center, Vec2::splat(GRAB * 2.0)))
        }
        (Some(x), None) => {
            let (from, to) = across(canvas.top(), stretch.y, (bounds.top(), bounds.bottom()));
            let grab = Rect::from_min_max(Pos2::new(x - GRAB, from), Pos2::new(x + GRAB, to));
            (Some([Pos2::new(x, from), Pos2::new(x, to)]), Pos2::new(x, (from + to) / 2.0), grab)
        }
        (None, Some(y)) => {
            let (from, to) = across(canvas.left(), stretch.x, (bounds.left(), bounds.right()));
            let grab = Rect::from_min_max(Pos2::new(from, y - GRAB), Pos2::new(to, y + GRAB));
            (Some([Pos2::new(from, y), Pos2::new(to, y)]), Pos2::new((from + to) / 2.0, y), grab)
        }
        (None, None) => return None,
    };
    if !grab.is_positive() {
        return None;
    }
    let id = ui.scope_id().with(("sd-handle", track.0, at.value().to_string(), &control.id));
    let cursor = match (x_axis.is_some(), y_axis.is_some()) {
        (true, true) => egui::CursorIcon::Grab,
        (true, false) => egui::CursorIcon::ResizeHorizontal,
        _ => egui::CursorIcon::ResizeVertical,
    };
    let response =
        ui.interact(grab, id, egui::Sense::click_and_drag()).on_hover_cursor(cursor).on_hover_text(&control.tooltip);
    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    let hot = response.hovered() || response.dragged() || response.has_focus();
    match line.filter(|_| !dot) {
        Some(line) => {
            painter.line_segment(line, Stroke::new(if hot { 3.0 } else { 2.0 }, color(line_color)));
            let grip = if at_x.is_some() {
                Pos2::new(line[0].x, line[0].y + 6.0)
            } else {
                Pos2::new(line[1].x - 6.0, line[0].y)
            };
            painter.rect_filled(
                Rect::from_center_size(grip, Vec2::splat(if hot { 9.0 } else { 7.0 })),
                1.0,
                color(line_color),
            );
        }
        None => {
            if hollow {
                painter.circle_stroke(center, if hot { 4.0 } else { 3.0 }, Stroke::new(1.5, color(line_color)));
            } else {
                let ring = Stroke::new(1.0, crate::kit::style_class::surface_or(colors().panel_background));
                painter.circle(center, if hot { 5.5 } else { 4.0 }, color(line_color), ring);
            }
        }
    }
    // The arrow keys along its travel move a focused handle 1 % of it, 0.1 % with Shift.
    let keys = |up: egui::Key, down: egui::Key| {
        ui.input(|i| {
            f64::from(i32::from(i.key_pressed(up)) - i32::from(i.key_pressed(down)))
                * if i.modifiers.shift { 0.001 } else { 0.01 }
        })
    };
    let (keys_x, keys_y) = if response.has_focus() {
        // The arrows stay with the handle instead of moving the focus on.
        ui.memory_mut(|m| {
            let arrows = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
            m.set_focus_lock_filter(response.id, arrows);
        });
        (keys(egui::Key::ArrowRight, egui::Key::ArrowLeft), keys(egui::Key::ArrowUp, egui::Key::ArrowDown))
    } else {
        (0.0, 0.0)
    };
    let pointer = (response.dragged() || response.drag_stopped()).then(|| response.interact_pointer_pos()).flatten();
    // The release frame has no drag left to measure: it keeps the last frame's, or the value
    // would fall back to where the drag began.
    let moved_id = id.with("drag-moved");
    let moved = match response.total_drag_delta() {
        Some(moved) => {
            ui.data_mut(|d| d.insert_temp(moved_id, moved));
            moved
        }
        None => ui.data(|d| d.get_temp::<Vec2>(moved_id)).unwrap_or_default(),
    };
    let absolute_start_id = id.with("absolute-start");
    if !relative && response.drag_started() {
        let start = (x_axis.map_or(0.0, |a| a.share() as f32), y_axis.map_or(0.0, |a| a.share() as f32));
        ui.data_mut(|d| d.insert_temp(absolute_start_id, start));
    }
    let (along_x, along_y) = if relative {
        // From where the base value stood when the drag began, by how far the pointer has moved
        // since.
        let start_id = id.with("relative-start");
        if response.drag_started() {
            let start = (x_axis.map_or(0.0, |a| a.share() as f32), y_axis.map_or(0.0, |a| a.share() as f32));
            ui.data_mut(|d| d.insert_temp(start_id, start));
        }
        let start = ui.data(|d| d.get_temp::<(f32, f32)>(start_id));
        let moving = pointer.and(start);
        (
            moving.map(|(x, _)| f64::from(x) + f64::from(moved.x / bounds.width())),
            moving.map(|(_, y)| f64::from(y) - f64::from(moved.y / bounds.height())),
        )
    } else {
        // A modulated axis starts from its base share and moves by the pointer's travel, so
        // pressing the live point never snaps the base to the modulated effective value.
        let start = ui.data(|d| d.get_temp::<(f32, f32)>(absolute_start_id));
        let anchored =
            |axis: Option<HandleAxis<'_>>, base: Option<f32>, travel: f32, absolute: Option<f32>| -> Option<f64> {
                match (axis, base, absolute) {
                    (Some(axis), Some(base), Some(_)) if axis.modulated() => Some(f64::from(base) + f64::from(travel)),
                    (_, _, absolute) => absolute.map(f64::from),
                }
            };
        (
            anchored(
                x_axis,
                start.map(|s| s.0),
                moved.x / bounds.width(),
                pointer.map(|pos| (pos.x - bounds.left()) / bounds.width()),
            ),
            anchored(
                y_axis,
                start.map(|s| s.1),
                -moved.y / bounds.height(),
                pointer.map(|pos| (bounds.bottom() - pos.y) / bounds.height()),
            ),
        )
    };
    for (axis, keys, along) in [(x_axis, keys_x, along_x), (y_axis, keys_y, along_y)] {
        let Some(axis) = axis else { continue };
        let value = if response.double_clicked() {
            Some(axis.parameter.default)
        } else if keys != 0.0 {
            let p = axis.parameter;
            let step = if axis.drag_scale < 0.0 { -keys } else { keys };
            let share = key_share(p, normalized(p, axis.logarithmic), step);
            Some(value_at_share(p, share, axis.logarithmic))
        } else {
            along.map(|share| axis.value_at(share))
        };
        if let Some(value) = value {
            actions.push(Action::new(
                "device.setParam",
                json!({
                    "track": track.0, "device": at.value(), "param": axis.parameter.id, "value": value,
                    "gesture": control.id
                }),
            ));
        }
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &control.name));
    Some(response)
}

/// The parts of a plot's line between `top` and `bottom`, each a line of its own: where the curve
/// leaves the range it ends at the edge rather than running along it.
fn plot_inside(points: &[(f32, f32)], top: f32, bottom: f32) -> Vec<Vec<(f32, f32)>> {
    let mut lines: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut open = false;
    for pair in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        let dy = y1 - y0;
        // The share of the segment inside the range, from the y of each end.
        let (enter, exit) = if dy == 0.0 {
            if (top..=bottom).contains(&y0) { (0.0, 1.0) } else { (1.0, 0.0) }
        } else {
            let (a, b) = ((top - y0) / dy, (bottom - y0) / dy);
            (a.min(b).max(0.0), a.max(b).min(1.0))
        };
        if enter > exit {
            open = false;
            continue;
        }
        let at = |t: f32| (x0 + (x1 - x0) * t, y0 + dy * t);
        if !open || enter > 0.0 {
            lines.push(vec![at(enter)]);
        }
        if let Some(line) = lines.last_mut() {
            line.push(at(exit));
        }
        open = exit >= 1.0;
    }
    lines.retain(|line| line.len() > 1);
    lines
}

/// The SDK's theme tokens (`--device-display`, `--device-series-1` …) as a panel's scope resolves
/// them, each the theme's color or the token's default; worked out once per panel and frame.
/// Kept unmultiplied, so a translucent token keeps its exact RGB until a drawing's alpha is applied.
struct Tokens([[u8; 4]; suhina_device_sdk::ui::THEME_TOKENS.len()]);
impl Tokens {
    /// The tokens of the style scope open now: a rule on `:root`, `device-panel` or
    /// `#device-<id>` reaches them.
    fn resolve(panel: &crate::kit::element::Entered) -> Self {
        let style = panel.style();
        Self(suhina_device_sdk::ui::THEME_TOKENS.map(|(_, name, [r, g, b])| {
            style
                .as_ref()
                .and_then(|s| s.variable(name))
                // Any CSS color the style engine reads: `rgb()`, a named color, `color-mix()` …
                .and_then(|value| match suhina_style::value::Color::parse(value.trim()) {
                    Ok(suhina_style::value::Color::Rgba(rgba)) => Some(rgba),
                    _ => None,
                })
                .unwrap_or([r, g, b, 255])
        }))
    }
    /// A drawing's color: a token takes its color, the palette's tokens the palette's (`color`).
    fn color(&self, c: [u8; 4]) -> Color32 {
        let [r, g, b, a] = c;
        suhina_device_sdk::ui::THEME_TOKENS
            .iter()
            .zip(&self.0)
            .find(|((rgb, ..), _)| *rgb == [r, g, b])
            .map_or_else(|| color(c), |(_, base)| with_alpha(*base, a))
    }
}

/// The top of a row of text in `font` whose capitals sit centered in `rect`: the center of the cap
/// height (a capital's ink, from the font itself), not of the row, whose line gap and descent
/// would put the text low (#1487 B12).
fn cap_centered_top(painter: &egui::Painter, font: &egui::FontId, rect: Rect) -> f32 {
    let probe = painter.layout_no_wrap("H".into(), font.clone(), Color32::WHITE);
    let Some((row, glyph)) = probe.rows.first().and_then(|row| row.row.glyphs.first().map(|glyph| (row, glyph))) else {
        return rect.center().y - probe.size().y / 2.;
    };
    let baseline = row.pos.y + glyph.pos.y;
    let cap = (-glyph.uv_rect.offset.y).clamp(0.0, probe.size().y);
    rect.center().y + cap / 2. - baseline
}

/// A drawing's font: its `size`, or the `font-size` a sheet gives the text in its place, at the
/// canvas's scale either way, so text a sheet sizes grows and shrinks with the panel as the
/// drawing's own does.
fn scaled_font(size: f32, weight: f32) -> egui::FontId {
    let mut font = crate::kit::theme::ui_font(size.clamp(1.0, 256.0));
    font.size = (font.size * weight).clamp(1.0, 256.0);
    font
}

/// A color of the SDK's palette: one of its theme tokens ([3, 1, k]) takes the theme's color,
/// its alpha times the drawing's, so a translucent theme color stays translucent.
fn color(c: [u8; 4]) -> Color32 {
    let [r, g, b, a] = c;
    // The theme's own colors by token ([3, 1, k]): text, panel, control, border, accent.
    if [r, g] == [3, 1] {
        let palette = colors();
        let base = match b {
            1 => palette.text_primary,
            2 => palette.panel_background,
            3 => palette.control_background,
            4 => palette.border,
            _ => palette.accent,
        };
        return with_alpha(base.to_srgba_unmultiplied(), a);
    }
    Color32::from_rgba_unmultiplied(r, g, b, a)
}
/// `base` (unmultiplied) with its alpha multiplied by `alpha` (0 to 255).
fn with_alpha([r, g, b, a]: [u8; 4], alpha: u8) -> Color32 {
    let alpha = (u16::from(a) * u16::from(alpha) + 127) / 255;
    Color32::from_rgba_unmultiplied(r, g, b, u8::try_from(alpha).unwrap_or(u8::MAX))
}
// Gain has its own travel (including silence at the bottom). The pointer, the drag
// and modulation must agree on where a value sits, in both directions.
fn normalized_value(p: &GraphParameter, value: f64, log: bool) -> f64 {
    if p.travel == ParameterTravel::Gain {
        p.shape().to_normalized(value)
    } else if log && p.min > 0.0 {
        ((value.max(p.min).ln() - p.min.ln()) / (p.max.ln() - p.min.ln())).clamp(0.0, 1.0)
    } else if p.max > p.min {
        ((value - p.min) / (p.max - p.min)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn value_at_share(p: &GraphParameter, share: f64, log: bool) -> f64 {
    let share = share.clamp(0.0, 1.0);
    if p.travel == ParameterTravel::Gain {
        p.shape().from_normalized(share)
    } else if log && p.min > 0.0 {
        (p.min.ln() + share * (p.max.ln() - p.min.ln())).exp()
    } else {
        p.min + share * (p.max - p.min)
    }
}

// Silence spans several key steps on some gain dials. The first step up must
// reach at least the first tenth of a dB above the minimum, even with Shift.
fn key_share(p: &GraphParameter, share: f64, step: f64) -> f64 {
    let next = share + step;
    if p.travel == ParameterTravel::Gain && share == 0.0 && step > 0.0 {
        next.max(p.shape().to_normalized(p.min + 0.1))
    } else {
        next
    }
}

// Round once in the same units for the readout and the next arrow press. Formatting
// value * 100 to one decimal can otherwise round a half step the other way.
fn percent_tenths(value: f64) -> f64 {
    (value * 1000.).round_ties_even()
}

fn normalized(p: &GraphParameter, log: bool) -> f64 {
    normalized_value(p, p.value, log)
}
#[allow(clippy::too_many_arguments)]
fn paint_scaled(
    painter: &egui::Painter,
    el: &crate::kit::element::Entered,
    drawings: &[Draw],
    origin: Pos2,
    values: &Values,
    loaded: &Loaded,
    tokens: &Tokens,
    scale: Vec2,
    center: Option<Rect>,
    live: bool,
    control_color: Option<Color32>,
) {
    let color = |c: [u8; 4]| tokens.color(c);
    // A transparent drawing stays transparent even when a theme gives its element a text color.
    // Palette and device tokens keep their meaning under an inherited panel color; a theme rule
    // on the control itself still overrides them.
    let ink = |c: [u8; 4]| {
        let token = color(c);
        if token.a() == 0 {
            token
        } else if c[0] == 3 && (c[1] == 0 || c[1] == 1) {
            el.look().own_color().or(control_color).unwrap_or(token)
        } else {
            el.color_or(token)
        }
    };
    let weight = scale.x.min(scale.y);
    let lookup = |id: &str, norm: bool, log: bool| {
        if live { values.read_live(id, norm, log) } else { values.read(id, norm, log) }
    };
    let value = |v: &UiValue| v.evaluate(&lookup);
    let point = |p: &[UiValue; 2]| origin + Vec2::new(value(&p[0]), value(&p[1])) * scale;
    let rectangle = |r: &[UiValue; 4]| {
        Rect::from_min_size(
            origin + Vec2::new(value(&r[0]), value(&r[1])) * scale,
            Vec2::new(value(&r[2]).clamp(0.0, 8192.0), value(&r[3]).clamp(0.0, 8192.0)) * scale,
        )
    };
    for draw in drawings {
        match draw {
            Draw::Rect { rect, color: c, radius } => {
                let rect = rectangle(rect);
                let radius = el.radius_or(*radius * weight);
                painter.rect_filled(rect, radius, el.background_or(color(*c)));
                el.paint_background(painter, rect, radius);
            }
            Draw::Circle { center, radius, color: c } => {
                painter.circle_filled(
                    point(center),
                    (value(radius).clamp(0.0, 8192.0) * weight).min(8192.0),
                    color(*c),
                );
            }
            Draw::Line { from, to, color: c, width } => {
                painter.line_segment([point(from), point(to)], Stroke::new(*width * weight, color(*c)));
            }
            Draw::Path { points, color: c, width, closed, fill } => {
                let points = points.iter().map(point).collect::<Vec<_>>();
                if let Some(fill) = fill {
                    painter.add(egui::Shape::convex_polygon(
                        points,
                        color(*fill),
                        Stroke::new(*width * weight, color(*c)),
                    ));
                } else if *closed {
                    painter.add(egui::Shape::closed_line(points, Stroke::new(*width * weight, color(*c))));
                } else {
                    painter.add(egui::Shape::line(points, Stroke::new(*width * weight, color(*c))));
                }
            }
            Draw::Arc { center, radius, start, end, color: c, width } => {
                let center = point(center);
                let radius = value(radius).clamp(0.0, 8192.0);
                let start = value(start);
                let end = value(end);
                let points = (0..=64)
                    .map(|i| {
                        let a = start + (end - start) * i as f32 / 64.0;
                        center + Vec2::new(a.cos(), a.sin()) * radius * scale
                    })
                    .collect();
                painter.add(egui::Shape::line(points, Stroke::new(*width * weight, color(*c))));
            }
            Draw::Text { position, text, color: c, size, parameter, decimals, align, format } => {
                let ink = ink(*c);
                let label = parameter.as_ref().and_then(|id| values.get(id)).map_or_else(
                    || text.clone(),
                    |p| {
                        let value = if live { live_value(p) } else { p.value };
                        match format {
                            TextFormat::Choice => {
                                p.ui.options.get(value.round().max(0.0) as usize).cloned().unwrap_or_default()
                            }
                            TextFormat::Frequency if value >= 1000.0 => {
                                format!("{text}{} kHz", fixed(value / 1000.0, 2))
                            }
                            TextFormat::Tempo if value <= 0. => format!("{text}Auto"),
                            TextFormat::Tempo => format!("{text}{} BPM", fixed(value, 2)),
                            // `decimals` rounds the milliseconds a seconds-format dial asks for (0 keeps
                            // the whole milliseconds later dials show).
                            TextFormat::Seconds if value < 1. => {
                                format!("{text}{} ms", fixed(value * 1000., (*decimals).min(3)))
                            }
                            TextFormat::Seconds => format!("{text}{} s", fixed(value, 2)),
                            TextFormat::Percent => {
                                let shown = if *decimals == 1 && p.ui.arrow_unit == Some(ArrowUnit::TenthPercent) {
                                    percent_tenths(value) / 10.
                                } else {
                                    value * 100.
                                };
                                let number = fixed(shown, (*decimals).min(3));
                                let percent = if number.contains('.') {
                                    number.trim_end_matches('0').trim_end_matches('.')
                                } else {
                                    &number
                                };
                                format!("{text}{percent}%")
                            }
                            TextFormat::Decibels => format!("{text}{} dB", fixed(value, 1)),
                            TextFormat::Ratio => format!("{text}{}:1", fixed(value, *decimals)),
                            TextFormat::Balance if value.abs() <= 0.005 => format!("{text}C"),
                            TextFormat::Balance => {
                                format!("{text}{} {}", fixed(value.abs() * 100., 0), if value < 0. { "L" } else { "R" })
                            }
                            TextFormat::Key => format!("{text}{}", key_text(value)),
                            _ => format!(
                                "{text}{}{}{}",
                                fixed(value, *decimals),
                                if p.unit.is_empty() || p.unit == "%" { "" } else { " " },
                                p.unit
                            ),
                        }
                    },
                );
                let mut position = point(position);
                let mut font = scaled_font(*size, weight);
                let mut galley = painter.layout_no_wrap(label.clone(), font.clone(), ink);
                if parameter.is_some() {
                    let clip = painter.clip_rect();
                    let available_width = if *align == TextAlign::Center {
                        2. * (position.x - clip.left()).min(clip.right() - position.x)
                    } else {
                        clip.right() - position.x
                    };
                    let available_height = clip.bottom() - center.map_or(position.y, |r| r.top());
                    let scale = (available_width / galley.size().x.max(1.))
                        .min(available_height / galley.size().y.max(1.))
                        .clamp(0., 1.);
                    if scale < 1. {
                        font.size = (font.size * scale).max(8.);
                        galley = painter.layout_no_wrap(label, font.clone(), ink);
                    }
                }
                if let Some(center) = center {
                    position.y = cap_centered_top(painter, &font, center);
                }
                let offset = if *align == TextAlign::Center { Vec2::new(galley.size().x / 2., 0.) } else { Vec2::ZERO };
                if ink.a() == 0 {
                    // Keep the transparent text shape for layout of a hidden bound readout, without
                    // letting an inherited text-shadow paint it.
                    painter.galley(position - offset, galley, ink);
                } else {
                    crate::kit::widgets::paint_text(painter, position - offset, galley, ink);
                }
            }
            Draw::Value { position, value: number, prefix, suffix, color: c, size, decimals, align } => {
                let ink = ink(*c);
                let label = format!("{prefix}{}{suffix}", fixed(number.number(&lookup), *decimals));
                let font = scaled_font(*size, weight);
                let galley = painter.layout_no_wrap(label, font, ink);
                let position = point(position);
                let offset = if *align == TextAlign::Center { Vec2::new(galley.size().x / 2., 0.) } else { Vec2::ZERO };
                if ink.a() == 0 {
                    painter.galley(position - offset, galley, ink);
                } else {
                    crate::kit::widgets::paint_text(painter, position - offset, galley, ink);
                }
            }
            Draw::Plot { from, to, top, bottom, samples, y, color: c, width } => {
                let (from, to) = (value(from), value(to));
                let (top, bottom) = (value(top), value(bottom));
                let (top, bottom) = (top.min(bottom), top.max(bottom));
                let last = (*samples).max(2) - 1;
                // One expression read many times: each parameter is looked up once.
                let known = std::cell::RefCell::new(Vec::<(String, bool, bool, f64)>::new());
                let points = (0..=last)
                    .map(|i| {
                        let along = f64::from(i) / f64::from(last);
                        let height = y.evaluate(&|id, norm, log| {
                            if id == suhina_device_sdk::ui::PLOT_X_ID {
                                return along;
                            }
                            let found = known
                                .borrow()
                                .iter()
                                .find(|(k, n, l, _)| k == id && *n == norm && *l == log)
                                .map(|entry| entry.3);
                            found.unwrap_or_else(|| {
                                let read = lookup(id, norm, log);
                                known.borrow_mut().push((id.to_owned(), norm, log, read));
                                read
                            })
                        });
                        (from + (to - from) * along as f32, height)
                    })
                    .collect::<Vec<_>>();
                let stroke = Stroke::new(*width * weight, color(*c));
                for line in plot_inside(&points, top, bottom) {
                    let line = line.into_iter().map(|(x, y)| origin + Vec2::new(x, y) * scale).collect();
                    painter.add(egui::Shape::line(line, stroke));
                }
            }
            Draw::Gradient { rect, colors } => {
                let r = rectangle(rect);
                let mut mesh = egui::Mesh::default();
                for (pos, c) in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].into_iter().zip(colors)
                {
                    mesh.colored_vertex(pos, color(*c));
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                painter.add(egui::Shape::mesh(mesh));
            }
            Draw::Image { asset, rect, uv, tint, tile_size, fit } => {
                if let Some(i) = loaded.source.assets.iter().position(|a| a.id == *asset) {
                    match loaded.images.get(i) {
                        Some(Ok(texture)) => {
                            let mut r = rectangle(rect);
                            let mut uv = Rect::from_min_max(Pos2::new(uv[0], uv[1]), Pos2::new(uv[2], uv[3]));
                            let size = texture.resolution_vec2() * uv.size();
                            if let Some([w, h]) = tile_size {
                                uv.max = uv.min + Vec2::new(r.width() / (w * scale.x), r.height() / (h * scale.y));
                            } else if size.x > 0.0 && size.y > 0.0 && r.width() > 0.0 && r.height() > 0.0 {
                                match fit {
                                    ImageFit::Contain => {
                                        let scale = (r.width() / size.x).min(r.height() / size.y);
                                        r = Rect::from_center_size(r.center(), size * scale);
                                    }
                                    ImageFit::Cover => {
                                        let scale = (r.width() / size.x).max(r.height() / size.y);
                                        uv = Rect::from_center_size(uv.center(), uv.size() * r.size() / (size * scale));
                                    }
                                    ImageFit::Stretch => {}
                                }
                            }
                            painter.image(texture.id(), r, uv, color(*tint));
                        }
                        Some(Err(error)) => {
                            painter.text(
                                rectangle(rect).min,
                                egui::Align2::LEFT_TOP,
                                error,
                                egui::FontId::proportional(12.0),
                                Color32::LIGHT_RED,
                            );
                        }
                        None => {}
                    }
                }
            }
        }
    }
}
/// How opaque an inactive control is drawn where no sheet styles `device-control[inactive]`.
const INACTIVE_OPACITY: f32 = 0.45;

/// A control's tooltip, with why it has no effect on a line of its own while it is inactive.
fn inactive_tooltip(tooltip: &str, inactive: Option<&str>) -> String {
    match inactive {
        Some(reason) if tooltip.is_empty() => format!("Inactive: {reason}"),
        Some(reason) => format!(
            "{tooltip}
Inactive: {reason}"
        ),
        None => tooltip.to_owned(),
    }
}

fn control_selected(control: &CustomControl, values: &Values) -> bool {
    control.x.iter().chain(control.y.iter()).any(|binding| {
        values.get(&binding.parameter).is_some_and(|parameter| match control.gesture {
            UiGesture::Set(target) | UiGesture::Tab(target) => parameter.value == f64::from(target),
            UiGesture::Expand(_) => false,
            _ => normalized(parameter, binding.logarithmic) >= 0.5,
        })
    })
}

fn control_class(control: &suhina_device_sdk::ui::CustomControl) -> &'static str {
    match &control.widget {
        Some(Widget::Knob { .. } | Widget::Dial { .. }) => "knob",
        Some(Widget::Button { .. } | Widget::Disclosure { .. }) => "button",
        Some(Widget::Number { .. } | Widget::Stepper { .. }) => "value",
        Some(Widget::Menu | Widget::ValueMenu { .. } | Widget::WaveformMenu) => "dropdown",
        Some(Widget::Label { .. }) => "label",
        Some(Widget::Panel { .. }) => "device-section",
        Some(Widget::Separator) => "separator",
        Some(Widget::Envelope { .. }) => "envelope",
        Some(Widget::CyclingScope { .. }) => "envelope",
        Some(
            Widget::SampleWaveform
            | Widget::WaveformPreview { .. }
            | Widget::OscillatorScope { .. }
            | Widget::OscillatorMixScope { .. }
            | Widget::ModulationScope { .. }
            | Widget::FilterScope { .. },
        ) => "waveform",
        Some(Widget::FilterBand { .. }) => "xy-control",
        _ => "device-control",
    }
}

/// Reuse SDK drawings/geometry and native responses. Artwork replaces only the
/// standard face/pointer; labels, readouts and the input/command path stay native.
#[allow(clippy::too_many_arguments)]
fn paint_control(
    painter: &egui::Painter,
    effects: &egui::Painter,
    control: &suhina_device_sdk::ui::CustomControl,
    drawings: &[Draw],
    bounds: Rect,
    values: &Values,
    loaded: &Loaded,
    tokens: &Tokens,
    response: Option<&egui::Response>,
    accent_on: bool,
    control_color: Option<Color32>,
) {
    let class = control_class(control);
    let element = crate::kit::element::named(class).unwrap_or(crate::kit::element::DEVICE_CONTROL);
    let on = control_selected(control, values);
    // An on button is `button[checked]`, so a sheet styles its lit state.
    let checked = on && matches!(control.widget, Some(Widget::Button { .. }));
    let scope = match response {
        Some(response) => element.response(response).attr(crate::kit::element::Checked, checked).enter(),
        None => element.builder().attr(crate::kit::element::Checked, checked).enter(),
    };
    let style = scope.style();
    let palette = styled_palette(widget_palette(), style.as_ref());
    let restyled;
    let drawings: &[Draw] = if palette != loaded.palette {
        restyled = styled_drawings(painter.ctx(), loaded, control, palette);
        &restyled
    } else {
        drawings
    };
    let live = matches!(
        control.widget,
        Some(Widget::Graphic { .. } | Widget::FilterBand { .. } | Widget::WaveformPreview { .. })
    );
    let value = |v: &UiValue| v.evaluate(&|id, norm, log| values.read(id, norm, log));
    let knob = matches!(control.widget, Some(Widget::Knob { .. } | Widget::Dial { .. }));
    let (origin, scale) = control_frame(control, bounds);
    let point = |p: &[UiValue; 2]| origin + Vec2::new(value(&p[0]), value(&p[1])) * scale;
    let circle = knob
        .then(|| {
            drawings.iter().find_map(|draw| match draw {
                Draw::Circle { center, radius, .. } => {
                    Some((point(center), (value(radius).clamp(0.0, 8192.0) * scale.x.min(scale.y)).min(8192.0)))
                }
                _ => None,
            })
        })
        .flatten();
    let state = response.map_or(crate::kit::skin::State::Normal, |r| crate::kit::skin::State::response(r, !knob && on));
    if control.x.as_ref().is_some_and(|b| b.parameter == "mode")
        && matches!(control.gesture, UiGesture::Set(_))
        && let Some(Widget::Button { label, .. }) = &control.widget
        && matches!(label.as_str(), "Sample" | "Slice" | "Grain")
        && bounds.height() >= 40.
    {
        paint_sample_mode(painter, &scope, bounds, label, on, state, palette);
        return;
    }
    let ink = scope.color_or(colors().text_value);
    // A button's or a number's text: the SDK places it by a guess at the font's height, so the
    // host centers its capitals in the control, as the font really is (#1487 B12).
    let label_box = matches!(control.widget, Some(Widget::Button { .. } | Widget::Number { .. })).then_some(bounds);
    let mut body = None;
    let mut knob_effects = false;
    // A dial with the device's own face (`Dial { image }`): the device's image is its artwork, so
    // no theme's knob artwork replaces it; the theme styles only what the device leaves
    // unstyled, the pointer line's color.
    let device_face = matches!(control.widget, Some(Widget::Dial { image: Some(_), .. }));
    let mut face: Option<Rect> = None;
    let mut face_fill: Option<Color32> = None;
    for draw in drawings.iter() {
        if device_face {
            if let Draw::Image { rect: r, asset, .. } = draw {
                let min = point(&[r[0].clone(), r[1].clone()]);
                let rect = Rect::from_min_size(min, Vec2::new(value(&r[2]), value(&r[3])) * scale);
                face = Some(rect);
                face_fill = loaded
                    .source
                    .assets
                    .iter()
                    .position(|a| a.id == *asset)
                    .and_then(|i| loaded.faces.get(i).copied().flatten());
            } else if let (Draw::Line { from, to, color: c, width }, Some(_)) = (draw, face) {
                let pointer = crate::kit::element::KNOB_POINTER.response_if(response).enter().look();
                // The line takes `knob-pointer { color }` where the theme gives one (#1500).
                // Otherwise it sits on the device's own face, not on the theme's: in the theme's
                // text color where that reads on it, else in the ink that does (a light theme's
                // dark text on a black knob would hide the pointer).
                let themed = tokens.color(*c);
                let color = match (pointer.own_color(), face_fill) {
                    (Some(own), _) => Some(own),
                    (None, Some(fill)) if crate::kit::theme::text_contrast(themed, fill) < 3.0 => {
                        Some(crate::kit::theme::text_on(fill))
                    }
                    _ => None,
                };
                if let Some(color) = color {
                    let line = Draw::Line {
                        from: from.clone(),
                        to: to.clone(),
                        color: color.to_srgba_unmultiplied(),
                        width: *width,
                    };
                    paint_scaled(
                        painter,
                        &scope,
                        std::slice::from_ref(&line),
                        origin,
                        values,
                        loaded,
                        tokens,
                        scale,
                        None,
                        live,
                        control_color,
                    );
                    continue;
                }
            }
        }
        if let Some((center, radius)) = circle {
            let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
            if matches!(draw, Draw::Circle { .. }) {
                let replaced = *body.get_or_insert_with(|| {
                    let body_ink = crate::kit::element::KNOB_BODY
                        .response_if(response)
                        .enter()
                        .computed_color_or(colors().control_background);
                    crate::kit::skin::paint_as(&scope, painter, rect, "knob.body", state, body_ink)
                });
                if replaced {
                    if !knob_effects {
                        scope.paint_background(effects, rect, radius);
                        knob_effects = true;
                    }
                    continue;
                }
            }
            if let Draw::Line { from, to, .. } = draw
                && point(from).distance(center) < 0.1
            {
                let direction = point(to) - center;
                let angle = direction.x.atan2(-direction.y);
                let pointer_ink = crate::kit::element::KNOB_POINTER.response_if(response).enter().color_or(ink);
                if crate::kit::skin::paint_turned_as(&scope, painter, rect, "knob.pointer", state, pointer_ink, angle) {
                    continue;
                }
            }
        }
        if matches!(control.widget, Some(Widget::Button { .. }))
            && let Draw::Rect { radius, .. } = draw
        {
            let replaced = *body.get_or_insert_with(|| {
                // A canvas may fill an on button with the accent, so it reads at a glance and the
                // SDK's dark label for an on button stays legible on it.
                let fill = scope.background_or(if on && accent_on {
                    colors().accent
                } else if on {
                    colors().control_active
                } else {
                    colors().control_background
                });
                let radius = scope.radius_or(*radius * scale.x.min(scale.y));
                if crate::kit::skin::no_artwork(&scope) {
                    // `image: none`: the button is its CSS box (shadows, fill, gradients, border),
                    // not the SDK's own rectangle.
                    scope.paint_with(effects, bounds, crate::kit::element::Native { radius, fill });
                    return true;
                }
                let painted = crate::kit::skin::button(painter, bounds, &scope, state, fill, radius);
                if painted {
                    scope.paint_background(effects, bounds, radius);
                }
                painted
            });
            if replaced {
                continue;
            }
        }
        paint_scaled(
            painter,
            &scope,
            std::slice::from_ref(draw),
            origin,
            values,
            loaded,
            tokens,
            scale,
            label_box,
            live,
            control_color,
        );
        if !knob_effects
            && matches!(draw, Draw::Circle { .. })
            && let Some((center, radius)) = circle
        {
            scope.paint_background(effects, Rect::from_center_size(center, Vec2::splat(radius * 2.0)), radius);
            knob_effects = true;
        }
    }
    if on
        && matches!(control.widget, Some(Widget::Button { .. }))
        && matches!(control.gesture, UiGesture::Set(_) | UiGesture::Tab(_))
    {
        // The sampler's page tabs: the open one outlined, as its mode buttons are.
        if control.x.as_ref().is_some_and(|binding| binding.parameter == "panel_view") {
            painter.rect_stroke(
                bounds.shrink(1.),
                3.,
                Stroke::new(1.5, color(palette.accent)),
                egui::StrokeKind::Inside,
            );
            return;
        }
        let mark = Rect::from_min_max(
            bounds.left_top() + Vec2::new(2., 4.),
            Pos2::new(bounds.left() + 5., bounds.bottom() - 4.),
        );
        painter.rect_filled(mark, 1., color(palette.accent));
    }
}

/// Where a control's drawings land in `bounds`: their origin and their scale from the control's
/// own size. A knob or a dial keeps its shape, centered, at the smaller of the two scales.
fn control_frame(control: &CustomControl, bounds: Rect) -> (Pos2, Vec2) {
    let native = Vec2::new(control.bounds[2], control.bounds[3]).max(Vec2::splat(1.0));
    let knob = matches!(control.widget, Some(Widget::Knob { .. } | Widget::Dial { .. }));
    let mut scale = (bounds.size() / native).clamp(Vec2::splat(1.0 / 8192.0), Vec2::splat(4096.0));
    if knob {
        scale = Vec2::splat(scale.x.min(scale.y));
    }
    let origin = if knob { bounds.center() - native * scale * 0.5 } else { bounds.min };
    (origin, scale)
}

/// The circle a modulation arc should follow for a custom knob or dial, read from its drawings
/// (the drawn circle, or the outer arc for a dial with an image face). Sliders, numbers and
/// other controls return `None` and keep the delta bar/live readout only.
fn modulation_arc(
    control: &suhina_device_sdk::ui::CustomControl,
    drawings: &[Draw],
    bounds: Rect,
    values: &Values,
) -> Option<super::lfo_modulation::KnobArc> {
    let knob_like = matches!(control.widget, Some(Widget::Knob { .. } | Widget::Dial { .. }))
        || (control.widget.is_none()
            && control.gesture == UiGesture::Drag
            && super::lfo_modulation::canvas_control_mappable(control));
    if !knob_like {
        return None;
    }
    let (origin, scale) = control_frame(control, bounds);
    let value = |v: &UiValue| v.evaluate(&|id, norm, log| values.read(id, norm, log));
    let circle = drawings.iter().find_map(|draw| match draw {
        Draw::Circle { center, radius, .. } => Some((center, radius)),
        _ => None,
    });
    let outer_arc = drawings.iter().find_map(|draw| match draw {
        Draw::Arc { center, radius, .. } => Some((center, radius)),
        _ => None,
    });
    let (center, radius) = circle.or(outer_arc)?;
    let center = origin + Vec2::new(value(&center[0]), value(&center[1])) * scale;
    let radius = value(radius).clamp(0.0, 8192.0) * scale.x.min(scale.y);
    super::lfo_modulation::KnobArc::around(center, radius, bounds)
}

/// Whether a value expression reads `parameter` directly or through arithmetic.
fn references_parameter(value: &UiValue, parameter: &str) -> bool {
    match value {
        UiValue::Number(_) => false,
        UiValue::Expression(expression) => match expression.as_ref() {
            UiExpression::Parameter { parameter: id, .. } => id == parameter,
            UiExpression::Readout { .. } => false,
            UiExpression::Add { a, b }
            | UiExpression::Multiply { a, b }
            | UiExpression::Equal { a, b }
            | UiExpression::Min { a, b }
            | UiExpression::Max { a, b } => references_parameter(a, parameter) || references_parameter(b, parameter),
            UiExpression::Exp { value }
            | UiExpression::Log { value }
            | UiExpression::Sin { value }
            | UiExpression::Cos { value } => references_parameter(value, parameter),
            UiExpression::Wave { shape, cycles } => {
                references_parameter(shape, parameter) || references_parameter(cycles, parameter)
            }
        },
    }
}

/// The last value drawing that reads the control's primary parameter. A composite control may
/// show live readings or unrelated parameters; the last tied value is the line a typed number
/// is shown on where a control has several scale labels.
fn bound_value_drawing<'a>(drawings: &'a [Draw], primary_id: Option<&str>) -> Option<&'a Draw> {
    let id = primary_id?;
    drawings.iter().rev().find(|draw| matches!(draw, Draw::Value { value, .. } if references_parameter(value, id)))
}

/// The one value drawing that reads the control's primary parameter, when exactly one does. A
/// control with several tied values (a meter's scale ticks, for example) has no single readout to
/// invert; typed input reads its parameter value directly.
fn sole_bound_value_drawing<'a>(drawings: &'a [Draw], primary_id: Option<&str>) -> Option<&'a Draw> {
    let id = primary_id?;
    let mut tied =
        drawings.iter().filter(|draw| matches!(draw, Draw::Value { value, .. } if references_parameter(value, id)));
    let first = tied.next()?;
    tied.next().is_none().then_some(first)
}

/// The line a value control shows its value on, as wide as the control in `bounds`: its readout,
/// the text drawing bound to one of its parameters (a knob's "0 st" under it). A number typed into
/// it shows there, so the knob stays in sight. `None` when it has no readout, or when its text is
/// the whole control (a button's, a number's), where what is typed covers the control.
fn readout_line(control: &CustomControl, drawings: &[Draw], bounds: Rect, values: &Values) -> Option<Rect> {
    if matches!(control.widget, Some(Widget::Button { .. } | Widget::Number { .. })) {
        return None;
    }
    let primary_id = control.y.as_ref().or(control.x.as_ref()).map(|binding| binding.parameter.as_str());
    let bound = |id: &str| [control.x.as_ref(), control.y.as_ref()].into_iter().flatten().any(|b| b.parameter == id);
    let (position, size) = drawings
        .iter()
        .find_map(|draw| match draw {
            Draw::Text { position, size, parameter: Some(id), .. } if Some(id.as_str()) == primary_id => {
                Some((position, *size))
            }
            _ => None,
        })
        .or_else(|| {
            drawings.iter().find_map(|draw| match draw {
                Draw::Text { position, size, parameter: Some(id), .. } if bound(id) => Some((position, *size)),
                _ => None,
            })
        })
        .or_else(|| match bound_value_drawing(drawings, primary_id) {
            Some(Draw::Value { position, size, .. }) => Some((position, *size)),
            _ => None,
        })?;
    let (origin, scale) = control_frame(control, bounds);
    let value = |v: &UiValue| v.evaluate(&|id, norm, log| values.read(id, norm, log));
    let top = origin.y + value(&position[1]) * scale.y;
    let height = scaled_font(size, scale.x.min(scale.y)).size * 1.3;
    let line = Rect::from_min_max(Pos2::new(bounds.left(), top), Pos2::new(bounds.right(), top + height));
    (line.is_finite() && line.height() > 0.0).then_some(line)
}

/// The unit a typed number is read in. A dial or a control's sole value drawing bound to its
/// parameter shows a computed readout, whose expression is inverted; when it cannot be inverted
/// a dial falls back to its format and a value drawing to the raw parameter value.
#[derive(Clone, Debug, PartialEq)]
enum ShownFormat {
    Format(TextFormat),
    Readout { expression: UiValue, parameter: String, fallback: TextFormat },
}

impl ShownFormat {
    fn typed(&self, typed: f64, current: f64, values: &Values<'_>) -> f64 {
        match self {
            Self::Format(format) => typed_in_shown_unit(typed, *format, current),
            Self::Readout { expression, parameter, fallback } => values
                .get(parameter)
                .and_then(|p| invert_readout(expression, p, typed, values))
                .unwrap_or_else(|| typed_in_shown_unit(typed, *fallback, current)),
        }
    }
}

/// Evaluate a readout expression with `parameter` set to `value` and every other value as the
/// canvas shows it, including host values such as `#time`, `#page` and readouts.
fn readout_at(expression: &UiValue, parameter: &GraphParameter, value: f64, values: &Values<'_>) -> f64 {
    expression.number(&|id, normalized, logarithmic| {
        if id == parameter.id {
            if normalized { normalized_value(parameter, value, logarithmic) } else { value }
        } else {
            values.read(id, normalized, logarithmic)
        }
    })
}

/// The raw parameter value whose shown readout equals `typed`, when the readout is monotonic
/// over the parameter's range; `None` when it cannot be inverted.
fn invert_readout(expression: &UiValue, parameter: &GraphParameter, typed: f64, values: &Values<'_>) -> Option<f64> {
    if !typed.is_finite() || !parameter.min.is_finite() || !parameter.max.is_finite() || parameter.max <= parameter.min
    {
        return None;
    }
    let low = readout_at(expression, parameter, parameter.min, values);
    let high = readout_at(expression, parameter, parameter.max, values);
    if !low.is_finite() || !high.is_finite() || (high - low).abs() <= f64::EPSILON {
        return None;
    }
    let increasing = high > low;
    // Check monotonicity before bisecting; endpoints alone do not rule out a fold.
    let mut previous = low;
    for step in 1..=32 {
        let value = parameter.min + (parameter.max - parameter.min) * (step as f64 / 32.0);
        let shown = readout_at(expression, parameter, value, values);
        if !shown.is_finite() {
            return None;
        }
        let slack = 1e-12 * (1.0 + previous.abs().max(shown.abs()));
        if (increasing && shown + slack < previous) || (!increasing && shown > previous + slack) {
            return None;
        }
        previous = shown;
    }
    let target = if increasing { typed.clamp(low, high) } else { typed.clamp(high, low) };
    let (mut lo, mut hi) = (parameter.min, parameter.max);
    for _ in 0..64 {
        let mid = lo + (hi - lo) * 0.5;
        let shown = readout_at(expression, parameter, mid, values);
        if !shown.is_finite() {
            return None;
        }
        if (shown < target) == increasing {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let result = lo + (hi - lo) * 0.5;
    let shown = readout_at(expression, parameter, result, values);
    let tolerance = 1e-6 * (1.0 + target.abs());
    ((shown - target).abs() <= tolerance).then_some(result)
}

/// The format a control shows its value in: a number field's or dial's own, else that of the
/// readout drawing bound to its parameter, else a value readout's shown unit, else a slide's
/// separate number field or a percent or balance fallback. A dial's computed readout and a
/// value drawing's expression are inverted through the expression so typing the displayed value
/// sets what is shown.
fn shown_format_on(
    control: &CustomControl,
    drawings: &[Draw],
    parameter: &GraphParameter,
    canvas: &DeviceUi,
    values: &Values<'_>,
) -> ShownFormat {
    let primary = control.y.as_ref().or(control.x.as_ref());
    let primary_id = primary.map(|binding| binding.parameter.as_str());
    if let Some(Widget::Dial { format, readout, .. }) = &control.widget {
        if let Some(readout) = readout
            && primary_id == Some(parameter.id.as_str())
        {
            return ShownFormat::Readout {
                expression: readout.value.clone(),
                parameter: parameter.id.clone(),
                fallback: *format,
            };
        }
        return ShownFormat::Format(*format);
    }
    if let Some(Widget::Number { format, .. }) = &control.widget {
        return ShownFormat::Format(*format);
    }
    if let Some(format) = drawings.iter().find_map(|draw| match draw {
        Draw::Text { parameter: Some(id), format, .. } if Some(id.as_str()) == primary_id => Some(*format),
        _ => None,
    }) {
        return ShownFormat::Format(format);
    }
    let bound = |id: &str| [control.x.as_ref(), control.y.as_ref()].into_iter().flatten().any(|b| b.parameter == id);
    if let Some(format) = drawings.iter().find_map(|draw| match draw {
        Draw::Text { parameter: Some(id), format, .. } if bound(id) => Some(*format),
        _ => None,
    }) {
        return ShownFormat::Format(format);
    }
    if let Some(Draw::Value { value, .. }) = sole_bound_value_drawing(drawings, primary_id) {
        return ShownFormat::Readout {
            expression: value.clone(),
            parameter: parameter.id.clone(),
            fallback: TextFormat::Number,
        };
    }
    if control.gesture == UiGesture::Slide
        && let Some(format) = canvas.controls.iter().find_map(|field| {
            let Widget::Number { format, .. } = field.widget.as_ref()? else { return None };
            if field.y.as_ref()?.parameter != parameter.id
                || field
                    .visible_when
                    .as_ref()
                    .is_some_and(|v| v.evaluate(&|id, norm, log| values.read(id, norm, log)) <= 0.)
            {
                return None;
            }
            Some(*format)
        })
    {
        return ShownFormat::Format(format);
    }
    if parameter.unit == "balance" && control.gesture == UiGesture::Position {
        return ShownFormat::Format(TextFormat::Balance);
    }
    let percent = parameter.unit == "%";
    ShownFormat::Format(if percent { TextFormat::Percent } else { TextFormat::Number })
}

/// [`shown_format_on`] for the canvas's direct tests: no sibling fields to search and the
/// binding's own parameter supplies the unit.
#[cfg(test)]
fn shown_format(control: &CustomControl, drawings: &[Draw], parameters: &[GraphParameter]) -> ShownFormat {
    let binding = control.y.as_ref().or(control.x.as_ref());
    let parameter = binding
        .and_then(|binding| parameters.iter().find(|p| p.id == binding.parameter))
        .or_else(|| parameters.first());
    let values = Values::new(parameters);
    let canvas = DeviceUi::default();
    match parameter {
        Some(parameter) => shown_format_on(control, drawings, parameter, &canvas, &values),
        None => ShownFormat::Format(TextFormat::Number),
    }
}

/// A number typed into a control, read in the unit its value is shown in (`current` is the value
/// now): a percentage or a balance in hundredths, seconds in milliseconds while they show as
/// milliseconds; anything else as it is.
pub(crate) fn typed_in_shown_unit(typed: f64, format: TextFormat, current: f64) -> f64 {
    match format {
        TextFormat::Percent | TextFormat::Balance => typed / 100.0,
        TextFormat::Seconds if current < 1.0 => typed / 1000.0,
        _ => typed,
    }
}

/// The sampler's mode buttons: a drawn glyph over the caption, both in the accent on a lighter
/// face for the chosen mode, in the dimmer text color for the others.
fn paint_sample_mode(
    painter: &egui::Painter,
    el: &crate::kit::element::Entered,
    bounds: Rect,
    label: &str,
    selected: bool,
    state: crate::kit::skin::State,
    palette: WidgetPalette,
) {
    let radius = el.radius_or(2.);
    let base = color(palette.control);
    let fill = el.background_or(if selected { base.gamma_multiply(1.35) } else { base });
    if !crate::kit::skin::button(painter, bounds, el, state, fill, radius) {
        painter.rect_filled(bounds.shrink(0.5), radius, fill);
    }
    el.paint_background(painter, bounds, radius);
    let ink = el.color_or(if selected { color(palette.accent) } else { color(palette.text).gamma_multiply(0.62) });
    let center = Pos2::new(bounds.center().x, bounds.top() + bounds.height() * 0.36);
    let stroke = Stroke::new(1.8, ink);
    match label {
        // Three cuts across a strip: the source in pieces.
        "Slice" => {
            painter.rect_stroke(
                Rect::from_center_size(center, Vec2::new(5., 16.)),
                1.,
                stroke,
                egui::StrokeKind::Middle,
            );
            for side in [-1., 1.] {
                painter.rect_stroke(
                    Rect::from_center_size(center + Vec2::new(side * 9., 0.), Vec2::new(5., 6.)),
                    1.,
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
        }
        // Scattered grains.
        "Grain" => {
            for (x, y) in [(-8., -4.), (-1., -7.), (7., -3.), (-4., 3.), (4., 5.), (10., 6.), (-10., 6.)] {
                painter.circle_filled(center + Vec2::new(x, y), 1.9, ink);
            }
        }
        // A cycle of a wave between two bars: the whole sample.
        _ => {
            for side in [-1., 1.] {
                painter.line_segment([center + Vec2::new(side * 11., -8.), center + Vec2::new(side * 11., 8.)], stroke);
            }
            let points = (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.;
                    center + Vec2::new(t * 16. - 8., -(t * std::f32::consts::TAU).sin() * 6.)
                })
                .collect();
            painter.add(egui::Shape::line(points, stroke));
        }
    }
    painter.text(
        Pos2::new(bounds.center().x, bounds.top() + bounds.height() * 0.76),
        egui::Align2::CENTER_CENTER,
        label,
        crate::kit::theme::ui_font(12.),
        ink,
    );
}

/// The native sampler gives up waveform height before its fixed-size controls scroll; a canvas
/// with a display that follows its room ([`follows_room`], the EQ's) grows to the height it is
/// given, up to [`MAX_ROOM`].
pub(super) fn fitted_size(canvas: &DeviceUi, available_height: f32) -> Vec2 {
    let sampler =
        canvas.size == [900., 220.] && canvas.controls.iter().any(|c| matches!(c.widget, Some(Widget::SampleWaveform)));
    let height = if sampler {
        available_height.clamp(168., 220.)
    } else if follows_room(canvas) {
        available_height.clamp(canvas.size[1], MAX_ROOM.max(canvas.size[1]))
    } else {
        canvas.size[1]
    };
    Vec2::new(canvas.size[0], height)
}

/// The most a canvas that follows its room grows to, in points.
const MAX_ROOM: f32 = 1200.0;

/// Whether `canvas` holds a host-drawn display that lays out from the rectangle it is given (the
/// EQ's), so a taller panel gives it a taller display rather than empty room: its other controls
/// keep their places and sizes. A strip never does: it is already scaled to its rect on both
/// axes, and growing its display as well would scale the growth a second time (#1745).
pub(crate) fn follows_room(canvas: &DeviceUi) -> bool {
    !canvas.strip && has_display(canvas)
}

/// Whether `canvas` holds a host-drawn display that lays out from its rectangle (the EQ's).
pub(crate) fn has_display(canvas: &DeviceUi) -> bool {
    canvas.controls.iter().any(|c| matches!(c.widget, Some(Widget::EqCurve)))
}

/// Whether `canvas` holds a line or a point that is dragged on its drawing ([`Widget::Handle`]):
/// a display made of the canvas's own drawings (Multiband's crossovers).
pub(crate) fn has_handles(canvas: &DeviceUi) -> bool {
    canvas.controls.iter().any(|c| matches!(c.widget, Some(Widget::Handle { .. })))
}

fn fitted_control_bounds(control: &CustomControl, height_reduction: f32) -> [f32; 4] {
    let [x, mut y, w, mut h] = control.bounds;
    if matches!(control.widget, Some(Widget::SampleWaveform | Widget::EqCurve)) {
        h -= height_reduction;
    } else if y >= 138. {
        y -= height_reduction;
    } else if control.x.as_ref().is_some_and(|b| b.parameter == "mode") && height_reduction > 0. {
        // Three mode buttons must fit beside the shorter waveform, above source controls.
        y = 24. + (y - 24.) / 24. * 20.;
        h = 18.;
    }
    [x, y, w, h]
}

/// The undo gesture of every bar a stroke of a `draw` control passes.
const DRAW_GESTURE: &str = "draw";

/// The pointer's way since the last frame while a stroke of `draw` controls goes on: a stroke
/// starts on a press on one of them and ends with the button's release, wherever that is.
fn draw_stroke(ui: &egui::Ui, id: egui::Id) -> Option<(Pos2, Pos2)> {
    let (down, now) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos()));
    let last = ui.data(|data| data.get_temp::<Pos2>(id))?;
    match now.filter(|_| down) {
        Some(now) => {
            ui.data_mut(|data| data.insert_temp(id, now));
            Some((last, now))
        }
        None => {
            ui.data_mut(|data| data.remove::<Pos2>(id));
            None
        }
    }
}

/// After a host-drawn display (the EQ's curve, the compressor's view) wrote its edits from
/// `from` on: leaves out those of parameters a macro maps, which follow the macro (`macro_map`),
/// so the display's other parameters still move, and marks the display while a macro maps any
/// of its parameters.
fn hold_mapped(
    ui: &egui::Ui,
    painter: &egui::Painter,
    bounds: Rect,
    parameters: &[GraphParameter],
    (track, at): (TrackId, &crate::detail::detail_view::DeviceAt),
    actions: &mut Vec<Action>,
    from: usize,
) {
    crate::detail::macro_map::hold(ui.ctx(), track, at, actions, from);
    if crate::detail::macro_map::maps_any(ui.ctx(), track, at, parameters.iter().map(|p| p.id.as_str())) {
        crate::detail::macro_map::mark(painter, bounds, colors().accent);
    }
}

/// The parameters a control moves (its x and its y), by id and name.
fn bound_params<'a>(control: &CustomControl, parameters: &'a [GraphParameter]) -> Vec<(&'a str, &'a str)> {
    [control.x.as_ref(), control.y.as_ref()]
        .into_iter()
        .flatten()
        .filter_map(|b| parameters.iter().find(|p| p.id == b.parameter))
        .map(|p| (p.id.as_str(), p.name.as_str()))
        .collect()
}

/// What every control does for a device group's macros (`macro_map`): leaves out its edits from
/// `from` on of parameters a macro maps, which follow the macro, marks it while a macro maps one
/// of the parameters it moves (`bound`), and gives `response`'s right-click Map to macro or Unmap
/// for each of them (so an X/Y pad's Y can be unmapped with X free).
#[allow(clippy::too_many_arguments)] // the control, where it is drawn and what dispatches for it
fn follow_macros(
    ui: &egui::Ui,
    painter: &egui::Painter,
    bounds: Rect,
    bound: &[(&str, &str)],
    (track, at): (TrackId, &crate::detail::detail_view::DeviceAt),
    response: Option<&egui::Response>,
    actions: &mut Vec<Action>,
    from: usize,
) {
    let Some(targets) = crate::detail::macro_map::of(ui.ctx(), track, at) else { return };
    crate::detail::macro_map::hold(ui.ctx(), track, at, actions, from);
    if bound.iter().any(|(id, _)| targets.mapping(id).is_some()) {
        crate::detail::macro_map::mark(painter, bounds, colors().accent);
    }
    if let Some(response) = response {
        crate::detail::macro_map::menu(response, track, &targets, bound, actions);
    }
}

#[allow(clippy::too_many_arguments)] // the canvas, its draw state and what dispatches for it
pub(crate) fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    canvas: &Arc<DeviceUi>,
    state: &crate::detail::device_widgets::PanelState<'_>,
    parameters: &[GraphParameter],
    track: TrackId,
    at: &crate::detail::detail_view::DeviceAt,
    actions: &mut Vec<Action>,
) {
    show_scaled(ui, rect, canvas, state, parameters, track, at, actions, canvas.strip);
}

/// [`show`], with the canvas scaled to `rect` on each axis, smaller too, when `scales` (a strip,
/// or an expanded panel's window scaled as a whole with the window's size); otherwise only shown
/// larger is stretched.
#[allow(clippy::too_many_arguments)] // the canvas, its draw state and what dispatches for it
pub(crate) fn show_scaled(
    ui: &mut egui::Ui,
    rect: Rect,
    canvas: &Arc<DeviceUi>,
    state: &crate::detail::device_widgets::PanelState<'_>,
    parameters: &[GraphParameter],
    track: TrackId,
    at: &crate::detail::detail_view::DeviceAt,
    actions: &mut Vec<Action>,
    scales: bool,
) {
    let address = at.0.iter().map(usize::to_string).collect::<Vec<_>>().join("-");
    let panel_id = format!("track-{}-device-{address}", track.0);
    // The panel's own sheet applies inside this scope only, over the application theme.
    let panel = crate::kit::element::DEVICE_PANEL.id(&panel_id).sheet(canvas.style.as_deref()).enter();
    let mut styled_ui = panel.ui(ui);
    let ui = &mut *styled_ui;
    // The Sampler's own commands name a device on the track by its index (#600); a device inside
    // a group (#672) is named by its last step.
    let device = at.0.last().copied().unwrap_or(0);
    // What its drawings take from the theme, read once in the panel's scope.
    let _colors = Colors::enter();
    let loaded = images(ui.ctx(), canvas);
    let tokens = Tokens::resolve(&panel);
    let painter = ui.painter_at(rect.intersect(ui.clip_rect()));
    let background = if canvas.background == DeviceUi::default().background {
        crate::kit::style_class::surface_or(colors().panel_background)
    } else {
        tokens.color(canvas.background)
    };
    // A clear background (a header strip's) leaves what is under the canvas showing.
    if canvas.background[3] > 0 {
        painter.rect_filled(rect, 0.0, panel.background_or(background));
        panel.paint_background(&painter, rect, 0.);
    }
    // A strip is scaled to the rect it is shown in on each axis, smaller too, as it has no scroll
    // bar. Any other canvas shown larger is stretched the same way; one shown shorter is fitted by
    // its controls (`fitted_size`), not squeezed.
    let stretch = Vec2::new(rect.width() / canvas.size[0].max(1.0), rect.height() / canvas.size[1].max(1.0));
    // A canvas that follows its room grows its display instead (`fitted_size`); one scaled with
    // a strip or a floating window is stretched to it.
    let stretch = if scales {
        stretch
    } else if follows_room(canvas) {
        Vec2::splat(1.0)
    } else {
        stretch.max(Vec2::splat(1.0))
    };
    let stretch = if (stretch - Vec2::splat(1.0)).length() < 0.001 { Vec2::splat(1.0) } else { stretch };
    // Shared by a device's compact and expanded canvases, but never part of its sound state.
    let page_id = crate::detail::detail_view::list_fold_id(ui, track, at).with("device-local-page");
    // The page picked this run, or else the one the project keeps for the device.
    let saved = parameters
        .iter()
        .rfind(|p| p.id == crate::detail::detail_view::SAVED_PAGE_ID)
        .map_or(0, |p| p.value.clamp(0.0, f64::from(suhina_device_sdk::ui::MAX_PAGE)) as u16);
    let page =
        ui.ctx().data(|data| data.get_temp::<u16>(page_id)).unwrap_or(saved).min(suhina_device_sdk::ui::MAX_PAGE);
    let page_value = GraphParameter::host_value(suhina_device_sdk::ui::PAGE_ID, f32::from(page));
    let mut values = Values { time: ui.input(|i| i.time), ..Values::new(parameters) };
    values.by_id.insert(suhina_device_sdk::ui::PAGE_ID, &page_value);
    if canvas.animate_when.as_ref().is_some_and(|v| v.evaluate(&|id, norm, log| values.read(id, norm, log)) > 0.0) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
    paint_scaled(&painter, &panel, &canvas.layers, rect.min, &values, &loaded, &tokens, stretch, None, true, None);
    let sample_panel = canvas.controls.iter().any(|c| matches!(c.widget, Some(Widget::SampleWaveform)));
    let reduction = canvas.size[1] - fitted_size(canvas, rect.height()).y;
    let stroke_id = ui.scope_id().with(("sd-draw", track.0, device));
    let stroke = draw_stroke(ui, stroke_id);
    let base_opacity = ui.opacity();
    for (control, drawings) in canvas.controls.iter().zip(&loaded.controls) {
        if sample_panel
            && control
                .x
                .iter()
                .chain(control.y.iter())
                .any(|binding| matches!(binding.parameter.as_str(), "warp" | "warp_mode" | "warp_beats" | "source_bpm"))
            && !ui
                .ctx()
                .data(|data| data.get_temp::<Arc<suhina_engine::AudioData>>(sample_source_id_at(track, &at.0)))
                .is_some_and(|source| !source.samples.is_empty())
        {
            continue;
        }
        if control.visible_when.as_ref().is_some_and(|v| v.evaluate(&|id, norm, log| values.read(id, norm, log)) <= 0.0)
        {
            continue;
        }
        let [x, y, w, h] = fitted_control_bounds(control, reduction);
        let bounds = Rect::from_min_size(rect.min + Vec2::new(x, y) * stretch, Vec2::new(w, h) * stretch);
        // A control with no effect in the device's current state is drawn dimmed and says why, but
        // still takes edits: dimming changes no parameter (`active_when`, sdk-custom-ui.md).
        let inactive = control
            .active_when
            .as_ref()
            .filter(|active| active.condition.evaluate(&|id, norm, log| values.read(id, norm, log)) <= 0.0)
            .map(|active| active.reason.as_str());
        let control_scope = match inactive {
            Some(_) => crate::kit::element::DEVICE_CONTROL.id(&control.id).attribute("inactive", "").enter(),
            None => crate::kit::element::DEVICE_CONTROL.id(&control.id).enter(),
        };
        let control_color = control_scope.look().own_color();
        // The sheet's `device-control[inactive] { opacity }` (the base sheet's 0.45), or that.
        let opacity = if inactive.is_some() {
            match control_scope
                .style()
                .and_then(|style| style.authored_value(suhina_style::property::Property::Opacity))
            {
                Some(suhina_style::value::Value::Number(opacity)) => opacity.clamp(0.0, 1.0),
                _ => INACTIVE_OPACITY,
            }
        } else {
            1.0
        };
        ui.set_opacity(base_opacity * opacity);
        let mut painter = painter.clone();
        painter.multiply_opacity(opacity);
        let restated;
        let control = match inactive {
            Some(reason) => {
                restated =
                    CustomControl { tooltip: inactive_tooltip(&control.tooltip, Some(reason)), ..control.clone() };
                &restated
            }
            None => control,
        };
        // The panel's sheet hides a control with `display: none`: artwork in a light and a dark
        // version, under `@media (prefers-color-scheme: …)`.
        if control_scope
            .style()
            .is_some_and(|style| style.keyword(suhina_style::property::Property::Display) == Some("none"))
        {
            continue;
        }
        // LFO modulation: while a mapping slot is armed, an unmapped parameter of another
        // device on the track takes the click as its target. Mapped parameters keep their real
        // control instead: dragging edits the base anchor, clicking opens the mapping menu, and
        // Map mode paints a badge that tells the active LFO's mapping from any other LFO's.
        let bound_parameter = control
            .x
            .as_ref()
            .or(control.y.as_ref())
            .map(|binding| binding.parameter.as_str())
            .and_then(|id| parameters.iter().find(|p| p.id == id && !p.id.starts_with('#')));
        let mut mapped_targets: Vec<(&GraphParameter, &crate::detail::detail_view::ModulatedParamBox)> = Vec::new();
        for binding in [control.x.as_ref(), control.y.as_ref()].into_iter().flatten() {
            let Some(mapped) = state.modulated.iter().find(|m| m.param == binding.parameter) else { continue };
            let Some(parameter) = parameters.iter().find(|p| p.id == mapped.param && !p.id.starts_with('#')) else {
                continue;
            };
            if !mapped_targets.iter().any(|(known, _)| known.id == parameter.id) {
                mapped_targets.push((parameter, mapped));
            }
        }
        let target_armed = bound_parameter.and_then(|parameter| {
            super::lfo_modulation::target_mode(
                ui.ctx(),
                track,
                at,
                state.builtin,
                parameter,
                super::lfo_modulation::canvas_control_mappable(control),
            )
        });
        if let Some(armed) = target_armed.as_ref().filter(|_| mapped_targets.is_empty()) {
            let accent = colors().accent;
            let field = painter.with_clip_rect(bounds.intersect(painter.clip_rect()));
            super::lfo_modulation::paint_target_fill(&field, bounds, accent);
            paint_control(
                &field,
                &painter,
                control,
                drawings,
                bounds,
                &values,
                &loaded,
                &tokens,
                None,
                canvas.accent_on,
                control_color,
            );
            super::lfo_modulation::paint_target_frame(&field, bounds, accent);
            super::lfo_modulation::target_click(
                ui,
                bounds,
                ui.scope_id().with(("lfo-map-target", track.0, &at.0, &control.id)),
                track,
                at,
                bound_parameter.map_or("", |p| p.id.as_str()),
                bound_parameter.map_or("", |p| p.name.as_str()),
                armed,
                actions,
            );
            continue;
        }
        if let Some(Widget::LfoScope { .. }) = &control.widget {
            let field = painter.with_clip_rect(bounds.intersect(painter.clip_rect()));
            let palette = colors();
            ui.push_id(ui.scope_id().with(("lfo-scope", track.0, &at.0, &control.id)), |ui| {
                super::lfo_modulation::show_scope(
                    ui,
                    &field,
                    bounds,
                    parameters,
                    track,
                    state.device,
                    at,
                    palette.accent,
                    palette.text_primary,
                    palette.border,
                    palette.control_background,
                    &control.name,
                );
            });
            continue;
        }
        if matches!(control.widget, Some(Widget::LfoMappings)) {
            let field = painter.with_clip_rect(bounds.intersect(painter.clip_rect()));
            super::lfo_modulation::show_mappings(ui, &field, bounds, state, track, at, actions);
            continue;
        }
        if let Some(mapping) = &state.mapping
            && let Some(parameter) = control.x.as_ref().or(control.y.as_ref()).map(|binding| binding.parameter.as_str())
            && mapping.candidates.iter().any(|id| id == parameter)
        {
            let position = mapping.mapped.iter().position(|id| id == parameter);
            let selected = super::device_mapping::selected(ui.ctx(), track, at).as_deref() == Some(parameter);
            let display =
                parameters.iter().find(|p| p.id == parameter).map_or(control.name.as_str(), |p| p.name.as_str());
            paint_control(
                &painter.with_clip_rect(bounds.intersect(painter.clip_rect())),
                &painter,
                control,
                drawings,
                bounds,
                &values,
                &loaded,
                &tokens,
                None,
                canvas.accent_on,
                control_color,
            );
            let status =
                position.map_or_else(|| "not mapped".to_owned(), |index| format!("controller dial {}", index + 1));
            let hit = ui
                .interact(bounds, ui.scope_id().with(("sd-map", track.0, &at.0, &control.id)), egui::Sense::click())
                .on_hover_text(format!("{display}: {status} — click to edit the parameter map"));
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Map parameter {display}")));
            let overlay_painter = painter.with_clip_rect(bounds.intersect(painter.clip_rect()));
            super::device_mapping::paint_overlay(&overlay_painter, bounds, position, selected, mapping.compact);
            if hit.clicked() {
                super::device_mapping::select(ui.ctx(), track, at, parameter);
            }
            continue;
        }
        if matches!(control.widget, Some(Widget::Envelope { .. })) {
            let role = crate::kit::element::ENVELOPE.enter();
            let style = role.style();
            let mut styled_ui = role.ui(ui);
            let ui = &mut *styled_ui;
            let from = actions.len();
            envelope(ui, bounds, control, parameters, (track, at), actions, style.as_ref(), inactive);
            let bound: Vec<(&str, &str)> = match &control.widget {
                Some(Widget::Envelope { attack, decay, level, release }) => {
                    [Some(attack), Some(decay), Some(level), release.as_ref()]
                        .into_iter()
                        .flatten()
                        .filter_map(|id| parameters.iter().find(|p| &p.id == id))
                        .map(|p| (p.id.as_str(), p.name.as_str()))
                        .collect()
                }
                _ => Vec::new(),
            };
            follow_macros(ui, &painter, bounds, &bound, (track, at), None, actions, from);
            continue;
        }
        if let Some(Widget::OscillatorScope { wave, shape }) = &control.widget {
            let role = crate::kit::element::WAVEFORM.enter();
            let style = role.style();
            let response = ui
                .interact(
                    bounds,
                    ui.scope_id().with(("sd-osc-scope", track.0, &at.0, &control.id)),
                    egui::Sense::hover(),
                )
                .on_hover_text(&control.tooltip);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &control.name));
            let painter = ui.painter_at(bounds.intersect(ui.clip_rect()));
            oscillator_scope(&painter, bounds, wave, shape.as_deref(), parameters, &tokens, style.as_ref());
            continue;
        }
        if let Some(Widget::OscillatorMixScope { sources, noise }) = &control.widget {
            let role = crate::kit::element::WAVEFORM.enter();
            let style = role.style();
            let response = ui
                .interact(
                    bounds,
                    ui.scope_id().with(("sd-mix-scope", track.0, &at.0, &control.id)),
                    egui::Sense::hover(),
                )
                .on_hover_text(&control.tooltip);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &control.name));
            let painter = ui.painter_at(bounds.intersect(ui.clip_rect()));
            oscillator_mix_scope(&painter, bounds, sources, noise.as_ref(), parameters, &tokens, style.as_ref());
            continue;
        }
        if let Some(Widget::ModulationScope { shape, amount, enabled }) = &control.widget {
            let role = crate::kit::element::WAVEFORM.enter();
            let style = role.style();
            let response = ui
                .interact(
                    bounds,
                    ui.scope_id().with(("sd-mod-scope", track.0, &at.0, &control.id)),
                    egui::Sense::hover(),
                )
                .on_hover_text(&control.tooltip);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &control.name));
            let painter = ui.painter_at(bounds.intersect(ui.clip_rect()));
            modulation_scope(
                &painter,
                bounds,
                shape,
                amount.as_deref(),
                enabled.as_deref(),
                parameters,
                &tokens,
                style.as_ref(),
            );
            continue;
        }
        if let Some(Widget::FilterScope { mode, cutoff, resonance }) = &control.widget {
            let role = crate::kit::element::WAVEFORM.enter();
            let style = role.style();
            let response = ui
                .interact(
                    bounds,
                    ui.scope_id().with(("sd-filter-scope", track.0, &at.0, &control.id)),
                    egui::Sense::hover(),
                )
                .on_hover_text(&control.tooltip);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &control.name));
            let painter = ui.painter_at(bounds.intersect(ui.clip_rect()));
            filter_scope(&painter, bounds, mode, cutoff, resonance.as_deref(), parameters, &tokens, style.as_ref());
            continue;
        }
        if let Some(Widget::CyclingScope { tilt, hold }) = &control.widget {
            let role = crate::kit::element::ENVELOPE.enter();
            let style = role.style();
            let from = actions.len();
            let response =
                cycling_scope(ui, bounds, control, tilt, hold, parameters, track, at, actions, &tokens, style.as_ref());
            // Both axes follow the macros: a mapped axis is left to its macro while the other
            // still moves, the scope is marked, and its menu maps or unmaps each axis.
            let bound: Vec<(&str, &str)> = [tilt, hold]
                .into_iter()
                .filter_map(|id| parameters.iter().find(|p| &p.id == id))
                .map(|p| (p.id.as_str(), p.name.as_str()))
                .collect();
            follow_macros(ui, &painter, bounds, &bound, (track, at), response.as_ref(), actions, from);
            continue;
        }
        if matches!(control.widget, Some(Widget::SampleRecording)) {
            let address = at.value();
            sample_recording(ui, bounds, track, &address, sample_source_id_at(track, &at.0), actions);
            continue;
        }
        if matches!(control.widget, Some(Widget::SampleAnalysis)) {
            // Its text in the panel sheet's ink (`device-control { color }`), so it reads over a
            // canvas's own artwork as the canvas's other text does, not in the theme's.
            let look = super::instrument_analysis::Look {
                ink: control_scope.color(),
                accent: control_scope.accent(),
                scale: stretch.min_elem(),
                ground: canvas_ground(canvas, &loaded, control.bounds),
            };
            super::instrument_analysis::show(ui, bounds, look, track, at, actions);
            continue;
        }
        if matches!(control.widget, Some(Widget::SampleFile)) {
            let look = super::instrument_analysis::Look {
                ink: control_scope.color(),
                accent: control_scope.accent(),
                scale: stretch.min_elem(),
                ground: None,
            };
            super::instrument_analysis::sample_file(ui, bounds, look, sample_source_id_at(track, &at.0));
            continue;
        }
        if matches!(control.widget, Some(Widget::DeviceSwitch)) {
            let _role = crate::kit::element::BUTTON.enter();
            crate::detail::device_widgets::switch(ui, bounds, state, track, at, actions);
            continue;
        }
        if let Some(Widget::DeviceFiles { part, what }) = &control.widget {
            let _role = crate::kit::element::DROPDOWN.enter();
            crate::detail::device_widgets::files(ui, bounds, *part, what, state, track, at, actions);
            continue;
        }
        if matches!(control.widget, Some(Widget::DeviceNote)) {
            let _role = crate::kit::element::LABEL.enter();
            crate::detail::device_widgets::note(&painter, bounds, state);
            continue;
        }
        if matches!(control.widget, Some(Widget::SampleWaveform)) {
            let role = crate::kit::element::WAVEFORM.enter();
            let style = role.style();
            let mut styled_ui = role.ui(ui);
            let ui = &mut *styled_ui;
            let from = actions.len();
            sample_waveform(
                ui,
                bounds,
                parameters,
                track,
                at,
                device,
                &at.0,
                at.value(),
                actions,
                !canvas.controls.iter().any(|c| matches!(c.widget, Some(Widget::SampleRecording))),
                style.as_ref(),
                inactive,
            );
            crate::detail::macro_map::hold(ui.ctx(), track, at, actions, from);
            continue;
        }
        // Strands is host-drawn from its expressions: the modes' energies and the strike are
        // usually the device's live values (`#r0` …), the rest its parameters.
        if let Some(Widget::Strands {
            modes,
            since,
            velocity,
            height,
            thickness,
            speed,
            presence,
            light,
            mid,
            shadow,
            thread,
        }) = &control.widget
        {
            let read = |v: &suhina_device_sdk::ui::UiValue| v.evaluate(&|id, norm, log| values.read(id, norm, log));
            let mut energies = [0.0; 6];
            for (energy, mode) in energies.iter_mut().zip(modes) {
                *energy = read(mode);
            }
            let inputs = super::strands::Inputs {
                modes: energies,
                since: read(since),
                velocity: read(velocity),
                height: read(height),
                thickness: read(thickness),
                speed: read(speed),
                presence: read(presence),
                colors: [*light, *mid, *shadow, *thread],
            };
            let id = ui.scope_id().with(("strands", track.0, device, &control.id));
            super::strands::show(ui, &painter, bounds, id, &inputs);
            continue;
        }
        // The EqCurve is host-drawn: the SDK's validator only lets the built-in EQ's own
        // parameter set claim the shape, so this canvas can only be its panel.
        if matches!(control.widget, Some(Widget::EqCurve)) {
            // `eq-curve` is no element of the registry, so it is drawn in the control's scope.
            let from = actions.len();
            super::eq_curve::show(ui, bounds, parameters, track, at, actions);
            hold_mapped(ui, &painter, bounds, parameters, (track, at), actions, from);
            continue;
        }
        // The CompressorDisplay is host-drawn as well: only the built-in Compressor's own
        // parameter set may claim it. Its ground, reduction and level colors are theme tokens.
        if matches!(control.widget, Some(Widget::CompressorDisplay)) {
            let palette = super::compressor_display::Palette {
                display: tokens.color([3, 0, 1, 255]),
                reduction: tokens.color([3, 0, 2, 255]),
                level: tokens.color([3, 0, 3, 255]),
            };
            let from = actions.len();
            super::compressor_display::show(ui, bounds, parameters, palette, track, at, actions);
            hold_mapped(ui, &painter, bounds, parameters, (track, at), actions, from);
            continue;
        }
        if let Some(Widget::Handle { color: line_color, span, offset, dot, relative, hollow }) = &control.widget {
            let from = actions.len();
            let response = handle(
                ui,
                &painter,
                (rect, bounds, stretch),
                control,
                HandleStyle {
                    color: *line_color,
                    span: span.as_ref(),
                    offset: offset.as_ref(),
                    dot: *dot,
                    relative: *relative,
                    hollow: *hollow,
                },
                parameters,
                (track, at),
                actions,
            );
            let bound = bound_params(control, parameters);
            follow_macros(ui, &painter, bounds, &bound, (track, at), response.as_ref(), actions, from);
            continue;
        }
        if let UiGesture::Draw(wanted) = control.gesture {
            let from = actions.len();
            let response = ui
                .interact(
                    bounds,
                    ui.scope_id().with(("sd-custom", track.0, device, &control.id)),
                    egui::Sense::click_and_drag(),
                )
                .on_hover_text(&control.tooltip);
            paint_control(
                &painter.with_clip_rect(bounds.intersect(painter.clip_rect())),
                &painter,
                control,
                drawings,
                bounds,
                &values,
                &loaded,
                &tokens,
                Some(&response),
                canvas.accent_on,
                control_color,
            );
            let Some((binding, p)) = control
                .y
                .as_ref()
                .and_then(|binding| Some((binding, parameters.iter().find(|p| p.id == binding.parameter)?)))
            else {
                continue;
            };
            if response.is_pointer_button_down_on() || response.clicked() {
                response.request_focus();
            }
            // Where the stroke passed this bar: this frame's stretch of it, or for the press that
            // starts one, the pointer itself.
            let pressed = response.is_pointer_button_down_on() || response.clicked();
            let pointer = ui.input(|i| i.pointer.latest_pos());
            let stretch_now = stroke.or_else(|| pointer.filter(|_| pressed).map(|at| (at, at)));
            if stroke.is_none()
                && pressed
                && let Some(at) = pointer
            {
                ui.data_mut(|data| data.insert_temp(stroke_id, at));
            }
            let height = stretch_now
                .filter(|(a, b)| a.x.min(b.x) < bounds.right() && a.x.max(b.x) >= bounds.left())
                .map(|(a, b)| {
                    let along = if (b.x - a.x).abs() > 0.5 {
                        ((bounds.center().x - a.x) / (b.x - a.x)).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    a.y + (b.y - a.y) * along
                })
                .map(|y| f64::from(((bounds.bottom() - y) / bounds.height()).clamp(0.0, 1.0)));
            let focused = response.has_focus();
            let (up, shift) = ui.input(|i| {
                (
                    i32::from(focused && i.key_pressed(egui::Key::ArrowUp))
                        - i32::from(focused && i.key_pressed(egui::Key::ArrowDown)),
                    i.modifiers.shift,
                )
            });
            let keyed = (up != 0).then(|| {
                key_share(p, normalized(p, binding.logarithmic), f64::from(up) * if shift { 0.001 } else { 0.01 })
            });
            if let Some(x) = control.x.as_ref().filter(|_| height.is_some())
                && parameters.iter().any(|w| w.id == x.parameter && w.value != f64::from(wanted))
            {
                actions.push(Action::new(
                    "device.setParam",
                    json!({
                        "track": track.0, "device": at.value(), "param": x.parameter, "value": wanted,
                        "gesture": DRAW_GESTURE
                    }),
                ));
            }
            if let Some(next) = height.or(keyed) {
                let value = value_at_share(p, next, binding.logarithmic);
                // The stroke is one gesture, which the window ends on mouse up (#1146); a click
                // or a key sets its bar even to the value it has.
                if value != p.value || response.clicked() || keyed.is_some() {
                    actions.push(Action::new(
                        "device.setParam",
                        json!({
                            "track": track.0, "device": at.value(), "param": p.id, "value": value,
                            "gesture": DRAW_GESTURE
                        }),
                    ));
                }
            }
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::Role::SpinButton, true, &control.name);
                info.current_text_value = Some(spoken_value(p));
                info
            });
            let bound = bound_params(control, parameters);
            follow_macros(ui, &painter, bounds, &bound, (track, at), Some(&response), actions, from);
            continue;
        }
        if let Some(binding) = &control.x
            && binding.parameter == suhina_device_sdk::ui::PAGE_ID
            && let UiGesture::Set(page) | UiGesture::Expand(page) = control.gesture
        {
            let response = ui
                .interact(bounds, ui.scope_id().with(("sd-custom", track.0, &at.0, &control.id)), egui::Sense::click())
                .on_hover_text(&control.tooltip);
            paint_control(
                &painter.with_clip_rect(bounds.intersect(painter.clip_rect())),
                &painter,
                control,
                drawings,
                bounds,
                &values,
                &loaded,
                &tokens,
                Some(&response),
                canvas.accent_on,
                control_color,
            );
            if response.clicked() {
                response.request_focus();
            }
            remember_keyboard_owner(&response);
            let keyboard = response.has_focus()
                && ui.input_mut(|input| {
                    input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || input.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                });
            if response.has_focus() {
                response.scroll_to_me(None);
            }
            if response.clicked() || keyboard {
                let page = page.min(suhina_device_sdk::ui::MAX_PAGE);
                ui.ctx().data_mut(|data| data.insert_temp(page_id, page));
                // Kept with the project, outside the undo history, so the panel opens here again.
                actions.push(Action::new(
                    "device.showPage",
                    json!({ "track": track.0, "device": at.value(), "page": page }),
                ));
                if matches!(control.gesture, UiGesture::Expand(_)) {
                    crate::detail::detail_view::open_expanded(ui.ctx(), track, at.clone());
                }
                ui.ctx().request_repaint();
            }
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::Role::Button, true, &control.name);
                info.selected = Some(control_selected(control, &values));
                info
            });
            continue;
        }
        if let UiGesture::Expand(page) = control.gesture {
            let response = ui
                .interact(bounds, ui.scope_id().with(("sd-custom", track.0, device, &control.id)), egui::Sense::click())
                .on_hover_text(&control.tooltip);
            paint_control(
                &painter.with_clip_rect(bounds.intersect(painter.clip_rect())),
                &painter,
                control,
                drawings,
                bounds,
                &values,
                &loaded,
                &tokens,
                Some(&response),
                canvas.accent_on,
                control_color,
            );
            let from = actions.len();
            if response.clicked() {
                if let Some(x) = &control.x {
                    actions.push(Action::new(
                        "device.setParam",
                        json!({
                            "track": track.0, "device": at.value(), "param": x.parameter, "value": page,
                            "gesture": control.id
                        }),
                    ));
                }
                crate::detail::detail_view::open_expanded(ui.ctx(), track, at.clone());
            }
            follow_macros(ui, &painter, bounds, &[], (track, at), None, actions, from);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &control.name));
            continue;
        }
        if control.gesture == UiGesture::Randomize {
            let response = ui
                .interact(bounds, ui.scope_id().with(("sd-custom", track.0, device, &control.id)), egui::Sense::click())
                .on_hover_text(&control.tooltip);
            paint_control(
                &painter.with_clip_rect(bounds.intersect(painter.clip_rect())),
                &painter,
                control,
                drawings,
                bounds,
                &values,
                &loaded,
                &tokens,
                Some(&response),
                canvas.accent_on,
                control_color,
            );
            if response.clicked() {
                actions.push(Action::new("device.randomize", json!({ "track": track.0, "device": at.value() })));
            }
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &control.name));
            continue;
        }
        if let UiGesture::Preset(index) = control.gesture {
            let response = ui
                .interact(bounds, ui.scope_id().with(("sd-custom", track.0, device, &control.id)), egui::Sense::click())
                .on_hover_text(&control.tooltip);
            paint_control(
                &painter.with_clip_rect(bounds.intersect(painter.clip_rect())),
                &painter,
                control,
                drawings,
                bounds,
                &values,
                &loaded,
                &tokens,
                Some(&response),
                canvas.accent_on,
                control_color,
            );
            if response.clicked()
                && let Some(preset) = canvas.presets.get(usize::from(index))
            {
                // Every value in one gesture, so the preset is one undo step.
                for (id, value) in &preset.values {
                    actions.push(Action::new(
                        "device.setParam",
                        json!({
                            "track": track.0, "device": at.value(), "param": id, "value": value,
                            "gesture": control.id
                        }),
                    ));
                }
            }
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &control.name));
            continue;
        }
        if matches!(
            control.widget,
            Some(Widget::Label { .. } | Widget::Panel { .. } | Widget::Separator | Widget::Graphic { .. })
        ) {
            paint_control(
                &painter.with_clip_rect(bounds.intersect(painter.clip_rect())),
                &painter,
                control,
                drawings,
                bounds,
                &values,
                &loaded,
                &tokens,
                None,
                canvas.accent_on,
                control_color,
            );
            continue;
        }
        let tooltip = if !mapped_targets.is_empty() {
            let mapped = mapped_targets
                .iter()
                .map(|(parameter, mapping)| {
                    let live = parameter.modulation.map_or_else(String::new, |m| {
                        super::lfo_modulation::live_suffix(Some(m.effective), m.clamped, &parameter.unit)
                    });
                    format!(
                        "{} base {:.2}{live} is driven by {} (LFO slot {}) — drag to move its base; click for the mapping menu",
                        parameter.name, parameter.value, mapping.source_name, mapping.slot
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            inactive_tooltip(&mapped, inactive)
        } else if sample_panel && control.y.as_ref().is_some_and(|b| b.parameter == "source_bpm") {
            let source = parameters.iter().find(|p| p.id == "source_bpm").map_or(0., |p| p.value);
            let enabled = parameters.iter().find(|p| p.id == "warp").is_some_and(|p| p.value > 0.);
            let bpm = ui.ctx().data(|d| d.get_temp::<f64>(egui::Id::unique("sampler-tempo"))).unwrap_or(120.);
            format!(
                "{}\nProject tempo: {bpm:.2} BPM. Source: {}. Warp {}.",
                control.tooltip,
                if source > 0. {
                    format!("{source:.2} BPM; playback {:.2}×", bpm / source)
                } else {
                    "Auto / saved legacy length".into()
                },
                if enabled { "on" } else { "off" }
            )
        } else {
            control.tooltip.clone()
        };
        // A bordered rate field (in Hz, or a number with a unit after it, as the sampler's LFO
        // rate and time) can be typed in as well as dragged. Other bordered numbers (an authored
        // panel's `number`, without a unit) keep the panel's own drag.
        if let Some(Widget::Number { bordered: true, decimals, format, prefix, suffix, .. }) = &control.widget
            && (*format == suhina_device_sdk::ui::TextFormat::Frequency
                || (*format == suhina_device_sdk::ui::TextFormat::Number && !suffix.is_empty()))
            && let Some(binding) = control.y.as_ref().or(control.x.as_ref())
            && let Some(p) = parameters.iter().find(|p| p.id == binding.parameter)
        {
            let role = crate::kit::element::VALUE.enter();
            let mut styled_ui = role.ui(ui);
            let ui = &mut *styled_ui;
            let mut value = p.value;
            let suffix = if *format == suhina_device_sdk::ui::TextFormat::Frequency { " Hz" } else { suffix.as_str() };
            let fine = ui.input(|i| if i.modifiers.shift { 0.1 } else { 1.0 });
            let mapped = mapped_targets.iter().any(|(parameter, _)| parameter.id == p.id);
            let response = ui
                .push_id(("sd-number", track.0, &at.0, &control.id), |ui| {
                    ui.put(
                        bounds,
                        egui::DragValue::new(&mut value)
                            .range(p.min..=p.max)
                            .speed(0.01 * fine)
                            .fixed_decimals(*decimals)
                            .prefix(prefix)
                            .suffix(suffix),
                    )
                })
                .inner
                .on_hover_text(if mapped {
                    tooltip.clone()
                } else {
                    inactive_tooltip("Drag to adjust, click to type; Shift for precision", inactive)
                });
            let click_only = mapped && response.clicked() && !response.dragged() && !response.double_clicked();
            if mapped && click_only {
                value = p.value;
                // Keep DragValue's focus so a click still enters click-to-type; Escape ownership
                // tracks the text edit it opens.
            }
            response.widget_info(|| {
                let name = if mapped { format!("{} mapped by LFO", p.name) } else { control.name.clone() };
                egui::WidgetInfo::labeled(egui::Role::SpinButton, true, name)
            });
            if let Some((parameter, mapping)) =
                mapped_targets.iter().find(|(parameter, _)| parameter.id == p.id).copied()
            {
                let palette = colors();
                let preview = super::lfo_modulation::modulation_at_base(
                    parameter.shape(),
                    parameter.modulation,
                    parameter.value,
                    value,
                );
                super::lfo_modulation::paint_modulation_indicator(
                    &painter,
                    bounds,
                    parameter.shape(),
                    value,
                    preview,
                    None,
                    0,
                    palette.accent,
                    palette.border,
                );
                super::lfo_modulation::paint_live_readout(
                    &painter,
                    bounds,
                    preview,
                    &parameter.unit,
                    palette.accent,
                    crate::kit::style_class::surface_or(palette.panel_background),
                    0,
                );
                if let Some(marker) = super::lfo_modulation::map_marker(ui.ctx(), track, at, mapping) {
                    super::lfo_modulation::paint_map_mode_marker(
                        &painter,
                        bounds,
                        marker,
                        palette.accent,
                        palette.text_secondary,
                        crate::kit::style_class::surface_or(palette.panel_background),
                    );
                }
                super::lfo_modulation::mapped_popup(&response, mapping, &parameter.name, track, actions);
            }
            let from = actions.len();
            if !click_only && value.is_finite() && (response.changed() || response.drag_stopped()) {
                actions.push(Action::new(
                    "device.setParam",
                    json!({
                        "track":track.0,"device":at.value(),"param":p.id,"value":value,
                        "gesture":control.id
                    }),
                ));
            }
            let bound = [(p.id.as_str(), p.name.as_str())];
            follow_macros(ui, &painter, bounds, &bound, (track, at), Some(&response), actions, from);
            continue;
        }
        let response = ui
            .interact(
                bounds,
                // Scoped to the canvas: the compact panel under an expanded one has controls of the same ids.
                ui.scope_id().with(("sd-custom", track.0, device, &control.id)),
                if control.gesture == UiGesture::Menu { egui::Sense::click() } else { egui::Sense::click_and_drag() },
            )
            .on_hover_text(tooltip);
        let horizontal_slider = control.gesture == UiGesture::Slide && control.x.is_some();
        let response = if horizontal_slider {
            response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        } else if matches!(control.gesture, UiGesture::Drag | UiGesture::Slide) {
            response.on_hover_cursor(egui::CursorIcon::ResizeVertical)
        } else {
            response
        };
        paint_control(
            &painter.with_clip_rect(bounds.intersect(painter.clip_rect())),
            &painter,
            control,
            drawings,
            bounds,
            &values,
            &loaded,
            &tokens,
            Some(&response),
            canvas.accent_on,
            control_color,
        );
        let mapped_click =
            !mapped_targets.is_empty() && response.clicked() && !response.dragged() && !response.double_clicked();
        if (response.is_pointer_button_down_on() || response.clicked() || response.drag_started()) && !mapped_click {
            response.request_focus();
        }
        if mapped_click {
            response.surrender_focus();
        }
        let focused = response.has_focus();
        remember_keyboard_owner(&response);
        // In a docked panel the window takes egui's focus from every control but a text field at
        // each frame's start, so the shortcuts keep the keys: a value control takes the arrows
        // (Shift with them too) and a typed number the way every value control does, once clicked,
        // until a click elsewhere (`widgets::value_keys`), docked or in a device's own window. It
        // takes the arrow events, so the focus's own reading below sees none of them twice.
        let takes_values = !matches!(
            control.gesture,
            UiGesture::Toggle | UiGesture::Momentary | UiGesture::Set(_) | UiGesture::Tab(_) | UiGesture::Menu
        );
        // A number typed shows on the control's value text, not over the whole knob.
        let typed_at = readout_line(control, drawings, bounds, &values).unwrap_or(response.rect);
        let (held_steps, held_shift, typed) = if horizontal_slider {
            crate::kit::widgets::horizontal_value_keys_at(ui, &response, typed_at)
        } else if takes_values {
            crate::kit::widgets::value_keys_at(ui, &response, typed_at)
        } else {
            (0, false, None)
        };
        if mapped_click {
            // A plain click opens the mapping menu, not a keyboard edit: let the value keys go so
            // arrows and Escape reach the menu and Map mode instead of editing behind it.
            crate::kit::widgets::release_value_keys(ui.ctx(), response.id);
        }
        let typed_value = typed.and_then(|t| t.trim().replace(',', ".").parse::<f64>().ok());
        let (mut dx, mut dy, button, fine) = ui.input(|i| {
            (
                i32::from(focused && i.key_pressed(egui::Key::ArrowRight))
                    - i32::from(focused && i.key_pressed(egui::Key::ArrowLeft)),
                i32::from(focused && i.key_pressed(egui::Key::ArrowUp))
                    - i32::from(focused && i.key_pressed(egui::Key::ArrowDown)),
                focused && (i.key_down(egui::Key::Space) || i.key_down(egui::Key::Enter)),
                if i.modifiers.shift || held_shift { 0.1 } else { 1.0 },
            )
        });
        if control.y.is_some() {
            dy += held_steps;
        } else {
            dx += held_steps;
        }
        let held_id = response.id.with("held");
        let held = response.is_pointer_button_down_on() || button;
        let was_held = ui.ctx().data_mut(|d| {
            let previous = d.get_temp::<bool>(held_id).unwrap_or(false);
            d.insert_temp(held_id, held);
            previous
        });
        let mut control_actions = Vec::new();
        let mut descriptions = Vec::new();
        let mut mapped_values: Vec<(&str, f64)> = Vec::new();
        let mut mapped_click_only = false;
        for (axis, binding) in [control.x.as_ref(), control.y.as_ref()].into_iter().enumerate() {
            let Some(binding) = binding else { continue };
            let Some(p) = parameters.iter().find(|p| p.id == binding.parameter) else { continue };
            descriptions.push(spoken_value(p));
            if control.gesture == UiGesture::Menu {
                let key_open =
                    focused && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space));
                // The menu sits a little clear of its control: glued to its bottom edge it
                // reads as clipping into it (the EQ's Mode, seen in use).
                //
                // Its own popup id: a parameter mapped by a group's macro also has the
                // right-click Map to macro menu, which uses the response's default popup id.
                // Sharing that id made a left-click open this list and then close it again, and
                // a right-click draw both menus at once.
                let mut popup = egui::Popup::menu(&response).id(response.id.with("menu")).gap(2.0);
                // A canvas whose sheet gives its menus a ground of their own (`popup {
                // background-color }`) keeps its look in them: its rows' ink on its own surface,
                // not on the theme's (a dark theme's frame under an ivory canvas's dark ink). Read
                // only while the menu shows or opens, so a closed menu costs no element.
                if popup.is_open() || response.clicked() || key_open {
                    let ground = crate::kit::element::POPUP.enter().background_or(Color32::TRANSPARENT);
                    if ground.a() > 0 {
                        popup = popup.frame(egui::Frame::popup(ui.style()).fill(ground));
                    }
                }
                if response.double_clicked() {
                    popup = popup.open_memory(Some(egui::SetOpenCommand::Bool(false)));
                    control_actions.push(Action::new("device.setParam",json!({"track":track.0,"device":at.value(),"param":p.id,"value":p.default,"gesture":control.id})));
                } else if key_open {
                    popup = popup.open_memory(Some(egui::SetOpenCommand::Toggle));
                }
                let mut picked = None;
                // The kit's compact menu rows (`kit::menu`), styled as every menu's are.
                popup.show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    ui.spacing_mut().scroll =
                        egui::style::ScrollStyle { bar_width: 6., ..egui::style::ScrollStyle::solid() };
                    ui.spacing_mut().interact_size.y = 14.;
                    let choices: Vec<(f64, &str)> = if let Some(Widget::ValueMenu { choices }) = &control.widget {
                        choices.iter().map(|(v, label)| (f64::from(*v), label.as_str())).collect()
                    } else {
                        p.ui.options.iter().enumerate().map(|(i, label)| (i as f64, label.as_str())).collect()
                    };
                    let text_width = choices
                        .iter()
                        .map(|(_, label)| {
                            ui.fonts_mut(|fonts| {
                                fonts
                                    .layout_no_wrap(
                                        (*label).into(),
                                        crate::kit::theme::ui_font(crate::kit::theme::TEXT_SMALL),
                                        Color32::WHITE,
                                    )
                                    .size()
                                    .x
                            })
                        })
                        .fold(0., f32::max);
                    let scroll = &ui.spacing().scroll;
                    let width = text_width + 16. + scroll.bar_width + scroll.bar_inner_margin + scroll.bar_outer_margin;
                    ui.set_min_width(
                        width.ceil() + if matches!(control.widget, Some(Widget::WaveformMenu)) { 48. } else { 0. },
                    );
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    egui::ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                        for (value, label) in choices {
                            let selected = p.value.round() == value;
                            let row = menu::Entry::new(label).chosen(selected).compact();
                            let clicked = if matches!(control.widget, Some(Widget::WaveformMenu)) {
                                // Taller, for the wave drawn after its name.
                                ui.spacing_mut().interact_size.y = 18.;
                                let response = row.show(ui);
                                ui.spacing_mut().interact_size.y = 14.;
                                let icon = Rect::from_min_size(
                                    response.rect.left_top() + Vec2::new(text_width + 12., 3.),
                                    Vec2::new(36., 10.),
                                );
                                let points = (0..49)
                                    .map(|i| {
                                        let t = f64::from(i) / 48.;
                                        let y = waveform(value as usize, t * if value == 5. { 3. } else { 1. });
                                        Pos2::new(
                                            icon.left() + t as f32 * icon.width(),
                                            icon.center().y - y as f32 * 4.,
                                        )
                                    })
                                    .collect();
                                ui.painter().add(egui::Shape::line(
                                    points,
                                    Stroke::new(
                                        1.,
                                        if selected { menu::chosen_ink(&response) } else { colors().accent },
                                    ),
                                ));
                                response.clicked()
                            } else {
                                row.show(ui).clicked()
                            };
                            if clicked {
                                picked = Some(value);
                                ui.close();
                            }
                        }
                    });
                });
                if let Some(value) = picked.filter(|v| *v != p.value) {
                    control_actions.push(Action::new(
                        "device.setParam",
                        json!({"track":track.0,"device":at.value(),"param":p.id,"value":value,"gesture":control.id}),
                    ));
                }
                continue;
            }
            let discrete = matches!(
                p.control,
                suhina_device_sdk::ParameterControl::Integer
                    | suhina_device_sdk::ParameterControl::Toggle
                    | suhina_device_sdk::ParameterControl::Button
                    | suhina_device_sdk::ParameterControl::Choice
                    | suhina_device_sdk::ParameterControl::Radio
            );
            let old = normalized(p, binding.logarithmic);
            let mut next = old;
            let mut stopped = false;
            let stop = |position, travel| {
                let default = normalized_value(p, p.default, binding.logarithmic);
                (control.x.is_none() || control.y.is_none()) && p.drag_at_default(position, default, travel, fine < 1.0)
            };
            match control.gesture {
                // Both gestures move the handle by the pointer's travel and bring the
                // pointer back on the handle on release (docs/design/components.md › Knob).
                UiGesture::Position | UiGesture::Slide if response.dragged() => {
                    let held_id = response.id.with(("position-held", axis));
                    let back_id = response.id.with("position-back");
                    let held = ui.data(|data| data.get_temp::<f64>(held_id)).filter(|_| !response.drag_started());
                    let from = held.unwrap_or_else(|| {
                        // A slider always starts from its current value. A modulated position
                        // also starts from the base so pressing the live point keeps the base.
                        if control.gesture == UiGesture::Slide || p.modulation.is_some_and(|m| m.effective.is_finite())
                        {
                            old
                        } else {
                            let press = ui.input(|i| i.pointer.press_origin()).unwrap_or(bounds.center());
                            if axis == 0 {
                                (press.x - bounds.left()) as f64 / w as f64
                            } else {
                                (bounds.bottom() - press.y) as f64 / h as f64
                            }
                        }
                    });
                    let delta = crate::kit::widgets::value_drag_delta(ui, &response);
                    let moved = if axis == 0 { delta.x as f64 / w as f64 } else { -delta.y as f64 / h as f64 } * fine;
                    next = (from + moved).clamp(0.0, 1.0);
                    ui.data_mut(|data| data.insert_temp(held_id, next));
                    stopped = stop(next, f64::from(if axis == 0 { w } else { h }));
                    if stopped {
                        next = normalized_value(p, p.default, binding.logarithmic);
                    }
                    // The point the pointer comes back to: this axis's place, the other axis's as
                    // the drag left it (or where the press was).
                    let mut back = ui
                        .data(|data| data.get_temp::<Pos2>(back_id))
                        .filter(|_| !response.drag_started())
                        .or_else(|| ui.input(|i| i.pointer.press_origin()))
                        .unwrap_or(bounds.center());
                    if axis == 0 {
                        back.x = bounds.left() + w * next as f32;
                    } else {
                        back.y = bounds.bottom() - h * next as f32;
                    }
                    ui.data_mut(|data| data.insert_temp(back_id, back));
                    crate::kit::widgets::value_drag_returns_to(ui.ctx(), back);
                }
                UiGesture::Position if response.clicked() && mapped_targets.is_empty() => {
                    if let Some(pos) = response.interact_pointer_pos() {
                        next = if axis == 0 {
                            (pos.x - bounds.left()) as f64 / w as f64
                        } else {
                            (bounds.bottom() - pos.y) as f64 / h as f64
                        };
                    }
                }
                UiGesture::Drag if response.dragged() => {
                    let delta = crate::kit::widgets::value_drag_delta(ui, &response);
                    // Rounding, silence and the default stop can all hide small movements.
                    // Keep the unsnapped position so the same drag can pass the stop.
                    let position_id = response.id.with(("drag-position", axis));
                    if !response.drag_started() {
                        next = ui.data(|data| data.get_temp::<f64>(position_id)).unwrap_or(old);
                    }
                    next += if axis == 0 {
                        delta.x as f64 / crate::kit::widgets::PARAMETER_DRAG_PIXELS
                    } else {
                        -delta.y as f64 / crate::kit::widgets::PARAMETER_DRAG_PIXELS
                    } * fine
                        * f64::from(binding.drag_scale);
                    next = next.clamp(0.0, 1.0);
                    ui.data_mut(|data| data.insert_temp(position_id, next));
                    stopped =
                        stop(next, crate::kit::widgets::PARAMETER_DRAG_PIXELS / f64::from(binding.drag_scale.abs()));
                }
                UiGesture::Toggle if response.clicked() => next = if old >= 0.5 { 0.0 } else { 1.0 },
                UiGesture::Set(value) | UiGesture::Tab(value)
                    if (response.clicked() || button) && mapped_targets.is_empty() =>
                {
                    let value = if matches!(control.gesture, UiGesture::Tab(_)) && p.value == f64::from(value) {
                        0.
                    } else {
                        f64::from(value)
                    };
                    next = normalized_value(p, value, binding.logarithmic);
                }
                UiGesture::Momentary => next = f64::from(response.is_pointer_button_down_on() || button),
                _ => {}
            }
            if takes_values {
                let step =
                    f64::from(if axis == 0 { dx } else { dy }) * 0.01 * fine * f64::from(binding.drag_scale.signum());
                next = key_share(p, next, step);
            }
            // Avoid a lossy round trip on a logarithmic control, including on release.
            let mut value = if stopped {
                p.default
            } else if next == old {
                p.value
            } else {
                value_at_share(p, next, binding.logarithmic)
            };
            let step_click = if matches!(control.widget, Some(Widget::Stepper { .. }))
                && response.clicked()
                && mapped_targets.is_empty()
            {
                response
                    .interact_pointer_pos()
                    .filter(|pos| pos.x >= bounds.right() - 12.)
                    .map_or(0, |pos| if pos.y < bounds.center().y { 1 } else { -1 })
            } else {
                0
            };
            // A negative scale steps the other way too; a stepper's own buttons keep their direction.
            let key_delta = (if axis == 0 { dx } else { dy }) * binding.drag_scale.signum() as i32 + step_click;
            // A parameter in semitones (a transpose, a pitch) steps one semitone with an arrow key,
            // and an octave with Shift: a tenth of a semitone would round away on a whole-semitone
            // value, and an octave is the step a pitch is moved by.
            let semitones = p.unit == "st";
            if key_delta != 0 && takes_values && (discrete || p.ui.step > 0.0 || step_click != 0 || semitones) {
                let step = if semitones && step_click == 0 {
                    if fine < 1.0 { crate::kit::widgets::OCTAVE } else { 1.0 }
                } else if discrete {
                    p.ui.step.max(1.0)
                } else if let Some(Widget::Stepper { decimals }) = control.widget {
                    10_f64.powi(-(decimals.min(8) as i32)) * fine
                } else {
                    p.ui.step * fine
                };
                value = (p.value + f64::from(key_delta) * step).clamp(p.min, p.max);
            } else if key_delta != 0
                && takes_values
                && let Some(unit) = p.ui.arrow_unit
            {
                use crate::kit::widgets::ArrowSteps;
                let steps = ArrowSteps::get(ui.ctx());
                let shift = fine < 1.;
                // Count whole displayed ticks so a preceding drag leaves no hidden fraction.
                let (start, scale, amount) = match unit {
                    ArrowUnit::Whole => (p.value.round_ties_even(), 1., steps.whole(shift)),
                    ArrowUnit::Percent => ((p.value * 100.).round_ties_even(), 100., steps.whole(shift)),
                    ArrowUnit::TenthPercent => (percent_tenths(p.value), 1000., steps.tenths(shift)),
                };
                let ticks = start + f64::from(key_delta) * f64::from(amount);
                value = (ticks / scale).clamp(p.min, p.max);
            }
            if response.double_clicked() {
                value = p.default;
            }
            // A number typed and Enter: the value itself, for the control's own parameter (its
            // upright binding, else its sideways one).
            let primary = (axis == 1) == control.y.is_some();
            let typed_here = typed_value.filter(|v| primary && v.is_finite());
            if let Some(typed) = typed_here {
                let shown = shown_format_on(control, drawings, p, canvas, &values);
                value = shown.typed(typed, p.value, &values).clamp(p.min, p.max);
            }
            if mapped_targets.iter().any(|(parameter, _)| parameter.id == p.id) {
                mapped_values.push((p.id.as_str(), value));
            }
            // Reuse the SDK's discrete/range rules through the shared command.
            let moved = if stopped { p.value != p.default } else { next != old };
            let changed = moved || response.double_clicked() || step_click != 0 || typed_here.is_some();
            let interacting = response.clicked()
                || response.dragged()
                || typed_here.is_some()
                || dx != 0
                || dy != 0
                || (control.gesture == UiGesture::Momentary && (held || was_held));
            if mapped_targets.iter().any(|(parameter, _)| parameter.id == p.id)
                && response.clicked()
                && !response.dragged()
                && !response.double_clicked()
            {
                mapped_click_only = true;
            }
            // Clicking a drag control just focuses it for typing. An actual drag ends below.
            let released = was_held && !held && !matches!(control.gesture, UiGesture::Drag | UiGesture::Slide);
            if (mapped_targets.is_empty() || !mapped_click_only)
                && ((interacting && changed) || response.drag_stopped() || released)
            {
                control_actions.push(Action::new(
                    "device.setParam",
                    json!({
                        "track": track.0, "device": at.value(), "param": p.id, "value": value,
                        "gesture": control.id
                    }),
                ));
            }
        }
        // A parameter a macro maps follows the macro (`macro_map`): its control is marked, its
        // own moves send nothing and its right-click unmaps it; any other's offers Map to macro.
        let bound = bound_params(control, parameters);
        follow_macros(ui, &painter, bounds, &bound, (track, at), Some(&response), &mut control_actions, 0);
        // Both axes are one undo gesture, including a single click or a keyboard step.
        actions.extend(control_actions);
        for (row, &(parameter, mapping)) in mapped_targets.iter().enumerate() {
            let palette = colors();
            let base =
                mapped_values.iter().find(|(id, _)| *id == parameter.id).map_or(parameter.value, |&(_, value)| value);
            let preview = super::lfo_modulation::modulation_at_base(
                parameter.shape(),
                parameter.modulation,
                parameter.value,
                base,
            );
            let arc = modulation_arc(control, drawings, bounds, &values);
            super::lfo_modulation::paint_modulation_indicator(
                &painter,
                bounds,
                parameter.shape(),
                base,
                preview,
                arc,
                row,
                palette.accent,
                palette.border,
            );
            super::lfo_modulation::paint_live_readout(
                &painter,
                bounds,
                preview,
                &parameter.unit,
                palette.accent,
                crate::kit::style_class::surface_or(palette.panel_background),
                row,
            );
            if let Some(marker) = super::lfo_modulation::map_marker(ui.ctx(), track, at, mapping) {
                super::lfo_modulation::paint_map_mode_marker(
                    &painter,
                    bounds,
                    marker,
                    palette.accent,
                    palette.text_secondary,
                    crate::kit::style_class::surface_or(palette.panel_background),
                );
            }
        }
        if !mapped_targets.is_empty() {
            let popup_mappings: Vec<(&crate::detail::detail_view::ModulatedParamBox, &str)> =
                mapped_targets.iter().map(|(parameter, mapping)| (*mapping, parameter.name.as_str())).collect();
            super::lfo_modulation::mapped_popups(&response, &popup_mappings, track, actions);
        }
        let mapped_label = (!mapped_targets.is_empty()).then(|| {
            let names: Vec<&str> = mapped_targets.iter().map(|(parameter, _)| parameter.name.as_str()).collect();
            format!("{} mapped by LFO", names.join(" and "))
        });
        response.widget_info(|| {
            let kind = if takes_values { egui::Role::SpinButton } else { egui::Role::Button };
            let label = mapped_label.as_deref().unwrap_or(&control.name);
            let mut info = egui::WidgetInfo::labeled(kind, true, label);
            if takes_values && let [(id, _)] = bound.as_slice() {
                info.value = values.get(id).map(|p| p.value);
            }
            info.current_text_value = Some(descriptions.join(", "));
            info
        });
        if focused || response.is_pointer_button_down_on() || response.dragged() {
            let r = bounds.shrink(0.5);
            let leg = 3.0_f32.min(r.width() * 0.25).min(r.height() * 0.25);
            let stroke = Stroke::new(1., colors().text_primary);
            for (corner, dx, dy) in [
                (r.left_top(), 1., 1.),
                (r.right_top(), -1., 1.),
                (r.left_bottom(), 1., -1.),
                (r.right_bottom(), -1., -1.),
            ] {
                painter.line_segment([corner + Vec2::new(dx * leg, 0.), corner], stroke);
                painter.line_segment([corner, corner + Vec2::new(0., dy * leg)], stroke);
            }
        }
    }
    ui.set_opacity(base_opacity);
}

#[cfg(test)]
#[path = "device_canvas_tests.rs"]
mod tests;

#[cfg(test)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../device-sdk/examples/delay.rs"]
mod delay_example;

/// A MIDI key parameter's value as its note name (60 is C3), the way the host names keys.
fn key_text(value: f64) -> String {
    crate::interaction::key_name::key_name(value.round().clamp(0.0, 127.0) as u8)
}

/// What a screen reader hears for a bound parameter: a key by its note name, others with their unit.
fn spoken_value(p: &GraphParameter) -> String {
    if p.unit == "key" {
        format!("{}: {}", p.name, key_text(p.value))
    } else {
        format!("{}: {} {}", p.name, p.value, p.unit)
    }
}
