// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the graphics card did, in the trace: the adapter the window draws with, a lost device and
//! the reason the driver gave, any other error wgpu reports, and how much the window draws a
//! frame (about how many triangle indices, and where on the window most of them are).
//!
//! A lost device is the one error wgpu passes over silently, and egui-wgpu panics on the next
//! frame it uploads ("Failed to create staging buffer for index data", egui issues 8265 and
//! 8450): the window closed with the project. So the device is polled before each frame is handed
//! on, which runs its loss callback as soon as the loss is known, and once it is lost the frame
//! goes on with nothing to draw: egui-wgpu asks for a staging buffer only for a frame with
//! triangles in it, so the window stays open (blank) and the sound and the project with it. Other
//! errors, which wgpu's own handler turns into a panic, are written to the trace instead: a frame
//! drawn wrong is better than a window that closes.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui::epaint::{ClippedShape, Shape};
use eframe::wgpu;

/// Set once the device is lost: from then on every frame fails to draw.
pub static DEVICE_LOST: AtomicBool = AtomicBool::new(false);

/// How often the frames' size is written, and the size over which a frame is counted as large.
const REPORT_EVERY: Duration = Duration::from_secs(5);
const LARGE_FRAME: usize = 200_000;
/// About how many points egui draws a circle, ellipse or curve with, and a rounded rectangle.
const ROUND_POINTS: usize = 32;

/// Writes the adapter to the trace and watches the device: its loss and its errors.
pub fn watch(gpu: &eframe::egui_wgpu::RenderState) {
    let info = gpu.adapter.get_info();
    suhina_plugins::trace!(
        "gpu: {} ({:?}, {:?}), driver {} {}",
        info.name,
        info.backend,
        info.device_type,
        info.driver,
        info.driver_info
    );
    let started = Instant::now();
    gpu.device.set_device_lost_callback(move |reason, message| {
        DEVICE_LOST.store(true, Ordering::Relaxed);
        suhina_plugins::trace!(
            "gpu: the device was lost after {:.1} s ({reason:?}): {message}",
            started.elapsed().as_secs_f64()
        );
    });
    gpu.device.on_uncaptured_error(Arc::new(|error: wgpu::Error| {
        suhina_plugins::trace!("gpu: error: {error}");
    }));
}

/// Installs the frame watch on `ctx`: with `device`, the guard that stops drawing once it is
/// lost; while tracing is on, the frames' size.
pub fn install(ctx: &egui::Context, device: Option<wgpu::Device>) {
    ctx.add_plugin(MeshWatch { device, ..MeshWatch::default() });
}

/// The device it polls, whether its loss was written, and the largest frame of the last
/// [`REPORT_EVERY`], with where its indices were.
#[derive(Default)]
struct MeshWatch {
    device: Option<wgpu::Device>,
    told: bool,
    since: Option<Instant>,
    frames: usize,
    large: usize,
    largest: usize,
    parts: Vec<(egui::Rect, usize)>,
}

impl egui::Plugin for MeshWatch {
    fn debug_name(&self) -> &'static str {
        "suhina gpu mesh watch"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        if let Some(device) = self.device.as_ref()
            && !DEVICE_LOST.load(Ordering::Relaxed)
        {
            // Runs the loss callback now if the device is gone: the frame below then draws nothing.
            let _ = device.poll(wgpu::PollType::Poll);
        }
        if DEVICE_LOST.load(Ordering::Relaxed) {
            if !self.told {
                self.told = true;
                suhina_plugins::trace!(
                    "gpu: the device is lost: the window draws nothing from now on instead of closing"
                );
            }
            output.shapes.clear();
            return;
        }
        if !suhina_plugins::trace::on() {
            return;
        }
        let (total, parts) = frame_indices(&output.shapes);
        self.frames += 1;
        if total >= LARGE_FRAME {
            self.large += 1;
        }
        if total > self.largest {
            self.largest = total;
            self.parts = parts;
        }
        let now = Instant::now();
        let since = *self.since.get_or_insert(now);
        if now.duration_since(since) >= REPORT_EVERY {
            let parts: Vec<String> = self
                .parts
                .iter()
                .map(|(r, n)| format!("{:.0},{:.0}–{:.0},{:.0}: {n}", r.min.x, r.min.y, r.max.x, r.max.y))
                .collect();
            suhina_plugins::trace!(
                "frames drawn: {} in {:.1} s, the largest about {} indices ({} over {LARGE_FRAME}); most in {}",
                self.frames,
                now.duration_since(since).as_secs_f64(),
                self.largest,
                self.large,
                parts.join("; ")
            );
            self.since = Some(now);
            self.frames = 0;
            self.large = 0;
            self.largest = 0;
            self.parts.clear();
        }
    }
}

/// About how many indices a frame's shapes tessellate to, and the three clip rectangles that
/// hold the most, largest first.
fn frame_indices(shapes: &[ClippedShape]) -> (usize, Vec<(egui::Rect, usize)>) {
    let mut by_clip: HashMap<[i32; 4], (egui::Rect, usize)> = HashMap::new();
    let mut total = 0usize;
    for clipped in shapes {
        let n = indices(&clipped.shape);
        total = total.saturating_add(n);
        let r = clipped.clip_rect;
        let key = [r.min.x, r.min.y, r.max.x, r.max.y].map(|v| v.round().clamp(-1e6, 1e6) as i32);
        let entry = by_clip.entry(key).or_insert((r, 0));
        entry.1 = entry.1.saturating_add(n);
    }
    let mut parts: Vec<(egui::Rect, usize)> = by_clip.into_values().collect();
    parts.sort_by_key(|part| std::cmp::Reverse(part.1));
    parts.truncate(3);
    (total, parts)
}

/// About how many indices egui's tessellator makes of `shape`, with anti-aliasing on: a filled
/// outline of `n` points six an edge, a stroke along it eighteen a segment, a glyph six.
fn indices(shape: &Shape) -> usize {
    let outline = |points: usize, filled: bool, stroked: bool, closed: bool| {
        let segments = if closed { points } else { points.saturating_sub(1) };
        (if filled { points * 6 } else { 0 }) + (if stroked { segments * 18 } else { 0 })
    };
    match shape {
        Shape::Noop | Shape::Callback(_) => 0,
        Shape::Vec(shapes) => shapes.iter().map(indices).fold(0, usize::saturating_add),
        Shape::Mesh(mesh) => mesh.indices.len(),
        Shape::LineSegment { .. } => 18,
        Shape::Path(path) => outline(path.points.len(), path.fill.a() > 0, !path.stroke.is_empty(), path.closed),
        Shape::Circle(c) => outline(ROUND_POINTS, c.fill.a() > 0, !c.stroke.is_empty(), true),
        Shape::Ellipse(e) => outline(ROUND_POINTS, e.fill.a() > 0, !e.stroke.is_empty(), true),
        Shape::Rect(r) => {
            let points = if r.corner_radius == egui::CornerRadius::ZERO { 4 } else { ROUND_POINTS };
            outline(points, r.fill.a() > 0, !r.stroke.is_empty(), true)
        }
        Shape::Text(text) => text.galley.rows.iter().map(|row| row.row.glyphs.len() * 6).fold(0, usize::saturating_add),
        Shape::QuadraticBezier(b) => outline(ROUND_POINTS, b.fill.a() > 0, !b.stroke.is_empty(), b.closed),
        Shape::CubicBezier(b) => outline(ROUND_POINTS, b.fill.a() > 0, !b.stroke.is_empty(), b.closed),
        Shape::Band(_) => 6 * ROUND_POINTS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, Pos2, Rect, Stroke, pos2};

    fn clipped(shape: Shape, clip: Rect) -> ClippedShape {
        ClippedShape { clip_rect: clip, shape, transform_after_tessellation: Default::default() }
    }

    /// A 257-point line, as the EQ draws its curves, is 256 stroked segments; a fill under it
    /// as a mesh counts its own indices.
    #[test]
    fn a_curve_and_a_mesh_count_their_indices() {
        let points: Vec<Pos2> = (0..257).map(|i| pos2(i as f32, 0.0)).collect();
        assert_eq!(indices(&Shape::line(points, Stroke::new(1.5, Color32::WHITE))), 256 * 18);
        let mut mesh = egui::Mesh::default();
        for i in 0..4 {
            mesh.colored_vertex(pos2(i as f32, 0.0), Color32::WHITE);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        assert_eq!(indices(&Shape::mesh(mesh)), 6);
        assert_eq!(indices(&Shape::Noop), 0);
    }

    /// The frame's indices add up, and the clip rectangle holding the most comes first.
    #[test]
    fn the_largest_part_of_a_frame_comes_first() {
        let small = Rect::from_min_max(pos2(0.0, 0.0), pos2(10.0, 10.0));
        let big = Rect::from_min_max(pos2(0.0, 20.0), pos2(100.0, 80.0));
        let line =
            |n: usize| Shape::line((0..n).map(|i| pos2(i as f32, 0.0)).collect(), Stroke::new(1.0, Color32::RED));
        let shapes = [clipped(line(3), small), clipped(line(11), big), clipped(line(2), big)];
        let (total, parts) = frame_indices(&shapes);
        assert_eq!(total, (2 + 10 + 1) * 18);
        assert_eq!(parts.first().map(|p| p.1), Some(11 * 18));
        assert_eq!(parts.len(), 2);
    }
}
