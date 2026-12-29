// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Project identities, not positions, identify cells. Folding and filtering only affect
//! what the user sees, while column presets always include hidden mixer strips.

use super::*;
use crate::interaction::{color_picker::color32, grid::track_color};
use crate::kit::table::{Cell, Grid};
use suhina_engine::model::ChannelRole;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Source {
    Main,
    Track(TrackId),
    Mix(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Mix {
    name: String,
    tracks: BTreeSet<TrackId>,
    routed: bool,
}

impl Source {
    pub fn restore(v: &Value, mixes: &mut Vec<Mix>) -> Result<Self, String> {
        let id = |t: &Value| t.as_u64().and_then(|n| u32::try_from(n).ok()).map(TrackId).ok_or("Invalid preset track.");
        if v == "main" {
            return Ok(Self::Main);
        }
        if !v.is_object() {
            return Ok(Self::Track(id(v)?));
        }
        let mix = Mix {
            name: v["name"].as_str().ok_or("Invalid mix name.")?.into(),
            tracks: v["tracks"].as_array().ok_or("Missing mix members.")?.iter().map(id).collect::<Result<_, _>>()?,
            routed: v["routed"] == true,
        };
        if let Some(i) = mixes.iter().position(|m| m == &mix) {
            return Ok(Self::Mix(i));
        }
        let i = mixes.len();
        mixes.push(mix);
        Ok(Self::Mix(i))
    }

    pub fn params(self, mixes: &[Mix]) -> Option<Value> {
        match self {
            Self::Main => Some(json!("main")),
            Self::Track(id) => Some(json!(id.0)),
            Self::Mix(index) => mixes.get(index).map(|mix| {
                let tracks = mix.tracks.iter().map(|t| t.0).collect::<Vec<_>>();
                json!({"name":mix.name,"tracks":tracks,"routed":mix.routed})
            }),
        }
    }
}

#[derive(Clone, Debug)]
struct Row {
    key: Source,
    name: String,
    kind: &'static str,
    output: String,
    color: Option<egui::Color32>,
    ancestors: Vec<TrackId>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Sources {
    rows: Vec<Row>,
    pub mixes: Vec<Mix>,
    folded: BTreeSet<TrackId>,
    selected: BTreeSet<TrackId>,
    filter: &'static str,
    search: String,
    /// Row and column in the filtered grid. Moving past the viewport scrolls into view.
    cursor: Option<(usize, usize)>,
    reveal: bool,
    edit: Option<usize>,
}

fn toggle<T: Ord>(set: &mut BTreeSet<T>, key: T) {
    if !set.remove(&key) {
        set.insert(key);
    }
}

impl Sources {
    pub fn capture(&mut self, project: &Project, selection: &[TrackId]) {
        self.selected = selection.iter().copied().collect();
        self.rows = vec![Row {
            key: Source::Main,
            name: "Main".into(),
            kind: "Mix",
            output: "Speakers".into(),
            color: None,
            ancestors: vec![],
        }];
        for (i, t) in project.tracks.iter().enumerate() {
            let Some(ch) = project.channel_of_track(t.id) else { continue };
            let kind = match ch.role {
                ChannelRole::Master => continue,
                ChannelRole::Regular => "Track",
                ChannelRole::Effect => "Return",
                ChannelRole::Submix if t.bus => "Bus",
                ChannelRole::Submix => "Group",
            };
            let output = ch
                .output
                .and_then(|out| project.tracks.iter().find(|t| t.channel == Some(out)))
                .map_or_else(|| "Main".to_string(), |t| project.shown_track_name(t.id));
            self.rows.push(Row {
                key: Source::Track(t.id),
                name: project.shown_track_name(t.id),
                kind,
                output,
                color: Some(color32(track_color(t, i))),
                ancestors: project.ancestors(t.id),
            });
        }
    }

    pub fn replace_mixes(&mut self, mixes: Vec<Mix>) {
        self.mixes = mixes;
        self.edit = None;
        self.search.clear();
        self.filter = "";
        self.folded.clear();
        self.cursor = None;
    }

    pub fn candidates(&self, kind: &str) -> Vec<(u32, String)> {
        self.rows
            .iter()
            .filter(|row| row.kind == kind)
            .filter_map(|row| {
                let Source::Track(id) = row.key else { return None };
                Some((id.0, format!("{} · #{} → {}", row.name, id.0, row.output)))
            })
            .collect()
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows = self.rows.clone();
        rows.extend(self.mixes.iter().enumerate().map(|(index, mix)| Row {
            key: Source::Mix(index),
            name: mix.name.clone(),
            kind: "Mix",
            output: if mix.routed { "Routed" } else { "Direct" }.into(),
            color: None,
            ancestors: vec![],
        }));
        rows
    }

    fn preset(&self, name: &str) -> BTreeSet<Source> {
        self.rows
            .iter()
            .filter(|row| match name {
                "Main only" => row.key == Source::Main,
                "All tracks" => row.kind == "Track",
                "All groups" => row.kind == "Group",
                "All buses" => row.kind == "Bus",
                "Mixer selection" => match row.key {
                    Source::Track(id) => self.selected.contains(&id),
                    Source::Main => self.selected.contains(&TrackId::MAIN),
                    _ => false,
                },
                "Returns" => row.kind == "Return",
                _ => false,
            })
            .map(|row| row.key)
            .collect()
    }

    pub fn compact(&self, ui: &mut Ui, source: &mut Source) {
        let current = self
            .rows
            .iter()
            .find(|r| r.key == *source)
            .cloned()
            .or_else(|| self.rows().into_iter().find(|r| r.key == *source));
        ui.horizontal(|ui| {
            controls::text(ui, "Source");
            let shown = current.as_ref().map_or("Unavailable", |r| r.name.as_str());
            let width = ui.available_width();
            if let Some(chosen) = combo(ui, "Source", shown, width, |ui| {
                self.rows()
                    .iter()
                    .find_map(|r| item(ui, &format!("{} · {}", r.name, r.kind), r.key == *source).then_some(r.key))
            }) {
                *source = chosen;
            }
        });
        if let Some(row) = current {
            if row.key == Source::Main {
                controls::note(ui, "Full mix with returns and Main effects.");
            } else {
                controls::note(ui, &format!("{} · Output to {}", row.kind, row.output));
            }
        }
    }

    pub fn matrix(&mut self, ui: &mut Ui, clock: &Clock, ranges: &mut Vec<Range>, active: &mut usize, inks: &Inks) {
        if let Some(index) = self.edit {
            self.editor(ui, index, ranges, inks);
            return;
        }
        let can_remove = ranges.len() > 1;
        let Some(range) = ranges.get_mut(*active) else {
            return;
        };
        let mut remove = false;
        ui.horizontal_wrapped(|ui| {
            controls::text(ui, "Range name");
            let width = (ui.available_size_before_wrap().x - 118.0).clamp(85.0, 320.0);
            field(ui, "Range name", &mut range.name, width);
            remove = controls::button_if(ui, "Remove range", can_remove).clicked();
        });
        if remove {
            ranges.remove(*active);
            *active = active.saturating_sub(1);
            return;
        }
        controls::separator(ui);
        ui.horizontal_wrapped(|ui| {
            controls::text(ui, "Sources × ranges");
            if let Some(preset) = combo(ui, "Fill column", "Fill column…", 130.0, |ui| {
                ["Main only", "All tracks", "All groups", "All buses", "Mixer selection", "Returns", "Clear column"]
                    .into_iter()
                    .find(|name| item(ui, name, false))
            }) && let Some(column) = ranges.get_mut(*active)
            {
                column.cells = self.preset(preset);
            }
            if controls::button_if(ui, "Add range", ranges.len() < 1024).clicked()
                && let Some(mut column) = ranges.get(*active).cloned()
            {
                column.name = format!("Range {}", ranges.len() + 1);
                *active = ranges.len();
                ranges.push(column);
                self.cursor = Some((0, *active));
                self.reveal = true;
            }
            if controls::button(ui, "Add mix").clicked() {
                let id = self.mixes.len();
                let tracks = self
                    .preset("Mixer selection")
                    .into_iter()
                    .filter_map(|s| match s {
                        Source::Track(id) => Some(id),
                        _ => None,
                    })
                    .collect();
                self.mixes.push(Mix { name: format!("Mix {}", id + 1), tracks, routed: false });
                self.edit = Some(id);
                if let Some(range) = ranges.get_mut(*active) {
                    range.cells.insert(Source::Mix(id));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            controls::note(ui, "Search");
            let width = (ui.available_width() - 205.0).max(80.0);
            field(ui, "Search sources", &mut self.search, width);
            let shown = if self.filter.is_empty() { "All sources" } else { self.filter };
            if let Some(chosen) = combo(ui, "Source filter", shown, 106.0, |ui| {
                ["All sources", "Track", "Group", "Bus", "Return", "Mix", "Checked"]
                    .into_iter()
                    .find(|s| item(ui, s, *s == shown))
            }) {
                self.filter = chosen;
            }
            if !self.folded.is_empty() && controls::button(ui, "Expand all").clicked() {
                self.folded.clear();
            }
        });
        let needle = self.search.trim().to_lowercase();
        let rows = self
            .rows()
            .into_iter()
            .filter(|row| {
                let visible = match self.filter {
                    "" | "All sources" => true,
                    "Checked" => ranges.get(*active).is_some_and(|r| r.cells.contains(&row.key)),
                    kind => kind == row.kind,
                };
                visible
                    && if needle.is_empty() {
                        !row.ancestors.iter().any(|a| self.folded.contains(a))
                    } else {
                        row.name.to_lowercase().contains(&needle) || row.output.to_lowercase().contains(&needle)
                    }
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            controls::note(ui, "No sources match the filter.");
            return;
        }
        let (area, _) = ui
            .allocate_exact_size(vec2(ui.available_width(), ui.available_height().clamp(125.0, 460.0)), Sense::hover());
        let frozen = (area.width() * 0.48).clamp(185.0, 345.0);
        let width = ((area.width() - frozen - 10.0) / ranges.len().max(1) as f32).clamp(88.0, 148.0);
        let grid = Grid {
            id: Id::unique("export-grid"),
            area,
            frozen,
            header: 40.0,
            cell: vec2(width, 24.0),
            rows: rows.len(),
            columns: ranges.len(),
        };
        self.keyboard(ui, &rows, ranges, active);
        let reveal = self.cursor.filter(|_| std::mem::take(&mut self.reveal));
        let mut move_focus = None;
        grid.show(ui, reveal, |ui, rect, cell| {
            let painter = ui.painter();
            let small = theme::ui_font(theme::TEXT_SMALL);
            painter.hline(rect.x_range(), rect.bottom() - 0.5, theme::hairline(inks.line));
            match cell {
                Cell::Corner => {
                    let (name, kind, out) = columns(rect);
                    for (rect, text) in [(name, "Source"), (kind, "Type"), (out, "Output")] {
                        widgets::text_in(painter, rect, Align2::LEFT_CENTER, text, small.clone(), inks.secondary);
                    }
                }
                Cell::Body(r, c) => {
                    let (Some(row), Some(range)) = (rows.get(r), ranges.get_mut(c)) else {
                        return;
                    };
                    let checked = range.cells.contains(&row.key);
                    if checked || c == *active {
                        painter.rect_filled(
                            rect.shrink(0.5),
                            0.0,
                            inks.accent.gamma_multiply(if checked { 0.20 } else { 0.055 }),
                        );
                    }
                    let label = format!("Export {} in {}", row.name, range.name);
                    let id = Id::unique(("export-cell", r, c));
                    let response = widgets::check_cell(ui, painter, rect, id, &label, checked);
                    if reveal == Some((r, c)) {
                        response.request_focus();
                    }
                    if response.has_focus() {
                        ui.memory_mut(|m| {
                            m.set_focus_lock_filter(
                                id,
                                egui::EventFilter {
                                    horizontal_arrows: true,
                                    vertical_arrows: true,
                                    ..Default::default()
                                },
                            )
                        });
                        self.cursor = Some((r, c));
                    }
                    if response.clicked() {
                        toggle(&mut range.cells, row.key);
                        move_focus = Some((r, c));
                    }
                    if response.has_focus() {
                        painter.rect_stroke(
                            rect.shrink(1.0),
                            0.0,
                            theme::hairline(inks.accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                Cell::Column(c) => {
                    let Some(range) = ranges.get_mut(c) else {
                        return;
                    };
                    if c == *active {
                        painter.rect_filled(rect, 0.0, inks.picked);
                        painter.hline(rect.x_range(), rect.top() + 1.0, egui::Stroke::new(2.0, inks.accent));
                    }
                    let toggle_area = Rect::from_min_size(rect.min, vec2(17.0, rect.height()));
                    let all = rows.iter().all(|row| range.cells.contains(&row.key));
                    if widgets::check_box_named(
                        ui,
                        painter,
                        toggle_area,
                        grid.id.with(("col", c)),
                        ("", &format!("Toggle visible sources for {}", range.name)),
                        all,
                    )
                    .clicked()
                    {
                        for row in &rows {
                            if all {
                                range.cells.remove(&row.key);
                            } else {
                                range.cells.insert(row.key);
                            }
                        }
                    }
                    let text = Rect::from_min_max(pos2(toggle_area.right(), rect.top()), rect.max);
                    let response = widgets::button_area(
                        ui,
                        text,
                        grid.id.with(("range", c)),
                        format!("Edit range {}", range.name),
                    );
                    if response.clicked() {
                        *active = c;
                    }
                    widgets::text_in(painter, text.shrink(3.0), Align2::CENTER_TOP, &range.name, small, inks.primary);
                    widgets::text_in(
                        painter,
                        text.shrink(3.0),
                        Align2::CENTER_BOTTOM,
                        &duration(range.seconds(clock, 0.0)),
                        theme::ui_font(theme::TEXT_TINY),
                        inks.secondary,
                    );
                }
                Cell::Row(r) => {
                    let Some(row) = rows.get(r) else {
                        return;
                    };
                    let (mut name, kind, out) = columns(rect);
                    let whole = ranges.iter().all(|range| range.cells.contains(&row.key));
                    let check = Rect::from_min_size(rect.min, vec2(16.0, rect.height()));
                    if widgets::check_box_named(
                        ui,
                        painter,
                        check,
                        grid.id.with(("row", r)),
                        ("", &format!("Toggle all ranges for {}", row.name)),
                        whole,
                    )
                    .clicked()
                    {
                        for range in &mut *ranges {
                            if whole {
                                range.cells.remove(&row.key);
                            } else {
                                range.cells.insert(row.key);
                            }
                        }
                    }
                    name.min.x += 16.0 + (row.ancestors.len() as f32 * 10.0).min(name.width() * 0.35);
                    if row.kind == "Group"
                        && let Source::Track(id) = row.key
                    {
                        let fold = Rect::from_min_size(name.min, vec2(14.0, name.height()));
                        widgets::chevron(painter, fold.center(), !self.folded.contains(&id), inks.secondary);
                        if widgets::button_area(ui, fold, grid.id.with(("fold", r)), format!("Fold group {}", row.name))
                            .clicked()
                        {
                            toggle(&mut self.folded, id);
                        }
                        name.min.x += 15.0;
                    }
                    painter.rect_filled(
                        Rect::from_center_size(pos2(name.left() + 3.0, name.center().y), vec2(6.0, 12.0)),
                        0.0,
                        row.color.unwrap_or(inks.primary),
                    );
                    name.min.x += 10.0;
                    let response = widgets::button_area(
                        ui,
                        name,
                        grid.id.with(("source", r)),
                        format!("Select source {}", row.name),
                    );
                    if response.hovered() {
                        painter.rect_filled(name, 0.0, inks.hovered);
                    }
                    if response.clicked() {
                        move_focus = Some((r, *active));
                        self.reveal = true;
                    }
                    if let Source::Mix(index) = row.key {
                        if widgets::button_with_id(
                            ui,
                            painter,
                            kind,
                            grid.id.with(("edit", r)),
                            "Edit",
                            &format!("Edit mix {}", row.name),
                            false,
                        )
                        .clicked()
                        {
                            self.edit = Some(index);
                        }
                    } else {
                        widgets::text_in(painter, kind, Align2::LEFT_CENTER, row.kind, small.clone(), inks.secondary);
                    }
                    table::cell(
                        ui,
                        painter,
                        name,
                        grid.id.with(("name", r)),
                        &row.name,
                        small.clone(),
                        inks.primary,
                        None,
                    );
                    table::cell(ui, painter, out, grid.id.with(("out", r)), &row.output, small, inks.secondary, None);
                }
            }
        });
        if let Some((r, c)) = move_focus {
            self.cursor = Some((r, c));
            *active = c;
            ui.ctx().memory_mut(|m| m.request_focus(Id::unique(("export-cell", r, c))));
        }
    }

    fn keyboard(&mut self, ui: &Ui, rows: &[Row], ranges: &[Range], active: &mut usize) {
        let Some((r, c)) = self.cursor else {
            return;
        };
        if !ui.memory(|m| m.has_focus(Id::unique(("export-cell", r, c)))) {
            return;
        }
        let (mut y, mut x) = (r, c);
        ui.input_mut(|i| {
            for (key, dy, dx) in
                [(Key::ArrowUp, -1, 0), (Key::ArrowDown, 1, 0), (Key::ArrowLeft, 0, -1), (Key::ArrowRight, 0, 1)]
            {
                if i.consume_key(egui::Modifiers::NONE, key) {
                    y = y.saturating_add_signed(dy);
                    x = x.saturating_add_signed(dx);
                }
            }
        });
        y = y.min(rows.len().saturating_sub(1));
        x = x.min(ranges.len().saturating_sub(1));
        if (y, x) != (r, c) {
            self.cursor = Some((y, x));
            self.reveal = true;
            *active = x;
        }
    }

    fn editor(&mut self, ui: &mut Ui, index: usize, ranges: &mut [Range], inks: &Inks) {
        let Some(mix) = self.mixes.get_mut(index) else {
            self.edit = None;
            return;
        };
        controls::heading(ui, "Edit mix");
        ui.horizontal(|ui| {
            controls::text(ui, "Name");
            field(ui, "Mix name", &mut mix.name, 185.0);
        });
        if let Some(routed) =
            controls::options(ui, "Mix routing", &[("Direct outputs", false), ("Through routing", true)], mix.routed)
        {
            mix.routed = routed;
        }
        controls::note(
            ui,
            if mix.routed {
                "Process shared buses once. Keep sidechain keys inaudible."
            } else {
                "Sum each output after its effects, volume and pan."
            },
        );
        ui.horizontal_wrapped(|ui| {
            if controls::button(ui, "Done").clicked() {
                self.edit = None;
            }
            if controls::danger_button(ui, "Remove mix").clicked() {
                self.edit = None;
                self.mixes.remove(index);
                for range in ranges {
                    range.cells = range
                        .cells
                        .iter()
                        .filter_map(|s| match *s {
                            Source::Mix(n) if n == index => None,
                            Source::Mix(n) if n > index => Some(Source::Mix(n - 1)),
                            key => Some(key),
                        })
                        .collect();
                }
            }
        });
        let Some(mix) = self.mixes.get_mut(index).filter(|_| self.edit.is_some()) else {
            return;
        };
        if mix.tracks.is_empty() {
            controls::words(ui, "Choose at least one source.", inks.warning);
        }
        egui::ScrollArea::vertical().id_salt("mix-sources").max_height(280.0).show_rows(
            ui,
            theme::ROW,
            self.rows.len(),
            |ui, visible| {
                for row in self.rows.get(visible).unwrap_or_default() {
                    if let Source::Track(track) = row.key {
                        ui.push_id(track.0, |ui| {
                            if controls::check_box(
                                ui,
                                &format!("{}  ·  {} → {}", row.name, row.kind, row.output),
                                mix.tracks.contains(&track),
                            )
                            .clicked()
                            {
                                toggle(&mut mix.tracks, track);
                            }
                        });
                    }
                }
            },
        );
    }
}
fn columns(rect: Rect) -> (Rect, Rect, Rect) {
    let a = rect.right() - (rect.width() * 0.46).clamp(85.0, 152.0);
    let b = a + 47.0;
    let cell = |l, r| Rect::from_min_max(pos2(l + 2.0, rect.top()), pos2(r - 2.0, rect.bottom()));
    (cell(rect.left(), a), cell(a, b), cell(b, rect.right()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use suhina_engine::model::{Channel, ChannelId, Track};

    #[test]
    fn presets_keep_nesting_separate_from_routing_and_ignore_folding() {
        let mut p = Project::default();
        for (i, (name, role)) in [
            ("Drums", ChannelRole::Submix),
            ("Bass", ChannelRole::Regular),
            ("Rhythm", ChannelRole::Submix),
            ("Delay", ChannelRole::Effect),
        ]
        .into_iter()
        .enumerate()
        {
            let id = i as u32 + 1;
            let mut t = Track::new(TrackId(id), name);
            t.channel = Some(ChannelId(id));
            t.bus = name == "Rhythm";
            let mut ch = Channel::new(ChannelId(id), name);
            ch.role = role;
            if name == "Bass" {
                t.parent = Some(TrackId(1));
                ch.output = Some(ChannelId(3));
            }
            p.tracks.push(t);
            p.channels.push(ch);
        }
        let mut sources = Sources::default();
        sources.capture(&p, &[TrackId(2), TrackId(3)]);
        sources.folded.insert(TrackId(1));
        assert_eq!(sources.rows[2].ancestors, [TrackId(1)]);
        assert_eq!(sources.rows[2].output, "Rhythm");
        for (preset, id) in [("All groups", 1), ("All tracks", 2), ("All buses", 3), ("Returns", 4)] {
            assert_eq!(sources.preset(preset), BTreeSet::from([Source::Track(TrackId(id))]));
        }
        assert_eq!(sources.preset("Mixer selection").len(), 2);
        let mix = Mix { name: "Backing".into(), tracks: BTreeSet::from([TrackId(2), TrackId(4)]), routed: true };
        assert_eq!(Source::Mix(0).params(&[mix]), Some(json!({"name":"Backing","tracks":[2,4],"routed":true})));
    }
}
