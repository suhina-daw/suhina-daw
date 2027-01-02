// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The detail area: the selected track's device chain, and beside it the selected clip's
//! properties (`docs/spec/ui-session-view.md` › Detail area). The chain is laid out in a row under the view
//! or stacked in a column beside it (a setting). It shows the project as it is; changing devices
//! comes with the device commands. A plug-in device shows where its plug-in stands (loading,
//! running, missing, crashed) and a button that opens its editor or restarts it, through the
//! `device.*` commands (ADR 0006). A plug-in's editor opened inside the panel (the setting)
//! takes the room under that line, and where it lands in the window is reported each frame
//! ([`EditorPlace`]) for the host process to put it there.

use egui::{Align2, Id, Pos2, Rect, Sense, Ui, Vec2};
use serde_json::json;
use suhina_device_sdk::builtin::{COMPACT_HEIGHT, COMPACT_WIDTH};
use suhina_device_sdk::{ControlShape, LabelPosition, ParameterControl};
use suhina_engine::model::{ClipId, DeviceKind, LaneData, Meter, Note, Project, StretchMode, TrackId};
use suhina_session::{Placement, PluginReport, PluginStatus};

use crate::interaction::commands;
use crate::interaction::grid::gain_to_db;
use crate::interaction::menus;
pub(crate) use crate::kit::element::{caption_ink, error_ink, hint_ink, title_ink, value_ink};
use crate::kit::motion;
use crate::kit::theme::{self, PAD, ROW};
pub(crate) use crate::kit::widgets::push_button;
use crate::kit::widgets::{self, Action};

mod clip_panel;
mod clip_properties;
mod configure;
mod expanded;
mod group_panel;
mod lfo_panel;
pub(crate) use lfo_panel::{KeptPanel, kept_lfo_panel};
mod midi_panel;
mod model;
mod parameters;

pub use self::clip_panel::{find_tempo_key, tempo_candidates_key};
use self::clip_properties::*;
pub use self::configure::*;
pub use self::expanded::*;
use self::group_panel::*;
pub(crate) use self::group_panel::{
    SampleReplacementView, pad_bank_view, reveal_pad_bank, set_sample_drop_pointer, set_sample_replacement_view,
};
pub use self::midi_panel::MidiTools;
#[cfg(test)]
pub(crate) use self::midi_panel::{ToolsSpacing, tools_spacing};
pub use self::model::*;
use self::parameters::*;
#[cfg(test)]
pub(crate) use self::parameters::{slider_as_knob, themed_slider};

/// Width of one device in a row, at least.
pub const DEVICE_WIDTH: f32 = 220.0;
/// Default width of the column the stacked chain takes: a compact panel 260 px wide and its
/// padding (ADR 0021 › Amendment: device panels, 5).
pub const STACK_WIDTH: f32 = COMPACT_WIDTH + PAD * 2.0;
const PARAM_ROW: f32 = 16.0;
const NODE_ROW: f32 = 22.0;
/// Width of the clip's properties beside the chain, and of a property's label.
const CLIP_WIDTH: f32 = 196.0;
const LABEL_WIDTH: f32 = 52.0;
/// The Clip / Devices switch in the clip column's title row: one part's width, and its height.
const SWITCH_PART: f32 = 44.0;
const SWITCH_HEIGHT: f32 = 15.0;
const ON_SWITCH: f32 = 11.0;
/// A plug-in device's button (open its editor, restart it).
const BUTTON_HEIGHT: f32 = 18.0;
const BUTTON_WIDTH: f32 = 96.0;
/// Where an embedded editor starts under a plug-in device's top: its header, state line and
/// button.
const EDITOR_TOP: f32 = ROW + PAD + PARAM_ROW + PAD / 2.0 + BUTTON_HEIGHT + PAD / 2.0;

/// The height a device row needs to show an embedded editor `height` pixels tall under a
/// plug-in's line and button, at `pixels_per_point`.
pub fn row_height_with_editor(height: u32, pixels_per_point: f32) -> f32 {
    EDITOR_TOP + height as f32 / pixels_per_point.max(0.01) + PAD
}

/// The detail laid out in a row: devices side by side, or the clip's properties. A plug-in's
/// button adds its command to `actions`; where its embedded editor lands goes to `places`.
/// Returns the part the clip's Clip / Devices switch was clicked to, if it was.
pub fn show_row(
    ui: &mut Ui,
    detail: &Detail,
    selected: &[(TrackId, DeviceAt)],
    actions: &mut Vec<Action>,
    places: &mut Vec<EditorPlace>,
) -> Picked {
    let el = crate::kit::element::DETAIL.enter();
    let mut styled_ui = el.ui(ui);
    let ui = &mut *styled_ui;
    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, Sense::hover());
    let painter = ui.painter_at(area);
    // The area's own background, over the window's (#1233); what it shows goes in its content
    // box, inside its border and padding (#1336).
    let area = el.paint(&painter, area).content;
    match detail {
        Detail::Nothing => hint(&painter, area, "Select a track or a clip to see it here"),
        Detail::NoClip => hint(&painter, area, "No clip selected"),
        Detail::Devices(chain) => return chain_row(ui, &painter, area, chain, selected, actions, places),
        Detail::Clip(info, chain) => {
            let (column, picked) = clip_properties(ui, &painter, area, info, false, None, actions);
            clip_for_readers(ui, column, info);
            let rest = Rect::from_min_max(Pos2::new(column.right() + 1.0, area.top()), area.max);
            // The chain is drawn beside the clip's properties: a click on one of its panels
            // selects the device as it does with the chain alone.
            let chain_picked = if rest.width() > 0.0 {
                chain_row(ui, &painter, rest, chain, selected, actions, places)
            } else {
                Picked::default()
            };
            return Picked {
                showing: picked,
                clicked: chain_picked.clicked,
                pressed: chain_picked.pressed,
                content_height: None,
            };
        }
    }
    Picked::default()
}

/// How wide the ARA / Devices tabs are on the device area's left edge.
const ARA_TABS_WIDTH: f32 = 18.0;

/// For a track with clip hosts (ADR 0033 › Amendment: several ARA plug-ins on a track): the ARA /
/// Devices tabs on `area`'s left edge, and the rest of it with the chain the tab shows, its clip
/// hosts' panels (ARA) or its devices (Devices, as before). The tab shown is the track's, kept
/// while the app runs; Devices at first. A track with none keeps the whole area and its chain.
fn with_ara_tabs<'a>(
    ui: &Ui,
    painter: &egui::Painter,
    area: Rect,
    chain: &'a Chain,
) -> (Rect, std::borrow::Cow<'a, Chain>, bool) {
    if chain.hosts.is_empty() || area.width() <= ARA_TABS_WIDTH {
        return (area, std::borrow::Cow::Borrowed(chain), false);
    }
    let tabs = Rect::from_min_size(area.min, Vec2::new(ARA_TABS_WIDTH, area.height()));
    let rest = Rect::from_min_max(Pos2::new(tabs.right() + 1.0, area.top()), area.max);
    let key = Id::unique(("ara-tab-shown", list_project(ui.ctx()), chain.track.0));
    let mut ara = ara_tab_shown(ui.ctx(), chain.track);
    if let Some(picked) = ara_tabs(ui, painter, tabs, chain.track, ara) {
        ara = picked;
        ui.data_mut(|d| d.insert_temp(key, ara));
    }
    if !ara {
        return (rest, std::borrow::Cow::Borrowed(chain), false);
    }
    let hosts = Chain { devices: chain.hosts.clone(), hosts: Vec::new(), ..chain.clone() };
    (rest, std::borrow::Cow::Owned(hosts), true)
}

/// The layout uses the same tab as the row when deciding whether its height is adjustable.
pub(crate) fn ara_tab_shown(ctx: &egui::Context, track: TrackId) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::unique(("ara-tab-shown", list_project(ctx), track.0)))).unwrap_or(false)
}

/// The project whose detail panels are drawn (0 outside a project): temp state that belongs to a
/// track is kept apart across projects that reuse the same track id.
fn list_project(ctx: &egui::Context) -> u32 {
    ctx.data(|d| d.get_temp::<u32>(list_project_id())).unwrap_or(0)
}

/// The devices of `chain` in `area`; a frozen track's under a veil that takes every click, with a
/// button to unfreeze it (`docs/spec/track-freeze.md` › A frozen track in the app).
fn chain_row(
    ui: &mut Ui,
    painter: &egui::Painter,
    area: Rect,
    chain: &Chain,
    selected: &[(TrackId, DeviceAt)],
    actions: &mut Vec<Action>,
    places: &mut Vec<EditorPlace>,
) -> Picked {
    let before = actions.len();
    let picked = chain_panels(ui, painter, area, chain, selected, actions, places);
    if !chain.frozen || (chain.devices.is_empty() && chain.hosts.is_empty()) {
        return picked;
    }
    // A wheel or a key reaches a panel's control under the veil too.
    actions.truncate(before);
    let veil = crate::kit::element::FROZEN.attribute("kind", "devices").look();
    painter.rect_filled(area, 0.0, veil.background());
    let says = format!("{} is frozen", chain.name);
    let response = ui.interact(area, Id::unique(("frozen-devices", chain.track.0)), Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &says));
    // The words stand on a plate of the veil's color, so a panel's own do not run into them.
    let words = painter.layout_no_wrap(says.clone(), theme::ui_font(theme::TEXT), veil.color()).size().x;
    let plate = Rect::from_center_size(area.center(), Vec2::new(words.max(96.0) + 4.0 * PAD, 68.0)).intersect(area);
    painter.rect_filled(plate, 0.0, veil.background().to_opaque());
    let line = Rect::from_center_size(area.center() - Vec2::new(0.0, 14.0), Vec2::new(plate.width(), 20.0));
    widgets::text_in(painter, line, Align2::CENTER_CENTER, &says, theme::ui_font(theme::TEXT), veil.color());
    let button = Rect::from_center_size(area.center() + Vec2::new(0.0, 14.0), Vec2::new(96.0, 24.0));
    if widgets::button(ui, painter, button, "Unfreeze", &format!("Unfreeze {}", chain.name)) {
        actions.push(Action::new("track.unfreeze", json!({ "track": chain.track.0 })));
    }
    picked
}

/// A chain's devices side by side in `area`; one with an embedded editor is as wide as it. The
/// panels are as tall as the tallest of them shows, at least a compact panel's height and at most
/// the area's, their contents at the top (#1238); one the theme gives a height (`device { height }`)
/// keeps it, and one with an embedded editor takes the area's height. A chain wider than the area
/// scrolls sideways with the wheel's sideways turn (Shift and the wheel) or the bar along its bottom.
fn chain_panels(
    ui: &mut Ui,
    painter: &egui::Painter,
    area: Rect,
    chain: &Chain,
    selected: &[(TrackId, DeviceAt)],
    actions: &mut Vec<Action>,
    places: &mut Vec<EditorPlace>,
) -> Picked {
    let (area, shown, ara_only) = with_ara_tabs(ui, painter, area, chain);
    chain_panels_in(ui, painter, area, &shown, selected, actions, places, ara_only, true)
}

/// A device's panel in the chain on show, in points from the chain's start.
#[derive(Clone)]
pub(crate) struct ChainPanel {
    pub at: DeviceAt,
    pub name: String,
    pub left: f32,
    pub width: f32,
}

/// The chain the detail area drew last, side by side: what the status bar's picture of it shows.
#[derive(Clone)]
pub(crate) struct ChainShown {
    /// The pass it was drawn in: an older one is no longer on show.
    pub pass: u64,
    pub track: TrackId,
    /// What part of its `total` width is in view: `view` points from `offset`.
    pub offset: f32,
    pub view: f32,
    pub total: f32,
    pub panels: Vec<ChainPanel>,
}

/// A track's devices as the detail area draws them, to be painted small in the status bar.
pub(crate) struct ChainPicture {
    pub panels: Vec<ChainPanel>,
    /// How large what `shapes` paint is, from its top left corner at 0, 0.
    pub size: Vec2,
    pub shapes: Vec<egui::epaint::ClippedShape>,
}

/// Draws `track`'s devices out of sight and takes what was painted. They are drawn by the same
/// code as the detail area's, as a track with an id of its own, so nothing of theirs meets the
/// panels on show; what they do reaches nothing. A plug-in's panel is drawn from its report in
/// `plugins`. `None` for a track without devices.
pub(crate) fn chain_picture(
    ui: &mut Ui,
    project: &suhina_engine::model::Project,
    track: TrackId,
    plugins: &mut dyn FnMut(TrackId, &[usize]) -> Option<suhina_session::PluginReport>,
    nam: crate::detail::device_widgets::Lists,
) -> Option<ChainPicture> {
    /// Far above the window: nothing there is seen or takes the pointer.
    const AWAY: f32 = -20_000.0;
    /// Room for the longest chain.
    const WIDE: f32 = 40_000.0;
    let mut chain = model::chain(project, track, plugins, &mut |_, _| None, nam, None);
    if chain.devices.is_empty() {
        return None;
    }
    chain.track = TrackId(track.0 ^ 0x4000_0000);
    let ctx = ui.ctx().clone();
    // What the panels on show told the window stays theirs.
    let extra = ctx.data(|d| d.get_temp::<f32>(shown_device_extra_id()));
    let on_show = ctx.data(|d| d.get_temp::<ChainShown>(chain_shown_id()));
    // An EQ or an LFO drawn here would take the row its panel on show watches, and clear what that
    // one's analyser or scope has heard.
    let monitors = ["eq-spectrum", "lfo-scope-monitor"].map(|name| {
        let id = Id::unique(name);
        let monitor = ctx.data(|d| d.get_temp::<std::sync::Arc<suhina_engine::MeterMonitor>>(id));
        ctx.data_mut(|d| d.remove::<std::sync::Arc<suhina_engine::MeterMonitor>>(id));
        (id, monitor)
    });
    let layer = ui.layer_id();
    let painted = |ctx: &egui::Context| ctx.graphics(|g| g.get(layer).map_or(0, |list| list.all_entries().len()));
    let first = painted(&ctx);
    let area = Rect::from_min_size(
        Pos2::new(0.0, AWAY),
        Vec2::new(WIDE, device_row_height() + vertical(crate::kit::element::DEVICE.enter().insets())),
    );
    {
        let mut away = ui.new_child(egui::UiBuilder::new().max_rect(area));
        away.set_clip_rect(area);
        // A picture is nothing to read or press: a screen reader passes over its controls.
        ctx.accesskit_node_builder(away.unique_id(), |node| node.set_hidden());
        let el = crate::kit::element::DETAIL.enter();
        let mut styled = el.ui(&mut away);
        let painter = styled.painter_at(area);
        chain_panels_in(&mut styled, &painter, area, &chain, &[], &mut Vec::new(), &mut Vec::new(), false, true);
    }
    let end = painted(&ctx);
    let drawn = ctx.data(|d| d.get_temp::<ChainShown>(chain_shown_id()));
    ctx.data_mut(|d| {
        match extra {
            Some(extra) => {
                d.insert_temp(shown_device_extra_id(), extra);
            }
            None => d.remove::<f32>(shown_device_extra_id()),
        }
        match on_show {
            Some(shown) => {
                d.insert_temp(chain_shown_id(), shown);
            }
            None => d.remove::<ChainShown>(chain_shown_id()),
        }
        for (id, monitor) in monitors {
            if let Some(monitor) = monitor {
                d.insert_temp(id, monitor);
            }
        }
    });
    let drawn = drawn?;
    let size = Vec2::new(drawn.total, area.height());
    let whole = Rect::from_min_size(area.min, size);
    let home = egui::emath::TSTransform::from_translation(-area.min.to_vec2());
    let shapes = ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let shapes: Vec<_> = list
            .all_entries()
            .skip(first)
            .filter(|entry| entry.clip_rect.intersect(entry.shape.visual_bounding_rect()).intersects(whole))
            .cloned()
            .collect();
        for index in first..end {
            list.reset_shape(egui::layers::ShapeIdx(index));
        }
        shapes
    });
    let shapes = shapes
        .into_iter()
        // A callback paints where the window says, not where a transform does.
        .filter(|entry| !matches!(entry.shape, egui::Shape::Callback(_)))
        .map(|mut entry| {
            entry.clip_rect = entry.clip_rect.intersect(whole);
            entry.transform(home);
            entry
        })
        .collect();
    Some(ChainPicture { panels: drawn.panels, size, shapes })
}

/// Where the chain on show ([`ChainShown`]) is kept for the status bar.
pub(crate) fn chain_shown_id() -> Id {
    Id::unique("chain-shown")
}

/// Where `track`'s chain keeps how far it is scrolled sideways, in points.
pub(crate) fn chain_scroll_id(track: TrackId) -> Id {
    Id::unique(("chain-scroll", track.0))
}

/// The clipped panels themselves, with the tabs already decided and `ara_only` telling whether
/// the list shows just the clip hosts (so drops stay after them). `embedded` places an embedded
/// editor in its panel; the ARA tab's host strip shows the panels above the editor instead.
#[allow(clippy::too_many_arguments)]
fn chain_panels_in(
    ui: &mut Ui,
    painter: &egui::Painter,
    area: Rect,
    chain: &Chain,
    selected: &[(TrackId, DeviceAt)],
    actions: &mut Vec<Action>,
    places: &mut Vec<EditorPlace>,
    ara_only: bool,
    embedded: bool,
) -> Picked {
    let host_floor = ara_only.then(|| chain.devices.iter().map(|d| d.index.saturating_add(1)).max().unwrap_or(0));
    if chain.devices.is_empty() {
        hint(painter, area, &format!("No devices on {} yet: drop audio effects here", chain.name));
        return Picked::default();
    }
    let scale = ui.ctx().pixels_per_point();
    let mut picked = Picked::default();
    // A group's panel, then the devices of its shown branch, in the row as the chain's own.
    let mut entries = Vec::new();
    flattened(ui, chain.track, &chain.devices, &mut entries);
    let limited: Vec<Option<DeviceBox>> = entries.iter().map(|d| limited_list(ui, chain.track, d)).collect();
    let entries: Vec<&DeviceBox> = entries.iter().zip(&limited).map(|(d, l)| l.as_ref().unwrap_or(d)).collect();
    // Each panel's width and height first, so the scroll knows how wide the chain is, and whether
    // its height is its own (a theme's height or an embedded editor) rather than the row's.
    // Each also carries its own border and padding above and below.
    let boxes: Vec<(f32, f32, bool, f32)> = entries
        .iter()
        .map(|device| {
            // Folded (#1082): a strip, its border and padding round it as a panel's.
            if chain.collapsed.contains(&device.id) {
                let lit = selected.iter().any(|(t, at)| *t == chain.track && *at == device.at);
                let [top, right, bottom, left] = strip_element(device, lit).enter().insets();
                return (STRIP_WIDTH + left + right, 0.0, false, top + bottom);
            }
            if let Some(group) = &device.group {
                // Its border and padding round what it holds, in the state it is painted in, as
                // a device's do (#1477).
                let lit = selected.iter().any(|(t, at)| *t == chain.track && *at == device.at);
                let [top, right, bottom, left] = group_element(device, lit).enter().insets();
                return (
                    group_width(ui, chain.track, device, group) + left + right,
                    group_height(ui, chain.track, device, group, [top, right, bottom, left]),
                    false,
                    top + bottom,
                );
            }
            // An editor embedded in the panel is placed for devices on the track itself.
            let editor = if embedded {
                device.plugin.as_ref().and_then(|p| p.editor_size(scale)).filter(|_| device.at.top())
            } else {
                None
            };
            let authored_width = device.graph.as_ref().map_or(DEVICE_WIDTH, |graph| {
                // The stock controls in columns of a compact panel's width, right of the canvas
                // when there is one; wider where an `.sd` file places its controls further out.
                let list = list_right(device, graph);
                graph.canvas.as_ref().map_or_else(
                    || STACK_WIDTH.max(list + PAD * 2.0),
                    |c| c.viewport_size.map_or(DEVICE_WIDTH.max(c.size[0].max(list) + PAD * 2.0), |v| v[0] + PAD * 2.0),
                )
            });
            let width = editor.map_or(authored_width, |e| authored_width.max(e.x + PAD * 2.0));
            // `device { width }` or `#device-<id> { width }` widens the panel (up to 1600 points).
            // A size worked out from what the panel holds takes its border and padding too
            // (#1336); a theme's `width` or `height` is the whole panel's.
            let (width, themed_height, [top, _, bottom, _]) = {
                // In the state it is painted in: `device[selected]` may pad it more.
                let lit = selected.iter().any(|(t, at)| *t == chain.track && *at == device.at);
                let el = crate::kit::element::DEVICE
                    .id(&format!("device-{}", device.theme_id))
                    .attr(crate::kit::element::Selected, lit)
                    .attr(crate::kit::element::Muted, !device.enabled)
                    .enter();
                let computed = el.style();
                let insets = el.insets();
                let width = width + insets[1] + insets[3];
                let width = computed
                    .as_ref()
                    .and_then(|c| c.width)
                    .map_or(width, |themed| width.max(themed.clamp(120.0, 1600.0)));
                (width, computed.and_then(|c| c.height), insets)
            };
            let height = top
                + bottom
                + sdk_viewport(device).map_or_else(|| panel_height(device, editor), |v| ROW + PAD * 2.0 + v[1]);
            // A panel whose display follows its room (the EQ's) takes the area's whole height
            // when the area is taller than a compact panel (the devices of a clip, dragged
            // taller), so its display grows into it.
            let follows = device
                .graph
                .as_ref()
                .and_then(|graph| graph.canvas.as_ref())
                .is_some_and(|canvas| crate::detail::device_canvas::follows_room(canvas));
            let height = if follows { height.max(area.height()) } else { height };
            // `device { height }` or `#device-<id> { height }` sets the panel's height (60 to 1200
            // points); what does not fit scrolls. An embedded editor keeps its own room.
            match (themed_height, editor) {
                (Some(themed), None) => (width, themed.clamp(60.0, 1200.0), true, top + bottom),
                (_, Some(_)) => (width, height, true, top + bottom),
                (None, None) => (width, height, false, top + bottom),
            }
        })
        .collect();
    let row_height = boxes
        .iter()
        .filter(|(_, _, own, _)| !own)
        .map(|(_, height, ..)| *height)
        .fold(device_row_height() + vertical(crate::kit::element::DEVICE.enter().insets()), f32::max)
        .min(area.height());
    // The most border and padding a panel of the row has, as painted (its id and state): the
    // detail area opens that much taller from the next frame. Only the boxes: a panel whose
    // content is taller than a compact one (a group with many branches) does not change the
    // height the user set, as before the boxes had insets.
    let needs = boxes.iter().filter(|(_, _, own, _)| !own).map(|(.., insets)| *insets).fold(0.0, f32::max);
    ui.data_mut(|d| d.insert_temp(shown_device_extra_id(), needs));
    // The panels, then the slot after the last one that takes a dropped effect (#1487 L11).
    let total = boxes.iter().map(|(w, ..)| w + 1.0).sum::<f32>() + APPEND_SLOT;
    let scroll_id = chain_scroll_id(chain.track);
    let most = (total - area.width()).max(0.0);
    let mut offset = ui.data(|d| d.get_temp::<f32>(scroll_id)).unwrap_or(0.0).clamp(0.0, most);
    if most > 0.0 && ui.rect_contains_pointer(area) {
        offset = (offset - ui.input(|i| i.smooth_scroll_delta.x)).clamp(0.0, most);
    }
    // A device newly picked on this chain (the copy Ctrl+D made, one added, one clicked) is
    // brought into view once: the chain scrolls so its whole panel shows, or its left edge when
    // it is wider than the area. A device not in the chain yet (its copy arrives a frame later) is
    // looked for again on the next frame.
    let revealed_id = scroll_id.with("revealed");
    let newest = selected.iter().rev().find(|(t, _)| *t == chain.track).map(|(_, at)| at.clone());
    if ui.data(|d| d.get_temp::<Option<DeviceAt>>(revealed_id)).flatten() != newest {
        let place = newest.as_ref().and_then(|at| entries.iter().position(|d| d.at == *at));
        if let Some(place) = place {
            let left: f32 = boxes.iter().take(place).map(|(w, ..)| w + 1.0).sum();
            let width = boxes.get(place).map_or(0.0, |(w, ..)| *w);
            offset = reveal(offset, left, width, area.width()).clamp(0.0, most);
        }
        if place.is_some() || newest.is_none() {
            ui.data_mut(|d| d.insert_temp(revealed_id, newest));
        }
    }
    // The bar along the bottom while the chain is wider than the area. It is drawn and takes the
    // pointer after the panels, so it stays reachable where they reach the area's bottom.
    let bar = (most > 0.0).then(|| Rect::from_min_max(Pos2::new(area.left(), area.bottom() - 6.0), area.max));
    if embedded {
        let mut left = 0.0;
        let panels = entries.iter().zip(&boxes).map(|(device, (width, ..))| {
            left += width + 1.0;
            ChainPanel { at: device.at.clone(), name: device.name.clone(), left: left - width - 1.0, width: *width }
        });
        let shown = ChainShown {
            pass: ui.ctx().cumulative_pass_nr(),
            track: chain.track,
            offset,
            view: area.width(),
            total: total - APPEND_SLOT,
            panels: panels.collect(),
        };
        ui.data_mut(|d| d.insert_temp(chain_shown_id(), shown));
    }
    // Panels past the area's edges take no clicks there.
    let outer_clip = ui.clip_rect();
    ui.set_clip_rect(area.intersect(outer_clip));
    // A press on the bar does not pick a panel it lies over: the bar is the view's, not the
    // panel's.
    let bar_hovered = bar.is_some_and(|bar| ui.rect_contains_pointer(bar));
    let mut x = area.left() - offset;
    let mut tallest: f32 = 0.0;
    let mut slots = Vec::new();
    for (device, (width, height, own, _)) in entries.iter().zip(boxes) {
        // A folded device shows no editor: an embedded one is hidden while it is folded.
        let folded = chain.collapsed.contains(&device.id);
        let editor = if embedded {
            device.plugin.as_ref().and_then(|p| p.editor_size(scale)).filter(|_| device.at.top() && !folded)
        } else {
            None
        };
        // A panel with its editor embedded takes the area's whole height, and the editor is
        // fitted to it (#689).
        let shown_height = match (editor, own) {
            (Some(_), _) => area.height(),
            (None, true) => height.min(area.height()),
            (None, false) => row_height,
        };
        let rect = Rect::from_min_size(Pos2::new(x, area.top()), Vec2::new(width, shown_height));
        x = rect.right() + 1.0;
        tallest = tallest.max(shown_height);
        if device.at.top() {
            slots.push((device.index, rect));
        }
        if rect.right() < area.left() {
            continue;
        }
        if rect.left() > area.right() {
            break;
        }
        // Its parameters' menus and marks read the macros around it (`macro_map`).
        crate::detail::macro_map::publish(ui.ctx(), chain.track, &device.at, &device.macros);
        // Picks are of any device, inside a group too (Ctrl+G groups them, Delete removes them).
        let lit = selected.iter().any(|(t, at)| *t == chain.track && *at == device.at);
        // A plug-in's button and editor go in the panel's content box.
        let (clicked, content) = match &device.group {
            _ if folded => {
                (device_strip(ui, &painter.with_clip_rect(area), rect, chain.track, device, lit, actions), rect)
            }
            Some(group) => {
                (group_panel(ui, &painter.with_clip_rect(area), rect, chain.track, device, group, lit, actions), rect)
            }
            None => {
                device_panel(ui, &painter.with_clip_rect(area), rect, chain.track, device, lit, actions, &chain.nam)
            }
        };
        inside_group_mark(&painter.with_clip_rect(area), rect, &device.at);
        // Keep a device an earlier iteration clicked: the later panels were not clicked.
        if clicked {
            picked.clicked = Some((chain.track, device.at.clone()));
        }
        if !bar_hovered && pressed_in(ui, rect.intersect(area)) {
            picked.pressed = Some((chain.track, device.at.clone()));
        }
        if let Some(editor) = editor {
            let origin = Pos2::new(content.left() + PAD, content.top() + EDITOR_TOP);
            places.push(editor_place(ui, area, content, editor, chain.track, device, origin));
        }
    }
    // After the last panel, as tall as the panels, the slot a dropped effect goes in and a click
    // adds a device: a + in `drop-target[kind="append"]`, in the chain's row so it scrolls with
    // it and never covers a panel (#1487 L11, B13: a hint centered in the room left ran over the
    // last panel).
    let append = Rect::from_min_size(Pos2::new(x, area.top()), Vec2::new(APPEND_SLOT, tallest.min(area.height())));
    if append.right() >= area.left() && append.left() <= area.right() {
        append_slot(ui, &painter.with_clip_rect(area), append, chain.track, &chain.name, actions);
    }
    ui.set_clip_rect(outer_clip);
    // A device of this chain carried over it: a line where it would go (#688).
    let pass = ui.ctx().cumulative_pass_nr();
    let list =
        crate::interaction::drop::DeviceSlots { track: chain.track, area, slots, vertical: false, pass, host_floor };
    if let Some(x) = crate::interaction::drop::carried_line(ui, &list) {
        painter.with_clip_rect(area).line_segment(
            [Pos2::new(x, area.top()), Pos2::new(x, (area.top() + tallest).min(area.bottom()))],
            egui::Stroke::new(2.0, crate::kit::element::DROP_TARGET.attribute("kind", "insert").look().color()),
        );
    }
    crate::interaction::drop::note_device_slots(ui.ctx(), list);
    if let Some(bar) = bar {
        // The bar takes the press as a scroll area's bar does: one on the thumb keeps the place
        // the pointer took on it, one on the track brings the thumb's middle there, and a drag
        // moves the chain under the pointer.
        let response = ui.interact(bar, scroll_id.with("bar"), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ScrollBar, true, "Device chain scroll bar"));
        let thumb_width = (area.width() / total * bar.width()).max(24.0).min(bar.width());
        let thumb_at = |offset: f32| {
            let travel = bar.width() - thumb_width;
            let left = bar.left() + if travel > 0.0 { offset / most * travel } else { 0.0 };
            Rect::from_min_size(Pos2::new(left, bar.top() + 1.0), Vec2::new(thumb_width, bar.height() - 2.0))
        };
        let thumb = thumb_at(offset);
        if let Some(pointer) =
            response.interact_pointer_pos().filter(|_| response.clicked() || response.is_pointer_button_down_on())
        {
            let grab_id = scroll_id.with("bar-grab");
            // The pointer keeps the place it took on the thumb; a press on the track takes the
            // thumb's middle, so the thumb comes to the pointer.
            let grab = ui
                .data(|d| d.get_temp::<f32>(grab_id))
                .unwrap_or_else(|| if thumb.contains(pointer) { pointer.x - thumb.left() } else { thumb_width / 2.0 });
            let travel = bar.width() - thumb_width;
            // A thumb as wide as the bar has nowhere to go; the chain keeps its scroll.
            if travel > 0.0 {
                offset = (((pointer.x - grab - bar.left()) / travel).clamp(0.0, 1.0) * most).clamp(0.0, most);
            }
            if response.is_pointer_button_down_on() {
                ui.data_mut(|d| d.insert_temp(grab_id, grab));
            } else {
                ui.data_mut(|d| d.remove::<f32>(grab_id));
            }
            ui.ctx().request_repaint();
        } else {
            ui.data_mut(|d| d.remove::<f32>(scroll_id.with("bar-grab")));
        }
        // The chain shows the move on the next frame, which the press asks for; the bar itself
        // follows this frame.
        // `scroll-bar[kind="chain"]`: its `background-color` for the track, its `color` for the thumb.
        let look = crate::kit::element::SCROLL_BAR.attribute("kind", "chain").look();
        painter.rect_filled(bar, 0.0, look.background());
        painter.rect_filled(thumb_at(offset), 0.0, look.color());
    }
    ui.data_mut(|d| d.insert_temp(scroll_id, offset));
    picked.content_height = Some((tallest + if bar.is_some() { 8.0 } else { 0.0 }).ceil() as u32);
    picked
}

/// How wide a device folded to a strip is, inside its border and padding (#1082).
const STRIP_WIDTH: f32 = 24.0;

/// The element a folded device's strip is painted as: `device[kind="strip"]`, `[selected]` while
/// picked and `[muted]` while off, so a theme's look for every device reaches its strip and a
/// rule of the strip's own can set it apart.
fn strip_element(device: &DeviceBox, selected: bool) -> crate::kit::element::Builder<'static> {
    crate::kit::element::DEVICE
        .attribute("kind", "strip")
        .attr(crate::kit::element::Selected, selected)
        .attr(crate::kit::element::Muted, !device.enabled)
}

/// A device folded to a strip (#1082): its on switch at the top and its name written up the strip
/// under it; in a stack, where the strip runs across, the switch at its left and the name after
/// it. A double-click opens its panel again. It is picked, carried to another place or
/// track and removed as its panel is: a click picks it, a drag carries it, a right-click opens the
/// device's menu. Returns whether it was clicked.
fn device_strip(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    track: TrackId,
    device: &DeviceBox,
    selected: bool,
    actions: &mut Vec<Action>,
) -> bool {
    let strip = ui.interact(rect, Id::unique(("device-panel", track.0, &device.at)), Sense::click_and_drag());
    let strip_hint = format!("{}: double-click to open its panel again", device.name);
    if strip.drag_started_by(egui::PointerButton::Primary) && device.at.top() {
        crate::interaction::drop::start_device_carry(ui.ctx(), track, device.index);
    }
    strip.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Device {}", device.name)));
    egui::Popup::context_menu(&strip).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        menus::device_menu(
            ui,
            track,
            &device.at,
            device.group.as_ref().map(|g| g.branches.len()),
            device.is_builtin,
            device.theme_id == "instrument",
            device.faust,
            &device.name,
            device.sidechain.as_ref(),
            actions,
        )
    });
    if strip.double_clicked() {
        actions.push(Action::new(
            "device.setCollapsed",
            json!({ "track": track.0, "device": device.at.value(), "collapsed": false }),
        ));
    }
    let own = strip_element(device, selected).enter();
    let content = own
        .paint_with(
            painter,
            rect,
            crate::kit::element::Native { radius: 0.0, fill: crate::detail::detail_fill("panel") },
        )
        .content;
    // The header's square at its top, in the header's colors, with the switch in it; across a
    // stack, the whole strip is the header.
    let across = rect.width() > rect.height();
    let header = if across { content } else { Rect::from_min_size(content.min, Vec2::new(content.width(), ROW)) };
    let header_el = crate::kit::element::DEVICE_HEADER.enter();
    header_el.paint_with(painter, header, crate::kit::element::Native { radius: 0.0, fill: header_el.background() });
    let (bright, dim) = (header_el.color(), hint_ink());
    let header_fill = header_el.background();
    drop(header_el);
    let switch = if across {
        Rect::from_min_size(Pos2::new(header.left() + PAD, header.center().y - ON_SWITCH / 2.0), Vec2::splat(ON_SWITCH))
    } else {
        Rect::from_center_size(header.center(), Vec2::splat(ON_SWITCH))
    };
    let label = if device.enabled { format!("Bypass {}", device.name) } else { format!("Enable {}", device.name) };
    let bypass = ui
        .interact(switch, Id::unique(("device-bypass", track.0, &device.at)), Sense::click())
        .on_hover_text(label.clone());
    bypass.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
    if bypass.clicked() {
        actions.push(Action::new(
            "device.setEnabled",
            json!({ "track": track.0, "device": device.at.value(), "enabled": !device.enabled }),
        ));
    }
    device_switch(painter, switch, &bypass, device.enabled, (bright, dim));
    let ink = if device.enabled { bright } else { dim };
    if across {
        let name = Rect::from_min_max(Pos2::new(switch.right() + PAD, header.top()), header.max);
        let renaming = crate::app::renaming_device(ui.ctx(), track, &device.at);
        if !renaming {
            widgets::text_in(painter, name, Align2::LEFT_CENTER, &device.name, theme::ui_font(theme::TEXT_SMALL), ink);
        }
        crate::app::note_device_name(
            painter,
            track,
            &device.at,
            &device.name,
            (name, header_fill, ink, theme::TEXT_SMALL),
            true,
        );
        let clicked = strip.clicked();
        let _ = strip.on_hover_text(panel_tooltip(ui, name, device, renaming, &strip_hint, true));
        drop(own);
        if selected {
            let edge = strip_element(device, true).enter().accent();
            painter.rect_stroke(rect, 1.0, theme::hairline(edge), egui::StrokeKind::Inside);
        }
        return clicked;
    }
    // The name, read from the bottom up, cut short to the strip's height.
    let room = Rect::from_min_max(Pos2::new(content.left(), header.bottom() + PAD), content.max);
    let mut job = egui::text::LayoutJob::simple(
        device.name.clone(),
        theme::ui_font(theme::TEXT_SMALL),
        ink,
        (room.height() - PAD).max(0.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');
    let galley = painter.layout_job(job);
    let at = strip_name_origin(room, galley.size());
    painter
        .with_clip_rect(room.intersect(painter.clip_rect()))
        .add(egui::epaint::TextShape::new(at, galley, ink).with_angle(-std::f32::consts::FRAC_PI_2));
    // Its name is written up the strip, too narrow to type in: a rename in place (Ctrl+R) opens
    // across, beside the strip's header, over what is next to it.
    let across = Rect::from_min_size(Pos2::new(content.left(), header.top()), Vec2::new(STRIP_RENAME_WIDTH, ROW));
    crate::app::note_device_name(
        painter,
        track,
        &device.at,
        &device.name,
        (across, header_fill, ink, theme::TEXT_SMALL),
        false,
    );
    drop(own);
    if selected {
        let edge = strip_element(device, true).enter().accent();
        painter.rect_stroke(rect, 1.0, theme::hairline(edge), egui::StrokeKind::Inside);
    }
    let clicked = strip.clicked();
    let renaming = crate::app::renaming_device(ui.ctx(), track, &device.at);
    let _ = strip.on_hover_text(panel_tooltip(ui, room, device, renaming, &strip_hint, true));
    clicked
}

/// How wide the field is that a folded strip's name is renamed in (Ctrl+R), opening across from
/// the strip's header, since its name is written up the narrow strip.
const STRIP_RENAME_WIDTH: f32 = 160.0;

/// Where a folded strip's name, laid out `size` and turned a quarter to the left (its top toward
/// the strip's left, read from the bottom up), starts: centered across the strip and along the
/// `room` under its switch, never above that room's top.
fn strip_name_origin(room: Rect, size: Vec2) -> Pos2 {
    let bottom = (room.center().y + size.x / 2.0).max(room.top() + size.x);
    Pos2::new(room.center().x - size.y / 2.0, bottom)
}

/// The chain's scroll that shows a panel `width` wide, `left` from the chain's start, in an area
/// `view` wide, from the scroll `offset`: unchanged when it shows whole; else as little moved as
/// shows it whole, or its left edge when it is wider than the area.
fn reveal(offset: f32, left: f32, width: f32, view: f32) -> f32 {
    if left < offset || width >= view {
        left
    } else if left + width > offset + view {
        left + width - view
    } else {
        offset
    }
}

/// How tall a device's panel is in a row or a stack: its header, then its parameters, its
/// plug-in rows, its embedded editor, or a NAM panel's own height.
fn panel_height(device: &DeviceBox, editor: Option<Vec2>) -> f32 {
    let rows =
        if device.plugin.is_some() { 2.0 + BUTTON_HEIGHT / PARAM_ROW } else { device.params.len().max(1) as f32 };
    match editor {
        Some(editor) => EDITOR_TOP + editor.y + PAD,
        // A plug-in's rows, then its generated list, within the compact panel's height.
        None if device.plugin.is_some() => {
            let rows = ROW + PAD * 2.0 + rows * PARAM_ROW;
            device.graph.as_ref().map_or(rows, |graph| {
                rows.max((EDITOR_TOP + graph_body(device, graph) + PAD).min(ROW + PAD * 2.0 + COMPACT_HEIGHT))
            })
        }
        None => ROW + PAD * 2.0 + device.graph.as_ref().map_or(rows * PARAM_ROW, |graph| graph_body(device, graph)),
    }
}

/// The detail area's height while it shows a track's devices: always a compact panel's.
pub fn device_row_height() -> f32 {
    ROW + PAD * 2.0 + COMPACT_HEIGHT
}

/// The room the boxes of the detail area take above and below what they hold (their borders and
/// padding): the detail area's own (`detail`) and a device panel's, around a row of devices; the
/// clip editor's and the piano roll's, around the piano roll. Asked inside the detail area's
/// workspace panel, as they are drawn (#1336).
pub fn box_insets() -> BoxInsets {
    use crate::kit::element::{CLIP_EDITOR, DETAIL, PIANO_ROLL};
    let (detail, device) = {
        let detail = DETAIL.enter();
        (vertical(detail.insets()), vertical(crate::kit::element::DEVICE.enter().insets()))
    };
    let (editor, piano) = {
        let editor = CLIP_EDITOR.enter();
        (vertical(editor.insets()), vertical(PIANO_ROLL.enter().insets()))
    };
    BoxInsets { detail, device, editor, piano }
}

/// Where [`chain_row`] leaves the most border and padding above and below one of its panels has
/// (as painted: `#device-<id>` and `device[selected]` may pad more than `device`), for the detail
/// area to open as tall as the panels' boxes need.
fn shown_device_extra_id() -> Id {
    Id::unique("detail-device-extra")
}

/// What the panels of the devices shown last frame add above and below a compact one, if they
/// add more than a plain `device` panel does (`insets`, from [`box_insets`]). Reading takes the
/// value: only a frame that shows a chain with devices leaves one, so an empty chain, a clip
/// editor or a hidden row asks for nothing extra.
pub fn shown_device_insets(ctx: &egui::Context, insets: f32) -> f32 {
    ctx.data_mut(|d| d.remove_temp::<f32>(shown_device_extra_id())).unwrap_or(0.0).max(insets)
}

/// [`box_insets`]: each box's top and bottom together.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoxInsets {
    pub detail: f32,
    pub device: f32,
    pub editor: f32,
    pub piano: f32,
}

/// The top and bottom of `insets` (top, right, bottom, left) together.
fn vertical([top, _, bottom, _]: [f32; 4]) -> f32 {
    top + bottom
}

/// How many columns of a long generated list a panel shows until the header's chevron opens the rest.
const LIST_COLUMNS: f32 = 2.0;

/// [`LIST_COLUMNS`], or one while the stacked chain is drawn, so a panel fits the column.
fn list_columns() -> f32 {
    if ONE_COLUMN.with(std::cell::Cell::get) { 1.0 } else { LIST_COLUMNS }
}

/// The state of a panel's list, for the chevron in its header: how many parameters are left out, or the same count
/// and that they show.
#[derive(Clone, Copy)]
pub(super) struct ListFold {
    pub(super) more: usize,
    pub(super) open: bool,
}

/// A list's open state belongs to its project: another project's track and device may match.
pub(super) fn list_fold_id(ui: &Ui, track: TrackId, at: &DeviceAt) -> Id {
    let project = ui.data(|d| d.get_temp::<u32>(list_project_id())).unwrap_or(0);
    Id::unique(("list-fold", project, track.0, at))
}

fn list_project_id() -> Id {
    Id::unique("device-list-project")
}

/// The room between the columns of a generated list, with a line in its middle.
pub(super) const LIST_GAP: f32 = 16.0;

fn list_vertical_id() -> Id {
    Id::unique("device-list-vertical")
}

/// Whether an opened long list scrolls down rather than continuing to the right, for this frame's
/// panels (Settings › Devices › Long parameter lists).
pub fn set_list_vertical(ctx: &egui::Context, vertical: bool) {
    ctx.data_mut(|d| d.insert_temp(list_vertical_id(), vertical));
}

/// The project whose panels this frame draws, whose lists keep their own open state.
pub fn set_list_project(ctx: &egui::Context, project: u32) {
    ctx.data_mut(|d| d.insert_temp(list_project_id(), project));
}

/// How tall a column is for `parameters` to fill the first columns, so the panel keeps its width.
fn tall_list_height(parameters: &[GraphParameter]) -> f32 {
    let height = |p: &GraphParameter| parameter_height(p);
    let total: f32 = parameters.iter().map(height).sum();
    total / list_columns() + parameters.iter().map(height).fold(0.0, f32::max)
}

/// How many of `parameters` fit the first columns of a list `max_height` tall; `None` when all do.
fn list_fit(parameters: &[GraphParameter], max_height: f32) -> Option<usize> {
    let limit = COMPACT_WIDTH * list_columns() - 0.5;
    let cells = parameter_layout(parameters, COMPACT_WIDTH, max_height, &[]);
    let fit = cells.iter().take_while(|c| c.left() < limit).count();
    (fit < cells.len()).then_some(fit)
}

/// `device` with its long generated list cut to the first columns, unless the chevron opened it;
/// `None` keeps it as it is. A canvas, a themed width and an embedded editor lay out their own way.
fn limited_list(ui: &Ui, track: TrackId, device: &DeviceBox) -> Option<DeviceBox> {
    let id = list_fold_id(ui, track, &device.at);
    let open = ui.data(|d| d.get_temp::<ListFold>(id)).is_some_and(|f| f.open);
    // Cells a file places itself are not in list order, so the list cannot be cut after a column.
    let graph = device.graph.as_ref().filter(|g| list_spreads(g) && device.file_device.is_none());
    let graph = graph.filter(|_| device.plugin.as_ref().is_none_or(|p| p.embedded.is_none()));
    let fit = graph.and_then(|g| {
        let height = list_height(device, g);
        height.is_finite().then(|| list_fit(&g.parameters, height)).flatten().map(|fit| (g, fit))
    });
    let Some((graph, fit)) = fit else {
        ui.ctx().data_mut(|d| d.remove::<ListFold>(id));
        return None;
    };
    let more = graph.parameters.len().saturating_sub(fit);
    ui.ctx().data_mut(|d| d.insert_temp(id, ListFold { more, open }));
    let mut limited = device.clone();
    if open {
        // Stacked, an opened list goes down in its one column whatever the setting says.
        let vertical = ui.data(|d| d.get_temp::<bool>(list_vertical_id())).unwrap_or(false);
        if !vertical && !ONE_COLUMN.with(std::cell::Cell::get) {
            return None;
        }
        limited.list_tall = true;
        return Some(limited);
    }
    if let Some(graph) = limited.graph.as_mut() {
        graph.parameters.truncate(fit);
    }
    Some(limited)
}

/// How tall a device's nodes and, beside each other, its canvas and parameter list are. The list
/// continues in columns to the right rather than below the compact panel (ADR 0021 › Amendment:
/// device panels, 5).
fn graph_body(device: &DeviceBox, graph: &GraphBox) -> f32 {
    let cells =
        list_cells(graph, COMPACT_WIDTH, list_height(device, graph)).iter().map(|r| r.bottom()).fold(0.0f32, f32::max);
    let canvas = graph.canvas.as_ref().map_or(0.0, |c| c.size[1]);
    let body = graph.nodes.len() as f32 * NODE_ROW + cells.max(canvas);
    // A list without a canvas scrolls past the compact panel when it cannot widen (a themed width).
    if graph.canvas.is_none() { body.min(COMPACT_HEIGHT) } else { body }
}

/// How far right a device's stock-control list reaches. An embedded editor hides the list, so it
/// takes no room in that panel.
fn list_right(device: &DeviceBox, graph: &GraphBox) -> f32 {
    if device.plugin.as_ref().is_some_and(|p| p.embedded.is_some()) {
        return 0.0;
    }
    let mut cells = list_cells(graph, COMPACT_WIDTH, list_height(device, graph));
    if list_spreads(graph) {
        spread_columns(&mut cells, COMPACT_WIDTH);
    }
    cells.iter().fold(0.0f32, |right, c| right.max(c.right()))
}

/// How tall a device's stock-control list may grow before it continues in a new column: the
/// compact panel's body less a plug-in's rows above the list and the graph's node rows, or a
/// taller canvas beside it. A list in a panel the theme sizes (`device { width }`) keeps one
/// column that follows that width and scrolls.
fn list_height(device: &DeviceBox, graph: &GraphBox) -> f32 {
    if graph.canvas.is_none() {
        let el = crate::kit::element::DEVICE.id(&format!("device-{}", device.theme_id)).enter();
        if el.style().is_some_and(|c| c.width.is_some()) {
            return f32::INFINITY;
        }
    }
    if device.list_tall {
        return tall_list_height(&graph.parameters);
    }
    let above = if device.plugin.is_some() { EDITOR_TOP - ROW - PAD } else { 0.0 };
    let room = COMPACT_HEIGHT - above - graph.nodes.len() as f32 * NODE_ROW;
    graph.canvas.as_ref().map_or(room, |c| room.max(c.size[1]))
}

fn sdk_viewport(device: &DeviceBox) -> Option<[f32; 2]> {
    device.graph.as_ref()?.canvas.as_ref()?.viewport_size
}

/// The detail stacked in a column: devices one under another. Returns the part the clip's
/// Clip / Devices switch was clicked to, if it was.
pub fn show_stack(
    ui: &mut Ui,
    detail: &Detail,
    selected: &[(TrackId, DeviceAt)],
    actions: &mut Vec<Action>,
    places: &mut Vec<EditorPlace>,
) -> Picked {
    let el = crate::kit::element::DETAIL.enter();
    let mut styled_ui = el.ui(ui);
    let ui = &mut *styled_ui;
    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, Sense::hover());
    let painter = ui.painter_at(area);
    // The area's own background, over the window's (#1233); what it shows goes in its content
    // box, inside its border and padding (#1336).
    let area = el.paint(&painter, area).content;
    match detail {
        Detail::Nothing => hint(&painter, area, "Select a track or a clip"),
        Detail::NoClip => hint(&painter, area, "No clip selected"),
        Detail::Devices(chain) => return chain_stack(ui, &painter, area, chain, selected, actions, places),
        Detail::Clip(info, chain) => {
            let (column, picked) = clip_properties(ui, &painter, area, info, true, None, actions);
            clip_for_readers(ui, column, info);
            let rest = Rect::from_min_max(Pos2::new(area.left(), column.bottom() + 1.0), area.max);
            // The chain is drawn under the clip's properties: its panels pick as they do with
            // the chain alone.
            let chain_picked = if rest.height() > 0.0 {
                chain_stack(ui, &painter, rest, chain, selected, actions, places)
            } else {
                Picked::default()
            };
            return Picked {
                showing: picked,
                clicked: chain_picked.clicked,
                pressed: chain_picked.pressed,
                content_height: None,
            };
        }
    }
    Picked::default()
}

/// The clip's properties column for a clip whose editor fills the rest of the detail area (the
/// piano roll): on the left in a row, on top when `stacked`. Returns the rest. With `midi` a MIDI
/// clip's panel shows its note tools beside its Clip part (› Note tools in
/// `docs/spec/ui-clip-editor.md`). With the rest, the part the Clip / Devices switch was clicked
/// to, if it was.
///
/// `el` is the clip editor's element, which the caller enters and keeps in scope while it draws
/// the editor in the rest, so they are in its box and its clip; `ui` is styled
/// by it.
pub fn show_clip_column(
    ui: &mut Ui,
    el: &crate::kit::element::Entered,
    info: &ClipInfo,
    stacked: bool,
    midi: Option<MidiTools<'_, '_>>,
    actions: &mut Vec<Action>,
) -> (Rect, Picked) {
    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, Sense::hover());
    let painter = ui.painter_at(area);
    // The area's own background, over the window's (#1233); the column and the editor go in its
    // content box, inside its border and padding (#1336).
    let area = el.paint(&painter, area).content;
    let (column, picked) = clip_properties(ui, &painter, area, info, stacked, midi, actions);
    clip_for_readers(ui, column, info);
    let rest = if stacked {
        Rect::from_min_max(Pos2::new(area.left(), column.bottom() + 1.0), area.max)
    } else {
        Rect::from_min_max(Pos2::new(column.right() + 1.0, area.top()), area.max)
    };
    (rest, Picked { showing: picked, ..Picked::default() })
}

thread_local! {
    /// While the stacked chain is drawn: a list shows one column, so a panel fits the column's
    /// width, and its chevron opens the rest down that column.
    static ONE_COLUMN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Sets [`ONE_COLUMN`] until it is dropped.
struct OneColumn;

impl OneColumn {
    fn new() -> Self {
        ONE_COLUMN.with(|c| c.set(true));
        Self
    }
}

impl Drop for OneColumn {
    fn drop(&mut self) {
        ONE_COLUMN.with(|c| c.set(false));
    }
}

/// A chain's devices one under another in `area`, each list in one column so the panel fits the
/// column; one with an embedded editor is as tall as it needs (the editor is cut off at the
/// column's right edge when it is wider).
fn chain_stack(
    ui: &mut Ui,
    painter: &egui::Painter,
    area: Rect,
    chain: &Chain,
    selected: &[(TrackId, DeviceAt)],
    actions: &mut Vec<Action>,
    places: &mut Vec<EditorPlace>,
) -> Picked {
    let (area, shown, ara_only) = with_ara_tabs(ui, painter, area, chain);
    let chain: &Chain = &shown;
    if chain.devices.is_empty() {
        hint(painter, area, &format!("No devices on {} yet", chain.name));
        return Picked::default();
    }
    // The column scrolls when its devices are taller than it, and nothing it draws leaves it. The
    // devices' height is the last frame's, the first frame's the column's own.
    let tall_id = Id::unique(("stack-chain-height", chain.track.0));
    let tall = ui.data(|d| d.get_temp::<f32>(tall_id)).unwrap_or(area.height()).max(area.height());
    let mut picked = Picked::default();
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        egui::ScrollArea::vertical().id_salt(("stack-chain", chain.track.0)).auto_shrink([false, false]).show_viewport(
            ui,
            |ui, _| {
                let content = Rect::from_min_size(ui.max_rect().min, Vec2::new(area.width(), tall));
                ui.allocate_rect(content, Sense::hover());
                let painter = ui.painter().clone();
                let (inner, used) =
                    chain_stack_in(ui, &painter, content, area, chain, selected, actions, places, ara_only);
                picked = inner;
                ui.data_mut(|d| d.insert_temp(tall_id, used));
            },
        );
    });
    picked
}

/// [`chain_stack`]'s devices in `area`, the column's whole height scrolled into place, of which
/// `visible` shows: those wholly outside it are measured, not drawn. Returns what was picked and
/// how tall the devices are.
#[allow(clippy::too_many_arguments)]
fn chain_stack_in(
    ui: &mut Ui,
    painter: &egui::Painter,
    area: Rect,
    visible: Rect,
    chain: &Chain,
    selected: &[(TrackId, DeviceAt)],
    actions: &mut Vec<Action>,
    places: &mut Vec<EditorPlace>,
    ara_only: bool,
) -> (Picked, f32) {
    let _one_column = OneColumn::new();
    let scale = ui.ctx().pixels_per_point();
    let mut picked = Picked::default();
    let mut y = area.top();
    let mut entries = Vec::new();
    flattened(ui, chain.track, &chain.devices, &mut entries);
    let limited: Vec<Option<DeviceBox>> = entries.iter().map(|d| limited_list(ui, chain.track, d)).collect();
    let entries: Vec<&DeviceBox> = entries.iter().zip(&limited).map(|(d, l)| l.as_ref().unwrap_or(d)).collect();
    let mut slots = Vec::new();
    for device in entries {
        crate::detail::macro_map::publish(ui.ctx(), chain.track, &device.at, &device.macros);
        // Folded (#1082): a strip across the stack, as tall as a header.
        if chain.collapsed.contains(&device.id) {
            let lit = selected.iter().any(|(t, at)| *t == chain.track && *at == device.at);
            let [top, _, bottom, _] = strip_element(device, lit).enter().insets();
            let rect = Rect::from_min_size(Pos2::new(area.left(), y), Vec2::new(area.width(), ROW + top + bottom));
            if device.at.top() {
                slots.push((device.index, rect));
            }
            y = rect.bottom() + 1.0;
            if rect.top() > visible.bottom() || rect.bottom() < visible.top() {
                continue;
            }
            let clicked = device_strip(ui, &painter.with_clip_rect(area), rect, chain.track, device, lit, actions);
            inside_group_mark(&painter.with_clip_rect(area), rect, &device.at);
            if clicked {
                picked.clicked = Some((chain.track, device.at.clone()));
            }
            if pressed_in(ui, rect.intersect(visible)) {
                picked.pressed = Some((chain.track, device.at.clone()));
            }
            continue;
        }
        if let Some(group) = &device.group {
            let lit = selected.iter().any(|(t, at)| *t == chain.track && *at == device.at);
            let insets = group_element(device, lit).enter().insets();
            let rect = Rect::from_min_size(
                Pos2::new(area.left(), y),
                Vec2::new(area.width(), group_height(ui, chain.track, device, group, insets)),
            );
            if device.at.top() {
                slots.push((device.index, rect));
            }
            y = rect.bottom() + 1.0;
            if rect.top() > visible.bottom() || rect.bottom() < visible.top() {
                continue;
            }
            let clicked =
                group_panel(ui, &painter.with_clip_rect(area), rect, chain.track, device, group, lit, actions);
            inside_group_mark(&painter.with_clip_rect(area), rect, &device.at);
            if clicked {
                picked.clicked = Some((chain.track, device.at.clone()));
            }
            if pressed_in(ui, rect.intersect(visible)) {
                picked.pressed = Some((chain.track, device.at.clone()));
            }
            continue;
        }
        let editor = device.plugin.as_ref().and_then(|p| p.editor_size(scale)).filter(|_| device.at.top());
        let lit = selected.iter().any(|(t, at)| *t == chain.track && *at == device.at);
        // The panel's border and padding round what it holds, as in a row (#1336): in the state
        // it is painted in.
        let [top, side_right, bottom, side_left] = crate::kit::element::DEVICE
            .id(&format!("device-{}", device.theme_id))
            .attr(crate::kit::element::Selected, lit)
            .attr(crate::kit::element::Muted, !device.enabled)
            .enter()
            .insets();
        let height = panel_height(device, editor);
        let height = top + bottom + sdk_viewport(device).map_or(height, |v| ROW + PAD * 2.0 + v[1]);
        let right = sdk_viewport(device)
            .map_or(area.right(), |v| (area.left() + side_left + side_right + v[0] + PAD * 2.0).min(area.right()));
        let rect = Rect::from_min_max(Pos2::new(area.left(), y), Pos2::new(right, y + height));
        if device.at.top() {
            slots.push((device.index, rect));
        }
        y = rect.bottom() + 1.0;
        if rect.top() > visible.bottom() || rect.bottom() < visible.top() {
            continue;
        }
        let (clicked, content) =
            device_panel(ui, &painter.with_clip_rect(area), rect, chain.track, device, lit, actions, &chain.nam);
        inside_group_mark(&painter.with_clip_rect(area), rect, &device.at);
        // Keep a device an earlier iteration clicked: the later panels were not clicked.
        if clicked {
            picked.clicked = Some((chain.track, device.at.clone()));
        }
        // A panel inside a group's comes after the group's: the innermost pressed one wins.
        if pressed_in(ui, rect.intersect(visible)) {
            picked.pressed = Some((chain.track, device.at.clone()));
        }
        if let Some(editor) = editor {
            let origin = Pos2::new(content.left() + PAD, content.top() + EDITOR_TOP);
            places.push(editor_place(ui, visible, content, editor, chain.track, device, origin));
        }
    }
    let host_floor = ara_only.then(|| chain.devices.iter().map(|d| d.index.saturating_add(1)).max().unwrap_or(0));
    let pass = ui.ctx().cumulative_pass_nr();
    let list = crate::interaction::drop::DeviceSlots {
        track: chain.track,
        area: visible,
        slots,
        vertical: true,
        pass,
        host_floor,
    };
    let carrying = ui.data(|d| d.get_temp::<(TrackId, usize)>(Id::unique(crate::interaction::drop::DEVICE_CARRYING)));
    if let Some((_, from)) = carrying.filter(|(track, _)| *track == chain.track)
        && let Some(pointer) = ui.ctx().pointer_latest_pos().filter(|p| visible.contains(*p))
        && let Some(to) = list.at_from(pointer, from)
        && to != from
        && to != from + 1
        && let Some((_, last)) = list.slots.last()
    {
        let y = list.slots.iter().find(|(i, _)| *i == to).map_or(last.bottom(), |(_, rect)| rect.top());
        let color = crate::kit::element::DROP_TARGET.attribute("kind", "insert").look().color();
        painter.with_clip_rect(visible).hline(visible.x_range(), y, egui::Stroke::new(2.0, color));
    }
    crate::interaction::drop::note_device_slots(ui.ctx(), list);
    (picked, y - area.top())
}

/// Where a plug-in's embedded editor of `editor` points goes under its line and button in the
/// device's `rect`, as the host takes it: in the window's own pixels, with the part of the
/// panel's `area` (and the device's box) that shows it; what falls outside is cut off.
fn editor_place(
    ui: &Ui,
    area: Rect,
    rect: Rect,
    editor: Vec2,
    track: TrackId,
    device: &DeviceBox,
    origin: Pos2,
) -> EditorPlace {
    let scale = ui.ctx().pixels_per_point();
    let shown = Rect::from_min_size(origin, editor).intersect(rect).intersect(area);
    let pixel = |value: f32| (value * scale).round() as i32;
    let span = |from: f32, to: f32| u32::try_from(pixel(to).saturating_sub(pixel(from))).unwrap_or(0);
    let placement = if shown.is_negative() || shown.width() <= 0.0 || shown.height() <= 0.0 {
        Placement::HIDDEN
    } else {
        Placement {
            x: pixel(origin.x),
            y: pixel(origin.y),
            clip_x: pixel(shown.left()),
            clip_y: pixel(shown.top()),
            clip_width: span(shown.left(), shown.right()),
            clip_height: span(shown.top(), shown.bottom()),
            menus: [[0; 4]; 4],
        }
    };
    // The editor takes the panel's room under its header, when it can be resized (#689).
    let room = Vec2::new(rect.right() - PAD - origin.x, rect.bottom() - PAD - origin.y);
    let fit = (room.x >= 1.0 && room.y >= 1.0).then(|| (span(0.0, room.x), span(0.0, room.y)));
    EditorPlace { track, device: device.index, placement, fit }
}

/// A plug-in device's button under its state line: opens or closes its editor while it runs,
/// restarts it after a crash. A click adds the command to `actions`.
fn plugin_button(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    track: TrackId,
    device: &DeviceBox,
    actions: &mut Vec<Action>,
) {
    let Some((label, command)) = device.plugin.as_ref().and_then(PluginBox::button) else { return };
    // A Faust device has no plug-in editor: its source is what it edits.
    let (label, command) = if device.faust && command == "device.openEditor" {
        ("Edit source", "ui.editFaustSource")
    } else {
        (label, command)
    };
    let top = rect.top() + ROW + PAD + PARAM_ROW + PAD / 2.0;
    let button = Rect::from_min_size(Pos2::new(rect.left() + PAD, top), Vec2::new(BUTTON_WIDTH, BUTTON_HEIGHT));
    if button.bottom() > rect.bottom() || !painter.clip_rect().intersects(button) {
        return;
    }
    let response = widgets::button_area(
        ui,
        button,
        egui::Id::unique(("plugin-button", track.0, &device.at)),
        format!("{label} {}", device.name),
    );
    push_button(ui, painter, button, "plugin-button", &response, label);
    if response.clicked() {
        actions.push(Action::new(command, json!({ "track": track.0, "device": device.at.value() })));
    }
}

/// Native editors sit above egui. Reserve the popup bounds in the same pixels
/// as the placement without changing the size requested from the plug-in.
pub(crate) fn make_room_for_menus(ctx: &egui::Context, places: &mut [EditorPlace]) {
    if places.is_empty() {
        return;
    }
    // Visible area ids also include the previous pass. Only a frame actually painted in
    // this pass may cover an editor. Tooltips and explicitly opened lists need no popup id.
    let scale = ctx.pixels_per_point();
    let declared = crate::kit::floating::declared(ctx);
    let layers = ctx.memory(|memory| memory.areas().visible_layer_ids());
    let mut bounds = ctx.graphics(|graphics| {
        layers
            .into_iter()
            .filter_map(|layer| {
                if !matches!(layer.order, egui::Order::Foreground | egui::Order::Tooltip)
                    || matches!(declared.get(&layer.id), Some(crate::kit::floating::Kind::Own))
                {
                    return None;
                }
                let (_, frame) = crate::kit::floating::find_frame(graphics.get(layer)?)?;
                Some(Rect::from_min_max(frame.rect.min * scale, frame.rect.max * scale))
            })
            .collect::<Vec<_>>()
    });
    // The rectangular fallback is order-sensitive. Clip larger surfaces first.
    bounds.sort_by(|a, b| {
        b.area().total_cmp(&a.area()).then(a.left().total_cmp(&b.left())).then(a.top().total_cmp(&b.top()))
    });
    for rect in bounds {
        for place in &mut *places {
            clip_for_menu(&mut place.placement, rect);
        }
    }
    for place in places {
        settle_menus(&mut place.placement);
    }
}

/// The menus in one order, whatever order egui lists its layers in: a frame that lists them
/// the other way round is then the same placement, and the host is not told it again.
fn settle_menus(p: &mut Placement) {
    p.menus.sort_by_key(|r| (*r == [0; 4], *r));
}

fn clip_for_menu(p: &mut Placement, menu: Rect) {
    let visible = Rect::from_min_size(
        Pos2::new(p.clip_x as f32, p.clip_y as f32),
        Vec2::new(p.clip_width as f32, p.clip_height as f32),
    );
    if !menu.intersects(visible) {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let Some(slot) = p.menus.iter_mut().find(|r| **r == [0; 4]) else {
            // A deeper submenu than the native region can hold must still be clickable.
            p.clip_width = 0;
            p.clip_height = 0;
            return;
        };
        let r = visible.intersect(menu).translate(-visible.min.to_vec2());
        if r.is_positive() {
            *slot =
                [r.left().floor() as u16, r.top().floor() as u16, r.right().ceil() as u16, r.bottom().ceil() as u16];
        }
    }
    #[cfg(not(target_os = "windows"))]
    clip_rectangular_view(p, visible, menu);
}

#[cfg(not(target_os = "windows"))]
fn clip_rectangular_view(p: &mut Placement, visible: Rect, menu: Rect) {
    // Keep the largest unobstructed
    // part, including when a submenu extends all the way down the right edge.
    let overlap = visible.intersect(menu);
    let mut best = visible.with_max_y(overlap.top());
    for candidate in
        [visible.with_min_y(overlap.bottom()), visible.with_max_x(overlap.left()), visible.with_min_x(overlap.right())]
    {
        if candidate.area() > best.area() {
            best = candidate;
        }
    }
    p.clip_x = best.left().ceil() as i32;
    p.clip_y = best.top().ceil() as i32;
    p.clip_width = (best.right().floor() - p.clip_x as f32) as u32;
    p.clip_height = (best.bottom().floor() - p.clip_y as f32) as u32;
}

/// Keep placing the live editor at its last reported size. Give a slow view
/// time to finish layout before asking again. Fixed sizes may never reply.
#[derive(Clone, Copy, Default)]
struct AraResize {
    pending: Option<(Vec2, f64)>,
}

impl AraResize {
    fn allow_fit(&mut self, dragging: bool, size: Vec2, time: f64) -> bool {
        if !dragging {
            self.pending = None;
            return true;
        }
        if let Some((before, sent)) = self.pending {
            let interval = if before == size { 0.1 } else { 1.0 / 30.0 };
            if time - sent < interval {
                return false;
            }
        }
        self.pending = Some((size, time));
        true
    }
}

/// The Clip part of an audio clip on a track whose plug-in edits clips (ARA, ADR 0033): the
/// plug-in's editor in `area`, where a MIDI clip has its piano roll. Embedded, it lands there
/// (`places`); in a window of its own, or closed, the area says so with a button to open or
/// close it. `device` is the plug-in's index in `chain`.
pub fn show_ara_editor(
    ui: &mut Ui,
    area: Rect,
    chain: &Chain,
    device: usize,
    actions: &mut Vec<Action>,
    places: &mut Vec<EditorPlace>,
) {
    ui.allocate_rect(area, Sense::hover());
    // On the detail area's own background.
    let painter = ui.painter_at(area);
    // A clip host is not among the chain's devices (#990): its editor is found among the hosts.
    let found = chain.devices.iter().find(|d| d.index == device && d.at.top());
    let Some(device) = found.or_else(|| chain.hosts.iter().find(|h| h.index == device)) else { return };
    let Some(plugin) = &device.plugin else { return };
    let response = ui.interact(area, egui::Id::unique(("ara-editor", chain.track.0)), Sense::hover());
    let label = format!("Clip editor {}", device.name);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, &label));
    let track = chain.track;
    let device_params = json!({ "track": track.0, "device": device.index });
    // Embedded: a row with Float above the editor, which takes it out to a window of its own.
    if matches!(plugin.state, PluginState::Running)
        && let Some(size) = plugin.editor_size(ui.ctx().pixels_per_point())
    {
        let float = Rect::from_min_size(area.min + Vec2::splat(PAD), Vec2::new(BUTTON_WIDTH, BUTTON_HEIGHT));
        let params = json!({ "track": track.0, "device": device.index, "float": true });
        ara_button(
            ui,
            &painter,
            float,
            (track, "float"),
            "Float",
            &device.name,
            Action::new("view.araFloat", params),
            actions,
        );
        // At the row's right end the ×, which hides the editor, as the piano roll's does. It only
        // hides it: the plug-in keeps the clip and its edits, which the tooltip says, as an ×
        // reads as closing.
        let hide =
            Rect::from_min_size(Pos2::new(area.right() - PAD - BUTTON_HEIGHT, float.top()), Vec2::splat(BUTTON_HEIGHT));
        let response =
            crate::kit::widgets::button_area(ui, hide, egui::Id::unique(("ara-hide", track.0)), "Hide editor")
                .on_hover_text(format!(
                    "Hide editor: {} keeps the clip and its edits; select the clip to show it again",
                    device.name
                ));
        // `piano-tool#piano-hide`, as the piano roll's own ×.
        let el = crate::kit::element::PIANO_TOOL
            .id("piano-hide")
            .attribute("kind", "piano-hide")
            .response(&response)
            .enter();
        let fill = crate::kit::motion::mix(
            crate::detail::fill_of("control"),
            el.look_hovered(true).background(),
            crate::kit::widgets::hover(ui, &response),
        );
        el.paint_with(&painter, hide, crate::kit::element::Native { radius: 0.0, fill });
        let ink = el.color();
        crate::interaction::toolbar::IconButton::Hide.draw(&painter, hide, ink, 1.0);
        drop(el);
        if response.clicked() {
            actions.push(Action::new("view.editor", json!({})));
        }
        if area.width() > BUTTON_WIDTH * 2.0 + 5.0 * PAD + BUTTON_HEIGHT {
            let resize = float.translate(Vec2::new(BUTTON_WIDTH + PAD, 0.0));
            let label = if area.height() < 600.0 { "Enlarge" } else { "Compact" };
            ara_button(
                ui,
                &painter,
                resize,
                (track, "size"),
                label,
                &device.name,
                Action::new("view.araSize", json!({"large":area.height()<600.0})),
                actions,
            );
        }
        let room = Rect::from_min_max(Pos2::new(area.left() + PAD, float.bottom() + PAD), area.max - Vec2::splat(PAD));
        // Editors which enforce an aspect ratio leave space beside the native window.
        // Center that window without feeding its narrower width back into the next fit.
        let origin = Pos2::new(room.left() + ((room.width() - size.x) * 0.5).max(0.0), room.top());
        let rect = Rect::from_min_size(origin, size);
        let mut place = editor_place(ui, area, rect.expand(PAD), size, track, device, rect.min);
        // The editor is asked to take the room under Float, as a piano roll fills it.
        let scale = ui.ctx().pixels_per_point();
        let pixels = |points: f32| (points * scale).max(0.0).round() as u32;
        let fit = (pixels(room.width()), pixels(room.height()));
        place.fit = Some(fit);
        let dragging = ui.ctx().dragged_id() == Some(Id::unique("detail-splitter"));
        let key = Id::unique(("ara-resize", track.0, device.index));
        let now = ui.input(|i| i.time);
        if !ui.data_mut(|d| d.get_temp_mut_or_default::<AraResize>(key).allow_fit(dragging, size, now)) {
            place.fit = None;
        }
        places.push(place);
        return;
    }
    let mut buttons = Vec::new();
    let text = match plugin.state {
        PluginState::Running if plugin.editor_open => {
            let params = json!({ "track": track.0, "device": device.index, "float": false });
            buttons.push(("Dock", Action::new("view.araFloat", params)));
            buttons.push(("Close editor", Action::new("device.closeEditor", device_params)));
            format!("{} is open in a window of its own", device.name)
        }
        PluginState::Running => {
            buttons.push(("Open editor", Action::new("device.openEditor", device_params)));
            format!("Open {} to edit this clip", device.name)
        }
        PluginState::Crashed => {
            buttons.push(("Restart", Action::new("device.restart", device_params)));
            format!("{}: {}", device.name, plugin.line)
        }
        _ => format!("{}: {}", device.name, plugin.line),
    };
    let center = area.center();
    painter.text(
        center - Vec2::new(0.0, BUTTON_HEIGHT),
        Align2::CENTER_CENTER,
        text,
        theme::ui_font(theme::TEXT),
        hint_ink(),
    );
    let count = buttons.len() as f32;
    let width = count * BUTTON_WIDTH + (count - 1.0).max(0.0) * PAD;
    for (index, (label, action)) in buttons.into_iter().enumerate() {
        let left = center.x - width / 2.0 + index as f32 * (BUTTON_WIDTH + PAD);
        let rect = Rect::from_min_size(Pos2::new(left, center.y + PAD / 2.0), Vec2::new(BUTTON_WIDTH, BUTTON_HEIGHT));
        ara_button(ui, &painter, rect, (track, label), label, &device.name, action, actions);
    }
}

/// A button of the ARA editor's area: `label`, named with the plug-in for screen readers; a
/// click adds `action`.
#[allow(clippy::too_many_arguments, reason = "one button's place, names and action")]
fn ara_button(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: (TrackId, &str),
    label: &str,
    plugin: &str,
    action: Action,
    actions: &mut Vec<Action>,
) {
    let response =
        widgets::button_area(ui, rect, egui::Id::unique(("ara-button", id.0.0, id.1)), format!("{label} {plugin}"));
    push_button(ui, painter, rect, "ara-button", &response, label);
    if response.clicked() {
        actions.push(action);
    }
}

/// Names the clip's properties for screen readers and tests: "Clip Walk, scene 2".
fn clip_for_readers(ui: &Ui, rect: Rect, info: &ClipInfo) {
    let response = ui.interact(rect, egui::Id::unique("clip-properties"), Sense::hover());
    let label = if info.scene {
        format!("Clip {}, scene {}", info.name, info.start)
    } else {
        format!("Clip {}, start {}", info.name, info.start)
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &label));
}

/// The width of the slot after a chain's last panel that adds or takes a device.
const APPEND_SLOT: f32 = 24.0;

/// What the slot after a chain's last panel says for a pointer and what it is named for screen
/// readers.
const ADD_DEVICE_HINT: &str = "Add a device";

/// What the slot after a chain's last panel is called for screen readers and tests.
fn append_label(name: &str) -> String {
    format!("{ADD_DEVICE_HINT} to {name}")
}

/// The slot after a chain's last panel, `drop-target[kind="append"]`: its box as the sheet styles
/// it and a + in its `color`, named "Add a device to …" for screen readers with "Add a device"
/// as its pointer tooltip. A click opens quick add for this track with devices only; a drop
/// anywhere after the last panel lands at the chain's end, so the slot only shows where that is.
fn append_slot(ui: &Ui, painter: &egui::Painter, rect: Rect, track: TrackId, name: &str, actions: &mut Vec<Action>) {
    let response = ui.interact(rect, Id::unique(("chain-append", track.0)), Sense::click());
    let label = append_label(name);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let el =
        crate::kit::element::DROP_TARGET.attribute("kind", "append").pointer(response.hovered(), false, false).enter();
    let boxed = el.paint(painter, rect);
    let ink = el.look().color();
    let center = boxed.content.center();
    let arm = (boxed.content.width().min(boxed.content.height()) / 2.0 - 4.0).clamp(2.0, 6.0).round();
    let stroke = egui::Stroke::new(1.5, ink);
    painter.hline(egui::Rangef::new(center.x - arm, center.x + arm), center.y, stroke);
    painter.vline(center.x, egui::Rangef::new(center.y - arm, center.y + arm), stroke);
    drop(el);
    if response.clicked() {
        actions.push(Action::new("view.quickAdd", json!({ "track": track.0, "devices": true })));
    }
    response.on_hover_text(ADD_DEVICE_HINT);
}

fn hint(painter: &egui::Painter, area: Rect, text: &str) {
    painter.text(area.center(), Align2::CENTER_CENTER, text, theme::ui_font(theme::TEXT), hint_ink());
}

/// The hover text of a device's panel: over its title, `Preset of <device>` when a preset named
/// it, else `rest`. Where `rest` is the only hint the panel shows (`keep_rest`), it stays under
/// the preset line.
fn panel_tooltip(ui: &Ui, title: Rect, device: &DeviceBox, renaming: bool, rest: &str, keep_rest: bool) -> String {
    let over_title = !renaming && ui.ctx().pointer_hover_pos().is_some_and(|p| title.contains(p));
    match (over_title, device.preset_of.as_deref()) {
        (true, Some(origin)) if keep_rest => format!("Preset of {origin}\n{rest}"),
        (true, Some(origin)) => format!("Preset of {origin}"),
        _ => rest.to_owned(),
    }
}

/// The hint a device panel shows on hover, outside its title.
const PANEL_HINT: &str = "Right-click for the device's menu; drag onto another track to move it there, Ctrl to copy it";

/// A device's on switch in its header, `on` while it runs: a power symbol (a ring open at the
/// top, a stroke down into it), drawn in `bright` (the header's `color`) while on, else in `dim`.
/// It is `button#control-device-on`, `[checked]` while on, and a theme's rule that reaches it, one
/// for every `button` as well as one for the switch, beats that look (#1448): its
/// `background-color` colors it while on, its `border-color` while off.
pub(crate) fn device_switch(
    painter: &egui::Painter,
    switch: Rect,
    response: &egui::Response,
    on: bool,
    (bright, dim): (egui::Color32, egui::Color32),
) {
    let own =
        crate::kit::element::BUTTON.id("device-on").response(response).attr(crate::kit::element::Checked, on).enter();
    let ink = if on {
        own.look().themed(crate::kit::element::Paint::Background).unwrap_or(bright)
    } else {
        own.look().themed(crate::kit::element::Paint::Border).unwrap_or(dim)
    };
    paint_power(painter, switch, ink);
}

/// The power symbol in `rect`, in `ink`: a ring open at the top and a stroke from the top down
/// into its middle.
pub(crate) fn paint_power(painter: &egui::Painter, rect: Rect, ink: egui::Color32) {
    let center = rect.center();
    let radius = (rect.width().min(rect.height()) / 2.0 - 0.75).max(1.0);
    let stroke = egui::Stroke::new(1.4, ink);
    // The ring, but for 80 degrees around the top (straight up is -90 degrees, y down).
    let (gap, steps) = (40f32.to_radians(), 24);
    let (from, to) = (-std::f32::consts::FRAC_PI_2 + gap, 3.0 * std::f32::consts::FRAC_PI_2 - gap);
    let ring: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let angle = from + (to - from) * i as f32 / steps as f32;
            center + radius * Vec2::new(angle.cos(), angle.sin())
        })
        .collect();
    painter.add(egui::Shape::line(ring, stroke));
    painter.line_segment([Pos2::new(center.x, center.y - radius - 0.5), Pos2::new(center.x, center.y)], stroke);
}

/// Whether the primary button went down this frame inside `rect` (a device panel's, as shown),
/// whatever control under it takes the press. Only a press on the panel's own layer counts: one
/// on a menu or popup over the panel leaves the picks alone.
fn pressed_in(ui: &Ui, rect: Rect) -> bool {
    ui.input(|i| i.pointer.primary_pressed()) && ui.rect_contains_pointer(rect)
}

/// One device: a header with its on switch and name, then its parameters, one per row. Returns
/// whether it was clicked, and its content box (inside its border and padding, #1336), where a
/// plug-in's embedded editor goes.
#[allow(clippy::too_many_arguments)]
fn device_panel(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    track: TrackId,
    device: &DeviceBox,
    selected: bool,
    actions: &mut Vec<Action>,
    nam: &crate::detail::device_widgets::Lists,
) -> (bool, Rect) {
    // The panel answers a right-click with its menu; the menu stays open on a click inside, so
    // the preset name's field and button live here (the slot menu does the same). Its label is
    // the screen-reader and test name the chain drew for it before. A click selects the device,
    // so the Delete key takes it off the track.
    let panel = ui.interact(rect, Id::unique(("device-panel", track.0, &device.at)), Sense::click_and_drag());
    if panel.drag_started_by(egui::PointerButton::Primary) && device.at.top() {
        crate::interaction::drop::start_device_carry(ui.ctx(), track, device.index);
    }
    panel.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Device {}", device.name)));
    let clicked = panel.clicked();
    egui::Popup::context_menu(&panel).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        menus::device_menu(
            ui,
            track,
            &device.at,
            device.group.as_ref().map(|g| g.branches.len()),
            device.is_builtin,
            device.theme_id == "instrument",
            device.faust,
            &device.name,
            device.sidechain.as_ref(),
            actions,
        )
    });
    // `device` styles every device's panel and `#device-compressor` (a built-in device's id)
    // one kind of them; `device-header` its header row. Everything inside (`device-control`,
    // the generated parameter list's widgets) is in that scope.
    let device_id = format!("device-{}", device.theme_id);
    let device_style = crate::kit::element::DEVICE
        .id(&device_id)
        .attr(crate::kit::element::Selected, selected)
        .attr(crate::kit::element::Muted, !device.enabled)
        .enter();
    // A list keeps a compact panel's width unless the theme sizes the panel (`device { width }`).
    let themed_width = device_style.style().is_some_and(|c| c.width.is_some());
    let mut styled_ui = device_style.ui(ui);
    let ui = &mut *styled_ui;
    // What the panel holds goes in its content box, inside its border and padding (#1336).
    let panel_box = rect;
    let rect = device_style
        .paint_with(
            painter,
            rect,
            crate::kit::element::Native { radius: 0.0, fill: crate::detail::detail_fill("panel") },
        )
        .content;
    // The selection outline, over everything the panel draws — on every path out of here. Along
    // the panel's edge, its whole box, as an outline goes round the border box: once the box is
    // closed, so a panel that hides its overflow does not cut it at its padding box.
    let outline = |painter: &egui::Painter| {
        if selected {
            device_style.close_box();
            // `device[selected]`'s `accent-color`.
            let edge = device_style.accent();
            painter.rect_stroke(panel_box, 1.0, theme::hairline(edge), egui::StrokeKind::Inside);
        }
    };
    let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), ROW));
    // A double-click on the header folds the device to a strip (#1082); one on a control in it
    // (the switch, a button) or anywhere else in the panel does what it did.
    if panel.double_clicked() && panel.interact_pointer_pos().is_some_and(|p| header.contains(p)) {
        actions.push(Action::new(
            "device.setCollapsed",
            json!({ "track": track.0, "device": device.at.value(), "collapsed": true }),
        ));
    }
    // `device-header`, in scope while its switch, name and buttons are drawn: its `color` is the
    // name's and its buttons' under the pointer, `label[kind="hint"]` the dim ones.
    let header_el = crate::kit::element::DEVICE_HEADER.enter();
    header_el.paint_with(painter, header, crate::kit::element::Native { radius: 0.0, fill: header_el.background() });
    let (bright, dim) = (header_el.color(), hint_ink());
    let header_fill = header_el.background();
    let switch = Rect::from_min_size(
        Pos2::new(header.left() + PAD, header.center().y - ON_SWITCH / 2.0),
        Vec2::splat(ON_SWITCH),
    );
    // The switch bypasses the device: off, the sound passes through untouched. It says which
    // way a click goes, and answers for itself to screen readers and tests.
    let bypass = ui.interact(switch, Id::unique(("device-bypass", track.0, &device.at)), Sense::click()).on_hover_text(
        if device.enabled { format!("Bypass {}", device.name) } else { format!("Enable {}", device.name) },
    );
    bypass.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            true,
            if device.enabled { format!("Bypass {}", device.name) } else { format!("Enable {}", device.name) },
        )
    });
    if bypass.clicked() {
        actions.push(Action::new(
            "device.setEnabled",
            json!({ "track": track.0, "device": device.at.value(), "enabled": !device.enabled }),
        ));
    }
    device_switch(painter, switch, &bypass, device.enabled, (bright, dim));
    // Beside the switch, on a panel with more parameters than its columns show: opens the rest.
    let fold_id = list_fold_id(ui, track, &device.at);
    let mut name_left = switch.right() + PAD;
    if let Some(fold) = ui.data(|d| d.get_temp::<ListFold>(fold_id)) {
        let at = Rect::from_center_size(Pos2::new(switch.right() + 9.0, header.center().y), Vec2::splat(12.0));
        name_left = at.right() + 2.0;
        let label =
            if fold.open { "Show fewer parameters".to_owned() } else { format!("Show {} more parameters", fold.more) };
        let chevron = ui.interact(at, fold_id.with("chevron"), Sense::click()).on_hover_text(label.clone());
        chevron.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
        if chevron.clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(fold_id, ListFold { open: !fold.open, ..fold }));
        }
        let ink = if chevron.hovered() { bright } else { dim };
        widgets::chevron(painter, at.center(), fold.open, ink);
    }
    // Off, the name is the header's own `color` (`device[muted] device-header`), else dim.
    let name_color = if device.enabled { bright } else { header_el.own_color_or(dim) };
    // The X at the header's right end removes the device, as Remove device in its menu does.
    let close = Rect::from_center_size(Pos2::new(header.right() - PAD - 6.0, header.center().y), Vec2::splat(12.0));
    let remove = ui
        .interact(close, Id::unique(("device-remove", track.0, &device.at)), Sense::click())
        .on_hover_text(format!("Remove {}", device.name));
    remove.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove {}", device.name)));
    if remove.clicked() {
        actions.push(Action::new("device.remove", json!({ "track": track.0, "device": device.at.value() })));
    }
    let cross = if remove.hovered() { bright } else { dim };
    let arm = 3.5;
    painter.line_segment(
        [close.center() + Vec2::new(-arm, -arm), close.center() + Vec2::new(arm, arm)],
        egui::Stroke::new(1.2, cross),
    );
    painter.line_segment(
        [close.center() + Vec2::new(-arm, arm), close.center() + Vec2::new(arm, -arm)],
        egui::Stroke::new(1.2, cross),
    );
    let mut kind_right = close.left() - 4.0;
    // A device with an expanded panel has a button for it beside its X (ADR 0021 › Amendment:
    // device panels, 6); a second click closes it again.
    if device.graph.as_ref().is_some_and(|g| g.expanded.is_some()) {
        let button = Rect::from_center_size(Pos2::new(kind_right - 6.0, header.center().y), Vec2::splat(12.0));
        kind_right = button.left() - 4.0;
        let open = expanded(ui.ctx()).is_some_and(|(t, at)| t == track && at == device.at);
        let label =
            if open { format!("Close {}'s expanded panel", device.name) } else { format!("Expand {}", device.name) };
        let response = widgets::button_area(ui, button, Id::unique(("device-expand", track.0, &device.at)), &label)
            .on_hover_text(&label);
        if response.clicked() {
            if open {
                crate::detail::device_mapping::exit(ui.ctx(), track, &device.at);
                close_expanded(ui.ctx());
            } else {
                open_expanded(ui.ctx(), track, device.at.clone());
            }
        }
        let ink = if response.hovered() || open { bright } else { dim };
        // Two corners pointing out: the panel grows.
        let r = button.shrink(2.0);
        for (corner, x, y) in [(r.right_top(), -1.0, 1.0), (r.left_bottom(), 1.0, -1.0)] {
            painter.line_segment([corner, corner + Vec2::new(4.0 * x, 0.0)], egui::Stroke::new(1.2, ink));
            painter.line_segment([corner, corner + Vec2::new(0.0, 4.0 * y)], egui::Stroke::new(1.2, ink));
        }
    }
    let expanded_here = expanded(ui.ctx()).is_some_and(|(t, at)| t == track && at == device.at);
    if !device.map_candidates.is_empty() && !expanded_here {
        let button =
            crate::detail::device_mapping::launch_button(ui, painter, kind_right, header.center().y, track, device);
        kind_right = button.left() - 4.0;
    }
    // A device that reads a key (sidechain) has a Sidechain button beside its X, and a chevron
    // beside that with the same choices as Sidechain in its menu (`docs/spec/sidechain.md` ›
    // Choosing a source). With a source chosen, the button switches the key on and off, keeping
    // the source; lit while the device reads it. Without one, it opens the choices too.
    if let Some(side) = &device.sidechain {
        let font = theme::ui_font(theme::TEXT_TINY);
        let at = device.at.value();
        let chevron = Rect::from_center_size(Pos2::new(kind_right - 5.0, header.center().y), Vec2::new(10.0, 12.0));
        // A dot before the word says whether the key is read: filled while on, a ring while off.
        const DOT: f32 = 8.0;
        let width = widgets::text_width(ui, "Sidechain", font.clone()) + 6.0 + DOT;
        let button =
            Rect::from_center_size(Pos2::new(chevron.left() - width / 2.0, header.center().y), Vec2::new(width, 12.0));
        kind_right = button.left() - 4.0;
        let on = side.key.as_ref().is_some_and(|k| k.enabled);
        let label = match &side.key {
            Some(key) => format!(
                "{} sidechain {}: {}, {}, {:+.1} dB",
                device.name,
                if key.enabled { "on" } else { "off" },
                key.name,
                menus::tap_label(key.tap).to_lowercase(),
                key.gain_db
            ),
            None => format!("{} sidechain: none", device.name),
        };
        let response = widgets::button_area(ui, button, Id::unique(("device-sidechain", track.0, &device.at)), &label)
            .on_hover_text(&label);
        let choices_label = format!("{} sidechain source", device.name);
        let choices = widgets::button_area(
            ui,
            chevron,
            Id::unique(("device-sidechain-source", track.0, &device.at)),
            &choices_label,
        )
        .on_hover_text(&choices_label);
        let ink = if on {
            header_el.accent()
        } else if response.hovered() {
            bright
        } else {
            dim
        };
        let dot = Pos2::new(button.left() + 3.0 + 2.5, button.center().y);
        if on {
            painter.circle_filled(dot, 2.5, ink);
        } else {
            painter.circle_stroke(dot, 2.5, egui::Stroke::new(1.0, ink));
        }
        painter.text(
            Pos2::new(button.center().x + DOT / 2.0, button.center().y),
            egui::Align2::CENTER_CENTER,
            "Sidechain",
            font,
            ink,
        );
        widgets::chevron(painter, chevron.center(), true, if choices.hovered() { bright } else { dim });
        if let Some(key) = &side.key
            && response.clicked()
        {
            actions.push(Action::new(
                "device.setKeyEnabled",
                json!({ "track": track.0, "device": at, "enabled": !key.enabled }),
            ));
        }
        egui::Popup::menu(&choices).show(|ui| menus::sidechain_choices(ui, track, &at, side, actions));
        if side.key.is_none() {
            egui::Popup::menu(&response).show(|ui| menus::sidechain_choices(ui, track, &at, side, actions));
        }
    }
    // A plug-in that edits clips over ARA has an ARA button beside its X (or its Sidechain), lit
    // while it is one of the track's clip hosts; a click switches it (`device.setAra`, ADR 0033 ›
    // Amendment: several ARA plug-ins on a track).
    if let Some(switch) = &device.ara {
        let font = theme::ui_font(theme::TEXT_TINY);
        const DOT: f32 = 8.0;
        let width = widgets::text_width(ui, "ARA", font.clone()) + 6.0 + DOT;
        let button =
            Rect::from_center_size(Pos2::new(kind_right - width / 2.0, header.center().y), Vec2::new(width, 12.0));
        kind_right = button.left() - 4.0;
        let label = if switch.host {
            format!("{} edits clips (ARA): click to make it an insert", device.name)
        } else if switch.has_state {
            format!(
                "Make {} edit clips (ARA); what it holds now (audio it took in as an insert) does not carry over",
                device.name
            )
        } else {
            format!("Make {} edit clips (ARA)", device.name)
        };
        let response = widgets::button_area(ui, button, Id::unique(("device-ara", track.0, &device.at)), &label)
            .on_hover_text(&label);
        let ink = if switch.host {
            header_el.accent()
        } else if response.hovered() {
            bright
        } else {
            dim
        };
        let dot = Pos2::new(button.left() + 3.0 + 2.5, button.center().y);
        if switch.host {
            painter.circle_filled(dot, 2.5, ink);
        } else {
            painter.circle_stroke(dot, 2.5, egui::Stroke::new(1.0, ink));
        }
        painter.text(
            Pos2::new(button.center().x + DOT / 2.0, button.center().y),
            egui::Align2::CENTER_CENTER,
            "ARA",
            font,
            ink,
        );
        if response.clicked() {
            actions.push(Action::new(
                "device.setAra",
                json!({ "track": track.0, "device": device.at.value(), "on": !switch.host }),
            ));
        }
    }
    if device.ara.as_ref().is_some_and(|switch| switch.host)
        && let Some(plugin) = &device.plugin
        && matches!(plugin.state, PluginState::Running)
    {
        let float = !plugin.editor_open || plugin.embedded.is_some();
        let text = if float { "Float" } else { "Dock" };
        let font = theme::ui_font(theme::TEXT_TINY);
        let width = widgets::text_width(ui, text, font.clone()) + 8.0;
        let button =
            Rect::from_center_size(Pos2::new(kind_right - width / 2.0, header.center().y), Vec2::new(width, 16.0));
        kind_right = button.left() - 4.0;
        let label = format!("{text} {}", device.name);
        let response = widgets::button_area(ui, button, Id::unique(("ara-window", track.0, device.index)), &label)
            .on_hover_text(&label);
        painter.text(
            button.center(),
            egui::Align2::CENTER_CENTER,
            text,
            font,
            if response.hovered() { bright } else { dim },
        );
        if response.clicked() {
            actions
                .push(Action::new("view.araFloat", json!({"track": track.0, "device": device.index, "float": float})));
        }
    }
    // A plug-in whose parameters its panel can list has Configure beside its name, left of
    // Sidechain: the dialog chooses which parameters the panel shows.
    if device.plugin.as_ref().is_some_and(PluginBox::can_configure) {
        let font = theme::ui_font(theme::TEXT_TINY);
        let width = widgets::text_width(ui, "Configure", font.clone()) + 6.0;
        let button =
            Rect::from_center_size(Pos2::new(kind_right - width / 2.0, header.center().y), Vec2::new(width, 12.0));
        if button.left() >= name_left + 40.0 {
            kind_right = button.left() - 4.0;
            let label = format!("Configure {} parameters", device.name);
            let response =
                widgets::button_area(ui, button, Id::unique(("device-configure", track.0, &device.at)), &label)
                    .on_hover_text(&label);
            let ink = if response.hovered() { bright } else { dim };
            widgets::text_in(painter, button, Align2::CENTER_CENTER, "Configure", font, ink);
            if response.clicked() {
                open_configure(ui.ctx(), track, device.at.clone(), device.id);
            }
        }
    }
    // On the ARA tab the header shows the count, with the full list on hover and for readers.
    let clips = device.ara.as_ref().filter(|s| s.host).map(|s| &s.clips);
    let count = clips.map(|list| match list.len() {
        0 => "No clips".to_string(),
        1 => "1 clip".to_string(),
        n => format!("{n} clips"),
    });
    let kind = count.as_deref().unwrap_or(&device.kind);
    let kind_width = widgets::text_width(ui, kind, theme::ui_font(theme::TEXT_TINY));
    // What a canvas's device widgets read: the device's own state (its name, whether it
    // runs, the file it is set) and, for a file-backing device, the folders' lists. While
    // parameter mapping is on, the compact panel mirrors the expanded map overlay in a darker accent.
    let mapping_active =
        !device.map_candidates.is_empty() && crate::detail::device_mapping::is_active(ui.ctx(), track, &device.at);
    let state = crate::detail::device_widgets::PanelState {
        name: device.name.clone(),
        device: device.id,
        enabled: device.enabled,
        file: device.file.as_deref().unwrap_or(""),
        lists: Some(nam),
        mapping: mapping_active.then_some(crate::detail::device_widgets::DeviceMapping {
            candidates: &device.map_candidates,
            mapped: &device.mapped_dials,
            compact: true,
        }),
        modulated: &device.modulated_params,
        lfo_slots: &device.lfo_slots,
        builtin: device.is_builtin.then_some(device.theme_id.as_str()),
        expanded: false,
    };
    // The header's controls are the device's, not inside its header element.
    drop(header_el);
    // A built-in's header controls sit left of its maker, and the name gives way to them.
    let strip = device.graph.as_ref().and_then(|graph| graph.header.as_ref().map(|strip| (graph, strip)));
    let mut name_right = kind_right - PAD - kind_width;
    // How far right a centered maker may reach: up to the controls beside the X, or up to a
    // built-in's header controls.
    let mut kind_limit = kind_right;
    if let Some((graph, strip)) = strip {
        let size = Vec2::new(strip.size[0], strip.size[1]);
        let left = (name_right - size.x).max(name_left + 120.0);
        let place = Rect::from_min_size(Pos2::new(left, header.center().y - size.y / 2.0), size);
        crate::detail::device_canvas::show(ui, place, strip, &state, &graph.parameters, track, &device.at, actions);
        name_right = place.left() - PAD;
        kind_limit = name_right;
    }
    // The maker in the middle of the header, where there is room for it beside the name and the
    // controls; at its right end, before them, where there is not.
    let centered = header.center().x - kind_width / 2.0;
    let (kind_left, name_right) = if centered >= name_left + PAD && centered + kind_width <= kind_limit {
        (centered, name_right.min(centered - PAD))
    } else {
        (kind_right - kind_width, name_right)
    };
    let name =
        Rect::from_min_max(Pos2::new(name_left, header.top()), Pos2::new(name_right.max(name_left), header.bottom()));
    let renaming = crate::app::renaming_device(ui.ctx(), track, &device.at);
    if !renaming {
        widgets::text_in(painter, name, Align2::LEFT_CENTER, &device.name, theme::ui_font(theme::TEXT), name_color);
    }
    crate::app::note_device_name(
        painter,
        track,
        &device.at,
        &device.name,
        (name, header_fill, name_color, theme::TEXT),
        true,
    );
    let _ = panel.on_hover_text(panel_tooltip(ui, name, device, renaming, PANEL_HINT, false));
    let kind_rect =
        Rect::from_min_max(Pos2::new(kind_left, header.top()), Pos2::new(kind_left + kind_width, header.bottom()));
    widgets::text_in(painter, kind_rect, Align2::RIGHT_CENTER, kind, theme::ui_font(theme::TEXT_TINY), dim);
    if let Some(list) = clips {
        let response = ui.interact(kind_rect, Id::unique(("ara-clips", track.0, &device.at)), Sense::hover());
        response.widget_info(|| {
            let label = if list.is_empty() {
                format!("{}: {kind}", device.name)
            } else {
                format!("{}: {kind} — {}", device.name, list.join(", "))
            };
            egui::WidgetInfo::labeled(egui::Role::Label, true, label)
        });
        if response.hovered() && !list.is_empty() {
            response.on_hover_text(list.join("\n"));
        }
    }

    let body = Rect::from_min_max(
        Pos2::new(rect.left() + PAD, header.bottom() + PAD),
        Pos2::new(rect.right() - PAD, rect.bottom() - PAD),
    );
    if let Some(plugin) = &device.plugin {
        // `label[kind="plugin-state"]`; a crash is `label[kind="error"]`.
        let color = match plugin.state {
            PluginState::Crashed => error_ink(),
            PluginState::Running => crate::kit::element::LABEL.attribute("kind", "plugin-state").look().color(),
            PluginState::Stopped | PluginState::Loading | PluginState::Missing => hint_ink(),
        };
        widgets::text_in(
            painter,
            Rect::from_min_size(body.min, Vec2::new(body.width(), PARAM_ROW)),
            Align2::LEFT_CENTER,
            &plugin.line,
            theme::ui_font(theme::TEXT_SMALL),
            color,
        );
        // Its generated list under its button, while its editor is not in the panel (#679).
        if plugin.embedded.is_none()
            && let Some(graph) = &device.graph
        {
            let list = Rect::from_min_max(Pos2::new(body.left(), rect.top() + EDITOR_TOP), body.max);
            if list.height() >= PARAM_ROW {
                graph_controls(
                    ui,
                    list,
                    graph,
                    &state,
                    list_height(device, graph),
                    track,
                    device,
                    themed_width,
                    actions,
                );
            }
        }
        // Its button in the panel's scope, so the panel's `overflow` cuts it and the outline
        // goes over it.
        plugin_button(ui, painter, rect, track, device, actions);
        outline(painter);
        return (clicked, rect);
    }
    if device.params.is_empty() && device.graph.is_none() {
        let text = if device.kind.starts_with("Not supported") {
            "Kept so the chain keeps its shape"
        } else {
            "No parameters"
        };
        widgets::text_in(
            painter,
            Rect::from_min_size(body.min, Vec2::new(body.width(), PARAM_ROW)),
            Align2::LEFT_CENTER,
            text,
            theme::ui_font(theme::TEXT_SMALL),
            hint_ink(),
        );
        outline(painter);
        return (clicked, rect);
    }
    if let Some(graph) = &device.graph {
        graph_controls(ui, body, graph, &state, list_height(device, graph), track, device, themed_width, actions);
        outline(painter);
        return (clicked, rect);
    }
    // A parameter's name, `label`, and its value, `value`: read once for every row.
    let (name_ink, value_ink) = (
        crate::kit::element::LABEL.attribute("kind", "parameter").look().color(),
        crate::kit::element::VALUE.attribute("kind", "parameter").look().color(),
    );
    for (index, (id, value)) in device.params.iter().enumerate() {
        let row = Rect::from_min_size(
            Pos2::new(body.left(), body.top() + index as f32 * PARAM_ROW),
            Vec2::new(body.width(), PARAM_ROW),
        );
        if row.bottom() > body.bottom() + 0.5 {
            break;
        }
        widgets::text_in(painter, row, Align2::LEFT_CENTER, id, theme::ui_font(theme::TEXT_SMALL), name_ink);
        widgets::text_in(painter, row, Align2::RIGHT_CENTER, value, theme::mono_font(theme::TEXT_SMALL), value_ink);
    }
    outline(painter);
    (clicked, rect)
}

#[cfg(test)]
#[path = "../../../device-sdk/examples/ui_controls.rs"]
mod styled_gallery;

#[cfg(test)]
#[path = "../../../device-sdk/examples/orbit_filter.rs"]
mod custom_panel;

/// The Devices view keeps its vertical switch but shares the clip editor's toolbar. The ARA tab
/// shows the track's clip-host panels in a row at the top (with their headers, counts and
/// controls), then the selected stage's toolbar and editor below. Returns the room left for the
/// toolbar and editor, and what the host panels picked.
pub(crate) fn ara_track_area(
    ui: &mut Ui,
    chain: &Chain,
    device: usize,
    selected: &[(TrackId, DeviceAt)],
    actions: &mut Vec<Action>,
    places: &mut Vec<EditorPlace>,
) -> (Rect, Picked) {
    let area = ui.available_rect_before_wrap();
    let painter = ui.painter_at(area);
    let (mut rest, shown, ara_only) = with_ara_tabs(ui, &painter, area, chain);
    let mut picked = Picked::default();
    if ara_only && !shown.devices.is_empty() {
        // The host panels are a compact row; their embedded editors stay in the selected
        // editor's place below (so a panel never places a second native window).
        let strip = Rect::from_min_max(
            rest.min,
            Pos2::new(rest.right(), (rest.top() + device_row_height()).min(rest.bottom())),
        );
        if strip.height() > 0.0 {
            picked = chain_panels_in(ui, &painter, strip, &shown, selected, actions, places, true, false);
            rest.set_top((strip.bottom() + 1.0).min(rest.bottom()));
        }
    }
    if rest.width() > 400.0
        && let Some(host) = chain.hosts.iter().find(|h| h.index == device)
    {
        let button = Rect::from_min_size(
            Pos2::new(rest.right() - PAD - BUTTON_WIDTH, rest.top() + PAD),
            Vec2::new(BUTTON_WIDTH, BUTTON_HEIGHT),
        );
        ara_button(
            ui,
            &painter,
            button,
            (chain.track, "insert"),
            "Use as insert",
            &host.name,
            Action::new("device.setAra", json!({"track":chain.track.0,"device":device,"on":false})),
            actions,
        );
        rest.set_right(button.left());
    }
    (rest, picked)
}

#[derive(Default)]
pub(crate) struct StageInfo {
    pub progress: Option<u8>,
    pub opening: Option<(String, String)>,
    pub cache: Option<(usize, String)>,
    pub activity: Option<(String, Option<f32>)>,
    pub live: Option<usize>,
    pub printed: Vec<usize>,
    pub preview: Option<usize>,
}

impl StageInfo {
    fn opening_label(&self) -> Option<String> {
        let (source, destination) = self.opening.as_ref()?;
        let phase = match self.progress? {
            u8::MAX => format!("Preparing {source}…"),
            100 => "Saving WAV…".into(),
            n => format!("Rendering {source} {n}%"),
        };
        Some(format!("Opening {destination} · {phase}"))
    }
}

/// The editor being viewed is independent of the last stage heard on the track.
pub(crate) fn show_ara_steps(
    ui: &Ui,
    mut area: Rect,
    (track, clip, current, bound): (TrackId, suhina_engine::model::ClipId, usize, bool),
    steps: &[(usize, String, bool)],
    info: &StageInfo,
    rendering: bool,
    actions: &mut Vec<Action>,
) -> Rect {
    if steps.is_empty() || area.height() < BUTTON_HEIGHT * 2.0 + PAD * 4.0 {
        return area;
    }
    let y = area.top() + PAD;
    let painter = ui.painter_at(area);
    let params = |device: usize| json!({"track":track.0,"clip":clip.0,"device":device});
    let opening = info.opening_label();
    let mut limit = if let Some(label) = opening {
        let font = theme::ui_font(theme::TEXT);
        let width = (widgets::text_width(ui, &label, font.clone()) + 24.0).min((area.width() * 0.72).max(0.0));
        let after_tabs = area.left() + PAD * 2.0 + 198.0 * steps.len() as f32;
        let left = after_tabs.min(area.right() - PAD - width);
        let rect = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, BUTTON_HEIGHT));
        let accent = crate::kit::element::CLIP_EDITOR.enter().accent();
        let response = ui.interact(rect, Id::unique(("ara-opening", track.0)), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &label));
        response.on_hover_text(&label);
        painter.rect_filled(rect, 3.0, accent.gamma_multiply(0.18));
        let paint = painter.with_clip_rect(rect);
        let text = rect.shrink2(Vec2::new(8.0, 0.0));
        widgets::text_in(&paint, text, Align2::LEFT_CENTER, &label, font, accent);
        let (start, end) = match info.progress {
            Some(n @ 0..=99) => (0.0, f32::from(n) / 100.0),
            _ => {
                let position = ui.input(|i| (i.time * 0.8).fract() as f32);
                (position * 1.25 - 0.25, position * 1.25)
            }
        };
        paint.hline(
            rect.left() + start * width..=rect.left() + end * width,
            rect.bottom() - 1.0,
            egui::Stroke::new(2.0, accent),
        );
        rect.left()
    } else {
        let render = Rect::from_min_size(Pos2::new(area.right() - PAD - 124.0, y), Vec2::new(124.0, BUTTON_HEIGHT));
        let progress;
        let label = if let Some(n) = info.progress {
            progress = match n {
                u8::MAX => "Preparing…".to_owned(),
                100 => "Saving WAV…".to_owned(),
                n => format!("Rendering {n}%"),
            };
            &progress
        } else if !bound {
            "No clips"
        } else if rendering {
            "Rendering…"
        } else {
            "Render this state"
        };
        let response = widgets::button_area(ui, render, egui::Id::unique(("ara-render", track.0)), label)
            .on_hover_text("Write this stage to a new WAV. The next editor keeps its place in the chain.");
        push_button(ui, &painter, render, "ara-button", &response, label);
        if bound && !rendering && response.clicked() {
            actions.push(Action::new("view.araRender", params(current)));
        }
        render.left()
    };
    if info.opening.is_none() && info.printed.contains(&current) && area.width() > 350.0 {
        let listen = Rect::from_min_size(Pos2::new(limit - 106.0, y), Vec2::new(102.0, BUTTON_HEIGHT));
        let active = info.preview == Some(current);
        let label = if active { "End preview" } else { "Listen live" };
        let response = widgets::button_area(ui, listen, Id::unique(("ara-listen", track.0)), label)
            .on_hover_text("Hear edits immediately without later stages. Render to update the next stage.");
        push_button(ui, &painter, listen, "ara-button", &response, label);
        if response.clicked() && !rendering {
            actions.push(Action::new("view.araListen", params(current)));
        }
        limit = listen.left();
    }
    let width = ((limit - area.left() - PAD * 2.0) / steps.len() as f32).clamp(1.0, 198.0);
    let order_key = Id::unique((
        "ara-tab-order",
        list_project(ui.ctx()),
        track.0,
        steps.iter().map(|(i, name, _)| (*i, name)).collect::<Vec<_>>(),
    ));
    let mut order = ui.data(|d| d.get_temp::<Vec<usize>>(order_key)).unwrap_or_else(|| (0..steps.len()).collect());
    let mut moved = None;
    for (slot, &i) in order.iter().enumerate() {
        let (device, name, stale) = &steps[i];
        let left = area.left() + PAD + slot as f32 * width;
        let rect = Rect::from_min_size(Pos2::new(left, y), Vec2::new((width - 3.0).max(0.0), BUTTON_HEIGHT));
        let printed = info.printed.contains(device);
        let state = if info.preview == Some(*device) {
            "Preview"
        } else if printed {
            "Rendered"
        } else if info.live == Some(*device) {
            if info.preview.is_some() { "Bypassed" } else { "Live" }
        } else {
            "Track"
        };
        let activity;
        let state = if let Some((plugin, p)) = &info.activity
            && plugin == name
        {
            activity = p.map_or_else(|| "Loading…".to_owned(), |v| format!("Analyzing {:.0}%", 100.0 * v));
            &activity
        } else if let Some((at, status)) = &info.cache
            && at == device
            && !rendering
        {
            activity = format!("{state} · {status}");
            &activity
        } else {
            state
        };
        let label = format!("{}  {}{} · {state}", i + 1, if *stale { "* " } else { "" }, name);
        let hint = if *stale {
            "Input changed. Render this stage to update its output."
        } else if printed {
            "The mix uses a WAV. Listen live to hear new edits, then render."
        } else {
            "Drag to arrange tabs. Numbers show processing order. Right-click for actions."
        };
        let response = ui.interact(rect, Id::unique(("ara-stage", track.0, *device)), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let response = response.on_hover_text(hint);
        push_button(ui, &painter, rect, "ara-button", &response, &label);
        if *device == current {
            painter.hline(
                rect.x_range(),
                rect.bottom(),
                egui::Stroke::new(2.0, crate::kit::element::CLIP_EDITOR.enter().accent()),
            );
        }
        if response.clicked() {
            actions.push(Action::new("view.araStage", params(*device)));
        }
        if (response.dragged() || response.drag_stopped())
            && let Some(p) = ui.input(|input| input.pointer.latest_pos())
        {
            let dest = (((p.x - area.left() - PAD) / width).floor() as usize).min(steps.len() - 1);
            let x = area.left() + PAD + (dest + usize::from(dest > slot)) as f32 * width;
            painter.vline(x, rect.y_range(), egui::Stroke::new(2.0, crate::kit::element::CLIP_EDITOR.enter().accent()));
            if response.drag_stopped() && area.expand(4.0).contains(p) && dest != slot {
                moved = Some((slot, dest));
            }
        }
        egui::Popup::context_menu(&response).align(egui::RectAlign::TOP_START).align_alternatives(&[]).show(|ui| {
            use crate::kit::menu;
            if menu::command(ui, menu::icons::WINDOW, "Open editor", None, true).clicked() {
                actions.push(Action::new("view.araStage", params(*device)));
                ui.close();
            }
            if menu::command(
                ui,
                menu::icons::AUDIO,
                "Render",
                None,
                !rendering && (printed || info.live == Some(*device)),
            )
            .clicked()
            {
                actions.push(Action::new("view.araRender", params(*device)));
                ui.close();
            }
            if printed
                && menu::command(
                    ui,
                    if info.preview == Some(*device) { menu::icons::MUTE } else { menu::icons::UNMUTE },
                    if info.preview == Some(*device) { "End preview" } else { "Listen live" },
                    None,
                    !rendering,
                )
                .clicked()
            {
                actions.push(Action::new("view.araStage", params(*device)));
                actions.push(Action::new("view.araListen", params(*device)));
                ui.close();
            }
            menu::separator(ui);
            menu::Entry::new("Delete from track").icon(menu::icons::DELETE).submenu(ui, |ui| {
                menu::hint(ui, "Removes this editor for all clips. Printed audio stays.");
                if menu::command(ui, menu::icons::DELETE, "Delete", None, !rendering).clicked() {
                    actions.push(Action::new("device.remove", json!({"track":track.0,"device":device})));
                    ui.close();
                }
            });
        });
    }
    if let Some((from, to)) = moved {
        let item = order.remove(from);
        order.insert(to, item);
        ui.data_mut(|d| d.insert_temp(order_key, order));
    }
    area.set_top(y + BUTTON_HEIGHT);
    area
}

#[cfg(test)]
#[path = "detail_view_tests.rs"]
mod tests;
