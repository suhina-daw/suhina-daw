// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Launcher view: tracks as columns, scenes as rows, scene launch on the right, the mixer
//! along the bottom (`docs/spec/ui-session-view.md`, sizes in `docs/design/components.md`).
//! It draws a [`TrackGrid`] and turns clicks into [`Action`]s; it never changes the project itself.

use std::collections::BTreeSet;

use egui::{Align2, Color32, Id, Pos2, Rect, Response, Sense, StrokeKind, Ui, Vec2};
use serde_json::json;
use suhina_engine::model::{MappingTarget, SceneId, TrackId};

use crate::interaction::color_picker;
use crate::interaction::drop::{DropProbe, DropTarget};
use crate::interaction::empty_space::empty_space;
use crate::interaction::grid::{Column, ColumnKind, Scene, SlotState, TrackGrid};
use crate::interaction::menus::{self, TrackMenu};
use crate::interaction::nesting::{self, Place};
use crate::kit::element::{Checked, DROP_TARGET, Muted, Playing, Queued, Selected};
use crate::kit::meter::{self, Meters};
use crate::kit::motion;
use crate::kit::theme::{self, PAD, ROW};
use crate::kit::widgets::{self, Action};

/// One row: a slot and the line under it.
fn slot_height() -> f32 {
    crate::kit::skin::current().session.slot_height.map_or(ROW, f32::from)
}
fn slot_pitch() -> f32 {
    slot_height() + 1.0
}
pub(super) fn header_height() -> f32 {
    crate::kit::skin::current().session.header_height.map_or(ROW, f32::from)
}
/// Width of a group header's fold arrow.
const FOLD_ARROW: f32 = 20.0;
/// Mark sizes inside a slot.
const CLIP_MARK: f32 = 10.0;
/// The part of a clip's slot that launches it: the mark and the padding around it.
const LAUNCH_WIDTH: f32 = PAD + CLIP_MARK + PAD;
const EMPTY_MARK: f32 = 3.0;
/// The play and stop glyph size in a scene row, where the glyph sits on the row's fill.
const SLOT_GLYPH: f32 = 4.5;
/// The band that takes the pointer to resize the mixer, either side of its top line.
const MIXER_EDGE: f32 = 3.0;

/// A click in a strip's device list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceEvent {
    /// Picked: alone, or with Ctrl (Cmd) added to the picks or taken out, or with Shift the run
    /// from the last one picked.
    Pick { track: TrackId, index: usize, add: bool, run: bool },
    /// Double-clicked: a plug-in's editor opens.
    Open { track: TrackId, index: usize, plugin: bool },
}

/// What the view keeps between frames: scrolling, the selection, and a value being dragged.
#[derive(Debug, Default)]
pub struct SessionViewState {
    pub scroll: Vec2,
    /// The selected track (its header was clicked, or a clip on it selected); the detail area
    /// shows its devices.
    pub selected: Option<TrackId>,
    /// The track headers selected (a click, Ctrl adds or takes one out, Shift takes the run
    /// between): the same selection the Arrangement's headers have, which the window copies in
    /// before each frame and back after it (#208). `selected` is the one the detail area shows.
    pub selected_tracks: Vec<TrackId>,
    /// The selected clip slot, its track and scene from 0: a click on the clip's name, a launch,
    /// or a click on an empty slot selected it. The detail area shows its clip; Ctrl+C and Ctrl+V
    /// act on it.
    pub selected_slot: Option<(TrackId, usize)>,
    /// The scenes selected (Ctrl adds one or takes it out, Shift takes the run from the one
    /// clicked before): what Delete deletes. Selecting a slot or a track clears them.
    pub selected_scenes: Vec<SceneId>,
    /// The scene clicked last, which a Shift+click selects from.
    scene_anchor: Option<SceneId>,
    /// Several clip slots selected at once (#1317): Ctrl adds a slot or takes it out, Shift takes
    /// the rectangle from the slot clicked before, and a drag from an empty slot draws one. Empty
    /// slots inside are part of it, so a block keeps its shape. Empty when one slot (or none) is
    /// selected; `selected_slot` is then the selection, and among several the one the detail
    /// area shows.
    pub selected_slots: Vec<(TrackId, usize)>,
    /// Where a Shift-click's rectangle starts: the slot clicked before it without Shift.
    slot_anchor: Option<(TrackId, usize)>,
    /// A rectangle being drawn over the slots from an empty one: where it began and where the
    /// pointer is now.
    slot_rect: Option<((TrackId, usize), (TrackId, usize))>,
    /// The tracks with clip slots as the view shows them, left to right: a rectangle's columns,
    /// its shadows' places and the `columns` its commands count across. A group's own column and
    /// a track folded away in a group are left out.
    slot_order: Vec<TrackId>,
    /// The slot of the clip being carried (dragged), which the window sets each frame: while it
    /// is over a slot, it (and the block of several selected slots it belongs to) is drawn as
    /// shadows where it would land.
    pub carried: Option<(TrackId, usize)>,
    /// A track's header (or a return's column) was the last thing clicked: Delete removes the
    /// track then (#690). A click on a slot takes it away.
    pub track_focus: bool,
    /// Something has been copied, so a slot's menu can paste it; the window says so each frame.
    pub can_paste: bool,
    /// Whole tracks have been copied, so a header's menu can paste them (#919); the window says
    /// so each frame.
    pub tracks_copied: bool,
    /// A clip slot whose drag started this frame (track, scene from 0): the window carries the
    /// clip from there (`docs/spec/ui-session-view.md` › Between the views).
    pub slot_drag: Option<(TrackId, usize)>,
    /// A clip slot a press is held on (track, scene from 0), before the pointer has moved
    /// enough for the drag to be decided: the view may switch under the held press (Tab), and
    /// the press then carries the clip like a drag does.
    pub pressed_slot: Option<(TrackId, usize)>,
    /// Launching a clip leaves the selection as it is (Settings › Session and mixer › Select on
    /// launch is off); by default a launch selects the clip.
    pub keep_selection_on_launch: bool,
    /// The middle button is held after being pressed over the view: the view follows the
    /// pointer both ways, as the Arrangement's does (#920).
    pub(crate) panning: bool,
    /// A track to scroll into view on the next frame: one just added or selected from the
    /// keyboard (#918).
    pub reveal: Option<TrackId>,
    /// The mixer strips show their I/O sections (the I/O button over Main's strip).
    pub show_io: bool,
    /// The strips leave out their Inserts, their Sends (the mixer's menu in the status bar).
    pub hide_inserts: bool,
    /// Every device in the strips' Inserts has its place in the chain, from 1, before its name.
    pub number_inserts: bool,
    pub hide_sends: bool,
    /// How wide the returns' columns and strips are, in points ([`column_width`]).
    pub return_width: f32,
    /// The Launcher view shows no mixer: its slots have the room.
    pub mixer_hidden: bool,
    /// The mixer's height from before the I/O button grew it ([`toggle_io`]), to go back to when
    /// the I/O sections are hidden again; `None` while the button has not changed it.
    pub io_restore: Option<f32>,
    /// How far the I/O sections are scrolled up, while the mixer is too low to show them whole.
    pub io_scroll: f32,
    /// A column header being dragged to move its track, and where it was let go.
    pub(super) track_drag: Option<nesting::TrackDrag>,
    pub(super) track_drop: Option<(nesting::TrackDrag, f32)>,
    pub(crate) drag: Option<(TrackId, Control, f64)>,
    /// Group tracks folded shut: their tracks' columns are hidden. The arrangement view's,
    /// copied in while this view shows.
    pub folded: BTreeSet<TrackId>,
    /// Where the mixer strip's pan and volume controls were drawn last frame: the wheel over one
    /// changes its value instead of scrolling the view.
    pub(crate) value_areas: Vec<Rect>,
    /// Lists that scroll with the wheel themselves (a strip's devices): the view leaves the wheel
    /// over them alone, with or without Alt.
    pub(crate) scroll_areas: Vec<Rect>,
    /// The volume as a knob beside the pan knob instead of a plain value
    /// (Settings › Launcher and mixer › Mixer controls).
    pub knobs: bool,
    /// A drag from the browser over the window: the view says which target is under the
    /// pointer (`docs/spec/browser.md` › Dragging into the project).
    pub drop: Option<DropProbe>,
    /// The engine's levels this frame, for the mixer's meters.
    pub meters: Meters,
    /// Keys that launch slots, scenes and stop buttons, and the mode that maps them.
    pub launch_keys: crate::session::launch_keys::LaunchKeys,
    /// The mixer's height in points (Settings keeps it; 0 is the default height). A drag of its
    /// top edge sets it when it ends; [`SessionViewState::mixer_dragged`] is the height meanwhile.
    pub mixer_height: f32,
    mixer_dragged: Option<f32>,
    /// The Arrangement view's mixer: its own height and how far it is scrolled.
    pub panel: crate::session::mixer_panel::PanelState,
    /// The strips' names stand in headers over them, as in the Arrangement view's mixer, so the
    /// strips leave out the names they show when tall. The view drawn sets it.
    pub(crate) named_above: bool,
    /// The fader's height the divider under the strips' device lists sets (Settings keeps it; 0
    /// is automatic), and the height while it is dragged.
    pub strip_fader: f32,
    pub(crate) strip_fader_dragged: Option<f32>,
    /// Some strip holds an audio input's block, so every strip keeps its room.
    pub(crate) reserve_input: bool,
    /// How far each strip's device list is scrolled.
    pub(crate) device_scroll: std::collections::BTreeMap<TrackId, f32>,
    /// The devices each strip's Inserts switch turned off, which it turns back on.
    pub(crate) inserts_off: std::collections::BTreeMap<TrackId, Vec<usize>>,
    /// Independent horizontal scroll for each strip’s send row.
    pub(crate) send_scroll: std::collections::BTreeMap<TrackId, f32>,
    /// The device row clicked last in a strip (track, device index): it stays lit.
    pub shown_device: Option<(TrackId, usize)>,
    /// The devices picked in the window (the strips' lists and the detail area's chain light the
    /// same ones); the window sets it before each frame.
    pub device_picks: Vec<(TrackId, crate::interaction::device_at::DeviceAt)>,
    /// The pick a strip's list was last scrolled to.
    pub pick_followed: Option<(TrackId, crate::interaction::device_at::DeviceAt)>,
    /// What a strip's device list was asked this frame, for the window to do.
    pub device_event: Option<DeviceEvent>,
    /// A strip's device row was clicked: the window opens the detail area on the track.
    pub open_detail: bool,
    /// A column's name or channel strip was double-clicked: the window shows that track's devices
    /// (`docs/spec/ui-clip-editor.md` › Where it opens).
    pub open_devices: Option<TrackId>,
    /// A double-click on an empty slot does nothing (Settings › Arrangement › Double-click makes a
    /// clip is off); by default it makes an empty clip of the track's kind.
    pub double_click_does_nothing: bool,
    /// A slot's clip was double-clicked: the window opens its editor (#916).
    pub clip_opened: bool,
    /// A click on a track that was not on a clip (its header, its strip, an empty slot): the
    /// window shows its devices (#950).
    pub devices_clicked: bool,
}

impl SessionViewState {
    /// What every strip lays itself out by, besides its own track.
    pub(crate) fn strips_shared(&self) -> crate::session::mixer_strip::Shared {
        crate::session::mixer_strip::Shared {
            reserve_input: self.reserve_input,
            fader: self.strip_fader_shown(),
            io: self.show_io,
            no_inserts: self.hide_inserts,
            no_sends: self.hide_sends,
            named_above: self.named_above,
        }
    }

    /// The fader's height the strips use: the divider's while it is dragged, else the saved one.
    pub(crate) fn strip_fader_shown(&self) -> f32 {
        self.strip_fader_dragged.unwrap_or(self.strip_fader)
    }

    /// The mixer's height being dragged to, and while no drag runs.
    pub fn mixer_dragged(&self) -> Option<f32> {
        self.mixer_dragged
    }

    /// Selects the clip slot at `scene` (from 0) on `track`, and the track with it.
    pub fn select_slot(&mut self, track: TrackId, scene: usize) {
        self.track_focus = false;
        self.selected_slot = Some((track, scene));
        self.selected_slots.clear();
        self.slot_anchor = Some((track, scene));
        self.selected = Some(track);
        self.selected_tracks = vec![track];
    }

    /// The scenes selected, unless a slot or a track's header was picked since.
    pub fn picked_scenes(&self) -> &[SceneId] {
        if self.selected_slot.is_some() || self.track_focus { &[] } else { &self.selected_scenes }
    }

    /// A click on the button of `scene`, one of `scenes` from the top down, with Ctrl (Cmd), which
    /// adds it to the scenes selected or takes it out, or with Shift, which selects the run from
    /// the scene clicked before it.
    fn click_scene(&mut self, scenes: &[Scene], scene: SceneId, modifiers: egui::Modifiers) {
        let place = |id: SceneId| scenes.iter().position(|s| s.id == id);
        if modifiers.shift {
            let from = self.scene_anchor.and_then(place);
            let Some(to) = place(scene) else { return };
            let from = from.unwrap_or(to);
            self.selected_scenes = scenes[from.min(to)..=from.max(to)].iter().map(|s| s.id).collect();
            self.scene_anchor.get_or_insert(scene);
        } else {
            match self.selected_scenes.iter().position(|id| *id == scene) {
                Some(at) => {
                    self.selected_scenes.remove(at);
                }
                None => self.selected_scenes.push(scene),
            }
            self.scene_anchor = Some(scene);
        }
        self.clear_slots();
        self.track_focus = false;
    }

    /// The slots selected: several (Ctrl, Shift, a rectangle), else the one selected slot.
    pub fn picked_slots(&self) -> Vec<(TrackId, usize)> {
        if self.selected_slots.len() > 1 {
            self.selected_slots.clone()
        } else {
            self.selected_slot.into_iter().collect()
        }
    }

    /// Whether the slot `key` is among the selected ones.
    pub fn slot_picked(&self, key: (TrackId, usize)) -> bool {
        self.selected_slot == Some(key) || self.selected_slots.contains(&key)
    }

    /// Whether `key` is one of several slots selected: a press on it keeps them all, so a drag
    /// from it carries them.
    fn in_several(&self, key: (TrackId, usize)) -> bool {
        self.selected_slots.len() > 1 && self.selected_slots.contains(&key)
    }

    /// A click on the slot `key`: Ctrl (Cmd) adds it to the slots selected or takes it out,
    /// Shift selects the rectangle from the slot clicked before it to this one, and a plain click
    /// selects it alone.
    fn click_slot(&mut self, key: (TrackId, usize), modifiers: egui::Modifiers) {
        if modifiers.shift {
            let from = self.slot_anchor.or(self.selected_slot).unwrap_or(key);
            self.select_rectangle(from, key);
        } else if modifiers.command {
            let mut picked = self.picked_slots();
            match picked.iter().position(|k| *k == key) {
                Some(at) => {
                    picked.remove(at);
                }
                None => picked.push(key),
            }
            self.track_focus = false;
            self.slot_anchor = Some(key);
            self.selected_slot = picked.last().copied();
            if let Some((track, _)) = self.selected_slot {
                self.selected = Some(track);
                self.selected_tracks = vec![track];
            }
            self.selected_slots = if picked.len() > 1 { picked } else { Vec::new() };
        } else {
            self.select_slot(key.0, key.1);
        }
    }

    /// Selects every slot of the rectangle between `from` and `to`, across the tracks as the
    /// view shows them and down the scenes; `to` is the one the detail area shows.
    fn select_rectangle(&mut self, from: (TrackId, usize), to: (TrackId, usize)) {
        let place = |track: TrackId| self.slot_order.iter().position(|t| *t == track);
        let (Some(a), Some(b)) = (place(from.0), place(to.0)) else {
            self.select_slot(to.0, to.1);
            return;
        };
        let (left, right) = (a.min(b), a.max(b));
        let (top, bottom) = (from.1.min(to.1), from.1.max(to.1));
        let block: Vec<(TrackId, usize)> = self.slot_order[left..=right]
            .iter()
            .flat_map(|track| (top..=bottom).map(move |scene| (*track, scene)))
            .collect();
        self.track_focus = false;
        self.selected_slot = Some(to);
        self.selected = Some(to.0);
        self.selected_tracks = vec![to.0];
        self.selected_slots = if block.len() > 1 { block } else { Vec::new() };
    }

    /// The tracks a block of slots is counted across, as the view shows them: the `columns` the
    /// block commands take.
    pub fn slot_columns(&self) -> &[TrackId] {
        &self.slot_order
    }

    /// Adds [`Self::slot_columns`] to a block command's `params` as its `columns`, once the view
    /// has been drawn and has them; before, the command counts every track with slots.
    pub(crate) fn add_slot_columns(&self, params: &mut serde_json::Value) {
        if !self.slot_order.is_empty()
            && let Some(map) = params.as_object_mut()
        {
            let columns: Vec<u32> = self.slot_order.iter().map(|t| t.0).collect();
            map.insert("columns".into(), serde_json::json!(columns));
        }
    }

    /// Clears the slots selected, as Escape does.
    pub fn clear_slots(&mut self) {
        self.selected_slots.clear();
        self.selected_slot = None;
        self.slot_rect = None;
    }

    /// The tracks a header click selected, for the edit keys and Delete: the selection, or the
    /// selected track alone when the selection is empty; never Main.
    pub(crate) fn header_tracks(&self) -> Vec<TrackId> {
        let tracks = if self.selected_tracks.is_empty() {
            self.selected.into_iter().collect()
        } else {
            self.selected_tracks.clone()
        };
        tracks.into_iter().filter(|t| *t != TrackId::MAIN).collect()
    }
}

/// Where a key moves the selected slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    Left,
    Right,
}

/// The slot one `step` from `from` (a track and a scene from 0): up and down within the track,
/// left and right to the next track with clip slots in the same scene. `None` at the edge of the
/// grid, or when `from` is not in it.
pub fn step_slot(grid: &TrackGrid, from: (TrackId, usize), step: Step) -> Option<(TrackId, usize)> {
    let (track, scene) = from;
    let slotted: Vec<&Column> = grid.columns.iter().filter(|c| c.kind == ColumnKind::Track).collect();
    let at = slotted.iter().position(|c| c.track == track)?;
    let scenes = slotted.get(at)?.slots.len();
    match step {
        Step::Up => scene.checked_sub(1).filter(|s| *s < scenes).map(|s| (track, s)),
        Step::Down => Some(scene + 1).filter(|s| *s < scenes).map(|s| (track, s)),
        Step::Left => at.checked_sub(1).and_then(|i| slotted.get(i)).map(|c| (c.track, scene)),
        Step::Right => slotted.get(at + 1).map(|c| (c.track, scene)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    Volume,
    Pan,
    /// The mixer's A–B crossfader.
    Crossfader,
    /// The send to this return track.
    Send(TrackId),
}

/// The gap between the last track and the first bus.
pub(super) const BUS_GAP: f32 = 8.0;

/// How wide `column` is: a track's as the theme has it, and a return's as a track's, unless the
/// theme gives returns a width of their own or the settings a narrower one (`returns`, in points;
/// [`theme::TRACK_COLUMN`] and up is as the tracks).
pub(super) fn column_width(column: &Column, returns: f32) -> f32 {
    let geometry = crate::kit::skin::current().session;
    let track = geometry.track_width.map_or(theme::TRACK_COLUMN, f32::from);
    if column.kind != ColumnKind::Return {
        track
    } else if returns < theme::TRACK_COLUMN {
        returns.clamp(theme::RETURN_COLUMN, theme::TRACK_COLUMN).min(track)
    } else {
        geometry.return_width.map_or(track, f32::from)
    }
}

pub(super) fn rgb(color: suhina_engine::model::Rgb) -> Color32 {
    Color32::from_rgb(color.0, color.1, color.2)
}

/// How much of the track's color an empty slot shows: the whole column reads as the track's,
/// the whole column in its track's color.
const EMPTY_TINT: f32 = 0.12;

/// The x ranges the visible Launcher columns of a control surface's window cover. A window
/// counts Launcher columns; the spans are visible UI columns, which also hold presentation
/// folders and omit folded children, so the launcher index on each column is what is matched.
/// Matches that are not visible one after another are separate ranges, so an outline never
/// reaches across a folder or a reordered track the surface does not control.
fn surface_track_runs(
    surface: &suhina_session::ControlSurfaceWindow,
    spans: impl IntoIterator<Item = (Option<usize>, egui::Rangef)>,
) -> Vec<egui::Rangef> {
    let end = surface.track.saturating_add(surface.tracks);
    let mut runs = Vec::new();
    let mut run: Option<egui::Rangef> = None;
    for (launcher, span) in spans {
        if launcher.is_some_and(|index| (surface.track..end).contains(&index)) {
            run = Some(run.map_or(span, |range: egui::Rangef| egui::Rangef::new(range.min, span.max)));
        } else if let Some(range) = run.take() {
            runs.push(range);
        }
    }
    runs.extend(run);
    runs
}

/// The `control-surface` kind of the surface at `index`: the six base-sheet palette entries in
/// order, repeating after the sixth.
fn surface_outline_kind(index: usize) -> &'static str {
    const KINDS: [&str; 6] = ["1", "2", "3", "4", "5", "6"];
    KINDS[index % KINDS.len()]
}

/// A control surface window's outline color: `control-surface[kind]`'s `color`.
fn surface_outline_color(index: usize) -> Color32 {
    crate::kit::element::CONTROL_SURFACE.attribute("kind", surface_outline_kind(index)).look().color()
}

/// Draws the Launcher view in the space left in `ui` and adds what the user asked for to
/// `actions`. `progress` is how far each column's playing clip is (0 … 1), by column index.
pub fn show(
    ui: &mut Ui,
    grid: &TrackGrid,
    progress: &[Option<f32>],
    state: &mut SessionViewState,
    actions: &mut Vec<Action>,
) {
    let style_class = crate::kit::element::SESSION.enter();
    let mut styled_ui = style_class.ui(ui);
    let ui = &mut *styled_ui;
    let whole = ui.available_rect_before_wrap();
    ui.allocate_rect(whole, Sense::hover());
    let painter = ui.painter_at(whole);
    // The view's own background, over the window's (#1233); the view is laid out in its content
    // box, inside its border and padding (#1336).
    let area = style_class.paint(&painter, whole).content;

    // Fixed bands: header on top, mixer at the bottom, scene column on the right.
    let header = Rect::from_min_size(area.min, Vec2::new(area.width(), header_height()));
    // The slots are rows shared by every column and the scene column: they start below a track
    // column's top border and padding and end above its bottom ones, as a plain `track-column`
    // has them, so the rows line up whatever a column's state (#1336).
    let (rows_top, rows_bottom, rows_border) = {
        let plain = crate::kit::element::TRACK_COLUMN.enter();
        let [top, _, bottom, _] = plain.insets();
        let [border_top, _, border_bottom, _] = plain.style().map_or([0.0; 4], |style| style.border_sides);
        (top, bottom, (border_top, border_bottom))
    };
    let mixer_height = if state.mixer_hidden {
        0.0
    } else {
        mixer_height(state, area.height(), grid.scenes.len(), rows_top + rows_bottom)
    };
    let mixer =
        Rect::from_min_max(Pos2::new(area.left(), (area.bottom() - mixer_height).max(header.bottom())), area.max);
    let body =
        Rect::from_min_max(Pos2::new(area.left(), header.bottom() + 1.0), Pos2::new(area.right(), mixer.top() - 1.0));
    let scenes_x = (area.right()
        - crate::kit::skin::current().session.scene_width.map_or(theme::SCENE_COLUMN, f32::from))
    .max(area.left());
    // The FX tracks at the end sit against the scene column; the others fill the space left of them.
    // Many are narrower than set, down to the narrowest, so they leave the tracks half the view.
    let returns = grid.columns.iter().filter(|c| c.docked).count().max(1) as f32;
    let share = ((scenes_x - area.left()) / 2.0 / returns - 1.0).floor();
    state.return_width = state.return_width.min(share.max(theme::RETURN_COLUMN));
    let returns_width: f32 =
        grid.columns.iter().filter(|c| c.docked).map(|c| column_width(c, state.return_width) + 1.0).sum();
    let returns_x = (scenes_x - returns_width).max(area.left());
    let tracks_clip = Rect::from_min_max(area.min, Pos2::new(returns_x - 1.0, area.bottom()));
    let returns_clip = Rect::from_min_max(Pos2::new(returns_x, area.top()), Pos2::new(scenes_x - 1.0, area.bottom()));

    // Scrolling: the body scrolls both ways; header and mixer follow the tracks sideways. The
    // wheel over a mixer value is that value's, so the view leaves it alone.
    // The tracks in their groups, and those a folded group hides.
    let places = track_places(grid);
    let hidden = nesting::hidden(&places, &state.folded);
    // The buses and FX tracks at the end stand after the tracks, a gap between them.
    let tail = grid.tail();
    let gap_before = |column: &Column| if tail == Some(column.track) { BUS_GAP } else { 0.0 };
    let content_width: f32 = grid
        .columns
        .iter()
        .filter(|c| !c.docked && !hidden.contains(&c.track))
        .map(|c| gap_before(c) + column_width(c, state.return_width) + 1.0)
        .sum();
    let content_height = (grid.scenes.len() as f32 + 1.0) * slot_pitch() + rows_top + rows_bottom;
    let fields = std::mem::take(&mut state.value_areas);
    let lists = std::mem::take(&mut state.scroll_areas);
    if ui.rect_contains_pointer(area) {
        // Ctrl and the wheel over a value field are the field's; the wheel alone scrolls.
        let pointer = ui.ctx().pointer_hover_pos();
        let over_field = (widgets::wheel_moves_value(ui)
            && pointer.is_some_and(|pointer| fields.iter().any(|rect| rect.contains(pointer))))
            || pointer.is_some_and(|pointer| lists.iter().any(|rect| rect.contains(pointer)));
        if !over_field {
            let delta = ui.input(|i| i.smooth_scroll_delta());
            state.scroll -= delta;
        }
    }
    // Free movement with the middle button held over the view: it follows the pointer both
    // ways, and nothing under it is clicked.
    let (middle_pressed, middle_down, delta) = ui.input(|i| {
        (
            i.pointer.button_pressed(egui::PointerButton::Middle),
            i.pointer.button_down(egui::PointerButton::Middle),
            i.pointer.delta(),
        )
    });
    if middle_pressed {
        state.panning = widgets::pointer_over(ui, area).is_some();
    }
    if !middle_down {
        state.panning = false;
    }
    if state.panning {
        state.scroll -= delta;
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    // A track asked to be shown comes into view, its whole column when it fits (#918).
    if let Some(track) = state.reveal.take() {
        let mut left = 0.0;
        for column in grid.columns.iter().filter(|c| !c.docked && !hidden.contains(&c.track)) {
            let width = column_width(column, state.return_width) + 1.0;
            left += gap_before(column);
            if column.track == track {
                if left < state.scroll.x {
                    state.scroll.x = left;
                } else if left + width > state.scroll.x + tracks_clip.width() {
                    state.scroll.x = left + width - tracks_clip.width();
                }
                break;
            }
            left += width;
        }
    }
    // Past the last track, room for the buttons that add one, so they keep their width (and
    // their text) however many tracks there are.
    let room = crate::interaction::empty_space::empty_space_width(ui);
    state.scroll.x = state.scroll.x.clamp(0.0, (content_width + room - tracks_clip.width()).max(0.0));
    state.scroll.y = state.scroll.y.clamp(0.0, (content_height - body.height()).max(0.0));

    // The lines a theme styles as `separator[kind]`, each read once for every line of its kind.
    let lines = Lines::read();
    // Lines between the bands.
    painter.hline(area.x_range(), header.bottom(), theme::hairline(lines.band));
    painter.hline(area.x_range(), mixer.top() - 1.0, theme::hairline(lines.band));

    let bands = Bands {
        tracks: TrackContext::new(grid, places, state.tracks_copied),
        header,
        body,
        mixer,
        top: body.top() - state.scroll.y + rows_top,
        rows: egui::Rangef::new(body.top() + rows_border.0, body.bottom() - rows_border.1),
        scenes: grid.scenes.len(),
        mapped: &grid.mapped,
        lines,
    };
    // Where each track column is this frame, for a dragged header to find its place.
    let mut spans: Vec<(&Column, egui::Rangef)> = Vec::new();
    // The returns' columns too, which take dropped devices and plug-ins as a track's do (#687).
    let mut return_spans: Vec<(&Column, egui::Rangef)> = Vec::new();
    let mut track_x = area.left() - state.scroll.x;
    let mut return_x = returns_x;
    let mut track_number = 0;
    state.reserve_input = grid.columns.iter().any(|c| c.plays_audio);
    state.named_above = false;
    // The slots' columns left to right, for a rectangle of slots; a rectangle ends with its press,
    // and Escape lets go of several slots (#1317).
    state.slot_order = grid
        .columns
        .iter()
        .filter(|c| c.kind == ColumnKind::Track && !hidden.contains(&c.track))
        .map(|c| c.track)
        .collect();
    if state.slot_rect.is_some() && !ui.input(|i| i.pointer.primary_down()) {
        state.slot_rect = None;
    }
    if state.picked_scenes().is_empty() {
        state.selected_scenes.clear();
    } else {
        // Those deleted since, and those an undo took away, are selected no more.
        state.selected_scenes.retain(|id| grid.scenes.iter().any(|s| s.id == *id));
    }
    let several = state.selected_slots.len() > 1 || !state.selected_scenes.is_empty();
    if several && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        state.clear_slots();
        state.selected_scenes.clear();
    }
    for (index, column) in grid.columns.iter().enumerate() {
        let width = column_width(column, state.return_width);
        if column.kind != ColumnKind::Return {
            track_number += 1;
        }
        let (x, clip) = if column.docked {
            (&mut return_x, returns_clip)
        } else {
            if hidden.contains(&column.track) {
                continue;
            }
            let gap = gap_before(column);
            if gap > 0.0 {
                // The first bus's left edge, as every column's right edge has its line.
                painter.with_clip_rect(tracks_clip).vline(
                    track_x + gap - 0.5,
                    area.y_range(),
                    theme::hairline(bands.lines.column),
                );
            }
            track_x += gap;
            (&mut track_x, tracks_clip)
        };
        let span = egui::Rangef::new(*x, *x + width);
        *x += width + 1.0;
        if column.docked {
            return_spans.push((column, span));
        } else {
            spans.push((column, span));
        }
        if span.max < clip.left() || span.min > clip.right() {
            continue;
        }
        let progress = progress.get(index).copied().flatten();
        draw_column(ui, &painter, &bands, clip, span, column, track_number, progress, state, actions);
    }
    // The empty space right of the last track: buttons that add a track, and new tracks for
    // what the browser drops there.
    let empty = Rect::from_min_max(
        Pos2::new(track_x.max(area.left()), area.top()),
        Pos2::new(returns_x - 1.0, mixer.top() - 1.0),
    );
    if empty.width() > 24.0 {
        // Under the buttons, so they keep their clicks; a right-click there inserts tracks.
        let space = ui.interact(empty, Id::unique("session-empty-space"), Sense::click());
        let selection = state.header_tracks();
        let menu =
            crate::interaction::empty_space::EmptyMenu { selection: &selection, tracks_copied: state.tracks_copied };
        crate::interaction::empty_space::empty_space_menu(&space, &menu, actions);
        // The buttons stand below the line under the track headers, in the part of the space that
        // lies beside the slots.
        let below_headers = Rect::from_min_max(Pos2::new(empty.left(), header.bottom() + 1.0), empty.max);
        empty_space(ui, &painter, below_headers, actions);
    }
    // Each control surface's window: the slots it shows, outlined by its place among the
    // surfaces in a six-color palette — red, yellow, blue, green, pink, orange — repeating after
    // the sixth. The colors are the base sheet's `control-surface[kind]` colors, which themes
    // may change.
    let slot_painter = painter.with_clip_rect(body.intersect(tracks_clip));
    for (index, surface) in grid.control_surfaces.iter().enumerate() {
        let visible = spans.iter().map(|(column, span)| (column.launcher, *span));
        let runs = surface_track_runs(surface, visible);
        let scene_end = (surface.scene + surface.scenes).min(grid.scenes.len());
        if runs.is_empty() || scene_end <= surface.scene {
            continue;
        }
        let top = bands.top + surface.scene as f32 * slot_pitch();
        let bottom = top + (scene_end - surface.scene) as f32 * slot_pitch() - 1.0;
        let color = surface_outline_color(index);
        for x in runs {
            let outline = Rect::from_min_max(Pos2::new(x.min, top), Pos2::new(x.max, bottom));
            slot_painter.rect_stroke(outline.shrink(0.5), 0.0, egui::Stroke::new(2.0, color), StrokeKind::Inside);
        }
    }
    // The carried clip's slot and the block it belongs to, read before the probe takes the state.
    let carried = state
        .carried
        .map(|from| (from, if state.in_several(from) { state.selected_slots.clone() } else { vec![from] }));
    if let Some(probe) = state.drop.as_mut() {
        let row_of = |y: f32| ((y - bands.top) / slot_pitch()).floor().max(0.0) as usize;
        if probe.devices && !probe.files && !probe.clip {
            for (column, span) in &return_spans {
                let whole = Rect::from_x_y_ranges(*span, egui::Rangef::new(header.top(), mixer.bottom()));
                probe.offer(whole.intersect(returns_clip), DropTarget::Track(column.track));
            }
        }
        for (column, span) in &spans {
            // Devices alone land on the track wherever its column is under the pointer: the
            // header, the slots or the mixer strip, a group's and a return's too.
            if probe.devices && !probe.files && !probe.clip {
                let whole = Rect::from_x_y_ranges(*span, egui::Rangef::new(header.top(), mixer.bottom()));
                probe.offer(whole, DropTarget::Track(column.track));
                continue;
            }
            if column.kind != ColumnKind::Track {
                continue;
            }
            let header_rect = Rect::from_x_y_ranges(*span, header.y_range());
            if !probe.clip {
                probe.offer(header_rect, DropTarget::Track(column.track));
            }
            let column_body = Rect::from_x_y_ranges(*span, body.y_range()).intersect(tracks_clip);
            if column_body.contains(probe.pointer) {
                let scene = row_of(probe.pointer.y).min(grid.scenes.len());
                // A carried clip lands in a slot that is there; files may add a scene below.
                if probe.clip && scene >= grid.scenes.len() {
                    continue;
                }
                let top = bands.top + scene as f32 * slot_pitch();
                let cell =
                    Rect::from_x_y_ranges(*span, egui::Rangef::new(top, top + slot_height())).intersect(column_body);
                // The slot under the pointer is the target, for a dropped file and for a dragged
                // clip alike: a slot-to-slot drag moves the clip there (Ctrl: a copy).
                probe.offer(
                    if probe.files || probe.clip { cell } else { column_body },
                    DropTarget::Slot { track: column.track, scene },
                );
            }
        }
        if !probe.clip && empty.width() > 0.0 && empty.contains(probe.pointer) {
            let scene = if probe.pointer.y > body.top() { row_of(probe.pointer.y).min(grid.scenes.len()) } else { 0 };
            probe.offer(empty, DropTarget::NewTracks { beat: None, scene: Some(scene) });
        }
        if let Some(target_area) = probe.area {
            let color = DROP_TARGET.attribute("kind", "area").look().color();
            painter.with_clip_rect(area).rect_stroke(
                target_area.shrink(0.5),
                0.0,
                egui::Stroke::new(1.5, color),
                StrokeKind::Inside,
            );
        }
        // A carried clip, and the block of selected slots it belongs to, drawn as shadows in the
        // slots they would land in: each clip in its color, faded, with its name (#1317).
        if let (Some(DropTarget::Slot { track: to_track, scene: to_scene }), Some((from, block))) =
            (probe.target.clone(), carried)
        {
            // Counted across the slots' columns as the commands count them (`slot_order`), each
            // drawn in its column's span.
            let place = |track: TrackId| state.slot_order.iter().position(|t| *t == track);
            let span_of = |track: TrackId| spans.iter().find(|(c, _)| c.track == track).map(|(_, span)| *span);
            let shadows = painter.with_clip_rect(tracks_clip.intersect(body));
            for (track, scene) in block {
                let Some(column) = grid.columns.iter().find(|c| c.track == track) else { continue };
                let Some(slot) =
                    column.slots.get(scene).filter(|s| !matches!(s.state, SlotState::Empty | SlotState::EmptyStop))
                else {
                    continue;
                };
                let (Some(at), Some(from_place), Some(to_place)) = (place(track), place(from.0), place(to_track))
                else {
                    continue;
                };
                let landing = (at + to_place).checked_sub(from_place);
                let row = (scene + to_scene).checked_sub(from.1);
                let span = landing.and_then(|i| state.slot_order.get(i).copied()).and_then(span_of);
                let (Some(span), Some(row)) = (span, row) else { continue };
                if row >= grid.scenes.len() {
                    continue;
                }
                let top = bands.top + row as f32 * slot_pitch();
                let cell = Rect::from_x_y_ranges(span, egui::Rangef::new(top, top + slot_height())).shrink(1.0);
                let color = rgb(slot.color.unwrap_or(column.color));
                shadows.rect_filled(cell, 2.0, color.gamma_multiply(0.45));
                shadows.rect_stroke(cell, 2.0, egui::Stroke::new(1.0, color.gamma_multiply(0.8)), StrokeKind::Inside);
                let name = Rect::from_min_max(Pos2::new(cell.left() + LAUNCH_WIDTH, cell.top()), cell.max);
                widgets::text_in(
                    &shadows,
                    name,
                    Align2::LEFT_CENTER,
                    &slot.name,
                    theme::ui_font(theme::TEXT),
                    theme::text_on(color).gamma_multiply(0.8),
                );
            }
        }
    }
    // Container centers mean inside; edges mean before/after, even when folded.
    let spans_of = |spans: &[(&Column, egui::Rangef)]| -> Vec<(TrackId, egui::Rangef)> {
        spans.iter().map(|(column, span)| (column.track, *span)).collect()
    };
    let (fixed, scrolled) = (spans_of(&return_spans), spans_of(&spans));
    let landing = |dragged: &[TrackId], x: f32| {
        // The fixed columns first: the others scroll under them.
        let over = if x < returns_x { &scrolled } else { &fixed };
        if x < scenes_x
            && let Some((mark, action)) = nesting::column_drop(&bands.tracks.places, dragged, over, x)
        {
            return Some((mark, action, x >= returns_x));
        }
        // Past the last one is after the tracks, and over Main the views' edge.
        let last = scrolled.last().map_or(area.left(), |(_, span)| span.max);
        let edge = x >= scenes_x;
        let end =
            nesting::end_drop(&bands.tracks.places, dragged, edge).filter(|_| edge || x > last && x < returns_x)?;
        let line = if end.edge { scenes_x - 1.5 } else { (last + 0.5).min(returns_x - 1.5) };
        Some((nesting::Mark::Line(line), end.action, end.edge))
    };
    if let Some(dragged) = &state.track_drag
        && let Some(pointer) = ui.ctx().pointer_interact_pos()
        && let Some((mark, _, fixed)) = landing(&dragged.tracks, pointer.x)
    {
        let painter = painter.with_clip_rect(if fixed { returns_clip.expand(1.0) } else { tracks_clip });
        nesting::paint_column_drop(&painter, area, mark);
    }
    if let Some((dragged, x)) = state.track_drop.take()
        && let Some((_, action, _)) = landing(&dragged.tracks, x)
    {
        actions.push(action);
    }

    if returns_width > 0.0 {
        painter.vline(returns_x - 0.5, area.y_range(), theme::hairline(bands.lines.column));
    }

    // Scene column, fixed on the right.
    painter.vline(scenes_x - 0.5, area.y_range(), theme::hairline(bands.lines.column));
    let scene_span = egui::Rangef::new(scenes_x, area.right());
    let header_rect = Rect::from_x_y_ranges(scene_span, header.y_range());
    main_header(&painter, header_rect, state.selected == Some(TrackId::MAIN));
    scene_column(
        ui,
        &painter.with_clip_rect(Rect::from_x_y_ranges(scene_span, body.y_range())),
        scene_span,
        bands.top,
        grid,
        state,
        bands.lines,
        actions,
    );
    let main_mixer = Rect::from_x_y_ranges(scene_span, mixer.y_range());
    if state.mixer_hidden {
        main_areas(ui, header_rect, header_rect, "session-main", state);
        return;
    }
    main_areas(ui, header_rect, main_mixer, "session-main", state);
    let row = main_strip(ui, &painter.with_clip_rect(main_mixer), main_mixer, grid, &style_class, state, actions);
    // The I/O button where Main's name would be: it shows or hides every strip's I/O section.
    if let Some(row) = row
        && io_button(ui, &painter.with_clip_rect(main_mixer), row, state.show_io)
    {
        toggle_io(state, mixer_height);
    }
    let bounds = mixer_bounds(area.height(), grid.scenes.len(), rows_top + rows_bottom, state.show_io);
    mixer_edge(ui, &painter, (area, mixer), mixer_height, bounds, state);
}

/// Main's header, `track-header[kind="main"]`, outlined while Main is selected. Returns its
/// content box, inside its border and padding.
pub(super) fn main_header(painter: &egui::Painter, rect: Rect, selected: bool) -> Rect {
    let header = crate::kit::element::TRACK_HEADER.attribute("kind", "main").attr(Selected, selected).enter();
    let native = crate::kit::element::Native { radius: 0.0, fill: header.background() };
    let content = header.paint_with(painter, rect, native).content;
    widgets::text_in(
        painter,
        content.shrink2(Vec2::new(PAD, 0.0)),
        Align2::LEFT_CENTER,
        "Main",
        theme::ui_font(theme::TEXT),
        header.color(),
    );
    if selected {
        painter.rect_stroke(rect.shrink(0.5), 0.0, egui::Stroke::new(1.0, header.border()), StrokeKind::Inside);
    }
    content
}

/// What Main's `header` and `strip` take from the pointer: a click selects Main, so the detail
/// area shows its devices, and devices dropped there go onto it (#687); a double-click also opens
/// a hidden detail area on them, as a column's does (#1800). Drawn before the strip's own
/// controls, which keep their clicks. `name` starts the two areas' ids, each view's own.
pub(super) fn main_areas(ui: &Ui, header: Rect, strip: Rect, name: &str, state: &mut SessionViewState) {
    for (rect, part) in [(header, "header"), (strip, "strip")] {
        let response = ui.interact(rect, Id::unique(format!("{name}-{part}")), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Select Main"));
        if response.clicked() {
            state.selected = Some(TrackId::MAIN);
            state.selected_tracks = vec![TrackId::MAIN];
            state.selected_slot = None;
            state.selected_scenes.clear();
            state.track_focus = false;
            state.devices_clicked = true;
        }
        if response.double_clicked() {
            state.open_devices = Some(TrackId::MAIN);
        }
    }
    if let Some(probe) = state.drop.as_mut()
        && probe.devices
        && !probe.files
        && !probe.clip
    {
        probe.offer(header.union(strip), DropTarget::Track(TrackId::MAIN));
    }
}

/// Main's strip in `rect`, drawn with `painter` (clipped to it) under `host`, the view it is in:
/// the I/O section, the devices, the fader, the crossfader, the meter and the metronome. Returns
/// the row where a track's strip has its name, for the view's I/O button; none while the names
/// stand over the strips ([`SessionViewState::named_above`]) or the strip is too low for it.
pub(super) fn main_strip(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    grid: &TrackGrid,
    host: &crate::kit::element::Entered,
    state: &mut SessionViewState,
    actions: &mut Vec<Action>,
) -> Option<Rect> {
    use crate::session::mixer_strip;
    let fill = crate::kit::style_class::surface_or(crate::kit::element::MIXER.look().background());
    painter.rect_filled(rect, 0.0, fill);
    crate::kit::liquid::paint(painter, rect, host, fill, crate::kit::liquid::Surface::Track);
    let shared = state.strips_shared();
    let parts =
        mixer_strip::layout_in(mixer_strip::Host::In(host), rect, false, false, shared, mixer_strip::Strip::Main);
    mixer_strip::section_lines(painter, rect, &parts);
    if let Some(section) = parts.io {
        mixer_strip::io_scroll_area(&mut state.scroll_areas, section);
        let whole = mixer_strip::io_scroll(ui, section, Id::unique("main-io"), &mut state.io_scroll);
        let clip = section.intersect(painter.clip_rect());
        crate::session::mixer_io::show_main(&painter.with_clip_rect(clip), whole, &grid.output_device);
    }
    if let Some(list) = parts.devices {
        mixer_strip::main_devices(ui, painter, list, parts.tall, &grid.main_devices, state, actions);
    }
    if let Some(fader) = parts.fader {
        mixer_strip::main_fader(
            ui,
            painter,
            (parts.readout.unwrap_or(Rect::NOTHING), fader, parts.scale),
            grid.main_volume_db,
            state,
            actions,
        );
    }
    if let Some(rect) = parts.crossfader {
        mixer_strip::main_crossfader(ui, painter, rect, grid.main_crossfader, state, actions);
    }
    // The main meter stands where a track's does: beside the fader, or at the top of the strip
    // while the mixer is too low for a fader.
    if let Some(at) = parts.meter {
        let level = state.meters.main;
        if let Some(inks) = meter::show(ui, painter, at, "Main", (meter::Source::Main, "mixer"), &level, actions) {
            mixer_strip::peak_value(painter, parts.readout, level.peak, inks);
        }
    }
    // The metronome in the main strip's toggle row, as the main channel's click control.
    if let Some(click) = parts.metronome {
        main_metronome(ui, painter, click, (&grid.metronome, grid.click_route), actions);
    }
    parts.name
}

/// The I/O button over Main's strip, at the right end of `row`: lit while the strips show their
/// I/O sections. Returns whether it was clicked, which shows or hides them.
pub(super) fn io_button(ui: &Ui, painter: &egui::Painter, row: Rect, shown: bool) -> bool {
    let width = 30.0_f32.min(row.width());
    let rect = Rect::from_min_max(Pos2::new(row.right() - width, row.top()), row.max);
    let response = widgets::button_area(
        ui,
        rect.intersect(painter.clip_rect()),
        Id::unique("mixer-io-toggle"),
        if shown { "Hide the mixer's I/O" } else { "Show the mixer's I/O" },
    );
    let widgets::Lit { el, toggle, lit } = widgets::lit_toggle_words(
        ui,
        &response,
        crate::kit::element::BUTTON.id("mixer-io"),
        &[crate::kit::element::Checked],
        shown,
        "toggle",
    );
    let (fill, ink) = toggle.at(lit);
    widgets::toggle_surface(painter, rect, &el, &response, fill, toggle.image(lit), 2.0);
    drop(el);
    widgets::text_in(painter, rect, Align2::CENTER_CENTER, "I/O", theme::ui_font(theme::TEXT_SMALL), ink);
    response.clicked()
}

/// The mixer's height the I/O button grows it to: the I/O section whole, and a fader as long as
/// at the default height under it (`docs/spec/ui-session-view.md` › Mixer › I/O).
pub const IO_MIXER_HEIGHT: f32 = 320.0;

/// Shows or hides the strips' I/O sections. Shown, the mixer grows to [`IO_MIXER_HEIGHT`] when it
/// is lower (`shown` is its height this frame) and the height it had is kept; hidden, the mixer
/// goes back to that height. The view keeps the mixer under its header either way.
pub fn toggle_io(state: &mut SessionViewState, shown: f32) {
    if switch_io(state) {
        grow_for_io(&mut state.mixer_height, &mut state.io_restore, shown);
    }
}

/// [`toggle_io`] from the Arrangement view's mixer: its panel grows, not the Launcher's mixer.
pub(crate) fn toggle_panel_io(state: &mut SessionViewState, shown: f32) {
    if switch_io(state) {
        grow_for_io(&mut state.panel.height, &mut state.panel.io_restore, shown);
    }
}

/// Turns the I/O sections on or off in both views' strips and returns whether they show now.
/// Hidden, each view's mixer goes back to the height the button grew it from.
fn switch_io(state: &mut SessionViewState) -> bool {
    state.show_io = !state.show_io;
    state.io_scroll = 0.0;
    if !state.show_io {
        if let Some(height) = state.io_restore.take() {
            state.mixer_height = height;
        }
        if let Some(height) = state.panel.io_restore.take() {
            state.panel.height = height;
        }
    }
    state.show_io
}

/// Grows a mixer `shown` points tall to [`IO_MIXER_HEIGHT`] when it is lower, and keeps the
/// `height` it had in `restore`.
fn grow_for_io(height: &mut f32, restore: &mut Option<f32>, shown: f32) {
    *restore = None;
    if shown < IO_MIXER_HEIGHT {
        let default = crate::settings::view_settings::MIXER_HEIGHTS.1 as f32;
        *restore = Some(if *height > 0.0 { *height } else { default });
        *height = IO_MIXER_HEIGHT;
    }
}

/// The main strip's metronome button: a click turns the click on or off; held, a slider shows
/// over it and dragging up or down sets the click's level until the button is let go; the
/// right-click menu picks its sound and where it plays, against the main channel.
fn main_metronome(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    (metronome, route): (&suhina_session::MetronomeState, suhina_engine::ClickRoute),
    actions: &mut Vec<Action>,
) {
    let response = ui
        .interact(rect.intersect(painter.clip_rect()), Id::unique("main-metronome"), Sense::click_and_drag())
        .on_hover_text(
            "Metronome: click to turn it on or off; hold and drag up or down for its level; right-click for its sound and where it plays",
        );
    let (on, db) = (metronome.on, metronome.db);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Main metronome"));
    if response.clicked() {
        actions.push(Action::new("transport.setMetronome", json!({ "on": !on })));
    }
    crate::session::record_controls::metronome_menu_on(&response, metronome, route, actions);
    // `button#main-metronome` as the control bar's: `button[kind="metronome"]`, `[checked]` while on.
    let crate::kit::widgets::Lit { el, toggle, lit } = crate::kit::widgets::lit_toggle_kind(
        ui,
        &response,
        crate::kit::element::BUTTON.id("main-metronome"),
        &[Checked],
        on,
        "metronome",
    );
    let (fill, glyph) = toggle.at(lit);
    widgets::toggle_surface(painter, rect, &el, &response, fill, toggle.image(lit), 0.0);
    crate::session::record_controls::metronome_glyph(painter, rect, glyph);
    // The level's slider is a popup of its own, not a part of the button.
    drop(el);
    // Held: the level's slider beside the button, where there is room.
    crate::session::record_controls::metronome_level(ui, &response, rect, (on, db), actions);
}

/// The mixer's height this frame: the one being dragged to, else the saved one, kept between the
/// least height and the most this view allows (`docs/design/components.md` › Mixer strip). The
/// slots' rows are `rows_insets` taller than their pitch (a track column's border and padding).
fn mixer_height(state: &SessionViewState, view_height: f32, scenes: usize, rows_insets: f32) -> f32 {
    let default = crate::settings::view_settings::MIXER_HEIGHTS.1 as f32;
    let saved = if state.mixer_height > 0.0 { state.mixer_height } else { default };
    let (least, most) = mixer_bounds(view_height, scenes, rows_insets, state.show_io);
    state.mixer_dragged.unwrap_or(saved).clamp(least, most)
}

/// The least and the most height the mixer may have: up to just under the stop row under the
/// last scene, or, with more scenes than a new project has, under as many as that, so adding
/// scenes never makes it lower (the slots scroll); and always up to the default height (up to [`IO_MIXER_HEIGHT`] while the I/O
/// sections show, over the slots if need be); never over the header.
pub fn mixer_bounds(view_height: f32, scenes: usize, rows_insets: f32, io: bool) -> (f32, f32) {
    let (least, default, _) = crate::settings::view_settings::MIXER_HEIGHTS;
    let (least, default) = (least as f32, default as f32);
    let default = if io { default.max(IO_MIXER_HEIGHT) } else { default };
    let scenes = scenes.min(suhina_session::BLANK_SCENES);
    let under_slots = view_height - header_height() - 1.0 - (scenes as f32 + 1.0) * slot_pitch() - rows_insets - 1.0;
    (least, under_slots.max(default).min(view_height - header_height() - 1.0).max(least))
}

/// The mixer's top line, `divider#mixer-splitter`: dragged up or down to resize it,
/// double-clicked for its default height.
/// `bounds` are the heights it keeps between, so a drag past either end turns back at once.
fn mixer_edge(
    ui: &Ui,
    painter: &egui::Painter,
    (area, mixer): (Rect, Rect),
    height: f32,
    bounds: (f32, f32),
    state: &mut SessionViewState,
) {
    let line = mixer.top() - 0.5;
    let rect = Rect::from_x_y_ranges(area.x_range(), egui::Rangef::new(line - MIXER_EDGE, line + MIXER_EDGE));
    let divider = crate::kit::divider::show(
        ui,
        crate::kit::divider::Divider {
            name: "mixer-splitter",
            key: Id::unique("session-mixer-edge"),
            strip: rect.intersect(area),
            across: false,
            label: "Mixer height",
            size: height,
            // Up makes the mixer taller; `mixer_height` keeps it under the header.
            grows_forward: false,
            bounds,
            closed: false,
        },
    );
    let response = &divider.response;
    if response.double_clicked() {
        state.mixer_dragged = None;
        state.mixer_height = crate::settings::view_settings::MIXER_HEIGHTS.1 as f32;
        state.io_restore = None;
    } else if let Some(size) = divider.size {
        state.mixer_dragged = Some(size);
    } else if response.drag_stopped_by(egui::PointerButton::Primary) && state.mixer_dragged.take().is_some() {
        state.mixer_height = height.round();
        // A height set by hand stays when the I/O sections are hidden.
        state.io_restore = None;
    }
    if response.hovered() || response.dragged() {
        painter.hline(area.x_range(), line, egui::Stroke::new(2.0, divider.style.color()));
    }
}

/// The colors of the Launcher's lines, `separator[kind]`, read once a frame: between the bands
/// (`band`), between the columns (`column`) and under each slot (`slot`).
#[derive(Clone, Copy)]
struct Lines {
    band: Color32,
    column: Color32,
    slot: Color32,
}

impl Lines {
    fn read() -> Self {
        let line = |kind| crate::kit::element::SEPARATOR.attribute("kind", kind).look();
        Self { band: line("band").color(), column: line("column").color(), slot: line("slot").color() }
    }
}

/// The project's tracks, in track order, as their nesting goes.
pub(crate) fn track_places(grid: &TrackGrid) -> Vec<Place> {
    grid.columns.iter().map(Column::place).collect()
}

/// What a track's header, menu and strip need of the project besides the track's own column: one
/// for a frame, the same in the Launcher view and in the Arrangement view's mixer.
pub(super) struct TrackContext<'a> {
    /// The MIDI ports there are, and the audio input device's channels, for the tracks' menus.
    midi_ports: &'a [String],
    midi_output_ports: &'a [String],
    /// The devices that read a key (sidechain), for the tracks' Sidechain to menus.
    key_readers: &'a [crate::interaction::menus::KeyReader],
    input_channels: u16,
    /// Whole tracks have been copied, so a header's menu can paste them.
    tracks_copied: bool,
    /// The columns' tracks left to right, for a Shift-click's run of headers.
    order: Vec<TrackId>,
    /// Every track but the returns, in track order, and the group tracks with their names.
    pub(super) places: Vec<Place>,
    groups: Vec<(TrackId, String)>,
    /// The groups and buses an output can name.
    targets: &'a [crate::interaction::outputs::OutputTarget],
    /// What a track can be given a send to.
    send_targets: &'a [crate::interaction::outputs::SendTarget],
}

impl<'a> TrackContext<'a> {
    pub(super) fn new(grid: &'a TrackGrid, places: Vec<Place>, tracks_copied: bool) -> Self {
        Self {
            midi_ports: &grid.midi_ports,
            midi_output_ports: &grid.midi_output_ports,
            key_readers: &grid.key_readers,
            input_channels: grid.input_channels,
            tracks_copied,
            order: grid.columns.iter().map(|c| c.track).collect(),
            places,
            groups: grid
                .columns
                .iter()
                .filter(|c| c.kind == ColumnKind::Group)
                .map(|c| (c.track, c.name.clone()))
                .collect(),
            targets: &grid.output_targets,
            send_targets: &grid.send_targets,
        }
    }
}

/// The view's horizontal bands, where the first scene row is after scrolling, and the keys
/// mapped to slots and stop buttons.
struct Bands<'a> {
    /// What the tracks' headers, menus and strips need of the project.
    tracks: TrackContext<'a>,
    header: Rect,
    body: Rect,
    mixer: Rect,
    /// Where the first scene's row starts, scrolled, inside a track column's top border and
    /// padding.
    top: f32,
    /// Where the rows show, scrolling: the body inside a plain track column's top and bottom
    /// border, the box every column's rows are laid out for.
    rows: egui::Rangef,
    scenes: usize,
    mapped: &'a [(MappingTarget, String)],
    lines: Lines,
}

/// One column: header, slots and stop button, mixer strip, and its separator, inside `clip`.
#[allow(clippy::too_many_arguments)]
fn draw_column(
    ui: &Ui,
    painter: &egui::Painter,
    bands: &Bands,
    clip: Rect,
    span: egui::Rangef,
    column: &Column,
    track_number: usize,
    progress: Option<f32>,
    state: &mut SessionViewState,
    actions: &mut Vec<Action>,
) {
    let _work_trace = crate::kit::frame_trace::WorkSpan::new("session column");
    let id = Id::unique(("session-column", column.track.0));
    let header = Rect::from_x_y_ranges(span, bands.header.y_range()).intersect(clip);
    column_header(ui, painter, header, column, &bands.tracks, state, actions);
    let body_clip = bands.body.intersect(clip);
    column_body(ui, &painter.with_clip_rect(body_clip), body_clip, span, bands, column, progress, id, state, actions);
    let mixer_rect = Rect::from_x_y_ranges(span, bands.mixer.y_range());
    let mixer_painter = painter.with_clip_rect(bands.mixer.intersect(clip));
    // A bus or return column has no slots: its body selects it and has its menu, as its header does.
    if !column.kind.has_slots() {
        let body = Rect::from_x_y_ranges(span, bands.body.y_range()).intersect(body_clip);
        if body.width() > 0.0 && body.height() > 0.0 {
            let response = ui.interact(body, id.with("return-body"), Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Unknown, true, format!("{} column", column.name))
            });
            if response.clicked() {
                let (command, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                select_header(state, &bands.tracks.order, column.track, command, shift);
            }
            track_menu_on(&response, column, &bands.tracks, actions);
        }
    }
    if !state.mixer_hidden {
        track_strip(ui, &mixer_painter, mixer_rect, column, &bands.tracks, track_number, state, id, actions);
    }
    // Column separator through header, grid and mixer.
    let full = egui::Rangef::new(bands.header.top(), bands.mixer.bottom());
    painter.with_clip_rect(clip).vline(span.max + 0.5, full, theme::hairline(bands.lines.column));
    // A selected track's whole column, header, slots and strip, is tinted with what
    // `track-column[selected]` changes in its background (a light tint of the selection color by
    // default) and outlined (#916). A background a theme gives every column stays under the slots
    // ([`selected_column_tint`]).
    selected_outline(&painter.with_clip_rect(clip), Rect::from_x_y_ranges(span, full), column, state);
}

/// Tints and outlines `rect`, a track's column or its header and strip, while the track is
/// selected.
pub(super) fn selected_outline(painter: &egui::Painter, rect: Rect, column: &Column, state: &SessionViewState) {
    if !column_selected(state, column.track) {
        return;
    }
    if let Some(tint) = selected_column_tint(column) {
        painter.rect_filled(rect, 0.0, tint);
    }
    let color = color_picker::fill(column.color, false);
    painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.5, color), StrokeKind::Inside);
}

/// A track's strip in `rect`, with what a click with Ctrl or Shift and a right-click on its
/// background do: the same in both views.
#[allow(clippy::too_many_arguments)]
pub(super) fn track_strip(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    column: &Column,
    tracks: &TrackContext<'_>,
    track_number: usize,
    state: &mut SessionViewState,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let selection = state.header_tracks();
    let ports = crate::session::mixer_io::Ports {
        midi_in: tracks.midi_ports,
        midi_out: tracks.midi_output_ports,
        input_channels: tracks.input_channels,
        targets: tracks.targets,
        send_targets: tracks.send_targets,
        selection: &selection,
    };
    let strip = crate::session::mixer_strip::show(ui, painter, rect, column, &ports, track_number, state, id, actions);
    // Ctrl and Shift on the strip's background add to the selection, as on the header.
    if strip.clicked() {
        let (command, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        if command || shift {
            select_header(state, &tracks.order, column.track, command, shift);
        }
    }
    // The strip's background moves the track and has its menu, as its header does.
    drag_track(ui, &strip, column, tracks, state);
    track_menu_on(&strip, column, tracks, actions);
}

/// Moves the track of `column`, and those selected with it, with a drag of `response`: its header, or
/// its strip where no control is.
fn drag_track(ui: &Ui, response: &Response, column: &Column, tracks: &TrackContext<'_>, state: &mut SessionViewState) {
    if response.drag_started_by(egui::PointerButton::Primary) {
        state.track_drag = Some(nesting::TrackDrag::new(&tracks.places, column.track, &state.header_tracks()));
    }
    if response.dragged_by(egui::PointerButton::Primary) && state.track_drag.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if response.drag_stopped_by(egui::PointerButton::Primary)
        && let Some(dragged) = state.track_drag.take()
        && let Some(pointer) = response.interact_pointer_pos().or_else(|| ui.ctx().pointer_latest_pos())
    {
        state.track_drop = Some((dragged, pointer.x));
    }
}

/// How wide a selected header's band and a selected clip's edge in their own color are, in
/// points.
const SELECTED_BAND: f32 = 3.0;

/// What a selected column is tinted with over its header, slots and strip: the background of
/// `track-column[selected]` where it differs from the column's own (the base sheet's light tint of
/// the selection color, or a theme's rule for the state). `None` where the state changes nothing,
/// so a background a theme gives every column (`track-column { background-color }`) is never drawn
/// over the column, only under its slots, selected or not.
fn selected_column_tint(column: &Column) -> Option<Color32> {
    let id = format!("track-{}", column.track.0);
    let look = |selected: bool| {
        crate::kit::element::TRACK_COLUMN.id(&id).color(rgb(column.color)).attr(Selected, selected).probe().background()
    };
    let (selected, plain) = (look(true), look(false));
    (selected != plain && selected.a() > 0).then_some(selected)
}

/// Whether `track` is selected: the one the detail area shows, or one of the selected tracks.
fn column_selected(state: &SessionViewState, track: TrackId) -> bool {
    state.selected == Some(track) || state.selected_tracks.contains(&track)
}

/// A click on `track`'s header (#208): alone it selects the track; with Ctrl (Cmd) it adds the
/// track to the selection or takes it out; with Shift it selects the run of columns (in
/// `order`) from the track selected last to this one. The detail area shows the one clicked, or
/// the first left.
pub(super) fn select_header(
    state: &mut SessionViewState,
    order: &[TrackId],
    track: TrackId,
    command: bool,
    shift: bool,
) {
    state.selected_slot = None;
    state.track_focus = true;
    state.devices_clicked = true;
    if shift && let Some(anchor) = state.selected.filter(|a| *a != TrackId::MAIN) {
        let at = |t: TrackId| order.iter().position(|o| *o == t);
        if let (Some(a), Some(b)) = (at(anchor), at(track)) {
            let (from, to) = (a.min(b), a.max(b));
            state.selected_tracks = order.get(from..=to).map(<[TrackId]>::to_vec).unwrap_or_default();
            return;
        }
    }
    if command {
        if let Some(index) = state.selected_tracks.iter().position(|t| *t == track) {
            state.selected_tracks.remove(index);
            state.selected = state.selected_tracks.first().copied();
        } else {
            state.selected_tracks.push(track);
            state.selected = Some(track);
        }
        return;
    }
    state.selected_tracks = vec![track];
    state.selected = Some(track);
}

/// The track's right-click menu on `response`: its header, its strip, a return's column.
fn track_menu_on(response: &Response, column: &Column, tracks: &TrackContext<'_>, actions: &mut Vec<Action>) {
    // Open until a click outside: its items close it themselves, and a color dragged in its
    // picker does not (#712).
    crate::kit::menu::show(
        egui::Popup::context_menu(response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
        |ui| {
            let into: Vec<(TrackId, String)> = nesting::move_targets(&tracks.places, column.track)
                .into_iter()
                .filter_map(|g| tracks.groups.iter().find(|(t, _)| *t == g).cloned())
                .collect();
            let menu = TrackMenu {
                track: column.track,
                name: &column.name,
                color: column.color,
                is_group: column.kind == ColumnKind::Group,
                folder: column.folder,
                sends: (column.kind != ColumnKind::Return && !column.folder)
                    .then_some((column.sends.as_slice(), tracks.send_targets)),
                selection: &[],
                into: &into,
                out: nesting::out_of_group(&tracks.places, column.track),
                midi: column.plays_notes.then_some((&column.midi_input, tracks.midi_ports)),
                midi_out: column.plays_notes.then_some(menus::MidiTo {
                    output: &column.midi_output,
                    ports: tracks.midi_output_ports,
                    tracks: &column.midi_targets,
                }),
                audio: column.plays_audio.then_some((&column.audio_input, tracks.input_channels)),
                tracks_copied: tracks.tracks_copied,
                key_readers: tracks.key_readers,
                frozen: (column.kind == ColumnKind::Track).then_some(column.frozen.is_some()),
                freeze_with: &[],
            };
            menus::track_menu(ui, &menu, actions);
        },
    );
}

/// A track's header in `rect`: its name on its color, its fold arrow, its kind; a click selects the
/// track, a drag moves it, a right-click opens its menu.
pub(super) fn column_header(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    column: &Column,
    tracks: &TrackContext<'_>,
    state: &mut SessionViewState,
    actions: &mut Vec<Action>,
) {
    let track_id = format!("track-{}", column.track.0);
    let selected = column_selected(state, column.track);
    // While the color tool edits the track, its header is styled as neither selected nor muted,
    // so a sheet's selected or muted background never hides the color being chosen.
    let preview = crate::kit::selection::previews_track(ui.ctx(), column.track);
    let own = crate::kit::element::TRACK_HEADER
        .id(&track_id)
        .color(rgb(column.color))
        .attr(Selected, selected && !preview)
        .attr(Muted, column.mute && !preview)
        .enter();
    if rect.width() <= 0.0 {
        return;
    }
    // Right-click opens the track's menu.
    // A click selects the track, a drag moves it, a right-click opens its menu.
    let response = ui.interact(rect, Id::unique(("session-header", column.track.0)), Sense::click_and_drag());
    drag_track(ui, &response, column, tracks, state);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Track {}", column.name)));
    track_menu_on(&response, column, tracks, actions);
    if response.clicked() {
        let (command, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        select_header(state, &tracks.order, column.track, command, shift);
    }
    if response.double_clicked() {
        if column.kind == ColumnKind::Group {
            if !state.folded.remove(&column.track) {
                state.folded.insert(column.track);
            }
            ui.ctx().request_repaint();
        } else {
            state.open_devices = Some(column.track);
        }
    }
    // The header is the track's color, its name in the text color that reads on it; a selected
    // track's header is the selection color every selected header and clip shares (Settings ›
    // Appearance › Selection color; its own color with Clip's own color), with its own color
    // in a band along its top; its column is outlined as a whole (below), not its header again.
    let selection_fill = (selected && !column.mute && !preview).then(|| crate::kit::selection::fill(&own)).flatten();
    let fill = selection_fill.unwrap_or_else(|| color_picker::fill(column.color, column.mute && !preview));
    if preview
        || !crate::kit::skin::paint_in_view(
            painter,
            rect,
            "track.name",
            crate::kit::skin::State::response(&response, selected),
            // Artwork's `currentColor`: the header's own `color` where the sheet gives one.
            own.own_color_or(fill),
        )
    {
        painter.rect_filled(rect, 0.0, fill);
    }
    if selection_fill.is_some() {
        let band = Rect::from_min_size(rect.min, Vec2::new(rect.width(), SELECTED_BAND.min(rect.height())));
        painter.rect_filled(band, 0.0, color_picker::fill(column.color, false));
    }
    crate::kit::liquid::paint(painter, rect, &own, fill, crate::kit::liquid::Surface::Track);
    // The sheet's own background for the header (`track-header[selected]`) over the native one;
    // the name's ink reads on whichever is shown.
    let shown = if preview { fill } else { own.background_or(fill) };
    // What the header holds goes in its content box, inside its border and padding (#1336).
    let rect = if preview {
        own.paint_over(painter, rect, crate::kit::element::Native { fill, ..Default::default() }, 0.0).content
    } else {
        own.paint(painter, rect).content
    };
    if preview && selected {
        painter.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0, crate::kit::selection::readable(own.border(), fill)),
            StrokeKind::Inside,
        );
    }
    let name_style = crate::kit::element::TRACK_NAME.id(&track_id).response(&response).enter();
    name_style.paint_background(painter, rect, 0.0);
    // Ink that reads on the fill, unless the sheet gives the name a color.
    let color = name_style.color_or(theme::text_on(shown));
    // Nested tracks step in a little; a group's name follows its fold arrow.
    let mut text = rect.shrink2(Vec2::new(PAD, 0.0));
    text.min.x += (column.depth as f32 * 4.0).min(text.width() / 2.0);
    if column.kind == ColumnKind::Group {
        let arrow = Rect::from_min_size(text.min, Vec2::new(FOLD_ARROW, text.height())).intersect(rect);
        if arrow.is_positive() {
            let id = Id::unique(("session-fold", column.track.0));
            nesting::fold_arrow(ui, painter, arrow, id, column.track, &column.name, color, &mut state.folded);
        }
        text.min.x = (text.min.x + FOLD_ARROW).min(text.max.x);
    }
    if !state.named_above && column.kind == ColumnKind::Track && (column.plays_notes || column.plays_audio) {
        let type_rect = Rect::from_min_size(text.min, Vec2::new(16.0, text.height()));
        crate::kit::mixer_controls::track_type(
            ui,
            painter,
            type_rect,
            Id::unique(("session-track-type", column.track.0)),
            &column.name,
            (column.plays_notes, column.plays_audio),
            color,
        );
        text.min.x = (type_rect.right() + 3.0).min(text.right());
    }
    if let Some(frozen) = &column.frozen {
        let at = Rect::from_min_size(text.min, Vec2::new(16.0, text.height()));
        let id = Id::unique(("session-frozen", column.track.0));
        crate::kit::mixer_controls::frozen_mark(ui, painter, at, id, &column.name, frozen, color);
        text.min.x = (at.right() + 3.0).min(text.right());
    }
    let name_key = Id::unique((crate::app::NAME_RECT_TRACK, u64::from(column.track.0)));
    if !crate::app::renaming(ui.ctx(), name_key) {
        // Under a strip the name stands in the middle, where nothing is before it.
        let centered = state.named_above && column.kind != ColumnKind::Group && column.frozen.is_none();
        let align = if centered { Align2::CENTER_CENTER } else { Align2::LEFT_CENTER };
        widgets::text_in(painter, text, align, &column.name, theme::ui_font(theme::TEXT), color);
    }
    // The name's place, for a rename in place (Ctrl+R, #696).
    let pass = ui.ctx().cumulative_pass_nr();
    let spot = crate::app::NameSpot { rect: text, pass, fill, text: color, size: theme::TEXT };
    crate::app::note_name_spot(ui.ctx(), name_key, spot, true);
}

#[allow(clippy::too_many_arguments)]
fn column_body(
    ui: &Ui,
    painter: &egui::Painter,
    clip: Rect,
    span: egui::Rangef,
    bands: &Bands,
    column: &Column,
    progress: Option<f32>,
    id: Id,
    state: &mut SessionViewState,
    actions: &mut Vec<Action>,
) {
    // A track's slots can be selected, copied, pasted into and dragged; a group's only launch.
    let editable = column.kind == ColumnKind::Track;
    let can_paste = state.can_paste;
    let track_id = format!("track-{}", column.track.0);
    let selected_column = column_selected(state, column.track);
    let column_style = crate::kit::element::TRACK_COLUMN
        .id(&track_id)
        .color(rgb(column.color))
        .attr(Selected, selected_column)
        .enter();
    // The column's own background from the sheet, under its slots. A selected column's tint is
    // drawn over the whole column instead (`draw_column`), so under the slots it keeps the
    // background it has unselected: a theme's background for every column stays where it was.
    let body_rect = Rect::from_x_y_ranges(span, bands.body.y_range()).intersect(clip);
    if !selected_column {
        column_style.paint_background(painter, body_rect, 0.0);
    } else {
        let plain = crate::kit::element::TRACK_COLUMN.id(&track_id).color(rgb(column.color)).probe();
        if plain.style().is_some_and(|style| style.authored.background) {
            painter.rect_filled(body_rect, 0.0, plain.background());
        }
    }
    if crate::kit::style_class::track_artwork(&column_style) {
        let body = Rect::from_x_y_ranges(span, bands.body.y_range());
        crate::kit::skin::paint_in_view(
            painter,
            body,
            "track.body",
            if state.selected == Some(column.track) {
                crate::kit::skin::State::Active
            } else {
                crate::kit::skin::State::Normal
            },
            column_style.own_color_or(rgb(column.color)),
        );
    }
    // Its border, and its slots in its content box, inside its border and padding (#1336); the
    // rows' top is the one every column shares (`Bands::top`). The column stays while its rows
    // scroll, as a CSS scroll container: they are cut at its padding box, so they never draw
    // over its border nor take the pointer there. Across, its own; up and down, a plain
    // column's (`Bands::rows`), the box the shared rows are laid out for, so a state's thicker
    // top or bottom border is drawn under the rows' ends rather than cutting a slot.
    let column_box = Rect::from_x_y_ranges(span, bands.body.y_range());
    let (span, top) = (column_style.paint_border(painter, column_box).x_range(), bands.top);
    let [_, border_right, _, border_left] = column_style.style().map_or([0.0; 4], |style| style.border_sides);
    let padding_box = Rect::from_x_y_ranges(
        egui::Rangef::new(column_box.left() + border_left, column_box.right() - border_right),
        bands.rows,
    );
    let clip = clip.intersect(padding_box);
    let painter = &painter.with_clip_rect(painter.clip_rect().intersect(padding_box));
    let scenes = bands.scenes;
    let mapping = state.launch_keys.mode.on && column.kind.has_slots();
    let label = |target: MappingTarget| bands.mapped.iter().find(|(t, _)| *t == target).map(|(_, l)| l.as_str());
    // The clip's colors for the states a rule for every clip hides, read before the slots and
    // their clips are entered.
    let native = SlotNative::read();
    for (scene, slot) in column.slots.iter().enumerate() {
        let rect = Rect::from_x_y_ranges(
            span,
            egui::Rangef::new(top + scene as f32 * slot_pitch(), top + scene as f32 * slot_pitch() + slot_height()),
        );
        if !rect.intersects(clip) {
            continue;
        }
        let number = scene + 1;
        let slot_style = crate::kit::element::SLOT
            .id(&format!("slot-{}-{number}", column.track.0))
            .attr(Selected, state.slot_picked((column.track, scene)))
            .enter();
        let has_clip = !matches!(slot.state, SlotState::Empty | SlotState::EmptyStop);
        // The clip's `[color]`: its own color, or its track's.
        let clip_color = rgb(slot.color.unwrap_or(column.color));
        let target = MappingTarget::Slot { track: column.track, scene };
        if mapping {
            // The mapping mode: a click picks the slot, empty or not, and launches nothing.
            let response = widgets::button_area(
                ui,
                rect.intersect(clip),
                id.with(scene),
                format!("Map a key to {} scene {number}", column.name),
            );
            if response.clicked() {
                state.launch_keys.pick(target);
            }
            let plain = plain_clip(has_clip, clip_color, slot, false, false);
            let clip_style = has_clip.then(|| slot_clip(clip_color, slot, false).enter());
            let el = clip_style.as_ref().unwrap_or(&slot_style);
            let looks = (el, plain.as_ref());
            slot_cell(painter, rect, looks, native, column, slot, (0.0, None), 1.0, progress, false);
            crate::session::launch_keys::overlay(
                painter,
                rect,
                label(target),
                state.launch_keys.mode.selected == Some(target),
                0.0,
            );
            painter.hline(span, rect.bottom() + 0.5, theme::hairline(bands.lines.slot));
            continue;
        }
        let key = (column.track, scene);
        // A rectangle being drawn reaches the slot under the pointer.
        if let Some((from, to)) = state.slot_rect
            && to != key
            && ui.input(|i| i.pointer.interact_pos()).is_some_and(|at| rect.contains(at))
        {
            state.slot_rect = Some((from, key));
            state.select_rectangle(from, key);
        }
        // A clip on a track: its mark launches it, its name selects it. A group's slot launches
        // the tracks inside it from anywhere.
        let selectable = has_clip && column.kind == ColumnKind::Track;
        let launch_rect = if selectable {
            Rect::from_min_max(rect.min, Pos2::new((rect.left() + LAUNCH_WIDTH).min(rect.right()), rect.bottom()))
        } else {
            rect
        };
        let name = if slot.name.is_empty() { "clip" } else { slot.name.as_str() };
        let sense = if editable { Sense::click_and_drag() } else { Sense::click() };
        let launch = match slot.state {
            // An empty slot without a stop button launches nothing. On a track it can be selected
            // (to paste into), and a double-click makes an empty clip in it — MIDI on a notes
            // track, audio on one that plays audio.
            SlotState::Empty if editable || column.notes => {
                let response = ui.interact(rect.intersect(clip), id.with(scene), Sense::click());
                response.widget_info(|| {
                    let label = format!("Empty slot on {} (scene {number})", column.name);
                    egui::WidgetInfo::labeled(egui::Role::Button, true, label)
                });
                Some(response)
            }
            SlotState::Empty => None,
            SlotState::EmptyStop => Some(widgets::button_area(
                ui,
                rect.intersect(clip),
                id.with(scene),
                format!("Stop {} (scene {number})", column.name),
            )),
            _ => {
                let verb = if slot.state == SlotState::Playing { "Stop" } else { "Launch" };
                let label = format!("{verb} {name} on {} (scene {number})", column.name);
                let response = ui.interact(launch_rect.intersect(clip), id.with(scene), sense);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
                Some(response)
            }
        };
        let select = selectable.then(|| {
            let name_rect = Rect::from_min_max(Pos2::new(launch_rect.right(), rect.top()), rect.max);
            let label = format!("Select {name} on {} (scene {number})", column.name);
            let response = ui.interact(name_rect.intersect(clip), id.with(("select", scene)), sense);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            response
        });
        // A press held on the clip's name selects the slot at once, as the click will: a drag
        // from it starts as a drag, and a view switch under the held press (Tab) carries the
        // clip before the pointer has moved enough for the drag to be decided.
        // A press with Ctrl or Shift, or on one of several slots selected, waits for its click
        // (or its drag, which carries them all).
        if let Some(select) = &select
            && select.is_pointer_button_down_on()
            && ui.input(|i| i.pointer.primary_down() && !i.modifiers.command && !i.modifiers.shift)
            && !state.in_several(key)
        {
            state.select_slot(column.track, scene);
        }
        let hover = [&launch, &select].into_iter().flatten().map(|r| widgets::hover(ui, r)).fold(0.0, f32::max);
        // The clip's element is entered once its responses exist, with their hover, so
        // `clip:hover` matches it (#1241).
        let hovered = [&launch, &select].into_iter().flatten().any(egui::Response::hovered);
        let selected = state.slot_picked(key);
        let plain = plain_clip(has_clip, clip_color, slot, selectable && selected, hovered);
        let clip_style = has_clip
            .then(|| slot_clip(clip_color, slot, selectable && selected).pointer(hovered, false, false).enter());
        let hover_fill = clip_style.as_ref().and_then(|clip| {
            let rest = || slot_clip(clip_color, slot, selectable && selected).style();
            hover_fill(ui, clip, rest, id.with(("hover-fill", scene)), hovered, hover)
        });
        let pulse = if slot.state == SlotState::Queued { motion::pulse(ui.ctx()) } else { 1.0 };
        // The launch button launches as the pointer goes down, and releases a gate or repeat
        // clip as it goes up. A playing trigger clip's press stops it instead.
        if slot.state != SlotState::Empty
            && let Some(response) = &launch
            && crate::session::slot_launch::press_and_release(
                ui,
                response,
                column.track,
                scene,
                slot.launch,
                slot.state == SlotState::Playing,
                actions,
            )
            && selectable
            && !state.keep_selection_on_launch
        {
            state.select_slot(column.track, scene);
        }
        if !has_clip
            && (column.notes || column.plays_audio)
            && !state.double_click_does_nothing
            && launch.as_ref().is_some_and(Response::double_clicked)
        {
            actions.push(Action::new("clip.create", json!({ "track": column.track.0, "scene": scene })));
            // The new clip is selected, so the detail area shows it.
            state.select_slot(column.track, scene);
        }
        if select.as_ref().is_some_and(Response::clicked) {
            state.click_slot(key, ui.input(|i| i.modifiers));
            // An empty slot shows its track's devices (#950).
            if !has_clip {
                state.devices_clicked = true;
            }
        }
        if has_clip
            && (select.as_ref().is_some_and(Response::double_clicked)
                || launch.as_ref().is_some_and(Response::double_clicked))
        {
            state.select_slot(column.track, scene);
            state.clip_opened = true;
        }
        if editable {
            // The slot's rename draft dies with its menu — either of the slot's two responses may
            // host it, so the check is once for the pair: a reopen starts from the name as it is
            // now.
            let menu_open = [&launch, &select].into_iter().flatten().any(egui::Response::context_menu_opened);
            if !menu_open {
                ui.ctx().data_mut(|d| d.remove::<String>(Id::unique(("slot-rename", column.track, scene))));
            }
            for response in [&launch, &select].into_iter().flatten() {
                // A click into a slot, its launch mark too, takes the focus off the tracks, so
                // the edit keys (Delete, Ctrl+C) no longer act on a track selected before it,
                // whether or not the launch selects the slot.
                if response.clicked() || response.secondary_clicked() {
                    state.track_focus = false;
                }
                // A press held on a slot with a clip, either control, can be carried by a view
                // switch before the drag is decided, as a clip's press is in the Arrangement
                // view. An empty slot has no clip to carry, so it never records. A press that
                // is let go dies at the frame's start (`begin_clip_carry`), even when this
                // slot has scrolled away by then. A carried press is never a click, so the
                // press itself takes the focus off the tracks, as the click would.
                if has_clip && response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) {
                    state.pressed_slot = Some(key);
                    state.track_focus = false;
                }
                // An empty slot is selected by a click, any slot by a right-click: Ctrl+C and
                // Ctrl+V act on it. A slot selects its track with it, as a clip's does, so the
                // detail area and auto-arm (#834) follow it.
                if !has_clip && response.clicked() {
                    state.click_slot(key, ui.input(|i| i.modifiers));
                }
                // A right-click on one of several slots keeps them, for its menu to act on.
                if response.secondary_clicked() && !state.in_several(key) {
                    state.select_slot(column.track, scene);
                }
                if has_clip && response.drag_started_by(egui::PointerButton::Primary) {
                    if !state.in_several(key) {
                        state.select_slot(column.track, scene);
                    }
                    state.slot_drag = Some(key);
                }
                // A drag from an empty slot draws a rectangle over the slots (#1317).
                if !has_clip && response.drag_started_by(egui::PointerButton::Primary) {
                    state.select_slot(column.track, scene);
                    state.slot_rect = Some((key, key));
                }
                // The slot's menu, and a clip's launch settings under it.
                // The menu stays open on a click inside: the rename's field and button live here.
                crate::kit::menu::show(
                    egui::Popup::context_menu(response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
                    |ui| {
                        let clip = slot.clip.filter(|_| has_clip).map(|id| (id, slot.color));
                        menus::slot_menu(ui, column.track, scene, &slot.name, clip, can_paste, actions);
                        if let Some(launch) = slot.launch {
                            crate::kit::menu::separator(ui);
                            crate::session::slot_launch::launch_menu(ui, column.track, scene, launch, actions);
                        }
                    },
                );
            }
        } else if let (Some(response), Some(launch)) = (&launch, slot.launch) {
            egui::Popup::context_menu(response)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| crate::session::slot_launch::launch_menu(ui, column.track, scene, launch, actions));
        }
        // The name's place, for a rename in place (Ctrl+R).
        let pass = ui.ctx().cumulative_pass_nr();
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::unique((crate::app::NAME_RECT_SLOT, u64::from(column.track.0), scene as u64)),
                crate::app::NameSpot {
                    rect,
                    pass,
                    fill: color_picker::fill(slot.color.unwrap_or(column.color), false),
                    text: theme::text_on(color_picker::fill(slot.color.unwrap_or(column.color), false)),
                    size: theme::TEXT,
                },
            );
        });
        let el = clip_style.as_ref().unwrap_or(&slot_style);
        let looks = (el, plain.as_ref());
        slot_cell(
            painter,
            rect,
            looks,
            native,
            column,
            slot,
            (hover, hover_fill),
            pulse,
            progress,
            selectable && selected,
        );
        if column.armed && !has_clip && column.kind == ColumnKind::Track {
            let recording = column.recording == Some(scene);
            let (track, name) = (column.track.0, column.name.as_str());
            crate::session::record_controls::slot_record(
                ui,
                painter,
                rect.intersect(clip),
                LAUNCH_WIDTH,
                track,
                name,
                number,
                recording,
                actions,
            );
        }
        // An empty slot selected: alone, outlined; among several, tinted with the selection
        // color, so a block of them reads as one area rather than a stack of outlines.
        if selected && !selectable {
            let outline = slot_style.border();
            if state.in_several(key) {
                let tint = crate::kit::selection::fill(&slot_style).unwrap_or(outline);
                painter.rect_filled(rect, 0.0, tint.gamma_multiply(0.35));
            } else {
                painter.rect_stroke(rect, 0.0, theme::hairline(outline), StrokeKind::Inside);
            }
        }
        painter.hline(span, rect.bottom() + 0.5, theme::hairline(bands.lines.slot));
    }

    if !column.kind.has_slots() {
        // Buses and returns have no slots, but the scene lines run through them.
        for scene in 0..scenes {
            painter.hline(
                span,
                top + scene as f32 * slot_pitch() + slot_height() + 0.5,
                theme::hairline(bands.lines.slot),
            );
        }
        return;
    }
    // Under the last scene: the track's stop button.
    let stop_top = top + scenes as f32 * slot_pitch();
    let stop_rect = Rect::from_x_y_ranges(span, egui::Rangef::new(stop_top, stop_top + slot_height()));
    if !stop_rect.intersects(clip) {
        return;
    }
    let response =
        widgets::button_area(ui, stop_rect.intersect(clip), id.with("stop"), format!("Stop {}", column.name));
    let target = MappingTarget::Stop { track: column.track };
    if response.clicked() {
        if mapping {
            state.launch_keys.pick(target);
        } else {
            actions.push(Action::new("track.stop", json!({ "track": column.track.0 })));
        }
    }
    // The stop button is `slot[kind="stop"]`, `[queued]` while its stop waits for the beat. A rule
    // for every stop button hides the base sheet's `[queued]` one, so a theme states it too.
    let el = crate::kit::element::SLOT
        .attribute("kind", "stop")
        .response(&response)
        .attr(Queued, column.stop_queued)
        .enter();
    // Over the region it is in, as the panels are: a step brighter under the pointer.
    let native_fill = motion::mix(
        crate::kit::style_class::surface_or(el.look_hovered(false).background()),
        el.look_hovered(true).background(),
        widgets::hover(ui, &response),
    );
    let (fill, color) = (el.background_or(native_fill), el.color());
    painter.rect_filled(stop_rect, 0.0, fill);
    let square = Rect::from_center_size(stop_rect.center(), Vec2::splat(7.0));
    painter.rect_stroke(square, 0.0, theme::hairline(color), StrokeKind::Inside);
    if mapping {
        crate::session::launch_keys::overlay(
            painter,
            stop_rect,
            label(target),
            state.launch_keys.mode.selected == Some(target),
            0.0,
        );
    }
}

/// What a clip's hover keeps while it fades out: the theme's background for the hovered clip, if
/// it gives one.
#[derive(Clone, Copy, PartialEq)]
struct HoverFill {
    fill: Option<Color32>,
}

/// The background a theme gives a hovered clip (`clip:hover { background-color }`), kept while
/// the clip's hover fades out after the pointer leaves; `None` leaves the lighter mix. Only a
/// background that differs from the clip's own counts: a `clip { background-color }` alone is
/// not a hover's, and the clip's own fill is its color.
fn hover_fill(
    ui: &Ui,
    clip: &crate::kit::element::Entered,
    rest: impl FnOnce() -> Option<crate::kit::element::Computed>,
    key: egui::Id,
    hovered: bool,
    hover: f32,
) -> Option<Color32> {
    // Read, not written, in the frames nothing changes: this runs for every clip in every frame.
    let stored = ui.data(|d| d.get_temp::<HoverFill>(key));
    if !hovered {
        if hover > 0.0 {
            return stored.and_then(|s| s.fill);
        }
        if stored.is_some() {
            ui.data_mut(|d| d.remove::<HoverFill>(key));
        }
        return None;
    }
    let style = clip.style()?;
    // The clip's style at rest, beside it under the same slot: a background that is the same is
    // the clip's own, not the hover's.
    let rest = rest().map(|rest| rest.background);
    let fill = (style.authored.background && Some(style.background) != rest).then_some(style.background);
    let now = HoverFill { fill };
    if stored != Some(now) {
        ui.data_mut(|d| d.insert_temp(key, now));
    }
    fill
}

/// A slot's clip as the sheet sees it: `clip` with its `[color]`, `[playing]`, `[queued]`,
/// `[selected]` and, while it is deactivated, `[muted]`.
fn slot_clip(
    color: Color32,
    slot: &crate::interaction::grid::Slot,
    selected: bool,
) -> crate::kit::element::Builder<'static> {
    crate::kit::element::CLIP
        .color(color)
        .attr(Playing, slot.state == SlotState::Playing)
        .attr(Queued, slot.state == SlotState::Queued)
        .attr(Selected, selected)
        .attr(Muted, !slot.enabled)
}

/// A slot's clip without the states a rule is compared for (`clip[queued]`, `[muted]`,
/// `[selected]`), for what such a rule changes: looked up only when the clip has one of them,
/// beside the clip itself, and with what the drawn clip has besides them (its color, `[playing]`,
/// the pointer over it) so that a `clip:hover` rule is not taken for a state's.
fn plain_clip(
    has_clip: bool,
    color: Color32,
    slot: &crate::interaction::grid::Slot,
    selected: bool,
    hovered: bool,
) -> Option<crate::kit::element::Look> {
    let stated = !slot.enabled || slot.state == SlotState::Queued || selected;
    (has_clip && stated).then(|| {
        crate::kit::element::CLIP
            .color(color)
            .attr(Playing, slot.state == SlotState::Playing)
            .pointer(hovered, false, false)
            .probe()
    })
}

/// The color a slot's clip takes while it is deactivated, read before the slot and the clip are
/// entered: the `background-color` of `clip[muted]`.
#[derive(Clone, Copy)]
struct SlotNative {
    /// A deactivated clip's gray, and what a muted track's clips are mixed toward.
    muted: Color32,
}

impl SlotNative {
    fn read() -> Self {
        Self { muted: crate::kit::element::CLIP.attr(Muted, true).look().background() }
    }
}

/// `hover` is how far the pointer's hover has come (0 to 1), with the theme's hovered background
/// if it gives one. `el` is the slot's clip, or the slot where it has none.
#[allow(clippy::too_many_arguments)]
fn slot_cell(
    painter: &egui::Painter,
    rect: Rect,
    (el, plain): (&crate::kit::element::Entered, Option<&crate::kit::element::Look>),
    native: SlotNative,
    column: &Column,
    slot: &crate::interaction::grid::Slot,
    (hover, hover_fill): (f32, Option<Color32>),
    pulse: f32,
    progress: Option<f32>,
    selected: bool,
) {
    let track_color = rgb(column.color);
    // A clip slot is filled with the clip's color (its track's unless it has its own).
    let clip_color = slot.color.map_or(track_color, rgb);
    // A selected clip that plays is filled with the selection color every selected clip and
    // header shares (Settings › Appearance › Selection color); `None` keeps its own color.
    let holds_clip = matches!(slot.state, SlotState::Stopped | SlotState::Queued | SlotState::Playing);
    let selection_fill =
        (selected && holds_clip && slot.enabled && !column.mute).then(|| crate::kit::selection::fill(el)).flatten();
    let textured = crate::kit::style_class::track_artwork(el);
    // An empty slot is tinted with its track's color, unless the sheet gives it a background
    // (`slot { background-color }`).
    let empty = el.background_or(motion::mix(
        crate::kit::style_class::surface_or(el.background()),
        track_color,
        if column.mute { EMPTY_TINT / 2.0 } else { EMPTY_TINT },
    ));
    let mark_rect =
        |size: f32| Rect::from_min_size(Pos2::new(rect.left() + PAD, rect.center().y - size / 2.0), Vec2::splat(size));
    let name_rect = Rect::from_min_max(
        Pos2::new(rect.left() + PAD + CLIP_MARK + PAD, rect.top()),
        Pos2::new(rect.right() - PAD, rect.bottom()),
    );
    let font = theme::ui_font(theme::TEXT);
    // A state's colors: the sheet's for the state (`clip[muted]`, `[queued]`, `[selected]`)
    // where they differ from the plain clip's, else the native ones.
    let state = el.look();
    let plain = plain.cloned().unwrap_or_default();
    // What a muted track's clips are mixed toward: the gray of a deactivated clip.
    let muted = native.muted;
    // A clip under the pointer: `base` toward the theme's hovered background, or lighter.
    let lit = |base: Color32, light: f32| match hover_fill {
        Some(fill) => motion::mix(motion::mix(base, Color32::WHITE, light), fill, hover),
        None => motion::mix(base, Color32::WHITE, light + 0.14 * hover),
    };
    // The stop button's slot over the region it is in, as the stop button under the slots is.
    let stop_surface =
        crate::kit::style_class::surface_or(crate::kit::element::SLOT.attribute("kind", "stop").look().background());
    match slot.state {
        SlotState::Empty => {
            if !textured {
                painter.rect_filled(rect, 0.0, empty);
            }
        }
        SlotState::EmptyStop => {
            if textured {
                // Blend hover over artwork; a replacement-alpha background fill
                // would erase the texture on native GPU surfaces.
                painter.rect_filled(rect, 0.0, stop_surface.gamma_multiply(hover));
            } else {
                painter.rect_filled(rect, 0.0, motion::mix(empty, stop_surface, hover));
            }
            let mark = crate::kit::element::SLOT_MARK.look().color();
            painter.rect_filled(mark_rect(EMPTY_MARK), 0.0, mark);
        }
        SlotState::Stopped | SlotState::Queued => {
            // The clip in its color, lighter under the pointer; a deactivated clip is gray
            // (`clip[muted]`); a selected one the selection color.
            let base = if let Some(fill) = selection_fill {
                fill
            } else if !slot.enabled {
                state.unlike(&plain, crate::kit::element::Paint::Background, native.muted)
            } else if slot.state == SlotState::Queued {
                state.unlike(&plain, crate::kit::element::Paint::Background, clip_color)
            } else {
                clip_color
            };
            let fill = lit(base, 0.0);
            let fill = if column.mute { motion::mix(muted, fill, 0.45) } else { fill };
            painter.rect_filled(rect, 0.0, fill);
            crate::kit::liquid::paint(painter, rect, el, fill, crate::kit::liquid::Surface::Clip);
            // The clip's own `color`, not the text color a view's rule gives everything in it.
            let ink = el.own_color_or(if slot.enabled { theme::text_on(fill) } else { el.color() });
            let (mark, text) = (ink, ink);
            if slot.state == SlotState::Queued {
                painter.rect_filled(mark_rect(CLIP_MARK), 0.0, mark.gamma_multiply(0.5));
                // The outline breathes while the clip waits for its launch (`clip[queued]`'s
                // border color).
                let accent = state.border().gamma_multiply(0.45 + 0.55 * pulse);
                painter.rect_stroke(mark_rect(CLIP_MARK), 0.0, theme::hairline(accent), StrokeKind::Outside);
                painter.rect_stroke(rect, 0.0, theme::hairline(accent), StrokeKind::Inside);
            } else {
                // The mark is the shape its click does: a play triangle while stopped.
                let box_rect = mark_rect(CLIP_MARK);
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        box_rect.center() + Vec2::new(-3.0, -5.0),
                        box_rect.center() + Vec2::new(5.0, 0.0),
                        box_rect.center() + Vec2::new(-3.0, 5.0),
                    ],
                    mark,
                    egui::Stroke::NONE,
                ));
            }
            widgets::text_in(painter, name_rect, Align2::LEFT_CENTER, &slot.name, font, text);
        }
        SlotState::Playing => {
            // A playing clip keeps its color, brighter, so the column still reads as its track;
            // a selected one is the selection color.
            let fill = selection_fill.map_or_else(|| lit(clip_color, 0.10), |fill| lit(fill, 0.0));
            let fill = if column.mute { motion::mix(muted, fill, 0.45) } else { fill };
            painter.rect_filled(rect, 0.0, fill);
            crate::kit::liquid::paint(painter, rect, el, fill, crate::kit::liquid::Surface::Clip);
            let ink = el.own_color_or(theme::text_on(fill));
            // The mark is the shape its click does: a stop square while playing. A stopped
            // clip's mark is the play triangle the same way, for its click's launch.
            painter.rect_filled(
                Rect::from_center_size(mark_rect(CLIP_MARK).center(), Vec2::splat(CLIP_MARK - 2.0)),
                0.0,
                ink,
            );
            widgets::text_in(painter, name_rect, Align2::LEFT_CENTER, &slot.name, font, ink);
            let done = progress.unwrap_or(1.0).clamp(0.0, 1.0);
            let line =
                Rect::from_min_size(Pos2::new(rect.left(), rect.bottom() - 3.0), Vec2::new(rect.width() * done, 3.0));
            painter.rect_filled(line, 0.0, ink);
        }
    }
    // A clip in the selection color keeps its own color down its leading edge, as an arrangement
    // clip does.
    if selection_fill.is_some() {
        let edge = Rect::from_min_size(rect.min, Vec2::new(SELECTED_BAND, rect.height()));
        painter.rect_filled(edge, 0.0, clip_color);
    }
    if holds_clip && column.frozen.is_some() {
        painter.rect_filled(rect, 0.0, crate::kit::mixer_controls::frozen_veil("clip"));
    }
    // A selected clip is outlined as a selected arrangement clip is; a queued one keeps its
    // breathing outline.
    if selected && slot.state != SlotState::Queued {
        let outline = state.border();
        painter.rect_stroke(rect, 0.0, egui::Stroke::new(2.0, outline), StrokeKind::Inside);
    }
}

#[allow(clippy::too_many_arguments)]
fn scene_column(
    ui: &Ui,
    painter: &egui::Painter,
    span: egui::Rangef,
    top: f32,
    grid: &TrackGrid,
    state: &mut SessionViewState,
    lines: Lines,
    actions: &mut Vec<Action>,
) {
    let _style_class = crate::kit::element::SCENE_COLUMN.enter();
    let clip = painter.clip_rect();
    for scene in &grid.scenes {
        let y = top + (scene.number - 1) as f32 * slot_pitch();
        let rect = Rect::from_x_y_ranges(span, egui::Rangef::new(y, y + slot_height()));
        if !rect.intersects(clip) {
            continue;
        }
        let label = if scene.name.is_empty() {
            format!("{} scene {}", if scene.playing { "Stop" } else { "Launch" }, scene.number)
        } else {
            format!("{} scene {} {}", if scene.playing { "Stop" } else { "Launch" }, scene.number, scene.name)
        };
        let response = widgets::button_area(ui, rect.intersect(clip), Id::unique(("scene", scene.number)), label);
        let target = MappingTarget::Scene { scene: scene.number.saturating_sub(1) };
        if response.clicked() {
            let modifiers = ui.input(|i| i.modifiers);
            if state.launch_keys.mode.on {
                state.launch_keys.pick(target);
            } else if modifiers.command || modifiers.shift {
                state.click_scene(&grid.scenes, scene.id, modifiers);
            } else if scene.playing {
                // A playing row's click stops its clips; anything else launches.
                actions.push(Action::new("scene.stop", json!({ "scene": scene.number - 1 })));
            } else {
                actions.push(Action::new("scene.launch", json!({ "scene": scene.number - 1 })));
            }
            if !(state.launch_keys.mode.on || modifiers.command || modifiers.shift) {
                state.selected_scenes.clear();
                state.scene_anchor = Some(scene.id);
            }
        }
        // The menu of a scene that is not selected is for that scene alone.
        if response.secondary_clicked() && !state.selected_scenes.contains(&scene.id) {
            state.selected_scenes.clear();
        }
        let picked = state.picked_scenes().contains(&scene.id);
        let with = if picked { state.picked_scenes() } else { &[] };
        // A click in the menu's text fields keeps it open; its buttons close it.
        egui::Popup::context_menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            crate::kit::menu::scrolled(ui, |ui| menus::scene_menu(ui, &scene.menu(grid.scenes.len(), with), actions))
        });
        // The scene's button `scene#scene-N`, `[playing]` while its row plays: its fill a step
        // brighter under the pointer and the playing one faded in, its glyph's ink likewise.
        // The name's ink, read outside the button, whose own `color` a label inside it would inherit.
        let name_ink = crate::kit::element::name_ink();
        let crate::kit::widgets::Lit { el, toggle, lit: playing } = crate::kit::widgets::lit_toggle_state(
            ui,
            &response,
            crate::kit::element::SCENE.id(&format!("scene-{}", scene.number)).attr(Selected, picked),
            &[Playing],
            scene.playing,
        );
        let (fill, glyph_ink) = toggle.at(playing);
        painter.rect_filled(rect, 0.0, fill);
        // The row's glyph: the play arrow while its clips wait for a launch, the stop square
        // while the row plays — the click does what the glyph says.
        let glyph = Rect::from_min_size(
            Pos2::new(rect.left() + PAD, rect.center().y - SLOT_GLYPH / 2.0),
            Vec2::splat(SLOT_GLYPH),
        );
        crate::kit::widgets::play_glyph(painter, glyph.center(), scene.playing, el.own_color_or(glyph_ink), SLOT_GLYPH);
        let inner = rect.shrink2(Vec2::new(PAD, 0.0));
        let mut name = scene.name.clone();
        if let Some(tempo) = scene.tempo_bpm {
            name = format!("{name} {tempo:.0}").trim().to_string();
        }
        if let Some(ts) = scene.time_signature {
            name = format!("{name} {}/{}", ts.numerator, ts.denominator).trim().to_string();
        }
        let number = scene.number.to_string();
        widgets::text_in(
            painter,
            inner,
            Align2::RIGHT_CENTER,
            &number,
            theme::mono_font(theme::TEXT_SMALL),
            crate::kit::element::LABEL.attribute("kind", "scene-number").look().color(),
        );
        let name_rect = Rect::from_min_max(
            Pos2::new(glyph.right() + PAD, inner.top()),
            Pos2::new(inner.right() - 18.0, inner.bottom()),
        );
        widgets::text_in(
            painter,
            name_rect,
            Align2::LEFT_CENTER,
            &name,
            theme::ui_font(theme::TEXT),
            el.color_or(name_ink),
        );
        // A selected scene is outlined as a selected slot is.
        if picked {
            painter.rect_stroke(rect, 0.0, egui::Stroke::new(2.0, el.border()), StrokeKind::Inside);
        }
        if state.launch_keys.mode.on {
            crate::session::launch_keys::overlay(
                painter,
                rect,
                grid.mapped_to(target),
                state.launch_keys.mode.selected == Some(target),
                18.0,
            );
        }
        painter.hline(span, rect.bottom() + 0.5, theme::hairline(lines.slot));
    }
    let stop_top = top + grid.scenes.len() as f32 * slot_pitch();
    let rect = Rect::from_x_y_ranges(span, egui::Rangef::new(stop_top, stop_top + slot_height()));
    if rect.intersects(clip) {
        let response = widgets::button_area(ui, rect.intersect(clip), Id::unique("stop-all"), "Stop all clips");
        if response.clicked() {
            actions.push(Action::new("launcher.stopAll", json!({})));
        }
        // `scene[kind="stop-all"]`, under the scenes.
        let el = crate::kit::element::SCENE.attribute("kind", "stop-all").response(&response).enter();
        painter.rect_filled(
            rect,
            0.0,
            el.background_or(motion::mix(
                crate::kit::style_class::surface_or(el.look_hovered(false).background()),
                el.look_hovered(true).background(),
                widgets::hover(ui, &response),
            )),
        );
        let ink = el.color();
        let square = Rect::from_min_size(Pos2::new(rect.left() + PAD, rect.center().y - 3.5), Vec2::splat(7.0));
        painter.rect_stroke(square, 0.0, theme::hairline(ink), StrokeKind::Inside);
        let text = Rect::from_min_max(Pos2::new(square.right() + PAD, rect.top()), rect.max);
        widgets::text_in(painter, text, Align2::LEFT_CENTER, "Stop all", theme::ui_font(theme::TEXT), ink);
    }
    // Under Stop all, a scene added after the last one: the way to a first scene too, when a
    // project has none (an imported one) and no scene's menu to insert one from.
    let add = Rect::from_x_y_ranges(
        span,
        egui::Rangef::new(stop_top + slot_pitch(), stop_top + slot_pitch() + slot_height()),
    );
    if add.intersects(clip) {
        let response = widgets::button_area(ui, add.intersect(clip), Id::unique("add-scene"), "Add a scene");
        if response.clicked() {
            actions.push(Action::new("scene.insert", json!({})));
        }
        // `scene[kind="add"]`, under Stop all.
        let el = crate::kit::element::SCENE.attribute("kind", "add").response(&response).enter();
        painter.rect_filled(
            add,
            0.0,
            el.background_or(motion::mix(
                crate::kit::style_class::surface_or(el.look_hovered(false).background()),
                el.look_hovered(true).background(),
                widgets::hover(ui, &response),
            )),
        );
        let text = Rect::from_min_max(Pos2::new(add.left() + PAD, add.top()), add.max);
        widgets::text_in(painter, text, Align2::LEFT_CENTER, "+ Scene", theme::ui_font(theme::TEXT), el.color());
    }
}

#[cfg(test)]
#[path = "session_view_tests.rs"]
mod tests;
