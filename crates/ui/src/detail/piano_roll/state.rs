// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The piano roll's state: its tool, zoom and scroll, the selection, the gesture under way, and what it was given.

use super::*;
use suhina_engine::model::ExpressionKind;

/// The furthest the piano roll reaches, in beats: the engine's furthest start.
pub(super) const BEAT_LIMIT: f32 = 120_000.0;
/// How far Alt and an arrow key moves or resizes notes, in beats: a 1/128 note, finer than any grid.
const FINE_STEP: f64 = 0.03125;

/// The grids quantise offers, as `note.quantize` takes them.
pub const QUANTIZE_GRIDS: [&str; 13] =
    ["1 bar", "1/2", "1/2T", "1/4", "1/4T", "1/8", "1/8T", "1/16", "1/16T", "1/32", "2 bars", "4 bars", "8 bars"];

/// What Ctrl+U and the Quantise panel quantise with; kept until changed, for the whole session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuantizeSettings {
    /// One of [`QUANTIZE_GRIDS`].
    pub grid: &'static str,
    /// How far towards the grid, 0 to 100 percent.
    pub amount: f64,
    /// Whether the notes' ends move to the grid too.
    pub ends: bool,
}

impl Default for QuantizeSettings {
    fn default() -> Self {
        Self { grid: "1/16", amount: 100.0, ends: false }
    }
}

/// What a press in the note grid does: the toolbar's tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    /// Selects, moves and resizes notes; a double-click adds or deletes one.
    #[default]
    Select,
    /// A click adds a note; dragging sideways while holding sets its length. With Shift held,
    /// dragging draws notes back to back, each the last note's length.
    Draw,
    /// Dragging paints notes one note length apart, each in the row under the pointer.
    Paint,
    /// A click deletes a note; dragging deletes every note the pointer passes over.
    Erase,
    /// Dragging draws a cut line; the notes it crosses are split where it crosses them.
    Slice,
    /// A click mutes a note, or unmutes it; a drag sets every note it passes over to the state the
    /// first note the stroke touched takes (› Muting in `docs/spec/ui-clip-editor.md`).
    Mute,
}

impl Tool {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::Select, "Select"),
        (Self::Draw, "Draw"),
        (Self::Paint, "Paint"),
        (Self::Erase, "Erase"),
        (Self::Slice, "Slice"),
        (Self::Mute, "Mute"),
    ];
}

/// Selected notes edited with stacked notes off: their clip, their indices while they stay
/// selected, and their ids once the clip shows them.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Settling {
    pub(super) address: Value,
    pub(super) notes: BTreeSet<usize>,
    pub(super) ids: Vec<NoteId>,
    /// What happens to a note covered from its start: `note.makeRoom`'s `covered`.
    pub(super) covered: &'static str,
}

impl Settling {
    /// `note.makeRoom` for the notes, by id.
    pub(super) fn make_room(&self) -> Action {
        let mut params = self.address.clone();
        params["notes"] = json!(self.ids.iter().map(|id| json!({ "id": id.0 })).collect::<Vec<_>>());
        params["covered"] = json!(self.covered);
        Action::new("note.makeRoom", params)
    }

    /// `note.makeRoom` when one of the notes overlaps another note of its key in `clip` (none when
    /// nothing overlaps, so no empty undo step).
    pub(super) fn action(&self, clip: &PianoClip) -> Option<Action> {
        if self.ids.is_empty() {
            return None;
        }
        let ours: Vec<&Note> = clip
            .notes
            .iter()
            .enumerate()
            .filter(|(i, _)| clip.notes.id(*i).is_some_and(|id| self.ids.contains(&id)))
            .map(|(_, n)| n)
            .collect();
        let overlaps = clip.notes.iter().enumerate().any(|(i, other)| {
            !clip.notes.id(i).is_some_and(|id| self.ids.contains(&id))
                && ours.iter().any(|n| {
                    n.key == other.key
                        && n.time < other.time + other.duration - EPSILON
                        && other.time < n.time + n.duration - EPSILON
                })
        });
        overlaps.then(|| self.make_room())
    }
}

/// A drag in progress, from where it started.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Gesture {
    /// The selection follows the grabbed note; with `copy` (Ctrl held when it began) a copy of
    /// it does, and the notes stay.
    Move { from: Pos2, grabbed: usize, copy: bool },
    /// The selection's lengths follow the grabbed note's right end.
    Resize { from: Pos2, grabbed: usize },
    /// The selection's starts follow the grabbed note's left edge; their ends stay.
    ResizeStart { from: Pos2, grabbed: usize },
    /// Alt and a drag on a note: the selection's velocities follow the pointer up and down.
    NoteVelocity { from: Pos2, grabbed: usize },
    /// A line drawn in the velocity lane: each stem it spans takes its height.
    VelocityLine { from: Pos2 },
    /// A rectangle selects the notes it touches; `add` keeps the selection.
    Select { from: Pos2, add: bool },
    /// The selection's velocities follow the grabbed stem.
    Velocity { from: Pos2, grabbed: usize },
    /// Ctrl and a drag on a stem: the selection's velocity range follows the pointer, from the
    /// grabbed note's velocity (› Velocity range).
    VelocityRange { from: Pos2, grabbed: usize },
    /// A note drawn where the press was, as long as the drag reaches.
    Draw { from: Pos2 },
    /// Notes painted along the drag ([`PianoRollState::stroke`]).
    Paint,
    /// Notes the drag passes over are deleted ([`PianoRollState::erasing`]).
    Erase,
    /// A cut line from where the press was; the notes it crosses are split when it is let go.
    /// `delete`: the right button's slice, which also deletes the shorter piece of each note.
    /// `by_shift`: Shift started it (Shift right-drag), so Shift does not slant its line.
    Slice { from: Pos2, delete: bool, by_shift: bool },
    /// A mute stroke: every note it passes over is set to [`PianoRollState::mute_target`], which
    /// is the state the first note the stroke touched takes, so a stroke that starts on a muted
    /// note unmutes the run.
    Mute,
    /// Shift and Draw: notes back to back along the row the drag started in
    /// ([`Gestures::draw_run`]).
    DrawRun,
    /// The selection follows the keys from `anchor` to the pointer in the key column; `silent` (Ctrl
    /// held when it began) plays nothing.
    KeySelect { anchor: u8, silent: bool },
}

impl Gesture {
    /// A drag that moves, sizes or draws notes on the grid, which the view scrolls along with when
    /// the pointer reaches its edge.
    pub(super) fn follows_edges(&self) -> bool {
        matches!(
            self,
            Self::Move { .. }
                | Self::Resize { .. }
                | Self::ResizeStart { .. }
                | Self::Select { .. }
                | Self::Draw { .. }
        )
    }

    /// The view scrolled by `by` points: where the drag started moves the other way on the screen,
    /// so it stays on the same beat and key.
    pub(super) fn scrolled(&mut self, by: Vec2) {
        match self {
            Self::Move { from, .. }
            | Self::Resize { from, .. }
            | Self::ResizeStart { from, .. }
            | Self::Select { from, .. }
            | Self::Draw { from } => *from -= by,
            _ => {}
        }
    }
}

/// What the piano roll keeps between frames.
#[derive(Debug, Clone, PartialEq)]
pub struct PianoRollState {
    /// The clip shown last, as its address: another clip resets the view.
    pub(super) shown: Option<Value>,
    /// Points scrolled from beat 0 and from the top of the highest key.
    pub scroll: Vec2,
    pub beat_width: f32,
    /// The furthest beat a zoom at the pointer has shown at the right edge, so the time under
    /// the pointer stays in place past the clip's end (#910).
    pub(crate) zoom_reach: f64,
    pub key_height: f32,
    /// Indices of the selected notes.
    pub selected: BTreeSet<usize>,
    /// MPE on: which of the notes' own curves the lane below shows and edits; the pitch curves
    /// are drawn over the notes whichever it is (#930). `None` while off.
    pub expression: Option<ExpressionKind>,
    /// A curve point being dragged, and where it is now.
    pub(crate) expression_drag: Option<super::expression::PointDrag>,
    /// The MPE editor's lanes, point selection, menu and settings.
    pub(crate) mpe: super::expression::MpeState,
    /// The selected notes as the last frame left them, each index with its note's id, so the
    /// selection follows its notes when another writer (an agent, a script, undo) adds, deletes or
    /// moves notes between frames (#1182); `None` when the last frame's own edit set the selection
    /// for the notes as they are after it, by index.
    pub(super) selected_ids: Option<Vec<(usize, NoteId)>>,
    /// What is selected in time, the notes that start in it, and what the copies in a row left
    /// behind, for an undo to come back to (› Selecting).
    pub(super) span: Option<TimeSpan>,
    /// What a selecting rectangle covers in time while it is drawn, as the ruler's bar shows it,
    /// so the Arrangement lights it on the clip as it grows.
    pub(super) live_span: Option<(f64, f64)>,
    pub(super) span_notes: BTreeSet<usize>,
    pub(super) span_undo: Vec<SpanStep>,
    /// An undo ran since the selection was last settled.
    pub(super) undone: bool,
    /// Where a click on an empty spot left the insert mark: where a paste goes, in beats.
    pub(super) insert_at: Option<f64>,
    /// The last press was in the piano roll, so Delete deletes notes there.
    pub focused: bool,
    /// A key this frame selected notes its command is still to add (paste, duplicate): they
    /// are kept selected until the command has run.
    pub(super) selecting_new: bool,
    pub(super) gesture: Option<Gesture>,
    pub(super) panning: bool,
    /// The right button and the wheel are choosing tools: the wheel scrolls nothing until the
    /// button is up and the wheel's smoothing has run out.
    pub(super) wheel_tools: bool,
    /// The settings quantise uses (Ctrl+U, and Quantise in the tools' Transform tab).
    pub quantize: QuantizeSettings,
    /// The note tools' own settings, kept until Suhina closes, and whether the clip panel shows its
    /// tools part at all (the toolbar's three-slider button toggles it; window state, not a
    /// command).
    pub tools: ToolSettings,
    pub tools_open: bool,
    /// The tools part's tab, and the transformation its Transform tab shows
    /// (`docs/spec/ui-clip-editor.md` › Note tools).
    pub tools_tab: ToolsTab,
    pub transform: Transform,
    /// The toolbar's tool.
    pub tool: Tool,
    /// Notes placed over others of their key replace them: Allow stacked notes off (Settings; the
    /// window sets it each frame).
    pub notes_replace: bool,
    /// With stacked notes off, a note covered from its start goes whole, rather than keeping what
    /// runs on past (Settings › Covered notes; the window sets it each frame).
    pub covered_whole: bool,
    /// Whether the rows of the clip's scale are tinted and its keys marked (Settings, the
    /// toolbar's Highlight); the scale still folds rows and fits notes without it.
    pub highlight_scale: bool,
    /// How the keys look and which of them are named (Settings; the window sets them each frame).
    pub key_style: crate::settings::PianoKeyStyle,
    pub key_names: crate::settings::PianoKeyNames,
    /// A choice made in the corner's menu this frame, for the window to keep.
    pub view_picked: Option<ViewPick>,
    /// The range of keys a drag in the key column is choosing, and what the selection was when the
    /// drag began.
    pub(super) key_live: Option<(u8, u8)>,
    pub(super) key_base: BTreeSet<usize>,
    /// A drag in the scale strip.
    pub(super) strip_drag: Option<StripDrag>,
    /// The pointer is where a drag zooms (the strip, the ruler) this frame.
    pub(crate) magnifier: bool,
    /// The length (0: one grid step) and velocity a new note takes: those of the note last
    /// drawn or clicked.
    pub(super) last_length: f64,
    pub(super) last_velocity: u8,
    /// The notes a paint stroke has painted so far, and the notes an erase stroke has passed over.
    pub(super) stroke: Vec<Note>,
    pub(super) erasing: BTreeSet<usize>,
    /// The notes a mute stroke has passed over; they are drawn faded until the stroke ends, and
    /// `mute_target` is the state the stroke gives them.
    pub(super) muting: BTreeSet<usize>,
    pub(super) mute_target: bool,
    /// The right button is playing the clip from the point under the pointer (the Mouse-first
    /// switch): letting it go stops the transport.
    pub(super) right_playing: bool,
    /// The wheel stepped the tools while the right button was held: letting it go over a note
    /// then deletes nothing (› Zoom and scroll).
    pub(super) right_stepped: bool,
    /// A grid value picked in the toolbar's grid menu or with its keys this frame, for the window
    /// to keep.
    pub grid_picked: Option<PianoGrid>,
    /// The clip of a ghost note double-clicked with the right button this frame, for the window to
    /// open (› Ghost notes).
    pub open_ghost: Option<ClipRef>,
    /// The strip's Focus switch: the focus stays on the clip picked first (› Several clips picked).
    pub focus_first: bool,
    /// The toolbar's Hide editor button was clicked this frame: the window hides the editor.
    pub hide_requested: bool,
    /// The key rows were scrolled by hand (the wheel, a pan, zooming the key height) since the
    /// clip was shown: until then a change in the editor's height centers the notes again.
    pub(super) scrolled_by_hand: bool,
    /// The grid's height the notes were last centered for.
    pub(super) centered_for: f32,
    /// Frames left to keep the selected notes in view: a key moved or sized them, and the view
    /// follows them on the frame the command lands and the one after.
    pub(super) reveal_selection: u8,
    /// Where Ctrl+Shift and an arrow are anchored, with the selection their last step left: a
    /// selection changed any other way is anchored afresh.
    pub(super) step_anchor: Option<(BTreeSet<usize>, super::select_steps::Anchor)>,
    /// The key the key column is playing, if any, and where the pointer last was on it: the
    /// window turns a change into `preview.noteOn` and `preview.noteOff`.
    pub(super) playing_key: Option<u8>,
    pub(super) hover_key: Option<u8>,
    /// When and where the last click in the grid was, while a second click could still make it a
    /// double-click; the piano roll counts its own clicks (› Double-click).
    pub(super) last_click: Option<(f64, Pos2)>,
    /// The index the note the last click added will have, so the second click of a double-click
    /// selects that note rather than deleting it.
    pub(super) click_added: Option<usize>,
    /// The second press of a double-click on an empty spot is drawing a note (the gesture's Draw):
    /// it is added when the button is let go, dragged or not, and that click adds nothing more.
    pub(super) press_draw: bool,
    /// The fold and the clip's scale the rows were last drawn for: when they change, the notes are
    /// centered in the new rows.
    pub(super) rows_for: Option<(Fold, Option<Scale>)>,
    /// An edit of the selected notes asked to make room under them once they are let go.
    pub(super) settle_pending: bool,
    /// The selected notes edited with stacked notes off, waiting to make room once let go.
    pub(super) settling: Option<Settling>,
    /// The note a press with Shift or Ctrl added to the selection, so the click that ends the
    /// press does not take it out again.
    pub(super) press_added: Option<usize>,
    /// A workflow mode or setting picked in the toolbar's menu this frame, for the window to keep
    /// in the keymap.
    pub workflow_picked: Option<crate::settings::workflow::Pick>,
    /// A drag on the ruler in progress.
    pub(crate) ruler: RulerState,
    /// How wide the note grid was last drawn, for the zoom keys (Z, Shift+Z).
    pub(super) view_width: f32,
    /// How long the clip was when it was last drawn, in beats.
    pub(super) clip_length: f32,
    /// The velocity lane's height dragged by its top edge, kept until Suhina closes; `None`: the
    /// default height (› Layout).
    pub(super) lane_wanted: Option<f32>,
    /// The toolbar's Audition button: drawn and moved notes sound once.
    pub audition: bool,
    /// Keys to sound at the end of this frame, and the track and time the sounding ones go off.
    pub(super) audition_pending: Vec<u8>,
    pub(super) audition_off: Option<(u64, f64)>,
    pub(super) audition_sounding: Vec<u8>,
    /// The keys whose notes the selecting rectangle covers, so a note sounds as it reaches it and
    /// not again while it stays covered; and the track the rectangle's notes sound on.
    pub(super) swept: Vec<u8>,
    pub(super) swept_track: Option<u64>,
    /// The keys the rectangle covers this frame, while it is dragged.
    pub(super) sweep_wanted: Option<Vec<u8>>,
    /// A press in the grid holds what it sounds until it is let go.
    pub(super) audition_press: bool,
    /// The modifiers held when the button went down in the grid: a drag that starts from there
    /// is chosen by them, not by keys pressed before the pointer moved far enough (#1048).
    pub(super) pressed_with: Option<egui::Modifiers>,
    /// Which other clips show as ghost notes, picked in the toolbar's ghost menu; kept until
    /// Suhina closes (› Ghost notes).
    pub ghost_source: GhostSource,
    /// How the toolbar folds the rows: Fold to the rows with notes, Scale to the clip's scale
    /// ([`Self::fold_for`]); kept until Suhina closes (› Zoom and scroll).
    pub fold: Fold,
    /// The right-click menu, while it is open, and one a right click on a ghost note opens once the
    /// double-click time has passed with no second click (› Right-click menu).
    pub(super) menu: Option<MenuAt>,
    pub(super) menu_waiting: Option<(f64, MenuAt)>,
}

impl PianoRollState {
    /// Which MPE lanes show below the notes: Slide, Pressure, Velocity and Release, in that
    /// order (› MPE).
    pub fn show_mpe_lanes(&mut self, lanes: [bool; 4]) {
        self.mpe.lanes = lanes;
    }

    /// Which of its note's LFOs the picked kept LFO is, if one is picked.
    pub fn mpe_kept(&self) -> Option<usize> {
        self.mpe.kept.map(|(_, lfo)| lfo)
    }
}

impl Default for PianoRollState {
    fn default() -> Self {
        Self {
            shown: None,
            scroll: Vec2::ZERO,
            beat_width: 40.0,
            zoom_reach: 0.0,
            key_height: DEFAULT_KEY_HEIGHT,
            selected: BTreeSet::new(),
            expression: None,
            expression_drag: None,
            mpe: super::expression::MpeState::default(),
            selected_ids: None,
            span: None,
            live_span: None,
            span_notes: BTreeSet::new(),
            span_undo: Vec::new(),
            undone: false,
            insert_at: None,
            focused: false,
            selecting_new: false,
            gesture: None,
            panning: false,
            wheel_tools: false,
            quantize: QuantizeSettings::default(),
            tools: ToolSettings::default(),
            tools_open: true,
            tools_tab: ToolsTab::default(),
            transform: Transform::default(),
            tool: Tool::Select,
            notes_replace: true,
            covered_whole: true,
            highlight_scale: true,
            key_style: crate::settings::PianoKeyStyle::default(),
            key_names: crate::settings::PianoKeyNames::default(),
            view_picked: None,
            key_live: None,
            key_base: BTreeSet::new(),
            strip_drag: None,
            magnifier: false,
            last_length: 0.0,
            last_velocity: NEW_VELOCITY,
            stroke: Vec::new(),
            erasing: BTreeSet::new(),
            muting: BTreeSet::new(),
            mute_target: true,
            right_playing: false,
            right_stepped: false,
            grid_picked: None,
            open_ghost: None,
            focus_first: false,
            hide_requested: false,
            scrolled_by_hand: false,
            centered_for: 0.0,
            reveal_selection: 0,
            step_anchor: None,
            playing_key: None,
            hover_key: None,
            last_click: None,
            click_added: None,
            press_draw: false,
            rows_for: None,
            settle_pending: false,
            settling: None,
            press_added: None,
            workflow_picked: None,
            ruler: RulerState::default(),
            view_width: 0.0,
            clip_length: 0.0,
            lane_wanted: None,
            audition: false,
            audition_pending: Vec::new(),
            audition_off: None,
            audition_sounding: Vec::new(),
            swept: Vec::new(),
            swept_track: None,
            sweep_wanted: None,
            audition_press: false,
            pressed_with: None,
            ghost_source: GhostSource::default(),
            fold: Fold::default(),
            menu: None,
            menu_waiting: None,
        }
    }
}

impl PianoRollState {
    /// The rows that show for `clip`: with Fold on, the rows with notes; with the toolbar's Scale on
    /// and the clip having a scale, the scale's rows and those with notes; else every row, the
    /// clip's scale highlighted on them (a scale alone folds nothing).
    pub(super) fn fold_for(&self, clip: &PianoClip) -> Fold {
        match (self.fold, clip.scale) {
            (Fold::Notes, _) => Fold::Notes,
            (Fold::Scale, Some(_)) => Fold::Scale,
            (Fold::Scale | Fold::Off, _) => Fold::Off,
        }
    }

    /// Whether the tools show Quantise: the Transform tab with Quantise chosen (the toolbar's
    /// quantise button lights while they do).
    pub fn quantize_open(&self) -> bool {
        self.tools_tab == ToolsTab::Transform && self.transform == Transform::Quantise
    }

    /// Shows Quantise in the tools (opening the tools part), or, when it shows, goes back to the
    /// Notes tab.
    pub fn set_quantize_open(&mut self, open: bool) {
        if open {
            self.tools_open = true;
            self.tools_tab = ToolsTab::Transform;
            self.transform = Transform::Quantise;
        } else if self.quantize_open() {
            self.tools_tab = ToolsTab::Notes;
        }
    }

    /// Puts the selection back on the notes it was on when another writer's edit since the last
    /// frame moved them to other indices (#1182): a note that is gone leaves it. A selection the
    /// window changed since (a key, a menu) is taken as it is.
    pub(super) fn follow_selection(&mut self, notes: &Notes) {
        let Some(last) = self.selected_ids.take() else { return };
        let unchanged = last.len() == self.selected.len() && self.selected.iter().zip(&last).all(|(i, (j, _))| i == j);
        if !unchanged || last.iter().all(|&(i, id)| notes.id(i) == Some(id)) {
            return;
        }
        let at: std::collections::HashMap<NoteId, usize> =
            notes.entries().enumerate().map(|(i, (id, _))| (id, i)).collect();
        self.selected = last.iter().filter_map(|(_, id)| at.get(id).copied()).collect();
    }

    /// The clip address the selection belongs to, for a tab restore to reconcile it before keys
    /// run.
    pub(crate) fn shown_address(&self) -> Option<&Value> {
        self.shown.as_ref()
    }

    /// Reconciles the selection against the notes of the clip shown after a tab restored it. An
    /// index selection with no note ids is cleared: it cannot be checked against another writer's
    /// edits, and the next frame would otherwise act on the wrong notes.
    pub(crate) fn reconcile_selection(&mut self, notes: &Notes) {
        if self.selected_ids.is_some() {
            self.follow_selection(notes);
        } else {
            self.selected.clear();
            self.clear_span();
        }
    }

    /// Records which notes the selection is on, each index with its note's id, for
    /// [`Self::follow_selection`] in the next frame; `by_index` when this frame's own edit chose the
    /// indices the notes will have after it.
    pub(super) fn remember_selection(&mut self, notes: &Notes, by_index: bool) {
        self.selected_ids = if by_index {
            None
        } else {
            self.selected.iter().map(|&i| Some((i, notes.id(i)?))).collect::<Option<Vec<_>>>()
        };
    }

    /// What the toolbar's Cut, Copy, Paste and Duplicate buttons do: the same as Ctrl+X, Ctrl+C,
    /// Ctrl+V and the duplicate key, on the selected notes (› Copy, cut, paste and duplicate).
    /// `None` when there is nothing to act on: no note selected, or nothing copied for Paste.
    pub(super) fn clipboard_action(
        &mut self,
        button: IconButton,
        clip: &PianoClip,
        copied: Option<usize>,
    ) -> Option<Action> {
        let action = match button {
            IconButton::Cut if !self.acting().is_empty() => "selection.cut",
            IconButton::Copy if !self.acting().is_empty() => "selection.copy",
            IconButton::Paste if copied.is_some_and(|n| n > 0) => "selection.paste",
            IconButton::Duplicate if !self.acting().is_empty() => "selection.duplicate",
            _ => return None,
        };
        // What the keys run: the same command with the same params.
        self.key_action(action, clip, 0.0, copied)
    }

    /// `note.delete` for the selected notes, when the piano roll has the keyboard and notes are
    /// selected; the selection is then cleared.
    pub fn delete_selected(&mut self) -> Option<Action> {
        if !self.focused || self.acting().is_empty() {
            return None;
        }
        let mut params = self.shown.clone()?;
        params["notes"] = json!(self.acting().iter().collect::<Vec<_>>());
        self.selected.clear();
        self.span_notes.clear();
        // Deleted, they have nothing to make room for.
        self.settling = None;
        Some(Action::new("note.delete", params))
    }

    /// `note.quantize` for the selected notes, or every note when none is selected, with the
    /// last settings; `None` when no clip is shown.
    pub fn quantize_selected(&mut self) -> Option<Action> {
        let mut params = self.shown.clone()?;
        if self.acting().is_empty() && self.span.is_some() {
            return None;
        }
        if !self.acting().is_empty() {
            params["notes"] = json!(self.acting().iter().collect::<Vec<_>>());
        }
        params["grid"] = json!(self.quantize.grid);
        params["amount"] = json!(self.quantize.amount);
        params["ends"] = json!(self.quantize.ends);
        self.replacing(&mut params);
        Some(Action::new("note.quantize", params))
    }

    /// What a key does to the piano roll showing `clip`, when it has the keyboard: the selection
    /// actions change the selection here, the others become a `note.*` command. `playhead` is the
    /// arrangement's playhead in beats, `copied` how many notes `note.paste` would add. `None`
    /// when the key does nothing here; the window keeps such a key from any other view.
    pub fn key_action(
        &mut self,
        action: &str,
        clip: &PianoClip,
        playhead: f64,
        copied: Option<usize>,
    ) -> Option<Action> {
        if !self.focused || self.shown.as_ref() != Some(&clip.address) {
            return None;
        }
        if !self.selecting_new {
            self.settle_selection(&clip.notes);
        }
        let acting = self.acting().clone();
        let chosen: Vec<Note> = acting.iter().filter_map(|i| clip.notes.get(*i).cloned()).collect();
        let count = clip.notes.len();
        let mut params = clip.address.clone();
        if action == "selection.paste" {
            // At the start of what is selected, where the insert mark of a selection is: its first
            // note, or a time selection's start (so a copy pasted at once lands on the notes it was
            // copied from, to be moved off them); with nothing selected at the insert mark, at the
            // playhead when it is inside the clip, else where the command puts it (right after the
            // copied notes). Duplicate is the key that goes on after the selection.
            let copied = copied?;
            let first = chosen.iter().map(|n| n.time).fold(f64::INFINITY, f64::min);
            let time = match &self.span {
                _ if first.is_finite() => Some(first),
                Some(span) => Some(span.start),
                None => self.insert_at.or_else(|| clip.placement.content_beat(playhead)),
            };
            if let Some(time) = time {
                params["time"] = json!(round_beat(time));
            }
            // The copies lie where the selection is, so a time selection stays where it is, now
            // with the copies (a duplicate's moves on with them).
            let kept = self.span.clone();
            self.select_copies((count..count.saturating_add(copied)).collect(), &clip.notes);
            if let Some(span) = kept {
                self.span = Some(TimeSpan { with: self.selected.clone(), notes_at: None, ..span });
            }
            self.replacing(&mut params);
            return Some(Action::new("note.paste", params));
        }
        // The selection keys (Ctrl and an arrow) change which notes are selected, never the notes.
        if let Some(step) = Step::of(action) {
            self.step_selection(step, clip);
            return None;
        }
        match action {
            "pianoRoll.selectAll" => {
                // While MPE is on with one note selected, its curve's points (› MPE).
                if !super::expression::select_all_points(clip, self) {
                    self.selected = (0..count).collect();
                }
                return None;
            }
            "pianoRoll.deselect" => {
                self.selected.clear();
                self.clear_span();
                // Escape also leaves Quantise for the Notes tab: a press in the clip panel keeps
                // the keys with the piano roll, so its Escape is this one (› Note tools).
                self.set_quantize_open(false);
                return None;
            }
            "pianoRoll.draw" => {
                self.tool = if self.tool == Tool::Draw { Tool::Select } else { Tool::Draw };
                return None;
            }
            "pianoRoll.tool1" | "pianoRoll.tool2" | "pianoRoll.tool3" | "pianoRoll.tool4" | "pianoRoll.tool5"
            | "pianoRoll.tool6" => {
                if let Some(tool) = tool_of(action) {
                    self.tool = tool;
                }
                return None;
            }
            "pianoRoll.gridNarrow" | "pianoRoll.gridWiden" | "pianoRoll.gridTriplet" | "pianoRoll.gridSnap" => {
                if let Some(picked) = grid_key(action, clip) {
                    self.grid_picked = Some(picked);
                }
                return None;
            }
            // Z: the selected notes fill the width (the whole clip when none is selected); Shift+Z:
            // the whole clip does. Window state, not a command.
            "pianoRoll.zoomSelection" => {
                let start = chosen.iter().map(|n| n.time).fold(f64::INFINITY, f64::min);
                let end = chosen.iter().map(|n| n.time + n.duration).fold(f64::NEG_INFINITY, f64::max);
                if start.is_finite() && end > start {
                    self.zoom_to(start, end);
                } else {
                    self.zoom_to(0.0, clip.length);
                }
                return None;
            }
            "pianoRoll.zoomClip" => {
                self.zoom_to(0.0, clip.length);
                return None;
            }
            // The clip's own loop, as Ctrl+L is the Arrangement's there: over the stretch selected
            // in time, or off again when it is on over that very stretch; with no time selection
            // the loop the clip has (or its whole length) on or off.
            "pianoRoll.loop" => {
                let looped = clip.shape.loop_range;
                let span = self.span.as_ref().map(|span| (round_beat(span.start), round_beat(span.end)));
                match span {
                    Some((start, end)) if end > start => {
                        let same = looped.is_some_and(|(s, e)| (s - start).abs() < 1e-6 && (e - end).abs() < 1e-6);
                        if same {
                            params["loop"] = json!(false);
                        } else {
                            params["start"] = json!(start);
                            params["end"] = json!(end);
                        }
                    }
                    _ => params["loop"] = json!(looped.is_none()),
                }
                return Some(Action::new("clip.setLoop", params));
            }
            // Legato, as the Notes tab's button: the selected notes, or the whole clip with none
            // selected, and nothing where a time selection holds no note.
            "pianoRoll.legato" => {
                let nothing = acting.is_empty() && self.span_end().is_some();
                if nothing || clip.notes.is_empty() {
                    return None;
                }
                let tools = crate::detail::midi_tools::Tools {
                    address: &clip.address,
                    notes: &clip.notes,
                    selected: &acting,
                    length: clip.length,
                    bar_beats: clip.bar_beats,
                    nothing,
                };
                let mut params = tools.params();
                params["until"] = json!(tools.legato_until(self.legato_span_end()));
                self.replacing(&mut params);
                return Some(Action::new("note.legato", params));
            }
            // Join, Fit to time range, Crop and Split clip (› Joining, fitting, cropping and
            // splitting): one command each.
            "pianoRoll.join"
            | "pianoRoll.fitToTime"
            | "pianoRoll.crop"
            | "pianoRoll.splitNotes"
            | "pianoRoll.chopNotes" => {
                return self.clip_edit(action, clip, &acting);
            }
            _ if chosen.is_empty() => return None,
            _ => {}
        }
        params["notes"] = json!(acting.iter().collect::<Vec<_>>());
        let grid = note_grid(clip, self.beat_width);
        // Each of these says how far it goes, on the grid or off it.
        let free =
            matches!(action, "pianoRoll.earlier" | "pianoRoll.later" | "pianoRoll.earlierFine" | "pianoRoll.laterFine");
        let moves = |beats: f64, keys: i32| {
            let (beats, moved) = move_delta(beats, keys, &chosen, grid, free);
            // A pitch move that does not fit leaves the pitch alone, so no note changes its name.
            (beats, if moved == keys { keys } else { 0 })
        };
        let (id, beats, keys) = match action {
            "selection.copy" => return Some(Action::new("note.copy", params)),
            // The mute key (0): the selected notes muted, or unmuted when every one of them is
            // muted, one `note.setMuted` (› Muting).
            "selection.mute" => {
                params["muted"] = json!(!chosen.iter().all(|n| n.muted));
                return Some(Action::new("note.setMuted", params));
            }
            // Alt+Shift+Up and Down: the selection's velocity range by one step (› Velocity range).
            "pianoRoll.rangeUp" | "pianoRoll.rangeDown" => {
                params["by"] = json!(if action == "pianoRoll.rangeUp" { 1 } else { -1 });
                return Some(Action::new("note.setVelocityRange", params));
            }
            "selection.cut" => {
                // The insert mark stays where the notes were, so a paste puts them back there.
                let first = chosen.iter().map(|n| n.time).fold(f64::INFINITY, f64::min);
                self.settling = None;
                self.selected.clear();
                self.span_notes.clear();
                self.insert_at = first.is_finite().then_some(first);
                return Some(Action::new("note.cut", params));
            }
            "selection.duplicate" => {
                // A time selection's copies go by its length, so its spacing to the next one stays;
                // the selected notes' go right after them, the command's own place.
                if let Some(span) = &self.span {
                    params["beats"] = json!(round_beat(span.end - span.start));
                }
                self.select_copies((count..count.saturating_add(chosen.len())).collect(), &clip.notes);
                // With stacked notes off the copies replace what is under them at once: they go
                // after the notes, onto whatever is there (a paste lands on the notes it copies,
                // to be moved off them, so it waits until it is let go).
                self.replacing_now(&mut params);
                return Some(Action::new("note.duplicate", params));
            }
            "pianoRoll.shorter" | "pianoRoll.longer" | "pianoRoll.shorterFine" | "pianoRoll.longerFine" => {
                // To the next or the previous grid line, or a fine step on, per note: one command,
                // one undo step.
                let longer = matches!(action, "pianoRoll.longer" | "pianoRoll.longerFine");
                let fine = matches!(action, "pianoRoll.shorterFine" | "pianoRoll.longerFine");
                let grid = if fine { TimelineGrid { step: FINE_STEP, snaps: false, ..grid } } else { grid };
                let mut named = Vec::new();
                let mut lengths = Vec::new();
                for &index in &acting {
                    let Some(note) = clip.notes.get(index) else { continue };
                    let mut end = key_step_end(note, grid, longer);
                    // With stacked notes off a longer note stops at the next selected note of its
                    // key, so the selected notes never run over each other. A note that is not
                    // selected does not stop it: that one makes room once the selection is let go
                    // (Covered notes), as after a drag.
                    if longer && self.notes_replace {
                        end = end.min(next_start_of_key(&clip.notes, &acting, note).unwrap_or(f64::INFINITY));
                    }
                    if (end - note.time - note.duration).abs() > EPSILON && end > note.time + EPSILON {
                        named.push(index);
                        lengths.push(round_beat(end - note.time));
                    }
                }
                if named.is_empty() {
                    return None;
                }
                params["notes"] = json!(named);
                params["lengths"] = json!(lengths);
                self.replacing(&mut params);
                self.reveal_selection = 2;
                return Some(Action::new("note.resize", params));
            }
            "pianoRoll.earlier" => ("note.move", moves(key_step(&chosen, grid, true), 0).0, 0),
            "pianoRoll.later" => ("note.move", moves(key_step(&chosen, grid, false), 0).0, 0),
            "pianoRoll.earlierFine" => ("note.move", moves(-FINE_STEP, 0).0, 0),
            "pianoRoll.laterFine" => ("note.move", moves(FINE_STEP, 0).0, 0),
            "pianoRoll.up" | "pianoRoll.down"
                if crate::detail::piano_roll_scale::rows(clip, self.fold_for(clip)).folded() =>
            {
                // Folded, each note steps to the next row shown (a key of the scale, or one with
                // notes), so a move never lands on a key the fold hides. A note on a hidden key
                // with no shown row in that direction stays put and is left out of the command,
                // while the shown notes move.
                let rows = crate::detail::piano_roll_scale::rows(clip, self.fold_for(clip));
                let up = if action == "pianoRoll.up" { 1 } else { -1 };
                let mut notes = Vec::with_capacity(acting.len());
                let mut keys = Vec::with_capacity(acting.len());
                for &index in &acting {
                    let note = clip.notes.get(index)?;
                    let key = super::edits::moved_key(&rows, note.key, up, Some(up));
                    if key == note.key {
                        // A note at the top or the bottom shown row stops the whole move, as the
                        // plain one does; a hidden note with no target is skipped.
                        if rows.shows(note.key) {
                            return None;
                        }
                        continue;
                    }
                    notes.push(index);
                    keys.push(i32::from(key));
                }
                if notes.is_empty() {
                    return None;
                }
                // The notes sound where they go, as any other move by the keys does.
                self.audition_keys(keys.iter().filter_map(|k| u8::try_from(*k).ok()));
                params["notes"] = json!(notes);
                params["keys"] = json!(keys);
                self.replacing(&mut params);
                self.reveal_selection = 2;
                return Some(Action::new("note.move", params));
            }
            "pianoRoll.up" => ("note.move", 0.0, moves(0.0, 1).1),
            "pianoRoll.down" => ("note.move", 0.0, moves(0.0, -1).1),
            "pianoRoll.octaveUp" => ("note.move", 0.0, moves(0.0, 12).1),
            "pianoRoll.octaveDown" => ("note.move", 0.0, moves(0.0, -12).1),
            _ => return None,
        };
        if beats == 0.0 && keys == 0 {
            return None;
        }
        // Past the furthest start the command would refuse it, and nothing may have moved.
        if chosen.iter().any(|n| n.time + beats > f64::from(BEAT_LIMIT)) {
            return None;
        }
        self.audition_moved(&chosen, keys);
        self.span_moved(beats);
        params["beats"] = json!(round_beat(beats));
        params["semitones"] = json!(keys);
        self.replacing(&mut params);
        self.reveal_selection = 2;
        Some(Action::new(id, params))
    }

    /// The command a clip edit key runs on `clip`, with `acting` the notes the edit keys act on;
    /// `None` where it has nothing to act on: Join without two notes, Fit and Crop without a time
    /// selection, Split notes with nothing to cut.
    pub(super) fn clip_edit(&mut self, action: &str, clip: &PianoClip, acting: &BTreeSet<usize>) -> Option<Action> {
        let mut params = clip.address.clone();
        let span = self.span.as_ref().map(|s| (round_beat(s.start), round_beat(s.end))).filter(|(s, e)| e > s);
        match action {
            "pianoRoll.join" => {
                // Nothing to join (no two notes on one key): the command would refuse it, and
                // the selection stays to be changed and tried again.
                if !Self::joins(&clip.notes, acting) {
                    return None;
                }
                params["notes"] = json!(acting.iter().collect::<Vec<_>>());
                // The selection stays: it follows its notes by id (#1182), the joined note keeping
                // the first one's, so a refused join leaves it to be tried again.
                Some(Action::new("note.join", params))
            }
            "pianoRoll.fitToTime" => {
                let (start, end) = span?;
                if acting.is_empty() {
                    return None;
                }
                params["notes"] = json!(acting.iter().collect::<Vec<_>>());
                params["start"] = json!(start);
                params["end"] = json!(end);
                self.replacing(&mut params);
                Some(Action::new("note.fitToTime", params))
            }
            "pianoRoll.crop" => {
                let (start, end) = span?;
                // A time selection outside the part of the clip that plays is refused: it stays.
                let (from, to) = clip.shape.played();
                if end <= from + EPSILON || start >= to - EPSILON {
                    return None;
                }
                params["start"] = json!(start);
                params["end"] = json!(end);
                // The selection stays, following its notes by id: the deleted ones leave it, and a
                // refused crop (a stretch too short, a neighbour in the way) leaves it as it was.
                Some(Action::new("clip.crop", params))
            }
            // The selected notes, not the notes that start in the time selection (what the other
            // keys act on with none selected): a note across its start is cut there too.
            "pianoRoll.splitNotes" => split_notes(clip, &self.selected, span, self.insert_at)
                .or_else(|| chop_notes(clip, acting, self.beat_width)),
            "pianoRoll.chopNotes" => chop_notes(clip, acting, self.beat_width),
            _ => None,
        }
    }

    /// Split clip at the time selection (the menu): the clip cut at the selection's edges, as
    /// [`Self::split_clip_at`] cuts it; `None` without a time selection.
    pub(super) fn split_clip_span(&mut self, clip: &PianoClip) -> Option<Action> {
        let (start, end) =
            self.span.as_ref().map(|s| (round_beat(s.start), round_beat(s.end))).filter(|(s, e)| e > s)?;
        self.split_clip_at(clip, &[(start, false), (end, true)])
    }

    /// Whether `note.join` has something to join among `acting`: two of them on one key, however far
    /// apart (the first reaches the others as legato does).
    pub(super) fn joins(notes: &[Note], acting: &BTreeSet<usize>) -> bool {
        let mut keys = BTreeSet::new();
        acting.iter().filter_map(|i| notes.get(*i)).any(|n| !keys.insert(n.key))
    }

    /// `clip.split` of an arrangement clip at content beats `cuts` (on the arrangement where the
    /// clip plays them first), those inside the clip; `None` for a slot's clip or no cut inside. A
    /// cut that ends a stretch (`true`) is where the stretch's last moment plays, so a stretch
    /// ending on the loop's end is cut there and not where the loop starts again.
    pub(super) fn split_clip_at(&mut self, clip: &PianoClip, cuts: &[(f64, bool)]) -> Option<Action> {
        if clip.address.get("scene").is_some() {
            return None;
        }
        let placement = clip.placement;
        let inside = |at: &f64| *at > placement.start + 1e-6 && *at < placement.start + placement.length - 1e-6;
        const JUST: f64 = 1e-6;
        let song = |(beat, ends): &(f64, bool)| {
            if *ends {
                placement.arrangement_beat(beat - JUST).map(|at| at + JUST)
            } else {
                placement.arrangement_beat(*beat)
            }
        };
        let mut ats: Vec<f64> = cuts.iter().filter_map(song).map(round_beat).filter(inside).collect();
        ats.sort_by(f64::total_cmp);
        ats.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        if ats.is_empty() {
            return None;
        }
        let mut params = clip.address.clone();
        params["ats"] = json!(ats);
        self.selected.clear();
        self.clear_span();
        Some(Action::new("clip.split", params))
    }

    /// The part of the clip's length in view, from and to, 0 to 1 (more past its end).
    pub(crate) fn shown_part(&self) -> Option<(f32, f32)> {
        let whole = self.clip_length * self.beat_width;
        (whole > 0.0 && self.view_width > 0.0)
            .then_some((self.scroll.x / whole, (self.scroll.x + self.view_width) / whole))
    }

    /// Scrolls the view so it starts at `part` (0 to 1) of the clip's length.
    pub(crate) fn show_from(&mut self, part: f32) {
        self.scroll.x = (part * self.clip_length * self.beat_width).max(0.0);
    }

    /// Zooms and scrolls time so beats `start` to `end` fill the note grid's width (as far as the
    /// zoom range allows), keys untouched.
    pub(super) fn zoom_to(&mut self, start: f64, end: f64) {
        let width = self.view_width.max(1.0);
        let span = (end - start).max(EPSILON) as f32;
        self.beat_width = clamp_beat_width(width / span, &PIANO_ROLL_BEAT_WIDTHS);
        self.scroll.x = (start.max(0.0) as f32 * self.beat_width).max(0.0);
    }

    /// Forgets the clip, so the next one shown is fitted to the view again. The window's tools
    /// tab and quantise settings stay as they are.
    pub fn hide(&mut self) {
        self.shown = None;
        self.selected.clear();
        self.clear_span();
        self.gesture = None;
        self.press_draw = false;
        self.focused = false;
        self.selecting_new = false;
        self.stroke.clear();
        self.erasing.clear();
        self.audition_pending.clear();
        self.key_live = None;
        self.menu = None;
        self.menu_waiting = None;
    }

    /// Keeps `note`'s length and velocity for the next note drawn, and for the key column's
    /// preview.
    pub(super) fn remember(&mut self, note: &Note) {
        if note.duration.is_finite() && note.duration > 0.0 {
            self.last_length = note.duration;
        }
        self.last_velocity = suhina_session::midi_velocity(note.velocity);
    }

    /// Presses the key column's `key`: `preview.noteOn` through the clip's track. The key that
    /// was sounding before goes off in the same call. `None` when that key already sounds.
    pub fn key_press(&mut self, clip: &PianoClip, key: u8) -> Option<Action> {
        if self.playing_key == Some(key) {
            return None;
        }
        let track = clip.address.get("track").and_then(Value::as_u64)?;
        self.playing_key = Some(key);
        Some(Action::new("preview.noteOn", json!({ "track": track, "key": key, "velocity": self.last_velocity })))
    }

    /// Lets go of the key the key column is playing, `preview.noteOff`; `None` when none sounds.
    pub fn key_release(&mut self, clip: &PianoClip) -> Option<Action> {
        let key = self.playing_key.take()?;
        let track = clip.address.get("track").and_then(Value::as_u64)?;
        Some(Action::new("preview.noteOff", json!({ "track": track, "key": key })))
    }

    /// Every note of the keys in `pitches` is selected; `add` keeps the rest of the selection,
    /// else it is replaced. Ctrl+click and Ctrl+drag on the key column use it.
    pub fn select_pitches(&mut self, clip: &PianoClip, pitches: &[u8], add: bool) {
        if !add {
            self.selected.clear();
        }
        for (index, note) in clip.notes.iter().enumerate() {
            if pitches.contains(&note.key) {
                self.selected.insert(index);
            }
        }
    }

    /// The key the pointer is over, drawn lit.
    pub fn hover_key(&self) -> Option<u8> {
        self.hover_key
    }

    /// The key that is sounding, drawn lit.
    pub fn playing_key(&self) -> Option<u8> {
        self.playing_key
    }

    /// The length and velocity a new note takes, for the key column's preview.
    pub fn set_preview_velocity(&mut self, midi: u8) {
        self.last_velocity = midi.clamp(1, 127);
    }

    /// The note a press at `pos` would draw: its start on the grid line before the pointer
    /// (`free`: where it is), the row's key, the length and velocity last used.
    pub(super) fn new_note(
        &self,
        layout: &Layout,
        clip: &PianoClip,
        grid: TimelineGrid,
        pos: Pos2,
        free: bool,
    ) -> Option<Note> {
        let key = layout.key_at(pos.y)?;
        let time = grid.place(layout.beat_at(pos.x).max(0.0), free, true).max(0.0);
        let length = if self.last_length > 0.0 {
            self.last_length
        } else if grid.snaps && !free {
            chosen_step(clip, self.beat_width).max(MIN_LENGTH)
        } else {
            FREE_LENGTH
        };
        let velocity = f32::from(self.last_velocity) / 127.0;
        Some(Note {
            time,
            duration: length,
            key,
            velocity,
            release_velocity: 0.5,
            channel: 0,
            muted: false,
            velocity_range: 0,
            expression: None,
        })
    }
}

/// Where a grid key leaves the end of `note`. Longer: the next grid line, over the next note of its
/// key too (with stacked notes off, the key stops at the next selected note instead:
/// [`next_start_of_key`]; an unselected one makes room once the selection is let go). Shorter:
/// the previous grid line, never less than one step from its start. Off the grid, a whole step
/// either way.
pub(super) fn key_step_end(note: &Note, grid: TimelineGrid, longer: bool) -> f64 {
    let end = note.time + note.duration;
    if longer {
        if grid.snaps { grid.next_line(end) } else { end + grid.step }
    } else {
        let line = if grid.snaps { grid.previous_line(end) } else { end - grid.step };
        line.max(note.time + grid.step).min(end)
    }
}

/// Where the next note of `among` on `note`'s key starts: the earliest of those notes on that key
/// that starts after it.
pub(super) fn next_start_of_key(notes: &[Note], among: &BTreeSet<usize>, note: &Note) -> Option<f64> {
    among
        .iter()
        .filter_map(|i| notes.get(*i))
        .filter(|n| n.key == note.key && n.time > note.time + EPSILON)
        .map(|n| n.time)
        .reduce(f64::min)
}

/// The `note.add` params for `notes`.
pub(super) fn add_params(clip: &PianoClip, notes: &[Note]) -> Value {
    let mut params = clip.address.clone();
    params["notes"] = notes
        .iter()
        .map(|n| {
            json!({
                "time": round_beat(n.time),
                "length": round_beat(n.duration),
                "key": n.key,
                "velocity": suhina_session::midi_velocity(n.velocity),
            })
        })
        .collect();
    params
}

/// The tool a `pianoRoll.tool*` action chooses, if it is one.
pub(super) fn tool_of(action: &str) -> Option<Tool> {
    let index = action.strip_prefix("pianoRoll.tool")?;
    let index: usize = index.parse().ok()?;
    index.checked_sub(1).and_then(|i| Tool::ALL.get(i)).map(|(tool, _)| *tool)
}

/// What the window tells the piano roll about the settings that change what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    /// How large the toolbar is drawn: Settings › Clip editor › Piano roll › Piano roll toolbar size.
    pub toolbar_size: ToolbarSize,
    /// The workflow settings: what clicks, right-clicks and double-clicks do (› Workflow modes in
    /// `docs/spec/ui-clip-editor.md`).
    pub workflow: Workflow,
    /// A note whose pitch bends is drawn bent along its curve (Settings › Clip editor › MPE ›
    /// Pitch bends drawn as).
    pub bent_notes: bool,
    /// How much of a row's height a bent note's band takes, in percent (› Bent note thickness).
    pub bent_width: u8,
}

/// What the piano roll needs from the window besides its own state, for one frame: the settings
/// that change what it does, the keys its buttons and tooltips show, and how many notes a paste
/// would add (the session's note clipboard).
pub struct Context<'a> {
    pub options: Options,
    pub keymap: &'a crate::settings::keymap::Keymap,
    pub copied: Option<usize>,
    /// The arrangement beat being played while the transport runs, for the playhead; `None`
    /// while it is stopped.
    pub playhead: Option<f64>,
    /// Where playback starts next, as an arrangement beat, for an arrangement clip: shown in the
    /// piano roll, which a click on its ruler moves (#951). `None` for a slot's clip.
    pub start_marker: Option<f64>,
    /// The clip is on the arrangement: a click on the ruler sets where playback starts (#951).
    pub seeks: bool,
}

/// The most cuts Chop on grid makes in one go.
const MAX_CHOPS: usize = 1024;

/// Whether `note` runs across `at`: it starts before and ends after it.
fn runs_across(note: &Note, at: f64) -> bool {
    note.time < at - EPSILON && note.time + note.duration > at + EPSILON
}

/// One `note.split` of `notes` at every beat of `ats`, one undo step.
fn split_action(clip: &PianoClip, notes: Vec<usize>, ats: Vec<f64>) -> Action {
    let mut params = clip.address.clone();
    params["notes"] = json!(notes);
    params["ats"] = json!(ats);
    Action::new("note.split", params)
}

/// The split half of Split notes (Ctrl+E): the notes across the time selection's edges (the
/// selected ones, or with none every note of the clip) are cut at them; with no time selection and
/// nothing selected, every note across the insert mark is cut there. `None` with no note across an
/// edge or the mark, where Ctrl+E chops the notes on the grid instead ([`chop_notes`]).
fn split_notes(
    clip: &PianoClip,
    selected: &BTreeSet<usize>,
    span: Option<(f64, f64)>,
    insert_at: Option<f64>,
) -> Option<Action> {
    let ats = match (span, insert_at) {
        (Some((start, end)), _) => vec![start, end],
        (None, Some(at)) if selected.is_empty() => vec![round_beat(at)],
        (None, _) => return None,
    };
    let named: Vec<usize> =
        if selected.is_empty() { (0..clip.notes.len()).collect() } else { selected.iter().copied().collect() };
    let cut: Vec<usize> = named
        .into_iter()
        .filter(|i| clip.notes.get(*i).is_some_and(|n| ats.iter().any(|at| runs_across(n, *at))))
        .collect();
    (!cut.is_empty()).then(|| split_action(clip, cut, ats))
}

/// Chop on grid (the menu, and Ctrl+E where it does not split): the notes the edit keys act on, cut at every grid line inside them
/// into grid-long pieces. One `note.split` with `ats`, one undo step; `None` with nothing to cut
/// (no notes, or no grid line inside one).
fn chop_notes(clip: &PianoClip, acting: &BTreeSet<usize>, beat_width: f32) -> Option<Action> {
    let chosen: Vec<&Note> = acting.iter().filter_map(|i| clip.notes.get(*i)).collect();
    let first = chosen.iter().map(|n| n.time).fold(f64::INFINITY, f64::min);
    let last = chosen.iter().map(|n| n.time + n.duration).fold(f64::NEG_INFINITY, f64::max);
    let ats: Vec<f64> = note_grid(clip, beat_width)
        .lines(first, last, MAX_CHOPS)
        .into_iter()
        .map(|(beat, _)| round_beat(beat))
        .filter(|beat| chosen.iter().any(|n| runs_across(n, *beat)))
        .collect();
    (!ats.is_empty()).then(|| split_action(clip, acting.iter().copied().collect(), ats))
}
