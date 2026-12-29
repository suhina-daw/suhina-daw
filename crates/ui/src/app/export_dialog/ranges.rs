// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Local range edits. A unit change is a display operation. Never parse a displayed,
//! possibly rounded time back into the export unless the user actually edited it.

use super::*;
use crate::interaction::{color_picker::color32, grid::track_color};
use suhina_engine::model::{Meter, TempoMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unit {
    Bars,
    Time,
    Frames,
}

#[derive(Debug, Clone)]
pub(super) struct Clock {
    pub tempo: TempoMap,
    meter: Meter,
    pub rate: u32,
    pub whole: f64,
    pub selection: Option<[f64; 2]>,
    looped: Option<[f64; 2]>,
}

impl Clock {
    pub fn new(project: &Project, rate: u32, selection: Option<[f64; 2]>) -> Self {
        let whole = project
            .arrangement
            .lanes
            .iter()
            .flat_map(|lane| &lane.clips)
            .filter(|clip| clip.enabled)
            .map(|clip| clip.start + clip.length)
            .fold(0.0, f64::max);
        Self {
            tempo: project.transport.tempo_map(1.0),
            meter: project.transport.meter(),
            rate: if (8000..=384000).contains(&rate) { rate } else { 48000 },
            whole,
            selection: selection.filter(|[a, b]| *a >= 0.0 && b > a && b.is_finite()),
            looped: project.transport.loop_range.filter(|r| r.is_valid_region()).map(|r| [r.start, r.end]),
        }
    }
    fn at(&self, beat: f64, unit: Unit) -> String {
        match unit {
            Unit::Frames => self.frame(beat).to_string(),
            Unit::Time => {
                let micros = (self.tempo.time_at(beat) * 1e6).round() as u64;
                format!("{}:{:02}.{:06}", micros / 60_000_000, micros / 1_000_000 % 60, micros % 1_000_000)
            }
            Unit::Bars => {
                let p = self.meter.position(beat);
                let in_bar = (beat - p.bar_start) * f64::from(p.time_signature.denominator) / 4.0;
                let tick = (in_bar.fract() * 4.0).floor() as u32 + 1;
                format!("{}.{}.{}", p.bar.saturating_add(1), (in_bar as u32).saturating_add(1), tick)
            }
        }
    }
    fn frame(&self, beat: f64) -> u64 {
        (self.tempo.time_at(beat) * f64::from(self.rate)).round() as u64
    }
    fn parse(&self, text: &str, unit: Unit) -> Option<f64> {
        let text = text.trim();
        let beat = match unit {
            Unit::Frames => self.tempo.beat_at(text.parse::<u64>().ok()? as f64 / f64::from(self.rate)),
            Unit::Time => {
                let seconds = if let Some((minutes, seconds)) = text.split_once(':') {
                    let seconds = seconds.parse::<f64>().ok()?;
                    if !(0.0..60.0).contains(&seconds) {
                        return None;
                    }
                    f64::from(minutes.parse::<u32>().ok()?) * 60.0 + seconds
                } else {
                    text.parse::<f64>().ok()?
                };
                if seconds < 0.0 || !seconds.is_finite() {
                    return None;
                }
                self.tempo.beat_at(seconds)
            }
            Unit::Bars => {
                let mut fields = text.split('.');
                let bar = fields.next()?.parse::<u32>().ok()?.checked_sub(1)?;
                let position = fields.next().unwrap_or("1").parse::<u32>().ok()?.checked_sub(1)?;
                let tick = fields.next().unwrap_or("1").parse::<u32>().ok()?.checked_sub(1)?;
                if fields.next().is_some() || tick > 3 {
                    return None;
                }
                let start = self.meter.bar_start(bar);
                let signature = self.meter.position(start).time_signature;
                if position >= u32::from(signature.numerator) {
                    return None;
                }
                start + (f64::from(position) * 4.0 + f64::from(tick)) / f64::from(signature.denominator)
            }
        };
        (beat.is_finite() && (0.0..=suhina_engine::MAX_START_BEAT).contains(&beat)).then_some(beat)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Whole,
    Selection,
    Loop,
    Custom,
}

#[derive(Debug, Clone)]
pub(super) struct Range {
    pub name: String,
    pub cells: BTreeSet<Source>,
    bounds: [f64; 2],
    origin: Origin,
    frames: bool,
    draft: [Option<String>; 2],
}

impl Range {
    pub fn first(clock: &Clock) -> Self {
        let mut r = Self {
            name: "Whole".into(),
            cells: BTreeSet::from([Source::Main]),
            bounds: [0.0, clock.whole],
            origin: Origin::Whole,
            frames: false,
            draft: [None, None],
        };
        if let Some(span) = clock.selection {
            r.set(Origin::Selection, span);
            r.name = "Selection".into();
        }
        r
    }
    /// A remembered whole-song column follows edits made while the window
    /// was closed. User-defined regions stay at their chosen positions.
    pub fn refresh_whole(&mut self, clock: &Clock) {
        if self.origin == Origin::Whole {
            self.set(Origin::Whole, [0.0, clock.whole]);
        }
    }

    pub fn whole(&self) -> bool {
        self.origin == Origin::Whole
    }

    pub fn restore(clock: &Clock, r: &Value, follow: bool, cells: BTreeSet<Source>) -> Result<Self, String> {
        let mut range = Self::first(clock);
        if !follow {
            if let (Some(a), Some(b)) = (r["start"].as_f64(), r["end"].as_f64()) {
                let frame_rate = r["frameRate"].as_u64();
                let bounds = if let Some(hz) = frame_rate {
                    if hz == 0 {
                        return Err("Invalid frame rate.".into());
                    }
                    [a, b].map(|n| clock.tempo.beat_at(n / hz as f64))
                } else {
                    [a, b]
                };
                range.set(Origin::Custom, bounds);
                range.frames = frame_rate == Some(u64::from(clock.rate));
            } else {
                range.set(Origin::Whole, [0.0, clock.whole]);
            }
        }
        let name = r["name"].as_str().ok_or("Missing range name.")?;
        if !follow || !matches!(name, "Selection" | "Whole" | "Custom" | "Loop") {
            range.name = name.into();
        }
        range.cells = cells;
        Ok(range)
    }

    fn mark_custom(&mut self) {
        if matches!(self.name.as_str(), "Whole" | "Selection" | "Loop") {
            self.name = "Custom".into();
        }
        self.origin = Origin::Custom;
    }
    fn set(&mut self, origin: Origin, bounds: [f64; 2]) {
        if origin == Origin::Custom {
            self.mark_custom();
        }
        self.origin = origin;
        self.bounds = bounds;
        self.frames = false;
        self.draft = [None, None];
    }
    pub fn seconds(&self, clock: &Clock, extra: f64) -> f64 {
        clock.tempo.time_at(self.bounds[1] + extra) - clock.tempo.time_at(self.bounds[0])
    }
    pub fn valid(&self, clock: &Clock, unit: Unit) -> bool {
        self.draft.iter().flatten().all(|s| clock.parse(s, unit).is_some()) && self.bounds[1] > self.bounds[0]
    }
    pub fn params(&self, clock: &Clock, sources: Vec<Value>) -> Value {
        let mut v = json!({"name":self.name,"sources":sources});
        if self.frames {
            v["frameRate"] = json!(clock.rate);
            v["start"] = json!(clock.frame(self.bounds[0]));
            v["end"] = json!(clock.frame(self.bounds[1]));
        } else {
            // Hard cut means the displayed end, even when the last note
            // releases before the clip ends or a device rings beyond it.
            v["start"] = json!(self.bounds[0]);
            v["end"] = json!(self.bounds[1]);
        }
        v
    }

    pub fn editor(&mut self, ui: &mut Ui, p: &Project, clock: &Clock, unit: &mut Unit, inks: &Inks) {
        ui.horizontal(|ui| {
            controls::text(ui, "Export range");
            for (name, kind, span) in [
                ("Whole", Origin::Whole, Some([0.0, clock.whole])),
                ("Selection", Origin::Selection, clock.selection),
                ("Loop", Origin::Loop, clock.looped),
                ("Custom", Origin::Custom, Some(self.bounds)),
            ] {
                let r = ui
                    .add_enabled_ui(span.is_some(), |ui| {
                        controls::choice_word(ui, name, &format!("Export range {name}"), self.origin == kind)
                    })
                    .inner;
                if let Some(bounds) = span {
                    if r.clicked() {
                        if matches!(self.name.as_str(), "Whole" | "Selection" | "Loop" | "Custom") {
                            self.name = name.into();
                        }
                        self.set(kind, bounds);
                    }
                } else {
                    r.on_disabled_hover_text(format!("No arrangement {}", name.to_lowercase()));
                }
            }
        });
        self.overview(ui, p, clock, inks);
        ui.horizontal(|ui| {
            let width = ((ui.available_width() - 145.0) / 2.0).clamp(72.0, 120.0);
            for (i, key) in ["Start", "End"].into_iter().enumerate() {
                controls::text(ui, key);
                let mut text = self.draft[i].clone().unwrap_or_else(|| clock.at(self.bounds[i], *unit));
                let r = field(ui, &format!("Export {key}"), &mut text, width);
                if r.changed() {
                    self.draft[i] = Some(text.clone());
                    self.mark_custom();
                    self.frames = *unit == Unit::Frames;
                    if let Some(value) = clock.parse(&text, *unit) {
                        self.bounds[i] = value;
                    }
                }
                if r.lost_focus() && clock.parse(&text, *unit).is_some() {
                    self.draft[i] = None;
                }
                r.on_hover_text(if i == 1 {
                    "Exclusive end. Audio stops before this position."
                } else {
                    "First position included in the export."
                });
            }
            let choices = [("Bars", Unit::Bars), ("Time", Unit::Time), ("Frames", Unit::Frames)];
            let shown = choices.iter().find(|(_, u)| *u == *unit).map_or("Bars", |v| v.0);
            if let Some(chosen) = combo(ui, "Range units", shown, 77.0, |ui| {
                choices.into_iter().find_map(|(name, u)| item(ui, name, *unit == u).then_some(u))
            }) {
                *unit = chosen;
                self.draft = [None, None];
            }
        });
        let length = self.seconds(clock, 0.0).max(0.0);
        let frames = clock.frame(self.bounds[1]).saturating_sub(clock.frame(self.bounds[0]));
        let noun = if frames == 1 { "frame" } else { "frames" };
        controls::note(ui, &format!("{}  ·  {frames} {noun} at {} Hz  ·  end excluded", duration(length), clock.rate));
        if !self.valid(clock, *unit) {
            controls::words(ui, "Enter a valid start and a later end.", inks.error);
        }
    }

    fn overview(&mut self, ui: &mut Ui, p: &Project, clock: &Clock, inks: &Inks) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 92.0), Sense::click_and_drag());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, ui.is_enabled(), "Export range overview"));
        let extent = clock.whole.max(self.bounds[1]).max(clock.meter.start_bar_beats());
        let x = |beat: f64| rect.left() + (beat / extent) as f32 * rect.width();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, inks.window);
        let count = clock.meter.position(extent).bar.saturating_add(1);
        let stride = count.div_ceil((rect.width() / 48.0).max(1.0) as u32).max(1);
        for bar in (0..count).step_by(stride as usize) {
            let at = x(clock.meter.bar_start(bar));
            painter.vline(at, rect.y_range(), theme::hairline(inks.line));
            let label = Rect::from_min_size(pos2(at + 3.0, rect.top()), vec2(38.0, 16.0));
            widgets::text_in(
                &painter,
                label,
                Align2::LEFT_CENTER,
                &(bar + 1).to_string(),
                theme::ui_font(theme::TEXT_TINY),
                inks.secondary,
            );
        }
        let lanes = &p.arrangement.lanes;
        let h = (rect.height() - 18.0) / lanes.len().clamp(1, 38) as f32;
        for (i, lane) in lanes.iter().take(38).enumerate() {
            let color = lane.track.and_then(|id| p.track(id)).map_or(inks.accent, |t| color32(track_color(t, i)));
            let y = rect.top() + 17.0 + i as f32 * h;
            for clip in lane.clips.iter().filter(|c| c.enabled).take(2048) {
                let r = Rect::from_min_max(pos2(x(clip.start), y), pos2(x(clip.start + clip.length), y + h - 1.0));
                painter.rect_filled(r, 0.0, clip.color.map_or(color, color32));
            }
        }
        let [a, b] = self.bounds.map(x);
        for (l, r) in [(rect.left(), a), (b, rect.right())] {
            painter.rect_filled(
                Rect::from_min_max(pos2(l, rect.top()), pos2(r, rect.bottom())),
                0.0,
                inks.window.gamma_multiply(0.65),
            );
        }
        for at in [a, b] {
            painter.vline(at, rect.y_range(), egui::Stroke::new(1.5, inks.accent));
            painter.rect_filled(Rect::from_center_size(pos2(at, rect.top() + 4.0), vec2(8.0, 8.0)), 0.0, inks.accent);
        }
        painter.hline(a.min(b)..=a.max(b), rect.top() + 1.0, egui::Stroke::new(2.0, inks.accent));
        if (response.dragged() || response.clicked())
            && let Some(ptr) = response.interact_pointer_pos()
        {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(ptr);
            // Near a handle, adjust that edge. A drag in the body draws a new
            // selection in either direction. Keep the gesture fixed across frames.
            let distances = [(start.x - a).abs(), (start.x - b).abs()];
            let near = usize::from(distances[0] > distances[1]);
            let gesture = if !response.clicked() && distances[near] > 7.0 { 2 } else { near };
            let key = response.id.with("edge");
            let (gesture, span) = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(key, || (gesture, extent)));
            let at = |x: f32| (f64::from((x - rect.left()) / rect.width()) * span).clamp(0.0, span);
            let beat = at(ptr.x);
            let anchor = at(start.x);
            let bounds = match gesture {
                0 => [beat, self.bounds[1]],
                1 => [self.bounds[0], beat],
                _ => [beat.min(anchor), beat.max(anchor)],
            };
            if bounds[1] > bounds[0] {
                self.set(Origin::Custom, bounds);
            }
        }
        if response.drag_stopped() || response.clicked() {
            ui.data_mut(|d| d.remove::<(usize, f64)>(response.id.with("edge")));
        }
        response
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text("Drag to select a range. Drag a handle to move one boundary.");
    }

    pub fn markers(&mut self, ui: &mut Ui, p: &Project) {
        let markers = &p.arrangement.markers;
        ui.add_enabled_ui(markers.len() > 1, |ui| {
            if let Some((name, bounds)) = combo(ui, "From markers", "From markers…", 120.0, |ui| {
                markers.iter().zip(markers.iter().skip(1)).filter(|(a, b)| b.beat > a.beat).find_map(|(a, b)| {
                    let name = if a.name.is_empty() { format!("Beat {}", a.beat) } else { a.name.clone() };
                    let label = format!("{name} → {}", b.name);
                    item(ui, &label, false).then_some((name, [a.beat, b.beat]))
                })
            }) {
                self.set(Origin::Custom, bounds);
                self.name = name;
            }
        })
        .response
        .on_disabled_hover_text("Add two arrangement markers to use their range.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use suhina_engine::model::{TempoPoint, TimeSignature, TimeSignatureChange};
    #[test]
    fn whole_sends_the_displayed_clip_end_and_follows_arrangement_edits() {
        let project = crate::demo::demo_project();
        let mut clock = Clock::new(&project, 48_000, None);
        let mut whole = Range::first(&clock);
        let mut custom = whole.clone();
        custom.set(Origin::Custom, [1.0, 4.0]);
        assert_eq!(whole.params(&clock, vec![])["end"], clock.whole);
        clock.whole += 8.0;
        whole.refresh_whole(&clock);
        custom.refresh_whole(&clock);
        assert_eq!(whole.params(&clock, vec![])["end"], clock.whole);
        assert_eq!(custom.bounds, [1.0, 4.0]);
    }

    #[test]
    fn one_frame_survives_unit_switches_through_a_ramp_and_meter_change() {
        let mut p = Project::default();
        p.transport.tempo_changes.push(TempoPoint { beat: 12.0, bpm: 188.0, ramp: true });
        p.transport
            .time_signature_changes
            .push(TimeSignatureChange { bar: 1, time_signature: TimeSignature { numerator: 6, denominator: 8 } });
        let clock = Clock::new(&p, 48_000, None);
        assert_eq!(clock.parse("2.4.1", Unit::Bars), Some(5.5));
        assert_eq!(clock.parse("2.7.1", Unit::Bars), None);
        assert_eq!(clock.at(7.0, Unit::Bars), "3.1.1");
        let mut range = Range::first(&clock);
        range.set(
            Origin::Custom,
            [clock.parse("100000", Unit::Frames).unwrap(), clock.parse("100001", Unit::Frames).unwrap()],
        );
        range.frames = true;
        assert_eq!(duration(range.seconds(&clock, 0.0)), "<1 ms");
        for unit in [Unit::Bars, Unit::Time, Unit::Frames] {
            let _displayed = range.bounds.map(|b| clock.at(b, unit));
            assert!(range.valid(&clock, unit));
            let out = range.params(&clock, vec![json!("main")]);
            assert_eq!(out["frameRate"], 48_000);
            assert_eq!(out["start"], 100000);
            assert_eq!(out["end"], 100001);
        }
        for bad in ["-1", "1:60", "NaN", "inf", "0:-1"] {
            assert!(clock.parse(bad, Unit::Time).is_none());
        }
    }
    #[test]
    fn the_time_selection_has_priority_over_the_loop_but_the_whole_song_is_the_fallback() {
        let mut p = crate::demo::demo_project();
        p.transport.loop_range = Some(suhina_engine::model::LoopRange { start: 8.0, end: 16.0 });
        let clock = Clock::new(&p, 44_100, Some([3.125, 7.625]));
        let first = Range::first(&clock);
        assert_eq!(first.bounds, [3.125, 7.625]);
        assert_eq!(first.origin, Origin::Selection);
        assert_eq!(clock.looped, Some([8.0, 16.0]));
        let none = Clock::new(&p, 44_100, None);
        assert_eq!(Range::first(&none).origin, Origin::Whole);
        let dynamic =
            Range::restore(&none, &json!({"name":"Selection"}), true, BTreeSet::from([Source::Main])).unwrap();
        assert_eq!(dynamic.name, "Whole");
        assert_eq!(
            Range::first(&none).params(&none, vec![json!("main")]),
            json!({"name":"Whole","sources":["main"],"start":0.0,"end":none.whole})
        );
    }
}
