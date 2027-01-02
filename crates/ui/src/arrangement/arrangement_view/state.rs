// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Arrangement's view state: zoom, scroll, selection, the drag under way and the settings it was given.

use super::*;
use crate::kit::time_axis::{ARRANGEMENT_BEAT_WIDTHS, clamp_beat_width};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum RowClick {
    // Includes signature handles. Only a stopped click saves a start marker to restore.
    Ruler(Option<f64>),
    Brace,
}

#[derive(Clone, Copy)]
pub(super) enum PreviousClick {
    Earlier(RowClick),
    // egui gives the widget one clicked response for the whole frame. Check both
    // releases against the control before treating that response as a pair.
    ThisFrame { first: Pos2, second: Pos2 },
}

impl ArrangementViewState {
    pub(super) fn take_row_click(&mut self, ui: &Ui) -> Option<PreviousClick> {
        if !ui.input(|i| i.pointer.any_click()) {
            return None;
        }
        let previous = self.row_click.take();
        let (delay, reach) =
            ui.ctx().options(|o| (o.input_options.max_double_click_delay, o.input_options.max_click_dist));
        ui.input(|i| {
            let mut releases = i.events.iter().rev().filter_map(|event| match event {
                egui::Event::PointerButton { pos, button, pressed: false, .. } => Some((*button, *pos)),
                _ => None,
            });
            let primary = egui::PointerButton::Primary;
            let (button, second) = releases.next()?;
            if button != primary {
                return None;
            }
            if let Some((button, first)) = releases.next() {
                let pair = i.pointer.button_double_clicked(primary) || i.pointer.button_triple_clicked(primary);
                return (pair && button == primary && first.distance(second) < reach)
                    .then_some(PreviousClick::ThisFrame { first, second });
            }
            let (target, pos, then) = previous?;
            (i.time - then < delay && pos.distance(second) < reach).then_some(PreviousClick::Earlier(target))
        })
    }
}

/// What a drag in the loop brace row changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LoopGrab {
    /// Draws a new region from this beat (on the grid) to the pointer.
    New(f64),
    Start,
    End,
    /// Moves the whole region; the pointer was this many beats into it.
    Body(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    Volume,
    Pan,
}

/// A clip being dragged: where it came from, its unsnapped start and the lane under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ClipDrag {
    pub(super) track: TrackId,
    pub(super) clip: ClipId,
    pub(super) start: f64,
    pub(super) target: TrackId,
    /// Where the dragged clip started: the other selected clips move by as much as it does.
    pub(super) origin: f64,
    /// Ctrl (Cmd) was held as the drag began (Shift with Ctrl+drag selecting time): the clips
    /// are copied rather than moved.
    pub(super) copy: bool,
    /// The pointer is in the empty space under the tracks: dropped there, the clips go to a new
    /// track of their kind.
    pub(super) new_track: bool,
}

/// Which of a clip's edges is dragged. Its loop is turned on in its properties (the Loop
/// switch), never by an edge (#700); a looping clip's right edge goes on as far as it is dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EdgeGrab {
    Left,
    Right,
}

/// A clip of a selection just moved or trimmed: where it is drawn until the project has it
/// ([`ArrangementViewState::settling`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Settling {
    pub(super) key: (TrackId, ClipId),
    pub(super) from: f64,
    pub(super) to: f64,
    pub(super) moved: bool,
    pub(super) until: u64,
}

/// A clip's edge being dragged: the clip, which grip, and the beat the edge is at so far;
/// the beat it was at and where the button went down, which the edge follows the pointer from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EdgeDrag {
    pub(super) key: (TrackId, ClipId),
    pub(super) grab: EdgeGrab,
    pub(super) raw: f64,
    pub(super) from: f64,
    pub(super) origin: f32,
}

/// Which end of a clip a fade belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FadeEdge {
    In,
    Out,
}

/// A fade handle being dragged: the clip, which fade, and its length so far in beats before
/// snapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FadeDrag {
    pub(super) key: (TrackId, ClipId),
    pub(super) edge: FadeEdge,
    pub(super) raw: f64,
    /// The fade's length when the drag started: the other selected clips' fades change by as
    /// much as this one has moved from it (#715).
    pub(super) from: f64,
}

/// A fade's curve handle being dragged: the clip, which fade, the curve so far, and how far
/// below the handle's center the pointer took hold of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CurveDrag {
    pub(super) key: (TrackId, ClipId),
    pub(super) edge: FadeEdge,
    pub(super) curve: f64,
    pub(super) grab: f32,
}

/// A volume or pan being dragged in a track header: the track whose field took the pointer, which
/// control, the value it had when the drag started and the value it has now, and the tracks the
/// drag moves — the whole selection while the track is part of one, so they move in proportion.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ValueDrag {
    pub(super) track: TrackId,
    pub(super) control: Control,
    pub(super) now: f64,
    pub(super) tracks: Vec<TrackId>,
}

/// What the view keeps between frames: scrolling, zoom, lane heights, the header column, the
/// selected clip and whatever is being dragged.
/// The Arrangement's tools (#991), chosen on its toolbar or with the tool keys while it has the
/// focus: what a press on a clip or a lane does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArrangementTool {
    /// Moves, trims and selects clips, as the view does without a toolbar.
    #[default]
    Select,
    /// A drag selects time, across the tracks it crosses.
    Range,
    /// A click cuts a clip where it is clicked (on the grid; Alt: free).
    Split,
    /// A click deletes a clip.
    Erase,
    /// A drag on a lane makes an empty clip as long as the drag.
    Draw,
    /// A click mutes a clip, or unmutes it.
    Mute,
}

impl ArrangementTool {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::Select, "Select"),
        (Self::Range, "Range"),
        (Self::Split, "Split"),
        (Self::Erase, "Erase"),
        (Self::Draw, "Draw"),
        (Self::Mute, "Mute"),
    ];
}

#[derive(Debug)]
pub struct ArrangementViewState {
    pub scroll: Vec2,
    /// Points per beat.
    pub beat_width: f32,
    /// The furthest beat a zoom at the pointer has shown at the view's right edge: the timeline
    /// scrolls at least that far, so zooming past the end of the content keeps the time under
    /// the pointer in place instead of pulling the view back (#910).
    pub(super) zoom_reach: f64,
    /// The timeline's width in points as it was drawn, for a surface zoom that has no pointer.
    /// Zero until the first frame.
    pub(super) viewport_width: f32,
    /// The beat width that shows the project whole, as the wheel's zoom allows: a long project
    /// may be drawn below one point a beat.
    pub(super) fit_beat_width: f32,
    /// The tracks whose rows are returns: their height starts from the return setting and is
    /// stored apart from the ordinary lanes' default height.
    pub(super) return_tracks: HashSet<TrackId>,
    /// How far the return rows are scrolled down, in points, where a short view has no room for all
    /// of them above Main's row (#1798).
    pub(super) returns_scroll: f32,
    /// The Arrangement's own grid, which its lines are drawn from and clips, fades, points and
    /// ruler clicks snap to: adaptive or fixed, triplets, snap on or off, as the piano roll's.
    /// It is apart from the control bar's launch quantisation.
    pub grid: PianoGrid,
    /// Track headers on the left of the timeline instead of the right.
    pub headers_left: bool,
    /// The return tracks' rows are left out (the "Hide FX tracks" button by the ruler).
    pub returns_hidden: bool,
    /// The bus tracks' rows are left out (the "Hide buses" button beside it).
    pub buses_hidden: bool,
    /// Whole tracks have been copied, so a header's menu can paste them (#919); the window says
    /// so each frame.
    pub tracks_copied: bool,
    /// Tracks whose take lanes are folded away (Hide take lanes in the lane's menu).
    pub takes_hidden: HashSet<TrackId>,
    /// The take piece a right-click on a take lane was over (track, take number, piece from 0),
    /// which the lane's Recolor colors (#989).
    pub(super) take_piece: Option<(TrackId, usize, usize)>,
    /// The height a take lane was dragged to (its track and number, #1078); the rest are as tall
    /// as a track.
    pub(super) take_heights: HashMap<(TrackId, usize), f32>,
    /// The area painted across a track's take lanes with Ctrl and a drag (#1078), which Delete
    /// and Cut act on.
    pub take_area: Option<TakeArea>,
    /// Take pieces picked with Ctrl and a click (track, take number, piece from 0), which Delete
    /// deletes (#989).
    pub take_selected: Vec<(TrackId, usize, usize)>,
    /// Take lanes picked by a click on their headers, all of one track (track, take number), which
    /// Delete deletes. A press anywhere else lets go of them.
    pub take_lanes_picked: Vec<(TrackId, usize)>,
    /// Where the take lanes' headers were drawn last frame.
    pub(super) take_headers: Vec<Rect>,
    /// The take lane heard in place of its track (track, take number), as the session says
    /// (`take.solo`): its S lit and the track's lane grayed.
    pub take_solo: Option<(TrackId, usize)>,
    /// Moved clips stack on others instead of replacing them: audio clips, MIDI clips.
    pub stack_audio: bool,
    pub stack_midi: bool,
    /// How a drag over a clip selects time (Settings › Arrangement › Time selection): with Ctrl
    /// held when true; from the clip's upper half when false. A drag on empty lanes or on the ruler selects time either way.
    pub time_select_ctrl: bool,
    /// The toolbar shows (Settings › Arrangement › Toolbar, #991), the tool chosen on it, the
    /// keys of the tool actions for its tooltips, and whether the view has the focus: the tool
    /// keys act on it, and it is outlined.
    pub toolbar: bool,
    pub tool: ArrangementTool,
    pub tool_keys: Vec<Option<String>>,
    /// The keys of the grid's snap, narrower, wider and triplet (`GRID_KEYS`), as its menus
    /// show them; the window sets them.
    pub grid_keys: [String; 4],
    pub has_focus: bool,
    /// Alt held while an audio clip's edge is dragged stretches its audio to the new length
    /// (Settings › Arrangement › Ctrl+Alt-drag on an edge stretches audio).
    pub stretch_alt: bool,
    /// A double-click on an empty spot of a lane does nothing (Settings › Arrangement ›
    /// Double-click makes a clip is off); by default it makes an empty clip of the track's kind.
    pub double_click_does_nothing: bool,
    /// The installed plug-ins that edit clips (ARA), by name and spec: an audio clip's menu
    /// offers to open the clip in each ([`Session::ara_plugins`](suhina_session::Session)). The
    /// window sets it when the catalog or project changes.
    pub ara_plugins: Vec<(String, String)>,
    pub ara_in_use: Vec<(TrackId, String)>,
    /// The catalog and project revisions `ara_plugins` and `ara_in_use` were built for.
    pub ara_menu_key: Option<(u64, u64)>,
    pub header_width: f32,
    pub(super) heights: HashMap<TrackId, f32>,
    /// How far Alt and the wheel have zoomed the lanes since the project opened: a track added
    /// later is this much taller than the default, so it matches the tracks around it rather
    /// than coming in at the height a new project starts with.
    lane_zoom: f32,
    pub(super) sizes: TrackSizes,
    /// The default sizes of a track and of a return, as Settings had them when the project's
    /// view was first drawn (the project opened): a row without a height of its own keeps that
    /// named size, and a later change of the setting applies to the next project opened, not to
    /// this one. A named size's height tuned in Settings still moves those rows, as it moves
    /// every row set to that size.
    opened_defaults: Option<(TrackSize, TrackSize)>,
    pub(super) expanded_heights: HashMap<TrackId, f32>,
    /// The selected clips, in the order they were picked, and the one clicked last: a Shift-click
    /// takes the run of clips from it, and the other views work on it.
    pub(super) selected: Vec<(TrackId, ClipId)>,
    pub(super) anchor: Option<(TrackId, ClipId)>,
    /// The drag under way: only one at a time (#1158).
    pub(super) gesture: GestureSlot,
    /// The span the last selection rectangle covered: its tracks and its beats.
    pub(super) time_selection: Option<TimeSelection>,
    /// The stretch selected in time in the piano roll, for the clip it shows: that clip and the
    /// stretch in its content's beats. The clip lights it as the piano roll does.
    pub editor_span: Option<(ClipId, f64, f64)>,
    /// The looks of clips' parts read this frame ([`ClipLook::parts`]), shared by every clip
    /// drawn in it and emptied as the frame starts (`arrangement_view::show`).
    pub(crate) clip_parts: ClipPartsCache,
    /// Whether clips drawn now are inside their row's `track-lane` element: true while a lane's
    /// clips are drawn in it, false for the clips drawn outside it (take lanes, takes recording,
    /// a dragged clip, return tracks). Their parts are kept apart in [`ClipLook::parts`], as a
    /// rule for the lane (`track-lane[selected] clip-name`) reaches only the first.
    pub(crate) in_lane: bool,
    /// The time selection, the picked clips and the range painted on automation lanes as the
    /// last frame left them: whichever was made since gives the others up (#1322).
    seen_selections:
        (Option<TimeSelection>, Vec<(TrackId, ClipId)>, Option<crate::arrangement::automation_lanes::LaneRange>),
    /// An edge just let go of: the clip, where its edges are now and the frames left to wait.
    /// It is drawn there until the project has it, or the frame the button came up showed the
    /// clip as it was before the drag for an instant.
    pub(super) edge_released: Option<((TrackId, ClipId), f64, f64, u8)>,
    /// The edge of that clip that was let go of when it stretched the audio (Ctrl and Alt): until
    /// the project has it, the clip is drawn stretched about the other edge, as during the drag.
    /// Drawn unstretched in its new extent, its waveform flashed at its old scale for a few frames.
    pub(super) stretch_released: Option<super::EdgeGrab>,
    /// Clips of a selection just moved or trimmed together: each clip, the start and end it
    /// was given, whether it moved (its content with it) and the pass it is drawn there until
    /// at most. It is drawn there until the project has it, so the selection does not show
    /// where it was for a few frames, or flicker between there and here.
    pub(super) settling: Vec<Settling>,
    /// The beat an empty spot of a lane was right-clicked on, for its menu.
    pub(super) menu_beat: Option<f64>,
    /// A clip dropped on another track this frame: drawn there until the project has moved it,
    /// not back on its own track for a frame (#916).
    pub(super) landing: Option<ClipDrag>,
    /// The clip a press is held on before the pointer has moved enough for the drag to be
    /// decided: the view may switch under the held press (Tab), and the press then carries it.
    pub(super) pressed_clip: Option<(TrackId, ClipId)>,
    /// The empty space under the tracks this frame, top to bottom: a clip dropped there goes to
    /// a new track.
    pub(super) below_tracks: Option<(f32, f32)>,
    /// The main row's height, its top edge dragged to change it (a row by default).
    pub(super) main_height: f32,
    /// The beat a clip was last right-clicked on, where its menu's Split here cuts.
    pub(super) split_at: Option<f64>,
    /// Tracks selected by clicking their headers (Ctrl adds, Shift takes a run), for grouping.
    pub selected_tracks: Vec<TrackId>,
    /// A track header was the last thing clicked: Delete removes the selected tracks then
    /// (#690). Picking or clearing clips takes it away.
    pub track_focus: bool,
    /// The track clicked last: where a Shift-click's run of tracks starts.
    pub(super) track_anchor: Option<TrackId>,
    /// The groups whose tracks are folded away, and what each folded row shows.
    pub folds: Folds,
    /// Where the volume, pan and gain fields were drawn last frame: the wheel over one changes its
    /// value instead of scrolling the view, which has to know before they draw themselves again.
    pub(super) value_areas: Vec<Rect>,
    pub(super) send_scroll_areas: Vec<Rect>,
    /// Where the waveform zoom slider was drawn last frame: the wheel over it steps the zoom
    /// and leaves the view where it is.
    pub(super) zoom_area: Option<Rect>,
    /// Volume and pan as knobs instead of fields (Settings › Launcher and mixer).
    pub knobs: bool,
    /// The track the user last worked on: the header they clicked, or the track of the clip they
    /// selected. A folded group shows that track while it is one of its own.
    pub(super) targeted: Option<TrackId>,
    pub(super) track_drop: Option<(nesting::TrackDrag, f32)>,
    /// The middle button is held after being pressed over the timeline: the view follows it.
    pub(super) panning: bool,
    /// A track to scroll into view on the next frame: one just added or selected from the
    /// keyboard (#918).
    pub reveal: Option<TrackId>,
    /// Alt and the wheel change only the lane under the pointer, a track's or an automation
    /// lane's, rather than every lane (Settings › Arrangement, #957). The window sets it.
    pub zoom_one: bool,
    /// A drag from the browser over the window: the view says which target is under the
    /// pointer (`docs/spec/browser.md` › Dragging into the project).
    pub drop: Option<DropProbe>,
    /// The beat under the pointer over the lanes, snapped to the grid, as the view drew it last;
    /// `None` with the pointer elsewhere. The quick-add palette places a sample there.
    pub pointer_beat: Option<f64>,
    /// The engine's levels this frame, for the headers' meters.
    pub meters: Meters,
    /// The piano roll is pulled to the top: the view shows only this track, highlighted, and
    /// no return tracks or main track (`docs/spec/ui-clip-editor.md` › Pulled to the top).
    pub focus: Option<TrackId>,
    /// A clip was clicked this frame (picked, even when it was selected already): the window
    /// opens a clip editor closed by hand again (`docs/spec/ui-clip-editor.md` › Least height
    /// and closing).
    pub clip_clicked: bool,
    /// A clip was double-clicked: the window opens its editor (#916).
    pub clip_opened: bool,
    /// A click on a track that was not on a clip (its header, an empty part of its lane): the
    /// window shows its devices (#950).
    pub devices_clicked: bool,
    /// The clips are picked whole (a click on a name bar, a rectangle, Ctrl+A, a paste): play
    /// starts from the first of them, as the setting says. A click in a clip's body picks it
    /// too, but play starts where it was clicked, as the insert marker shows.
    pub picked_whole: bool,
    pub whole_clip_clicked: bool,
    /// A clip moves by its name bar and selects time from its body (the default); off
    /// (Lower half), its lower half moves it and its upper half selects time.
    pub name_bar_moves: bool,
    /// The grid's lines show through the clips' bodies, faintly (Settings › Arrangement ›
    /// TimelineGrid in clips; on by default).
    pub grid_in_clips: bool,
    /// How much larger audio clips' waveforms are drawn, 1 … 16: the display only, never the
    /// sound or the clip's gain (the slider by the ruler; Ctrl+Alt+Up and Down).
    pub waveform_zoom: f32,
    /// Edit gain envelope asked for on this clip (Alt+E): switched on the next frame.
    pub toggle_envelope: Option<suhina_engine::model::ClipId>,
    pub waveform_appearance: crate::settings::view_settings::WaveformAppearance,
    pub audio_color_strength: u8,
    /// This frame's grid lines, as clips draw them through their bodies: (x, is a bar line).
    pub(crate) clip_grid: std::sync::Arc<Vec<(f32, bool)>>,
    pub header_color_strength: u8,
    /// Show sends in a disclosure panel rather than in the name row.
    pub send_panel: bool,
    pub(super) send_drawer: super::send_drawer::Drawer,
    /// Which buttons the track headers show (Settings › Arrangement › Track header buttons).
    pub header_buttons: crate::settings::view_settings::TrackButtons,
    /// Where the last click in a lane or a clip's body put the play start, on which track: a
    /// thin line there in that lane while the play start is still there.
    pub insert: Option<(TrackId, f64)>,
    /// A track header was double-clicked this frame: the window shows that track's devices
    /// (`docs/spec/ui-clip-editor.md` › Where it opens).
    pub open_devices: Option<TrackId>,
    /// Automation lanes under the tracks: which are shown, selected points, a drag.
    pub automation: LanesState,
    /// The beat a right-click on the ruler or the marker row would add a marker at.
    pub(super) marker_menu_beat: f64,
    pub(super) row_click: Option<(RowClick, Pos2, f64)>,
    /// The beat of that right-click as it was, not snapped to the grid: the bar line nearest it
    /// is the one its time-signature entries are for.
    pub(super) signature_menu_beat: f64,
    /// Popup and name field of the marker menu shown on the last frame.
    pub(super) marker_popup: Option<(egui::Id, egui::Id)>,
}

impl Default for ArrangementViewState {
    fn default() -> Self {
        Self {
            scroll: Vec2::ZERO,
            zoom_reach: 0.0,
            viewport_width: 0.0,
            fit_beat_width: 0.0,
            return_tracks: HashSet::new(),
            returns_scroll: 0.0,
            beat_width: DEFAULT_BEAT_WIDTH,
            clip_parts: ClipPartsCache::default(),
            in_lane: false,
            grid: PianoGrid::from_value("1 bar"),
            headers_left: false,
            returns_hidden: false,
            buses_hidden: false,
            tracks_copied: false,
            takes_hidden: HashSet::new(),
            take_piece: None,
            take_heights: HashMap::new(),
            take_area: None,
            take_selected: Vec::new(),
            take_lanes_picked: Vec::new(),
            take_headers: Vec::new(),
            take_solo: None,
            stack_audio: false,
            stack_midi: false,
            time_select_ctrl: false,
            toolbar: false,
            tool: ArrangementTool::Select,
            tool_keys: Vec::new(),
            grid_keys: Default::default(),
            has_focus: false,
            stretch_alt: true,
            double_click_does_nothing: false,
            ara_plugins: Vec::new(),
            ara_in_use: Vec::new(),
            ara_menu_key: None,
            header_width: HEADER_COLUMN,
            heights: HashMap::new(),
            lane_zoom: 1.0,
            sizes: TrackSizes::default(),
            opened_defaults: None,
            expanded_heights: HashMap::new(),
            selected: Vec::new(),
            anchor: None,
            gesture: GestureSlot::default(),
            time_selection: None,
            editor_span: None,
            seen_selections: (None, Vec::new(), None),
            edge_released: None,
            stretch_released: None,
            settling: Vec::new(),
            menu_beat: None,
            landing: None,
            pressed_clip: None,
            below_tracks: None,
            main_height: ROW,
            split_at: None,
            selected_tracks: Vec::new(),
            track_focus: false,
            track_anchor: None,
            folds: Folds::default(),
            value_areas: Vec::new(),
            send_scroll_areas: Vec::new(),
            zoom_area: None,
            knobs: false,
            targeted: None,
            track_drop: None,
            panning: false,
            reveal: None,
            zoom_one: false,
            drop: None,
            pointer_beat: None,
            meters: Meters::default(),
            focus: None,
            clip_clicked: false,
            clip_opened: false,
            devices_clicked: false,
            picked_whole: true,
            whole_clip_clicked: false,
            name_bar_moves: true,
            grid_in_clips: true,
            waveform_zoom: 1.0,
            toggle_envelope: None,
            waveform_appearance: crate::settings::view_settings::WaveformAppearance::default(),
            audio_color_strength: 82,
            clip_grid: std::sync::Arc::default(),
            header_color_strength: 10,
            send_panel: true,
            send_drawer: Default::default(),
            header_buttons: crate::settings::view_settings::TrackButtons::default(),
            insert: None,
            open_devices: None,
            automation: LanesState::default(),
            marker_menu_beat: 0.0,
            row_click: None,
            signature_menu_beat: 0.0,
            marker_popup: None,
        }
    }
}

/// An area painted across take lanes of one track: what Delete and Cut act on (#1078).
#[derive(Debug, Clone, PartialEq)]
pub struct TakeArea {
    pub track: TrackId,
    /// The takes it covers, by their numbers on the track.
    pub takes: Vec<usize>,
    pub start: f64,
    pub end: f64,
}

/// Pieces of takes being dragged along the timeline.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TakeMove {
    /// The number of the take the drag began on, whose lane the pointer's lane is counted from.
    pub(super) take: usize,
    pub(super) track: TrackId,
    /// Each piece's take number and its place in the take, from 0.
    pub(super) pieces: Vec<(usize, usize)>,
    /// Where the piece under the pointer starts, which the grid lines up.
    pub(super) start: f64,
    /// The beat the drag began at.
    pub(super) grab: f64,
}

/// A piece of a take whose edge is being dragged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TakeEdge {
    pub(super) track: TrackId,
    pub(super) take: usize,
    /// Its place in the take, from 0.
    pub(super) piece: usize,
    /// The right edge, or the left one.
    pub(super) end: bool,
    /// Where the edge is now, in beats.
    pub(super) at: f64,
}

/// A track and each of its clips' id, start and end, for Select All.
pub type LaneClips = (TrackId, Vec<(ClipId, f64, f64)>);

impl TimeSelection {
    /// This selection gone on over `tracks` from `start` to `end`, painted in `row` of a stack if in
    /// one: the time and the tracks of both, and a row only while both are in it.
    pub(super) fn gone_on(&self, tracks: &[TrackId], start: f64, end: f64, row: Option<(usize, usize)>) -> Self {
        let mut all = self.tracks.clone();
        all.extend(tracks.iter().filter(|t| !self.tracks.contains(t)));
        let row = self.row.filter(|_| all == self.tracks && self.row == row);
        Self { tracks: all, start: self.start.min(start), end: self.end.max(end), row }
    }

    /// Painted in one row of a stack: the ids of that row's clips under it, which the edit keys
    /// keep to (`clips` of `range.*` and `clip.consolidate`, #701); `None` over whole tracks.
    pub fn row_clips(&self, timeline: &Timeline) -> Option<Vec<u32>> {
        self.row_clips_over(timeline, self.start, self.end)
    }

    /// The clips of the painted row that overlap `from..to`, which `row_clips` takes as the span
    /// itself: a copy that lands later names the row's clips there too, so it replaces those and
    /// no other row's (#701).
    pub fn row_clips_over(&self, timeline: &Timeline, from: f64, to: f64) -> Option<Vec<u32>> {
        let (row, rows) = self.row?;
        let lanes = timeline.lanes.iter().filter(|l| self.tracks.contains(&l.track));
        let clips = lanes.flat_map(|l| &l.clips).filter(|c| c.row == row && c.rows == rows);
        Some(clips.filter(|c| c.start < to && c.start + c.length > from).map(|c| c.id.0).collect())
    }
}

/// A span of beats over some tracks, the selection rectangle's.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeSelection {
    pub tracks: Vec<TrackId>,
    pub start: f64,
    pub end: f64,
    /// Painted from a clip in one row of a stack, on its track alone: that row (from 0) of how
    /// many. The edit keys then act on that row's clips only and leave the other rows be.
    pub row: Option<(usize, usize)>,
}

impl ArrangementViewState {
    /// The span the last selection rectangle covered, if one did.
    pub fn time_selection(&self) -> Option<&TimeSelection> {
        self.time_selection.as_ref()
    }

    /// Sets or clears the time selection: after a duplicate it moves onto the copy. A time
    /// selection takes the edit keys from the track headers (#1199).
    pub fn set_time_selection(&mut self, selection: Option<TimeSelection>) {
        if selection.is_some() {
            self.clear_take_selection();
            self.track_focus = false;
        }
        self.time_selection = selection;
    }

    /// One selection at a time (#1322): a time selection or clips picked since the last frame let
    /// go of the range painted on automation lanes, and a range painted there lets go of the
    /// time selection and the picked clips, so the edit keys act on what was selected last.
    pub(super) fn settle_selections(&mut self) {
        let (time, clips, range) = &self.seen_selections;
        let time_new = self.time_selection.is_some() && self.time_selection != *time;
        let clips_new = !self.selected.is_empty() && self.selected != *clips;
        let range_new = self.automation.range.is_some() && self.automation.range != *range;
        if range_new {
            self.time_selection = None;
            // The clip the editor shows stays shown; it is only not picked.
            self.selected.clear();
        } else if time_new || clips_new {
            self.automation.range = None;
        }
        self.seen_selections = (self.time_selection.clone(), self.selected.clone(), self.automation.range.clone());
    }

    /// Lets go of the take pieces picked and the area painted across take lanes: the Delete and
    /// Cut keys go back to the clips and the time selection.
    pub(super) fn clear_take_selection(&mut self) {
        self.take_area = None;
        self.take_selected.clear();
    }

    /// The clip the views work on: the one clicked last.
    /// The Arrangement grid's step at the view's zoom, in beats, for `bar_beats` beats a bar.
    pub fn grid_step(&self, bar_beats: f64) -> f64 {
        arrangement_grid(self.grid, self.beat_width, bar_beats).step
    }

    pub fn selected_clip(&self) -> Option<(TrackId, ClipId)> {
        self.anchor
    }

    /// The selected clips, in the order they were picked.
    pub fn selected_clips(&self) -> &[(TrackId, ClipId)] {
        &self.selected
    }

    /// Whether the clip at `key` is selected.
    pub(super) fn is_selected(&self, key: (TrackId, ClipId)) -> bool {
        self.selected.contains(&key)
    }

    pub fn clear_selected_clip(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.track_focus = false;
    }

    /// Selects every clip in `keys`, as Ctrl+A does.
    /// Gives `key`, one of the picked clips, the piano roll's focus: it is the clip shown and
    /// edited, the others staying picked (#1054).
    pub fn focus_clip(&mut self, key: (TrackId, ClipId)) {
        if self.selected.contains(&key) {
            self.anchor = Some(key);
        }
    }

    /// `moved` clips, each by the track it is on now and its id: those picked stay picked there.
    pub fn clips_moved(&mut self, moved: &[(TrackId, ClipId)]) {
        let follow = |key: &mut (TrackId, ClipId)| {
            if let Some(now) = moved.iter().find(|m| m.1 == key.1) {
                *key = *now;
            }
        };
        self.selected.iter_mut().for_each(follow);
        self.anchor.iter_mut().for_each(follow);
    }

    pub fn select_clips(&mut self, keys: Vec<(TrackId, ClipId)>) {
        self.clear_take_selection();
        self.track_focus = false;
        self.picked_whole = true;
        // Clips picked: the time selection gives way to them, so one left was painted after them.
        // Nothing picked (Select All in an empty project) leaves it be.
        if !keys.is_empty() {
            self.time_selection = None;
        }
        self.anchor = keys.first().copied();
        self.selected = keys;
    }

    /// Select All: every clip of `lanes` (track, then each clip's id, start and end), and the time
    /// from the first start to the last end over all the tracks.
    pub fn select_all_clips(&mut self, lanes: &[LaneClips]) {
        let keys: Vec<(TrackId, ClipId)> =
            lanes.iter().flat_map(|(track, clips)| clips.iter().map(|c| (*track, c.0))).collect();
        self.select_clips(keys);
        let spans = || lanes.iter().flat_map(|(_, clips)| clips);
        let start = spans().map(|c| c.1).fold(f64::INFINITY, f64::min);
        let end = spans().map(|c| c.2).fold(f64::NEG_INFINITY, f64::max);
        if end > start {
            let tracks = lanes.iter().map(|(track, _)| *track).collect();
            self.time_selection = Some(TimeSelection { tracks, start, end, row: None });
        }
    }

    /// Picks the clip at `key` the way a click on it does: Shift takes the rectangle from the last
    /// one picked to this one, the lanes between them (as the view draws them) by the time from
    /// the earlier start to the later end, every clip that touches it (#694); Ctrl (Cmd) adds it
    /// or takes it away, and a plain click leaves it the only one.
    pub(super) fn pick_clip(&mut self, key: (TrackId, ClipId), shift: bool, command: bool, order: &[ClipSpot]) {
        self.clear_take_selection();
        self.track_focus = false;
        let spot = |k: (TrackId, ClipId)| order.iter().find(|s| s.key == k).copied();
        if shift
            && let Some(anchor) = self.anchor
            && let (Some(from), Some(to)) = (spot(anchor), spot(key))
        {
            let rows = from.row.min(to.row)..=from.row.max(to.row);
            let (start, end) = (from.start.min(to.start), from.end.max(to.end));
            self.selected = order
                .iter()
                .filter(|s| rows.contains(&s.row) && s.start < end - 1e-9 && s.end > start + 1e-9)
                .map(|s| s.key)
                .collect();
            if !self.selected.contains(&key) {
                self.selected.push(key);
            }
            return;
        }
        if command {
            match self.selected.iter().position(|k| *k == key) {
                Some(at) => {
                    self.selected.remove(at);
                    if self.anchor == Some(key) {
                        self.anchor = self.selected.last().copied();
                    }
                }
                None => {
                    self.selected.push(key);
                    self.anchor = Some(key);
                }
            }
            return;
        }
        self.selected = vec![key];
        self.anchor = Some(key);
    }

    /// Selects `track` alone from outside the view — the window following the session's
    /// selection (`docs/spec/selection.md` › The window follows) — with the anchor on it, so a
    /// Shift-click after it takes the run from the selection.
    pub fn select_one(&mut self, track: TrackId) {
        self.selected_tracks = vec![track];
        self.track_anchor = Some(track);
    }

    /// Takes the selection a click in the mixer under the timeline made: `tracks`, with `shown`
    /// the one the detail area shows, as a click on their headers would with the `(shift, command)`
    /// keys held. `strip` says a strip or its header was clicked, which gives the tracks the edit
    /// keys; a device picked in a strip only selects its track.
    pub fn take_strip_selection(
        &mut self,
        tracks: &[TrackId],
        shown: Option<TrackId>,
        (shift, command): (bool, bool),
        strip: bool,
    ) {
        let added = tracks.iter().find(|track| !self.selected_tracks.contains(track)).copied();
        self.selected_tracks = tracks.to_vec();
        // A clip selected on another track would keep the detail area on that track (#1339).
        if !shift && !command && self.selected_clip().is_some_and(|(track, _)| Some(track) != shown) {
            self.clear_selected_clip();
        }
        let main = shown == Some(TrackId::MAIN);
        if !main {
            if let Some(selection) = self.time_selection.as_mut().filter(|_| !tracks.is_empty()) {
                selection.tracks = tracks.to_vec();
                selection.row = None;
            }
            self.targeted = shown.or(self.targeted);
            if !shift {
                self.track_anchor = shown;
            }
        }
        if strip {
            self.track_focus = !main && !tracks.is_empty();
            self.automation.let_go();
        }
        // The row comes into view as the strip was clicked; a run with Shift leaves the view.
        if !shift {
            self.reveal = if command { added } else { shown };
        }
    }

    /// Picks the track `track` the way a click on its header does: Shift takes the run of tracks
    /// between the last one picked and this one, Ctrl (Cmd) adds it or takes it away. A time
    /// selection goes over to the tracks picked, keeping its span: the stretch picked (the loop's,
    /// say) is moved from track to track by clicking their headers.
    pub(super) fn pick_track(&mut self, track: TrackId, shift: bool, command: bool, order: &[TrackId]) {
        self.pick_track_only(track, shift, command, order);
        if !self.selected_tracks.is_empty()
            && let Some(selection) = self.time_selection.as_mut()
        {
            selection.tracks = self.selected_tracks.clone();
            selection.row = None;
        }
    }

    fn pick_track_only(&mut self, track: TrackId, shift: bool, command: bool, order: &[TrackId]) {
        if shift
            && let Some(anchor) = self.track_anchor
            && let (Some(from), Some(to)) =
                (order.iter().position(|t| *t == anchor), order.iter().position(|t| *t == track))
        {
            let (from, to) = if from <= to { (from, to) } else { (to, from) };
            self.selected_tracks = order.get(from..=to).map(<[TrackId]>::to_vec).unwrap_or_default();
            return;
        }
        if command {
            match self.selected_tracks.iter().position(|t| *t == track) {
                Some(at) => {
                    self.selected_tracks.remove(at);
                    if self.track_anchor == Some(track) {
                        self.track_anchor = self.selected_tracks.last().copied();
                    }
                }
                None => {
                    self.selected_tracks.push(track);
                    self.track_anchor = Some(track);
                }
            }
            return;
        }
        self.selected_tracks = vec![track];
        self.track_anchor = Some(track);
    }

    /// Brings the folds in line with the project and the track being worked on. The window calls
    /// this before it builds the timeline, so a folded group's row shows the right track.
    pub fn reconcile(&mut self, project: &Project) {
        self.folds.reconcile(project, self.working_on());
    }

    /// Folds a group's tracks away, as the group a Stems file arrives in does.
    pub fn fold_group(&mut self, group: TrackId) {
        self.folds.fold(group);
    }

    /// The track the user is working on: the last header they clicked, or the track of the
    /// selected clip.
    pub(super) fn working_on(&self) -> Option<TrackId> {
        self.targeted.or_else(|| self.anchor.map(|(track, _)| track))
    }

    /// The tracks a header's mixer control acts on: the whole selection while this track is one of
    /// two or more selected, so their volume and pan move in proportion, else this track alone.
    pub(super) fn controlled_tracks(&self, track: TrackId) -> Vec<TrackId> {
        if self.selected_tracks.len() > 1 && self.selected_tracks.contains(&track) {
            self.selected_tracks.clone()
        } else {
            vec![track]
        }
    }

    /// The clip being dragged with the mouse — or the one a press is held on, before the
    /// pointer has moved enough for the drag to be decided: its track and index.
    pub fn dragged_clip(&self) -> Option<(TrackId, ClipId)> {
        self.gesture.clip().copied().map(|d| (d.track, d.clip)).or(self.pressed_clip)
    }

    /// Ends a clip's drag without moving it, as when the window carries it to the other view.
    pub fn cancel_clip_drag(&mut self) {
        self.gesture.end_clip(|_| true);
        self.pressed_clip = None;
    }

    /// Ends whatever drag is under way without committing it, as Escape and a switch to another
    /// project do; `pressed_clip`, a press not yet a drag, is let go of too, and the rest of the
    /// press does nothing. Returns whether a drag was under way.
    pub fn cancel_gesture(&mut self) -> bool {
        self.pressed_clip = None;
        self.gesture.cancel()
    }

    /// Ends a drag that lost its release, once every button is up, while the view is not drawn
    /// (the Launcher view shown): the view does it itself each frame it draws.
    pub fn settle_gesture(&mut self, buttons_down: bool) {
        self.gesture.settle(buttons_down);
    }

    /// Ends the drag under way, without committing it, when the window loses the focus.
    pub fn lose_focus(&mut self) {
        self.gesture.lose_focus();
    }

    /// Whether a drag is under way in the view (Escape then cancels it).
    pub fn gesture_under_way(&self) -> bool {
        self.gesture.is_some()
    }

    /// Forgets a press that was held on a clip whose widget has since gone away (scrolled out
    /// before the release), so it can carry nothing. A live drag is untouched.
    pub fn clear_pressed_clip(&mut self) {
        self.pressed_clip = None;
    }

    /// Selects a clip: its track and id.
    pub fn select_clip(&mut self, track: TrackId, clip: ClipId) {
        self.select_clips(vec![(track, clip)]);
    }

    /// Sets a lane's height, as dragging its lower edge does.
    pub fn set_lane_height(&mut self, track: TrackId, height: f32) {
        self.heights.insert(track, height.clamp(MIN_LANE, MAX_LANE));
    }

    /// Changes `track`'s height from the `drawn` one by `by` as dragging its edge does; a track among
    /// the selected ones takes the others with it, each from its own height.
    pub(super) fn resize_lanes(&mut self, track: TrackId, drawn: f32, by: f32) {
        if self.selected_tracks.contains(&track) {
            for other in self.selected_tracks.clone().into_iter().filter(|other| *other != track) {
                self.set_lane_height(other, self.kept_height(other) + by);
            }
        }
        self.set_lane_height(track, drawn + by);
    }

    /// Scales every track lane's height by `factor`, keeping the content `anchor` points below
    /// the top of the lanes where it is, as Alt and the wheel do.
    pub(super) fn zoom_lanes(&mut self, lanes: &[Lane], factor: f32, anchor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let lanes: Vec<&Lane> = lanes.iter().filter(|l| !l.docked && !self.hides(l)).collect();
        // Every lane already at the limit it is zoomed towards: nothing moves.
        let stuck = lanes.iter().all(|l| {
            let h = self.height(l);
            (factor > 1.0 && h >= MAX_LANE) || (factor < 1.0 && h <= MIN_LANE)
        });
        if stuck {
            return;
        }
        let content = |state: &Self| lanes.iter().map(|l| state.height(l) + 1.0).sum::<f32>();
        let before = content(self);
        for lane in &lanes {
            // From the height as kept, not as drawn: small steps would round back to it.
            let height = self.kept_height(lane.track) * factor;
            self.heights.insert(lane.track, height.clamp(MIN_LANE, MAX_LANE));
        }
        // A take lane given its own height zooms with the rest; the others follow `lane_zoom`.
        for height in self.take_heights.values_mut() {
            *height = (*height * factor).clamp(MIN_LANE, MAX_LANE);
        }
        // The zoom of a track added later, against the default size it starts from.
        let base = self.base_height();
        self.lane_zoom = (self.lane_zoom * factor).clamp(MIN_LANE / base, MAX_LANE / base);
        let ratio = if before > 0.0 { content(self) / before } else { 1.0 };
        self.scroll.y = ((self.scroll.y + anchor) * ratio - anchor).max(0.0);
    }

    /// Zooms the timeline by `factor` around the beat `center` (the playhead), keeping it in the
    /// middle of the view as the Launchkey's Transport encoder does.
    pub(crate) fn zoom_horizontal(&mut self, factor: f32, center: f64) {
        if !factor.is_finite() || factor <= 0.0 || self.beat_width <= 0.0 {
            return;
        }
        // The view's real width, not a span guessed from the last zoom or the scroll: the first
        // surface zoom and one after panning must keep the playhead in the middle too. A long
        // project may fit below one point a beat, so the lower bound follows that fit.
        let view_width = self.viewport_width.max(1.0);
        let least = ARRANGEMENT_BEAT_WIDTHS.start().min(self.fit_beat_width.max(0.001));
        self.beat_width = clamp_beat_width(self.beat_width * factor, &(least..=*ARRANGEMENT_BEAT_WIDTHS.end()));
        self.scroll.x = (center.max(0.0) as f32 * self.beat_width - view_width / 2.0).max(0.0);
        self.zoom_reach = f64::from((self.scroll.x + view_width) / self.beat_width);
    }

    /// Changes `track`'s lane height by `factor`, as the Launchkey's vertical zoom does.
    pub(crate) fn zoom_track(&mut self, track: TrackId, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        if track == TrackId::MAIN {
            self.main_height = (self.main_height * factor).clamp(MIN_LANE, MAX_LANE);
        } else if self.return_tracks.contains(&track) {
            self.set_lane_height(track, self.return_height(track) * factor);
        } else {
            self.set_lane_height(track, self.kept_height(track) * factor);
        }
    }

    /// The height a row is drawn at now: Main and returns read from their own storage, not the
    /// ordinary lanes' map.
    pub fn row_height(&self, track: TrackId) -> f32 {
        if track == TrackId::MAIN {
            self.main_height.round()
        } else if self.return_tracks.contains(&track) {
            self.return_height(track).round()
        } else {
            self.lane_height(track)
        }
    }

    /// Alt and the wheel over the lanes, `offset` points below their top (#957): every track lane
    /// and every shown automation lane by `factor`, or with [`Self::zoom_one`] only the lane under
    /// the pointer. Returns where the row it changed is now, its top and height from the top of
    /// the lanes' content, so the view can keep it in sight; `None` when it changed every lane.
    pub(super) fn zoom_wheel(
        &mut self,
        drawn: &[&Lane],
        timeline: &Timeline,
        factor: f32,
        offset: f32,
    ) -> Option<(f32, f32)> {
        if !factor.is_finite() || factor <= 0.0 {
            return None;
        }
        if !self.zoom_one {
            self.zoom_lanes(&timeline.lanes, factor, offset);
            self.automation.zoom_all(factor, &timeline.automation);
            return None;
        }
        self.zoom_row(drawn, None, timeline, factor, offset + self.scroll.y)
    }

    /// Alt and the wheel over the fixed rows at the bottom, `offset` points below their top: the
    /// return rows, the main track's row and their automation lanes, which do not scroll. With
    /// [`Self::zoom_one`] off, every lane, the scrolling lanes kept where they meet the fixed
    /// rows, `bottom` points below their top.
    pub(super) fn zoom_fixed(&mut self, returns: &[&Lane], timeline: &Timeline, factor: f32, offset: f32, bottom: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        if !self.zoom_one {
            self.zoom_lanes(&timeline.lanes, factor, bottom);
            self.automation.zoom_all(factor, &timeline.automation);
            return;
        }
        let main = self.main_height;
        let _ = self.zoom_row(returns, Some(main), timeline, factor, offset);
    }

    /// Changes by `factor` the one row `y` points below the top of `drawn` (then of the main
    /// track's row, `main` points tall, which keeps its height, and its lanes): a track's, a
    /// take's or an automation lane's. Returns its top and new height.
    fn zoom_row(
        &mut self,
        drawn: &[&Lane],
        main: Option<f32>,
        timeline: &Timeline,
        factor: f32,
        y: f32,
    ) -> Option<(f32, f32)> {
        let mut top = 0.0;
        for lane in drawn {
            let height = self.height(lane);
            if y < top + height {
                let kept = if lane.docked { height } else { self.kept_height(lane.track) };
                self.heights.insert(lane.track, (kept * factor).clamp(MIN_LANE, MAX_LANE));
                return Some((top, self.height(lane)));
            }
            top += height + 1.0;
            if !self.takes_hidden.contains(&lane.track) {
                for take in timeline.takes.iter().filter(|t| t.track == lane.track) {
                    let row = self.take_row(lane.track, take.number);
                    if y < top + row {
                        let kept = self.kept_take_row(lane.track, take.number);
                        self.take_heights.insert((lane.track, take.number), (kept * factor).clamp(MIN_LANE, MAX_LANE));
                        return Some((top, self.take_row(lane.track, take.number)));
                    }
                    top += row + 1.0;
                }
            }
            if let Some(found) = self.zoom_automation(lane.track, timeline, factor, y, &mut top) {
                return found;
            }
        }
        let main = main?;
        if y < top + main {
            return None;
        }
        top += main + 1.0;
        self.zoom_automation(TrackId::MAIN, timeline, factor, y, &mut top).flatten()
    }

    /// [`Self::zoom_row`] over `track`'s automation rows from `top` on: `Some` once `y` is in one
    /// of them (holding the lane it changed, or `None` on a group's heading or the empty top lane,
    /// which keep their height), `None` when `y` is past them, `top` then moved past them.
    fn zoom_automation(
        &mut self,
        track: TrackId,
        timeline: &Timeline,
        factor: f32,
        y: f32,
        top: &mut f32,
    ) -> Option<Option<(f32, f32)>> {
        for row in self.automation.rows(track, &timeline.automation) {
            let row_height = self.automation.row_height(track, &row);
            if y < *top + row_height {
                let crate::arrangement::automation_lanes::LaneRow::Lane(key) = row else { return Some(None) };
                self.automation.set_lane_height(track, &key, row_height * factor);
                return Some(Some((*top, self.automation.lane_height(track, &key))));
            }
            *top += row_height + 1.0;
        }
        None
    }

    /// What the clip at `key` shows: the project's gain and fades, or the value of a drag in
    /// progress on it (fade ends on `grid`, or free when it is `None`).
    pub(super) fn shown(&self, key: (TrackId, ClipId), clip: &ClipBox, grid: Option<TimelineGrid>) -> Shown {
        let mut shown = Shown::of(clip);
        if let Some((k, v)) = self.gesture.gain().copied()
            && k == key
        {
            shown.gain_db = v;
        }
        if let Some(drag) = self.gesture.fade().copied().filter(|d| d.key == key) {
            match drag.edge {
                FadeEdge::In => shown.fade_in = fade_length(drag.raw, FadeEdge::In, clip, shown.fade_out, grid),
                FadeEdge::Out => shown.fade_out = fade_length(drag.raw, FadeEdge::Out, clip, shown.fade_in, grid),
            }
        } else if let Some(drag) =
            self.gesture.fade().copied().filter(|d| self.is_selected(d.key) && self.is_selected(key))
        {
            // Another selected clip's fade dragged: this one's moves by as much (#715).
            if clip.audio {
                let by = drag.raw - drag.from;
                match drag.edge {
                    FadeEdge::In => {
                        shown.fade_in = (shown.fade_in + by).clamp(0.0, (clip.length - shown.fade_out).max(0.0))
                    }
                    FadeEdge::Out => {
                        shown.fade_out = (shown.fade_out + by).clamp(0.0, (clip.length - shown.fade_in).max(0.0))
                    }
                }
            }
        }
        // Another selected clip's curve dragged: this one's takes it too.
        let curve = self.gesture.fade_curve().copied().filter(|d| {
            d.key == key || (clip.audio && self.selected.len() > 1 && self.is_selected(d.key) && self.is_selected(key))
        });
        if let Some(drag) = curve {
            match drag.edge {
                FadeEdge::In => shown.fade_in_curve.curve = drag.curve,
                FadeEdge::Out => shown.fade_out_curve.curve = drag.curve,
            }
        }
        shown
    }

    /// How much taller `track`'s row is for its take lanes, while they show.
    pub(super) fn takes_height(&self, track: TrackId, timeline: &Timeline) -> f32 {
        if self.takes_hidden.contains(&track) {
            return 0.0;
        }
        // The kept takes only: a take still recording shows no lanes until it stops (#1078).
        timeline.takes.iter().filter(|t| t.track == track).map(|t| self.take_row(track, t.number) + 1.0).sum()
    }

    /// How tall take lane `number` of `track` is: the height its edge was dragged to, or as tall
    /// as a track that has not been resized, so the lanes' zoom takes it along (#1078).
    pub(super) fn take_row(&self, track: TrackId, number: usize) -> f32 {
        self.kept_take_row(track, number).round()
    }

    /// A take lane's height as kept, a fraction of a point too, for the next zoom step.
    fn kept_take_row(&self, track: TrackId, number: usize) -> f32 {
        self.take_heights.get(&(track, number)).copied().unwrap_or_else(|| self.zoomed_height())
    }

    /// What is drawn under `track`'s own row: its take lanes, then its automation lanes.
    pub(super) fn below(&self, track: TrackId, timeline: &Timeline) -> f32 {
        self.takes_height(track, timeline)
            + self.automation.height(track, &timeline.automation)
            + self.send_drawer.height(track)
    }

    /// Whether `lane`'s row is hidden with the FX tracks' or the buses' (the corner's buttons).
    pub(super) fn hides(&self, lane: &Lane) -> bool {
        (self.returns_hidden && lane.kind == ColumnKind::Return) || (self.buses_hidden && lane.kind == ColumnKind::Bus)
    }

    pub(super) fn height(&self, lane: &Lane) -> f32 {
        if lane.docked { self.return_height(lane.track) } else { self.lane_height(lane.track) }
    }

    /// How tall a return track's row is: a row's height until its edge is dragged.
    pub(super) fn return_height(&self, track: TrackId) -> f32 {
        self.heights.get(&track).copied().unwrap_or_else(|| match self.opened_defaults {
            Some((_, returns)) => f32::from(self.sizes.height(returns)),
            None => f32::from(self.sizes.height(self.sizes.returns)),
        })
    }

    /// Set every track and return to one named size, including folded/hidden rows. A track added
    /// later is that size too, and zooms with the rest from there: the lanes' zoom is set to it, as
    /// zooming them to it would.
    pub(super) fn resize_all(&mut self, timeline: &Timeline, size: TrackSize) {
        let height = f32::from(self.sizes.height(size));
        for lane in &timeline.lanes {
            self.heights.insert(lane.track, height);
            if !matches!(size, TrackSize::Tiny | TrackSize::Compact) {
                self.expanded_heights.insert(lane.track, height);
            }
        }
        let base = self.base_height();
        self.lane_zoom = (height / base).clamp(MIN_LANE / base, MAX_LANE / base);
    }

    /// Apply named sizes live, retaining manual heights that do not match a preset.
    pub fn set_size_settings(&mut self, sizes: TrackSizes) {
        // The defaults as the project opened: taken once, the first time its view is drawn.
        if self.opened_defaults.is_none() {
            self.opened_defaults = Some((sizes.tracks, sizes.returns));
        }
        if sizes == self.sizes {
            return;
        }
        for height in self.heights.values_mut().chain(self.expanded_heights.values_mut()) {
            if let Some(size) = TrackSize::ALL.into_iter().find(|s| f32::from(self.sizes.height(*s)) == *height) {
                *height = f32::from(sizes.height(size));
            }
        }
        self.sizes = sizes;
    }

    /// Toggle a lane between the smallest row and its last expanded height.
    pub(super) fn toggle_height(&mut self, track: TrackId, height: f32) {
        let compact = f32::from(self.sizes.height(TrackSize::Compact));
        if height > compact {
            self.expanded_heights.insert(track, height);
            self.heights.insert(track, compact);
        } else {
            self.heights.insert(
                track,
                self.expanded_heights.get(&track).copied().unwrap_or(f32::from(self.sizes.height(TrackSize::Small))),
            );
        }
    }

    /// How tall a track's row is drawn: its own height once its edge is dragged or it is resized,
    /// else the theme's (`--suhina-track-height`) or the default size as far as the lanes have
    /// been zoomed, in whole points, so tracks zoomed alike are as tall as each other and a header
    /// never falls a fraction under the height its rows need (#916).
    pub fn lane_height(&self, track: TrackId) -> f32 {
        self.kept_height(track).round()
    }

    /// `track`'s row height as kept, a fraction of a point too, for the next zoom step.
    fn kept_height(&self, track: TrackId) -> f32 {
        self.heights.get(&track).copied().unwrap_or_else(|| self.zoomed_height())
    }

    /// How tall a row is that has not been resized: the theme's height or the default size, as far
    /// as the lanes have been zoomed.
    pub(super) fn zoomed_height(&self) -> f32 {
        (self.base_height() * self.lane_zoom).clamp(MIN_LANE, MAX_LANE)
    }

    /// The height a row starts from before the lanes are zoomed: the theme's
    /// (`--suhina-track-height`) or the default track size as the project opened with it.
    fn base_height(&self) -> f32 {
        let default = match self.opened_defaults {
            Some((tracks, _)) => f32::from(self.sizes.height(tracks)),
            None => f32::from(self.sizes.height(self.sizes.tracks)),
        };
        crate::kit::style_class::theme_track_height().unwrap_or(default).max(1.0)
    }

    /// How tall the view is when it shows only `track` ([`Self::focus`]): the ruler, the loop
    /// brace and marker rows under it, and the whole lane.
    pub fn focus_height(&self, track: TrackId) -> f32 {
        RULER + 1.0 + loop_row_height() + 1.0 + MARKER_ROW + 1.0 + self.lane_height(track) + 1.0
    }
}

/// How this frame draws clips: the grid lines through their bodies, the waveform zoom and look,
/// how strongly an audio clip takes its color. Handed to the clip painter as a value, where it
/// read them from egui's memory (#764 › 12).
#[derive(Clone)]
pub(crate) struct ClipLook {
    pub(crate) grid: std::sync::Arc<Vec<(f32, bool)>>,
    pub(crate) waveform_zoom: f32,
    pub(crate) waveform_appearance: crate::settings::view_settings::WaveformAppearance,
    pub(crate) audio_color_strength: u8,
    /// The piano roll's time selection and the clip it is on ([`ArrangementViewState::editor_span`]).
    pub(crate) editor_span: Option<(ClipId, f64, f64)>,
    /// The time selection's span in beats, when it is over the clip's track and its whole row
    /// ([`ArrangementViewState::clip_look_on`]): that stretch of the clip's body is drawn in the
    /// selection color.
    pub(crate) time_lit: Option<(f64, f64)>,
    /// The looks of a clip's parts (its name, waveform or notes, fades), read once this frame for
    /// each kind of clip there is in each track's lane ([`ClipKind`]): the style tree grows with
    /// kinds, not with clips (ADR 0031 › A drawn item's style is read once per kind), so thousands
    /// of clips in view keep their styles and are not styled one by one. The lane is in the key
    /// because a rule for the lane (`track-lane[selected] clip-name`) reaches the parts, and so is
    /// whether the clip is drawn inside the lane's element ([`ClipLook::in_lane`]): one drawn
    /// outside it (a take piece) is not reached by that rule.
    pub(crate) parts: ClipPartsCache,
    /// Whether the clip is drawn inside its row's `track-lane` element
    /// ([`ArrangementViewState::in_lane`]).
    pub(crate) in_lane: bool,
}

/// The looks of clips' parts this frame, by lane, inside its element or not, and kind of clip
/// ([`ClipLook::parts`]).
pub(crate) type ClipPartsCache = std::rc::Rc<std::cell::RefCell<HashMap<(TrackId, bool, ClipKind), ClipParts>>>;

/// What a clip's parts can be styled by: its states and its color, and whether it holds audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ClipKind {
    pub(crate) color: egui::Color32,
    pub(crate) selected: bool,
    pub(crate) muted: bool,
    pub(crate) playing: bool,
    pub(crate) recording: bool,
    pub(crate) audio: bool,
}

/// The looks of one kind of clip's parts ([`ClipLook::parts`]).
#[derive(Clone, Debug)]
pub(crate) struct ClipParts {
    pub(crate) name: crate::kit::element::Look,
    /// `clip-waveform` for an audio clip, `clip-notes` for a MIDI one.
    pub(crate) content: crate::kit::element::Look,
    pub(crate) fade: crate::kit::element::Look,
}

impl ArrangementViewState {
    /// How clips draw this frame.
    pub(crate) fn clip_look(&self) -> ClipLook {
        ClipLook {
            grid: std::sync::Arc::clone(&self.clip_grid),
            waveform_zoom: self.waveform_zoom,
            waveform_appearance: self.waveform_appearance,
            audio_color_strength: self.audio_color_strength,
            editor_span: self.editor_span,
            time_lit: None,
            parts: std::rc::Rc::clone(&self.clip_parts),
            in_lane: self.in_lane,
        }
    }

    /// How a clip on `track` draws this frame: [`Self::clip_look`], with the time selection's span
    /// when it is over `track` and not one row of a stack.
    pub(crate) fn clip_look_on(&self, track: TrackId) -> ClipLook {
        let time_lit = self
            .time_selection
            .as_ref()
            .filter(|selection| selection.row.is_none() && selection.tracks.contains(&track))
            .map(|selection| (selection.start, selection.end));
        ClipLook { time_lit, ..self.clip_look() }
    }
}
