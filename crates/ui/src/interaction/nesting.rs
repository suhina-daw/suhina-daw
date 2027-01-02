// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Groups inside groups in the track list, for the arrangement's track headers and the session
//! view's column headers alike: which tracks a folded group hides, the arrow that folds a
//! group, and what a track header let go among the others asks for (a move in the track
//! order and hierarchy with `track.moveTo`).

use std::collections::BTreeSet;

use egui::{Color32, Id, Painter, Rect, Shape, Stroke, Ui, Vec2};
use serde_json::json;
use suhina_engine::model::{Project, TrackId};

use crate::kit::widgets::{self, Action};

/// Where a track sits in the track list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub track: TrackId,
    /// The group it is inside.
    pub parent: Option<TrackId>,
    /// How many groups it is inside.
    pub depth: usize,
    /// Its place in the project's track order, as `track.move` counts it.
    pub position: usize,
    /// It holds tracks: a group, or a folder.
    pub group: bool,
    pub bus: bool,
    /// An FX track (a return).
    pub fx: bool,
    /// An FX track at the end of the list, at the view's edge.
    pub docked: bool,
}

/// The tracks inside a folded group, at any depth. `places` are the tracks in track order.
pub fn hidden(places: &[Place], folded: &BTreeSet<TrackId>) -> BTreeSet<TrackId> {
    if folded.is_empty() {
        return BTreeSet::new();
    }
    let inside_folded = |place: &Place| {
        let mut parent = place.parent;
        // Bounded, so a parent cycle cannot loop.
        for _ in 0..=places.len() {
            match parent {
                Some(group) if folded.contains(&group) => return true,
                Some(group) => parent = places.iter().find(|p| p.track == group).and_then(|p| p.parent),
                None => return false,
            }
        }
        false
    };
    places.iter().filter(|p| inside_folded(p)).map(|p| p.track).collect()
}

/// `track` and the tracks nested under it, as a range of indices into `places`.
fn block(places: &[Place], track: TrackId) -> Option<std::ops::Range<usize>> {
    let index = places.iter().position(|p| p.track == track)?;
    let depth = places.get(index)?.depth;
    let len = 1 + places.iter().skip(index + 1).take_while(|p| p.depth > depth).count();
    Some(index..index + len)
}

/// The selected roots captured when a header drag begins. A group's descendants travel with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackDrag {
    pub source: TrackId,
    pub tracks: Vec<TrackId>,
}

impl TrackDrag {
    pub fn new(places: &[Place], source: TrackId, selected: &[TrackId]) -> Self {
        let selected = if selected.contains(&source) { selected } else { std::slice::from_ref(&source) };
        let mut covered = 0;
        let mut tracks = Vec::new();
        for (index, place) in places.iter().enumerate() {
            if index >= covered && selected.contains(&place.track) {
                tracks.push(place.track);
                covered = block(places, place.track).map_or(index + 1, |range| range.end);
            }
        }
        Self { source, tracks }
    }
}

/// A container's middle half accepts children, independently of whether it is folded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Before,
    Inside,
    After,
}

impl Placement {
    pub fn at(fraction: f32, group: bool) -> Self {
        if group && (0.25..=0.75).contains(&fraction) {
            Self::Inside
        } else if fraction < 0.5 {
            Self::Before
        } else {
            Self::After
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::Inside => "inside",
            Self::After => "after",
        }
    }
}

/// One command for the whole selection. Moving subtrees cannot be their own targets. Any track
/// goes anywhere, but only FX tracks among those at the views' edge.
pub fn drop_action(places: &[Place], dragged: &[TrackId], target: TrackId, placement: Placement) -> Option<Action> {
    let target_index = places.iter().position(|p| p.track == target)?;
    if dragged.is_empty()
        || dragged.iter().any(|&track| block(places, track).is_none_or(|range| range.contains(&target_index)))
        || (placement == Placement::Inside && !places.get(target_index)?.group)
        || !fits(places, dragged, target_index, placement)
    {
        return None;
    }
    Some(Action::new(
        "track.moveTo",
        json!({
            "tracks": dragged.iter().map(|id| id.0).collect::<Vec<_>>(),
            "target": target.0,
            "placement": placement.name(),
        }),
    ))
}

/// Where tracks dropped past the last one go.
pub struct End {
    pub action: Action,
    /// The track they go after.
    pub after: TrackId,
    /// To the views' edge, where the FX tracks at the end stay.
    pub edge: bool,
}

/// What tracks dropped past the last one ask for: FX tracks go to the end, at the views' edge when `edge`,
/// and anything else after the last track that scrolls. `None` where that changes nothing.
pub fn end_drop(places: &[Place], dragged: &[TrackId], edge: bool) -> Option<End> {
    let fx = |t: &TrackId| places.iter().any(|p| p.track == *t && p.fx);
    let edge = edge && dragged.iter().all(fx);
    let mut tops = places.iter().filter(|p| p.parent.is_none());
    if let [track] = dragged
        && tops.clone().rfind(|p| edge || !p.docked).is_some_and(|p| p.track == *track && p.docked == edge)
    {
        return None;
    }
    let target = tops.rfind(|p| !dragged.contains(&p.track) && (edge || !p.docked))?;
    let action = Action::new(
        "track.moveTo",
        json!({
            "tracks": dragged.iter().map(|id| id.0).collect::<Vec<_>>(),
            "target": target.track.0,
            "placement": "after",
            "atEdge": edge,
        }),
    );
    Some(End { action, after: target.track, edge })
}

/// What a dragged track would land on: a group or folder over this span, or the place at a line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    Inside(egui::Rangef),
    Line(f32),
}

/// The right edge of `track` among columns at `spans`: for a group, that of the last one shown inside it.
pub fn column_end(places: &[Place], track: TrackId, spans: &[(TrackId, egui::Rangef)]) -> Option<f32> {
    let inside = places.get(block(places, track)?)?;
    spans.iter().filter(|(id, _)| inside.iter().any(|p| p.track == *id)).map(|(_, span)| span.max).reduce(f32::max)
}

/// Tracks `dragged` to `x` over columns that stand at `spans`, left to right: what the drop marks and
/// asks for. Between two columns (the gap before the buses and FX tracks) it is the nearer one's side.
pub fn column_drop(
    places: &[Place],
    dragged: &[TrackId],
    spans: &[(TrackId, egui::Rangef)],
    x: f32,
) -> Option<(Mark, Action)> {
    let (first, last) = (spans.first()?.1, spans.last()?.1);
    if x < first.min || x > last.max {
        return None;
    }
    let off = |span: &egui::Rangef| (span.min - x).max(x - span.max).max(0.0);
    let (track, span) = spans.iter().min_by(|a, b| off(&a.1).total_cmp(&off(&b.1)))?;
    let group = places.iter().any(|p| p.track == *track && p.group);
    let placement = Placement::at((x - span.min) / span.span().max(1.0), group);
    let action = drop_action(places, dragged, *track, placement)?;
    let mark = match placement {
        Placement::Inside => Mark::Inside(*span),
        Placement::Before => Mark::Line(span.min - 0.5),
        Placement::After => Mark::Line(column_end(places, *track, spans).unwrap_or(span.max) + 0.5),
    };
    Some((mark, action))
}

/// Draws where dragged columns would land, over `area`'s height.
pub fn paint_column_drop(painter: &Painter, area: Rect, mark: Mark) {
    let ink = |kind| crate::kit::element::DROP_TARGET.attribute("kind", kind).look().color();
    match mark {
        Mark::Inside(span) => {
            let target = Rect::from_x_y_ranges(span, area.y_range());
            painter.rect_stroke(target.shrink(1.0), 0.0, Stroke::new(2.0, ink("area")), egui::StrokeKind::Inside);
        }
        Mark::Line(x) => {
            painter.vline(x, area.y_range(), Stroke::new(2.0, ink("insert")));
        }
    }
}

/// Whether `dragged` may stand at `target`: see [`drop_action`].
fn fits(places: &[Place], dragged: &[TrackId], target: usize, placement: Placement) -> bool {
    let first = !target.checked_sub(1).and_then(|i| places.get(i)).is_some_and(|p| p.docked);
    let fx = |t: &TrackId| places.iter().any(|p| p.track == *t && p.fx);
    !places.get(target).is_some_and(|p| p.docked) || dragged.iter().all(fx) || (placement == Placement::Before && first)
}

/// The groups and folders `track` can move into from its menu: every one but the one it is in,
/// itself and those inside it.
pub fn move_targets(places: &[Place], track: TrackId) -> Vec<TrackId> {
    let own = block(places, track).unwrap_or(0..0);
    let parent = places.iter().find(|p| p.track == track).and_then(|p| p.parent);
    places
        .iter()
        .enumerate()
        .filter(|(i, p)| p.group && !own.contains(i) && Some(p.track) != parent)
        .map(|(_, p)| p.track)
        .collect()
}

/// Taking `track` out of its group, one level up: it lands right after the group it leaves.
/// `None` for a track in no group.
pub fn out_of_group(places: &[Place], track: TrackId) -> Option<Action> {
    let parent = places.iter().find(|p| p.track == track)?.parent?;
    let grandparent = places.iter().find(|p| p.track == parent)?.parent;
    let index = places.iter().filter(|p| p.parent == grandparent).position(|p| p.track == parent)? + 1;
    let group = grandparent.map_or_else(|| json!("none"), |g| json!(g.0));
    Some(Action::new("track.setGroup", json!({ "track": track.0, "group": group, "index": index })))
}

/// The arrow on a group's header: pointing right while the group is folded (its tracks
/// hidden), down while it is open. A click folds or unfolds it.
#[allow(clippy::too_many_arguments)]
pub fn fold_arrow(
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    id: Id,
    track: TrackId,
    name: &str,
    color: Color32,
    folded: &mut BTreeSet<TrackId>,
) {
    let is_folded = folded.contains(&track);
    let label = if is_folded { format!("Unfold {name}") } else { format!("Fold {name}") };
    let response = widgets::button_area(ui, rect, id, &label)
        .on_hover_text(format!("{label}. You can also double-click the track header."));
    let el = crate::kit::element::FOLD.response(&response).attr(crate::kit::element::Checked, is_folded).enter();
    disclosure_face(ui, painter, rect, &response, &el, color);
    if response.clicked() && !folded.remove(&track) {
        folded.insert(track);
    }
    let size = 3.5;
    let c = rect.center();
    let points = if is_folded {
        vec![c + Vec2::new(-size * 0.6, -size), c + Vec2::new(size * 0.9, 0.0), c + Vec2::new(-size * 0.6, size)]
    } else {
        vec![c + Vec2::new(-size, -size * 0.6), c + Vec2::new(size, -size * 0.6), c + Vec2::new(0.0, size * 0.9)]
    };
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// Reveal the button's complete hit area, keeping the small disclosure glyph stable.
pub(crate) fn disclosure_face(
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    response: &egui::Response,
    el: &crate::kit::element::Entered,
    ink: Color32,
) {
    let hover = widgets::hover(ui, response);
    if hover > 0.0 || response.has_focus() {
        let fill = ink.gamma_multiply(0.12 * if response.has_focus() { 1.0 } else { hover });
        widgets::track_button_face(painter, rect.shrink(0.5), el, response, fill);
    }
}

/// How many groups a track is nested in; a broken chain stops counting.
pub(crate) fn depth(project: &Project, mut parent: Option<TrackId>) -> usize {
    let mut depth = 0;
    while let Some(id) = parent {
        depth += 1;
        if depth > project.tracks.len() {
            break;
        }
        parent = project.track(id).and_then(|t| t.parent);
    }
    depth
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Band (group) holds Drums (group) holding Kick, and Bass; Pad is at the top level.
    fn places() -> Vec<Place> {
        let place = |track: u32, parent: Option<u32>, depth: usize, position: usize, group: bool| Place {
            track: TrackId(track),
            parent: parent.map(TrackId),
            depth,
            position,
            group,
            bus: false,
            fx: false,
            docked: false,
        };
        vec![
            place(1, None, 0, 0, true),     // Band
            place(2, Some(1), 1, 1, true),  // Drums
            place(3, Some(2), 2, 2, false), // Kick
            place(4, Some(1), 1, 3, false), // Bass
            place(5, None, 0, 4, false),    // Pad
        ]
    }

    fn ids(list: &[u32]) -> BTreeSet<TrackId> {
        list.iter().map(|&t| TrackId(t)).collect()
    }

    fn act(id: &'static str, params: serde_json::Value) -> Option<Action> {
        Some(Action::new(id, params))
    }

    #[test]
    fn a_folded_group_hides_everything_inside_it() {
        let places = places();
        assert_eq!(hidden(&places, &ids(&[])), ids(&[]));
        assert_eq!(hidden(&places, &ids(&[2])), ids(&[3]));
        assert_eq!(hidden(&places, &ids(&[1])), ids(&[2, 3, 4]));
        // A plain track that is "folded" hides nothing.
        assert_eq!(hidden(&places, &ids(&[5])), ids(&[]));
    }

    #[test]
    fn a_drag_captures_selected_roots_in_project_order() {
        let places = places();
        let drag = TrackDrag::new(&places, TrackId(3), &[TrackId(5), TrackId(3), TrackId(1)]);
        assert_eq!(drag.tracks, [TrackId(1), TrackId(5)]);
        assert_eq!(TrackDrag::new(&places, TrackId(4), &[TrackId(5)]).tracks, [TrackId(4)]);
    }

    #[test]
    fn drops_distinguish_inside_from_before_and_after_without_fold_state() {
        let places = places();
        for (fraction, placement) in [(0.1, Placement::Before), (0.5, Placement::Inside), (0.9, Placement::After)] {
            assert_eq!(Placement::at(fraction, true), placement);
            assert_eq!(
                drop_action(&places, &[TrackId(4), TrackId(5)], TrackId(2), placement),
                act("track.moveTo", json!({"tracks": [4, 5], "target": 2, "placement": placement.name()}))
            );
        }
        assert_eq!(Placement::at(0.4, false), Placement::Before);
        assert_eq!(Placement::at(0.6, false), Placement::After);
        assert_eq!(drop_action(&places, &[TrackId(1)], TrackId(3), Placement::Before), None);
        assert_eq!(drop_action(&places, &[TrackId(4)], TrackId(4), Placement::After), None);
        assert_eq!(drop_action(&places, &[TrackId(9)], TrackId(1), Placement::Inside), None);
        assert_eq!(drop_action(&places, &[TrackId(4)], TrackId(5), Placement::Inside), None);
    }

    #[test]
    fn buses_and_fx_tracks_go_anywhere_and_into_groups() {
        let mut places = places();
        let place = |track: u32, parent: Option<u32>| Place {
            track: TrackId(track),
            parent: parent.map(TrackId),
            depth: usize::from(parent.is_some()),
            position: track as usize - 1,
            group: false,
            bus: false,
            fx: false,
            docked: false,
        };
        places.push(Place { group: true, ..place(6, None) });
        places.push(place(7, Some(6)));
        places.push(Place { bus: true, ..place(8, None) });
        places.push(Place { fx: true, docked: true, ..place(9, None) });
        places.push(Place { fx: true, docked: true, ..place(10, None) });
        let allowed = |dragged: &[u32], target: u32, placement: Placement| {
            let dragged: Vec<TrackId> = dragged.iter().map(|&t| TrackId(t)).collect();
            drop_action(&places, &dragged, TrackId(target), placement).is_some()
        };
        use Placement::{After, Before, Inside};
        for free in [8, 9] {
            assert!(allowed(&[free], 1, Before) && allowed(&[free], 5, After), "among the tracks");
            assert!(allowed(&[free], 6, Inside) && allowed(&[free], 7, After), "into a group");
            assert_eq!(move_targets(&places, TrackId(free)), [TrackId(1), TrackId(2), TrackId(6)]);
        }
        assert!(allowed(&[5], 8, After) && allowed(&[5], 9, Before), "a track up to the edge");
        assert!(!allowed(&[5], 9, After) && !allowed(&[8], 10, Before), "and not among the FX tracks there");
        assert!(allowed(&[10], 9, Before), "which change places");
        assert!(!allowed(&[5], 8, Inside) && !allowed(&[5], 9, Inside));
        assert_eq!(Placement::at(0.5, false), After, "nothing is dropped into a bus");
    }

    #[test]
    fn the_menu_offers_other_groups_and_a_way_out() {
        let places = places();
        assert_eq!(move_targets(&places, TrackId(5)), [TrackId(1), TrackId(2)]);
        assert_eq!(move_targets(&places, TrackId(3)), [TrackId(1)]);
        assert_eq!(move_targets(&places, TrackId(1)), Vec::<TrackId>::new());
        // Kick out of Drums lands in Band, right after Drums.
        assert_eq!(
            out_of_group(&places, TrackId(3)),
            act("track.setGroup", json!({ "track": 3, "group": 1, "index": 1 }))
        );
        // Bass out of Band lands at the top level, right after Band.
        assert_eq!(
            out_of_group(&places, TrackId(4)),
            act("track.setGroup", json!({ "track": 4, "group": "none", "index": 1 }))
        );
        assert_eq!(out_of_group(&places, TrackId(5)), None);
    }

    /// Dropped after an open group, or past the last one, the line is after what the group holds.
    #[test]
    fn the_line_after_a_group_is_after_its_tracks() {
        let places = places();
        let spans: Vec<(TrackId, egui::Rangef)> =
            (1..=5).map(|t| (TrackId(t), egui::Rangef::new(t as f32 * 10.0, t as f32 * 10.0 + 9.0))).collect();
        let at = |dragged: u32, x: f32| column_drop(&places, &[TrackId(dragged)], &spans, x).map(|(mark, _)| mark);
        assert_eq!(at(5, 18.5), Some(Mark::Line(49.5)), "after Band and what is in it");
        assert_eq!(at(5, 28.5), Some(Mark::Line(39.5)), "after Drums");
        assert_eq!(at(5, 14.5), Some(Mark::Inside(egui::Rangef::new(10.0, 19.0))));
        assert_eq!(at(5, 11.0), Some(Mark::Line(9.5)));
        assert_eq!(at(1, 80.0), None, "past the last");
        let end = end_drop(&places, &[TrackId(3)], true).unwrap();
        assert_eq!((end.after, end.edge), (TrackId(5), false), "only FX tracks go to the edge");
        assert!(end_drop(&places, &[TrackId(5)], false).is_none(), "it is the last already");
    }
}
