// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The EQ's panel (the SDK's `Widget::EqCurve`, docs/spec/eq.md › The panel), drawn on the UI
//! thread from the device's own filter maths. It lays itself out from the rectangle it is given,
//! in one of three ways:
//!
//! - **Compact** (the device row, 560 × 168): the selected band's column at the left (its number,
//!   previous and next, on/off, the shape menu, the placement menu, delete, and its Frequency,
//!   Gain and Q dials), the response display beside it, and the output meter at the right edge of
//!   the globals' column (whose controls are the SDK's own, `devices/eq/src/panel.rs`).
//! - **Band list**: while the device's expanded strip is open, the compact panel lists the bands
//!   in use instead of drawing a second display: one row each, every value written out.
//! - **Strip** (the expanded panel, over the device row): the display over the whole strip and,
//!   once the strip is tall enough, the selected band's panel floating under its band.
//!
//! The display draws the curve of the stereo bands and, for each placement in use, the curve that
//! side hears in its placement's colour; every band in use is a numbered dot in its placement's
//! colour. While sound plays through the device, the analyser draws the spectrum of its output as
//! a filled gray area behind the curves. Which band is selected, the display's dB range and its
//! switches are panel state, shared by the compact panel and the strip; every edit is a
//! `device.setParam` command, addressed by the device's full path, so a panel works the same on
//! a device inside a group as on one of the track's own.

use egui::{Align2, Color32, Pos2, Rect, Response, Sense, Stroke, Vec2};
use serde_json::json;
use std::sync::Arc;
use suhina_device_api::DEFAULT_SAMPLE_RATE;
use suhina_device_eq::{
    BANDS, DEFAULT_SLOPE, HIGH_CUT, LOW_CUT, MAX_SECTIONS, MODE_NAMES, PLACE_LETTERS, PLACE_NAMES, RESOLUTION_NAMES,
    SLOPE_NAMES, SLOPES_DB, STEEP_SLOPE, TYPE_NAMES, WAY_NAMES, band_sections, has_gain, is_cut,
};
use suhina_dsp::{AttackRelease, SvfCoefficients};
use suhina_engine::MeterMonitor;
use suhina_engine::model::TrackId;
use suhina_engine::spectrum::{self, RING};

use crate::detail::detail_view::{DeviceAt, GraphParameter};
use crate::kit::menu::icons;
use crate::kit::theme;
use crate::kit::widgets::{Action, fixed};

/// The compact panel's selected band column, `[x, y, width, height]` in the panel.
const COLUMN: [f32; 4] = [2.0, 2.0, 92.0, 164.0];
/// The compact panel's display: beside the column, up to the globals' column.
const DISPLAY: [f32; 4] = [98.0, 2.0, 384.0, 164.0];
/// The band list the compact panel shows while the strip is open: the column's and the
/// display's room together.
const LIST: [f32; 4] = [2.0, 2.0, 480.0, 164.0];
/// The output meter at the right edge of the compact panel's globals' column.
const METER: [f32; 4] = [550.0, 2.0, 8.0, 164.0];
/// From this height (in points) the strip shows the selected band's floating panel under the
/// curve, with a lane of its own below the display's lowest gain.
const STRIP_PANEL_MIN_HEIGHT: f32 = 340.0;
/// The floating band panel's size in the strip.
const FLOATING: Vec2 = Vec2::new(428.0, 84.0);
/// How much wider the floating panel is while it shows the band's dynamics: 50 for each of their
/// dials ([`dynamics_fields`]) and 14 around them.
fn floating_dynamics(band: &Band) -> f32 {
    14.0 + 50.0 * dynamics_fields(band).len() as f32
}
/// The lane under the strip's curve the floating panel sits in.
const FLOATING_LANE: f32 = 100.0;
/// What a band heard alone plays, as `device.audition`'s `listen` names it.
const LISTEN_KINDS: [&str; 3] = ["range", "detector", "delta"];
/// The mark a listen button carries while it plays more than the band's range.
const LISTEN_MARKS: [&str; 3] = ["", "D", "Δ"];
/// How far a vertical drag on a listen button moves the listening level, in dB a point.
const LISTEN_DB_PER_POINT: f64 = 0.1;
/// How much of their strength the other bands' dots and the curves keep while a band is heard alone.
const LISTENING_DIM: f32 = 0.35;
/// The display's dB ranges, top to bottom ±this; a click on the range button steps through them,
/// and a band dragged past the range widens it.
const DB_RANGES: [f64; 5] = [3.0, 6.0, 12.0, 15.0, 30.0];
/// The display's range a right click on its button can type, in dB.
const DB_RANGE_TYPED: (f64, f64) = (1.0, 30.0);
/// The frequency axis: the frequency parameter's full range, left to right.
const FREQUENCY: (f64, f64) = (10.0, 22_000.0);
/// The curve's points across the display.
const POINTS: usize = 256;
/// The rate the response is drawn at; the device runs at the project's rate, and only the bend
/// near this Nyquist differs (docs/spec/eq.md › The panel › Decisions).
const DRAWN_RATE: f64 = DEFAULT_SAMPLE_RATE;
/// How many bands the analyser folds the spectrum into over the display's frequency range.
/// 128 keeps a sine's peak narrow: each band spans about 6.2 % of its center frequency,
/// about 27 Hz at 440 Hz, so the transforms closest to the tone carry its peak alone and
/// the columns beside it read the skirts.
const ANALYSER_BANDS: usize = 256;
/// The analyser's own vertical scale across the display's height: this level in dB at the top
/// edge, this at the bottom. The line is not read against the gain grid — normal material
/// sits far below the grid, so on it the line would fall below the display and never show
/// (docs/spec/eq.md › The panel › The analyser).
const ANALYSER_DB: (f64, f64) = (0.0, -60.0);
/// The strength of the analyser's filled area's gray, of the theme's secondary gray at its
/// full value.
const ANALYSER_FILL: f32 = 0.45;
/// How long the drawn live cut takes to follow the device's, in seconds: the cuts move every
/// hop (about 5 ms), and drawn as they come the curve would jump on every frame.
const LIVE_GLIDE: f64 = 0.06;
/// How long a band's shown level takes to rise to a louder reading, in seconds.
const ANALYSER_ATTACK: f64 = 0.02;
/// How long a band's shown level takes to fall after a quieter reading, in seconds: a slow fall
/// turns the window-to-window flicker of a fresh transform into a flowing shape.
const ANALYSER_RELEASE: f64 = 1.2;
/// The placements' names as a theme selects them, in `PLACE_NAMES` order (`eq-band[place=…]`).
const PLACE_KEYS: [&str; 5] = ["stereo", "left", "right", "mid", "side"];
/// The note names of an octave, from C.
const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// The analyser's filled area's gray: the theme's secondary gray scaled to [`ANALYSER_FILL`] of
/// its value, opaque, so the area reads as a solid shape over the grid behind it.
fn analyser_gray(colors: &super::device_canvas::Colors) -> Color32 {
    let [r, g, b, _] = colors.text_secondary.to_array();
    Color32::from_rgb(
        (r as f32 * ANALYSER_FILL).round() as u8,
        (g as f32 * ANALYSER_FILL).round() as u8,
        (b as f32 * ANALYSER_FILL).round() as u8,
    )
}

/// One band slot, as the panel reads it: its values and the filter sections the device's own
/// maths ([`band_sections`]) runs for them.
#[derive(Clone, Copy)]
struct Band {
    in_use: bool,
    on: bool,
    kind: usize,
    frequency: f64,
    gain: f64,
    q: f64,
    place: usize,
    /// The mode it runs: 0 Static, 1 Dynamic, 2 Spectral (a type that cannot take the mode it
    /// asks for runs Static, as the device does), and how far its gain may move, in dB.
    mode: usize,
    range: f64,
    /// Whether its detector hears the device's key.
    keyed: bool,
    /// Whether its threshold and its attack and release follow the band, whether its detector
    /// has a free range, and a Spectral band's Soft way and tilt.
    auto_threshold: bool,
    auto_times: bool,
    free: bool,
    soft: bool,
    tilt: bool,
    /// A cut's steepness, in `SLOPE_NAMES` order.
    slope: usize,
    sections: [SvfCoefficients; MAX_SECTIONS],
    count: usize,
}

/// The mode a band of type `kind` runs for its Mode parameter: Dynamic for the types with gain,
/// Spectral for the bell and the shelves, Static otherwise (as the device decides).
fn effective_mode(asked: f64, kind: usize) -> usize {
    match asked.round() as usize {
        1 if has_gain(kind) => 1,
        2 if matches!(kind, 1 | 2 | 4) => 2,
        _ => 0,
    }
}

/// A band's own colour: hues turned around the wheel slot by slot from `eq-band`'s `color` (a
/// golden-ratio step, so neighboring slots differ), at that colour's saturation and brightness,
/// so a theme sets them all with one colour. Its dot, its column and its dynamics (reach, live
/// curve, handle) take it.
fn band_color(slot: usize) -> Color32 {
    let (start, s, v) = hsv(crate::kit::element::EQ_BAND.look().color());
    let hue = (start + slot as f32 * 0.618_034).fract();
    let h = hue * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |u: f32| ((u + m) * 255.0).round() as u8;
    Color32::from_rgb(to(r), to(g), to(b))
}

/// `color`'s hue (0 to 1), saturation and brightness, as [`band_color`] turns them.
fn hsv(color: Color32) -> (f32, f32, f32) {
    let [r, g, b, _] = color.to_srgba_unmultiplied().map(|c| f32::from(c) / 255.0);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let span = high - low;
    let hue = if span <= 0.0 {
        0.0
    } else if high == r {
        ((g - b) / span).rem_euclid(6.0) / 6.0
    } else if high == g {
        ((b - r) / span + 2.0) / 6.0
    } else {
        ((r - g) / span + 4.0) / 6.0
    };
    (hue, if high > 0.0 { span / high } else { 0.0 }, high)
}

impl Band {
    /// Whether the band's type has a gain to drag: the cuts and the notch have none.
    fn gain_editable(&self) -> bool {
        has_gain(self.kind)
    }

    /// Whether the band shapes the sound now.
    fn heard(&self) -> bool {
        self.in_use && self.on
    }
}

/// The panel's own state, kept per device while the app runs and shared by the compact panel
/// and the strip: none of it is a parameter, so none of it is saved or undone.
#[derive(Clone, Copy)]
struct PanelState {
    /// The selected band's slot: the one the column, the floating panel and the list follow.
    selected: Option<usize>,
    /// Every selected band, one bit per slot, the selected one among them: a drag on one of their
    /// dots moves them together, and Delete removes them together.
    group: u32,
    /// The display's range, ± this many dB.
    db_range: f64,
    /// Whether the analyser draws.
    analyser: bool,
    /// The analyser's settings (docs/spec/eq.md › The analyser › Settings).
    spectrum: SpectrumSettings,
    /// Whether the frequency axis shows piano keys.
    piano: bool,
    /// Whether a drag on the display draws a curve that becomes bands.
    draw: bool,
    /// Whether holding a band's dot listens to it alone (the headphones switch).
    audition: bool,
    /// The band the engine was last told to play alone, if any.
    listening: Option<usize>,
    /// The level a band heard alone plays at, in dB (a vertical drag on a listen button sets it),
    /// and the one the engine was last told.
    listen_level: f64,
    sent_level: f64,
    /// What a band heard alone plays (`LISTEN_KINDS`): its range, its detector or what it removes;
    /// and the one the engine was last told.
    listen_kind: usize,
    sent_kind: usize,
    /// The band list's first row.
    list_scroll: usize,
    /// Whether the column shows the selected band's dynamics instead of its Frequency, Gain and Q,
    /// and which page of them, when they take more rows than the column has.
    dynamics: bool,
    dynamics_page: usize,
    /// How many dials the compact column last had rows for.
    column_rows: usize,
    /// Whether the strip's floating panel follows its band (it sits in the middle otherwise).
    follow: bool,
    /// Whether the settings page covers the display.
    settings: bool,
    /// Whether the strip shows the analyser's settings in a column at the display's right.
    spectrum_column: bool,
    /// Whether the analyser's Freeze is held down: the analyser holds its highest reading for as
    /// long as it is.
    freeze_held: bool,
    /// Whether Delete took the last selected band and nothing was selected since: Delete holds
    /// back until the EQ is picked again, so a key pressed once too often does not take the EQ.
    emptied: bool,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            selected: None,
            group: 0,
            db_range: 15.0,
            analyser: true,
            spectrum: SpectrumSettings::default(),
            piano: false,
            draw: false,
            audition: false,
            listening: None,
            listen_level: 0.0,
            sent_level: 0.0,
            listen_kind: 0,
            sent_kind: 0,
            list_scroll: 0,
            dynamics: false,
            dynamics_page: 0,
            column_rows: 3,
            follow: false,
            settings: false,
            spectrum_column: false,
            freeze_held: false,
            emptied: false,
        }
    }
}

/// The analyser's settings, panel state like the rest: which of the device's spectra it draws,
/// its range below full scale, the transform's length, how long a band takes to fall, its tilt
/// around 1 kHz, whether it holds its highest reading, and which other EQ's output it outlines.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SpectrumSettings {
    /// Draws the device's output (post); on at first.
    output: bool,
    /// Draws the device's input (pre), a lighter shade behind the output's.
    input: bool,
    /// The level at the display's bottom edge, in dB below full scale: 60, 90 or 120.
    range: f64,
    /// The transform's length in points: 1024, 2048, 4096 or 8192 (8192 at first).
    resolution: usize,
    /// The fall, in seconds.
    release: f64,
    /// dB per octave added around 1 kHz, so a mix's falling top reads flatter.
    tilt: f64,
    /// Holds each band's highest reading until it is switched off.
    freeze: bool,
    /// Another EQ whose output is drawn as an outline (the external spectrum): its track and its
    /// index on that track's chain.
    external: Option<(u32, usize)>,
}

impl Default for SpectrumSettings {
    fn default() -> Self {
        Self {
            output: true,
            input: false,
            range: -ANALYSER_DB.1,
            resolution: RING,
            release: ANALYSER_RELEASE,
            tilt: 0.0,
            freeze: false,
            external: None,
        }
    }
}

/// The analyser's ranges, resolutions, falls and tilts its settings offer.
const SPECTRUM_RANGES: [f64; 3] = [60.0, 90.0, 120.0];
const SPECTRUM_RESOLUTIONS: [usize; 4] = [1024, 2048, 4096, RING];
const SPECTRUM_RELEASES: [(&str, f64); 3] = [("Fast", 0.3), ("Medium", ANALYSER_RELEASE), ("Slow", 3.0)];
const SPECTRUM_TILTS: [f64; 3] = [0.0, 3.0, 4.5];

/// A band's shown level with the tilt added: `tilt` dB per octave above 1 kHz, as much less
/// below it.
fn tilted(db: f64, frequency: f64, tilt: f64) -> f64 {
    db + tilt * (frequency / 1000.0).log2()
}

/// Whether a toggle keyed `id` has not happened yet in this pass, marking it done. The panel can be
/// drawn more than once in one pass, and a toggle (a Ctrl-click, a switch) must flip once.
fn once(ui: &egui::Ui, id: egui::Id) -> bool {
    let pass = ui.ctx().cumulative_pass_nr();
    let first = ui.ctx().data(|d| d.get_temp::<u64>(id)) != Some(pass);
    if first {
        ui.ctx().data_mut(|d| d.insert_temp(id, pass));
    }
    first
}

/// The panel's state as kept between frames: as it is now, and as the frame `frame` began, last
/// written in pass `pass` (see `show`).
#[derive(Clone, Copy)]
struct KeptState {
    frame: u64,
    pass: u64,
    began: PanelState,
    state: PanelState,
}

/// How the panel addresses its device: `target` is the `device` parameter of every
/// `device.setParam` command it writes — the index of the device on the track, or its path
/// through device groups (`DeviceAt::value`), so a grouped EQ's panel edits the grouped EQ
/// and not whatever its branch-local index would name on the track. `ids` keys the panel's
/// widget and state ids to the full path, so a grouped EQ and a top-level one never share
/// selection state or widget identity.
struct Address {
    target: serde_json::Value,
    /// Where the device is, for the window to pick it ([`take_picked`]).
    at: DeviceAt,
    ids: egui::Id,
    track: TrackId,
}

impl Address {
    /// The address of the device at `at`: its command target and its id key.
    fn new(track: TrackId, at: &DeviceAt) -> Self {
        Self { target: at.value(), at: at.clone(), ids: egui::Id::unique(("eq-curve", track.0, &at.0)), track }
    }
}

/// Whether the EQ at `at` on `track` takes Delete for its bands, as its panel was drawn in this
/// frame or the last: it has a band selected, so Delete deletes the band and not the EQ
/// ([`ask_band_key`]), or Delete took its last selected band and the EQ was not picked
/// again since, so Delete does nothing (`PanelState::emptied`).
pub(crate) fn has_selected_band(ctx: &egui::Context, track: TrackId, at: &DeviceAt) -> bool {
    let address = Address::new(track, at);
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<KeptState>(address.ids.with("state")))
        .is_some_and(|kept| kept.frame + 1 >= frame && (kept.state.selected.is_some() || kept.state.emptied))
}

/// Where the window keeps the frame of the last primary press anywhere in it.
const LAST_PRESS: &str = "eq-last-primary-press";
/// Where the EQ whose panel (its display or its band column, compact or expanded) took the last
/// primary press keeps itself and that press's frame.
const KEYS_OWNER: &str = "eq-keys-owner";

/// Notes a primary press anywhere in the window this frame, before the panels are drawn: the EQ
/// whose panel it lands in claims the keys below; one anywhere else, a device's header in the
/// chain say, leaves no EQ with them.
pub(crate) fn note_press(ctx: &egui::Context) {
    if ctx.input(|i| i.pointer.primary_pressed()) {
        let frame = ctx.cumulative_frame_nr();
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(LAST_PRESS), frame));
    }
}

/// The EQ's panel at `area` claims the edit keys when this frame's primary press lands in it.
fn claim_keys(ui: &egui::Ui, track: TrackId, at: &DeviceAt, area: Rect) {
    let ctx = ui.ctx();
    let pressed = ctx.input(|i| i.pointer.primary_pressed().then(|| i.pointer.press_origin()).flatten());
    if pressed.is_some_and(|p| area.intersect(ui.clip_rect()).contains(p)) {
        let frame = ctx.cumulative_frame_nr();
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(KEYS_OWNER), (track.0, at.0.clone(), frame)));
    }
}

/// Whether the last primary press in the window landed in the panel of the EQ at `at` on `track`
/// (its display or band column, compact or expanded), not elsewhere: then its edit keys are its
/// bands'. A pick of the EQ in the chain, by its header, gives them back to the devices.
pub(crate) fn pressed_last(ctx: &egui::Context, track: TrackId, at: &DeviceAt) -> bool {
    let last = ctx.data(|d| d.get_temp::<u64>(egui::Id::unique(LAST_PRESS)));
    let owner = ctx.data(|d| d.get_temp::<(u32, Vec<usize>, u64)>(egui::Id::unique(KEYS_OWNER)));
    matches!((last, owner), (Some(last), Some((t, path, frame))) if frame == last && t == track.0 && path == at.0)
}

/// The EQ at `at` on `track` was picked again (a click on its panel or a band): a Delete held
/// back after its last band went (`PanelState::emptied`) takes the EQ again.
pub(crate) fn picked_again(ctx: &egui::Context, track: TrackId, at: &DeviceAt) {
    let state_id = Address::new(track, at).ids.with("state");
    if let Some(mut kept) = ctx.data(|d| d.get_temp::<KeptState>(state_id)) {
        kept.state.emptied = false;
        kept.began.emptied = false;
        ctx.data_mut(|d| d.insert_temp(state_id, kept));
    }
}

/// What the window sees of the EQ at `at` when Delete reaches it, for the trace: whether its
/// panel was drawn and when, against this frame, and its selected band (#1747).
pub(crate) fn band_state(ctx: &egui::Context, track: TrackId, at: &DeviceAt) -> String {
    let address = Address::new(track, at);
    let frame = ctx.cumulative_frame_nr();
    match ctx.data(|d| d.get_temp::<KeptState>(address.ids.with("state"))) {
        Some(kept) => format!(
            "drawn in frame {} (now {frame}), selected band {:?}, began with {:?}",
            kept.frame, kept.state.selected, kept.began.selected
        ),
        None => format!("never drawn (now {frame})"),
    }
}

/// The EQ whose band was pressed in this frame, taken: pressing a band picks its EQ as the
/// selected device, as a click on its panel does, so Delete then deletes the band
/// ([`has_selected_band`]).
pub(crate) fn take_picked(ctx: &egui::Context) -> Option<(TrackId, DeviceAt)> {
    ctx.data_mut(|d| d.remove_temp::<Option<(TrackId, DeviceAt)>>(egui::Id::unique("eq-picked"))).flatten()
}

/// An edit key the window hands an EQ's panel while the EQ has the keys ([`ask_band_key`]): it acts
/// on the selected bands, as the piano roll's edit keys act on its notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BandKey {
    #[default]
    Delete,
    Copy,
    Cut,
    Paste,
    Duplicate,
    SelectAll,
}

/// Asks the panel of the EQ at `at` on `track` to act on `key` when it is next drawn: the
/// window's keys run before the panels are drawn.
pub(crate) fn ask_band_key(ctx: &egui::Context, track: TrackId, at: &DeviceAt, key: BandKey) {
    let address = Address::new(track, at);
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(address.ids.with("key-asked"), (key, frame)));
}

/// What a frame of the panel works with: the parameters, the bands they make, the state and the
/// edits it collects.
struct Panel<'a> {
    parameters: &'a [GraphParameter],
    /// The band held to listen to this frame, if any.
    listen: Option<usize>,
    /// Each band's gain change now, from the device's readouts, while sound plays through it.
    live: Option<[f32; BANDS]>,
    /// The first heard Spectral band's parts' gain changes now, from the readouts after the bands'.
    live_parts: Option<[f32; suhina_device_eq::SPECTRAL_READOUTS]>,
    /// Every Spectral band's cut now, summed by placement, from the watched device's live
    /// response (`suhina_device_eq::LIVE_RESPONSE_POINTS` for each of `PLACE_NAMES`); none for a
    /// device inside a group, which is not watched, whose first Spectral band's cut comes with
    /// the readouts instead.
    live_response: Option<Vec<f32>>,
    bands: Vec<Band>,
    state: PanelState,
    address: Address,
    actions: &'a mut Vec<Action>,
    /// Whether the pencil was drawn this frame: the system pointer is then hidden once everything
    /// over the display has set its own, so the pencil shows alone.
    pencil: bool,
}

impl Panel<'_> {
    /// The parameter of band `slot` (from 0) named by its field, e.g. `a3Gain`.
    fn parameter(&self, slot: usize, field: &str) -> Option<&GraphParameter> {
        parameter_by_field(self.parameters, slot, field)
    }

    /// Writes the edits as `device.setParam` commands in one gesture (one undo step).
    fn edit(&mut self, edits: &[(usize, &str, f64)], gesture: &str) {
        let parameters = self.parameters;
        let pairs: Vec<(&GraphParameter, f64)> = edits
            .iter()
            .filter_map(|(slot, field, value)| parameter_by_field(parameters, *slot, field).map(|p| (p, *value)))
            .collect();
        push_edits(self.actions, pairs, self.address.track, &self.address.target, gesture);
    }

    /// Writes one of the device's own parameters (not a band's), by its id, as `device.setParam`.
    fn edit_global(&mut self, id: &str, value: f64, gesture: &str) {
        let parameters = self.parameters;
        let pairs: Vec<(&GraphParameter, f64)> = parameters.iter().filter(|p| p.id == id).map(|p| (p, value)).collect();
        push_edits(self.actions, pairs, self.address.track, &self.address.target, gesture);
    }

    /// Selects one band, alone.
    fn select(&mut self, slot: usize) {
        self.state.selected = Some(slot);
        self.state.group = 1 << slot;
        self.state.emptied = false;
    }

    /// Clears the selection.
    fn deselect(&mut self) {
        self.state.selected = None;
        self.state.group = 0;
    }

    /// Whether the band is among the selected ones.
    fn in_group(&self, slot: usize) -> bool {
        self.state.group & (1 << slot) != 0
    }

    /// The selected bands' slots, in order.
    fn group(&self) -> Vec<usize> {
        (0..BANDS).filter(|&slot| self.in_group(slot)).collect()
    }

    /// The selected band, when it is in use.
    fn selected(&self) -> Option<(usize, Band)> {
        let slot = self.state.selected?;
        self.bands.get(slot).copied().filter(|band| band.in_use).map(|band| (slot, band))
    }

    /// The slots in use, in order.
    fn used(&self) -> Vec<usize> {
        self.bands.iter().enumerate().filter(|(_, band)| band.in_use).map(|(slot, _)| slot).collect()
    }

    /// Selects the band in use before or after the selected one.
    fn step_selection(&mut self, forward: bool) {
        let used = self.used();
        if used.is_empty() {
            return;
        }
        let at = self.state.selected.and_then(|slot| used.iter().position(|&s| s == slot));
        let next = match (at, forward) {
            (None, _) => 0,
            (Some(at), true) => (at + 1) % used.len(),
            (Some(at), false) => (at + used.len() - 1) % used.len(),
        };
        if let Some(&slot) = used.get(next) {
            self.select(slot);
        }
    }

    /// Frees the band's slot, and every other selected band's with it; the selection moves to the
    /// next band in use.
    fn delete(&mut self, slot: usize) {
        let mut gone = self.group();
        if !gone.contains(&slot) {
            gone = vec![slot];
        }
        let edits: Vec<(usize, &str, f64)> = gone.iter().map(|&s| (s, "InUse", 0.0)).collect();
        self.edit(&edits, "eq-curve-delete");
        let used: Vec<usize> = self.used().into_iter().filter(|s| !gone.contains(s)).collect();
        match used.iter().copied().find(|&s| s > slot).or_else(|| used.last().copied()) {
            Some(next) => self.select(next),
            None => {
                self.deselect();
                self.state.emptied = true;
            }
        }
    }

    /// Widens the display's range when a band's gain, drawn after Scale, reaches past it.
    fn widen_for(&mut self, gain: f64) {
        let gain = gain * value(self.parameters, "scale");
        if gain.abs() > self.state.db_range - 0.5
            && let Some(range) = DB_RANGES.iter().copied().find(|range| gain.abs() <= range - 0.5)
        {
            self.state.db_range = self.state.db_range.max(range);
        } else if gain.abs() > self.state.db_range {
            self.state.db_range = 30.0;
        }
    }
}

/// Draws the panel into `bounds` (the widget's rectangle in the host), editing through
/// `device.setParam` actions addressed to `at` (see [`Address`]) while the analyser claims its
/// watch through the frame's meter monitor.
pub(crate) fn show(
    ui: &mut egui::Ui,
    bounds: Rect,
    parameters: &[GraphParameter],
    track: TrackId,
    at: &DeviceAt,
    actions: &mut Vec<Action>,
) {
    let address = Address::new(track, at);
    let state_id = address.ids.with("state");
    claim_keys(ui, track, at, bounds);
    // egui may run a frame's pass again with the same input (a discarded pass). The state is kept
    // with the one the frame began with, so a pass run again starts from it, and a toggle (a
    // Ctrl-click, a switch) happens once per frame, not once per pass. Two widgets of the same pass
    // (the compact panel and the strip) share the state as it goes.
    let frame = ui.ctx().cumulative_frame_nr();
    let pass = ui.ctx().cumulative_pass_nr();
    let kept = ui.ctx().data(|d| d.get_temp::<KeptState>(state_id));
    let (state, began) = match kept {
        Some(kept) if kept.frame == frame && kept.pass == pass => (kept.state, kept.began),
        Some(kept) if kept.frame == frame => (kept.began, kept.began),
        Some(kept) => (kept.state, kept.state),
        None => (PanelState::default(), PanelState::default()),
    };
    let live = ui
        .ctx()
        .data(|d| d.get_temp::<Arc<MeterMonitor>>(egui::Id::unique("eq-spectrum")))
        .and_then(|monitor| monitor.readouts(track, &at.0))
        .map(|values| std::array::from_fn(|i| values.get(i).copied().unwrap_or(0.0)));
    let live_parts = ui
        .ctx()
        .data(|d| d.get_temp::<Arc<MeterMonitor>>(egui::Id::unique("eq-spectrum")))
        .and_then(|monitor| monitor.readouts(track, &at.0))
        .map(|values| std::array::from_fn(|i| values.get(BANDS + i).copied().unwrap_or(0.0)));
    let live_response = watch_key(at)
        .and_then(|device| {
            ui.ctx()
                .data(|d| d.get_temp::<Arc<MeterMonitor>>(egui::Id::unique("eq-spectrum")))
                .and_then(|monitor| monitor.spectrum().response(track, device))
        })
        .map(|response| {
            // Half a pixel of the display's gain scale: a glide still on its way by less draws
            // nothing new, so it asks for no frame.
            let visible = state.db_range / f64::from(bounds.height().max(1.0));
            glide_live(ui, address.ids.with("live-glide"), response, visible as f32)
        });
    let mut panel = Panel {
        parameters,
        listen: None,
        live,
        live_parts,
        live_response,
        bands: bands(parameters),
        state,
        address,
        actions,
        pencil: false,
    };
    if panel.selected().is_none() {
        panel.state.selected = None;
    }
    // A band that left use leaves the selection; the selected band is always among the group.
    let used = panel.bands.iter().enumerate().filter(|(_, b)| b.in_use).fold(0u32, |m, (s, _)| m | (1 << s));
    panel.state.group &= used;
    if let Some(slot) = panel.state.selected {
        panel.state.group |= 1 << slot;
    }
    // The expanded strip draws in the foreground layer (`detail_view/expanded.rs`); the compact
    // panel of a device whose strip is open lists its bands instead of a second display.
    let strip = ui.layer_id().order == egui::Order::Foreground;
    let strip_open =
        !strip && super::detail_view::expanded_shown(ui.ctx()).is_some_and(|(t, a)| t == track && a == *at);
    // Freeze held down holds the analyser for as long as it is: its settings set it again in
    // every frame they see it held.
    let freeze_held = std::mem::take(&mut panel.state.freeze_held);
    // The watch is claimed whether the analyser shows or not: the meter and the Spectral bands'
    // live cuts come through it too.
    let spectra = analyser_spectra(ui, track, at, panel.state, freeze_held, state_id);
    // The compact panel's parts run down to its bottom: a taller panel (the area dragged taller)
    // gives a taller column, display, list and meter.
    let rect = |r: [f32; 4]| {
        let height = if r[3] >= 164.0 { (bounds.height() - 4.0).max(r[3]) } else { r[3] };
        Rect::from_min_size(bounds.min + Vec2::new(r[0], r[1]), Vec2::new(r[2], height))
    };
    if strip {
        let display = Rect::from_min_max(bounds.min + Vec2::splat(4.0), bounds.max - Vec2::new(16.0, 4.0));
        let meter =
            Rect::from_min_max(Pos2::new(bounds.right() - 12.0, bounds.top() + 4.0), bounds.max - Vec2::new(4.0, 4.0));
        let floating = bounds.height() >= STRIP_PANEL_MIN_HEIGHT;
        let lane = if floating { FLOATING_LANE } else { 0.0 };
        draw_display(ui, &mut panel, display, lane, true, &spectra);
        if floating {
            draw_floating_panel(ui, &mut panel, display);
        }
        if panel.state.spectrum_column {
            draw_spectrum_column(ui, &mut panel, display);
        }
        draw_meter(ui, meter, spectra.peak);
    } else if strip_open {
        draw_band_list(ui, &mut panel, rect(LIST));
        draw_meter(ui, rect(METER), spectra.peak);
    } else {
        draw_column(ui, &mut panel, rect(COLUMN));
        draw_display(ui, &mut panel, rect(DISPLAY), 0.0, false, &spectra);
        draw_meter(ui, rect(METER), spectra.peak);
    }
    // Delete removes the selected bands when the window asks: the EQ is the picked device and
    // Delete reached the window's keys ([`ask_to_delete_band`]). One route decides, the window's,
    // wherever the pointer is: read here too, a press over the panel deleted a band of an EQ that
    // was not the picked device besides what the window deleted (#1747). Once a frame.
    // The other edit keys come the same way: they act on the selected bands, or on nothing.
    let asked = ui
        .ctx()
        .data_mut(|d| d.remove_temp::<(BandKey, u64)>(panel.address.ids.with("key-asked")))
        .filter(|(_, at)| at + 1 >= frame)
        .map(|(key, _)| key);
    if let Some(key) = asked
        && once(ui, panel.address.ids.with("once-band-key"))
    {
        band_key(ui.ctx(), &mut panel, key, track);
    }
    // A band selected this frame, however it was (its dot, the column, the list, a new band),
    // picks its EQ as the device the edit keys act on, so Delete then deletes the band.
    if panel.state.selected.is_some() && panel.state.selected != began.selected {
        let picked = Some((panel.address.track, panel.address.at.clone()));
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("eq-picked"), picked));
    }
    // Audition: the engine hears the held band alone, and the whole EQ again once it is let go
    // (`device.audition`, never saved or undone). Without a player nothing plays, so nothing is
    // sent: the command would fail on every press and release.
    let released = !ui.input(|i| i.pointer.primary_down());
    let playing = ui.ctx().data(|d| d.get_temp::<Arc<MeterMonitor>>(egui::Id::unique("eq-spectrum"))).is_some();
    let wanted = panel.listen.filter(|_| playing);
    if !playing {
        panel.state.listening = None;
    } else if wanted.is_some() && wanted != panel.state.listening
        || wanted.is_none() && released && panel.state.listening.is_some()
        || wanted.is_some() && panel.state.listen_level != panel.state.sent_level
        || wanted.is_some() && panel.state.listen_kind != panel.state.sent_kind
    {
        let band = wanted.map_or(0, |slot| slot + 1);
        let listen = LISTEN_KINDS.get(panel.state.listen_kind).copied().unwrap_or("range");
        panel.actions.push(Action::new(
            "device.audition",
            json!({
                "track": track.0, "device": panel.address.target, "band": band,
                "level": panel.state.listen_level, "listen": listen
            }),
        ));
        panel.state.listening = wanted;
        panel.state.sent_level = panel.state.listen_level;
        panel.state.sent_kind = panel.state.listen_kind;
    }
    // A band heard alone is let go by the window if this panel is not drawn in a frame (the track
    // changed by a key while the band was held): [`finish_listening`].
    let listening_id = egui::Id::unique(LISTENING);
    ui.ctx().data_mut(|d| {
        let mut heard = d.get_temp::<Vec<Heard>>(listening_id).unwrap_or_default();
        heard.retain(|h| h.state != state_id);
        if panel.state.listening.is_some() {
            heard.push(Heard { state: state_id, track, target: panel.address.target.clone(), frame });
        }
        d.insert_temp(listening_id, heard);
    });
    // In draw mode the pencil is the pointer wherever it is drawn: over a dot, the card or a
    // button too, and through a stroke; the last pointer set in a frame is the one shown.
    if panel.pencil {
        ui.ctx().set_cursor_icon(egui::CursorIcon::None);
    }
    let state = panel.state;
    ui.ctx().data_mut(|d| d.insert_temp(state_id, KeptState { frame, pass, began, state }));
}

/// The temp data key of the EQs whose panel has a band heard alone ([`Heard`]).
const LISTENING: &str = "eq-listening";

/// An EQ panel with a band heard alone, as of the frame it was last drawn in.
#[derive(Clone)]
struct Heard {
    /// The panel's kept state.
    state: egui::Id,
    track: TrackId,
    target: serde_json::Value,
    frame: u64,
}

/// Lets go of the band heard alone of each EQ whose panel was not drawn this frame (the track
/// changed by a key while the band was held, say): the whole EQ plays again at once, not when the
/// panel is drawn again or the graph changes. Run by the window after the views, once a frame.
pub(crate) fn finish_listening(ctx: &egui::Context, actions: &mut Vec<Action>) {
    let frame = ctx.cumulative_frame_nr();
    let listening_id = egui::Id::unique(LISTENING);
    let Some(heard) = ctx.data(|d| d.get_temp::<Vec<Heard>>(listening_id)) else { return };
    let (gone, drawn): (Vec<Heard>, Vec<Heard>) = heard.into_iter().partition(|h| h.frame < frame);
    if gone.is_empty() {
        return;
    }
    let playing = ctx.data(|d| d.get_temp::<Arc<MeterMonitor>>(egui::Id::unique("eq-spectrum"))).is_some();
    ctx.data_mut(|d| {
        for h in &gone {
            if playing {
                actions
                    .push(Action::new("device.audition", json!({ "track": h.track.0, "device": h.target, "band": 0 })));
            }
            // Drawn again, the panel starts from nothing heard.
            if let Some(mut kept) = d.get_temp::<KeptState>(h.state) {
                kept.state.listening = None;
                kept.began.listening = None;
                d.insert_temp(h.state, kept);
            }
        }
        d.insert_temp(listening_id, drawn);
    });
}

/// The parameter's value, or 0 when the panel has no such id. Editing stays on the stored base.
fn value(parameters: &[GraphParameter], id: &str) -> f64 {
    parameter_value(parameters, id, false)
}

fn parameter_value(parameters: &[GraphParameter], id: &str, live: bool) -> f64 {
    parameters
        .iter()
        .find(|p| p.id == id)
        .map_or(0.0, |p| if live { super::device_canvas::live_value(p) } else { p.value })
}

fn field_value(parameters: &[GraphParameter], slot: usize, field: &str, live: bool) -> f64 {
    parameter_by_field(parameters, slot, field)
        .map_or(0.0, |p| if live { super::device_canvas::live_value(p) } else { p.value })
}

/// What a gain drawn on the display is divided by to give the band's own gain: Scale (1 when the
/// device has none), at least 1 % either way, so a point on the display, a drag or a drawn curve
/// sets the gain whose dot lands under the pointer whatever Scale is.
fn gain_divisor(parameters: &[GraphParameter]) -> f64 {
    divisor(parameters.iter().find(|p| p.id == "scale").map(|p| p.value))
}

/// [`gain_divisor`] for a Scale of `scale`, or of none.
fn divisor(scale: Option<f64>) -> f64 {
    let scale = scale.unwrap_or(1.0);
    if scale.abs() < 0.01 { 0.01f64.copysign(scale) } else { scale }
}

/// The parameter of band `slot` (from 0) named by its field, e.g. `a3Gain`.
fn parameter_by_field<'a>(parameters: &'a [GraphParameter], slot: usize, field: &str) -> Option<&'a GraphParameter> {
    let id = format!("a{}{field}", slot + 1);
    // The panel's parameters are the device's, in its order: a band's field is found at its
    // index without a search (hundreds of lookups a frame); any other order falls back to one.
    BAND_FIELDS
        .iter()
        .position(|f| *f == field)
        .and_then(|at| parameters.get(slot * BAND_FIELDS.len() + at))
        .filter(|p| p.id == id)
        .or_else(|| parameters.iter().find(|p| p.id == id))
}

/// A band's parameters' fields in the device's order (`suhina_device_eq::param`).
const BAND_FIELDS: [&str; 22] = [
    "On",
    "Type",
    "Frequency",
    "Gain",
    "Q",
    "InUse",
    "Place",
    "Mode",
    "Range",
    "Threshold",
    "Attack",
    "Release",
    "Detail",
    "Trigger",
    "Slope",
    "AutoThreshold",
    "AutoTimes",
    "Detector",
    "DetectLow",
    "DetectHigh",
    "Tilt",
    "Soft",
];

/// Every band slot, in use or not, from the panel's parameters. `live` draws the effective
/// modulated values while editing and controls stay on the stored base.
fn bands_with(parameters: &[GraphParameter], live: bool) -> Vec<Band> {
    let scale = parameter_value(parameters, "scale", live);
    let adaptive = parameter_value(parameters, "adaptiveQ", live) >= 0.5;
    (1..=BANDS)
        .map(|n| {
            let named = |field: &str| field_value(parameters, n - 1, field, live);
            let kind = named("Type").round().clamp(0.0, (TYPE_NAMES.len() - 1) as f64) as usize;
            let slope = named("Slope").round().clamp(0.0, (SLOPE_NAMES.len() - 1) as f64) as usize;
            let frequency = named("Frequency").clamp(FREQUENCY.0, FREQUENCY.1);
            let gain = named("Gain");
            let q = named("Q").max(0.01);
            let (sections, count) = band_sections(kind, slope, DRAWN_RATE, frequency, gain, q, scale, adaptive);
            Band {
                in_use: named("InUse") >= 0.5,
                on: named("On") >= 0.5,
                kind,
                frequency,
                gain,
                q,
                place: named("Place").round().clamp(0.0, (PLACE_NAMES.len() - 1) as f64) as usize,
                mode: effective_mode(named("Mode"), kind),
                range: named("Range"),
                keyed: named("Trigger") >= 0.5,
                auto_threshold: named("AutoThreshold") >= 0.5,
                auto_times: named("AutoTimes") >= 0.5,
                free: named("Detector") >= 0.5,
                soft: named("Soft") >= 0.5,
                tilt: named("Tilt") >= 0.5,
                slope,
                sections,
                count,
            }
        })
        .collect()
}

/// Every band slot, in use or not, from the panel's stored/base parameters.
fn bands(parameters: &[GraphParameter]) -> Vec<Band> {
    bands_with(parameters, false)
}

/// Every band slot as the host-drawn display shows it, from live effective values.
fn live_bands(parameters: &[GraphParameter]) -> Vec<Band> {
    bands_with(parameters, true)
}

/// A placement's colour; Stereo is the theme's accent.
fn place_color(place: usize, colors: &super::device_canvas::Colors) -> Color32 {
    match PLACE_KEYS.get(place).filter(|_| place > 0) {
        Some(key) => crate::kit::element::EQ_BAND.attribute("place", key).look().color(),
        None => colors.accent,
    }
}

/// The x of a frequency on the display's logarithmic axis.
fn frequency_x(frequency: f64, display: Rect) -> f32 {
    display.left()
        + ((frequency / FREQUENCY.0).ln() / (FREQUENCY.1 / FREQUENCY.0).ln()).clamp(0.0, 1.0) as f32 * display.width()
}

/// The frequency at an x on the display's axis.
fn x_frequency(x: f32, display: Rect) -> f64 {
    FREQUENCY.0
        * ((((x - display.left()) / display.width()).clamp(0.0, 1.0) as f64) * (FREQUENCY.1 / FREQUENCY.0).ln()).exp()
}

/// The y of a level in dB on a display of ±`range` dB: −`range` at the bottom, +`range` at the
/// top, 0 in the middle.
fn db_y(db: f64, display: Rect, range: f64) -> f32 {
    display.bottom() - ((db / range) + 1.0) as f32 / 2.0 * display.height()
}

/// The dB lines of a display of ±`range` dB: every multiple of the smallest of 0.5, 1, 2, 3, 6
/// and 10 dB that makes at most four on each side, and the range's own ends.
fn db_lines(range: f64) -> Vec<f64> {
    let range = range.clamp(0.5, 60.0);
    let step = [0.5, 1.0, 2.0, 3.0, 6.0, 10.0].into_iter().find(|step| range / step <= 4.0).unwrap_or(10.0);
    let most = (range / step).floor() as i32;
    let mut lines: Vec<f64> = (-most..=most).map(|i| f64::from(i) * step).collect();
    if (range / step).fract() > 1e-9 {
        lines.insert(0, -range);
        lines.push(range);
    }
    lines
}

/// The level in dB at a y, clamped to the display's range.
fn y_db(y: f32, display: Rect, range: f64) -> f64 {
    ((display.bottom() - y) / display.height()).clamp(0.0, 1.0) as f64 * 2.0 * range - range
}

/// The y of the analyser's level in dB, on its own scale across the display's height: full
/// scale at the top edge, [`ANALYSER_DB`]'s floor at its bottom, clamped to the display.
#[cfg(test)]
fn analyser_y(db: f64, display: Rect) -> f32 {
    analyser_y_in(db, display, -ANALYSER_DB.1)
}

/// The y of the analyser's level in dB with the floor `range` dB below full scale, clamped to the display.
fn analyser_y_in(db: f64, display: Rect, range: f64) -> f32 {
    let down = ((ANALYSER_DB.0 - db) / range.max(1.0)).clamp(0.0, 1.0);
    display.top() + down as f32 * display.height()
}

/// The analyser's watch key for a device's path ([`spectrum::device_key`]): a top-level
/// device's index, or for a device inside a group its whole path hashed apart from those, which
/// the group's branch taps by the same key (docs/spec/eq.md › The panel › The analyser).
fn watch_key(at: &DeviceAt) -> Option<usize> {
    (!at.0.is_empty()).then(|| spectrum::device_key(&at.0))
}

/// The summed response in dB of the bands `heard` picks, at `frequency`.
#[cfg(test)]
fn response_db(bands: &[Band], frequency: f64, heard: impl Fn(&Band) -> bool) -> f64 {
    let mut total = 1.0;
    for band in bands.iter().filter(|band| band.heard() && heard(band)) {
        for coefficients in &band.sections[..band.count] {
            total *= coefficients.magnitude(DRAWN_RATE, frequency);
        }
    }
    20.0 * total.max(1.0e-6).log10()
}

/// The summed response of the bands `heard` picks, in points across the display.
#[cfg(test)]
fn curve_points(display: Rect, range: f64, bands: &[Band], heard: impl Fn(&Band) -> bool) -> Vec<Pos2> {
    (0..=POINTS)
        .map(|i| {
            let frequency = FREQUENCY.0 * ((i as f64 / POINTS as f64) * (FREQUENCY.1 / FREQUENCY.0).ln()).exp();
            let db = response_db(bands, frequency, &heard).clamp(-range * 1.2, range * 1.2);
            Pos2::new(frequency_x(frequency, display), db_y(db, display, range))
        })
        .collect()
}

/// The edited values in `gesture`, so an edit of several values and a drag are one undo step each
/// (the window ends the gesture on mouse up, #1146): one value as `device.setParam`, several as one
/// `device.setParams`, so a frame that moves a group of bands, or draws one in, runs one command
/// and not one for each value (each edit checks the whole project).
fn push_edits(
    actions: &mut Vec<Action>,
    edits: Vec<(&GraphParameter, f64)>,
    track: TrackId,
    device: &serde_json::Value,
    gesture: &str,
) {
    match edits.as_slice() {
        [] => {}
        [(parameter, value)] => actions.push(Action::new(
            "device.setParam",
            json!({
                "track": track.0, "device": device, "param": parameter.id, "value": value,
                "gesture": gesture
            }),
        )),
        _ => {
            let ids: Vec<&str> = edits.iter().map(|(parameter, _)| parameter.id.as_str()).collect();
            let values: Vec<f64> = edits.iter().map(|(_, value)| *value).collect();
            actions.push(Action::new(
                "device.setParams",
                json!({ "track": track.0, "device": device, "ids": ids, "values": values, "gesture": gesture }),
            ));
        }
    }
}

/// A frequency as the panel reads it: one decimal, Hz below a kilohertz and kHz above.
fn frequency_text(frequency: f64) -> String {
    if frequency >= 1000.0 {
        format!("{} kHz", fixed(frequency / 1000.0, 1))
    } else {
        format!("{} Hz", fixed(frequency, 1))
    }
}

/// A gain as the panel reads it, signed, one decimal.
fn gain_text(gain: f64) -> String {
    if gain > 0.04 { format!("+{gain:.1} dB") } else { format!("{gain:.1} dB") }
}

/// The note nearest a frequency and how many cents it is off, e.g. "A4 +0" or "D#5 -13".
fn note_text(frequency: f64) -> String {
    let midi = 69.0 + 12.0 * (frequency / 440.0).log2();
    let nearest = midi.round();
    let cents = ((midi - nearest) * 100.0).round() as i64;
    let name = NOTE_NAMES[(nearest as i64).rem_euclid(12) as usize];
    let octave = (nearest as i64).div_euclid(12) - 1;
    format!("{name}{octave} {}{cents}", if cents >= 0 { "+" } else { "" })
}

/// The frequency of the equal-tempered note nearest to `frequency` (A4 at 440 Hz).
fn nearest_note(frequency: f64) -> f64 {
    let midi = (69.0 + 12.0 * (frequency.max(1.0) / 440.0).log2()).round();
    440.0 * 2f64.powf((midi - 69.0) / 12.0)
}

/// `frequency` on the nearest note while the piano axis shows (`piano`), else as it is.
fn on_note(frequency: f64, piano: bool) -> f64 {
    if piano { nearest_note(frequency).clamp(FREQUENCY.0, FREQUENCY.1) } else { frequency }
}

/// Whether a character can be part of a typed frequency: a number, "k" notation or a note name.
fn frequency_char(c: char) -> bool {
    c.is_ascii_digit()
        || matches!(c, '-' | '+' | '.' | ',' | ' ' | '#' | 'k' | 'K' | 'b')
        || ('A'..='G').contains(&c)
        || ('a'..='g').contains(&c)
}

/// A typed frequency in Hz: a number ("440", "1,5"), "k" notation ("6k3" is 6.3 kHz, "2k" 2 kHz,
/// "1.2k" 1.2 kHz), or a note name with an optional octave and cents ("A4", "d#5 +13", "Bb3 -20");
/// `None` when it is none of these.
fn parse_frequency(typed: &str) -> Option<f64> {
    let text = typed.trim().replace(',', ".");
    if text.is_empty() {
        return None;
    }
    if let Ok(number) = text.parse::<f64>() {
        return number.is_finite().then_some(number);
    }
    let lower = text.to_ascii_lowercase();
    if let Some((whole, fraction)) = lower.split_once('k')
        && !whole.is_empty()
        && whole.chars().all(|c| c.is_ascii_digit() || c == '.')
        && fraction.chars().all(|c| c.is_ascii_digit())
    {
        let whole: f64 = whole.parse().ok()?;
        let fraction = if fraction.is_empty() { 0.0 } else { format!("0.{fraction}").parse::<f64>().ok()? };
        return Some((whole + fraction) * 1000.0);
    }
    // A note: the letter, a sharp or flat, the octave (4 when it is left out), then cents.
    let mut chars = text.chars().peekable();
    let letter = chars.next()?.to_ascii_uppercase();
    let mut class = NOTE_NAMES.iter().position(|n| n.len() == 1 && n.starts_with(letter))? as i64;
    match chars.peek() {
        Some('#') => {
            class += 1;
            chars.next();
        }
        Some('b') => {
            class -= 1;
            chars.next();
        }
        _ => {}
    }
    let rest: String = chars.collect();
    let rest = rest.trim();
    // Cents alone ("A +13") keep octave 4.
    let (octave, cents) = if rest.starts_with(['+', '-']) {
        ("", rest)
    } else {
        match rest
            .find(['+', ' '])
            .filter(|&at| at > 0)
            .or_else(|| rest.get(1..).and_then(|r| r.find('-').map(|at| at + 1)))
        {
            Some(at) => (rest.get(..at)?.trim(), rest.get(at..)?.trim()),
            None => (rest, ""),
        }
    };
    let octave: i64 = if octave.is_empty() { 4 } else { octave.parse().ok()? };
    // A typed octave is hostile input: only octaves a frequency in range can have.
    if !(-1..=10).contains(&octave) {
        return None;
    }
    let cents: f64 = if cents.is_empty() { 0.0 } else { cents.trim_start_matches('+').trim().parse().ok()? };
    if !cents.is_finite() || cents.abs() > 1200.0 {
        return None;
    }
    let midi = (octave + 1) * 12 + class;
    Some(440.0 * 2f64.powf((midi as f64 - 69.0 + cents / 100.0) / 12.0))
}

/// A typed gain or Q: a number, the comma as a decimal point too.
fn parse_number(typed: &str) -> Option<f64> {
    typed.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Which of a device's signals the analyser reads: its output, its input, or another EQ's output
/// (the external spectrum).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Tap {
    Output,
    Input,
    External,
}

/// What the analyser draws in a frame: the bands of the device's output, of its input and of the
/// external EQ's output (each `None` while it is not shown or nothing has played through it yet),
/// and the peak of the device's output in dB for the meter.
#[derive(Clone, Default)]
struct Spectra {
    output: Option<[f32; ANALYSER_BANDS]>,
    input: Option<[f32; ANALYSER_BANDS]>,
    external: Option<[f32; ANALYSER_BANDS]>,
    peak: Option<f32>,
}

/// The frame's spectra for the panel of the device at `at` on `track`, as `state` asks for them,
/// none while no meter monitor is in the frame's data. The panel claims its watch row here (by
/// its path's key, [`watch_key`], a device inside a group too), so the engine starts appending as soon as
/// the panel shows; it asks for the device's input while the input spectrum shows, and claims the
/// external row for the external EQ while it is the panel that shows one ([`external_owner`]).
/// `owner` is the panel's state key.
fn analyser_spectra(
    ui: &mut egui::Ui,
    track: TrackId,
    at: &DeviceAt,
    state: PanelState,
    freeze_held: bool,
    owner: egui::Id,
) -> Spectra {
    let shown = state.analyser;
    let mut settings = state.spectrum;
    settings.freeze |= freeze_held;
    let wants_external = settings.external.filter(|_| shown);
    let showing_external = external_owner(ui.ctx(), owner, wants_external.is_some());
    let Some(monitor) = ui.ctx().data(|d| d.get_temp::<Arc<MeterMonitor>>(egui::Id::unique("eq-spectrum"))) else {
        return Spectra::default();
    };
    let spectrum = monitor.spectrum();
    let mut spectra = Spectra::default();
    if let Some(device) = watch_key(at) {
        let row = device % spectrum::ROWS;
        // The watch's generation, so the held levels know when the row's owner changed: a graph
        // swap resets the watch (and the ring with it).
        let generation = spectrum.watch(row, track, device);
        let input = shown && settings.input;
        spectrum.hear_input(row, input);
        let output_shown = shown && settings.output;
        let output = tap_bands(ui, &monitor, Tap::Output, (track, device, generation), settings, output_shown);
        spectra.peak = output.map(|(_, peak)| peak);
        spectra.output = output.filter(|_| output_shown).map(|(bands, _)| bands);
        if input {
            spectra.input = tap_bands(ui, &monitor, Tap::Input, (track, device, generation), settings, true)
                .map(|(bands, _)| bands);
        }
    }
    if let Some((external_track, external_device)) = wants_external.filter(|_| showing_external) {
        let external_track = TrackId(external_track);
        let generation = spectrum.watch(spectrum::EXTERNAL_ROW, external_track, external_device);
        let watched = (external_track, external_device, generation);
        spectra.external = tap_bands(ui, &monitor, Tap::External, watched, settings, true).map(|(bands, _)| bands);
    }
    spectra
}

/// A frame-data key of one tap of `(track, device)`; the output's are the keys the panel always
/// used.
fn tap_id(tap: Tap, what: &'static str, track: TrackId, device: usize) -> egui::Id {
    match tap {
        Tap::Output => egui::Id::unique((what, track.0, device)),
        tap => egui::Id::unique((what, tap, track.0, device)),
    }
}

/// One tap's bands and its peak in dB, or `None` while nothing has played through it yet. The
/// ring's reading is folded once for each new append, not once a frame per panel, and while the
/// ring's appended count moves the panel asks for the next frame. The bands it returns are the
/// shown levels, gliding towards each fresh reading with attack/release ballistics, so the area
/// flows with the music instead of flickering. With `shown` false only the peak is read (the
/// meter), with no transform. `watched` is the tap's track, device and watch generation.
fn tap_bands(
    ui: &mut egui::Ui,
    monitor: &Arc<MeterMonitor>,
    tap: Tap,
    watched: (TrackId, usize, u32),
    settings: SpectrumSettings,
    shown: bool,
) -> Option<([f32; ANALYSER_BANDS], f32)> {
    let (track, device, watch_generation) = watched;
    let spectrum = monitor.spectrum();
    // The input ring is appended with the output's, block by block: the output's count tells when
    // either moved.
    let cursor = spectrum.appended(track, device).unwrap_or_default();
    let cursor_id = tap_id(tap, "eq-spectrum-cursor", track, device);
    if cursor != ui.ctx().data(|d| d.get_temp::<usize>(cursor_id)).unwrap_or(0) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    }
    ui.ctx().data_mut(|d| d.insert_temp(cursor_id, cursor));
    // While nothing new came in (or the compact panel and the strip both ask), the last fold is
    // reused.
    let folded_id = tap_id(tap, "eq-spectrum-folded", track, device);
    let points = settings.resolution;
    let folded = ui.ctx().data(|d| d.get_temp::<Folded>(folded_id));
    let (bands, peak_db) = match folded {
        Some((at, generation, was_shown, read, bands, peak))
            if at == cursor && generation == watch_generation && was_shown == shown && read == points =>
        {
            (*bands, peak)
        }
        _ => {
            let (bands, peak) = read_spectrum(ui, spectrum, tap, (track, device), shown.then_some(points))?;
            ui.ctx().data_mut(|d| {
                d.insert_temp(folded_id, (cursor, watch_generation, shown, points, Arc::new(bands), peak));
            });
            (bands, peak)
        }
    };
    if !shown {
        return Some((bands, peak_db));
    }
    let shown_id = tap_id(tap, "eq-spectrum-shown", track, device);
    let now = ui.input(|i| i.time);
    // The held levels belong to one monitor at one watch generation: a session switch reuses
    // the same keys, and a graph swap gives them a new owner and a reset ring.
    let owner: std::sync::Weak<suhina_engine::MeterMonitor> = Arc::downgrade(monitor);
    let stored = ui.ctx().data(|d| {
        d.get_temp::<(std::sync::Weak<suhina_engine::MeterMonitor>, u32, [f32; ANALYSER_BANDS], f64)>(shown_id)
    });
    let fresh = stored.is_none();
    let (mut levels, last) = match stored {
        Some((kept, generation, levels, last)) if kept.ptr_eq(&owner) && generation == watch_generation => {
            (levels, last)
        }
        _ => (bands, now),
    };
    // The compact panel and the strip may both ask in one frame: the glide steps once.
    if now > last || fresh {
        let frame = 1.0 / (now - last).clamp(1.0e-3, 1.0);
        let follower = AttackRelease::new(ANALYSER_ATTACK, settings.release, frame);
        step_levels(&mut levels, &bands, settings.freeze, &follower);
    }
    ui.ctx().data_mut(|d| d.insert_temp(shown_id, (owner, watch_generation, levels, now)));
    Some((levels, peak_db))
}

/// The analyser's shown levels one frame on, towards the fresh reading `bands` with `follower`'s
/// ballistics; frozen, they stay as they are: the spectrum held as it was when Freeze came on.
fn step_levels(
    levels: &mut [f32; ANALYSER_BANDS],
    bands: &[f32; ANALYSER_BANDS],
    freeze: bool,
    follower: &AttackRelease,
) {
    if freeze {
        return;
    }
    for (level, target) in levels.iter_mut().zip(bands.iter()) {
        *level = follower.rise(f64::from(*level), f64::from(*target)).clamp(-130.0, 30.0) as f32;
    }
}

/// The live response as drawn: `response` approached over [`LIVE_GLIDE`] from what was drawn
/// before (kept under `id`), stepped once per frame however many widgets ask (the compact panel
/// and the strip). Asks for frames while some point is still more than `visible` dB (about half
/// a pixel) from where it goes, and for none once what is left would not show.
fn glide_live(ui: &egui::Ui, id: egui::Id, response: Vec<f32>, visible: f32) -> Vec<f32> {
    let now = ui.input(|i| i.time);
    let kept = ui.ctx().data(|d| d.get_temp::<(Arc<Vec<f32>>, f64)>(id));
    let shown = match kept {
        Some((shown, last)) if shown.len() == response.len() => {
            if now > last {
                Arc::new(glide(&shown, &response, now - last))
            } else {
                shown
            }
        }
        _ => Arc::new(response.clone()),
    };
    if still_moving(&shown, &response, visible) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, (Arc::clone(&shown), now)));
    shown.to_vec()
}

/// Whether some point of `shown` is still more than `visible` dB from where it goes in `to`.
fn still_moving(shown: &[f32], to: &[f32], visible: f32) -> bool {
    shown.iter().zip(to).any(|(was, to)| (was - to).abs() > visible)
}

/// `shown` moved toward `to` for `seconds` (up to a second) over [`LIVE_GLIDE`].
fn glide(shown: &[f32], to: &[f32], seconds: f64) -> Vec<f32> {
    let step = (1.0 - (-seconds.clamp(0.0, 1.0) / LIVE_GLIDE).exp()) as f32;
    shown.iter().zip(to).map(|(was, to)| was + (to - was) * step).collect()
}

/// A tap's last fold, kept in the frame's data: the ring's appended count it read, the watch's
/// generation, whether the bands were read, the transform's length, the bands and the peak.
type Folded = (usize, u32, bool, usize, Arc<[f32; ANALYSER_BANDS]>, f32);

/// The frame's key for which panel shows its external spectrum, and the frame it last did.
const EXTERNAL_OWNER: &str = "eq-external-owner";

/// Whether the panel keyed `owner` shows its external spectrum, `wants` saying whether it has
/// one to show. The external row watches one device at a time, so one panel shows its external
/// spectrum: the one whose settings chose an EQ last ([`take_external`]) or, once that panel is
/// no longer drawn or no longer wants it, the next that wants one.
fn external_owner(ctx: &egui::Context, owner: egui::Id, wants: bool) -> bool {
    let frame = ctx.cumulative_frame_nr();
    let key = egui::Id::unique(EXTERNAL_OWNER);
    ctx.data_mut(|d| match d.get_temp::<(egui::Id, u64)>(key) {
        Some((held, _)) if held == owner => {
            if wants {
                d.insert_temp(key, (owner, frame));
            } else {
                d.remove::<(egui::Id, u64)>(key);
            }
            wants
        }
        Some((_, seen)) if seen + 1 >= frame => false,
        _ if wants => {
            d.insert_temp(key, (owner, frame));
            true
        }
        _ => false,
    })
}

/// Whether the panel keyed `owner` is the one that shows its external spectrum.
fn shows_external(ctx: &egui::Context, owner: egui::Id) -> bool {
    ctx.data(|d| d.get_temp::<(egui::Id, u64)>(egui::Id::unique(EXTERNAL_OWNER))).is_some_and(|(held, _)| held == owner)
}

/// Makes the panel keyed `owner` the one that shows its external spectrum: its settings chose an
/// EQ just now.
fn take_external(ctx: &egui::Context, owner: egui::Id) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(EXTERNAL_OWNER), (owner, frame)));
}

/// The frame's key for the EQs an analyser can show as its external spectrum
/// ([`publish_externals`]).
const EXTERNALS: &str = "eq-externals";

/// An EQ an analyser can draw as its external spectrum: its track, its index on that track's
/// chain, and the name its settings show ("Track · Device").
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct External {
    pub(crate) track: u32,
    pub(crate) device: usize,
    pub(crate) name: String,
}

/// The published EQs, with the key they were built for.
type ExternalList = ((u64, Option<u32>), Arc<Vec<External>>);

/// Puts every EQ on a chain's top level of `project` in the frame's data, for the analysers'
/// External setting: built again only when `key` (the project's revision, and which project)
/// moved. A grouped EQ is not offered: the External row lists the top level's.
pub(crate) fn publish_externals(
    ctx: &egui::Context,
    project: Option<&suhina_engine::model::Project>,
    key: (u64, Option<u32>),
) {
    let id = egui::Id::unique(EXTERNALS);
    if ctx.data(|d| d.get_temp::<ExternalList>(id)).is_some_and(|(kept, _)| kept == key) {
        return;
    }
    let list = project.map(externals).unwrap_or_default();
    ctx.data_mut(|d| d.insert_temp(id, (key, Arc::new(list))));
}

/// Every EQ on a chain's top level of `project`, track by track.
fn externals(project: &suhina_engine::model::Project) -> Vec<External> {
    let mut list = Vec::new();
    for track in &project.tracks {
        let Some(channel) = project.channels.iter().find(|channel| Some(channel.id) == track.channel) else {
            continue;
        };
        for (index, device) in channel.devices.iter().enumerate() {
            if matches!(&device.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "eq") {
                list.push(External {
                    track: track.id.0,
                    device: index,
                    name: format!("{} · {}", track.name, device.name),
                });
            }
        }
    }
    list
}

/// The pieces between two bands' centers in the analyser's smooth line.
const ANALYSER_STEPS: usize = 4;
/// The input spectrum's fill: the theme's accent at this strength, a hue of its own behind the
/// output's gray, so where a cut leaves the input standing over the output it reads at once.
const ANALYSER_INPUT: f32 = 0.35;
/// The strength of the overlap's mark, of its heat's color.
const ANALYSER_OVERLAP: f32 = 0.6;
/// How far below its own loudest band a spectrum's band still counts as strong, in dB: where the
/// output and the external spectrum are both strong, the overlap is marked.
const OVERLAP_DB: f64 = 18.0;

/// The center frequency of an analyser band.
fn band_center(band: usize) -> f64 {
    FREQUENCY.0 * (FREQUENCY.1 / FREQUENCY.0).powf((band as f64 + 0.5) / ANALYSER_BANDS as f64)
}

/// The analyser's bands as the display shows them: in dB at their centers, the tilt added.
fn shown_levels(bands: &[f32; ANALYSER_BANDS], tilt: f64) -> [f64; ANALYSER_BANDS] {
    std::array::from_fn(|band| tilted(f64::from(bands[band]), band_center(band), tilt))
}

/// The analyser's bands as points on the display: each band's center across, its shown level on
/// the analyser's own scale.
fn analyser_points(bands: &[f32; ANALYSER_BANDS], display: Rect, settings: SpectrumSettings) -> Vec<Pos2> {
    shown_levels(bands, settings.tilt)
        .iter()
        .enumerate()
        .map(|(band, &db)| {
            Pos2::new(frequency_x(band_center(band), display), analyser_y_in(db, display, settings.range))
        })
        .collect()
}

/// The points of `line` (left to right) to draw it with at most one to a pixel column: in each
/// column the highest (the smallest y), and the first and the last. A line of more points than
/// the display has pixels draws no finer, and each point costs the frame its triangles.
fn per_pixel(line: &[Pos2]) -> Vec<usize> {
    let mut kept: Vec<usize> = Vec::with_capacity(line.len().min(4096));
    let mut column = None;
    for (index, point) in line.iter().enumerate() {
        let here = point.x.floor();
        match (column, kept.last().copied()) {
            (Some(at), Some(last)) if at == here => {
                if line.get(last).is_some_and(|kept| point.y < kept.y)
                    && let Some(cell) = kept.last_mut()
                {
                    *cell = index;
                }
            }
            _ => {
                kept.push(index);
                column = Some(here);
            }
        }
    }
    if let Some(last) = line.len().checked_sub(1)
        && kept.last() != Some(&last)
    {
        kept.push(last);
    }
    kept
}

/// Fills the area under `line` down to `bottom`, the column under each point in `color(point)`.
fn fill_under(painter: &egui::Painter, line: &[Pos2], bottom: f32, color: impl Fn(usize) -> Color32) {
    let mut mesh = egui::Mesh::default();
    for (index, point) in line.iter().enumerate() {
        let shade = color(index);
        mesh.colored_vertex(*point, shade);
        mesh.colored_vertex(Pos2::new(point.x, bottom), shade);
    }
    for index in 1..line.len() as u32 {
        let top = index * 2;
        mesh.add_triangle(top - 2, top - 1, top);
        mesh.add_triangle(top - 1, top, top + 1);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// How hard the two spectra, as shown, clash in each band, 0 to 1: 0 where either is not strong
/// (more than [`OVERLAP_DB`] under its own loudest band, or at `floor`, the display's bottom, in
/// dB); where both are, how near the weaker of the two is to its own loudest, from a little at
/// [`OVERLAP_DB`] under it to 1 at it.
fn overlap(own: &[f64; ANALYSER_BANDS], external: &[f64; ANALYSER_BANDS], floor: f64) -> [f32; ANALYSER_BANDS] {
    let loudest = |levels: &[f64; ANALYSER_BANDS]| levels.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (own_top, external_top) = (loudest(own), loudest(external));
    let strength = |level: f64, top: f64| {
        (level > floor && level >= top - OVERLAP_DB).then(|| (1.0 - (top - level) / OVERLAP_DB).clamp(0.05, 1.0))
    };
    std::array::from_fn(|band| match (strength(own[band], own_top), strength(external[band], external_top)) {
        (Some(a), Some(b)) => a.min(b) as f32,
        _ => 0.0,
    })
}

/// The overlap's mark for a clash of `heat` (0 to 1): from the theme's warning ink, a mild clash,
/// to its error ink, a hard one, as a heat map reads.
fn overlap_color(heat: f32) -> Color32 {
    let (mild, hard) = (crate::kit::element::warning_ink(), crate::kit::element::error_ink());
    let t = heat.clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    let ([r1, g1, b1, _], [r2, g2, b2, _]) = (mild.to_array(), hard.to_array());
    Color32::from_rgb(mix(r1, r2), mix(g1, g2), mix(b1, b2)).gamma_multiply(ANALYSER_OVERLAP)
}

/// A Catmull-Rom curve through `points`, `steps` pieces between each two: the analyser's line
/// drawn smooth.
fn smooth(points: &[Pos2], steps: usize) -> Vec<Pos2> {
    if points.len() < 3 || steps < 2 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len() * steps);
    for i in 0..points.len() - 1 {
        let p0 = points[i.saturating_sub(1)];
        let (p1, p2) = (points[i], points[i + 1]);
        let p3 = points[(i + 2).min(points.len() - 1)];
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let along = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b
                    + (c - a) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                    + (3.0 * b - a - 3.0 * c + d) * t3)
            };
            out.push(Pos2::new(along(p0.x, p1.x, p2.x, p3.x), along(p0.y, p1.y, p2.y, p3.y)));
        }
    }
    if let Some(last) = points.last() {
        out.push(*last);
    }
    out
}

/// The tap's newest reading: the analyser's bands over its last `points` samples (none while
/// `points` is `None`, the analyser off) and the peak in dB of the ring's newest tenth. The
/// transform's window and plan are made once for each length and kept. `watched` is the tap's
/// track and device.
fn read_spectrum(
    ui: &egui::Ui,
    spectrum: &suhina_engine::spectrum::Spectrum,
    tap: Tap,
    watched: (TrackId, usize),
    points: Option<usize>,
) -> Option<([f32; ANALYSER_BANDS], f32)> {
    let (track, device) = watched;
    let (samples, _) = match tap {
        Tap::Input => spectrum.input_samples(track, device)?,
        Tap::Output | Tap::External => spectrum.samples(track, device)?,
    };
    // The meter reads the newest tenth of the ring: its peak, in dB.
    let recent = samples.len().saturating_sub(RING / 10);
    let peak = samples.get(recent..).unwrap_or_default().iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let peak_db = (20.0 * f64::from(peak).max(1e-6).log10()) as f32;
    // With the analyser off only the meter is drawn: no transform, no fold.
    let Some(points) = points else {
        return Some(([ANALYSER_DB.1 as f32 * 2.0; ANALYSER_BANDS], peak_db));
    };
    // The newest `points` samples: a shorter transform follows faster and resolves less.
    let points = SPECTRUM_RESOLUTIONS.iter().copied().find(|&n| n >= points).unwrap_or(RING).min(RING);
    let newest = samples.get(RING.saturating_sub(points)..).unwrap_or(&samples);
    let cache = egui::Id::unique(("eq-spectrum-analyser", points));
    let (window, plan) = ui.ctx().data_mut(|d| {
        if d.get_temp::<(Arc<[f32]>, Arc<dyn rustfft::Fft<f32>>)>(cache).is_none() {
            let plan: Arc<dyn rustfft::Fft<f32>> = rustfft::FftPlanner::<f32>::new().plan_fft_forward(points);
            d.insert_temp(cache, (Arc::<[f32]>::from(hann(points)), plan));
        }
        d.get_temp::<(Arc<[f32]>, Arc<dyn rustfft::Fft<f32>>)>(cache)
    })?;
    let mut bins: Vec<rustfft::num_complex::Complex<f32>> = newest
        .iter()
        .zip(window.iter())
        .map(|(&sample, &weight)| rustfft::num_complex::Complex::new(sample * weight, 0.0))
        .collect();
    plan.process(&mut bins);
    let sum = window.iter().sum::<f32>().max(1.0);
    let bands = fold(&bins, sum, spectrum.sample_rate());
    Some((bands, peak_db))
}

/// The analyser's Hann window over `points` samples, `0.5 − 0.5·cos(2πn/N)`: nothing at either end
/// and full weight in the middle, so a steady tone keeps to a few bins.
fn hann(points: usize) -> Vec<f32> {
    (0..points).map(|n| (0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / points as f64).cos()) as f32).collect()
}

/// The transform's bins folded into the analyser's bands: each band the loudest bin in it, as
/// a sine's amplitude against full scale in dB. The transform's length is the bins' count;
/// `window_sum` is the Hann window's sum, `rate` the rate the ring was filled at.
fn fold(bins: &[rustfft::num_complex::Complex<f32>], window_sum: f32, rate: f64) -> [f32; ANALYSER_BANDS] {
    let points = bins.len().max(4);
    let mut bands = [0.0; ANALYSER_BANDS];
    for (band, bands_out) in bands.iter_mut().enumerate() {
        let lo = FREQUENCY.0 * (FREQUENCY.1 / FREQUENCY.0).powf(band as f64 / ANALYSER_BANDS as f64);
        let hi = FREQUENCY.0 * (FREQUENCY.1 / FREQUENCY.0).powf((band + 1) as f64 / ANALYSER_BANDS as f64);
        let first = (lo * points as f64 / rate).ceil().clamp(1.0, (points / 2 - 1) as f64) as usize;
        let last = (hi * points as f64 / rate).floor().clamp(0.0, (points / 2) as f64) as usize;
        let mut peak = 0.0f32;
        if last >= first {
            // A band holding bins: the loudest of them.
            for binned in first..=last {
                if let Some(cell) = bins.get(binned) {
                    peak = peak.max(cell.norm());
                }
            }
        } else {
            // A band narrower than a bin (the low end): the level between the two bins around its
            // center, so neighboring bands glide instead of repeating one bin as a step.
            let center = ((lo * hi).sqrt() * points as f64 / rate).clamp(1.0, (points / 2 - 1) as f64);
            let below = center.floor() as usize;
            let t = (center - below as f64) as f32;
            let at = |i: usize| bins.get(i).map_or(0.0, |c| c.norm());
            peak = at(below) * (1.0 - t) + at(below + 1) * t;
        }
        let db = 20.0 * f64::from(2.0 * peak / window_sum).max(1e-9).log10();
        *bands_out = (db as f32).clamp(-130.0, 30.0);
    }
    bands
}

/// A small square button with a face drawn by `face`; returns its response.
fn small_button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: egui::Id,
    label: &str,
    lit: Option<Color32>,
    face: impl FnOnce(&egui::Painter, Rect, Color32),
) -> Response {
    let colors = super::device_canvas::colors();
    let response = ui.interact(rect, id, Sense::click()).on_hover_text(label);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let painter = ui.painter_at(rect.expand(1.0));
    let fill = match lit {
        Some(color) => color,
        None if response.hovered() => colors.control_active,
        None => colors.control_background,
    };
    painter.rect_filled(rect, 3.0, fill);
    let ink = if lit.is_some() { colors.text_inverse } else { colors.text_secondary };
    face(&painter, rect, ink);
    response
}

/// The icons the panel's buttons draw.
#[derive(Clone, Copy)]
enum Icon {
    Power,
    Delete,
    Previous,
    Next,
    Piano,
    Analyser,
    Pencil,
    Phones,
    Gear,
    Down,
    Sliders,
}

fn icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let stroke = Stroke::new(1.35, color);
    match icon {
        Icon::Power => {
            // An arc open at the top, with the stem through the gap.
            let points: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = (-0.32 + 1.64 * i as f32 / 20.0) * std::f32::consts::PI;
                    c + Vec2::new(0.0, 0.5) + Vec2::new(a.cos(), a.sin()) * 4.1
                })
                .collect();
            painter.add(egui::Shape::line(points, stroke));
            painter.line_segment([c + Vec2::new(0.0, -4.8), c], stroke);
        }
        Icon::Delete => {
            painter.line_segment([c + Vec2::splat(-3.2), c + Vec2::splat(3.2)], stroke);
            painter.line_segment([c + Vec2::new(3.2, -3.2), c + Vec2::new(-3.2, 3.2)], stroke);
        }
        Icon::Previous => {
            painter.add(egui::Shape::line(
                vec![c + Vec2::new(2.0, -3.8), c + Vec2::new(-2.0, 0.0), c + Vec2::new(2.0, 3.8)],
                stroke,
            ));
        }
        Icon::Next => {
            painter.add(egui::Shape::line(
                vec![c + Vec2::new(-2.0, -3.8), c + Vec2::new(2.0, 0.0), c + Vec2::new(-2.0, 3.8)],
                stroke,
            ));
        }
        Icon::Piano => {
            let keys = Rect::from_center_size(c, Vec2::new(12.0, 7.6));
            painter.rect_stroke(keys, 0.0, stroke, egui::StrokeKind::Inside);
            for x in [-2.0, 2.0] {
                painter.line_segment([Pos2::new(c.x + x, keys.top()), Pos2::new(c.x + x, keys.bottom())], stroke);
            }
            for x in [-3.0, 1.0] {
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(c.x + x, keys.top()), Vec2::new(2.0, 4.2)),
                    0.0,
                    color,
                );
            }
        }
        Icon::Pencil => {
            painter.add(egui::Shape::closed_line(
                vec![
                    c + Vec2::new(-4.2, 4.2),
                    c + Vec2::new(-3.2, 1.4),
                    c + Vec2::new(2.4, -4.2),
                    c + Vec2::new(4.2, -2.4),
                    c + Vec2::new(-1.4, 3.2),
                ],
                stroke,
            ));
        }
        Icon::Phones => {
            let points: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = std::f32::consts::PI + std::f32::consts::PI * i as f32 / 16.0;
                    c + Vec2::new(0.0, 1.0) + Vec2::new(a.cos(), a.sin()) * 4.4
                })
                .collect();
            painter.add(egui::Shape::line(points, stroke));
            for x in [-5.2, 3.1] {
                painter.rect_filled(Rect::from_min_size(c + Vec2::new(x, 0.5), Vec2::new(2.1, 3.8)), 0.0, color);
            }
        }
        Icon::Down => {
            painter.add(egui::Shape::convex_polygon(
                vec![c + Vec2::new(-3.0, -1.5), c + Vec2::new(3.0, -1.5), c + Vec2::new(0.0, 2.0)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Sliders => {
            for (i, at) in [-0.4f32, 0.3, -0.1].into_iter().enumerate() {
                let x = c.x - 4.0 + i as f32 * 4.0;
                painter.line_segment([Pos2::new(x, c.y - 5.0), Pos2::new(x, c.y + 5.0)], Stroke::new(1.0, color));
                painter.rect_filled(
                    Rect::from_center_size(Pos2::new(x, c.y + at * 8.0), Vec2::new(3.0, 2.0)),
                    0.0,
                    color,
                );
            }
        }
        Icon::Gear => {
            painter.circle_stroke(c, 2.2, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = Vec2::new(a.cos(), a.sin());
                painter.line_segment([c + d * 3.6, c + d * 5.4], stroke);
            }
        }
        Icon::Analyser => {
            for (dx, h) in [(-5.0, 3.0), (-2.0, 6.0), (1.0, 4.0), (4.0, 7.0)] {
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(c.x + dx, c.y + 4.0 - h), Vec2::new(2.0, h)),
                    0.0,
                    color,
                );
            }
        }
    }
}

/// A type's glyph: the shape of its response, drawn small, up from the bottom of `rect`.
fn glyph(painter: &egui::Painter, rect: Rect, kind: usize, color: Color32) {
    let at = |x: f32, y: f32| Pos2::new(rect.left() + x * rect.width(), rect.bottom() - y * rect.height());
    let shape: &[(f32, f32)] = match kind {
        LOW_CUT => &[(0.0, 0.05), (0.3, 0.1), (0.5, 0.5), (0.65, 0.9), (1.0, 0.9)],
        1 => &[(0.0, 0.9), (0.4, 0.85), (0.6, 0.5), (0.8, 0.2), (1.0, 0.15)],
        2 => &[(0.0, 0.5), (0.3, 0.52), (0.45, 0.75), (0.5, 0.85), (0.55, 0.75), (0.7, 0.52), (1.0, 0.5)],
        3 => &[(0.0, 0.5), (0.35, 0.48), (0.45, 0.25), (0.5, 0.15), (0.55, 0.25), (0.65, 0.48), (1.0, 0.5)],
        4 => &[(0.0, 0.15), (0.2, 0.2), (0.4, 0.5), (0.6, 0.85), (1.0, 0.9)],
        HIGH_CUT => &[(0.0, 0.9), (0.35, 0.9), (0.5, 0.5), (0.7, 0.1), (1.0, 0.05)],
        6 => &[(0.0, 0.2), (0.3, 0.2), (0.5, 0.5), (0.7, 0.8), (1.0, 0.8)],
        _ => &[(0.0, 0.1), (1.0, 0.9)],
    };
    let points: Vec<Pos2> = shape.iter().map(|(x, y)| at(*x, *y)).collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.2, color)));
}

/// The shape menu of band `slot`, opened from `response`: every type with its glyph, and a cut's
/// slopes.
fn shape_menu(panel: &mut Panel<'_>, response: &Response, slot: usize, band: Band) {
    let mut picked = None;
    let mut slope = None;
    egui::Popup::menu(response).show(|ui| {
        shape_items(ui, band.kind, &mut picked);
        slope_items(ui, band, &mut slope);
    });
    if let Some(kind) = picked.filter(|kind| *kind != band.kind) {
        panel.edit(&[(slot, "Type", kind as f64)], "eq-curve-type");
    }
    if let Some(slope) = slope.filter(|slope| *slope != band.slope) {
        panel.edit(&[(slot, "Slope", slope as f64)], "eq-curve-slope");
    }
}

/// A cut's slopes under the shapes, its own lit; nothing for a band of another type.
fn slope_items(ui: &mut egui::Ui, band: Band, picked: &mut Option<usize>) {
    if !is_cut(band.kind) {
        return;
    }
    crate::kit::menu::separator(ui);
    crate::kit::menu::heading(ui, "Slope");
    for (slope, name) in SLOPE_NAMES.iter().enumerate() {
        if crate::kit::menu::item(ui, name, slope == band.slope).clicked() {
            *picked = Some(slope);
        }
    }
}

/// The name of a band's shape as the panel writes it: a cut with its steepness ("Low Cut 48").
fn shape_name(band: &Band) -> String {
    let name = TYPE_NAMES.get(band.kind).copied().unwrap_or_default();
    match SLOPES_DB.get(band.slope).filter(|_| is_cut(band.kind)) {
        Some(db) => format!("{name} {db}"),
        None => name.to_string(),
    }
}

/// The shape menu's items: each type with its glyph, the band's own lit.
fn shape_items(ui: &mut egui::Ui, current: usize, picked: &mut Option<usize>) {
    let colors = super::device_canvas::colors();
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.set_min_width(130.0);
    for (kind, name) in TYPE_NAMES.iter().enumerate() {
        let response = crate::kit::menu::item(ui, name, kind == current);
        glyph(
            ui.painter(),
            Rect::from_min_size(
                Pos2::new(ui.max_rect().right() - 18.0, response.rect.center().y - 4.5),
                Vec2::new(14.0, 9.0),
            ),
            kind,
            colors.text_value,
        );
        if response.clicked() {
            *picked = Some(kind);
        }
    }
}

/// The placement menu of band `slot`, opened from `response`: the five placements, then a split
/// into a left/right or a mid/side pair.
fn place_menu(panel: &mut Panel<'_>, response: &Response, slot: usize, band: Band) {
    let colors = super::device_canvas::colors();
    let mut picked = None;
    let mut split = None;
    let free = panel.bands.iter().any(|b| !b.in_use);
    egui::Popup::menu(response).show(|ui| {
        for (place, name) in PLACE_NAMES.iter().enumerate() {
            let response = crate::kit::menu::item(ui, name, place == band.place);
            let mark = Rect::from_center_size(
                Pos2::new(ui.max_rect().right() - 10.0, response.rect.center().y),
                Vec2::splat(7.0),
            );
            ui.painter().rect_filled(mark, 2.0, place_color(place, &colors));
            if response.clicked() {
                picked = Some(place);
            }
        }
        crate::kit::menu::separator(ui);
        for (label, pair) in [("Split into L/R", (1usize, 2usize)), ("Split into M/S", (3, 4))] {
            if crate::kit::menu::command(ui, icons::SPLIT_BAND, label, None, free).clicked() {
                split = Some(pair);
            }
        }
    });
    if let Some(place) = picked.filter(|place| *place != band.place) {
        panel.edit(&[(slot, "Place", place as f64)], "eq-curve-place");
    }
    if let Some(pair) = split {
        split_band(panel, slot, band, pair);
    }
}

/// What was picked in a band's right-click menu.
#[derive(Clone, Copy)]
enum BandChoice {
    Shape(usize),
    Slope(usize),
    Place(usize),
    Split((usize, usize)),
    Mode(usize),
    Copy,
    Delete,
}

/// The band's right-click menu: its shapes, then its placements and the splits, its modes, and copy
/// and delete. Gives what was picked.
fn band_menu_items(ui: &mut egui::Ui, panel: &Panel<'_>, band: Band) -> Option<BandChoice> {
    let colors = super::device_canvas::colors();
    let mut chosen = None;
    let mut shape = None;
    shape_items(ui, band.kind, &mut shape);
    if let Some(kind) = shape {
        chosen = Some(BandChoice::Shape(kind));
    }
    let mut slope = None;
    slope_items(ui, band, &mut slope);
    if let Some(slope) = slope {
        chosen = Some(BandChoice::Slope(slope));
    }
    crate::kit::menu::separator(ui);
    for (place, name) in PLACE_NAMES.iter().enumerate() {
        let response = crate::kit::menu::item(ui, name, place == band.place);
        let mark =
            Rect::from_center_size(Pos2::new(ui.max_rect().right() - 10.0, response.rect.center().y), Vec2::splat(7.0));
        ui.painter().rect_filled(mark, 2.0, place_color(place, &colors));
        if response.clicked() {
            chosen = Some(BandChoice::Place(place));
        }
    }
    crate::kit::menu::separator(ui);
    let free = panel.bands.iter().any(|b| !b.in_use);
    for (label, pair) in [("Split into L/R", (1usize, 2usize)), ("Split into M/S", (3, 4))] {
        if crate::kit::menu::command(ui, icons::SPLIT_BAND, label, None, free).clicked() {
            chosen = Some(BandChoice::Split(pair));
        }
    }
    crate::kit::menu::separator(ui);
    for (mode, name) in MODE_NAMES.iter().enumerate() {
        let allowed = effective_mode(mode as f64, band.kind) == mode;
        if crate::kit::menu::Entry::new(name).chosen(band.mode == mode).enabled(allowed).show(ui).clicked() {
            chosen = Some(BandChoice::Mode(mode));
        }
    }
    crate::kit::menu::separator(ui);
    if crate::kit::menu::command(ui, icons::COPY, "Copy", None, true).clicked() {
        chosen = Some(BandChoice::Copy);
    }
    if crate::kit::menu::command(ui, icons::DELETE, "Delete", None, true).clicked() {
        chosen = Some(BandChoice::Delete);
    }
    chosen
}

/// Carries out what was picked in band `slot`'s right-click menu. Copy and delete take the selected
/// bands when the band is among them, else the band alone.
fn band_menu_choice(ctx: &egui::Context, panel: &mut Panel<'_>, slot: usize, band: Band, choice: BandChoice) {
    match choice {
        BandChoice::Shape(kind) if kind != band.kind => panel.edit(&[(slot, "Type", kind as f64)], "eq-curve-type"),
        BandChoice::Slope(slope) if slope != band.slope => {
            panel.edit(&[(slot, "Slope", slope as f64)], "eq-curve-slope")
        }
        BandChoice::Place(place) if place != band.place => {
            panel.edit(&[(slot, "Place", place as f64)], "eq-curve-place")
        }
        BandChoice::Split(pair) => split_band(panel, slot, band, pair),
        BandChoice::Mode(mode) => {
            if mode != band.mode {
                panel.edit(&[(slot, "Mode", mode as f64)], "eq-curve-mode");
            }
            panel.state.dynamics = mode > 0;
        }
        BandChoice::Copy => {
            let slots = if panel.in_group(slot) { panel.group() } else { vec![slot] };
            copy_bands(ctx, panel, &slots);
        }
        BandChoice::Delete => panel.delete(slot),
        _ => {}
    }
}

/// The temp data key of the bands copied ([`copy_bands`]): every field of each but In Use, by name,
/// kept while the app runs so they can be pasted into any EQ.
const BAND_CLIPBOARD: &str = "eq-band-clipboard";

/// Bands `slots` in use, every field of each but In Use, by name.
fn band_fields(panel: &Panel<'_>, slots: &[usize]) -> Vec<Vec<(String, f64)>> {
    slots
        .iter()
        .filter(|&&slot| panel.bands.get(slot).is_some_and(|b| b.in_use))
        .map(|&slot| {
            BAND_FIELDS
                .iter()
                .filter(|field| **field != "InUse")
                .filter_map(|field| panel.parameter(slot, field).map(|p| (field.to_string(), p.value)))
                .collect()
        })
        .collect()
}

/// Copies bands `slots`, every field of each but In Use, for [`paste_bands`].
fn copy_bands(ctx: &egui::Context, panel: &Panel<'_>, slots: &[usize]) {
    let copied = band_fields(panel, slots);
    if !copied.is_empty() {
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(BAND_CLIPBOARD), Arc::new(copied)));
    }
}

/// Pastes the copied bands into the free slots ([`place_bands`]).
fn paste_bands(ctx: &egui::Context, panel: &mut Panel<'_>) {
    if let Some(copied) = ctx.data(|d| d.get_temp::<Arc<Vec<Vec<(String, f64)>>>>(egui::Id::unique(BAND_CLIPBOARD))) {
        place_bands(panel, &copied);
    }
}

/// Puts `copied` into the free slots, in order, as one undo step, and selects them; with fewer
/// free slots than bands, as many as there are room for.
fn place_bands(panel: &mut Panel<'_>, copied: &[Vec<(String, f64)>]) {
    let free: Vec<usize> = (0..BANDS).filter(|&s| panel.bands.get(s).is_some_and(|b| !b.in_use)).collect();
    let mut edits: Vec<(usize, &str, f64)> = Vec::new();
    let mut group = 0u32;
    for (band, &slot) in copied.iter().zip(&free) {
        edits.push((slot, "InUse", 1.0));
        for (field, value) in band {
            if let Some(&known) = BAND_FIELDS.iter().find(|f| **f == field.as_str()) {
                edits.push((slot, known, *value));
            }
        }
        group |= 1 << slot;
    }
    if edits.is_empty() {
        return;
    }
    panel.edit(&edits, "eq-curve-paste");
    panel.state.group = group;
    panel.state.selected = free.first().copied();
}

/// Carries out an edit key the window handed the panel ([`ask_band_key`]): Delete, Ctrl+C, X and D
/// take the selected bands (every selected one when the selected band is among them), Ctrl+V the
/// copied bands and Ctrl+A every band in use. With nothing to act on a key does nothing.
fn band_key(ctx: &egui::Context, panel: &mut Panel<'_>, key: BandKey, track: TrackId) {
    let selected = panel.selected().map(|(slot, _)| {
        let slots = if panel.in_group(slot) { panel.group() } else { vec![slot] };
        (slot, slots)
    });
    suhina_plugins::trace!(
        "eq key {key:?}: selected {:?} of {:?} on track {}",
        selected.as_ref().map(|(_, slots)| slots),
        panel.address.target,
        track.0
    );
    match (key, selected) {
        (BandKey::Delete, Some((slot, _))) => panel.delete(slot),
        (BandKey::Copy, Some((_, slots))) => copy_bands(ctx, panel, &slots),
        (BandKey::Cut, Some((slot, slots))) => {
            copy_bands(ctx, panel, &slots);
            panel.delete(slot);
        }
        (BandKey::Duplicate, Some((_, slots))) => {
            let copied = band_fields(panel, &slots);
            place_bands(panel, &copied);
        }
        (BandKey::Paste, _) => paste_bands(ctx, panel),
        (BandKey::SelectAll, _) => {
            let used = panel.used();
            if let Some(&first) = used.first() {
                let keep = panel.state.selected.filter(|slot| used.contains(slot));
                panel.select(keep.unwrap_or(first));
                panel.state.group = used.iter().fold(0, |group, slot| group | 1 << slot);
            }
        }
        _ => {}
    }
}

/// The dynamics' parameters, which a new band takes at their defaults and a split copies.
const DYNAMICS_FIELDS: [&str; 14] = [
    "Mode",
    "Range",
    "Threshold",
    "Attack",
    "Release",
    "Detail",
    "Trigger",
    "AutoThreshold",
    "AutoTimes",
    "Detector",
    "DetectLow",
    "DetectHigh",
    "Tilt",
    "Soft",
];

/// The edits that put band `slot`'s mode and dynamics at their defaults, for a band made anew in
/// a slot that may have held a Dynamic or Spectral band before.
fn dynamics_defaults(panel: &Panel<'_>, slot: usize) -> Vec<(usize, &'static str, f64)> {
    DYNAMICS_FIELDS.iter().filter_map(|&field| panel.parameter(slot, field).map(|p| (slot, field, p.default))).collect()
}

/// Splits a band into a pair: it takes the first placement of `pair`, and a copy of it in the
/// first free slot takes the second, so the two sides can then be set apart. One undo step.
fn split_band(panel: &mut Panel<'_>, slot: usize, band: Band, pair: (usize, usize)) {
    let Some(copy) = panel.bands.iter().position(|b| !b.in_use) else { return };
    panel.edit(
        &[
            (slot, "Place", pair.0 as f64),
            (copy, "InUse", 1.0),
            (copy, "On", if band.on { 1.0 } else { 0.0 }),
            (copy, "Type", band.kind as f64),
            (copy, "Slope", band.slope as f64),
            (copy, "Frequency", band.frequency),
            (copy, "Gain", band.gain),
            (copy, "Q", band.q),
            (copy, "Place", pair.1 as f64),
        ]
        .into_iter()
        // The copy has the band's mode and dynamics too: only the placements differ.
        .chain(DYNAMICS_FIELDS.iter().filter_map(|&field| panel.parameter(slot, field).map(|p| (copy, field, p.value))))
        .collect::<Vec<_>>(),
        "eq-curve-split",
    );
}

/// The menu of the bands in use, opened from the band number: picking one selects it.
fn band_menu(panel: &mut Panel<'_>, response: &Response) {
    let mut picked = None;
    let listed: Vec<(usize, Band)> = panel.used().into_iter().filter_map(|s| Some((s, *panel.bands.get(s)?))).collect();
    let selected = panel.state.selected;
    egui::Popup::context_menu(response).show(|ui| {
        for (slot, band) in &listed {
            let text = format!(
                "{}. {} · {} · {}{}",
                slot + 1,
                shape_name(band),
                frequency_text(band.frequency),
                PLACE_LETTERS[band.place],
                if band.on { "" } else { " (off)" }
            );
            if crate::kit::menu::item(ui, &text, selected == Some(*slot)).clicked() {
                picked = Some(*slot);
            }
        }
    });
    if let Some(slot) = picked {
        panel.select(slot);
    }
}

/// Where a value control draws its dial: at the left with the caption and value beside it (the
/// compact column), or on top with the caption and value under it (the floating panel).
#[derive(Clone, Copy, PartialEq)]
enum DialLayout {
    Beside,
    Above,
}

/// The band values a dial edits, in this order: the static three, then the dynamics.
const FIELDS: [&str; 11] =
    ["Frequency", "Gain", "Q", "Range", "Threshold", "Attack", "Release", "Detail", "Slope", "DetectLow", "DetectHigh"];
const CAPTIONS: [&str; 11] =
    ["Freq", "Gain", "Q", "Range", "Thresh", "Attack", "Release", "Detail", "Slope", "Low", "High"];
/// A free detector range's low and high edges.
const DETECT_LOW: usize = 9;
const DETECT_HIGH: usize = 10;
/// A cut's steepness, which a cut's dials and card show in the Gain's place.
const SLOPE_FIELD: usize = 8;
const RANGE: usize = 3;
const THRESHOLD: usize = 4;
const ATTACK: usize = 5;
const RELEASE: usize = 6;
const DETAIL: usize = 7;

/// A dial's value as the panel reads it.
fn field_text(field: usize, value: f64) -> String {
    match field {
        0 | DETECT_LOW | DETECT_HIGH => frequency_text(value),
        1 | RANGE => gain_text(value),
        THRESHOLD => format!("{value:.0} dB"),
        ATTACK | RELEASE => {
            let ms = value * 1000.0;
            if ms < 10.0 { format!("{ms:.1} ms") } else { format!("{ms:.0} ms") }
        }
        DETAIL => format!("{:.0} %", value * 100.0),
        SLOPE_FIELD => SLOPE_NAMES.get(value.round().max(0.0) as usize).copied().unwrap_or_default().to_string(),
        _ => format!("{value:.2}"),
    }
}

/// Whether the band does not use `field`'s value now: a threshold while it follows the band
/// (Auto Threshold, or a Soft Spectral band, which has none), attack and release while they follow
/// the band.
fn unused_value(field: usize, band: &Band) -> bool {
    match field {
        THRESHOLD => band.auto_threshold || (band.mode == 2 && band.soft),
        ATTACK | RELEASE => band.auto_times,
        _ => false,
    }
}

/// A dial's value as it shows: "Auto" or "Soft" where the band does not use the value
/// ([`unused_value`]), the value in its unit otherwise.
fn dial_text(field: usize, value: f64, band: &Band) -> String {
    match field {
        THRESHOLD if band.mode == 2 && band.soft => "Soft".to_owned(),
        THRESHOLD if band.auto_threshold => "Auto".to_owned(),
        ATTACK | RELEASE if band.auto_times => "Auto".to_owned(),
        _ => field_text(field, value),
    }
}

/// The dials of a Dynamic or Spectral band's dynamics, in order: Range, Threshold, Detail (a
/// Spectral band), Attack and Release, then a free detector's Low and High.
fn dynamics_fields(band: &Band) -> Vec<usize> {
    let mut fields = vec![RANGE, THRESHOLD];
    if band.mode == 2 {
        fields.push(DETAIL);
    }
    fields.extend([ATTACK, RELEASE]);
    if band.free {
        fields.extend([DETECT_LOW, DETECT_HIGH]);
    }
    fields
}

/// The Slope nearest to `db` dB/octave, as its index in `SLOPES_DB`.
fn nearest_slope(db: f64) -> usize {
    SLOPES_DB
        .iter()
        .enumerate()
        .min_by(|a, b| (f64::from(*a.1) - db).abs().total_cmp(&(f64::from(*b.1) - db).abs()))
        .map_or(DEFAULT_SLOPE, |(index, _)| index)
}

/// A typed value of a dial in its parameter's unit: a frequency (also a note or "k"), attack and
/// release in milliseconds, Detail in percent, anything else a number.
fn parse_field(field: usize, typed: &str) -> Option<f64> {
    match field {
        0 | DETECT_LOW | DETECT_HIGH => parse_frequency(typed),
        ATTACK | RELEASE => parse_number(typed).map(|ms| ms / 1000.0),
        DETAIL => parse_number(typed).map(|percent| percent / 100.0),
        // A slope is typed in dB/octave and lands on the nearest one there is.
        SLOPE_FIELD => parse_number(typed).map(|db| nearest_slope(db) as f64),
        _ => parse_number(typed),
    }
}

/// One of the selected band's values: a dial with its caption and value. Dragging moves the
/// value (Shift for precision); a double click resets it; a click makes it the active value, so
/// the arrows step it and a typed value is set with Enter.
fn value_dial(ui: &mut egui::Ui, panel: &mut Panel<'_>, cell: Rect, slot: usize, field: usize, layout: DialLayout) {
    let Some(band) = panel.bands.get(slot).copied() else { return };
    // A cut has no gain: its Gain dial is its Slope, stepped from one slope to the next.
    let field = if field == 1 && is_cut(band.kind) { SLOPE_FIELD } else { field };
    let stepped = field == SLOPE_FIELD;
    let Some(&field_name) = FIELDS.get(field) else { return };
    let Some(parameter) = panel.parameter(slot, field_name).cloned() else { return };
    // A cut's Slope stands in the Gain's place and is no dynamics' value.
    let dynamics = field != SLOPE_FIELD && field >= RANGE;
    let inactive = !band.on
        || (field == 1 && !band.gain_editable())
        || (dynamics && band.mode == 0)
        || (field == DETAIL && band.mode != 2)
        || (matches!(field, DETECT_LOW | DETECT_HIGH) && !band.free)
        || unused_value(field, &band);
    let logarithmic = matches!(field, 0 | 2 | ATTACK | RELEASE | DETECT_LOW | DETECT_HIGH);
    let colors = super::device_canvas::colors();
    let painter = ui.painter_at(cell);
    if layout == DialLayout::Beside {
        painter.rect_filled(cell, 3.0, colors.window_background.gamma_multiply(0.45));
    }
    let text = dial_text(field, parameter.value, &band);
    let caption = CAPTIONS.get(field).copied().unwrap_or_default();
    let (ink, value_ink) = if inactive {
        (colors.text_secondary.gamma_multiply(0.6), colors.text_secondary.gamma_multiply(0.6))
    } else {
        (colors.text_secondary, colors.text_value)
    };
    let (center, size) = match layout {
        DialLayout::Beside => {
            painter.text(
                Pos2::new(cell.left() + 27.0, cell.top() + 8.0),
                Align2::LEFT_CENTER,
                caption,
                theme::ui_font(9.5),
                ink,
            );
            painter.text(
                Pos2::new(cell.left() + 27.0, cell.top() + 19.5),
                Align2::LEFT_CENTER,
                text.clone(),
                theme::mono_font(9.5),
                value_ink,
            );
            (Pos2::new(cell.left() + 12.0, cell.center().y), 20.0)
        }
        DialLayout::Above => {
            let x = cell.center().x;
            painter.text(
                Pos2::new(x, cell.bottom() - 18.0),
                Align2::CENTER_CENTER,
                caption.to_uppercase(),
                theme::ui_font(9.0),
                ink,
            );
            painter.text(
                Pos2::new(x, cell.bottom() - 6.0),
                Align2::CENTER_CENTER,
                text.clone(),
                theme::mono_font(9.5),
                value_ink,
            );
            (
                Pos2::new(x, cell.top() + 22.0),
                match field {
                    1 => 34.0,
                    _ if dynamics => 26.0,
                    _ => 30.0,
                },
            )
        }
    };

    let response = ui
        .interact(
            cell,
            panel.address.ids.with(("eq-dial", slot, field, layout == DialLayout::Above)),
            Sense::click_and_drag(),
        )
        .on_hover_text(format!(
            "{}: drag; Shift for precision; double-click resets; click and type a value, then Enter{}.",
            parameter.name,
            if field == 0 { " (also a note, A4, or 6k3)" } else { "" }
        ))
        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::SpinButton, true, &parameter.name);
        info.current_text_value = Some(text.clone());
        info
    });
    if response.clicked() || response.dragged() {
        panel.select(slot);
    }
    let normalized = |value: f64| {
        if logarithmic && parameter.min > 0.0 {
            ((value.max(parameter.min).ln() - parameter.min.ln()) / (parameter.max.ln() - parameter.min.ln()))
                .clamp(0.0, 1.0)
        } else if parameter.max > parameter.min {
            ((value - parameter.min) / (parameter.max - parameter.min)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let denormalized = |norm: f64| {
        if logarithmic && parameter.min > 0.0 {
            (parameter.min.ln() + norm * (parameter.max.ln() - parameter.min.ln())).exp()
        } else {
            parameter.min + norm * (parameter.max - parameter.min)
        }
    };
    let at = normalized(parameter.value);
    crate::kit::widgets::dial(&painter, center, size, at as f32, Some(&response));
    // A Dynamic or Spectral band's Gain dial carries its range as a ring outside it, from its gain
    // to its gain plus the range, and the change happening now as a bar on the ring.
    if field == 1 && band.mode > 0 {
        let span = |value: f64| normalized(value.clamp(parameter.min, parameter.max)) as f32;
        let (radius, tint) = (size / 2.0 + 3.0, band_color(slot));
        let ring = dial_arc(center, radius, span(parameter.value), span(parameter.value + band.range));
        painter.add(egui::Shape::line(ring, Stroke::new(1.5, tint.gamma_multiply(0.5))));
        if let Some(change) = panel.live.and_then(|live| live.get(slot).copied()).filter(|c| c.abs() > 0.05) {
            let bar = dial_arc(center, radius, span(parameter.value), span(parameter.value + f64::from(change)));
            painter.add(egui::Shape::line(bar, Stroke::new(3.0, tint)));
        }
    }
    let held = response.is_pointer_button_down_on();
    // In listen mode, a band whose dial is held is heard alone.
    if held && panel.state.audition {
        panel.listen = Some(slot);
    }
    let state_id = response.id.with("start");
    let start = ui.ctx().data_mut(|d| {
        if held && d.get_temp::<f64>(state_id).is_none() {
            d.insert_temp(state_id, at);
        }
        d.get_temp::<f64>(state_id)
    });
    // A click makes it the active value: the arrows step it, and what is typed is set with Enter
    // (a frequency also as a note or in "k" notation); Escape or a click elsewhere lets it go.
    let accept: fn(char) -> bool = if matches!(field, 0 | DETECT_LOW | DETECT_HIGH) {
        frequency_char
    } else {
        |c| c.is_ascii_digit() || matches!(c, '-' | '.' | ',')
    };
    let field_name = FIELDS.get(field).copied().unwrap_or("Frequency");
    let (keys, key_fine, typed) = crate::kit::widgets::value_keys_accepting(ui, &response, accept);
    let key_fine = if key_fine { 0.1 } else { 1.0 };
    let typed_value = typed.as_deref().and_then(|t| parse_field(field, t));
    let mut next = start.unwrap_or(at);
    let moved = scaled_drag(ui, &response, 0.1);
    if response.dragged() {
        next = (next - f64::from(moved.y) / crate::kit::widgets::PARAMETER_DRAG_PIXELS).clamp(0.0, 1.0);
    }
    // A stepped value's arrow moves one step, whatever Shift says.
    let key_step = if stepped { 1.0 / (parameter.max - parameter.min).max(1.0) } else { 0.01 * key_fine };
    next = (next + f64::from(keys) * key_step).clamp(0.0, 1.0);
    if let Some(value) = typed_value {
        let value = value.clamp(parameter.min, parameter.max);
        if field == 1 {
            panel.widen_for(value);
        }
        panel.edit(&[(slot, field_name, value)], "eq-curve-typed");
    } else if response.drag_stopped() && !response.double_clicked() {
        // The release closes the gesture with the value the drag left.
        panel.edit(&[(slot, field_name, parameter.value)], "eq-curve-dial");
    } else if next != at || response.double_clicked() {
        let value = if response.double_clicked() { parameter.default } else { denormalized(next) };
        let value = if stepped { value.round() } else { value };
        if field == 1 {
            panel.widen_for(value);
        }
        if value != parameter.value || response.double_clicked() {
            panel.edit(&[(slot, field_name, value)], "eq-curve-dial");
        }
    }
    if !held {
        ui.ctx().data_mut(|d| d.remove::<f64>(state_id));
    }
}

/// Points along a dial's ring of `radius` around `center`, from dial position `from` to `to` (0 to
/// 1, as the dial's pointer turns: from 135° left of the top to 135° right of it).
fn dial_arc(center: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    let steps = ((to - from).abs() * 48.0).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|i| {
            let position = from + (to - from) * i as f32 / steps as f32;
            let angle = (-135.0 + 270.0 * position.clamp(0.0, 1.0)).to_radians();
            center + Vec2::new(angle.sin(), -angle.cos()) * radius
        })
        .collect()
}

/// How far `response`'s drag has gone, in points, with Shift's precision (`fine`) applied only to
/// what was moved while Shift was held: pressing or letting go of Shift in the middle of a drag
/// changes how the rest of it moves, and the value never jumps. Kept with the response while it is
/// held; a pass run again with the same input gives the same distance.
fn scaled_drag(ui: &egui::Ui, response: &Response, fine: f32) -> Vec2 {
    let id = response.id.with("scaled-drag");
    let total = response.total_drag_delta().unwrap_or_default();
    let factor = if ui.input(|i| i.modifiers.shift) { fine } else { 1.0 };
    if !response.is_pointer_button_down_on() && !response.dragged() {
        ui.ctx().data_mut(|d| d.remove::<[f32; 5]>(id));
        return total * factor;
    }
    let kept = ui.ctx().data(|d| d.get_temp::<[f32; 5]>(id));
    let (state, moved) = rescaled(kept, total, factor);
    ui.ctx().data_mut(|d| d.insert_temp(id, state));
    moved
}

/// [`scaled_drag`]'s sum: `kept` is the distance up to where the factor last changed, the drag's
/// total there and that factor (`[x, y, total x, total y, factor]`), `None` at the drag's start.
/// Gives what to keep and the distance: the kept part, plus what was moved since at `factor`.
fn rescaled(kept: Option<[f32; 5]>, total: Vec2, factor: f32) -> ([f32; 5], Vec2) {
    let [x, y, since_x, since_y, was] = kept.unwrap_or([0.0, 0.0, 0.0, 0.0, factor]);
    let (mut moved, mut since) = (Vec2::new(x, y), Vec2::new(since_x, since_y));
    if was != factor {
        moved += (total - since) * was;
        since = total;
    }
    ([moved.x, moved.y, since.x, since.y, factor], moved + (total - since) * factor)
}

/// The band's number in its placement's colour: filled while it is on, ringed while it is off.
fn band_number(painter: &egui::Painter, center: Pos2, radius: f32, slot: usize, band: Band, filled: bool) {
    let colors = super::device_canvas::colors();
    let color = band_color(slot);
    if band.on && filled {
        painter.circle_filled(center, radius, color);
    } else {
        painter.circle_filled(center, radius, colors.control_background);
        painter.circle_stroke(center, radius, Stroke::new(1.0, color));
    }
    let ink = if band.on && filled { colors.text_inverse } else { color };
    painter.text(
        center,
        Align2::CENTER_CENTER,
        (slot + 1).to_string(),
        theme::ui_font(if slot >= 9 { 8.0 } else { 9.5 }),
        ink,
    );
}

/// The band's number as a button: a click switches the band on or off, a right click lists the
/// bands in use to pick another.
#[allow(clippy::too_many_arguments)] // the panel, its painter, the place and the band
fn number_button(
    ui: &mut egui::Ui,
    panel: &mut Panel<'_>,
    painter: &egui::Painter,
    rect: Rect,
    id: egui::Id,
    slot: usize,
    band: Band,
    filled: bool,
) {
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_text("Click to switch the band on or off; right-click to pick another band");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Band {}", slot + 1)));
    band_number(painter, rect.center(), (rect.height() / 2.0 - 0.5).min(9.0), slot, band, filled);
    if response.clicked() {
        panel.edit(&[(slot, "On", if band.on { 0.0 } else { 1.0 })], "eq-curve-on");
    }
    band_menu(panel, &response);
}

/// The compact panel's selected band column (docs/spec/eq.md › The panel › The band column): the
/// band's number with previous and next, on/off and its shape, its placement, listen and delete,
/// its mode, then three dials — Frequency, Gain and Q, or its dynamics.
fn draw_column(ui: &mut egui::Ui, panel: &mut Panel<'_>, column: Rect) {
    let colors = super::device_canvas::colors();
    let painter = ui.painter_at(column);
    painter.rect_filled(column, 3.0, colors.control_background.gamma_multiply(0.42));
    let Some((slot, band)) = panel.selected() else {
        painter.text(
            column.center() - Vec2::new(0.0, 8.0),
            Align2::CENTER_CENTER,
            "No band",
            theme::ui_font(10.0),
            colors.text_secondary,
        );
        painter.text(
            column.center() + Vec2::new(0.0, 8.0),
            Align2::CENTER_CENTER,
            "selected",
            theme::ui_font(10.0),
            colors.text_secondary,
        );
        return;
    };
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(column.min + Vec2::new(x, y), Vec2::new(w, h));
    let ids = panel.address.ids;
    // Row 1: the number (the band menu), previous and next.
    number_button(ui, panel, &painter, at(2.0, 2.0, 22.0, 18.0), ids.with("eq-number"), slot, band, true);
    let power_ink = if band.on { band_color(slot) } else { colors.text_secondary };
    if small_button(
        ui,
        at(26.0, 2.0, 20.0, 18.0),
        ids.with("eq-power"),
        "Switch the band on or off",
        None,
        |p, r, _| icon(p, r, Icon::Power, power_ink),
    )
    .clicked()
    {
        panel.edit(&[(slot, "On", if band.on { 0.0 } else { 1.0 })], "eq-curve-on");
    }
    if small_button(ui, at(50.0, 2.0, 19.0, 18.0), ids.with("eq-prev"), "Previous band", None, |p, r, c| {
        icon(p, r, Icon::Previous, c)
    })
    .clicked()
        && once(ui, panel.address.ids.with("once-prev"))
    {
        panel.step_selection(false);
    }
    if small_button(ui, at(71.0, 2.0, 19.0, 18.0), ids.with("eq-next"), "Next band", None, |p, r, c| {
        icon(p, r, Icon::Next, c)
    })
    .clicked()
        && once(ui, panel.address.ids.with("once-next"))
    {
        panel.step_selection(true);
    }
    // Row 2: the shape menu.
    let shape = small_button(
        ui,
        at(2.0, 22.0, 88.0, 18.0),
        ids.with("eq-shape"),
        &format!("Band {} type", slot + 1),
        None,
        |p, r, _| {
            glyph(
                p,
                Rect::from_min_size(r.min + Vec2::new(4.0, 4.5), Vec2::new(14.0, 9.0)),
                band.kind,
                colors.text_value,
            );
            p.text(
                r.left_center() + Vec2::new(22.0, 0.0),
                Align2::LEFT_CENTER,
                shape_name(&band),
                theme::ui_font(9.5),
                colors.text_primary,
            );
        },
    );
    shape_menu(panel, &shape, slot, band);
    // Row 3: placement, listen (with its menu) and delete.
    let place = small_button(
        ui,
        at(2.0, 42.0, 38.0, 18.0),
        ids.with("eq-place"),
        &format!("Band {} placement", slot + 1),
        None,
        |p, r, _| {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                PLACE_NAMES[band.place],
                theme::ui_font(9.5),
                place_color(band.place, &colors),
            );
        },
    );
    place_menu(panel, &place, slot, band);
    listen_button(ui, panel, at(42.0, 42.0, 26.0, 18.0), ids.with("eq-listen"), band);
    let delete =
        small_button(ui, at(70.0, 42.0, 20.0, 18.0), ids.with("eq-delete"), "Delete the band", None, |p, r, _| {
            icon(p, r, Icon::Delete, crate::kit::element::error_ink())
        });
    if delete.clicked() {
        panel.delete(slot);
        return;
    }
    // Row 4: the mode's menu, and the switch between the main dials and the dynamics' dials.
    panel.state.column_rows = column_rows(column);
    mode_menu(ui, panel, at(2.0, 62.0, 64.0, 16.0), slot, band);
    dials_switch(ui, panel, at(68.0, 62.0, 22.0, 16.0), slot, band);
    // The dials: Frequency, Gain and Q, or the band's dynamics while they are open, as many as
    // the column has rows for, page by page.
    let rows = column_rows(column);
    let fields = if panel.state.dynamics && band.mode > 0 {
        let all = dynamics_fields(&band);
        let page = panel.state.dynamics_page.min(all.len().saturating_sub(1) / rows);
        all.into_iter().skip(page * rows).take(rows).collect()
    } else {
        vec![0, 1, 2]
    };
    for (row, field) in fields.into_iter().enumerate() {
        value_dial(ui, panel, at(2.0, 80.0 + row as f32 * 28.0, 88.0, 27.0), slot, field, DialLayout::Beside);
    }
}

/// How many dials the compact column has rows for under its buttons: three at its own height,
/// more in a taller panel.
fn column_rows(column: Rect) -> usize {
    (((column.height() - 80.0) / 28.0).floor() as usize).max(3)
}

/// The mode's menu button: the band's mode written out in its colour, and a menu of Static,
/// Dynamic and Spectral (a mode the type cannot take is dimmed) and, for a Dynamic or Spectral
/// band, its dynamics' switches under their own heading (Tilt and Soft for a Spectral band only).
/// Picking Dynamic or Spectral shows the band's dynamics. What a band heard alone plays is the
/// listen button's menu, not this one.
fn mode_menu(ui: &mut egui::Ui, panel: &mut Panel<'_>, rect: Rect, slot: usize, band: Band) {
    let colors = super::device_canvas::colors();
    let ink = if band.mode > 0 { band_color(slot) } else { colors.text_secondary };
    let response = small_button(
        ui,
        rect,
        panel.address.ids.with(("eq-mode", slot, rect.min.x as i32)),
        &format!("Band {} mode", slot + 1),
        None,
        |p, r, _| {
            p.text(
                r.center() - Vec2::new(4.0, 0.0),
                Align2::CENTER_CENTER,
                MODE_NAMES[band.mode],
                theme::ui_font(9.5),
                ink,
            );
            icon(
                p,
                Rect::from_center_size(Pos2::new(r.right() - 7.0, r.center().y), Vec2::splat(8.0)),
                Icon::Down,
                colors.text_secondary,
            );
        },
    );
    let mut picked = None;
    let mut keyed = None;
    let mut switched: Option<(&'static str, bool)> = None;
    egui::Popup::menu(&response).show(|ui| {
        ui.set_min_width(200.0);
        for (mode, name) in MODE_NAMES.iter().enumerate() {
            let allowed = effective_mode(mode as f64, band.kind) == mode;
            if crate::kit::menu::Entry::new(name).chosen(band.mode == mode).enabled(allowed).show(ui).clicked() {
                picked = Some(mode);
            }
        }
        // A Static band has no dynamics: no switches for them, rather than a list of dimmed ones.
        if band.mode == 0 {
            return;
        }
        crate::kit::menu::separator(ui);
        crate::kit::menu::heading(ui, "Dynamics");
        if crate::kit::menu::Entry::new("Detector hears the sidechain")
            .check(band.keyed)
            .show(ui)
            .on_hover_text(
                "The band's detector hears the device's sidechain key (set in the header) instead of the band",
            )
            .clicked()
        {
            keyed = Some(!band.keyed);
        }
        // The dynamics' own switches (docs/spec/eq.md › Dynamic and Spectral bands); Tilt and Soft
        // are a Spectral band's alone.
        let spectral = band.mode == 2;
        let switches: [(&'static str, &str, bool, bool, &str); 5] = [
            (
                "AutoThreshold",
                "Auto threshold",
                band.auto_threshold,
                true,
                "The threshold follows the band's own level",
            ),
            ("AutoTimes", "Auto attack and release", band.auto_times, true, "The attack and release follow the band"),
            ("Detector", "Free detector range", band.free, true, "The detector hears its own Low to High range"),
            ("Tilt", "Tilt", band.tilt, spectral, "The detector weighs the highs by 3 dB per octave"),
            ("Soft", "Soft", band.soft, spectral, "How far a frequency stands out decides its cut, at any level"),
        ];
        for (field, name, on, _, help) in switches.into_iter().filter(|s| s.3) {
            if crate::kit::menu::Entry::new(name).check(on).show(ui).on_hover_text(help).clicked() {
                switched = Some((field, !on));
            }
        }
    });
    if let Some((field, on)) = switched {
        panel.edit(&[(slot, field, if on { 1.0 } else { 0.0 })], "eq-curve-dynamics");
    }
    if let Some(mode) = picked {
        if mode != band.mode {
            panel.edit(&[(slot, "Mode", mode as f64)], "eq-curve-mode");
        }
        panel.state.dynamics = mode > 0;
    }
    if let Some(on) = keyed {
        panel.edit(&[(slot, "Trigger", if on { 1.0 } else { 0.0 })], "eq-curve-trigger");
    }
}

/// The switch between the band's main dials and its dynamics' dials, for a Dynamic or Spectral
/// band (dimmed for a Static one); lit while the dynamics show.
fn dials_switch(ui: &mut egui::Ui, panel: &mut Panel<'_>, rect: Rect, slot: usize, band: Band) {
    let colors = super::device_canvas::colors();
    let open = panel.state.dynamics && band.mode > 0;
    let lit = open.then_some(band_color(slot));
    let ink = if band.mode > 0 { colors.text_secondary } else { colors.text_secondary.gamma_multiply(0.35) };
    let wide = rect.width() > 40.0;
    let response = small_button(
        ui,
        rect,
        panel.address.ids.with(("eq-dials", slot, rect.min.x as i32)),
        &format!("Band {} dynamics", slot + 1),
        lit,
        |p, r, c| {
            let ink = if lit.is_some() { c } else { ink };
            if wide {
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    if band.keyed { "Dynamics · SC" } else { "Dynamics" },
                    theme::ui_font(9.5),
                    ink,
                );
            } else {
                icon(p, r, Icon::Sliders, ink);
            }
        },
    )
    .on_hover_text(if open { "Show the band's frequency, gain and Q" } else { "Show the band's dynamics" });
    if response.clicked() && band.mode > 0 && once(ui, panel.address.ids.with("once-dials")) {
        // The column steps through its pages of dynamics' dials, then back to the main dials; the
        // floating panel shows them all at once.
        let rows = if wide { usize::MAX } else { panel.state.column_rows.max(3) };
        let pages = dynamics_fields(&band).len().div_ceil(rows.max(1));
        if !open {
            panel.state.dynamics = true;
            panel.state.dynamics_page = 0;
        } else if panel.state.dynamics_page + 1 < pages {
            panel.state.dynamics_page += 1;
        } else {
            panel.state.dynamics = false;
            panel.state.dynamics_page = 0;
        }
    }
}

/// The listen button: the listen mode's switch, the same as the display's headphones. While it is
/// on, grabbing any band (its dot, or one of its dials) plays that band alone until it is let go.
fn listen_button(ui: &mut egui::Ui, panel: &mut Panel<'_>, rect: Rect, id: egui::Id, band: Band) {
    let colors = super::device_canvas::colors();
    let on = panel.state.audition;
    let lit = on.then_some(colors.accent);
    let label = "Listen: while it is on, grabbing a band plays that band alone";
    let kind = panel.state.listen_kind;
    // The switch, and at its right an arrow that opens what a band heard alone plays.
    let arrow_width = (rect.width() * 0.35).clamp(9.0, 14.0);
    let switch = Rect::from_min_max(rect.min, Pos2::new(rect.right() - arrow_width, rect.bottom()));
    let arrow = Rect::from_min_max(Pos2::new(switch.right(), rect.top()), rect.max);
    if small_button(ui, switch, id, label, lit, |p, r, c| {
        icon(p, r, Icon::Phones, c);
        listen_mark(p, r, kind, c);
    })
    .clicked()
        && once(ui, panel.address.ids.with("once-listen"))
    {
        panel.state.audition = !on;
    }
    let menu = small_button(ui, arrow, id.with("kind"), "Listen to", None, |p, r, _| {
        icon(p, Rect::from_center_size(r.center(), Vec2::splat(8.0)), Icon::Down, colors.text_secondary);
    });
    // What a band heard alone plays: panel state, for every band of the panel; the detector and
    // what the band removes are a Dynamic or Spectral band's.
    let can = band.mode > 0;
    let mut picked = None;
    egui::Popup::menu(&menu).show(|ui| {
        ui.set_min_width(180.0);
        crate::kit::menu::heading(ui, "Listen to");
        for (index, name) in LISTEN_NAMES.iter().enumerate() {
            if crate::kit::menu::Entry::new(name).chosen(kind == index).enabled(can || index == 0).show(ui).clicked() {
                picked = Some(index);
            }
        }
    });
    if let Some(index) = picked {
        panel.state.listen_kind = index;
    }
}

/// What a band heard alone can play, in the listen button's menu.
const LISTEN_NAMES: [&str; 3] = ["The band's range", "What its detector hears", "What it removes (Delta)"];

/// A listen button's mark at its bottom right while a band heard alone plays its detector ("D")
/// or what it removes ("Δ").
fn listen_mark(painter: &egui::Painter, rect: Rect, kind: usize, ink: Color32) {
    if let Some(mark) = LISTEN_MARKS.get(kind).filter(|m| !m.is_empty()) {
        painter.text(rect.right_bottom() + Vec2::new(-1.5, 0.5), Align2::RIGHT_BOTTOM, *mark, theme::ui_font(7.5), ink);
    }
}

/// The strip's floating band panel in the lane under the curve: in the middle of the display, or
/// under its band when the settings say it follows the band.
fn draw_floating_panel(ui: &mut egui::Ui, panel: &mut Panel<'_>, display: Rect) {
    let Some((slot, band)) = panel.selected() else { return };
    let colors = super::device_canvas::colors();
    let color = band_color(slot);
    let dynamics = panel.state.dynamics && band.mode > 0;
    let size = if dynamics { FLOATING + Vec2::new(floating_dynamics(&band), 0.0) } else { FLOATING };
    let wanted = if panel.state.follow {
        frequency_x(band.frequency, display) - size.x / 2.0
    } else {
        display.center().x - size.x / 2.0
    };
    let x = wanted.clamp(display.left() + 10.0, (display.right() - size.x - 10.0).max(display.left() + 10.0));
    let rect = Rect::from_min_size(Pos2::new(x.round(), (display.bottom() - size.y - 10.0).round()), size);
    let painter = ui.painter_at(rect.expand(8.0));
    // The theme's shadow under floating panels and menus (none when the sheet gives none).
    painter.add(ui.visuals().popup_shadow.as_shape(rect, 8.0));
    painter.rect_filled(rect, 8.0, colors.panel_background);
    painter.rect_stroke(rect, 8.0, Stroke::new(1.0, color.gamma_multiply(0.55)), egui::StrokeKind::Inside);
    // The panel takes the pointer, so a click on it does not reach the display under it.
    ui.interact(rect, panel.address.ids.with("eq-floating"), Sense::click());
    let at = |dx: f32, dy: f32, w: f32, h: f32| Rect::from_min_size(rect.min + Vec2::new(dx, dy), Vec2::new(w, h));
    let ids = panel.address.ids;
    // The band: its number (on/off), listen; its shape; its placement.
    number_button(ui, panel, &painter, at(8.0, 8.0, 28.0, 20.0), ids.with("eq-f-number"), slot, band, true);
    listen_button(ui, panel, at(40.0, 8.0, 60.0, 20.0), ids.with("eq-f-listen"), band);
    let shape = small_button(
        ui,
        at(8.0, 33.0, 92.0, 20.0),
        ids.with("eq-f-shape"),
        &format!("Band {} type", slot + 1),
        None,
        |p, r, _| {
            glyph(
                p,
                Rect::from_min_size(r.min + Vec2::new(5.0, 5.5), Vec2::new(15.0, 9.0)),
                band.kind,
                colors.text_value,
            );
            p.text(
                r.left_center() + Vec2::new(25.0, 0.0),
                Align2::LEFT_CENTER,
                shape_name(&band),
                theme::ui_font(10.0),
                colors.text_primary,
            );
        },
    );
    shape_menu(panel, &shape, slot, band);
    let place = small_button(
        ui,
        at(8.0, 57.0, 92.0, 20.0),
        ids.with("eq-f-place"),
        &format!("Band {} placement", slot + 1),
        None,
        |p, r, _| {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                format!("● {}", PLACE_NAMES[band.place]),
                theme::ui_font(10.0),
                color,
            );
        },
    );
    place_menu(panel, &place, slot, band);
    // Frequency, Gain and Q.
    for (field, (dx, w)) in [(108.0, 66.0), (176.0, 72.0), (250.0, 62.0)].into_iter().enumerate() {
        value_dial(ui, panel, at(dx, 4.0, w, FLOATING.y - 8.0), slot, field, DialLayout::Above);
    }
    // The mode's menu and the dynamics' switch, then delete, previous and next.
    mode_menu(ui, panel, at(318.0, 8.0, 74.0, 21.0), slot, band);
    dials_switch(ui, panel, at(318.0, 32.0, 74.0, 21.0), slot, band);
    let right = FLOATING.x - 30.0;
    if small_button(ui, at(right, 8.0, 22.0, 21.0), ids.with("eq-f-delete"), "Delete the band", None, |p, r, _| {
        icon(p, r, Icon::Delete, crate::kit::element::error_ink())
    })
    .clicked()
    {
        panel.delete(slot);
        return;
    }
    if small_button(ui, at(right, 32.0, 22.0, 21.0), ids.with("eq-f-prev"), "Previous band", None, |p, r, c| {
        icon(p, r, Icon::Previous, c)
    })
    .clicked()
        && once(ui, panel.address.ids.with("once-prev"))
    {
        panel.step_selection(false);
    }
    if small_button(ui, at(right, 56.0, 22.0, 21.0), ids.with("eq-f-next"), "Next band", None, |p, r, c| {
        icon(p, r, Icon::Next, c)
    })
    .clicked()
        && once(ui, panel.address.ids.with("once-next"))
    {
        panel.step_selection(true);
    }
    // The dynamics, in a section of their own while they are open.
    if dynamics {
        painter.line_segment(
            [rect.min + Vec2::new(FLOATING.x + 2.0, 8.0), rect.min + Vec2::new(FLOATING.x + 2.0, FLOATING.y - 8.0)],
            Stroke::new(1.0, colors.border),
        );
        for (i, field) in dynamics_fields(&band).into_iter().enumerate() {
            let cell = at(FLOATING.x + 8.0 + i as f32 * 50.0, 4.0, 48.0, FLOATING.y - 8.0);
            value_dial(ui, panel, cell, slot, field, DialLayout::Above);
        }
    }
}

/// The piano keys along the bottom of the display, `height` tall.
fn draw_piano(painter: &egui::Painter, display: Rect, height: f32, pointer: Option<Pos2>) {
    let top = display.bottom() - height;
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(display.left(), top), display.max),
        0.0,
        crate::kit::element::PIANO_KEY.look().background().gamma_multiply(0.88),
    );
    for note in 12..=127 {
        let class = note % 12;
        let frequency = 440.0 * 2f64.powf((note as f64 - 69.0) / 12.0);
        let left = frequency_x(frequency / 2f64.powf(1.0 / 24.0), display);
        let right = frequency_x(frequency * 2f64.powf(1.0 / 24.0), display);
        if right < display.left() || left > display.right() {
            continue;
        }
        if [1, 3, 6, 8, 10].contains(&class) {
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(left, top), Vec2::new(right - left, height * 0.62)),
                0.0,
                crate::kit::element::PIANO_KEY_BLACK.look().background(),
            );
        } else if class == 0 || class == 5 {
            painter.line_segment(
                [Pos2::new(left, top), Pos2::new(left, display.bottom())],
                Stroke::new(0.6, crate::kit::element::PIANO_KEY_LINE.look().color()),
            );
        }
    }
    // The key under the pointer, anywhere over the display, lit in the accent with its name over
    // the keys, so a dot can be brought onto a note by eye.
    let Some(pointer) = pointer.filter(|p| display.x_range().contains(p.x) && display.y_range().contains(p.y)) else {
        return;
    };
    let note = nearest_note(x_frequency(pointer.x, display));
    let (left, right) =
        (frequency_x(note / 2f64.powf(1.0 / 24.0), display), frequency_x(note * 2f64.powf(1.0 / 24.0), display));
    let accent = crate::kit::element::accent_ink();
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(left, top), Pos2::new(right.max(left + 1.0), display.bottom())),
        0.0,
        accent.gamma_multiply(0.7),
    );
    let name = note_text(note);
    let name = name.split_whitespace().next().unwrap_or_default().to_string();
    painter.text(
        Pos2::new((left + right) / 2.0, top - 2.0),
        Align2::CENTER_BOTTOM,
        name,
        theme::mono_font(8.5),
        accent,
    );
}

/// The display: its grids, the analyser's spectrum, the curves, the dots and the switches on it.
/// `lane` is the room under the curve left for the strip's floating panel; `big` is the strip.
fn draw_display(ui: &mut egui::Ui, panel: &mut Panel<'_>, display: Rect, lane: f32, big: bool, spectra: &Spectra) {
    let colors = super::device_canvas::colors();
    let shown_bands = live_bands(panel.parameters);
    let painter = ui.painter_at(display);
    let range = panel.state.db_range;
    let piano = if panel.state.piano { if big { 16.0 } else { 10.0 } } else { 0.0 };
    // The curve's own area: inside the display, above the piano and the floating panel's lane.
    let plot = Rect::from_min_max(
        display.min + Vec2::new(0.0, if big { 20.0 } else { 4.0 }),
        Pos2::new(
            display.right(),
            (display.bottom() - piano - if big { 18.0 } else { 12.0 } - lane).max(display.top() + 40.0),
        ),
    );
    // In draw mode the pointer is the piano roll's pencil, drawn over the display (below).
    // It senses drags too, so a box or a stroke drawn on it is the display's: under it the device's
    // panel would take the drag and carry the device away.
    let background = ui
        .interact(display, panel.address.ids.with("eq-display"), Sense::click_and_drag())
        .on_hover_cursor(if panel.state.draw { egui::CursorIcon::None } else { egui::CursorIcon::Crosshair });
    background.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "EQ response display"));
    // A press on the background itself (not on a dot or a button over it) starts a box or a drawn
    // stroke; both follow the pointer's own state, so the background stays a click target and
    // its double-click makes a band.
    let pressed_here = background.hovered() && ui.input(|i| i.pointer.primary_pressed());
    painter.rect_filled(display, 3.0, colors.window_background);
    // The frequency grid: a line at every decade and a fainter one between.
    for decade in 1..=4 {
        for step in 1..10 {
            let frequency = 10f64.powi(decade) * f64::from(step);
            if !(FREQUENCY.0..=FREQUENCY.1).contains(&frequency) {
                continue;
            }
            let x = frequency_x(frequency, display).round() + 0.5;
            let color = if step == 1 { colors.border } else { colors.border.gamma_multiply(0.45) };
            painter
                .line_segment([Pos2::new(x, display.top()), Pos2::new(x, display.bottom())], Stroke::new(1.0, color));
        }
    }
    let db_lines = db_lines(range);
    let db_lines = db_lines.as_slice();
    for &db in db_lines {
        let y = db_y(db, plot, range).round() + 0.5;
        let color = if db == 0.0 { colors.text_secondary } else { colors.border };
        painter.line_segment(
            [Pos2::new(display.left(), y), Pos2::new(display.right(), y)],
            Stroke::new(if db == 0.0 { 0.85 } else { 1.0 }, color),
        );
    }
    if lane > 0.0 {
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(display.left(), plot.bottom() + 1.0), display.max),
            0.0,
            colors.panel_background.gamma_multiply(0.28),
        );
    }
    // The analyser behind the response curves, on its own vertical scale: the input's area a
    // lighter shade behind the output's filled gray, then where the output and the external
    // spectrum are both strong, then the external spectrum's outline.
    if panel.state.analyser {
        let settings = panel.state.spectrum;
        // A smooth line through the bands' centers, not straight pieces between them.
        // A smooth line through the bands' centers, at most a point to a pixel: the highest one in
        // each column, so the peaks stay.
        let line = |bands: &[f32; ANALYSER_BANDS]| {
            let smoothed = smooth(&analyser_points(bands, display, settings), ANALYSER_STEPS);
            per_pixel(&smoothed).into_iter().filter_map(|i| smoothed.get(i).copied()).collect::<Vec<Pos2>>()
        };
        let smoothed =
            |bands: &[f32; ANALYSER_BANDS]| smooth(&analyser_points(bands, display, settings), ANALYSER_STEPS);
        let gray = analyser_gray(&colors);
        if let Some(input) = &spectra.input {
            let boundary = line(input);
            fill_under(&painter, &boundary, display.bottom(), |_| colors.accent.gamma_multiply(ANALYSER_INPUT));
            painter.add(egui::Shape::line(boundary, Stroke::new(1.0, colors.accent.gamma_multiply(0.85))));
        }
        let output = spectra.output.as_ref().map(line);
        if let Some(boundary) = &output {
            fill_under(&painter, boundary, display.bottom(), |_| gray);
            painter.add(egui::Shape::line(boundary.clone(), Stroke::new(1.0, gray)));
        }
        if let Some(external) = &spectra.external {
            let outline = line(external);
            if let Some(output_bands) = &spectra.output {
                let (own, outline) = (smoothed(output_bands), smoothed(external));
                let strong = overlap(
                    &shown_levels(output_bands, settings.tilt),
                    &shown_levels(external, settings.tilt),
                    -settings.range,
                );
                // Under the lower of the two lines, where both are strong, colored by how hard.
                let lower: Vec<Pos2> = own.iter().zip(&outline).map(|(a, b)| Pos2::new(a.x, a.y.max(b.y))).collect();
                let kept = per_pixel(&lower);
                let points: Vec<Pos2> = kept.iter().filter_map(|&i| lower.get(i).copied()).collect();
                fill_under(&painter, &points, display.bottom(), |point| {
                    let band = kept.get(point).copied().unwrap_or(0) / ANALYSER_STEPS;
                    let heat = strong.get(band).copied().unwrap_or(0.0);
                    if heat > 0.0 { overlap_color(heat) } else { Color32::TRANSPARENT }
                });
            }
            painter.add(egui::Shape::line(outline, Stroke::new(1.25, colors.text_primary)));
        }
    }
    // The labels, over the analyser so they stay readable.
    for &db in db_lines {
        if db.abs() > range - 1.0 && !big {
            continue;
        }
        let text = if db > 0.0 { format!("+{db}") } else { format!("{db}") };
        let ink = if db == 0.0 { colors.text_primary } else { colors.text_secondary };
        if big {
            painter.text(
                Pos2::new(display.right() - 6.0, db_y(db, plot, range)),
                Align2::RIGHT_CENTER,
                text,
                theme::ui_font(10.0),
                ink,
            );
        } else {
            painter.text(
                Pos2::new(display.left() + 4.0, db_y(db, plot, range)),
                Align2::LEFT_CENTER,
                text,
                theme::ui_font(8.5),
                ink,
            );
        }
    }
    let labels: &[f64] = if big {
        &[20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 20000.0]
    } else {
        &[50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0]
    };
    for &frequency in labels {
        let text = if frequency >= 1000.0 { format!("{}k", frequency / 1000.0) } else { format!("{frequency}") };
        painter.text(
            Pos2::new(frequency_x(frequency, display), display.bottom() - piano - if big { 7.0 } else { 5.0 }),
            Align2::CENTER_CENTER,
            text,
            theme::ui_font(if big { 10.0 } else { 8.5 }),
            colors.text_secondary,
        );
    }
    if piano > 0.0 {
        draw_piano(&painter, display, piano, ui.input(|i| i.pointer.hover_pos()));
    }

    // While a band is heard alone, the range it works on is shaded.
    if let Some((heard_slot, band)) = panel.state.listening.and_then(|slot| shown_bands.get(slot).map(|b| (slot, *b))) {
        let (low, high) = match band.kind {
            LOW_CUT => (FREQUENCY.0, band.frequency),
            HIGH_CUT => (band.frequency, FREQUENCY.1),
            _ => {
                let q = if matches!(band.kind, 2 | 3) { band.q } else { suhina_device_eq::DEFAULT_Q };
                let octaves = 2.0 * (1.0 / (2.0 * q)).asinh() / std::f64::consts::LN_2;
                (band.frequency / 2f64.powf(octaves / 2.0), band.frequency * 2f64.powf(octaves / 2.0))
            }
        };
        let shade = Rect::from_x_y_ranges(frequency_x(low, display)..=frequency_x(high, display), display.y_range());
        painter.rect_filled(shade, 0.0, band_color(heard_slot).gamma_multiply(0.14));
        // The level it is heard at, at the top of its range (a vertical drag on a listen button
        // sets it).
        painter.text(
            Pos2::new(shade.center().x.clamp(display.left() + 24.0, display.right() - 24.0), display.top() + 8.0),
            Align2::CENTER_CENTER,
            format!("{:+.1} dB", panel.state.listen_level),
            theme::mono_font(8.5),
            band_color(heard_slot),
        );
    }
    // The curves, from each heard band's response computed once this frame and summed, drawn
    // only inside the curve's area: a curve past the display's range leaves it, it is not
    // flattened onto its edge.
    let curves = painter.with_clip_rect(plot.expand2(Vec2::new(0.0, 1.0)).intersect(display));
    // While a band is heard alone the curves dim, as the other bands' dots do, so the band heard
    // and its shaded range stand out.
    let listening = panel.state.listening.is_some();
    let listening_dim = |color: Color32| if listening { color.gamma_multiply(LISTENING_DIM) } else { color };
    let frequencies = grid();
    let cache = panel.address.ids.with("eq-responses");
    let responses: Vec<Option<Vec<f64>>> = cached_responses(ui, cache, &shown_bands, &frequencies);
    let scale = parameter_value(panel.parameters, "scale", true);
    let adaptive = parameter_value(panel.parameters, "adaptiveQ", true) >= 0.5;
    let to_points = |db: &[f64]| line_points(db, &frequencies, plot, range);
    // The selected band's own response, filled faintly from 0 dB.
    if let Some((slot, _)) = panel.selected().filter(|(_, band)| band.on)
        && let Some(Some(own)) = responses.get(slot)
    {
        let zero = vec![0.0; own.len()];
        fill_between(&curves, &to_points(own), &to_points(&zero), band_color(slot).gamma_multiply(0.13));
    }
    // A Dynamic or Spectral band's reach: the curve its side would have with the whole range
    // applied, faint, the area between filled, so the band's dynamics show before anything plays.
    for (slot, band) in shown_bands.iter().enumerate() {
        if !band.heard() || band.mode == 0 || band.range.abs() < 0.05 {
            continue;
        }
        let side = |b: &Band| b.place == 0 || b.place == band.place;
        let here = summed(&responses, &shown_bands, side);
        let reach = reached(band, &frequencies, scale, adaptive);
        let own = responses.get(slot).cloned().flatten().unwrap_or_else(|| vec![0.0; frequencies.len()]);
        let there: Vec<f64> = here.iter().zip(&own).zip(&reach).map(|((h, o), r)| h - o + r).collect();
        let tint = band_color(slot);
        let (a, b) = (to_points(&here), to_points(&there));
        fill_between(&curves, &a, &b, tint.gamma_multiply(0.07));
        curves.add(egui::Shape::line(b, Stroke::new(1.0, tint.gamma_multiply(0.4))));
    }
    // The bands as they are now: while a Dynamic or Spectral band moves, its live gain change in
    // place of its set response (docs/spec/eq.md › Dynamic and Spectral bands). The Spectral bands'
    // cuts come from the device's live response, every part of every one, added by placement to
    // the curves; a grouped EQ's, which is not watched, from the readouts: the first heard Spectral
    // band every part's, another its deepest part's. The curves below draw these, so the EQ shows
    // one curve that moves, not a set curve and a live one over it.
    let mut now = responses.clone();
    if let Some(live) = panel.live {
        let first_spectral = shown_bands.iter().position(|b| b.heard() && b.mode == 2);
        for (slot, band) in shown_bands.iter().enumerate() {
            // With the device's live response, every Spectral band's cut is added by placement below.
            if band.mode == 2 && panel.live_response.is_some() {
                continue;
            }
            if band.heard()
                && band.mode > 0
                && let (Some(value), Some(cell)) = (live.get(slot), now.get_mut(slot))
            {
                let points = (Some(slot) == first_spectral).then_some(panel.live_parts).flatten();
                *cell = Some(live_db(band, *value, points.as_ref().map(|p| &p[..]), &frequencies, scale, adaptive));
            }
        }
    }
    let live_places = panel.live_response.as_deref().map(|response| live_by_place(response, &frequencies));
    // A thin curve for each placement in use, what that side hears (the stereo bands and its own),
    // in the placement's colour, under the main curve.
    let selected_place = panel.selected().map(|(_, band)| band.place);
    for place in 1..PLACE_NAMES.len() {
        if !shown_bands.iter().any(|band| band.heard() && band.place == place) {
            continue;
        }
        let mut curve = summed(&now, &shown_bands, |band| band.place == 0 || band.place == place);
        add_live(&mut curve, live_places.as_ref(), &[0, place]);
        let points = to_points(&curve);
        let active = selected_place == Some(place);
        let color = place_color(place, &colors).gamma_multiply(if active { 0.8 } else { 0.45 });
        curves.add(egui::Shape::line(points, Stroke::new(if active { 1.2 } else { 1.0 }, listening_dim(color))));
    }
    // The main curve: the stereo bands, in one colour.
    let mut main = summed(&now, &shown_bands, |band| band.place == 0);
    add_live(&mut main, live_places.as_ref(), &[0]);
    curves.add(egui::Shape::line(
        to_points(&main),
        Stroke::new(if big { 1.9 } else { 1.55 }, listening_dim(colors.accent)),
    ));

    // A double click on the background makes a band there; a click clears the selection; the
    // pointer over it previews the band a double click would make.
    let hovering_dot = draw_dots(ui, panel, display, plot, big, &shown_bands);
    if let Some(pointer) = background.hover_pos().filter(|_| !hovering_dot) {
        if !panel.state.draw {
            let faint = colors.text_secondary.gamma_multiply(0.5);
            painter.circle_stroke(pointer, 4.5, Stroke::new(1.0, faint));
            // The band a double-click would make, its curve faint (dashed while bands are selected,
            // as a click then clears them rather than making one); nothing with every slot in use.
            if panel.bands.iter().any(|band| !band.in_use) {
                let (kind, frequency, gain) =
                    new_band_at(pointer, display, plot, range, gain_divisor(panel.parameters));
                let slope = if is_cut(kind) { STEEP_SLOPE } else { DEFAULT_SLOPE };
                let (sections, count) = band_sections(
                    kind,
                    slope,
                    DRAWN_RATE,
                    frequency,
                    gain,
                    suhina_device_eq::DEFAULT_Q,
                    scale,
                    adaptive,
                );
                let preview = to_points(&sections_db(&sections[..count.min(sections.len())], &frequencies));
                let stroke = Stroke::new(1.0, faint);
                if panel.state.selected.is_some() {
                    curves.extend(egui::Shape::dashed_line(&preview, stroke, 4.0, 3.0));
                } else {
                    curves.add(egui::Shape::line(preview, stroke));
                }
            }
        }
        if big {
            let hud = Rect::from_min_size(Pos2::new(display.left() + 8.0, plot.bottom() - 46.0), Vec2::new(78.0, 38.0));
            painter.rect_filled(hud, 4.0, colors.panel_background.gamma_multiply(0.92));
            painter.rect_stroke(
                hud,
                4.0,
                Stroke::new(1.0, colors.accent.gamma_multiply(0.55)),
                egui::StrokeKind::Inside,
            );
            let frequency = x_frequency(pointer.x, display);
            for (row, (text, ink)) in [
                (frequency_text(frequency), colors.accent),
                (note_text(frequency), colors.text_secondary),
                (gain_text(y_db(pointer.y, plot, range)), colors.text_primary),
            ]
            .into_iter()
            .enumerate()
            {
                painter.text(
                    Pos2::new(hud.center().x, hud.top() + 8.5 + row as f32 * 10.5),
                    Align2::CENTER_CENTER,
                    text,
                    theme::mono_font(8.5),
                    ink,
                );
            }
        }
    }
    // A right click on the background: copy every band in use, or paste the copied bands.
    let mut asked = None;
    background.context_menu(|ui| {
        let copied = ui.ctx().data(|d| d.get_temp::<Arc<Vec<Vec<(String, f64)>>>>(egui::Id::unique(BAND_CLIPBOARD)));
        let free = panel.bands.iter().filter(|b| !b.in_use).count();
        let pasting = copied.as_ref().map_or(0, |c| c.len());
        let label = if pasting == 1 { "Paste band".to_string() } else { format!("Paste {pasting} bands") };
        if crate::kit::menu::command(ui, icons::PASTE, &label, None, pasting > 0 && free > 0).clicked() {
            asked = Some(true);
            ui.close();
        }
        if crate::kit::menu::command(ui, icons::COPY, "Copy all bands", None, panel.bands.iter().any(|b| b.in_use))
            .clicked()
        {
            asked = Some(false);
            ui.close();
        }
    });
    match asked {
        Some(true) => paste_bands(ui.ctx(), panel),
        Some(false) => copy_bands(ui.ctx(), panel, &panel.used()),
        None => {}
    }
    if double_click(ui, &background)
        && let Some(pointer) = background.interact_pointer_pos()
    {
        // With Alt the new band is Dynamic, with Alt and Shift Spectral, where its shape can be.
        let modifiers = ui.input(|i| i.modifiers);
        let mode = match (modifiers.alt, modifiers.shift) {
            (true, true) => 2,
            (true, false) => 1,
            _ => 0,
        };
        add_band(panel, pointer, display, plot, mode);
    } else if background.clicked() {
        panel.deselect();
    }
    // In draw mode a drag on the background draws a curve, and its release makes bands that
    // follow it (docs/spec/eq.md › The panel › Draw mode). Outside it, a drag that begins with Alt
    // held draws one stroke the same way.
    let single_id = panel.address.ids.with("eq-single-stroke");
    if pressed_here && !panel.state.draw && clicked_with(ui, |m| m.alt) {
        ui.ctx().data_mut(|d| d.insert_temp(single_id, true));
    }
    let single = ui.ctx().data(|d| d.get_temp::<bool>(single_id)).unwrap_or(false);
    if panel.state.draw || single {
        draw_stroke(ui, panel, pressed_here, &painter, display, plot);
        if single && ui.ctx().data(|d| d.get_temp::<Vec<Pos2>>(panel.address.ids.with("eq-stroke"))).is_none() {
            ui.ctx().data_mut(|d| d.remove::<bool>(single_id));
        }
        let drawing = ui.ctx().data(|d| d.get_temp::<Vec<Pos2>>(panel.address.ids.with("eq-stroke"))).is_some();
        if let Some(pointer) =
            ui.input(|i| i.pointer.latest_pos()).filter(|_| (background.hovered() && !hovering_dot) || drawing)
        {
            super::piano_roll::draw_pencil_pointer(&painter, pointer, if big { 18.0 } else { 15.0 });
            panel.pencil = true;
        }
    }
    // Otherwise a drag on the background draws a box; the bands whose dots it holds become the
    // selection (with Ctrl or Shift, they join it).
    let box_id = panel.address.ids.with("eq-box");
    if pressed_here
        && !panel.state.draw
        && !single
        && let Some(from) = ui.input(|i| i.pointer.press_origin())
    {
        ui.ctx().data_mut(|d| d.insert_temp(box_id, from));
    }
    if let Some(from) = ui.ctx().data(|d| d.get_temp::<Pos2>(box_id)) {
        let to = ui.input(|i| i.pointer.interact_pos()).unwrap_or(from);
        let area = Rect::from_two_pos(from, to);
        painter.rect_filled(area, 0.0, colors.accent.gamma_multiply(0.08));
        painter.rect_stroke(area, 0.0, Stroke::new(1.0, colors.accent.gamma_multiply(0.6)), egui::StrokeKind::Inside);
        // A press and release in place is a click, not a box: the selection is the click's.
        if !ui.input(|i| i.pointer.primary_down()) && area.width() + area.height() > 4.0 {
            ui.ctx().data_mut(|d| d.remove::<Pos2>(box_id));
            let adding = adds_to_selection(ui);
            let mut group = if adding { panel.state.group } else { 0 };
            let live_scale = parameter_value(panel.parameters, "scale", true);
            let mut first = None;
            for (slot, band) in shown_bands.iter().enumerate().filter(|(_, b)| b.in_use) {
                if area.contains(dot_position(band, live_scale, display, plot, panel.state.db_range)) {
                    group |= 1 << slot;
                    first = first.or(Some(slot));
                }
            }
            panel.state.group = group;
            if !adding || panel.state.selected.is_none() {
                panel.state.selected = first;
            }
        } else if !ui.input(|i| i.pointer.primary_down()) {
            ui.ctx().data_mut(|d| d.remove::<Pos2>(box_id));
        }
    }

    // The switches on the display: the piano keys and the analyser at the top left, the dB range
    // at the top right.
    let ids = panel.address.ids;
    let (x, y) = if big {
        (display.left() + 6.0, display.top() + 4.0)
    } else {
        (display.left() + 4.0, display.bottom() - piano - 32.0)
    };
    let piano_on = panel.state.piano;
    if small_button(
        ui,
        Rect::from_min_size(Pos2::new(x, y), Vec2::new(18.0, 16.0)),
        ids.with("eq-piano"),
        "Show the frequency axis as piano keys",
        piano_on.then_some(colors.accent),
        |p, r, c| icon(p, r, Icon::Piano, c),
    )
    .clicked()
        && once(ui, panel.address.ids.with("once-piano"))
    {
        panel.state.piano = !piano_on;
    }
    let analyser_on = panel.state.analyser;
    let analyser = small_button(
        ui,
        Rect::from_min_size(Pos2::new(x + 20.0, y), Vec2::new(18.0, 16.0)),
        ids.with("eq-analyser"),
        "Show the spectrum; right-click for its settings",
        analyser_on.then_some(colors.accent),
        |p, r, c| icon(p, r, Icon::Analyser, c),
    );
    if analyser.clicked() && once(ui, panel.address.ids.with("once-analyser")) {
        panel.state.analyser = !analyser_on;
    }
    // The arrow beside the analyser's switch, or a right click on the switch, opens its settings:
    // in the strip a column at the display's right, in the compact panel a popup over the display.
    let open = panel.state.spectrum_column && big;
    let arrow = small_button(
        ui,
        Rect::from_min_size(Pos2::new(x + 38.0, y), Vec2::new(10.0, 16.0)),
        ids.with("eq-analyser-settings"),
        "Analyser settings",
        open.then_some(colors.accent),
        |p, r, c| {
            icon(
                p,
                Rect::from_center_size(r.center(), Vec2::splat(8.0)),
                Icon::Down,
                if open { c } else { colors.text_secondary },
            )
        },
    );
    if big {
        let asked = analyser.secondary_clicked() || arrow.clicked();
        if asked && once(ui, panel.address.ids.with("once-spectrum-column")) {
            panel.state.spectrum_column = !panel.state.spectrum_column;
        }
    } else {
        // While the External row's list is open over it, a click in the list is not one outside
        // the settings: they stay open.
        let list_open = ui.ctx().data(|d| d.get_temp::<bool>(external_list_id(panel))).unwrap_or(false);
        let behavior = if list_open {
            egui::PopupCloseBehavior::IgnoreClicks
        } else {
            egui::PopupCloseBehavior::CloseOnClickOutside
        };
        let settings = |ui: &mut egui::Ui| {
            let size = Vec2::new(SPECTRUM_SETTINGS_WIDTH, spectrum_settings_height());
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            draw_spectrum_settings(ui, panel, area, SPECTRUM_ROWS);
        };
        let popup = egui::Popup::menu(&arrow).close_behavior(behavior);
        if popup.show(settings).is_none() {
            egui::Popup::context_menu(&analyser).close_behavior(behavior).show(|ui| {
                let size = Vec2::new(SPECTRUM_SETTINGS_WIDTH, spectrum_settings_height());
                let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                draw_spectrum_settings(ui, panel, area, SPECTRUM_ROWS);
            });
        }
    }
    let draw_on = panel.state.draw;
    if small_button(
        ui,
        Rect::from_min_size(Pos2::new(x + 50.0, y), Vec2::new(18.0, 16.0)),
        ids.with("eq-draw"),
        "Draw a curve: a drag on the display makes bands that follow it",
        draw_on.then_some(colors.accent),
        |p, r, c| icon(p, r, Icon::Pencil, c),
    )
    .clicked()
        && once(ui, panel.address.ids.with("once-draw"))
    {
        panel.state.draw = !draw_on;
    }
    let audition_on = panel.state.audition;
    if small_button(
        ui,
        Rect::from_min_size(Pos2::new(x + 70.0, y), Vec2::new(18.0, 16.0)),
        ids.with("eq-audition"),
        "Audition: while it is on, holding a band's dot plays that band alone",
        audition_on.then_some(colors.accent),
        |p, r, c| {
            icon(p, r, Icon::Phones, c);
            listen_mark(p, r, panel.state.listen_kind, c);
        },
    )
    .clicked()
        && once(ui, panel.address.ids.with("once-audition"))
    {
        panel.state.audition = !audition_on;
    }
    let settings_on = panel.state.settings;
    if small_button(
        ui,
        Rect::from_min_size(Pos2::new(x + 90.0, y), Vec2::new(18.0, 16.0)),
        ids.with("eq-settings"),
        "Settings",
        settings_on.then_some(colors.accent),
        |p, r, c| icon(p, r, Icon::Gear, c),
    )
    .clicked()
        && once(ui, panel.address.ids.with("once-settings"))
    {
        panel.state.settings = !settings_on;
    }
    let range_rect = Rect::from_min_size(
        Pos2::new(display.right() - if big { 62.0 } else { 38.0 }, display.top() + 4.0),
        Vec2::new(if big { 38.0 } else { 34.0 }, 15.0),
    );
    let range_button = small_button(
        ui,
        range_rect,
        ids.with("eq-range"),
        "The display's range: click for the next, right-click to choose or type one",
        None,
        |p, r, _| {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                format!("±{range}"),
                theme::mono_font(8.5),
                crate::kit::element::warning_ink(),
            );
        },
    );
    if range_button.clicked() && once(ui, panel.address.ids.with("once-range")) {
        // A typed range steps to the next of the list above it.
        let next = DB_RANGES.iter().copied().find(|r| *r > range).unwrap_or(DB_RANGES[0]);
        panel.state.db_range = next;
    }
    // A right click lists the ranges and takes a typed one.
    egui::Popup::context_menu(&range_button).show(|ui| {
        ui.set_min_width(90.0);
        for choice in DB_RANGES {
            if crate::kit::menu::item(ui, &format!("±{choice} dB"), range == choice).clicked() {
                panel.state.db_range = choice;
                ui.close();
            }
        }
        crate::kit::menu::separator(ui);
        let mut typed = panel.state.db_range;
        let field = crate::kit::widgets::number_input(
            ui,
            None,
            egui::DragValue::new(&mut typed)
                .range(DB_RANGE_TYPED.0..=DB_RANGE_TYPED.1)
                .speed(0.1)
                .max_decimals(1)
                .prefix("±")
                .suffix(" dB"),
        );
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, "The display's range in dB"));
        if typed != panel.state.db_range {
            panel.state.db_range = typed.clamp(DB_RANGE_TYPED.0, DB_RANGE_TYPED.1);
        }
    });
    if panel.state.settings {
        draw_settings(ui, panel, display);
    }
}

/// The frequencies the curves are evaluated at, [`POINTS`] steps across the display.
fn grid() -> Vec<f64> {
    (0..=POINTS).map(|i| FREQUENCY.0 * ((i as f64 / POINTS as f64) * (FREQUENCY.1 / FREQUENCY.0).ln()).exp()).collect()
}

/// A band's response in dB at each of `frequencies`, from its own filter sections.
fn band_db(band: &Band, frequencies: &[f64]) -> Vec<f64> {
    sections_db(&band.sections[..band.count.min(band.sections.len())], frequencies)
}

/// The response of filter `sections` in a row at each of `frequencies`, in dB.
fn sections_db(sections: &[SvfCoefficients], frequencies: &[f64]) -> Vec<f64> {
    frequencies
        .iter()
        .map(|&frequency| {
            let magnitude: f64 = sections.iter().map(|c| c.magnitude(DRAWN_RATE, frequency)).product();
            20.0 * magnitude.max(1.0e-6).log10()
        })
        .collect()
}

/// Each heard band's response, reused from the last frame for every band whose filter sections
/// did not change: while one dot is dragged, only that band's curve is computed again.
fn cached_responses(ui: &egui::Ui, id: egui::Id, bands: &[Band], frequencies: &[f64]) -> Vec<Option<Vec<f64>>> {
    // A response is kept with the sections it was worked out from, and worked out again only when
    // they change: compared as they are, with nothing formatted or hashed each frame.
    type Key = (usize, [SvfCoefficients; MAX_SECTIONS]);
    let key = |band: &Band| -> Key { (band.count, band.sections) };
    let kept: Vec<Option<(Key, Arc<Vec<f64>>)>> = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
    let fresh: Vec<Option<(Key, Arc<Vec<f64>>)>> = bands
        .iter()
        .enumerate()
        .map(|(slot, band)| {
            if !band.heard() {
                return None;
            }
            let k = key(band);
            match kept.get(slot).cloned().flatten() {
                Some((was, response)) if was == k => Some((k, response)),
                _ => Some((k, Arc::new(band_db(band, frequencies)))),
            }
        })
        .collect();
    let out = fresh.iter().map(|cell| cell.as_ref().map(|(_, r)| r.as_ref().clone())).collect();
    ui.ctx().data_mut(|d| d.insert_temp(id, fresh));
    out
}

/// The sum of the responses of the heard bands `pick` chooses.
fn summed(responses: &[Option<Vec<f64>>], bands: &[Band], pick: impl Fn(&Band) -> bool) -> Vec<f64> {
    let mut total = vec![0.0; POINTS + 1];
    for (response, band) in responses.iter().zip(bands) {
        if let Some(response) = response.as_ref().filter(|_| pick(band)) {
            for (t, r) in total.iter_mut().zip(response) {
                *t += r;
            }
        }
    }
    total
}

/// The points of a curve of `db` across `plot` at ± `range`; a level far past the range is held
/// a little outside the area (the drawing is clipped to it), never flattened onto its edge.
fn line_points(db: &[f64], frequencies: &[f64], plot: Rect, range: f64) -> Vec<Pos2> {
    db.iter()
        .zip(frequencies)
        .map(|(&level, &frequency)| {
            Pos2::new(frequency_x(frequency, plot), db_y(level.clamp(-range * 3.0, range * 3.0), plot, range))
        })
        .collect()
}

/// The area between two curves of the same points' x, filled.
fn fill_between(painter: &egui::Painter, a: &[Pos2], b: &[Pos2], color: Color32) {
    let mut mesh = egui::Mesh::default();
    for (p, q) in a.iter().zip(b) {
        mesh.colored_vertex(*p, color);
        mesh.colored_vertex(*q, color);
    }
    for index in 1..a.len().min(b.len()) as u32 {
        let top = index * 2;
        mesh.add_triangle(top - 2, top - 1, top);
        mesh.add_triangle(top - 1, top, top + 1);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// How much of a frequency belongs to a Spectral band, 0 to 1, as the device weighs its bins.
fn spectral_weight(band: &Band, frequency: f64) -> f64 {
    use suhina_dsp::spectral_dynamics::{Shape, shape_weight};
    let shape = match band.kind {
        1 => Shape::LowShelf,
        4 => Shape::HighShelf,
        _ => Shape::Bell,
    };
    shape_weight(shape, frequency, band.frequency, band.q)
}

/// A Dynamic or Spectral band's response with its whole range applied: a Dynamic band at its gain
/// plus its range; a Spectral band as it is, with its range across the frequencies it weighs
/// (Scale applied as the device applies it).
fn reached(band: &Band, frequencies: &[f64], scale: f64, adaptive: bool) -> Vec<f64> {
    if band.mode == 2 {
        return band_db(band, frequencies)
            .into_iter()
            .zip(frequencies)
            .map(|(own, &f)| own + band.range * scale * spectral_weight(band, f))
            .collect();
    }
    let mut moved = *band;
    (moved.sections, moved.count) = band_sections(
        moved.kind,
        moved.slope,
        DRAWN_RATE,
        moved.frequency,
        band.gain + band.range,
        moved.q,
        scale,
        adaptive,
    );
    band_db(&moved, frequencies)
}

/// The live response's placements at `frequencies`: for each of `PLACE_NAMES`, its part of the
/// response read between its points.
fn live_by_place(response: &[f32], frequencies: &[f64]) -> Vec<Vec<f64>> {
    response
        .chunks(suhina_device_eq::LIVE_RESPONSE_POINTS)
        .take(PLACE_NAMES.len())
        .map(|points| frequencies.iter().map(|&f| live_at(points, f)).collect())
        .collect()
}

/// Adds the live cuts of `places` (indices in `PLACE_NAMES`) to `curve`, in dB.
fn add_live(curve: &mut [f64], live: Option<&Vec<Vec<f64>>>, places: &[usize]) {
    let Some(live) = live else { return };
    for part in places.iter().filter_map(|&place| live.get(place)) {
        for (value, cut) in curve.iter_mut().zip(part) {
            *value += cut;
        }
    }
}

/// The live cut read at `frequency` from the device's points over `LIVE_RANGE`, between the two
/// points around it.
fn live_at(points: &[f32], frequency: f64) -> f64 {
    use suhina_dsp::spectral_dynamics::LIVE_RANGE;
    if points.len() < 2 {
        return 0.0;
    }
    let along = (frequency / LIVE_RANGE.0).ln() / (LIVE_RANGE.1 / LIVE_RANGE.0).ln() * (points.len() - 1) as f64;
    let along = along.clamp(0.0, (points.len() - 1) as f64);
    let below = along.floor() as usize;
    let t = along - below as f64;
    let at = |i: usize| f64::from(points.get(i.min(points.len() - 1)).copied().unwrap_or(0.0));
    at(below) * (1.0 - t) + at(below + 1) * t
}

/// A Dynamic or Spectral band's response now, from the readouts: a Dynamic band at its gain plus
/// its change; a Spectral band as it is with its live cut — every frequency's for the first one
/// (`points`), its deepest across the band for another.
fn live_db(
    band: &Band,
    value: f32,
    points: Option<&[f32]>,
    frequencies: &[f64],
    scale: f64,
    adaptive: bool,
) -> Vec<f64> {
    if band.mode == 2 {
        return band_db(band, frequencies)
            .into_iter()
            .zip(frequencies)
            .map(|(own, &f)| match points {
                Some(points) => own + live_at(points, f),
                None => own + f64::from(value) * spectral_weight(band, f),
            })
            .collect();
    }
    let mut moved = *band;
    (moved.sections, moved.count) = band_sections(
        moved.kind,
        moved.slope,
        DRAWN_RATE,
        moved.frequency,
        band.gain + f64::from(value),
        moved.q,
        scale,
        adaptive,
    );
    band_db(&moved, frequencies)
}

/// The settings page, over the display while the gear is on: whether the strip's floating panel
/// follows its band, and the analyser's settings. Panel state, like the switches.
fn draw_settings(ui: &mut egui::Ui, panel: &mut Panel<'_>, display: Rect) {
    let colors = super::device_canvas::colors();
    let page = display.shrink(6.0);
    let painter = ui.painter_at(display);
    painter.rect_filled(page, 6.0, colors.panel_background);
    painter.rect_stroke(page, 6.0, Stroke::new(1.0, colors.border), egui::StrokeKind::Inside);
    ui.interact(page, panel.address.ids.with("eq-settings-page"), Sense::click());
    let ids = panel.address.ids.with("eq-settings");
    let mut y = page.top() + 10.0;
    let left = page.left() + 12.0;
    painter.text(
        Pos2::new(left, y + 7.0),
        Align2::LEFT_CENTER,
        "EQ settings",
        theme::ui_font(11.0),
        colors.text_primary,
    );
    let done = Rect::from_min_size(Pos2::new(page.right() - 64.0, y), Vec2::new(52.0, 18.0));
    if small_button(ui, done, ids.with("done"), "Back to the display", None, |p, r, c| {
        p.text(r.center(), Align2::CENTER_CENTER, "Done", theme::ui_font(10.0), c);
    })
    .clicked()
    {
        panel.state.settings = false;
    }
    y += 26.0;
    // A row: its caption, then its choices as buttons, the chosen one lit.
    let row = |ui: &mut egui::Ui, y: f32, caption: &str, choices: &[&str], chosen: usize| -> Option<usize> {
        painter.text(
            Pos2::new(left, y + 9.0),
            Align2::LEFT_CENTER,
            caption,
            theme::ui_font(10.0),
            colors.text_secondary,
        );
        let mut picked = None;
        for (i, name) in choices.iter().enumerate() {
            let rect = Rect::from_min_size(Pos2::new(left + 150.0 + i as f32 * 66.0, y), Vec2::new(62.0, 18.0));
            let lit = (i == chosen).then_some(colors.accent);
            if small_button(ui, rect, ids.with((caption, i)), &format!("{caption}: {name}"), lit, |p, r, c| {
                p.text(r.center(), Align2::CENTER_CENTER, *name, theme::ui_font(9.5), c);
            })
            .clicked()
            {
                picked = Some(i);
            }
        }
        picked
    };
    if let Some(i) = row(ui, y, "Floating panel", &["Centered", "Follows band"], usize::from(panel.state.follow)) {
        panel.state.follow = i == 1;
    }
    y += 24.0;
    // The Spectral bands' way and resolution: the device's own parameters, so a choice is undone
    // like any edit, and both set the delay (docs/spec/eq.md › Dynamic and Spectral bands).
    let width = page.right() - 12.0 - left;
    let way = value(panel.parameters, "spectralWay").round() as usize;
    let names: Vec<String> = WAY_NAMES.iter().map(|name| format!("Spectral way: {name}")).collect();
    let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, 18.0));
    let (clicked, _) = choice_row(ui, row, ids.with("way"), "Spectral", &WAY_NAMES, &names, |i| i == way);
    if let Some(i) = clicked.filter(|&i| i != way) {
        panel.edit_global("spectralWay", i as f64, "eq-curve-way");
    }
    y += 24.0;
    let resolution = value(panel.parameters, "spectralResolution").round() as usize;
    let names: Vec<String> =
        RESOLUTION_NAMES.iter().map(|name| format!("Spectral resolution: {name} points")).collect();
    let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, 18.0));
    let (clicked, _) =
        choice_row(ui, row, ids.with("resolution"), "Resolution", &RESOLUTION_NAMES, &names, |i| i == resolution);
    if let Some(i) = clicked.filter(|&i| i != resolution) {
        panel.edit_global("spectralResolution", i as f64, "eq-curve-resolution");
    }
    y += 24.0;
    if y + 18.0 < page.bottom() {
        painter.text(
            Pos2::new(left, y + 9.0),
            Align2::LEFT_CENTER,
            "The analyser's settings: right-click its switch",
            theme::ui_font(10.0),
            colors.text_secondary,
        );
    }
}

/// The analyser's settings' width: the compact panel's popup and the strip's column.
const SPECTRUM_SETTINGS_WIDTH: f32 = 260.0;
/// The step from one row of the analyser's settings to the next; a row's buttons are 18 tall.
const SPECTRUM_ROW: f32 = 22.0;
/// How many rows the analyser's settings have.
const SPECTRUM_ROWS: usize = 7;
/// The width of a row's caption, before its choices.
const SPECTRUM_CAPTION: f32 = 72.0;

/// The analyser's settings' height: the title and the rows.
fn spectrum_settings_height() -> f32 {
    24.0 + SPECTRUM_ROWS as f32 * SPECTRUM_ROW
}

/// How many of the analyser's settings' rows go in one column of `height` (title, rows and the
/// 6 px frame), and so how many columns side by side hold them all: one while they fit, more as
/// the strip gets lower, so a row never runs out of it.
fn spectrum_columns(height: f32) -> (usize, usize) {
    let fit = ((height - 6.0 - 24.0) / SPECTRUM_ROW).floor();
    let per = if fit.is_finite() && fit >= 1.0 { (fit as usize).min(SPECTRUM_ROWS) } else { 1 };
    (per, SPECTRUM_ROWS.div_ceil(per))
}

/// The strip's column of the analyser's settings, at the display's right 6 px in from it and
/// under the range button, while the analyser's settings are open. Where the display is too low
/// for its rows, they go on in columns beside it; nothing is drawn past its frame.
fn draw_spectrum_column(ui: &mut egui::Ui, panel: &mut Panel<'_>, display: Rect) {
    let colors = super::device_canvas::colors();
    let top = display.top() + 26.0;
    let room = (display.bottom() - 6.0 - top).max(0.0);
    let (per, columns) = spectrum_columns(room);
    let height = (24.0 + per as f32 * SPECTRUM_ROW + 6.0).min(room);
    let width = SPECTRUM_SETTINGS_WIDTH * columns as f32;
    let left = (display.right() - 6.0 - width).max(display.left() + 6.0);
    let column = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height)).intersect(display);
    let painter = ui.painter_at(display);
    painter.rect_filled(column, 6.0, colors.panel_background);
    painter.rect_stroke(column, 6.0, Stroke::new(1.0, colors.border), egui::StrokeKind::Inside);
    // The column takes the pointer: nothing under it is clicked or dragged through it.
    ui.interact(column, panel.address.ids.with("eq-spectrum-column"), Sense::click_and_drag());
    let clip = ui.clip_rect();
    ui.set_clip_rect(clip.intersect(column));
    draw_spectrum_settings(ui, panel, column.shrink2(Vec2::new(0.0, 3.0)), per);
    ui.set_clip_rect(clip);
}

/// The analyser's settings as rows of choices in `area`, under its title: which spectra show
/// (both off hides the analyser's area), the range, the resolution, the fall, the tilt, Freeze
/// (held down, it holds the analyser for as long as it is) and the external EQ. The compact
/// panel's popup and the strip's column draw them; panel state, like the switches.
fn draw_spectrum_settings(ui: &mut egui::Ui, panel: &mut Panel<'_>, area: Rect, per_column: usize) {
    let colors = super::device_canvas::colors();
    let ids = panel.address.ids.with("eq-spectrum-settings");
    ui.painter_at(area).text(
        Pos2::new(area.left() + 8.0, area.top() + 10.0),
        Align2::LEFT_CENTER,
        "Analyser",
        theme::ui_font(11.0),
        colors.text_primary,
    );
    // Row `i`, in column `i / per_column` (one column while they all fit).
    let per_column = per_column.max(1);
    let row = |i: usize| {
        let (column, line) = (i / per_column, i % per_column);
        Rect::from_min_size(
            Pos2::new(
                area.left() + 8.0 + column as f32 * SPECTRUM_SETTINGS_WIDTH,
                area.top() + 24.0 + line as f32 * SPECTRUM_ROW,
            ),
            Vec2::new(SPECTRUM_SETTINGS_WIDTH - 16.0, 18.0),
        )
    };
    let named = |caption: &str, names: &[String]| -> Vec<String> {
        names.iter().map(|name| format!("Analyser {caption}: {name}")).collect()
    };
    let words = |faces: &[&str], unit: &str| -> Vec<String> {
        faces.iter().map(|face| if unit.is_empty() { (*face).to_owned() } else { format!("{face} {unit}") }).collect()
    };
    let settings = panel.state.spectrum;
    // Which spectra show: each a switch of its own.
    let faces = ["Output", "Input"];
    let (clicked, _) =
        choice_row(ui, row(0), ids.with("spectra"), "Spectrum", &faces, &named("spectrum", &words(&faces, "")), |i| {
            if i == 0 { settings.output } else { settings.input }
        });
    if let Some(i) = clicked
        && once(ui, ids.with(("once-spectra", i)))
    {
        if i == 0 {
            panel.state.spectrum.output = !settings.output;
        } else {
            panel.state.spectrum.input = !settings.input;
        }
    }
    let faces = ["60", "90", "120"];
    let (clicked, _) =
        choice_row(ui, row(1), ids.with("range"), "Range dB", &faces, &named("range", &words(&faces, "dB")), |i| {
            SPECTRUM_RANGES.get(i) == Some(&settings.range)
        });
    if let Some(&range) = clicked.and_then(|i| SPECTRUM_RANGES.get(i)) {
        panel.state.spectrum.range = range;
    }
    let faces = ["1024", "2048", "4096", "8192"];
    let (clicked, _) = choice_row(
        ui,
        row(2),
        ids.with("resolution"),
        "Resolution",
        &faces,
        &named("resolution", &words(&faces, "points")),
        |i| SPECTRUM_RESOLUTIONS.get(i) == Some(&settings.resolution),
    );
    if let Some(&points) = clicked.and_then(|i| SPECTRUM_RESOLUTIONS.get(i)) {
        panel.state.spectrum.resolution = points;
    }
    let faces = SPECTRUM_RELEASES.map(|(name, _)| name);
    let (clicked, _) =
        choice_row(ui, row(3), ids.with("fall"), "Fall", &faces, &named("fall", &words(&faces, "")), |i| {
            SPECTRUM_RELEASES.get(i).is_some_and(|r| r.1 == settings.release)
        });
    if let Some(&(_, release)) = clicked.and_then(|i| SPECTRUM_RELEASES.get(i)) {
        panel.state.spectrum.release = release;
    }
    let faces = ["0", "3", "4.5"];
    let (clicked, _) = choice_row(
        ui,
        row(4),
        ids.with("tilt"),
        "Tilt dB/oct",
        &faces,
        &named("tilt", &words(&faces, "dB/oct")),
        |i| SPECTRUM_TILTS.get(i) == Some(&settings.tilt),
    );
    if let Some(&tilt) = clicked.and_then(|i| SPECTRUM_TILTS.get(i)) {
        panel.state.spectrum.tilt = tilt;
    }
    // Freeze: On holds the spectrum as it was when it came on; held down, it holds the analyser
    // for as long as it is, and a press longer than a click leaves the setting as it was.
    let faces = ["Off", "On"];
    let names = [String::from("Analyser freeze: Off"), String::from("Analyser freeze: On; hold to freeze while held")];
    let (clicked, held) =
        choice_row(ui, row(5), ids.with("freeze"), "Freeze", &faces, &names, |i| (i == 1) == settings.freeze);
    if let Some(i) = clicked {
        panel.state.spectrum.freeze = i == 1;
    }
    if held.is_some() {
        panel.state.freeze_held = true;
    }
    draw_external_row(ui, panel, row(6), ids.with("external"));
}

/// The analyser's External row: the EQ whose output is drawn as an outline, stepped through None
/// and every other EQ on a chain's top level with the arrows, or picked from the list a click on
/// its name opens. Its name is
/// dimmed while another EQ's panel shows its own external spectrum: the external row watches one
/// device at a time ([`external_owner`]).
fn draw_external_row(ui: &mut egui::Ui, panel: &mut Panel<'_>, row: Rect, id: egui::Id) {
    let colors = super::device_canvas::colors();
    ui.painter_at(row).text(
        Pos2::new(row.left(), row.center().y),
        Align2::LEFT_CENTER,
        "External",
        theme::ui_font(10.0),
        colors.text_secondary,
    );
    let published = ui.ctx().data(|d| d.get_temp::<ExternalList>(egui::Id::unique(EXTERNALS)));
    let own = watch_key(&panel.address.at).map(|device| (panel.address.track.0, device));
    let choices: Vec<External> = published
        .as_ref()
        .map(|(_, list)| list.iter().filter(|e| Some((e.track, e.device)) != own).cloned().collect())
        .unwrap_or_default();
    let chosen = panel.state.spectrum.external;
    let at = chosen.and_then(|chosen| choices.iter().position(|e| (e.track, e.device) == chosen));
    // An EQ that left the project (deleted, or no longer on a chain's top level) is let go.
    if chosen.is_some() && at.is_none() && published.is_some() {
        panel.state.spectrum.external = None;
    }
    let owner = panel.address.ids.with("state");
    let shown = chosen.is_none() || shows_external(ui.ctx(), owner);
    let name = at.and_then(|i| choices.get(i)).map_or("None", |e| e.name.as_str()).to_owned();
    let left = row.left() + SPECTRUM_CAPTION;
    let previous = Rect::from_min_size(Pos2::new(left, row.top()), Vec2::new(18.0, row.height()));
    let next = Rect::from_min_size(Pos2::new(row.right() - 18.0, row.top()), Vec2::new(18.0, row.height()));
    let middle =
        Rect::from_min_max(Pos2::new(previous.right() + 4.0, row.top()), Pos2::new(next.left() - 4.0, row.bottom()));
    let mut step = 0i64;
    let mut picked: Option<Option<(u32, usize)>> = None;
    if small_button(ui, previous, id.with("previous"), "Analyser external: previous", None, |p, r, c| {
        icon(p, r, Icon::Previous, c);
    })
    .clicked()
    {
        step = -1;
    }
    let label = if shown {
        format!("Analyser external: {name}")
    } else {
        format!("Analyser external: {name}; another EQ's panel shows its external spectrum")
    };
    let list = small_button(ui, middle, id.with("name"), &label, None, |p, r, c| {
        let ink = if shown { c } else { c.gamma_multiply(0.5) };
        p.with_clip_rect(Rect::from_min_max(r.min + Vec2::splat(2.0), Pos2::new(r.right() - 12.0, r.bottom() - 2.0)))
            .text(Pos2::new(r.center().x - 5.0, r.center().y), Align2::CENTER_CENTER, &name, theme::ui_font(9.5), ink);
        icon(
            p,
            Rect::from_center_size(Pos2::new(r.right() - 7.0, r.center().y), Vec2::splat(8.0)),
            Icon::Down,
            colors.text_secondary,
        );
    });
    // The list: None, then the EQs in the project's order. Its open state is its own, not egui's
    // one remembered popup, which the compact panel's settings popup it opens from holds.
    let open_id = external_list_id(panel);
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    if list.clicked() {
        open = !open;
    }
    egui::Popup::from_response(&list).open_bool(&mut open).close_behavior(egui::PopupCloseBehavior::CloseOnClick).show(
        |ui| {
            ui.set_min_width(middle.width().max(160.0));
            if crate::kit::menu::Entry::new("None").chosen(chosen.is_none()).show(ui).clicked() {
                picked = Some(None);
            }
            for external in &choices {
                let key = (external.track, external.device);
                if crate::kit::menu::Entry::new(&external.name).chosen(chosen == Some(key)).show(ui).clicked() {
                    picked = Some(Some(key));
                }
            }
        },
    );
    ui.ctx().data_mut(|d| d.insert_temp(open_id, open && picked.is_none()));
    if small_button(ui, next, id.with("next"), "Analyser external: next", None, |p, r, c| {
        icon(p, r, Icon::Next, c);
    })
    .clicked()
    {
        step = 1;
    }
    if let Some(choice) = picked {
        panel.state.spectrum.external = choice;
        if choice.is_some() {
            take_external(ui.ctx(), owner);
        }
    }
    if step != 0 && once(ui, id.with("once")) {
        // None, then the EQs in the project's order, around.
        let count = choices.len() as i64 + 1;
        let now = at.map_or(0, |i| i as i64 + 1);
        let then = (now + step).rem_euclid(count);
        let picked = usize::try_from(then - 1).ok().and_then(|i| choices.get(i)).map(|e| (e.track, e.device));
        panel.state.spectrum.external = picked;
        if picked.is_some() {
            take_external(ui.ctx(), owner);
        }
    }
}

/// Where the External row's list keeps whether it is open.
fn external_list_id(panel: &Panel<'_>) -> egui::Id {
    panel.address.ids.with("eq-spectrum-settings").with("external").with("list-open")
}

/// One row of choices: `caption` at `row`'s left, then a button for each of `faces` filling the
/// rest, each named `names[i]` and lit where `lit` says. The choice clicked, and the one held down.
fn choice_row(
    ui: &mut egui::Ui,
    row: Rect,
    id: egui::Id,
    caption: &str,
    faces: &[&str],
    names: &[String],
    lit: impl Fn(usize) -> bool,
) -> (Option<usize>, Option<usize>) {
    let colors = super::device_canvas::colors();
    ui.painter_at(row).text(
        Pos2::new(row.left(), row.center().y),
        Align2::LEFT_CENTER,
        caption,
        theme::ui_font(10.0),
        colors.text_secondary,
    );
    let left = row.left() + SPECTRUM_CAPTION;
    let gap = 4.0;
    let count = faces.len().max(1) as f32;
    let width = ((row.right() - left - gap * (count - 1.0)) / count).max(12.0);
    let (mut clicked, mut held) = (None, None);
    for (i, face) in faces.iter().enumerate() {
        let rect =
            Rect::from_min_size(Pos2::new(left + i as f32 * (width + gap), row.top()), Vec2::new(width, row.height()));
        let name = names.get(i).map_or(*face, String::as_str);
        let response = small_button(ui, rect, id.with(i), name, lit(i).then_some(colors.accent), |p, r, c| {
            p.text(r.center(), Align2::CENTER_CENTER, *face, theme::ui_font(9.5), c);
        });
        if response.clicked() {
            clicked = Some(i);
        }
        if response.is_pointer_button_down_on() {
            held = Some(i);
        }
    }
    (clicked, held)
}

/// The columns a drawn curve is kept in across the display: each holds the gain the stroke last
/// passed through it, so moving back within a stroke redraws the part it crosses again.
const STROKE_COLUMNS: usize = 128;
/// A drawn curve within this many dB of 0 dB is flat: no band is made there.
const STROKE_FLAT_DB: f64 = 1.0;
/// A drawn curve that falls this far at an end is a cut there rather than a shelf.
const STROKE_CUT_DB: f64 = -18.0;

/// The frequency at the middle of a drawn curve's column.
fn column_frequency(column: usize) -> f64 {
    FREQUENCY.0 * (FREQUENCY.1 / FREQUENCY.0).powf((column as f64 + 0.5) / STROKE_COLUMNS as f64)
}

/// The most pointer positions one stroke keeps.
const STROKE_POINTS: usize = 8192;
/// How much a stroke is smoothed, 0 (none) to under 1: each point moves this much less of the way
/// from the last one, the stroke's ends kept where the pointer was.
const STROKE_SMOOTHING: f32 = 0.5;

/// The draw mode's stroke: kept per device while the drag lasts; on release it becomes bands.
/// Every position the pointer passed is kept, not one a frame, so a fast stroke keeps its shape;
/// the path is smoothed and drawn a column a pixel, so the line runs where the pointer went.
fn draw_stroke(
    ui: &mut egui::Ui,
    panel: &mut Panel<'_>,
    started: bool,
    painter: &egui::Painter,
    display: Rect,
    plot: Rect,
) {
    let stroke_id = panel.address.ids.with("eq-stroke");
    let range = panel.state.db_range;
    if started {
        ui.ctx().data_mut(|d| d.insert_temp(stroke_id, Vec::<Pos2>::new()));
    }
    let Some(mut path) = ui.ctx().data(|d| d.get_temp::<Vec<Pos2>>(stroke_id)) else { return };
    let down = ui.input(|i| i.pointer.primary_down());
    if down || started {
        let passed: Vec<Pos2> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::PointerMoved(at) => Some(*at),
                    egui::Event::PointerButton { pos, pressed: true, .. } => Some(*pos),
                    _ => None,
                })
                .chain(i.pointer.interact_pos())
                .collect()
        });
        for at in passed {
            if path.len() < STROKE_POINTS && path.last() != Some(&at) {
                path.push(at);
            }
        }
        ui.ctx().data_mut(|d| d.insert_temp(stroke_id, path.clone()));
    }
    let fine = (display.width().round() as usize).clamp(1, 4096);
    let mut columns_fine = vec![None; fine];
    fill_columns(&mut columns_fine, &smooth_path(&path, STROKE_SMOOTHING), display, plot, range);
    let points: Vec<Pos2> = columns_fine
        .iter()
        .enumerate()
        .filter_map(|(i, gain)| {
            let x = display.left() + (i as f32 + 0.5) * display.width() / fine as f32;
            gain.map(|g| Pos2::new(x, db_y(g, plot, range)))
        })
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.5, crate::kit::element::accent_ink())));
    let columns = coarse_columns(&columns_fine);
    if !down {
        ui.ctx().data_mut(|d| d.remove::<Vec<Pos2>>(stroke_id));
        // A press let go where it was pressed is a click, not a stroke: it makes and frees no
        // bands, so a double-click makes the one band it does off draw mode.
        let reach = ui.ctx().options(|o| o.input_options.max_click_dist);
        if !path.first().is_some_and(|from| path.iter().any(|at| at.distance(*from) > reach)) {
            return;
        }
        let Some(span) = stroke_span(&columns) else { return };
        // The stroke is drawn where the curve is drawn, after Scale: each band's own gain is
        // what lands its curve there.
        let divisor = gain_divisor(panel.parameters);
        let wanted: Vec<(usize, f64, f64, f64)> = stroke_bands(&columns)
            .into_iter()
            .map(|(kind, frequency, gain, q)| (kind, frequency, (gain / divisor).clamp(-30.0, 30.0), q))
            .collect();
        let slots: Vec<Drawable> = panel
            .bands
            .iter()
            .map(|b| Drawable { in_use: b.in_use, replaceable: b.mode == 0 && b.place == 0, frequency: b.frequency })
            .collect();
        // Shift held as the stroke ends adds its bands to those there; otherwise it replaces them.
        let adding = ui.input(|i| i.modifiers.shift);
        let (into, freed) = stroke_slots(&slots, span, adding, wanted.len());
        let mut edits: Vec<(usize, &str, f64)> = freed.iter().map(|&s| (s, "InUse", 0.0)).collect();
        let mut made = Vec::new();
        for ((kind, frequency, gain, q), slot) in wanted.into_iter().zip(into) {
            edits.extend([
                (slot, "InUse", 1.0),
                (slot, "On", 1.0),
                (slot, "Type", kind as f64),
                (slot, "Frequency", frequency),
                (slot, "Gain", gain),
                (slot, "Q", q),
                (slot, "Place", 0.0),
            ]);
            // A drawn cut is the 48 dB one.
            if is_cut(kind) {
                edits.push((slot, "Slope", STEEP_SLOPE as f64));
            }
            let defaults = dynamics_defaults(panel, slot);
            edits.extend(defaults);
            made.push(slot);
        }
        panel.edit(&edits, "eq-curve-draw");
        panel.state.group = made.iter().fold(0, |m, s| m | (1 << s));
        panel.state.selected = made.first().copied();
    }
}

/// `points` smoothed: each moves `amount` less of the way from the smoothed point before it (an
/// exponential moving average), the first and last kept where they were, so the stroke starts
/// where it was pressed and reaches the pointer.
fn smooth_path(points: &[Pos2], amount: f32) -> Vec<Pos2> {
    let follow = 1.0 - amount.clamp(0.0, 0.95);
    let mut out: Vec<Pos2> = Vec::with_capacity(points.len());
    for &point in points {
        let next = out.last().map_or(point, |&last| last + (point - last) * follow);
        out.push(next);
    }
    if let (Some(last), Some(&end)) = (out.last_mut(), points.last()) {
        *last = end;
    }
    out
}

/// Fills `columns`, spread evenly across the display, with the gain `path` passes through in each:
/// every segment fills the columns between its ends with the line between their gains, a later
/// segment over an earlier one, so moving back within a stroke redraws what it crosses.
fn fill_columns(columns: &mut [Option<f64>], path: &[Pos2], display: Rect, plot: Rect, range: f64) {
    let count = columns.len();
    if count == 0 {
        return;
    }
    let column_of = |x: f32| {
        let along = ((x - display.left()) / display.width()).clamp(0.0, 0.9999);
        ((along * count as f32) as usize).min(count - 1)
    };
    let mut put = |from: Pos2, to: Pos2| {
        let (a, b) = (column_of(from.x), column_of(to.x));
        let (ga, gb) = (y_db(from.y, plot, range), y_db(to.y, plot, range));
        for c in a.min(b)..=a.max(b) {
            let t = if a == b { 1.0 } else { (c as f64 - a as f64) / (b as f64 - a as f64) };
            if let Some(cell) = columns.get_mut(c) {
                *cell = Some(ga + (gb - ga) * t);
            }
        }
    };
    match path {
        [] => {}
        [only] => put(*only, *only),
        _ => {
            for pair in path.windows(2) {
                if let [from, to] = pair {
                    put(*from, *to);
                }
            }
        }
    }
}

/// Fine columns gathered into the [`STROKE_COLUMNS`] the bands are made from: each the mean of
/// the fine columns in it that the stroke reached.
fn coarse_columns(fine: &[Option<f64>]) -> Vec<Option<f64>> {
    (0..STROKE_COLUMNS)
        .map(|c| {
            let from = c * fine.len() / STROKE_COLUMNS;
            let to = ((c + 1) * fine.len() / STROKE_COLUMNS).max(from + 1).min(fine.len());
            let reached: Vec<f64> = fine.get(from..to).unwrap_or_default().iter().flatten().copied().collect();
            (!reached.is_empty()).then(|| reached.iter().sum::<f64>() / reached.len() as f64)
        })
        .collect()
}

/// The frequencies a drawn curve covers: from its first column to its last, out to the display's
/// edge where it starts (or ends) in the outer 15 %, where its shelves and cuts are made.
fn stroke_span(columns: &[Option<f64>]) -> Option<(f64, f64)> {
    let first = columns.iter().position(Option::is_some)?;
    let last = columns.iter().rposition(Option::is_some)?;
    let edge = |c: usize| FREQUENCY.0 * (FREQUENCY.1 / FREQUENCY.0).powf(c as f64 / STROKE_COLUMNS as f64);
    let low = if first < STROKE_COLUMNS * 15 / 100 { 0.0 } else { edge(first) };
    let high = if last > STROKE_COLUMNS * 85 / 100 { f64::INFINITY } else { edge(last + 1) };
    Some((low, high))
}

/// A slot as a drawn curve sees it: whether it is in use; whether a curve drawn over it may replace
/// it (a Static band on Stereo, as the drawn bands are); its frequency.
struct Drawable {
    in_use: bool,
    replaceable: bool,
    frequency: f64,
}

/// The slots a drawn curve's `wanted` bands go into, low to high, and the slots it frees. Unless
/// `adding`, the replaceable bands inside `span` give way: the new bands take their slots in
/// frequency order (so a curve drawn again over the same bands keeps their numbers and colours),
/// the ones left over are freed, and further bands take free slots. A band with no slot left (all
/// 24 in use) is not made.
fn stroke_slots(slots: &[Drawable], span: (f64, f64), adding: bool, wanted: usize) -> (Vec<usize>, Vec<usize>) {
    let mut replaced: Vec<(usize, f64)> = slots
        .iter()
        .enumerate()
        .filter(|(_, s)| !adding && s.in_use && s.replaceable && s.frequency >= span.0 && s.frequency <= span.1)
        .map(|(slot, s)| (slot, s.frequency))
        .collect();
    replaced.sort_by(|a, b| a.1.total_cmp(&b.1));
    let free = slots.iter().enumerate().filter(|(_, s)| !s.in_use).map(|(slot, _)| slot);
    let into: Vec<usize> = replaced.iter().map(|&(slot, _)| slot).chain(free).take(wanted).collect();
    let freed = replaced.into_iter().map(|(slot, _)| slot).filter(|slot| !into.contains(slot)).collect();
    (into, freed)
}

/// The bands a drawn curve makes, `(type, frequency, gain, Q)`, low to high: each stretch of the
/// curve away from 0 dB (by more than [`STROKE_FLAT_DB`], one sign) is a band, finished where the
/// curve comes back to 0 dB. A stretch in the middle is a bell at its peak, its Q from the width
/// between its half-gain points; one that reaches the curve's start near the display's left edge
/// is a low shelf (or a 48 dB low cut once it falls past [`STROKE_CUT_DB`]), at its half-gain
/// point; the same at the right edge is a high shelf or cut.
fn stroke_bands(columns: &[Option<f64>]) -> Vec<(usize, f64, f64, f64)> {
    let filled: Vec<(usize, f64)> = columns.iter().enumerate().filter_map(|(c, g)| g.map(|g| (c, g))).collect();
    let (Some(&(first, _)), Some(&(last, _))) = (filled.first(), filled.last()) else { return Vec::new() };
    let octaves_per_column = (FREQUENCY.1 / FREQUENCY.0).log2() / STROKE_COLUMNS as f64;
    let mut bands = Vec::new();
    let mut at = 0;
    while at < filled.len() {
        let (_, gain) = filled[at];
        if gain.abs() < STROKE_FLAT_DB {
            at += 1;
            continue;
        }
        let sign = gain.signum();
        let start = at;
        while at < filled.len() && filled[at].1.abs() >= STROKE_FLAT_DB && filled[at].1.signum() == sign {
            at += 1;
        }
        let run = &filled[start..at];
        let Some(&(peak_column, peak)) = run.iter().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())) else { continue };
        let half = peak.abs() / 2.0;
        let left =
            run.iter().take_while(|(c, _)| *c < peak_column).filter(|(_, g)| g.abs() < half).map(|(c, _)| *c).last();
        let right = run.iter().skip_while(|(c, _)| *c <= peak_column).find(|(_, g)| g.abs() < half).map(|(c, _)| *c);
        let low_end = run.first().is_some_and(|(c, _)| *c == first) && first < STROKE_COLUMNS * 15 / 100;
        let high_end = run.last().is_some_and(|(c, _)| *c == last) && last > STROKE_COLUMNS * 85 / 100;
        if low_end && !high_end {
            // From the left edge until it comes back: a shelf at its half-gain point.
            let corner = right.unwrap_or(run.last().map_or(peak_column, |r| r.0));
            let gain = run.first().map_or(peak, |&r| r.1);
            if gain <= STROKE_CUT_DB {
                bands.push((LOW_CUT, column_frequency(corner), 0.0, suhina_device_eq::DEFAULT_Q));
            } else {
                bands.push((1, column_frequency(corner), gain.clamp(-30.0, 30.0), suhina_device_eq::DEFAULT_Q));
            }
        } else if high_end && !low_end {
            let corner = left.unwrap_or(run.first().map_or(peak_column, |r| r.0));
            let gain = run.last().map_or(peak, |&r| r.1);
            if gain <= STROKE_CUT_DB {
                bands.push((HIGH_CUT, column_frequency(corner), 0.0, suhina_device_eq::DEFAULT_Q));
            } else {
                bands.push((4, column_frequency(corner), gain.clamp(-30.0, 30.0), suhina_device_eq::DEFAULT_Q));
            }
        } else {
            let from = left.unwrap_or(run.first().map_or(peak_column, |r| r.0));
            let to = right.unwrap_or(run.last().map_or(peak_column, |r| r.0));
            let width = ((to.saturating_sub(from)) as f64 + 1.0) * octaves_per_column;
            let ratio = 2f64.powf(width.max(0.05));
            let q = (ratio.sqrt() / (ratio - 1.0)).clamp(0.3, 12.0);
            bands.push((2, column_frequency(peak_column), peak.clamp(-30.0, 30.0), q));
        }
    }
    bands
}

/// Whether this frame's click adds to the selection: Ctrl (Cmd) or Shift held, as the window's
/// modifiers say or as the press itself carried them (a press and its release can come in one
/// frame with the keys already let go).
fn adds_to_selection(ui: &egui::Ui) -> bool {
    clicked_with(ui, |m| m.command || m.shift)
}

/// Whether this frame's click carries the modifiers `held` asks for, as the window's modifiers
/// say or as the press itself carried them.
fn clicked_with(ui: &egui::Ui, held: impl Fn(egui::Modifiers) -> bool) -> bool {
    ui.input(|i| {
        held(i.modifiers)
            || i.events
                .iter()
                .any(|event| matches!(event, egui::Event::PointerButton { modifiers, .. } if held(*modifiers)))
    })
}

/// Whether `response`'s click this frame is the second of two on it, within egui's double-click
/// time and distance. Counted here rather than by egui, which makes a second click a third when a
/// click elsewhere came just before the first; a third click on it starts afresh. A pass run again
/// in the frame gives the same answer.
fn double_click(ui: &egui::Ui, response: &Response) -> bool {
    let id = response.id.with("own-double-click");
    let frame = ui.ctx().cumulative_frame_nr();
    let kept = ui.ctx().data(|d| d.get_temp::<(f64, Pos2, u64, bool)>(id));
    if let Some((.., double)) = kept.filter(|k| k.2 == frame) {
        return double;
    }
    if !response.clicked() {
        return false;
    }
    let Some(pos) = response.interact_pointer_pos() else { return false };
    let now = ui.input(|i| i.time);
    let (delay, reach) = ui.ctx().options(|o| (o.input_options.max_double_click_delay, o.input_options.max_click_dist));
    let double = kept.is_some_and(|(then, was, _, double)| !double && now - then < delay && was.distance(pos) < reach);
    ui.ctx().data_mut(|d| d.insert_temp(id, (now, pos, frame, double)));
    double
}

/// `moved` along the axis it went furthest along, the other left out: an Alt drag moves a band's
/// frequency or its gain, not both.
fn along_one_axis(moved: Vec2) -> Vec2 {
    if moved.x.abs() >= moved.y.abs() { Vec2::new(moved.x, 0.0) } else { Vec2::new(0.0, moved.y) }
}

/// The bands in use, one bit per slot, whose frequency lies between `from`'s and `to`'s (both
/// included): what a Shift-click selects.
fn range_between(bands: &[Band], from: usize, to: usize) -> u32 {
    let (Some(a), Some(b)) = (bands.get(from), bands.get(to)) else { return 0 };
    let (low, high) = (a.frequency.min(b.frequency), a.frequency.max(b.frequency));
    bands
        .iter()
        .enumerate()
        .filter(|(_, band)| band.in_use && (low..=high).contains(&band.frequency))
        .fold(0, |group, (slot, _)| group | (1 << slot))
}

/// The wheel's notches this frame, up positive, taken so the panel does not scroll as well. They
/// are counted from the wheel's own events: egui's smoothed scroll spreads one notch over many
/// frames, and a step on each of them made one notch move a value many steps, each an edit, and
/// go on after the wheel stopped. A wheel that reports lines gives one notch a line; a touchpad's
/// points give one a 40-point stretch, counted across frames.
fn wheel_notches(ui: &egui::Ui) -> i32 {
    let id = egui::Id::unique("eq-wheel-points");
    let (lines, points) = ui.input(|i| {
        i.events.iter().fold((0.0f32, 0.0f32), |(lines, points), event| match event {
            egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => (lines, points + delta.y),
            egui::Event::MouseWheel { delta, .. } => (lines + delta.y, points),
            _ => (lines, points),
        })
    });
    // The wheel over the control never scrolls what holds it, in this frame or in the frames
    // egui spreads a notch over.
    ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
    // The panel can be drawn more than once in a pass; the events count in the first.
    if (lines == 0.0 && points == 0.0) || !once(ui, id.with("pass")) {
        return 0;
    }
    let held = ui.ctx().data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) + points;
    let from_points = (held / 40.0).trunc();
    ui.ctx().data_mut(|d| d.insert_temp(id, held - from_points * 40.0));
    let from_lines = if lines.abs() < 1.0 && lines != 0.0 { lines.signum() } else { lines.round() };
    (from_lines + from_points).clamp(-20.0, 20.0) as i32
}

/// The order the dots are drawn in, bottom to top: the bands that are off, then those that are on,
/// each by slot, and the selected band last.
fn dot_order(panel: &Panel<'_>) -> Vec<usize> {
    let rank = |slot: usize| {
        let on = panel.bands.get(slot).is_some_and(|band| band.on);
        (panel.state.selected == Some(slot), on)
    };
    let mut slots: Vec<usize> = (0..panel.bands.len()).collect();
    slots.sort_by_key(|&slot| rank(slot));
    slots
}

/// Where a band's dot is drawn: at its frequency and its gain after Scale (on the 0 dB line for a
/// type without gain), kept inside the display.
fn dot_position(band: &Band, scale: f64, display: Rect, plot: Rect, range: f64) -> Pos2 {
    let gain = if band.gain_editable() { band.gain * scale } else { 0.0 };
    Pos2::new(
        frequency_x(band.frequency, display).clamp(display.left() + 9.0, display.right() - 9.0),
        db_y(gain, plot, range).clamp(plot.top(), plot.bottom()),
    )
}

/// A new band at the pointer, in the first free slot: at the far left a low cut, at the far right
/// a high cut, elsewhere a bell at the pointer's gain.
fn add_band(panel: &mut Panel<'_>, pointer: Pos2, display: Rect, plot: Rect, mode: usize) {
    let Some(slot) = panel.bands.iter().position(|band| !band.in_use) else { return };
    let (kind, frequency, gain) =
        new_band_at(pointer, display, plot, panel.state.db_range, gain_divisor(panel.parameters));
    // A cut made at an end of the display is the 48 dB one.
    let slope = if is_cut(kind) { STEEP_SLOPE } else { DEFAULT_SLOPE };
    let kind = kind as f64;
    // A slot freed by a delete keeps its old values: the new band takes the defaults of its mode
    // and dynamics, so it is Static whatever the slot held before.
    let mut edits = vec![
        (slot, "InUse", 1.0),
        (slot, "On", 1.0),
        (slot, "Type", kind),
        (slot, "Frequency", frequency),
        (slot, "Gain", gain),
        (slot, "Q", suhina_device_eq::DEFAULT_Q),
        (slot, "Place", 0.0),
        (slot, "Slope", slope as f64),
    ];
    edits.extend(dynamics_defaults(panel, slot));
    // A band asked Dynamic or Spectral is so where its shape can be (a cut stays Static).
    let mode = effective_mode(mode as f64, kind as usize);
    if mode > 0 {
        edits.push((slot, "Mode", mode as f64));
    }
    panel.edit(&edits, "eq-curve-add");
    panel.select(slot);
    if mode > 0 {
        panel.state.dynamics = true;
        panel.state.dynamics_page = 0;
    }
}

/// The band a double-click at `pointer` makes, by where it is: in the first 6 % of the display a
/// Low Cut 48 and in the last 6 % a High Cut 48, in the next 9 % in from either end a low or a
/// high shelf at the pointer's gain, in the lowest 15 % of the curve's area (a deep cut) a notch,
/// elsewhere a bell at the pointer's gain. Gives its type, frequency and own gain: the gain drawn
/// at the pointer divided by `divisor` (Scale, [`gain_divisor`]), to a tenth of a dB.
fn new_band_at(pointer: Pos2, display: Rect, plot: Rect, range: f64, divisor: f64) -> (usize, f64, f64) {
    let along = (pointer.x - display.left()) / display.width();
    let frequency = x_frequency(pointer.x, display);
    let gain = ((y_db(pointer.y, plot, range) / divisor).clamp(-30.0, 30.0) * 10.0).round() / 10.0;
    let deep = (plot.bottom() - pointer.y) < plot.height() * 0.15;
    match along {
        a if a < 0.06 => (LOW_CUT, frequency, 0.0),
        a if a > 0.94 => (HIGH_CUT, frequency, 0.0),
        a if a < 0.15 => (1, frequency, gain),
        a if a > 0.85 => (4, frequency, gain),
        _ if deep => (3, frequency, 0.0),
        _ => (2, frequency, gain),
    }
}

/// The bands' dots: a numbered circle at each band's frequency and gain in its placement's
/// colour. Clicking or dragging selects the band; dragging moves its frequency (and its gain
/// where its type has one); Alt+click switches it on or off; a double click readies its Frequency
/// on its card for typing; the wheel sets its Q (Shift for finer steps); a right click opens its
/// shape menu. Returns whether the pointer is on one.
fn draw_dots(
    ui: &mut egui::Ui,
    panel: &mut Panel<'_>,
    display: Rect,
    plot: Rect,
    big: bool,
    shown_bands: &[Band],
) -> bool {
    let colors = super::device_canvas::colors();
    let painter = ui.painter_at(display);
    let range = panel.state.db_range;
    let radius = if big { 7.5 } else { 5.8 };
    let shown_scale = parameter_value(panel.parameters, "scale", true);
    let base_scale = value(panel.parameters, "scale");
    let mut hovered = None;
    // The selected bands' dots take the theme's color for them (`eq-band[selected]`).
    let chosen = crate::kit::element::EQ_BAND.attr(crate::kit::element::Selected, true).look().accent();
    let chosen_ink = super::device_canvas::ink_on(chosen);
    // Drawn bottom to top: the bands that are off, then those that are on, the selected band last.
    // The dot drawn on top takes the click, so of two dots in one place (two bands at the same
    // frequency and gain) the one that is heard, or selected, is the one a click picks.
    for slot in dot_order(panel) {
        let Some(base) = panel.bands.get(slot).copied().filter(|band| band.in_use) else { continue };
        let band = shown_bands.get(slot).copied().unwrap_or(base);
        let at = dot_position(&band, shown_scale, display, plot, range);
        let id = panel.address.ids.with(("eq-dot", slot));
        let caption = format!(
            "Band {}: {} at {}, {}, Q {:.2}, {}",
            slot + 1,
            shape_name(&band),
            frequency_text(band.frequency),
            gain_text(band.gain),
            band.q,
            PLACE_NAMES[band.place]
        );
        let response = ui
            .interact(Rect::from_center_size(at, Vec2::splat(22.0)), id, Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Move);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, &caption));
        let selected = panel.in_group(slot);
        let color = band_color(slot);
        let (fill, ring, ink) = match (selected, band.on) {
            (true, true) => (chosen, chosen, chosen_ink),
            (true, false) => (colors.control_active, chosen, colors.text_secondary),
            (false, true) => (colors.panel_background, color, color),
            (false, false) => (colors.panel_background, colors.text_secondary, colors.text_secondary),
        };
        // While a band is heard alone the other bands dim.
        let (fill, ring, ink) = if panel.state.listening.is_some_and(|heard| heard != slot) {
            (fill.gamma_multiply(LISTENING_DIM), ring.gamma_multiply(LISTENING_DIM), ink.gamma_multiply(LISTENING_DIM))
        } else {
            (fill, ring, ink)
        };
        painter.circle_filled(at, radius, fill);
        if band.on {
            painter.circle_stroke(at, radius, Stroke::new(if selected { 2.0 } else { 1.5 }, ring));
        } else {
            // Dashed while the band is off.
            let dashes: Vec<Pos2> =
                (0..=24).map(|i| at + Vec2::angled(i as f32 / 24.0 * std::f32::consts::TAU) * radius).collect();
            painter.extend(egui::Shape::dashed_line(&dashes, Stroke::new(1.25, ring), 2.5, 2.0));
        }
        painter.text(
            at + Vec2::new(0.0, 0.5),
            Align2::CENTER_CENTER,
            (slot + 1).to_string(),
            theme::ui_font(if big {
                9.5
            } else if slot >= 9 {
                7.0
            } else {
                8.0
            }),
            ink,
        );
        // A Dynamic or Spectral band's range: a line from the dot to where its gain may go, with
        // an arrow there, and the gain change now as a thicker bar along it.
        if base.mode > 0 && base.on && band.range.abs() > 0.05 {
            let tint = band_color(slot);
            let gain = if band.gain_editable() { band.gain * shown_scale } else { 0.0 };
            let reached =
                db_y(gain + band.range * shown_scale, plot, range).clamp(plot.top() - 4.0, plot.bottom() + 4.0);
            // Down the display for a cut, up for a boost.
            let direction = if band.range * shown_scale < 0.0 { 1.0 } else { -1.0 };
            // A range that ends under the dot has its arrow just outside it, so the arrow shows and
            // a drag on the dot moves the band rather than taking the handle.
            let clear = radius + 8.0;
            let end = Pos2::new(at.x, if (reached - at.y).abs() < clear { at.y + direction * clear } else { reached });
            painter.add(egui::Shape::convex_polygon(
                vec![
                    end + Vec2::new(0.0, direction * 2.5),
                    end + Vec2::new(-3.8, -direction * 2.2),
                    end + Vec2::new(3.8, -direction * 2.2),
                ],
                tint,
                Stroke::NONE,
            ));
            // The arrow is a handle: dragged up or down it sets the band's range, from where it
            // was when the drag began, at the display's dB per point then (one undo step).
            let handle = ui
                .interact(Rect::from_center_size(end, Vec2::new(18.0, 14.0)), id.with("range"), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeVertical)
                .on_hover_text(format!("Band {} range: drag up or down", slot + 1));
            handle.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Slider, true, format!("Band {} range handle", slot + 1))
            });
            let grab_id = id.with("range-grab");
            if handle.drag_started() {
                let per_point = 2.0 * range / f64::from(plot.height()) / base_scale.abs().max(0.01);
                ui.ctx().data_mut(|d| d.insert_temp(grab_id, [base.range, per_point]));
            }
            if let Some([from, per_point]) = ui.ctx().data(|d| d.get_temp::<[f64; 2]>(grab_id)) {
                if handle.dragged() {
                    let moved = -f64::from(handle.total_drag_delta().unwrap_or_default().y) * per_point;
                    panel.edit(&[(slot, "Range", (from + moved).clamp(-30.0, 30.0))], "eq-curve-range");
                } else if handle.drag_stopped() {
                    panel.edit(&[(slot, "Range", base.range)], "eq-curve-range");
                    ui.ctx().data_mut(|d| d.remove::<[f64; 2]>(grab_id));
                }
            }
        }
        // Pressing a band picks its EQ as the selected device too ([`take_picked`]).
        if response.clicked() || response.secondary_clicked() || response.drag_started() {
            let picked = Some((panel.address.track, panel.address.at.clone()));
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("eq-picked"), picked));
        }
        // A click selects the band alone; with Ctrl or Shift it joins the selection or leaves it.
        // Alt+click switches the band on or off, and Ctrl+Alt+click steps its shape to the next
        // type; either picks the band alone. Shift+click selects the bands from the selected one's
        // frequency to this one's, both included; Ctrl+click adds the band to the selection or
        // takes it out. A drag on a band already selected keeps the others, so they move together.
        let alt = clicked_with(ui, |m| m.alt);
        let extending = clicked_with(ui, |m| m.shift && !m.command);
        let adding = adds_to_selection(ui);
        if response.clicked() && alt {
            if once(ui, panel.address.ids.with(("once-alt", slot))) {
                if clicked_with(ui, |m| m.command) {
                    panel.edit(&[(slot, "Type", ((base.kind + 1) % TYPE_NAMES.len()) as f64)], "eq-curve-type");
                } else if clicked_with(ui, |m| m.shift) {
                    // Alt+Shift+click steps a cut's slope, round to the gentlest after the steepest.
                    if is_cut(base.kind) {
                        panel.edit(&[(slot, "Slope", ((base.slope + 1) % SLOPE_NAMES.len()) as f64)], "eq-curve-slope");
                    }
                } else {
                    panel.edit(&[(slot, "On", if base.on { 0.0 } else { 1.0 })], "eq-curve-on");
                }
            }
            panel.select(slot);
        } else if response.clicked()
            && extending
            && let Some(anchor) = panel.state.selected
        {
            if once(ui, panel.address.ids.with(("once-group", slot))) {
                panel.state.group = range_between(shown_bands, anchor, slot);
            }
            panel.state.selected = Some(slot);
        } else if response.clicked() && adding {
            if once(ui, panel.address.ids.with(("once-group", slot))) {
                panel.state.group ^= 1 << slot;
            }
            panel.state.selected = if panel.in_group(slot) { Some(slot) } else { panel.group().first().copied() };
        } else if response.clicked()
            || response.secondary_clicked()
            || (response.drag_started() && !panel.in_group(slot))
        {
            panel.select(slot);
        } else if response.drag_started() {
            panel.state.selected = Some(slot);
        }
        if response.hovered() || response.dragged() {
            hovered = Some((slot, at));
        }
        // A right click opens the band's menu: its shapes, placements and splits, modes, copy and
        // delete.
        let mut chosen = None;
        response.context_menu(|ui| {
            chosen = band_menu_items(ui, panel, base);
            if chosen.is_some() {
                ui.close();
            }
        });
        if let Some(choice) = chosen {
            band_menu_choice(ui.ctx(), panel, slot, base, choice);
        }
        // A double-click picks the band and readies its Frequency on its card for typing.
        if double_click(ui, &response) {
            panel.select(slot);
            crate::kit::widgets::activate_value(ui.ctx(), card_value_id(panel.address.ids, slot, 0));
            continue;
        }
        // The wheel over a dot sets the band's Q and does not scroll the panel: one step a notch,
        // as the notches come, and no edit once the value stops at its end.
        if response.hovered() {
            let notches = wheel_notches(ui);
            if notches != 0 {
                if ui.input(|i| i.modifiers.command) {
                    // Ctrl and the wheel set the gain, half a dB a notch (a tenth with Shift).
                    if base.gain_editable() {
                        let step = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 0.5 };
                        let gain = (base.gain + step * f64::from(notches)).clamp(-30.0, 30.0);
                        if gain != base.gain {
                            panel.widen_for(gain);
                            panel.edit(&[(slot, "Gain", gain)], "eq-curve-gain");
                        }
                    }
                } else if ui.input(|i| i.modifiers.alt) {
                    // Alt and the wheel set the dynamic range, making a Static band Dynamic.
                    let range = (base.range + 0.5 * f64::from(notches)).clamp(-30.0, 30.0);
                    let mut edits = vec![(slot, "Range", range)];
                    if base.mode == 0 && has_gain(base.kind) {
                        edits.insert(0, (slot, "Mode", 1.0));
                    }
                    if range != base.range || edits.len() > 1 {
                        panel.edit(&edits, "eq-curve-range");
                    }
                } else if is_cut(base.kind) && !ui.input(|i| i.modifiers.shift) {
                    // On a cut the wheel steps its slope; Shift and the wheel set its Q.
                    let slope = (base.slope as i32 + notches).clamp(0, SLOPE_NAMES.len() as i32 - 1);
                    if slope != base.slope as i32 {
                        panel.edit(&[(slot, "Slope", f64::from(slope))], "eq-curve-slope");
                    }
                } else {
                    let step: f64 = if ui.input(|i| i.modifiers.shift) { 1.03 } else { 1.12 };
                    let q = (base.q * step.powi(notches)).clamp(0.1, 18.0);
                    if q != base.q {
                        panel.edit(&[(slot, "Q", q)], "eq-curve-q");
                    }
                }
            }
        }
        let state_id = id.with("drag");
        let held = response.is_pointer_button_down_on();
        if held && panel.state.audition {
            panel.listen = Some(slot);
        }
        let ctrl_now = ui.input(|i| i.modifiers.command);
        let start = ui.ctx().data_mut(|d| {
            // The drag's start and its dB per point, fixed for the whole drag: the display may widen
            // as the gain passes its range, and the gain under a still pointer must not jump.
            // Ctrl held as the drag begins makes it set Q, for the whole drag.
            if held && d.get_temp::<[f64; 5]>(state_id).is_none() {
                d.insert_temp(
                    state_id,
                    [
                        f64::from(frequency_x(base.frequency, display)),
                        base.gain,
                        2.0 * range / f64::from(plot.height()) / gain_divisor(panel.parameters),
                        base.q,
                        f64::from(u8::from(ctrl_now)),
                    ],
                );
            }
            d.get_temp::<[f64; 5]>(state_id)
        });
        // Alt keeps the move to the axis it went furthest along: the frequency or the gain alone.
        let moved = scaled_drag(ui, &response, 0.25);
        let moved = if ui.input(|i| i.modifiers.alt) { along_one_axis(moved) } else { moved };
        // The other selected bands' values as the drag began, to move them by the same steps.
        let group_id = panel.address.ids.with("eq-group-drag");
        if response.drag_started() {
            let others: Vec<(usize, f64, f64, f64)> = panel
                .group()
                .into_iter()
                .filter(|&s| s != slot)
                .filter_map(|s| panel.bands.get(s).map(|b| (s, b.frequency, b.gain, b.q)))
                .collect();
            ui.ctx().data_mut(|d| d.insert_temp(group_id, others));
        }
        let others = ui.ctx().data(|d| d.get_temp::<Vec<(usize, f64, f64, f64)>>(group_id)).unwrap_or_default();
        if let Some([start_x, start_gain, db_per_point, start_q, q_drag]) = start {
            let start_x = start_x as f32;
            let mut edits: Vec<(usize, &str, f64)> = Vec::new();
            if response.dragged() && q_drag > 0.5 {
                // A Ctrl drag sets Q: up narrows, an octave of Q every 60 points; every selected
                // band's by the same factor.
                let factor = 2f64.powf(-f64::from(moved.y) / 60.0);
                for (s, q) in std::iter::once((slot, start_q)).chain(others.iter().map(|o| (o.0, o.3))) {
                    let q = (q * factor).clamp(0.1, 18.0);
                    // Only a change is an edit: a still pointer sends nothing.
                    if panel.bands.get(s).is_some_and(|b| b.q != q) {
                        edits.push((s, "Q", q));
                    }
                }
            } else if response.dragged() && !others.is_empty() {
                // Every selected band moves by the same octaves and decibels as this one.
                let start_frequency = x_frequency(start_x, display);
                // With the piano axis shown, this band lands on a note and the others keep their
                // distance from it.
                let octaves =
                    (on_note(x_frequency(start_x + moved.x, display), panel.state.piano) / start_frequency).log2();
                let decibels = -f64::from(moved.y) * db_per_point;
                let mut moved = vec![(slot, start_frequency, start_gain)];
                moved.extend(others.iter().map(|&(s, frequency, gain, _)| (s, frequency, gain)));
                // Only what changes is an edit: a group held still sends nothing frame after frame.
                for (s, frequency, gain) in moved {
                    let Some(b) = panel.bands.get(s).copied() else { continue };
                    let frequency = (frequency * 2f64.powf(octaves)).clamp(FREQUENCY.0, FREQUENCY.1);
                    if frequency != b.frequency {
                        edits.push((s, "Frequency", frequency));
                    }
                    if b.gain_editable() {
                        let gain = (gain + decibels).clamp(-30.0, 30.0);
                        if gain != b.gain {
                            panel.widen_for(gain);
                            edits.push((s, "Gain", gain));
                        }
                    }
                }
            } else if response.dragged() {
                let frequency = on_note(x_frequency(start_x + moved.x, display), panel.state.piano);
                if frequency != base.frequency {
                    edits.push((slot, "Frequency", frequency));
                }
                if base.gain_editable() {
                    // Past the display's edge the gain goes on to the parameter's range, and the
                    // display widens to show it.
                    let gain = (start_gain - f64::from(moved.y) * db_per_point).clamp(-30.0, 30.0);
                    if gain != base.gain {
                        edits.push((slot, "Gain", gain));
                        panel.widen_for(gain);
                    }
                }
                // A band dragged while it is off comes on as it moves.
                if !edits.is_empty() && !base.on {
                    edits.insert(0, (slot, "On", 1.0));
                }
            } else if response.drag_stopped() {
                // The drag ends with the values as they are, so the gesture closes even when the
                // pointer came back to where it started.
                for s in std::iter::once(slot).chain(others.iter().map(|o| o.0)) {
                    let Some(b) = panel.bands.get(s).copied() else { continue };
                    if q_drag > 0.5 {
                        edits.push((s, "Q", b.q));
                        continue;
                    }
                    edits.push((s, "Frequency", b.frequency));
                    if b.gain_editable() {
                        edits.push((s, "Gain", b.gain));
                    }
                }
            }
            panel.edit(&edits, "eq-curve-dot");
        }
        if !held {
            ui.ctx().data_mut(|d| d.remove::<[f64; 5]>(state_id));
            if response.drag_stopped() {
                ui.ctx().data_mut(|d| d.remove::<Vec<(usize, f64, f64)>>(group_id));
            }
        }
    }
    // The hovered or dragged band's card beside its dot. It stays while the pointer is on it (or
    // on the way to it) or one of its menus is open, so its buttons can be reached.
    let card_id = panel.address.ids.with("eq-card");
    let scale = parameter_value(panel.parameters, "scale", true);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    // A drag from the card's listen button keeps it too, wherever the pointer goes.
    let dragging = |slot: usize| {
        let grab = panel.address.ids.with(("eq-card-listen-drag", slot));
        ui.ctx().data(|d| d.get_temp::<[f64; 3]>(grab)).is_some()
    };
    let side_id = card_id.with("side");
    let card_for = |slot: usize| {
        let at = dot_position(shown_bands.get(slot).filter(|band| band.in_use)?, scale, display, plot, range);
        // While its listen button is dragged the card keeps its side, so the button stays under
        // the pointer; otherwise it keeps clear of the other bands' dots where it can.
        let kept_side = ui.ctx().data(|d| d.get_temp::<(usize, CardSide)>(side_id));
        if let Some((_, side)) = kept_side.filter(|(kept, _)| *kept == slot && dragging(slot)) {
            return Some((card_at(at, radius, display, side), side));
        }
        let others: Vec<Pos2> = shown_bands
            .iter()
            .enumerate()
            .filter(|(other, band)| *other != slot && band.in_use)
            .map(|(_, band)| dot_position(band, scale, display, plot, range))
            .collect();
        Some(card_rect(at, radius, display, &others))
    };
    let kept = ui.ctx().data(|d| d.get_temp::<usize>(card_id)).filter(|&slot| {
        card_for(slot).is_some_and(|(card, _)| {
            egui::Popup::is_any_open(ui.ctx())
                || dragging(slot)
                || (0..3).any(|field| {
                    crate::kit::widgets::is_active_value(ui.ctx(), card_value_id(panel.address.ids, slot, field))
                })
                || pointer.is_some_and(|p| card.expand(8.0).contains(p))
        })
    });
    let shown = hovered.map(|(slot, _)| slot).or(kept);
    match shown.and_then(|slot| card_for(slot).map(|card| (slot, card))) {
        Some((slot, (card, side))) => {
            ui.ctx().data_mut(|d| {
                d.insert_temp(card_id, slot);
                d.insert_temp(side_id, (slot, side));
            });
            band_card(ui, panel, slot, card, (display, plot), big);
        }
        None => ui.ctx().data_mut(|d| {
            d.remove::<usize>(card_id);
            d.remove::<(usize, CardSide)>(side_id);
        }),
    }
    hovered.is_some() || shown.is_some()
}

/// A drag that starts on a band's held listen button, while the band plays alone: sideways it
/// moves the band's frequency as a drag of its dot does (one undo step; the card follows its dot,
/// so the button stays under the pointer), up and down it sets the level the band is heard at,
/// a tenth of a dB a point (Shift for precision).
fn drag_from_listen(
    ui: &egui::Ui,
    panel: &mut Panel<'_>,
    slot: usize,
    band: Band,
    listen: &Response,
    (display, plot): (Rect, Rect),
) {
    let grab = panel.address.ids.with(("eq-card-listen-drag", slot));
    let _ = plot;
    // Every frame, so a drag's Shift offset is let go once it ends rather than carried into the next.
    let total = scaled_drag(ui, listen, 0.25);
    if listen.drag_started() {
        ui.ctx().data_mut(|d| d.insert_temp(grab, [band.frequency, panel.state.listen_level, 0.0]));
    }
    let Some([frequency, level, _]) = ui.ctx().data(|d| d.get_temp::<[f64; 3]>(grab)) else { return };
    if listen.dragged() {
        // Up louder, a tenth of a dB a point, within the level's range.
        let (low, high) = suhina_device_eq::AUDITION_LEVEL_DB;
        panel.state.listen_level = ((level - f64::from(total.y) * LISTEN_DB_PER_POINT) * 10.0).round() / 10.0;
        panel.state.listen_level = panel.state.listen_level.clamp(low, high);
        let moved = on_note(x_frequency(frequency_x(frequency, display) + total.x, display), panel.state.piano);
        let mut edits = Vec::new();
        if moved != band.frequency {
            edits.push((slot, "Frequency", moved));
        }
        if !edits.is_empty() && !band.on {
            edits.insert(0, (slot, "On", 1.0));
        }
        panel.edit(&edits, "eq-curve-dot");
    } else if listen.drag_stopped() {
        // The release closes the gesture with the values as they are.
        panel.edit(&[(slot, "Frequency", band.frequency)], "eq-curve-dot");
        ui.ctx().data_mut(|d| d.remove::<[f64; 3]>(grab));
    } else if !listen.is_pointer_button_down_on() {
        ui.ctx().data_mut(|d| d.remove::<[f64; 3]>(grab));
    }
}

/// The size of a band's card.
const CARD: Vec2 = Vec2::new(124.0, 64.0);

/// Where a band's card sits beside its dot, in the order [`card_rect`] tries them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardSide {
    Above,
    Below,
    Right,
    Left,
}

/// The card of a band whose dot is at `at`, on `side` of it, kept inside the display.
fn card_at(at: Pos2, radius: f32, display: Rect, side: CardSide) -> Rect {
    let gap = radius + 6.0;
    let min = match side {
        CardSide::Above => Pos2::new(at.x - CARD.x / 2.0, at.y - gap - CARD.y),
        CardSide::Below => Pos2::new(at.x - CARD.x / 2.0, at.y + gap),
        CardSide::Right => Pos2::new(at.x + gap, at.y - CARD.y / 2.0),
        CardSide::Left => Pos2::new(at.x - gap - CARD.x, at.y - CARD.y / 2.0),
    };
    let x = min.x.clamp(display.left() + 4.0, (display.right() - CARD.x - 4.0).max(display.left() + 4.0));
    let y = min.y.clamp(display.top() + 2.0, (display.bottom() - CARD.y - 2.0).max(display.top() + 2.0));
    Rect::from_min_size(Pos2::new(x, y).round(), CARD)
}

/// Where the card of a band whose dot is at `at` goes, and on which side: over the dot, or under
/// it, to its right or to its left, the first of those that covers neither its own dot nor one of
/// the `others` (the other bands' dots), so the card never hides a dot the pointer could go for.
/// Where every place covers one, over the dot (under it where there is no room above).
fn card_rect(at: Pos2, radius: f32, display: Rect, others: &[Pos2]) -> (Rect, CardSide) {
    let room_above = at.y - radius - 6.0 - CARD.y >= display.top() + 2.0;
    let covers = |card: Rect, dot: Pos2| card.expand(radius).contains(dot);
    let clear = |card: Rect| !covers(card, at) && !others.iter().any(|dot| covers(card, *dot));
    let first = if room_above { CardSide::Above } else { CardSide::Below };
    [CardSide::Above, CardSide::Below, CardSide::Right, CardSide::Left]
        .into_iter()
        .filter(|side| *side != CardSide::Above || room_above)
        .map(|side| (card_at(at, radius, display, side), side))
        .find(|(card, _)| clear(*card))
        .unwrap_or_else(|| (card_at(at, radius, display, first), first))
}

/// A band's card (docs/spec/eq.md › The panel › Dots): its on/off switch in the band's colour, its
/// frequency, the nearest note and cents, its gain (or its type), its shape button (the shape menu)
/// and Q with its placement, a listen button that plays the band alone while it is held, and
/// delete.
fn band_card(ui: &mut egui::Ui, panel: &mut Panel<'_>, slot: usize, card: Rect, area: (Rect, Rect), big: bool) {
    let Some(band) = panel.bands.get(slot).copied() else { return };
    let colors = super::device_canvas::colors();
    let color = band_color(slot);
    let ids = panel.address.ids.with(("eq-card", slot));
    // The card takes the pointer over it, so a press on it never starts a box on the display.
    let _ = ui.interact(card, ids.with("body"), Sense::click_and_drag());
    let painter = ui.painter_at(card.expand(1.0));
    painter.rect_filled(card, 4.0, colors.panel_background.gamma_multiply(0.96));
    painter.rect_stroke(card, 4.0, Stroke::new(1.0, color.gamma_multiply(0.75)), egui::StrokeKind::Inside);
    let button = |x: f32, y: f32| Rect::from_min_size(card.min + Vec2::new(x, y), Vec2::splat(16.0));
    let number = slot + 1;
    let power = small_button(
        ui,
        button(4.0, 4.0),
        ids.with("on"),
        &format!("Band {number} on or off"),
        band.on.then_some(color),
        |p, r, c| icon(p, r, Icon::Power, c),
    );
    if power.clicked() && once(ui, ids.with("once-on")) {
        panel.edit(&[(slot, "On", if band.on { 0.0 } else { 1.0 })], "eq-curve-on");
    }
    // A band is heard alone wherever the EQ is, inside a device group too.
    let listen = small_button(
        ui,
        button(CARD.x - 40.0, 4.0),
        ids.with("listen"),
        &format!("Hold to hear band {number} alone; drag to move it while it plays"),
        (panel.listen == Some(slot)).then_some(colors.accent),
        |p, r, c| {
            icon(p, r, Icon::Phones, c);
            listen_mark(p, r, panel.state.listen_kind, c);
        },
    )
    .interact(Sense::drag());
    if listen.is_pointer_button_down_on() || listen.dragged() {
        panel.listen = Some(slot);
    }
    drag_from_listen(ui, panel, slot, band, &listen, area);

    let delete = small_button(
        ui,
        button(CARD.x - 20.0, 4.0),
        ids.with("delete"),
        &format!("Delete band {number}"),
        None,
        |p, r, c| icon(p, r, Icon::Delete, c),
    );
    if delete.clicked() && once(ui, ids.with("once-delete")) {
        panel.delete(slot);
        return;
    }
    let shape = small_button(
        ui,
        button(4.0, CARD.y - 20.0),
        ids.with("shape"),
        &format!("Band {number} shape: {}", shape_name(&band)),
        None,
        |p, r, c| glyph(p, r.shrink(2.0), band.kind, c),
    );
    shape_menu(panel, &shape, slot, band);
    let font = theme::mono_font(if big { 9.5 } else { 9.0 });
    let line = |row: f32, text: String, ink: Color32| {
        let at = Pos2::new(card.left() + 26.0, card.top() + 11.0 + row * 14.0);
        painter.text(at, Align2::LEFT_CENTER, text, font.clone(), ink);
    };
    line(0.0, frequency_text(band.frequency), colors.text_primary);
    line(1.0, note_text(band.frequency), colors.text_secondary);
    let gain = if band.gain_editable() {
        gain_text(band.gain)
    } else if is_cut(band.kind) {
        SLOPE_NAMES.get(band.slope).copied().unwrap_or_default().to_string()
    } else {
        TYPE_NAMES.get(band.kind).copied().unwrap_or_default().to_string()
    };
    line(2.0, gain, colors.text_primary);
    let place = PLACE_NAMES.get(band.place).copied().unwrap_or_default();
    line(3.0, format!("Q {:.2}  {place}", band.q), colors.text_primary);
    // The frequency, the gain (where the type has one) and Q take typing: a click on one, or a
    // double-click on the dot for the frequency, makes it the active value; Enter sets what is
    // typed, and Tab sets it and goes on to the next (Shift+Tab back).
    let row = |row: f32, width: f32| {
        Rect::from_min_size(card.min + Vec2::new(24.0, 4.0 + row * 14.0), Vec2::new(width, 14.0))
    };
    let mut fields = vec![(0, row(0.0, CARD.x - 70.0))];
    if band.gain_editable() {
        fields.push((1, row(2.0, 64.0)));
    } else if is_cut(band.kind) {
        fields.push((SLOPE_FIELD, row(2.0, 64.0)));
    }
    fields.push((2, row(3.0, 42.0)));
    for (at, &(field, rect)) in fields.iter().enumerate() {
        let neighbor = |step: usize| {
            let (next, _) = fields[(at + step) % fields.len()];
            card_value_id(panel.address.ids, slot, next)
        };
        let (next, previous) = (neighbor(1), neighbor(fields.len() - 1));
        card_value(ui, panel, slot, field, rect, (next, previous));
    }
}

/// The id of the value control for `field` (0 Frequency, 1 Gain, 2 Q) on band `slot`'s card.
fn card_value_id(ids: egui::Id, slot: usize, field: usize) -> egui::Id {
    ids.with(("eq-card", slot)).with(("value", field))
}

/// One of a card's values over `rect`, as a value control: a click makes it take the keys, the
/// arrows step it, Enter sets what is typed (a frequency also as a note or in "k" notation), and Tab
/// or Shift+Tab sets it and hands the keys to `next` or `previous`.
fn card_value(
    ui: &mut egui::Ui,
    panel: &mut Panel<'_>,
    slot: usize,
    field: usize,
    rect: Rect,
    (next, previous): (egui::Id, egui::Id),
) {
    let Some(&name) = FIELDS.get(field) else { return };
    let Some(parameter) = panel.parameter(slot, name).cloned() else { return };
    let id = card_value_id(panel.address.ids, slot, field);
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_text(format!("{}: click and type a value, then Enter; Tab goes on to the next", parameter.name));
    response.widget_info(|| {
        let mut info =
            egui::WidgetInfo::labeled(egui::Role::SpinButton, true, format!("Band {} {name} on its card", slot + 1));
        info.current_text_value = Some(field_text(field, parameter.value));
        info
    });
    let set = |panel: &mut Panel<'_>, value: f64| {
        let value = value.clamp(parameter.min, parameter.max);
        let value = if field == SLOPE_FIELD { value.round() } else { value };
        if field == 1 {
            panel.widen_for(value);
        }
        panel.edit(&[(slot, name, value)], "eq-curve-typed");
    };
    if let Some((back, typed)) = crate::kit::widgets::value_tab(ui, &response) {
        if let Some(value) = parse_field(field, &typed) {
            set(panel, value);
        }
        crate::kit::widgets::activate_value(ui.ctx(), if back { previous } else { next });
        return;
    }
    let accept: fn(char) -> bool = if matches!(field, 0 | DETECT_LOW | DETECT_HIGH) {
        frequency_char
    } else {
        |c| c.is_ascii_digit() || matches!(c, '-' | '.' | ',')
    };
    let (steps, fine, typed) = crate::kit::widgets::value_keys_accepting(ui, &response, accept);
    if let Some(value) = typed.as_deref().and_then(|typed| parse_field(field, typed)) {
        set(panel, value);
    } else if steps != 0 && field == SLOPE_FIELD {
        set(panel, parameter.value + f64::from(steps));
    } else if steps != 0 {
        // A hundredth of the range a step (a thousandth with Shift), on the dial's scale.
        let logarithmic = field != 1 && parameter.min > 0.0;
        let (low, high) =
            if logarithmic { (parameter.min.ln(), parameter.max.ln()) } else { (parameter.min, parameter.max) };
        let at = if logarithmic { parameter.value.max(parameter.min).ln() } else { parameter.value };
        let step = (high - low) * 0.01 * if fine { 0.1 } else { 1.0 };
        let moved = (at + f64::from(steps) * step).clamp(low, high);
        set(panel, if logarithmic { moved.exp() } else { moved });
    }
}

/// The output meter: the peak of the device's output from the analyser's ring, green to red at
/// the top, with a tick at the level.
fn draw_meter(ui: &mut egui::Ui, rect: Rect, peak_db: Option<f32>) {
    let colors = super::device_canvas::colors();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, colors.window_background);
    painter.rect_stroke(rect, 2.0, Stroke::new(1.0, colors.border), egui::StrokeKind::Inside);
    let Some(peak) = peak_db else { return };
    let level = ((peak + 48.0) / 48.0).clamp(0.0, 1.0);
    let inner = rect.shrink(1.5);
    let top = inner.bottom() - inner.height() * level;
    // The level meters' colours: `meter-level`, `[kind="hot"]` near the top and `meter-clip` at it.
    let color = if level > 0.96 {
        crate::kit::element::METER_CLIP.look().background()
    } else if level > 0.8 {
        crate::kit::element::METER_LEVEL.attribute("kind", "hot").look().color()
    } else {
        crate::kit::element::METER_LEVEL.look().color()
    };
    painter.rect_filled(Rect::from_min_max(Pos2::new(inner.left(), top), inner.max), 0.0, color);
}

/// The band list the compact panel shows while the strip is open: a row for every band in use,
/// its values written out. A click on a row selects its band; the On cell switches it, the Shape
/// and Stereo cells open their menus, and the Freq, Gain and Q cells drag and take typing.
fn draw_band_list(ui: &mut egui::Ui, panel: &mut Panel<'_>, list: Rect) {
    let colors = super::device_canvas::colors();
    let painter = ui.painter_at(list);
    painter.rect_filled(list, 3.0, colors.window_background);
    painter.rect_stroke(list, 3.0, Stroke::new(1.0, colors.border), egui::StrokeKind::Inside);
    // The columns: [x, width] at the list's width of 480, scaled to the list.
    let columns: [(&str, f32, f32, Align2); 7] = [
        ("#", 0.0, 32.0, Align2::CENTER_CENTER),
        ("Shape", 34.0, 132.0, Align2::LEFT_CENTER),
        ("Freq", 166.0, 84.0, Align2::RIGHT_CENTER),
        ("Gain", 250.0, 72.0, Align2::RIGHT_CENTER),
        ("Q", 322.0, 54.0, Align2::RIGHT_CENTER),
        ("Stereo", 376.0, 52.0, Align2::CENTER_CENTER),
        ("Mode", 428.0, 52.0, Align2::CENTER_CENTER),
    ];
    let k = list.width() / 480.0;
    let cell = |column: usize, y: f32| {
        let (_, x, w, _) = columns[column];
        Rect::from_min_size(Pos2::new(list.left() + x * k, y), Vec2::new(w * k, 19.0))
    };
    let anchor = |rect: Rect, align: Align2| match align {
        Align2::LEFT_CENTER => rect.left_center() + Vec2::new(4.0, 0.0),
        Align2::RIGHT_CENTER => rect.right_center() - Vec2::new(4.0, 0.0),
        _ => rect.center(),
    };
    for (index, (name, _, _, align)) in columns.iter().enumerate() {
        painter.text(
            anchor(cell(index, list.top() + 1.0), *align),
            *align,
            *name,
            theme::ui_font(9.0),
            colors.text_secondary,
        );
    }
    let used = panel.used();
    let rows = ((list.height() - 20.0) / 20.0).floor().max(1.0) as usize;
    if ui.rect_contains_pointer(list) {
        let notches = wheel_notches(ui);
        if notches != 0 {
            let scroll = panel.state.list_scroll as i64 - i64::from(notches);
            panel.state.list_scroll = scroll.max(0) as usize;
        }
    }
    panel.state.list_scroll = panel.state.list_scroll.min(used.len().saturating_sub(rows));
    if used.is_empty() {
        painter.text(
            list.center(),
            Align2::CENTER_CENTER,
            "No bands: double-click the display to make one",
            theme::ui_font(9.5),
            colors.text_secondary,
        );
    }
    let ids = panel.address.ids;
    for (row, slot) in used.iter().copied().skip(panel.state.list_scroll).take(rows).enumerate() {
        let Some(band) = panel.bands.get(slot).copied() else { continue };
        let y = list.top() + 20.0 + row as f32 * 20.0;
        let line = Rect::from_min_size(Pos2::new(list.left() + 1.0, y), Vec2::new(list.width() - 2.0, 19.0));
        let color = band_color(slot);
        let row_response = ui.interact(line, ids.with(("eq-row", slot)), Sense::click());
        if panel.state.selected == Some(slot) {
            painter.rect_filled(line, 2.0, color.gamma_multiply(0.16));
        }
        if row_response.clicked() {
            panel.select(slot);
        }
        number_button(
            ui,
            panel,
            &painter,
            cell(0, y).shrink2(Vec2::new(4.0, 2.0)),
            ids.with(("eq-row-number", slot)),
            slot,
            band,
            panel.state.selected == Some(slot),
        );
        let ink = if band.on { colors.text_primary } else { colors.text_secondary };
        let shape = small_button(
            ui,
            cell(1, y).shrink2(Vec2::new(2.0, 1.0)),
            ids.with(("eq-row-shape", slot)),
            &format!("Band {} type", slot + 1),
            None,
            |p, r, _| {
                glyph(
                    p,
                    Rect::from_min_size(r.min + Vec2::new(4.0, 4.0), Vec2::new(13.0, 9.0)),
                    band.kind,
                    colors.text_value,
                );
                p.text(
                    r.left_center() + Vec2::new(21.0, 0.0),
                    Align2::LEFT_CENTER,
                    shape_name(&band),
                    theme::ui_font(9.5),
                    ink,
                );
            },
        );
        shape_menu(panel, &shape, slot, band);
        for (column, field) in [(2, 0usize), (3, 1), (4, 2)] {
            list_value(ui, panel, cell(column, y), slot, band, field);
        }
        let place = small_button(
            ui,
            cell(5, y).shrink2(Vec2::new(4.0, 1.0)),
            ids.with(("eq-row-place", slot)),
            &format!("Band {} placement", slot + 1),
            None,
            |p, r, _| {
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    PLACE_NAMES[band.place],
                    theme::ui_font(9.5),
                    place_color(band.place, &colors),
                );
            },
        );
        place_menu(panel, &place, slot, band);
        // The mode: a click steps to the next mode the band's type takes.
        let mode = small_button(
            ui,
            cell(6, y).shrink2(Vec2::new(2.0, 1.0)),
            ids.with(("eq-row-mode", slot)),
            &format!("Band {} mode", slot + 1),
            None,
            |p, r, _| {
                let ink = if band.mode > 0 { band_color(slot) } else { colors.text_secondary };
                p.text(r.center(), Align2::CENTER_CENTER, MODE_NAMES[band.mode], theme::ui_font(9.0), ink);
            },
        );
        if mode.clicked() {
            let next = (1..=3).map(|step| (band.mode + step) % 3).find(|&m| effective_mode(m as f64, band.kind) == m);
            if let Some(next) = next.filter(|&m| m != band.mode) {
                panel.edit(&[(slot, "Mode", next as f64)], "eq-curve-mode");
            }
        }
    }
}

/// A Freq, Gain or Q cell of the band list: its value, which drags vertically like a dial.
fn list_value(ui: &mut egui::Ui, panel: &mut Panel<'_>, rect: Rect, slot: usize, band: Band, field: usize) {
    let colors = super::device_canvas::colors();
    // A cut's Gain cell is its Slope, stepped from one slope to the next.
    let field = if field == 1 && is_cut(band.kind) { SLOPE_FIELD } else { field };
    let stepped = field == SLOPE_FIELD;
    let Some(&field_name) = FIELDS.get(field) else { return };
    let Some(parameter) = panel.parameter(slot, field_name).cloned() else { return };
    let editable = field != 1 || band.gain_editable();
    let text = match field {
        0 => frequency_text(band.frequency),
        1 if editable => gain_text(band.gain),
        1 => "—".to_string(),
        SLOPE_FIELD => field_text(SLOPE_FIELD, parameter.value),
        _ => format!("{:.2}", band.q),
    };
    let ink = if band.on && editable { colors.text_value } else { colors.text_secondary };
    ui.painter_at(rect).text(
        rect.right_center() - Vec2::new(4.0, 0.0),
        Align2::RIGHT_CENTER,
        text,
        theme::mono_font(9.0),
        ink,
    );
    if !editable {
        return;
    }
    let response = ui
        .interact(rect, panel.address.ids.with(("eq-list-value", slot, field)), Sense::click_and_drag())
        .on_hover_text(format!(
            "{}: drag; Shift for precision; double-click resets; click and type a value, then Enter{}.",
            parameter.name,
            if field == 0 { " (also a note, A4, or 6k3)" } else { "" }
        ))
        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(
            egui::Role::SpinButton,
            true,
            format!("Band {} {field_name} in the list", slot + 1),
        );
        info.current_text_value = Some(field_text(field, parameter.value));
        info
    });
    if response.clicked() || response.drag_started() {
        panel.select(slot);
    }
    let logarithmic = matches!(field, 0 | 2);
    let norm = |v: f64| {
        if logarithmic {
            (v.max(parameter.min).ln() - parameter.min.ln()) / (parameter.max.ln() - parameter.min.ln())
        } else {
            (v - parameter.min) / (parameter.max - parameter.min)
        }
    };
    // A click makes it the active value, as every value is: the arrows step it (Shift a tenth as
    // far), and what is typed is set with Enter (a frequency also as a note or in "k" notation).
    let accept: fn(char) -> bool = if matches!(field, 0 | DETECT_LOW | DETECT_HIGH) {
        frequency_char
    } else {
        |c| c.is_ascii_digit() || matches!(c, '-' | '.' | ',')
    };
    let (steps, fine, typed) = crate::kit::widgets::value_keys_accepting(ui, &response, accept);
    let keyed = typed
        .as_deref()
        .and_then(|typed| parse_field(field, typed))
        .or_else(|| (steps != 0 && stepped).then(|| parameter.value + f64::from(steps)));
    let keyed = keyed.or_else(|| {
        (steps != 0).then(|| {
            let n = (norm(parameter.value) + f64::from(steps) * 0.01 * if fine { 0.1 } else { 1.0 }).clamp(0.0, 1.0);
            if logarithmic {
                (parameter.min.ln() + n * (parameter.max.ln() - parameter.min.ln())).exp()
            } else {
                parameter.min + n * (parameter.max - parameter.min)
            }
        })
    });
    if let Some(value) = keyed {
        let value = value.clamp(parameter.min, parameter.max);
        let value = if stepped { value.round() } else { value };
        if field == 1 {
            panel.widen_for(value);
        }
        panel.edit(&[(slot, field_name, value)], "eq-curve-typed");
        return;
    }
    let state_id = response.id.with("start");
    let held = response.is_pointer_button_down_on();
    let start = ui.ctx().data_mut(|d| {
        if held && d.get_temp::<f64>(state_id).is_none() {
            d.insert_temp(state_id, norm(parameter.value));
        }
        d.get_temp::<f64>(state_id)
    });
    // Every frame, so a drag's Shift offset is let go once it ends rather than carried into the next.
    let total = scaled_drag(ui, &response, 0.1);
    if response.double_clicked() {
        panel.edit(&[(slot, field_name, parameter.default)], "eq-curve-list");
    } else if response.drag_stopped() {
        // The release closes the gesture with the value the drag left, never one recomputed
        // from a drag delta egui no longer has.
        panel.edit(&[(slot, field_name, parameter.value)], "eq-curve-list");
    } else if let Some(start) = start
        && response.dragged()
    {
        let n = (start - f64::from(total.y) / crate::kit::widgets::PARAMETER_DRAG_PIXELS).clamp(0.0, 1.0);
        let value = if logarithmic {
            (parameter.min.ln() + n * (parameter.max.ln() - parameter.min.ln())).exp()
        } else {
            parameter.min + n * (parameter.max - parameter.min)
        };
        let value = if stepped { value.round() } else { value };
        if field == 1 {
            panel.widen_for(value);
        }
        if value != parameter.value {
            panel.edit(&[(slot, field_name, value)], "eq-curve-list");
        }
    }
    if !held {
        ui.ctx().data_mut(|d| d.remove::<f64>(state_id));
    }
}

#[cfg(test)]
#[path = "eq_curve_tests.rs"]
mod tests;
