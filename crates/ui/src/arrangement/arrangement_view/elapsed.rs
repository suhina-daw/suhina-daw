// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The clock shares the arrangement's beat viewport, including during a tempo ramp.
use super::*;
use crate::kit::time_axis::TimeViewport;

pub(super) const HEIGHT: f32 = 21.0;

fn clock(seconds: f64, precise: bool) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as u64;
    let seconds = ms / 1000 % 60;
    let minutes = ms / 60000;
    let mut text = if minutes >= 60 {
        format!("{}:{:02}:{seconds:02}", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}:{seconds:02}")
    };
    if precise {
        text.push_str(&format!(".{:03}", ms % 1000));
    }
    text
}

fn step_ms(seconds_per_label: f64) -> u64 {
    let needed = (seconds_per_label * 1000.0).ceil() as u64;
    [
        1, 2, 5, 10, 20, 50, 100, 200, 250, 500, 1000, 2000, 5000, 10000, 15000, 30000, 60000, 120000, 300000, 600000,
        900000, 1800000, 3600000, 7200000,
    ]
    .into_iter()
    .find(|step| *step >= needed)
    .unwrap_or(14400000)
}

pub(super) fn draw(ui: &Ui, strip: Rect, headers: egui::Rangef, time: Rect, axis: &TimeViewport, timeline: &Timeline) {
    let Some(map) = timeline.tempo.as_ref() else { return };
    let ticks = Rect::from_x_y_ranges(time.x_range(), strip.y_range());
    let label = Rect::from_x_y_ranges(headers, strip.y_range()).intersect(strip);
    let painter = ui.painter_at(strip);
    let ink = crate::kit::element::caption_ink();
    let bright = crate::kit::element::value_ink();
    let accent = crate::kit::element::ARRANGEMENT.look().accent();
    let font = theme::mono_font(10.0);
    painter.rect_filled(strip, 0.0, crate::detail::detail_fill("window"));
    painter.hline(strip.x_range(), strip.top() + 0.5, theme::hairline(ink.gamma_multiply(0.35)));
    let first = map.time_at(axis.beat_at(ticks.left()).max(0.0));
    let last = map.time_at(axis.beat_at(ticks.right()).max(0.0));
    let spacing = if last >= 3600.0 { 98.0 } else { 78.0 };
    let step = step_ms((last - first) * spacing / f64::from(ticks.width().max(1.0)));
    let start = (first * 1000.0).floor() as u64 / step;
    let grid = ui.painter_at(ticks);
    let mut edge = ticks.left() - 1.0;
    for i in 0..=(ticks.width().max(1.0) as usize / 4 + 2).min(4096) {
        let ms = start.saturating_add(i as u64).saturating_mul(step);
        let seconds = ms as f64 / 1000.0;
        if seconds > last {
            break;
        }
        let x = axis.x_of(map.beat_at(seconds)).round();
        if x < edge {
            continue;
        }
        let text = clock(seconds, step < 1000);
        let width = widgets::text_width(ui, &text, font.clone());
        grid.vline(x + 0.5, egui::Rangef::new(strip.top(), strip.top() + 6.0), theme::hairline(ink));
        if x + width + 5.0 <= ticks.right() {
            grid.text(Pos2::new(x + 4.0, strip.center().y), Align2::LEFT_CENTER, text, font.clone(), ink);
        }
        edge = x + width + 14.0;
    }
    let beat = if timeline.running { timeline.beat } else { timeline.start_beat };
    let x = axis.x_of(beat);
    if ticks.x_range().contains(x) {
        grid.vline(x, ticks.y_range(), theme::hairline(accent));
    }
    let hover = widgets::pointer_over(ui, ticks);
    let at = hover.map_or(beat, |p| axis.beat_at(p.x));
    let now = clock(map.time_at(at.max(0.0)), true);
    let total = clock(map.time_at(timeline.end), true);
    let both = format!("{now} / {total}");
    let text = if widgets::text_width(ui, &both, font.clone()) + 12.0 <= label.width() { &both } else { &now };
    widgets::text_in(
        &painter,
        label.shrink2(Vec2::new(5.0, 0.0)),
        Align2::CENTER_CENTER,
        text,
        font,
        if hover.is_some() { accent } else { bright },
    );
    let response = ui.interact(strip, Id::unique("elapsed-time"), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "Elapsed time"));
    response.on_hover_text(format!("Position {now}   /   Length {total}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_carries_rounding_through_the_hour() {
        assert_eq!(clock(0.005, true), "0:00.005");
        assert_eq!(clock(59.9999, true), "1:00.000");
        assert_eq!(clock(3600.05, true), "1:00:00.050");
        assert_eq!(clock(7265.0, false), "2:01:05");
        assert_eq!(step_ms(0.037), 50);
        assert_eq!(step_ms(9.5), 10000);
    }
    #[test]
    fn seconds_track_the_tempo_map() {
        use suhina_engine::model::{TempoMap, TempoPoint};
        let map = TempoMap::new(120.0, &[TempoPoint { beat: 4.0, bpm: 60.0, ramp: false }], 1.0);
        assert_eq!(clock(map.time_at(8.0), true), "0:06.000");
        assert_eq!(map.beat_at(5.0), 7.0);
    }
}
