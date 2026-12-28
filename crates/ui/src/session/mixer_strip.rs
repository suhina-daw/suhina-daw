// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Launcher view's channel strip: the part of a column under its slots, which shows more the
//! taller the mixer is (`docs/spec/ui-session-view.md` › Mixer, sizes and steps in
//! `docs/design/components.md` › Mixer strip). [`layout`] says where each part goes for a height;
//! [`show`] draws a column's strip and turns what is done there into [`Action`]s.

use egui::{Align2, Id, Pos2, Rect, Sense, Ui, Vec2};
use serde_json::json;
use suhina_engine::model::{InputChannels, Monitor, TrackId};

use crate::interaction::color_picker;
use crate::interaction::commands;
use crate::interaction::grid::{Column, ColumnKind};
use crate::interaction::menus;
use crate::kit::element::{Checked, Muted, Selected};
use crate::kit::menu::icons;
use crate::kit::meter;
use crate::kit::motion;
use crate::kit::theme::{self, PAD};
use crate::kit::widgets::{self, Action, Drag};
use crate::session::session_view::{Control, SessionViewState};

/// Volume range of the strip's controls, in dB.
const VOLUME_RANGE: (f64, f64) = (-70.0, 6.0);
/// Space between the knobs of the sends row.
const SEND_GAP: f32 = 4.0;
/// The compact volume's height, and the gap between the parts and the toggles.
const COMPACT: f32 = 12.0;
const ABOVE_TOGGLES: f32 = 4.0;
/// The dB readout over the fader, and the gap under it.
const READOUT: f32 = 12.0;
const UNDER_READOUT: f32 = 2.0;
/// A row of knobs (pan, sends) and the gap under it.
const KNOB_ROW: f32 = theme::KNOB + 4.0;
/// The track color's band down the strip's left edge, in its padding.
const COLOR_BAND: f32 = 5.0;
/// The name row and the gap under it.
const NAME: f32 = 16.0;
const UNDER_NAME: f32 = 2.0;
/// The output row ("→" and the dropdown), the arrow's width, and the gap under the row.
const OUTPUT: f32 = 16.0;
const ARROW: f32 = 14.0;
const UNDER_OUTPUT: f32 = 4.0;
/// The audio tracking's block above the toggles: the "Audio From" caption, the source dropdown,
/// and the three monitor buttons, with a gap between the parts.
const AUDIO_CAPTION: f32 = 12.0;
const AUDIO_LIST: f32 = 16.0;
const AUDIO_MONITOR: f32 = 18.0;
const UNDER_AUDIO: f32 = 3.0;
/// The height the audio block appears at, over the height where the name and output arrive and
/// below where the device list does (`docs/design/components.md` › Height steps).
pub const INPUT_AT: f32 = 236.0;
/// A row of the device list, the least number of rows it shows, and the gap under it.
const DEVICE_ROW: f32 = 16.0;
const LEAST_DEVICES: f32 = 4.0;
const UNDER_DEVICES: f32 = 4.0;
/// The fader column's width, its cap, the least fader and the tallest it gets while the device
/// list shows (the list takes the rest).
const FADER_COLUMN: f32 = 20.0;
const SCALE_WIDTH: f32 = 14.0;
const SEND_HEIGHT: f32 = 22.0;
/// The fader scale's marks, the ones a short fader keeps its labels for first: 0 dB above all.
const SCALE_DB: [f64; 10] = [0.0, -70.0, -12.0, -24.0, 6.0, -6.0, -36.0, -18.0, -48.0, -60.0];
const RACK_AT: f32 = 384.0;
const SECTION: f32 = 20.0;
const SEND_ROW: f32 = 29.0;
/// A tall strip's own sizes: the parts have room to be read and hit as on a console.
const TALL_NAME: f32 = 22.0;
const TALL_OUTPUT: f32 = 20.0;
const TALL_PAN: f32 = 40.0;
const TALL_BUTTONS: f32 = 26.0;
const TALL_READOUT: f32 = 20.0;
const TALL_DEVICE_ROW: f32 = 20.0;
const SEND_RACK: f32 = SECTION + 2.0 * SEND_ROW;
/// Launcher meters use wider stereo bars than compact Arrangement headers.
pub const METER_WIDTH: f32 = 14.0;
const CAP: Vec2 = Vec2::new(20.0, 26.0);

/// The fader cap's size: `fader-cap { width; height }` in the theme, else [`CAP`].
pub(crate) fn cap_size() -> Vec2 {
    let el = crate::kit::element::FADER_CAP.enter();
    let computed = el.style();
    Vec2::new(
        computed.as_ref().and_then(|c| c.width).filter(|w| *w >= 4.0).unwrap_or(CAP.x).min(64.0),
        computed.as_ref().and_then(|c| c.height).filter(|h| *h >= 4.0).unwrap_or(CAP.y).min(96.0),
    )
}

/// The cap's size on `fader`: taller on a long one, as [`cap_size`] says where the theme does.
fn cap_on(fader: Rect) -> Vec2 {
    let size = cap_size();
    if size != CAP {
        return size;
    }
    let long = ((fader.height() - 100.0) / 100.0).clamp(0.0, 1.0);
    Vec2::new(size.x + 2.0 * long, size.y + 18.0 * long).round()
}

/// The widths of the meter, the scale and the fader in `full` points of a strip.
fn level_widths(full: f32, tall: bool) -> [f32; 3] {
    if !tall {
        [METER_WIDTH, SCALE_WIDTH, FADER_COLUMN]
    } else if full < 96.0 {
        [16.0, 16.0, 28.0]
    } else {
        [18.0, 18.0, 40.0]
    }
}

/// The device list's least height in a tall strip with `rest` points for it and the fader: its
/// heading and three rows, and a fourth once the fader is long enough to work with.
fn tall_list(rest: f32) -> f32 {
    let three = SECTION + 3.0 * TALL_DEVICE_ROW;
    three + (rest - three - UNDER_DEVICES - 180.0).clamp(0.0, TALL_DEVICE_ROW)
}

/// The fader rail's thickness: `fader-rail { width }` in the theme, else 5 points.
#[cfg(test)]
pub(crate) fn rail_width() -> f32 {
    rail_width_of(&crate::kit::element::FADER_RAIL.enter())
}

/// The thickness of `el`, a `fader-rail` already entered: `fader-rail { width }` in the theme,
/// else 5 points. A fader enters one rail element for both its thickness and its artwork's color.
fn rail_width_of(el: &crate::kit::element::Entered) -> f32 {
    el.style().and_then(|c| c.width).filter(|w| *w >= 1.0).unwrap_or(5.0).min(32.0)
}
const LEAST_FADER: f32 = 48.0;
const TALLEST_FADER_WITH_DEVICES: f32 = 280.0;

/// The mixer heights at which each part appears (`docs/design/components.md` › Height steps).
pub const FADER_AT: f32 = 96.0;
pub const PAN_AT: f32 = 122.0;
pub const SENDS_AT: f32 = 148.0;
pub const NAME_AT: f32 = 166.0;
pub const OUTPUT_AT: f32 = 192.0;
pub const DEVICES_AT: f32 = 260.0;
/// The height the I/O section appears at (while it is shown): as soon as the name row, and with
/// it Main's I/O button, shows. Lower than the section whole and a fader, the section scrolls
/// ([`io_scroll`]) and the fader shrinks; the I/O button grows the mixer to have room for both.
pub const IO_AT: f32 = NAME_AT;
/// The gap under the I/O section.
const UNDER_IO: f32 = 4.0;
/// The A/B/off button beside a track's pan, in points.
const ASSIGN_WIDTH: f32 = 20.0;

/// Where each part of a strip goes, as the strip's box tree lays them out (#1453); a part the
/// strip's height has no room for, or the sheet hides, is `None`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// The band of the track's color down the strip's left edge (`track-color`).
    pub band: Option<Rect>,
    pub name: Option<Rect>,
    /// The I/O section under the name, while the I/O button shows it and the strip is tall
    /// enough ([`IO_AT`]).
    pub io: Option<Rect>,
    /// Where the track's audio goes: "→" and the output dropdown.
    pub output: Option<Rect>,
    /// The audio tracking's block, on a track that holds audio: the caption, the source
    /// ("No input", a channel or a pair of the input device) and the three monitor buttons.
    pub audio_caption: Option<Rect>,
    pub audio_source: Option<Rect>,
    pub audio_monitor: Option<Rect>,
    /// The monitor buttons In, Auto and Off in [`Layout::audio_monitor`].
    pub monitor_buttons: [Option<Rect>; 3],
    pub devices: Option<Rect>,
    /// The line between the device list and the controls under it: dragged, it shares the
    /// strip's height between them (`divider#mixer-divider`).
    pub divider: Option<Rect>,
    pub sends: Option<Rect>,
    /// The room of the sends on a tall strip that has none.
    pub no_sends: Option<Rect>,
    pub pan: Option<Rect>,
    /// Main's A–B crossfader.
    pub crossfader: Option<Rect>,
    /// A track's A/B/off assign button.
    pub assign: Option<Rect>,
    /// The dB value over the fader.
    pub readout: Option<Rect>,
    pub fader: Option<Rect>,
    /// The scale beside the fader (`fader-scale`).
    pub scale: Option<Rect>,
    pub meter: Option<Rect>,
    /// The volume as a value across the strip, at heights too small for the fader.
    pub compact: Option<Rect>,
    /// The row of the track-on switch and the toggles (`group#mixer-buttons`).
    pub toggles: Rect,
    /// The track-on switch with the track's number, a part of its own (#995).
    pub track_on: Option<Rect>,
    /// Solo, cue and arm, in `mixer-toggles`.
    pub solo: Option<Rect>,
    pub cue: Option<Rect>,
    pub arm: Option<Rect>,
    /// Main's metronome, where a track has its track-on switch.
    pub metronome: Option<Rect>,
    /// The strip is tall enough for its sections: Inserts, Sends, and larger controls.
    pub tall: bool,
}

/// What every strip of the mixer lays itself out by, besides its own track.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shared {
    /// Some strip holds the input's block, so every strip keeps its room from [`INPUT_AT`] up and
    /// the controls stay in line across the mixer (an empty space where a track has no input).
    pub reserve_input: bool,
    /// The fader's height the divider under the device lists was dragged to; 0 is automatic.
    pub fader: f32,
    /// The I/O button over Main's strip shows the strips' I/O sections ([`crate::session::mixer_io`]).
    pub io: bool,
    /// The Inserts and the Sends are left out (the mixer's menu in the status bar): the fader has
    /// their room.
    pub no_inserts: bool,
    pub no_sends: bool,
    /// A header over the strip names it (the Arrangement view's mixer): the strip has no name row,
    /// and its other parts have that room.
    pub named_above: bool,
}

/// What a strip is laid out under: on its own (under `html` and `body`, as in tests), as the
/// strip it paints as, entered, or in an element it is not entered under (Main's, in the Launcher).
#[derive(Clone, Copy)]
pub enum Host<'a> {
    Alone,
    Strip(&'a crate::kit::element::Entered),
    In(&'a crate::kit::element::Entered),
}

/// What kind of strip is laid out: a track's, and whether it can be armed, or Main's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strip {
    Track { armable: bool },
    Main,
}

/// Adds `section` to the rectangles where the wheel scrolls what is under it rather than the
/// session view (`areas`), when the I/O section is lower than its rows and so scrolls itself;
/// over a section that shows all its rows the wheel still scrolls the view.
pub fn io_scroll_area(areas: &mut Vec<Rect>, section: Rect) {
    if io_scroll_most(section.height()) > 0.0 {
        areas.push(section);
    }
}

/// Where the whole I/O section goes for the `section` a strip's layout gives it: as tall as the
/// section, moved up by `scroll` while `section` is lower (the mixer too low for it and the
/// fader). A wheel or a drag over the section scrolls it; `scroll` is shared by every strip, so
/// the sections stay in line.
pub fn io_scroll(ui: &Ui, section: Rect, id: Id, scroll: &mut f32) -> Rect {
    let whole = crate::session::mixer_io::HEIGHT;
    let most = io_scroll_most(section.height());
    if most > 0.0 {
        let response = ui.interact(section.intersect(ui.clip_rect()), id.with("io-scroll"), egui::Sense::drag());
        let mut delta = -response.drag_delta().y;
        if ui.rect_contains_pointer(section) {
            delta -= ui.input(|input| input.smooth_scroll_delta.y);
        }
        *scroll += delta;
    }
    *scroll = scroll.clamp(0.0, most);
    Rect::from_min_size(section.min - Vec2::new(0.0, *scroll), Vec2::new(section.width(), whole))
}

/// How far a section `shown` points tall scrolls: what it hides of the whole section.
pub fn io_scroll_most(shown: f32) -> f32 {
    (crate::session::mixer_io::HEIGHT - shown).max(0.0)
}

/// The parts of a strip filling `rect` (the column's width, the mixer's height). A strip without
/// sends leaves its footer empty; an audio track's strip holds the input's block above the
/// toggles from [`INPUT_AT`] up.
pub fn layout(rect: Rect, has_sends: bool, can_hear_input: bool) -> Layout {
    layout_shared(rect, has_sends, can_hear_input, Shared::default())
}

/// [`layout`], with what the mixer's strips share: the input block's room and the divider.
pub fn layout_shared(rect: Rect, has_sends: bool, can_hear_input: bool, shared: Shared) -> Layout {
    layout_in(Host::Alone, rect, has_sends, can_hear_input, shared, Strip::Track { armable: true })
}

pub fn layout_main(rect: Rect, shared: Shared) -> Layout {
    layout_in(Host::Alone, rect, false, false, shared, Strip::Main)
}

/// The parts of a strip, as `el` (the strip, entered) lays them out under the sheet: the app says
/// which parts the strip's height has room for and how big each is, as the native layout had them
/// (`docs/design/components.md` › Height steps), and the sheet places them. Every strip of one
/// kind shares the one layout ([`crate::kit::native_css::row::Bar::kind_of`]).
pub fn layout_in(
    host: Host<'_>,
    rect: Rect,
    has_sends: bool,
    can_hear_input: bool,
    shared: Shared,
    strip: Strip,
) -> Layout {
    use crate::kit::native_css::row::{self, Bar, Item};
    let _work_trace = crate::kit::frame_trace::WorkSpan::new("mixer layout");
    let main = strip == Strip::Main;
    let mut bar = match host {
        Host::Alone => Bar::strip("mixer", rect.size()),
        Host::Strip(el) => Bar::kind_of(el, rect.size()),
        Host::In(parent) => Bar::under(parent, "mixer", rect.size()),
    };
    if main {
        bar = bar.attribute("kind", "main");
    }
    // The room the strip's own border and padding take, as the layout gives it.
    let insets = row::insets(&bar).unwrap_or([0.0; 4]);
    let narrow = rect.width() - insets[1] - insets[3] <= theme::SCENE_COLUMN;
    bar = bar.flag("narrow", narrow);
    let inner = row::inset(rect, insets).shrink(PAD);
    let height = rect.height() - insets[0] - insets[2];
    let rack = height >= RACK_AT + if shared.io { crate::session::mixer_io::HEIGHT } else { 0.0 };
    let button_height = if rack { TALL_BUTTONS } else { theme::TOGGLE };
    let readout_height = if rack { TALL_READOUT } else { READOUT };
    let name_height = if rack { TALL_NAME } else { NAME };
    let output_height = if rack { TALL_OUTPUT } else { OUTPUT };
    // A tall strip never loses its Inserts heading, which says how many devices there are.
    let least_list = if rack { SECTION + TALL_DEVICE_ROW } else { DEVICE_ROW };
    let footer = height >= SENDS_AT && !rack && !shared.no_sends;
    let send_rack = rack && !shared.no_sends;
    let pan_extra = if rack { TALL_PAN - theme::KNOB } else { 0.0 };
    // The meter, the scale and the fader spread over a tall strip, where they fit.
    let spread = rack && inner.width() >= 70.0;
    bar = bar.flag("tall", spread);
    // The I/O section takes the audio block's place (its source and monitoring are in it).
    let io = shared.io && height >= IO_AT;
    let input = !io && (can_hear_input || shared.reserve_input) && height >= INPUT_AT;
    let compact = height < FADER_AT;
    // The room above the toggles and the input's block, from the strip's top.
    let bottom = inner.bottom()
        - if footer { SEND_HEIGHT + SEND_GAP } else { 0.0 }
        - button_height
        - ABOVE_TOGGLES
        - if input { AUDIO_MONITOR + UNDER_AUDIO + AUDIO_LIST + UNDER_AUDIO + AUDIO_CAPTION } else { 0.0 };
    let name = !compact && !shared.named_above && height >= NAME_AT;
    let output = !compact && height >= OUTPUT_AT;
    let pan = !compact && height >= PAN_AT;
    // The name uses the bottom padding, reserving NAME + UNDER_NAME - PAD points.
    let top = inner.top()
        + if name { name_height + UNDER_NAME - PAD } else { 0.0 }
        + if output { output_height + UNDER_OUTPUT } else { 0.0 }
        + if io { crate::session::mixer_io::HEIGHT + UNDER_IO } else { 0.0 };
    let fixed = pan_extra
        + if send_rack { SEND_RACK + SEND_GAP } else { 0.0 }
        + readout_height
        + UNDER_READOUT
        + if pan { KNOB_ROW } else { 0.0 };
    let rest = (bottom - top - fixed).max(0.0);
    // Devices, pan and fader align across tracks, returns and Main, including the send footer.
    let (devices, fader) = if !compact && height >= DEVICES_AT && !shared.no_inserts {
        let fader = if shared.fader > 0.0 {
            // The divider's height, as long as one device row still shows over it.
            shared.fader.clamp(LEAST_FADER, (rest - least_list - UNDER_DEVICES).max(LEAST_FADER))
        } else {
            let least = if rack { tall_list(rest) } else { LEAST_DEVICES * DEVICE_ROW };
            (rest - least - UNDER_DEVICES).clamp(LEAST_FADER, TALLEST_FADER_WITH_DEVICES)
        };
        let list = rest - fader - UNDER_DEVICES;
        if list >= least_list { (Some(list), fader) } else { (None, rest) }
    } else {
        (None, rest)
    };
    let full = inner.width();
    let small = if matches!(strip, Strip::Track { armable: true }) { (full - 6.0) / 5.0 } else { (full - 4.0) / 4.0 };
    let part = Item::part;
    let mut tree = row::Tree::default();
    let mut add = |item: Item, slot: Slot| tree.add(item, slot);
    add(part("track-color", "mixer-color").width(COLOR_BAND), Slot::Band);
    let body = add(part("group", "mixer-body"), Slot::None);
    if name {
        add(part("track-name", "mixer-name").height(name_height).in_group(body), Slot::Name);
    }
    if output && !rack {
        add(part("group", "mixer-output").height(OUTPUT).in_group(body), Slot::Output);
    }
    if io {
        add(part("group", "mixer-io").height(crate::session::mixer_io::HEIGHT).in_group(body), Slot::Io);
    }
    if compact {
        if main {
            // Main's meter stands at the top of a strip too low for its fader.
            let tall =
                (height - PAD - if footer { SEND_HEIGHT + SEND_GAP } else { 0.0 } - theme::TOGGLE - 2.0 * PAD).max(0.0);
            add(part("meter", "mixer-meter").width(METER_WIDTH).height(tall).in_group(body), Slot::Meter);
        } else {
            let tall = COMPACT.min(bottom - inner.top()).max(0.0);
            if tall > 0.0 {
                add(part("value", "mixer-compact-volume").height(tall).in_group(body), Slot::Compact);
            }
        }
    } else {
        if let Some(list) = devices {
            add(part("device-list", "mixer-devices").height(list).in_group(body), Slot::Devices);
        }
        if send_rack && (devices.is_some() || shared.no_inserts) {
            add(part("group", "mixer-sends").height(SEND_RACK).in_group(body), Slot::Sends);
        }
        if devices.is_some() {
            add(part("divider", "mixer-divider").height(UNDER_DEVICES + 2.0).in_group(body), Slot::Divider);
        }
        if rack && output {
            add(part("group", "mixer-output").height(output_height).in_group(body), Slot::Output);
        }
        if pan {
            add(part("pan", "mixer-pan").height(theme::KNOB + pan_extra).in_group(body), Slot::Pan);
        }
        // The dB value over the fader, as wide as its column: drawn and taking the pointer there.
        add(
            part("value", "mixer-volume-readout")
                .width(((full - 3.0) / 2.0).clamp(FADER_COLUMN, if rack { 80.0 } else { 50.0 }))
                .height(readout_height)
                .in_group(body),
            Slot::Readout,
        );
        // The fader's length is its content size: the row of the fader, its scale and the meter
        // takes the room the other parts leave.
        let level = add(part("group", "mixer-level").in_group(body), Slot::None);
        let [meter_width, scale_width, fader_width] = level_widths(full, spread);
        add(part("fader-scale", "mixer-volume-scale").width(scale_width).in_group(level), Slot::Scale);
        add(part("fader", "mixer-volume").width(fader_width).height(fader).in_group(level), Slot::Fader);
        add(part("meter", "mixer-meter").width(meter_width).in_group(level), Slot::Meter);
    }
    if input {
        let block = add(part("group", "mixer-input").in_group(body), Slot::Input);
        add(part("label", "mixer-input-caption").height(AUDIO_CAPTION).in_group(block), Slot::Caption);
        add(part("dropdown", "mixer-input").height(AUDIO_LIST).in_group(block), Slot::Source);
        let monitor = add(part("group", "mixer-monitor").height(AUDIO_MONITOR).in_group(block), Slot::Monitor);
        for (index, kind) in ["mixer-monitor-in", "mixer-monitor-auto", "mixer-monitor-off"].into_iter().enumerate() {
            add(part("button", kind).in_group(monitor), Slot::MonitorButton(index));
        }
    }
    let buttons = add(part("group", "mixer-buttons").in_group(body), Slot::Toggles);
    if main {
        add(
            part("button", "main-metronome").width(28.0_f32.min(full)).height(button_height).in_group(buttons),
            Slot::Metronome,
        );
    } else {
        add(part("button", "track-on").height(button_height).in_group(buttons), Slot::TrackOn);
        let toggles = add(part("mixer-toggles", "mixer-toggles").in_group(buttons), Slot::None);
        add(part("button", "solo").width(small).height(button_height).in_group(toggles), Slot::Solo);
        add(part("button", "cue").width(small).height(button_height).in_group(toggles), Slot::Cue);
        if matches!(strip, Strip::Track { armable: true }) {
            add(part("button", "arm").width(small).height(button_height).in_group(toggles), Slot::Arm);
        }
    }
    if footer {
        add(part("group", "mixer-sends").height(SEND_HEIGHT).in_group(body), Slot::Sends);
    }
    let mut parts = Layout {
        band: None,
        name: None,
        io: None,
        output: None,
        audio_caption: None,
        audio_source: None,
        audio_monitor: None,
        monitor_buttons: [None; 3],
        devices: None,
        divider: None,
        sends: None,
        no_sends: None,
        pan: None,
        crossfader: None,
        assign: None,
        readout: None,
        fader: None,
        scale: None,
        meter: None,
        compact: None,
        toggles: Rect::NOTHING,
        track_on: None,
        solo: None,
        cue: None,
        arm: None,
        metronome: None,
        tall: rack,
    };
    for (slot, at) in tree.lay_out(&bar, rect.min) {
        match slot {
            Slot::None | Slot::Input => {}
            Slot::Band => parts.band = at,
            Slot::Name => parts.name = at,
            Slot::Output => parts.output = at,
            Slot::Io => parts.io = at,
            Slot::Caption => parts.audio_caption = at,
            Slot::Source => parts.audio_source = at,
            Slot::Monitor => parts.audio_monitor = at,
            Slot::MonitorButton(button) => {
                if let Some(place) = parts.monitor_buttons.get_mut(button) {
                    *place = at;
                }
            }
            Slot::Devices => parts.devices = at,
            Slot::Divider => parts.divider = at,
            Slot::Pan => parts.pan = at,
            Slot::Readout => parts.readout = at,
            Slot::Scale => parts.scale = at,
            Slot::Fader => parts.fader = at,
            Slot::Meter => parts.meter = at,
            Slot::Compact => parts.compact = at,
            Slot::Toggles => parts.toggles = at.unwrap_or(Rect::NOTHING),
            Slot::TrackOn => parts.track_on = at,
            Slot::Solo => parts.solo = at,
            Slot::Cue => parts.cue = at,
            Slot::Arm => parts.arm = at,
            Slot::Metronome => parts.metronome = at,
            Slot::Sends if has_sends => parts.sends = at,
            Slot::Sends => parts.no_sends = at,
        }
    }
    // The crossfader shares Main's toggle row with its metronome; a track's assign shares its
    // pan row's right end. Both are inside rows the strip already has, so no height step moves.
    if main {
        parts.crossfader = parts.metronome.map(|m| {
            Rect::from_min_max(Pos2::new(m.right() + 2.0, m.top()), Pos2::new(parts.toggles.right(), m.bottom()))
        });
    } else {
        parts.assign = parts.pan.map(|p| {
            if rack {
                // In the corner over the pan's R, clear of its knob.
                let width = ASSIGN_WIDTH.min((p.width() - TALL_PAN) / 2.0).max(8.0);
                Rect::from_min_size(Pos2::new(p.right() - width, p.top()), Vec2::new(width, 14.0))
            } else {
                Rect::from_min_max(Pos2::new((p.right() - ASSIGN_WIDTH).max(p.left() + 8.0), p.top()), p.max)
            }
        });
    }
    // A strip with no input of its own keeps the block's room, empty: nothing in it is drawn.
    if !can_hear_input {
        parts.audio_caption = None;
        parts.audio_source = None;
        parts.audio_monitor = None;
        parts.monitor_buttons = [None; 3];
    }
    parts
}

/// Which part of [`Layout`] an item of the strip's tree is.
#[derive(Clone, Copy)]
enum Slot {
    None,
    Band,
    Name,
    Output,
    Io,
    Input,
    Caption,
    Source,
    Monitor,
    MonitorButton(usize),
    Devices,
    Divider,
    Pan,
    Readout,
    Scale,
    Fader,
    Meter,
    Compact,
    Toggles,
    TrackOn,
    Solo,
    Cue,
    Arm,
    Metronome,
    Sends,
}

/// One column's strip in `rect`: what [`layout`] gives this height, drawn with `painter` (clipped
/// to the mixer), the meter included. `groups` are the group tracks the output can name.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    column: &Column,
    ports: &crate::session::mixer_io::Ports<'_>,
    track_number: usize,
    state: &mut SessionViewState,
    id: Id,
    actions: &mut Vec<Action>,
) -> egui::Response {
    if column.folder {
        return ui.interact(rect.intersect(painter.clip_rect()), id.with("folder"), Sense::hover());
    }
    let _work_trace = crate::kit::frame_trace::WorkSpan::new("mixer strip");
    let clipped_painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let painter = &clipped_painter;
    let strip_id = format!("track-{}", column.track.0);
    let style_class = crate::kit::element::MIXER
        .id(&strip_id)
        .color(egui::Color32::from_rgb(column.color.0, column.color.1, column.color.2))
        .attr(Selected, state.selected == Some(column.track))
        .attr(Muted, column.mute)
        .enter();
    // Keep the strip neutral so its name and edge carry the track color.
    let tint = style_class.background_or(crate::kit::style_class::surface_or(style_class.background()));
    let strip = ui.interact(rect.intersect(painter.clip_rect()), id.with("strip"), Sense::click_and_drag());
    if !crate::kit::skin::paint_in_view(
        painter,
        rect,
        "track.body",
        crate::kit::skin::State::response(&strip, state.selected == Some(column.track)),
        style_class.own_color_or(tint),
    ) {
        painter.rect_filled(rect, 0.0, tint);
    }
    crate::kit::liquid::paint(painter, rect, &style_class, tint, crate::kit::liquid::Surface::Track);
    style_class.paint_background(painter, rect, 0.0);
    // Its border, and its controls in its content box, inside its border and padding (#1336): the
    // strip's box tree is laid out in its whole box, which holds that border and padding.
    let whole = rect;
    let rect = style_class.paint_border(painter, rect);
    // The strip's own background, under its controls: a double-click shows the track's devices.
    strip
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, format!("{} channel strip", column.name)));
    if strip.double_clicked() {
        state.open_devices = Some(column.track);
    }
    // A click on the strip selects its track, a return's too; a slot selected on that track stays.
    // With Ctrl or Shift the column does it, as on its header.
    if strip.clicked() && !ui.input(|i| i.modifiers.command || i.modifiers.shift) {
        state.selected = Some(column.track);
        state.selected_tracks = vec![column.track];
        state.selected_scenes.clear();
        state.devices_clicked = true;
        if state.selected_slot.is_some_and(|(track, _)| track != column.track) {
            state.selected_slot = None;
        }
    }
    // The track's color down the left edge, at every height; a click opens the palette.
    let shared = state.strips_shared();
    let kind = Strip::Track { armable: column.armable };
    let parts = layout_in(Host::Strip(&style_class), whole, !column.sends.is_empty(), column.plays_audio, shared, kind);
    if let Some(band) = parts.band {
        if whole.height() < RACK_AT {
            painter.rect_filled(band, 0.0, color_picker::fill(column.color, column.mute));
        }
        let band_hit = band.intersect(painter.clip_rect());
        if band_hit.is_positive() {
            let color_id = id.with("strip-color");
            color_picker::area(ui, band_hit, color_id, column.track, &column.name, column.color, actions);
        }
    }
    section_lines(painter, whole, &parts);
    if let Some(name) = parts.name {
        name_row(ui, painter, name, column, id, state.selected == Some(column.track));
    }
    if let Some(row) = parts.output {
        output_row(ui, painter, row, column, ports, id, actions);
    }
    if let Some(section) = parts.io {
        io_scroll_area(&mut state.scroll_areas, section);
        let whole = io_scroll(ui, section, id, &mut state.io_scroll);
        let painter = painter.with_clip_rect(section.intersect(painter.clip_rect()));
        crate::session::mixer_io::show_track(ui, &painter, whole, column, ports, id, actions);
    }
    if let Some(caption) = parts.audio_caption
        && let Some(row) = parts.audio_source
    {
        audio_block(ui, painter, caption, row, parts.monitor_buttons, column, ports.input_channels, id, actions);
    }
    if let Some(list) = parts.devices {
        let of = (column.track, column.name.as_str());
        device_list(ui, painter, list, parts.tall, of, &column.devices, state, id, actions);
        if let (Some(fader), Some(line)) = (parts.fader, parts.divider) {
            divider(ui, painter, rect, line, fader.height(), state);
        }
    }
    if let Some(at) = parts.no_sends {
        if parts.tall {
            sends_heading(ui, painter, at, column, ports, id, actions);
        } else {
            add_send_button(ui, painter, at, column, ports, id, actions);
        }
    }
    // Sends first, so a dragged send's level can stand where the pan's value is.
    let sending = parts.sends.and_then(|row| send_knobs(ui, painter, row, column, ports, state, id, actions));
    if let Some(row) = parts.pan {
        pan_row(ui, painter, row, column, sending, state, id, actions);
    }
    if let (Some(rect), Some(row)) = (parts.assign, parts.pan) {
        assign_button(ui, painter, (rect, row), column, id, actions);
    }
    if let Some(fader) = parts.fader {
        let readout = parts.readout.unwrap_or(Rect::NOTHING);
        fader_column(ui, painter, readout, fader, parts.scale, column, state, id, actions);
    }
    if let Some(compact) = parts.compact {
        compact_volume(ui, painter, compact, column, state, id, actions);
    }
    if let Some(at) = parts.meter {
        let level = state.meters.track(column.track);
        let source = (meter::Source::Track(column.track), "mixer");
        if let Some(inks) = meter::show(ui, painter, at, &column.name, source, &level, actions) {
            peak_value(painter, parts.readout, level.peak, inks);
        }
    }
    toggles(ui, painter, &parts, column, track_number, id, actions);
    strip
}

/// The line under a strip's device list: dragged down, the lists grow and the controls under them
/// get lower in every strip at once; double-clicked, the split is automatic again.
fn divider(ui: &Ui, painter: &egui::Painter, strip: Rect, rect: Rect, fader: f32, state: &mut SessionViewState) {
    // The drag area and its highlight follow where the theme places it, inside the strip.
    let rect = rect.intersect(strip);
    if !rect.is_positive() {
        return;
    }
    let line = rect.center().y;
    let divider = crate::kit::divider::show(
        ui,
        crate::kit::divider::Divider {
            name: "mixer-divider",
            key: Id::unique(("strip-divider", strip.left() as i32)),
            strip: rect.intersect(painter.clip_rect()),
            across: false,
            label: "Device list and controls divider",
            size: fader,
            // Down makes the controls lower and the list taller.
            grows_forward: false,
            bounds: (LEAST_FADER, strip.height().max(LEAST_FADER)),
            closed: false,
        },
    );
    let response = &divider.response;
    if response.double_clicked() {
        state.strip_fader_dragged = None;
        state.strip_fader = 0.0;
    } else if let Some(size) = divider.size {
        state.strip_fader_dragged = Some(size);
    } else if response.drag_stopped_by(egui::PointerButton::Primary) && state.strip_fader_dragged.take().is_some() {
        state.strip_fader = fader.round();
    }
    if response.hovered() || response.dragged() {
        painter.hline(rect.x_range(), line, egui::Stroke::new(2.0, divider.style.color()));
    }
}

/// The lines between a tall strip's sections, across `strip`.
pub(super) fn section_lines(painter: &egui::Painter, strip: Rect, parts: &Layout) {
    if !parts.tall {
        return;
    }
    let ink = crate::kit::element::SEPARATOR.attribute("kind", "column").look().color();
    let toggles = Some(parts.toggles).filter(|row| row.is_positive());
    for part in [parts.sends.or(parts.no_sends), parts.output, parts.pan, parts.readout, toggles].into_iter().flatten()
    {
        painter.hline(strip.x_range(), part.top().round() - 2.5, theme::hairline(ink));
    }
}

/// What a section's heading was asked this frame.
#[derive(Default)]
struct Heading {
    /// Where the title is, between the buttons.
    title: Option<Rect>,
    switched: bool,
    menu: Option<egui::Response>,
    add: Option<egui::Response>,
}

/// The heading of a strip's section, Inserts or Sends: a power switch lit while `power` says so,
/// the title, a triangle that opens the section's menu and a plus that adds to it. Each control is
/// there only with its name for screen readers, so nothing is drawn that does nothing. While `more`
/// of the section's rows have no room, the menu's button says so ("+3") in place of its triangle.
fn heading(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    title: &str,
    id: Id,
    power: Option<(bool, String)>,
    (menu, more, add): (Option<String>, usize, Option<String>),
) -> Heading {
    let list = crate::kit::element::DEVICE_LIST.look();
    let ink = crate::kit::element::value_ink();
    let hint = crate::kit::element::hint_ink();
    painter.rect_filled(rect, 0.0, list.background());
    painter.hline(rect.x_range(), rect.bottom() - 0.5, theme::hairline(motion::mix(list.background(), ink, 0.18)));
    let mut asked = Heading::default();
    let mut text = Rect::from_min_max(rect.min + Vec2::new(4.0, 0.0), rect.max);
    // A return's strip is narrow: its controls stand closer, so the title keeps its room.
    let (tight, size) = if rect.width() < 80.0 { (2.0, 10.0) } else { (0.0, 11.0) };
    let button = |at: Rect, part: &str, label: String| {
        let at = at.intersect(painter.clip_rect());
        at.is_positive().then(|| widgets::button_area(ui, at, id.with(part), label.clone()).on_hover_text(label))
    };
    let shade = |response: &Option<egui::Response>, ink| {
        motion::mix(ink, list.color(), if response.as_ref().is_some_and(egui::Response::hovered) { 0.5 } else { 0.0 })
    };
    let quiet = !(power.is_some() || menu.is_some() || add.is_some());
    if let Some((on, label)) = power {
        let at = Rect::from_min_size(rect.min, Vec2::new(16.0 - tight, rect.height()));
        let response = button(at, "power", label);
        let mark = Rect::from_center_size(at.center(), Vec2::splat(11.0));
        let ink = shade(&response, if on { list.accent() } else { hint });
        crate::detail::detail_view::paint_power(painter, mark, ink);
        asked.switched = response.is_some_and(|r| r.clicked());
        text.min.x = at.right() + 1.0;
    }
    let mut right = rect.right();
    if let Some(label) = add {
        let at = Rect::from_min_max(Pos2::new(right - 14.0 + tight, rect.top()), Pos2::new(right, rect.bottom()));
        let response = button(at, "add", label);
        let stroke = egui::Stroke::new(1.4, shade(&response, ink));
        let center = at.center();
        painter.hline(egui::Rangef::new(center.x - 4.0, center.x + 4.0), center.y, stroke);
        painter.vline(center.x, egui::Rangef::new(center.y - 4.0, center.y + 4.0), stroke);
        asked.add = response;
        right = at.left();
    }
    if let Some(label) = menu {
        let width = if more > 0 { 19.0 } else { 12.0 - tight };
        let at = Rect::from_min_max(Pos2::new(right - width, rect.top()), Pos2::new(right, rect.bottom()));
        let response = button(at, "menu", label);
        if more > 0 {
            let chip = Rect::from_center_size(at.center(), Vec2::new(width - 1.0, 13.0));
            painter.rect_filled(chip, 3.0, shade(&response, list.accent()));
            let on = theme::text_on(list.accent());
            let text = format!("+{}", more.min(99));
            widgets::text_in(painter, chip, Align2::CENTER_CENTER, &text, theme::mono_font(9.0), on);
        } else {
            triangle(painter, at.center(), shade(&response, ink));
        }
        asked.menu = response;
        right = at.left();
    }
    text.max.x = right;
    asked.title = Some(text);
    let ink = if quiet { hint } else { ink };
    let size = if more > 0 && rect.width() < 80.0 { 9.0 } else { size };
    widgets::text_in(painter, text, Align2::LEFT_CENTER, title, theme::ui_font(size), ink);
    asked
}

/// The filled triangle of a control that opens a menu.
fn triangle(painter: &egui::Painter, center: Pos2, ink: egui::Color32) {
    let corners = [Vec2::new(-3.5, -1.5), Vec2::new(3.5, -1.5), Vec2::new(0.0, 2.5)].map(|d| center + d).to_vec();
    painter.add(egui::Shape::convex_polygon(corners, ink, egui::Stroke::NONE));
}

/// The Sends section's heading over `rect`'s sends: its plus opens the list of what the track can
/// send to, and its menu takes all of the track's sends before or after the fader. An FX track has
/// no sends, so its heading is only the title.
fn sends_heading(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    column: &Column,
    ports: &crate::session::mixer_io::Ports<'_>,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let row = Rect::from_min_size(rect.min, Vec2::new(rect.width(), SECTION.min(rect.height())));
    let name = &column.name;
    let sends = !column.sends.is_empty();
    let menu = sends.then(|| format!("Sends menu of {name}"));
    let add = (column.kind != ColumnKind::Return).then(|| format!("Add a send to {name}"));
    let asked = heading(ui, painter, row, "Sends", id.with("sends-heading"), None, (menu, 0, add));
    if let Some(add) = asked.add {
        send_list_on(&add, column, ports, actions);
    }
    let Some(response) = asked.menu else { return };
    egui::Popup::menu(&response).show(|ui| {
        for (label, mode, pre) in [("All before the fader", "pre", true), ("All after the fader", "post", false)] {
            let on = column.sends.iter().all(|send| send.pre_fader == pre);
            if crate::kit::menu::item(ui, label, on).clicked() {
                for send in column.sends.iter().filter(|send| send.pre_fader != pre) {
                    actions.push(Action::new(
                        "track.setSendMode",
                        json!({ "track": column.track.0, "return": send.target.0, "mode": mode }),
                    ));
                }
                ui.close();
            }
        }
    });
}

/// Opens the list of what `column`'s track can send to under `button`, when it is clicked.
fn send_list_on(
    button: &egui::Response,
    column: &Column,
    ports: &crate::session::mixer_io::Ports<'_>,
    actions: &mut Vec<Action>,
) {
    egui::Popup::menu(button).show(|ui| {
        ui.set_min_width(140.0);
        let of = crate::interaction::outputs::SendsOf {
            track: column.track,
            sends: &column.sends,
            selection: ports.selection,
        };
        crate::interaction::outputs::send_list(ui, &of, ports.send_targets, actions);
    });
}

/// In a strip too low for the section's heading, on a track with no sends: where to add one.
fn add_send_button(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    column: &Column,
    ports: &crate::session::mixer_io::Ports<'_>,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let at = rect.intersect(painter.clip_rect());
    if column.kind == ColumnKind::Return || !at.is_positive() {
        return;
    }
    let label = format!("Add a send to {}", column.name);
    let response = widgets::button_area(ui, at, id.with("add-send"), &label).on_hover_text(label);
    let hover = widgets::hover(ui, &response);
    let ink = motion::mix(crate::kit::element::hint_ink(), crate::kit::element::value_ink(), hover);
    let font = theme::ui_font(theme::TEXT_SMALL);
    widgets::text_in(painter, rect, Align2::CENTER_CENTER, "+ Send", font, ink);
    send_list_on(&response, column, ports, actions);
}

/// Picks a track's device as a click on its row does, and opens the detail area on it.
fn pick_device(state: &mut SessionViewState, track: TrackId, index: usize, (add, run): (bool, bool)) {
    state.selected = Some(track);
    if !state.selected_tracks.contains(&track) {
        state.selected_tracks = vec![track];
    }
    state.selected_slot = None;
    state.selected_scenes.clear();
    state.shown_device = Some((track, index));
    state.open_detail = true;
    state.device_event = Some(crate::session::session_view::DeviceEvent::Pick { track, index, add, run });
}

/// The Inserts section's heading: its switch turns every device off, and back on those it turned
/// off; its menu does the same and shows the chain; its plus opens quick add for the track.
#[allow(clippy::too_many_arguments)]
fn inserts_heading(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    (track, name): (TrackId, &str),
    (devices, more): (&[crate::interaction::grid::StripDevice], usize),
    state: &mut SessionViewState,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let on: Vec<usize> = devices.iter().filter(|d| d.enabled).map(|d| d.at).collect();
    let any = !on.is_empty();
    let label =
        if any { format!("Bypass every device on {name}") } else { format!("Turn the devices on {name} back on") };
    let power = (!devices.is_empty()).then_some((any, label));
    let menu = (!devices.is_empty()).then(|| match more {
        0 => format!("Inserts menu of {name}"),
        more => format!("Inserts menu of {name}, {more} more than fit"),
    });
    let add = Some(format!("Add a device to {name} from its strip"));
    let asked = heading(ui, painter, rect, "Inserts", id.with("inserts-heading"), power, (menu, more, add));
    // Dragged by the title, every device goes to the track it is let go on; Ctrl copies them, along
    // their own list too.
    if let Some(title) = asked.title.filter(|_| !devices.is_empty()) {
        let grip = ui.interact(title.intersect(painter.clip_rect()), id.with("inserts-drag"), Sense::drag());
        grip.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, format!("Inserts of {name}")));
        // A drag once the pointer has moved as one: a press alone carries nothing.
        let start = id.with("inserts-drag-started");
        let dragged = grip.dragged_by(egui::PointerButton::Primary) && ui.input(|i| i.pointer.is_decidedly_dragging());
        if dragged && !ui.data(|d| d.get_temp::<bool>(start).unwrap_or(false)) {
            crate::interaction::drop::start_chain_carry(ui.ctx(), track);
        }
        ui.data_mut(|d| {
            if dragged {
                d.insert_temp(start, true);
            } else {
                d.remove::<bool>(start);
            }
        });
    }
    if any && !asked.switched {
        // Devices are on again, by the switch or one by one: nothing is left to bring back.
        state.inserts_off.remove(&track);
    }
    let set = |devices: &[usize], enabled: bool| {
        Action::new("device.setEnabledMany", json!({ "track": track.0, "devices": devices, "enabled": enabled }))
    };
    let all: Vec<usize> = devices.iter().map(|d| d.at).collect();
    if asked.switched {
        if any {
            state.inserts_off.insert(track, on.clone());
            actions.push(set(&on, false));
        } else {
            // Those the switch turned off, the ones still there; else every one.
            let mut back = state.inserts_off.remove(&track).unwrap_or_default();
            back.retain(|at| all.contains(at));
            actions.push(set(if back.is_empty() { &all } else { &back }, true));
        }
    }
    if asked.add.is_some_and(|add| add.clicked()) {
        actions.push(Action::new("view.quickAdd", json!({ "track": track.0, "devices": true })));
    }
    let Some(response) = asked.menu else { return };
    let popup = egui::Popup::menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    popup.show(|ui| {
        const WIDTH: f32 = 180.0;
        ui.set_max_width(WIDTH);
        // Every device, the ones the strip has no room for too: its switch, and its name, which
        // shows it in the detail area.
        for (place, device) in devices.iter().enumerate() {
            let (row, _) = ui.allocate_exact_size(Vec2::new(WIDTH, 22.0), Sense::hover());
            let (power, body) = row.split_left_right_at_x(row.left() + 22.0);
            let part = |part| Id::unique(("inserts-menu", part, track.0, device.at));
            let verb = if device.enabled { "off" } else { "on" };
            let switch =
                widgets::button_area(ui, power, part("power"), format!("Turn {} {verb} in the menu", device.name));
            let show = widgets::button_area(ui, body, part("show"), format!("Show {} from the menu", device.name));
            let look = crate::kit::element::DEVICE_ROW.attr(crate::kit::element::Muted, !device.enabled).look();
            if switch.hovered() || show.hovered() {
                let hovered = crate::kit::element::DEVICE_ROW.pointer(true, false, false).enter().background();
                ui.painter().rect_filled(row, 3.0, hovered);
            }
            let dot = if device.enabled {
                crate::kit::element::DEVICE_LIST.look().accent()
            } else {
                crate::kit::element::hint_ink()
            };
            let mark = Rect::from_center_size(power.center(), Vec2::splat(11.0));
            crate::detail::detail_view::paint_power(ui.painter(), mark, dot);
            let font = theme::ui_font(theme::TEXT);
            let mut words = body;
            if state.number_inserts {
                let hint = crate::kit::element::hint_ink();
                words.min.x += number(ui.painter(), body, place + 1, devices.len(), hint);
            }
            widgets::text_in(ui.painter(), words, Align2::LEFT_CENTER, &device.name, font, look.color());
            if switch.clicked() {
                actions.push(set(&[device.at], !device.enabled));
            }
            if show.clicked() {
                pick_device(state, track, device.at, (false, false));
                ui.close();
            }
        }
        crate::kit::menu::separator(ui);
        if crate::kit::menu::command(ui, icons::DEVICES, "Show the devices", None, true).clicked() {
            state.open_devices = Some(track);
            ui.close();
        }
        if crate::kit::menu::command(ui, icons::POWER, "Turn all on", None, on.len() < all.len()).clicked() {
            actions.push(set(&all, true));
            ui.close();
        }
        if crate::kit::menu::command(ui, icons::POWER_OFF, "Turn all off", None, any).clicked() {
            actions.push(set(&all, false));
            ui.close();
        }
    });
}

fn name_row(ui: &Ui, painter: &egui::Painter, rect: Rect, column: &Column, id: Id, selected: bool) {
    let response = ui.interact(rect.intersect(painter.clip_rect()), id.with("strip-name"), Sense::hover());
    let track_id = format!("track-{}", column.track.0);
    let name_style = crate::kit::element::TRACK_NAME.id(&track_id).response(&response).attr(Selected, selected).enter();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{} strip", column.name)));
    // The name stands on the track's color, as in the column's header.
    let native_fill = color_picker::fill(column.color, column.mute);
    // An alpha material layers over the track color. An explicitly authored
    // transparent solid background can still remove that color completely.
    let fill = if name_style.style().is_some_and(|style| style.has_gradient() && style.background.a() == 0) {
        native_fill
    } else {
        name_style.background_or(native_fill)
    };
    if !crate::kit::skin::paint_in_view(
        painter,
        rect,
        "track.name",
        crate::kit::skin::State::response(&response, selected),
        name_style.own_color_or(fill),
    ) {
        painter.rect_filled(rect, 0.0, fill);
    }
    crate::kit::liquid::paint(painter, rect, &name_style, fill, crate::kit::liquid::Surface::Track);
    name_style.paint_background(painter, rect, 0.0);
    let text = rect.shrink2(Vec2::new(4.0, 0.0));
    widgets::text_in(
        painter,
        text,
        Align2::CENTER_CENTER,
        &column.name,
        theme::ui_font(if rect.height() >= TALL_NAME { 13.0 } else { theme::TEXT }),
        // Ink that reads on the fill, unless the sheet gives the name a color.
        name_style.color_or(theme::text_on(fill)),
    );
}

/// Where the track's audio goes: "→" and a dropdown of Main, the groups and the buses; picking one
/// runs `track.setOutput`.
fn output_row(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    column: &Column,
    ports: &crate::session::mixer_io::Ports<'_>,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let current = column.output_name.as_deref().unwrap_or("Main");
    let label = format!("{} strip output: {current}", column.name);
    painter.rect_filled(rect, 3.0, crate::kit::element::DEVICE_LIST.look().background());
    if rect.height() >= TALL_OUTPUT {
        // One box, all of it the dropdown.
        let response = widgets::button_area(ui, rect.intersect(painter.clip_rect()), id.with("strip-output"), label);
        let ink = crate::kit::element::value_ink();
        let edge = motion::mix(crate::kit::element::DEVICE_LIST.look().background(), ink, 0.18);
        painter.rect_stroke(rect, 3.0, theme::hairline(edge), egui::StrokeKind::Inside);
        widgets::dropdown(ui, painter, rect.shrink2(Vec2::new(2.0, 1.0)), &response, &format!("Out: {current}"));
        egui::Popup::menu(&response).show(|ui| {
            crate::interaction::outputs::output_list(ui, &column.output_of(ports.selection), ports.targets, actions);
        });
        return;
    }
    let arrow = Rect::from_min_size(rect.min, Vec2::new(ARROW + 11.0, rect.height()));
    let hint = crate::kit::element::hint_ink();
    widgets::text_in(painter, arrow, Align2::CENTER_CENTER, "Out:", theme::ui_font(theme::TEXT_SMALL), hint);
    let field = Rect::from_min_max(Pos2::new(arrow.right(), rect.top()), rect.max);
    let response = widgets::button_area(ui, field.intersect(painter.clip_rect()), id.with("strip-output"), label);
    widgets::dropdown(ui, painter, field, &response, current);
    egui::Popup::menu(&response).show(|ui| {
        crate::interaction::outputs::output_list(ui, &column.output_of(ports.selection), ports.targets, actions);
    });
}

/// The main channel's devices in its strip, at the same height as every track's list, and with
/// the same wheel, clicks and drags as a track's (#683). Main has no track: its devices go by
/// [`TrackId::MAIN`], which the device commands take.
pub fn main_devices(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    tall: bool,
    devices: &[crate::interaction::grid::StripDevice],
    state: &mut SessionViewState,
    actions: &mut Vec<Action>,
) {
    let id = Id::unique("session-main-devices");
    device_list(ui, painter, rect, tall, (TrackId::MAIN, "Main"), devices, state, id, actions);
}

/// A strip's device list, a track's or Main's: one row a device, which the wheel scrolls, a click
/// picks, a double-click opens and a drag carries to another track or place.
#[allow(clippy::too_many_arguments)]
fn device_list(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    tall: bool,
    (track, name): (TrackId, &str),
    devices: &[crate::interaction::grid::StripDevice],
    state: &mut SessionViewState,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let row_height = if tall { TALL_DEVICE_ROW } else { DEVICE_ROW };
    // The strip's `device-list`, a `device-row` for each device in it.
    let list = crate::kit::element::DEVICE_LIST.enter();
    painter.rect_filled(rect, 0.0, list.background_or(crate::kit::style_class::surface_or(list.background())));
    let hint = crate::kit::element::hint_ink();
    let mut rect = rect;
    if rect.height() >= SECTION + DEVICE_ROW {
        let heading = Rect::from_min_size(rect.min, Vec2::new(rect.width(), SECTION));
        rect.min.y += SECTION;
        let fit = ((rect.height() + 0.5) / row_height).floor().max(0.0) as usize;
        let listed = (devices, devices.len().saturating_sub(fit));
        inserts_heading(ui, painter, heading, (track, name), listed, state, id, actions);
    }
    if devices.is_empty() {
        widgets::text_in(
            painter,
            rect.shrink2(Vec2::new(4.0, 0.0)),
            Align2::LEFT_TOP,
            "No devices",
            theme::ui_font(theme::TEXT_SMALL),
            hint,
        );
        return;
    }
    let clip = rect.intersect(painter.clip_rect());
    let list_painter = painter.with_clip_rect(clip);
    // The wheel over the list scrolls it, not the view.
    state.scroll_areas.push(rect);
    let most = (devices.len() as f32 * row_height - rect.height()).max(0.0);
    let mut scroll = state.device_scroll.get(&track).copied().unwrap_or(0.0);
    if ui.rect_contains_pointer(clip) {
        scroll -= ui.input(|i| i.smooth_scroll_delta().y);
    }
    // The device picked last, here or in the detail area, is brought into view once.
    let picked = state.device_picks.last().filter(|(on, _)| *on == track);
    if let Some(picked) = picked.filter(|picked| state.pick_followed.as_ref() != Some(picked)) {
        if let Some(row) = devices.iter().position(|d| picked.1.index() == Some(d.at)) {
            let top = row as f32 * row_height;
            scroll = scroll.min(top).max(top + row_height - rect.height());
        }
        state.pick_followed = Some(picked.clone());
    }
    let scroll = scroll.clamp(0.0, most);
    if scroll > 0.0 {
        state.device_scroll.insert(track, scroll);
    } else {
        state.device_scroll.remove(&track);
    }
    let mut slots = Vec::new();
    for (row_index, device) in devices.iter().enumerate() {
        let index = device.at;
        let top = rect.top() - scroll + row_index as f32 * row_height;
        let row = Rect::from_min_size(Pos2::new(rect.left(), top), Vec2::new(rect.width(), row_height));
        slots.push((index, row));
        if !row.intersects(clip) {
            continue;
        }
        let mut body = row;
        body.min.x += 16.0;
        let response = ui.interact(body.intersect(clip), id.with(("device", index)), Sense::click_and_drag());
        let label = format!("Show {} on {name}", device.name);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        // Dragged onto another track: moved there, Ctrl copies it (#688).
        if response.drag_started_by(egui::PointerButton::Primary) {
            crate::interaction::drop::start_device_carry(ui.ctx(), track, index);
        }
        if response.double_clicked() {
            state.device_event =
                Some(crate::session::session_view::DeviceEvent::Open { track, index, plugin: device.plugin });
        } else if response.clicked() {
            pick_device(state, track, index, ui.input(|i| (i.modifiers.command, i.modifiers.shift)));
        }
        // Lit as the detail area's chain lights it: the devices picked in either.
        let lit = state.device_picks.iter().any(|(t, at)| *t == track && at.index() == Some(index));
        let el = crate::kit::element::DEVICE_ROW
            .response(&response)
            .attr(Selected, lit)
            .attr(crate::kit::element::Muted, !device.enabled)
            .enter();
        // Its fill fades in under the pointer; `[selected]` and `[muted]` give the lit fill and the
        // dim ink.
        let fill = el.hover_fade(widgets::hover(ui, &response), crate::kit::element::Look::background);
        // A pick shows whatever fill the theme gives its rows, in the color of the picked panels' edge.
        let fill = if lit { motion::mix(fill, el.accent(), 0.16) } else { fill };
        list_painter.rect_filled(row.shrink(0.7), 2.0, fill);
        let mut text = row.shrink2(Vec2::new(4.0, 0.0));
        if tall {
            let edge = motion::mix(fill, el.color(), 0.14);
            list_painter.rect_stroke(row.shrink(0.7), 2.0, theme::hairline(edge), egui::StrokeKind::Inside);
            text.max.x = row.right() - 14.0;
            let at = Rect::from_min_max(Pos2::new(text.max.x, row.top()), row.max);
            device_row_menu(ui, &list_painter, at, (track, name), device, el.color(), id, actions);
        }
        let dot = if device.enabled { list.accent() } else { hint };
        let power = Rect::from_min_size(row.min, Vec2::new(16.0, row_height));
        let mark = Rect::from_center_size(power.center(), Vec2::splat(if tall { 11.0 } else { 10.0 }));
        crate::detail::detail_view::paint_power(&list_painter, mark, dot);
        if power.intersects(clip) {
            let switch = widgets::button_area(
                ui,
                power.intersect(clip),
                id.with(("bypass", index)),
                format!("{} {} on {name}", if device.enabled { "Bypass" } else { "Enable" }, device.name),
            );
            if switch.clicked() {
                actions.push(Action::new(
                    "device.setEnabled",
                    json!({"track":track.0,"device":index,"enabled":!device.enabled}),
                ));
            }
        }
        if lit {
            let edge = theme::hairline(el.accent());
            list_painter.rect_stroke(row.shrink(0.7), 2.0, edge, egui::StrokeKind::Inside);
        }
        text.min.x += 13.0;
        let color = el.color();
        if state.number_inserts {
            text.min.x += number(&list_painter, text, row_index + 1, devices.len(), hint);
        }
        let tag = match device.group {
            Some(count) => Some(format!("group {count}")),
            None => device.plugin.then(|| "plug-in".to_owned()),
        };
        let name = if tag.is_some() {
            Rect::from_min_max(text.min, Pos2::new(text.right() - 40.0, text.bottom()))
        } else {
            text
        };
        widgets::text_in(
            &list_painter,
            name,
            Align2::LEFT_CENTER,
            &device.name,
            theme::ui_font(if tall && row.width() >= 80.0 { 11.0 } else { theme::TEXT_SMALL }),
            color,
        );
        if let Some(tag) = &tag {
            widgets::text_in(&list_painter, text, Align2::RIGHT_CENTER, tag, theme::ui_font(theme::TEXT_TINY), hint);
        }
    }
    if most > 0.0 {
        // How far it is scrolled, at its right edge.
        let size = rect.height() * rect.height() / (rect.height() + most);
        let top = rect.top() + scroll / most * (rect.height() - size);
        let bar = Rect::from_min_size(Pos2::new(rect.right() - 2.0, top), Vec2::new(2.0, size));
        list_painter.rect_filled(bar, 1.0, hint);
    }
    // A device of this track carried over its list: a line where it would go, and its place
    // for the drop (#688).
    let pass = ui.ctx().cumulative_pass_nr();
    let listed =
        crate::interaction::drop::DeviceSlots { track, area: clip, slots, vertical: true, pass, host_floor: None };
    if let Some(y) = crate::interaction::drop::carried_line(ui, &listed) {
        let color = crate::kit::element::DROP_TARGET.attribute("kind", "insert").look().color();
        list_painter.hline(rect.x_range(), y, egui::Stroke::new(2.0, color));
    }
    crate::interaction::drop::note_device_slots(ui.ctx(), listed);
}

/// Draws a device's `place` in its chain, from 1, at the left end of `text`, right-aligned to the
/// widest of `count` places, and returns the room it takes.
fn number(painter: &egui::Painter, text: Rect, place: usize, count: usize, ink: egui::Color32) -> f32 {
    let font = theme::mono_font(theme::TEXT_TINY);
    let digits = count.max(1).ilog10() + 1;
    let width = painter.layout_no_wrap("0".repeat(digits as usize), font.clone(), ink).size().x;
    let at = Rect::from_min_size(text.min, Vec2::new(width, text.height()));
    widgets::text_in(painter, at, Align2::RIGHT_CENTER, &place.to_string(), font, ink);
    width + 4.0
}

/// The triangle at the end of a tall strip's device row: the menu the device's own panel has.
#[allow(clippy::too_many_arguments)]
fn device_row_menu(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    (track, name): (TrackId, &str),
    device: &crate::interaction::grid::StripDevice,
    ink: egui::Color32,
    id: Id,
    actions: &mut Vec<Action>,
) {
    triangle(painter, rect.center(), ink);
    let at = rect.intersect(painter.clip_rect());
    if !at.is_positive() {
        return;
    }
    let label = format!("Menu of {} on {name}", device.name);
    let response = widgets::button_area(ui, at, id.with(("device-menu", device.at)), label);
    let place = crate::interaction::device_at::DeviceAt::at(device.at);
    egui::Popup::menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let builtin = !device.plugin && device.group.is_none();
        let collects = device.instrument;
        menus::device_menu(ui, track, &place, None, builtin, collects, false, &device.name, None, actions);
    });
}

/// The audio tracking's block above the toggles: "Audio From" with a dropdown of where the
/// track listens (the same list the track menu shows, one `track.setAudioInput` a pick), and
/// under it three monitor buttons. The one the track's monitoring is on now is lit.
#[allow(clippy::too_many_arguments)]
fn audio_block(
    ui: &Ui,
    painter: &egui::Painter,
    caption: Rect,
    source: Rect,
    monitor: [Option<Rect>; 3],
    column: &Column,
    input_channels: u16,
    id: Id,
    actions: &mut Vec<Action>,
) {
    widgets::text_in(
        painter,
        caption.shrink2(Vec2::new(4.0, 0.0)),
        Align2::LEFT_CENTER,
        "Audio From",
        theme::ui_font(theme::TEXT_SMALL),
        crate::kit::element::hint_ink(),
    );
    let pick = source;
    let current = match column.audio_input.channels {
        InputChannels::None => "No input".to_string(),
        InputChannels::Mono(c) => format!("In {c}"),
        InputChannels::Stereo(c) => format!("In {c}/{}", c.saturating_add(1)),
    };
    let track = column.track;
    let mut picked = None;
    let response = widgets::button_area(
        ui,
        pick.intersect(painter.clip_rect()),
        id.with("strip-audio-input"),
        format!("{} audio from: {current}", column.name),
    );
    widgets::dropdown(ui, painter, pick, &response, &current);
    egui::Popup::menu(&response).show(|ui| {
        for (label, params) in menus::audio_input_picks(&column.audio_input, input_channels) {
            let on = menus::audio_is(&column.audio_input, &params);
            if crate::kit::menu::item(ui, &label, on).clicked() {
                if !on {
                    picked = Some(params);
                }
                ui.close();
            }
        }
        if input_channels == 0 {
            crate::kit::menu::hint(ui, "No input device: choose one in Settings \u{203a} Audio");
        }
    });
    if let Some(mut params) = picked {
        params["track"] = json!(track.0);
        actions.push(Action::new("track.setAudioInput", params));
    }
    // The three monitor picks over the source row: In always hears the input, Auto while the
    // track is armed, Off never; the one the monitoring is on is lit and stays put.
    for ((word, value, monitor_state), area) in
        [("In", "in", Monitor::In), ("Auto", "auto", Monitor::Auto), ("Off", "off", Monitor::Off)]
            .into_iter()
            .zip(monitor)
    {
        // A button the sheet hides has no place, and is neither drawn nor clicked.
        let Some(area) = area else { continue };
        let name = format!("mixer-monitor-{value}");
        let on = column.audio_input.monitor == monitor_state;
        let response = widgets::button_area(
            ui,
            area.intersect(painter.clip_rect()),
            id.with(("strip-monitor", value)),
            format!("{} monitor {word}", column.name),
        );
        // `button#mixer-monitor-…` as `button[kind="monitor"]`, `[checked]` for the one lit.
        let widgets::Lit { el, toggle, lit } =
            widgets::lit_toggle_kind(ui, &response, crate::kit::element::BUTTON.id(&name), &[Checked], on, "monitor");
        let (fill, ink) = toggle.at(lit);
        widgets::toggle_surface(painter, area, &el, &response, fill, toggle.image(lit), 0.0);
        drop(el);
        widgets::text_in(
            painter,
            area.shrink2(Vec2::new(3.0, 0.0)),
            Align2::CENTER_CENTER,
            word,
            theme::ui_font(theme::TEXT_SMALL),
            ink,
        );
        if response.clicked() && !on {
            actions.push(Action::new("track.setAudioInput", json!({ "track": track.0, "monitor": value })));
        }
    }
}

/// The value a control shows: the one being dragged, else the column's.
fn shown(state: &SessionViewState, column: &Column, control: Control, value: f64) -> f64 {
    match state.drag {
        Some((t, c, v)) if t == column.track && c == control => v,
        _ => value,
    }
}

/// A finished or moving volume drag as its command; every frame of a drag is in one gesture, so
/// the drag is one step.
fn set_volume(track: u32, v: f64) -> Action {
    commands::set_volume(&[track], v, true)
}

/// Runs a volume drag on `response`, a number typed into it shown over `typed_at`; returns the
/// value to draw this frame.
fn volume_drag(
    ui: &Ui,
    response: &egui::Response,
    fader: Rect,
    typed_at: Rect,
    column: &Column,
    state: &mut SessionViewState,
    actions: &mut Vec<Action>,
) -> f64 {
    let track = column.track;
    let mut preview = match state.drag {
        Some((t, Control::Volume, v)) if t == track => Some(v),
        _ => None,
    };
    let continued = preview.is_some();
    let mut committed = None;
    match volume_gesture(ui, response, &mut preview, column.volume_db, fader, typed_at) {
        Drag::Moving(v) => {
            state.drag = Some((track, Control::Volume, v));
            actions.push(set_volume(track.0, v));
        }
        Drag::Done(v) => {
            state.drag = None;
            committed = Some(v);
            actions.push(set_volume(track.0, v));
        }
        Drag::Set(v) => {
            state.drag = None;
            committed = Some(v);
            actions.push(commands::set_volume(&[track.0], v, false));
        }
        Drag::None => {
            if continued {
                state.drag = None;
            }
        }
    }
    match state.drag {
        Some((t, Control::Volume, v)) if t == track => v,
        _ => committed.unwrap_or(column.volume_db),
    }
}

/// The dB a vertical fader's cap stands for with its center at `y`.
fn fader_db_at(y: f32, fader: Rect) -> f64 {
    let (bottom, top) = (fader.bottom() - cap_on(fader).y / 2.0, fader.top() + cap_on(fader).y / 2.0);
    let position = f64::from((bottom - y) / (bottom - top).max(1.0)).clamp(0.0, 1.0);
    suhina_engine::model::automation::volume_db(position).clamp(VOLUME_RANGE.0, VOLUME_RANGE.1)
}

/// A volume control's gesture. A drag on a vertical fader moves its cap as far as the pointer moves,
/// the pointer hidden and held, so past either end the cap waits and turns back at once; on release
/// the pointer is on the cap. Shift: ten times finer. Everything else is an ordinary value drag. A
/// number typed into it shows over `typed_at`, its dB readout (else over the control), so the
/// fader stays in sight.
fn volume_gesture(
    ui: &Ui,
    response: &egui::Response,
    preview: &mut Option<f64>,
    value: f64,
    fader: Rect,
    typed_at: Rect,
) -> Drag {
    let typed_at = if typed_at.is_positive() { typed_at } else { response.rect };
    let on_fader = !lies(fader) && fader.height() > cap_on(fader).y && fader.contains(response.rect.center());
    if on_fader && response.dragged_by(egui::PointerButton::Primary) {
        // The arrows and typing go to the fader dragged last, as to any value.
        let _ = widgets::value_keys_at(ui, response, typed_at);
        let (bottom, top) = (fader.bottom() - cap_on(fader).y / 2.0, fader.top() + cap_on(fader).y / 2.0);
        let cap_y = |db: f64| bottom + (top - bottom) * widgets::volume_position(db);
        let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
        let moved = widgets::value_drag_delta(ui, response).y * fine;
        // The cap stops at the default level as it comes near, and comes loose as the drag goes on;
        // Shift passes it by, for a level right beside it.
        let default = widgets::volume_default(ui.ctx());
        let from = widgets::loose_drag(ui.ctx(), response).or(*preview).unwrap_or(value);
        let loose = fader_db_at(cap_y(from) + moved, fader);
        widgets::keep_loose_drag(ui.ctx(), response, Some(loose));
        // Near in points and in dB: a point of a short fader is more than a dB, and its stop must not
        // reach the top.
        let (points, decibels) = widgets::VOLUME_SNAP;
        let near =
            fine == 1.0 && (cap_y(loose) - cap_y(default)).abs() <= points && (loose - default).abs() <= decibels;
        let db = if near { default } else { loose };
        widgets::value_drag_returns_to(ui.ctx(), Pos2::new(fader.center().x, cap_y(db)));
        *preview = Some(db);
        return Drag::Moving(db);
    }
    // A drag cut off by losing focus ends here, so the next one is its own undo step.
    if !response.dragged() && !response.drag_stopped() {
        *preview = None;
        widgets::keep_loose_drag(ui.ctx(), response, None);
    }
    // A fader drags along its long side: across, one laid out wider than tall.
    let axis = if lies(fader) { widgets::DragAxis::Horizontal } else { widgets::DragAxis::Vertical };
    widgets::drag_volume(ui, response, preview, value, axis, typed_at)
}

/// Whether a fader laid out in `fader` lies on its side: wider than it is tall.
fn lies(fader: Rect) -> bool {
    fader.width() > fader.height()
}

/// The fader with its dB value over it: the column takes the drag, the wheel and the double-click.
#[allow(clippy::too_many_arguments)]
fn fader_column(
    ui: &Ui,
    painter: &egui::Painter,
    readout: Rect,
    fader: Rect,
    scale: Option<Rect>,
    column: &Column,
    state: &mut SessionViewState,
    id: Id,
    actions: &mut Vec<Action>,
) {
    // The fader column takes the pointer, up to the readout's top; the meter beside it stays its own.
    state.value_areas.extend([readout, fader].into_iter().filter(Rect::is_positive));
    let label = widgets::format_db(shown(state, column, Control::Volume, column.volume_db));
    let response =
        volume_response(ui, painter, readout, fader, id.with("volume"), &format!("{} volume", column.name), &label);
    // A number typed into the fader shows on its readout.
    let typed_at = readout.intersect(painter.clip_rect());
    let db = volume_drag(ui, &response, fader, typed_at, column, state, actions);
    paint_fader(ui, painter, readout, fader, scale, db, &response);
}

/// Separate hit rectangles keep a displaced readout from capturing controls in the gap.
fn volume_response(
    ui: &Ui,
    painter: &egui::Painter,
    readout: Rect,
    fader: Rect,
    id: Id,
    name: &str,
    value: &str,
) -> egui::Response {
    let slider = widgets::value_area(ui, fader.intersect(painter.clip_rect()), id, name, value);
    if !readout.is_positive() {
        return slider;
    }
    let field = widgets::value_area(
        ui,
        readout.intersect(painter.clip_rect()),
        id.with("readout"),
        format!("{name} readout"),
        value,
    );
    if slider.dragged() || slider.drag_stopped() || slider.clicked() || slider.hovered() {
        return slider;
    }
    if field.dragged() || field.drag_stopped() || field.clicked() || field.hovered() || field.has_focus() {
        field
    } else {
        slider
    }
}

/// The main output's fader in the main column: as a track's, running `mixer.setMainVolume`. Its
/// dB readout, the fader and its scale where the strip's layout put them.
pub fn main_fader(
    ui: &Ui,
    painter: &egui::Painter,
    (readout, fader, scale): (Rect, Rect, Option<Rect>),
    volume_db: f64,
    state: &mut SessionViewState,
    actions: &mut Vec<Action>,
) {
    state.value_areas.extend([readout, fader].into_iter().filter(Rect::is_positive));
    let mut preview = match state.drag {
        Some((t, Control::Volume, v)) if t == MAIN => Some(v),
        _ => None,
    };
    let label = widgets::format_db(preview.unwrap_or(volume_db));
    let response = volume_response(ui, painter, readout, fader, Id::unique("main-volume"), "Main volume", &label);
    let continued = preview.is_some();
    let send = |v: f64, dragged: bool| {
        let mut params = json!({ "db": commands::db_param(v, VOLUME_RANGE.0) });
        if dragged {
            params["gesture"] = commands::gesture("main-volume");
        }
        Action::new("mixer.setMainVolume", params)
    };
    let mut db = volume_db;
    let typed_at = readout.intersect(painter.clip_rect());
    match volume_gesture(ui, &response, &mut preview, volume_db, fader, typed_at) {
        Drag::Moving(v) => {
            state.drag = Some((MAIN, Control::Volume, v));
            actions.push(send(v, true));
            db = v;
        }
        Drag::Done(v) => {
            state.drag = None;
            actions.push(send(v, true));
            db = v;
        }
        Drag::Set(v) => {
            state.drag = None;
            actions.push(send(v, false));
            db = v;
        }
        Drag::None => {
            if continued {
                state.drag = None;
            }
        }
    }
    paint_fader(ui, painter, readout, fader, scale, db, &response);
}

/// Where the peak stands: left of the volume's readout, as wide, on a strip with room for both.
fn peak_area(painter: &egui::Painter, readout: Rect) -> Option<Rect> {
    let area = readout.translate(Vec2::new(-readout.width() - 3.0, 0.0));
    (readout.is_positive() && readout.width() >= 30.0 && area.left() >= painter.clip_rect().left()).then_some(area)
}

/// The peak of a strip's meter beside its volume, in the colors the meter drew its level with.
pub(super) fn peak_value(
    painter: &egui::Painter,
    readout: Option<Rect>,
    peak: [f32; 2],
    [normal, over]: [egui::Color32; 2],
) {
    let Some(area) = readout.and_then(|readout| peak_area(painter, readout)) else { return };
    let db = 20.0 * f64::from(peak[0].max(peak[1])).log10();
    let ink = if db > 0.0 { over } else { normal };
    let size = if area.height() > 14.0 { 12.0 } else { 10.0 };
    painter.text(area.center(), Align2::CENTER_CENTER, widgets::format_db(db), theme::mono_font(size), ink);
}

/// Where a drag on the main fader is kept in [`SessionViewState::drag`]: no track has this id.
pub const MAIN: TrackId = TrackId(u32::MAX);

/// A fader's look: the dB value over it, the track, the level and the cap.
fn paint_fader(
    ui: &Ui,
    painter: &egui::Painter,
    readout: Rect,
    fader: Rect,
    scale: Option<Rect>,
    db: f64,
    response: &egui::Response,
) {
    let style = crate::kit::element::FADER.id("mixer-volume").response(response).enter();
    widgets::value_drag_pointer(ui.ctx(), response, &style);
    style.paint_background(painter, fader, 0.0);
    let hover = widgets::hover(ui, response);
    let value_color = style.hover_fade(hover, crate::kit::element::Look::color);
    if readout.is_positive() {
        // Drawn where it takes the pointer: over the fader, as wide as its column, unless the
        // sheet lays it out elsewhere.
        let area = readout;
        // `#mixer-volume-readout`: its own background, corners, `font-size`, `color` and number format.
        let readout = crate::kit::element::VALUE.id("mixer-volume-readout").enter();
        readout.paint(painter, area);
        if let Some(peak) = peak_area(painter, area) {
            readout.paint(painter, peak);
        }
        let size = readout.font_size_or(if area.height() > 14.0 { 12.0 } else { 10.0 });
        let ink = readout.color_or(value_color);
        let text = widgets::formatted_value(&readout, &widgets::format_db(db));
        painter.text(area.center(), Align2::CENTER_CENTER, text, theme::mono_font(size), ink);
    }
    if lies(fader) {
        paint_horizontal_fader(painter, fader, scale, db, hover, response);
        return;
    }
    let cap_size = cap_on(fader);
    if fader.height() < cap_size.y {
        return;
    }
    // The cap's center travels from half a cap above the bottom to half a cap under the top.
    let travel = egui::Rangef::new(fader.bottom() - cap_size.y / 2.0, fader.top() + cap_size.y / 2.0);
    let at = |position: f32| travel.min + (travel.max - travel.min) * position;
    let x = fader.center().x;
    // An unfilled recessed rail: volume is the cap's position, not a bright background bar.
    let rail_el = crate::kit::element::FADER_RAIL.response(response).enter();
    let rail =
        Rect::from_center_size(Pos2::new(x, fader.center().y), Vec2::new(rail_width_of(&rail_el), fader.height()));
    if !crate::kit::skin::paint(
        painter,
        rail,
        "fader.rail",
        crate::kit::skin::State::response(response, false),
        crate::kit::mixer_controls::rail_ink(&rail_el),
        0.0,
    ) {
        painter.rect_filled(rail, 2.0, crate::kit::mixer_controls::recess());
    }
    drop(rail_el);
    let scale_style = crate::kit::element::FADER_SCALE.enter();
    let ink = scale_style.color();
    // The scale on the side of the fader the sheet lays it out on: its labels against the fader,
    // its ticks by the rail, moved as far as the scale is from its place beside the fader.
    let scale = scale.unwrap_or(Rect::NOTHING);
    let centered = scale.center().x < fader.center().x;
    let native_scale = Rect::from_min_size(
        egui::pos2(if centered { fader.left() - SCALE_WIDTH - 2.0 } else { fader.right() }, fader.top()),
        egui::vec2(SCALE_WIDTH, fader.height()),
    );
    let mut labels: Vec<f32> = Vec::new();
    for db in SCALE_DB.into_iter().filter(|_| scale.is_positive()) {
        let y = (scale.top()
            + (at(widgets::volume_position(db)) - native_scale.top()) * scale.height() / native_scale.height())
        .round()
            + 0.5;
        if labels.iter().all(|other| (y - other).abs() >= 10.0) {
            let label = if db == 6.0 {
                "+6".to_owned()
            } else if db == -70.0 {
                "−∞".to_owned()
            } else {
                format!("{db:.0}")
            };
            painter.text(
                Pos2::new(scale.right() - if centered { 0.0 } else { 1.0 }, y),
                Align2::RIGHT_CENTER,
                label,
                theme::mono_font(if fader.height() >= 120.0 { 9.0 } else { 8.0 }),
                ink,
            );
            labels.push(y);
        }
        if fader.width() > FADER_COLUMN + 4.0 {
            // Room beside the rail: a line at each side of it, longer at 0 dB.
            let inner = rail.width() / 2.0 + 3.0;
            let reach = fader.width() / 2.0 - if db == 0.0 { 1.0 } else { 4.0 };
            let ink = theme::hairline(motion::mix(ink, crate::kit::mixer_controls::recess(), 0.35));
            painter.hline(egui::Rangef::new(x - reach, x - inner), y, ink);
            painter.hline(egui::Rangef::new(x + inner, x + reach), y, ink);
            continue;
        }
        let length = if db == 0.0 { 5.0 } else { 3.0 };
        let shift = scale.left() - native_scale.left();
        painter.hline(
            egui::Rangef::new(rail.right() + 2.0 + shift, rail.right() + length + 2.0 + shift),
            y,
            theme::hairline(ink),
        );
    }
    drop(scale_style);
    let level = at(widgets::volume_position(db));
    let cap = Rect::from_center_size(Pos2::new(x, level), cap_size);
    crate::kit::mixer_controls::fader_cap(painter, cap, hover, response);
}

fn paint_horizontal_fader(
    painter: &egui::Painter,
    fader: Rect,
    scale: Option<Rect>,
    db: f64,
    hover: f32,
    response: &egui::Response,
) {
    let cap_size = cap_size();
    let length = cap_size.y.min(fader.width());
    let thickness = cap_size.x.min(fader.height());
    let at = |position: f32| fader.left() + length / 2.0 + (fader.width() - length) * position;
    let state = crate::kit::skin::State::response(response, false);
    // Rasterize the same vertical artwork, then rotate its geometry and texture together.
    let rail_el = crate::kit::element::FADER_RAIL.response(response).enter();
    let rail = Rect::from_center_size(fader.center(), Vec2::new(rail_width_of(&rail_el), fader.width()));
    let rail_ink = crate::kit::mixer_controls::rail_ink(&rail_el);
    if !crate::kit::skin::paint(painter, rail, "fader.rail", state, rail_ink, std::f32::consts::FRAC_PI_2) {
        painter.rect_filled(
            Rect::from_center_size(fader.center(), Vec2::new(fader.width(), 5.0)),
            2.0,
            rail_el.background(),
        );
    }
    drop(rail_el);
    let mut previous = f32::NEG_INFINITY;
    // Under the fader, unless the sheet lays the scale out lying down elsewhere; none where it
    // hides it.
    let native_scale = Rect::from_min_size(egui::pos2(fader.left(), fader.bottom()), egui::vec2(fader.width(), 12.0));
    let shown = scale.is_some();
    let scale = scale.filter(|scale| scale.width() > scale.height()).unwrap_or(native_scale);
    let scale_style = crate::kit::element::FADER_SCALE.enter();
    let ink = scale_style.color();
    for value in [-70.0, -24.0, -12.0, -6.0, 0.0].into_iter().filter(|_| shown) {
        let x = scale.left()
            + (at(widgets::volume_position(value)) - native_scale.left()) * scale.width() / native_scale.width();
        if x - previous < 18.0 {
            continue;
        }
        previous = x;
        painter.vline(x, scale.top()..=scale.top() + 3.0, theme::hairline(ink));
        widgets::text_in(
            painter,
            Rect::from_center_size(egui::pos2(x, scale.top() + 7.0), Vec2::new(22.0, 8.0)),
            Align2::CENTER_CENTER,
            if value == -70.0 {
                "−∞"
            } else if value == 0.0 {
                "0"
            } else {
                continue;
            },
            theme::mono_font(8.0),
            ink,
        );
    }
    drop(scale_style);
    let center = egui::pos2(at(widgets::volume_position(db)), fader.center().y);
    let cap = Rect::from_center_size(center, Vec2::new(thickness, length));
    let cap_style = crate::kit::element::FADER_CAP.response(response).enter();
    cap_style.paint_background(painter, Rect::from_center_size(center, Vec2::new(length, thickness)), 2.0);
    let cap_ink = crate::kit::mixer_controls::cap_ink(&cap_style);
    if !crate::kit::skin::paint(painter, cap, "fader.cap", state, cap_ink, std::f32::consts::FRAC_PI_2) {
        let cap = Rect::from_center_size(center, Vec2::new(length, thickness));
        let fill = cap_style.hover_fade(hover, crate::kit::element::Look::background);
        painter.rect_filled(cap, 2.0, fill);
        painter.vline(center.x, cap.shrink(2.0).y_range(), theme::hairline(crate::kit::element::value_ink()));
    }
}

/// The volume as a value across the strip, for heights too small for the fader: a field, or a
/// small knob with its value when Settings asks for knobs.
fn compact_volume(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    column: &Column,
    state: &mut SessionViewState,
    id: Id,
    actions: &mut Vec<Action>,
) {
    state.value_areas.push(rect);
    let label = widgets::format_db(shown(state, column, Control::Volume, column.volume_db));
    let response = widgets::value_area(
        ui,
        rect.intersect(painter.clip_rect()),
        id.with("volume"),
        format!("{} volume", column.name),
        label,
    );
    // Drawn as a knob, a number typed into it shows on its value beside the knob.
    let typed_at = if state.knobs {
        Rect::from_min_max(Pos2::new(rect.left() + rect.height(), rect.top()), rect.max).intersect(painter.clip_rect())
    } else {
        response.rect
    };
    let db = volume_drag(ui, &response, Rect::NOTHING, typed_at, column, state, actions);
    let hover = widgets::hover(ui, &response);
    let position = crate::kit::widgets::volume_position(db);
    let text = rect.shrink2(Vec2::new(4.0, 0.0));
    let font = theme::mono_font(theme::TEXT_SMALL);
    // `value#mixer-volume`, its lit part `value-fill`.
    // Drawn as a bar, it is `value[kind="bar"]`.
    let el = crate::kit::element::VALUE.id("mixer-volume").response(&response);
    let el = if state.knobs { el } else { el.attribute("kind", "bar") }.enter();
    if state.knobs {
        let size = rect.height();
        let center = Pos2::new(rect.left() + size / 2.0, rect.center().y);
        widgets::knob(
            painter,
            center,
            size,
            position,
            el.color_or(motion::mix(crate::kit::element::value_ink(), crate::kit::element::name_ink(), hover)),
            Some(&response),
        );
    } else {
        // A step brighter under the pointer; its lit part is `value-fill`.
        let fill = el.hover_fade(hover, crate::kit::element::Look::background);
        painter.rect_filled(rect, 0.0, fill);
        let x = rect.left() + rect.width() * position;
        let lit = crate::kit::element::VALUE_FILL.look().background();
        painter.rect_filled(Rect::from_min_max(rect.min, Pos2::new(x, rect.bottom())), 0.0, lit);
    }
    let ink = el.color();
    widgets::text_in(painter, text, Align2::RIGHT_CENTER, &widgets::format_db(db), font, ink);
}

/// A track's A/B/off assign at its pan: a click cycles A, B, off through
/// `track.setCrossfadeAssign`; the face reads the side and is lit while assigned. Off, which most
/// tracks always are, it shows only while the pointer is on the pan's `row`: "Off" beside a pan
/// reads as the pan's being off.
fn assign_button(
    ui: &Ui,
    painter: &egui::Painter,
    (rect, row): (Rect, Rect),
    column: &Column,
    id: Id,
    actions: &mut Vec<Action>,
) {
    use suhina_engine::model::CrossfadeAssign;
    let assign = column.crossfade_assign;
    let label = match assign {
        CrossfadeAssign::A => "A",
        CrossfadeAssign::B => "B",
        CrossfadeAssign::Off => "Off",
    };
    let hint = match assign {
        CrossfadeAssign::Off => "Crossfader: plays on both sides. Click for side A",
        CrossfadeAssign::A => "Crossfader: side A. Click for side B",
        CrossfadeAssign::B => "Crossfader: side B. Click for both",
    };
    let response = widgets::button_area(
        ui,
        rect.intersect(painter.clip_rect()),
        id.with("crossfade"),
        format!("{} crossfade: {label}", column.name),
    )
    .on_hover_text(hint);
    if response.clicked() {
        let next = match assign.next() {
            CrossfadeAssign::A => "a",
            CrossfadeAssign::B => "b",
            CrossfadeAssign::Off => "off",
        };
        actions.push(Action::new("track.setCrossfadeAssign", json!({ "tracks": [column.track.0], "assign": next })));
    }
    let off = assign == CrossfadeAssign::Off;
    if off && !response.has_focus() && !ui.rect_contains_pointer(row.intersect(painter.clip_rect())) {
        return;
    }
    let label = if off { "A/B" } else { label };
    let lit = widgets::lit_toggle(
        ui,
        &response,
        crate::kit::element::BUTTON.id("mixer-crossfade"),
        &[Checked],
        assign != CrossfadeAssign::Off,
    );
    let (fill, text) = lit.colors();
    widgets::toggle_surface(painter, rect, &lit.el, &response, fill, lit.toggle.image(lit.lit), 0.0);
    widgets::text_in(painter, rect, Align2::CENTER_CENTER, label, theme::ui_font(theme::TEXT_SMALL), text);
}

/// Main's horizontal A–B crossfader: drag it, wheel it or double-click it to center; every frame
/// of a drag is `mixer.setCrossfader` in one gesture.
pub fn main_crossfader(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    value: f64,
    state: &mut SessionViewState,
    actions: &mut Vec<Action>,
) {
    state.value_areas.push(rect);
    let style = crate::kit::element::PAN.id("mixer-crossfader").enter();
    let response = widgets::value_area(
        ui,
        rect.intersect(painter.clip_rect()),
        Id::unique("main-crossfader"),
        "Main crossfader",
        widgets::format_crossfader(value),
    );
    widgets::value_drag_pointer(ui.ctx(), &response, &style);
    let mut preview = match state.drag {
        Some((t, Control::Crossfader, v)) if t == MAIN => Some(v),
        _ => None,
    };
    let mut committed = None;
    let drag = widgets::drag_value_axis(
        ui,
        &response,
        &mut preview,
        value,
        0.005,
        0.01,
        (0.0, 1.0),
        0.5,
        widgets::DragAxis::Horizontal,
    );
    let send = |v: f64, dragged: bool| {
        let mut params = json!({ "value": v });
        if dragged {
            params["gesture"] = commands::gesture("main-crossfader");
        }
        Action::new("mixer.setCrossfader", params)
    };
    match drag {
        Drag::Moving(v) => {
            state.drag = Some((MAIN, Control::Crossfader, v));
            actions.push(send(v, true));
        }
        Drag::Done(v) => {
            state.drag = None;
            actions.push(send(v, true));
            committed = Some(v);
        }
        Drag::Set(v) => {
            state.drag = None;
            actions.push(send(v, false));
            committed = Some(v);
        }
        Drag::None => {
            // A drag that ended without a value has no preview to keep: the fader shows the
            // project's, as the volume and main faders do (#1720 review).
            if matches!(state.drag, Some((t, Control::Crossfader, _)) if t == MAIN) {
                state.drag = None;
            }
        }
    }
    let shown = match state.drag {
        Some((t, Control::Crossfader, v)) if t == MAIN => v,
        _ => committed.unwrap_or(value),
    };
    crate::kit::mixer_controls::crossfader_field(painter, rect, &style, shown, widgets::hover(ui, &response));
}

/// The full-width pan field, sharing its face with Arrangement.
#[allow(clippy::too_many_arguments)]
fn pan_row(
    ui: &Ui,
    painter: &egui::Painter,
    row: Rect,
    column: &Column,
    _sending: Option<(String, f64)>,
    state: &mut SessionViewState,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let style = crate::kit::element::PAN.id("mixer-pan").enter();
    let track = column.track;
    // A tall strip's pan is a knob with room beside it: only the knob is the pan's, and the rest of
    // the row the strip's own, whose click selects the track.
    let knob = crate::kit::style_class::knob_preference(&style, state.knobs || row.height() >= TALL_PAN);
    let knob_rect = if knob && row.height() >= TALL_PAN {
        Rect::from_center_size(row.center(), Vec2::splat(row.height().min(row.width())))
    } else {
        row
    };
    state.value_areas.push(knob_rect);
    let pan_response = widgets::value_area(
        ui,
        knob_rect.intersect(painter.clip_rect()),
        id.with("pan"),
        format!("{} pan", column.name),
        widgets::format_pan(shown(state, column, Control::Pan, column.pan)),
    );
    widgets::value_drag_pointer(ui.ctx(), &pan_response, &style);
    let mut preview = match state.drag {
        Some((t, Control::Pan, v)) if t == track => Some(v),
        _ => None,
    };
    // Every frame of a drag sets the value, so it is heard while dragging, all in one gesture,
    // so the drag is one step (`ChannelControlDrag`, as the Arrangement's headers do).
    let mut committed = None;
    let drag = widgets::drag_pan(ui, &pan_response, &mut preview, column.pan, widgets::DragAxis::Vertical);
    if !matches!(drag, Drag::None) {
        let frame = commands::ChannelControlDrag { track, control: commands::ChannelControl::Pan }.frame(drag);
        state.drag = frame.moving.map(|v| (track, Control::Pan, v));
        committed = frame.committed;
        actions.extend(frame.action);
    }
    // Shown after this frame's drag, so the knob never trails the pointer.
    let pan = match state.drag {
        Some((t, Control::Pan, v)) if t == track => v,
        _ => committed.unwrap_or(column.pan),
    };
    // A tall strip has the room for a knob: it is one there unless the theme says `field`.
    let color = egui::Color32::from_rgb(column.color.0, column.color.1, column.color.2);
    if knob {
        let size = row.height().min(row.width());
        let center = row.center();
        widgets::knob(
            painter,
            center,
            // Room for the ring around a tall strip's.
            if row.height() >= TALL_PAN { size - 4.0 } else { size },
            ((pan.clamp(-1.0, 1.0) + 1.0) / 2.0) as f32,
            style.color_or(crate::kit::element::value_ink()),
            Some(&pan_response),
        );
        let mut beside = Rect::from_min_max(row.min, Pos2::new(center.x - size / 2.0, row.bottom()));
        if row.height() >= TALL_PAN {
            // Around the knob, how far it is turned from the middle, in the track's color.
            let ring = |from: f64, to: f64, ink| {
                let point = |step: i32| {
                    let angle = (135.0 * (from + (to - from) * f64::from(step) / 24.0)).to_radians() as f32;
                    center + Vec2::new(angle.sin(), -angle.cos()) * (size / 2.0 - 1.0)
                };
                let points: Vec<Pos2> = (0..=24).map(point).collect();
                painter.add(egui::Shape::line(points, egui::Stroke::new(2.0, ink)));
            };
            ring(-1.0, 1.0, motion::mix(style.color(), crate::kit::mixer_controls::recess(), 0.62));
            if pan.abs() > 0.005 {
                ring(0.0, pan.clamp(-1.0, 1.0), color);
            }
            // L and R at the knob's feet; the side it is turned to says how far.
            let foot = row.bottom() - 13.0;
            let right = Rect::from_min_max(Pos2::new(center.x + size / 2.0, foot), row.max);
            beside.min.y = foot;
            let value = widgets::format_pan(pan);
            let font = |text: &str| theme::mono_font(if text.len() > 2 { 9.0 } else { theme::TEXT_SMALL });
            for (at, letter) in [(beside, 'L'), (right, 'R')] {
                let own = value.ends_with(letter);
                let text = if own { value.clone() } else { letter.to_string() };
                let ink = if own { style.color() } else { crate::kit::element::hint_ink() };
                widgets::text_in(painter, at, Align2::CENTER_CENTER, &text, font(&text), ink);
            }
            widgets::typed_shows_at(ui.ctx(), pan_response.id, Some(beside.intersect(painter.clip_rect())));
            return;
        }
        let fits = beside.width() >= 17.0;
        if fits {
            widgets::text_in(
                painter,
                beside,
                Align2::CENTER_CENTER,
                &widgets::format_pan(pan),
                theme::mono_font(theme::TEXT_SMALL),
                style.color(),
            );
        }
        // A number typed into the knob shows on its value beside it.
        let at = fits.then(|| beside.intersect(painter.clip_rect()));
        widgets::typed_shows_at(ui.ctx(), pan_response.id, at);
    } else {
        // Clear of the crossfader's side, which stands at the row's end while the track has one.
        let mut field = row;
        if column.crossfade_assign != suhina_engine::model::CrossfadeAssign::Off {
            field.max.x = (field.max.x - ASSIGN_WIDTH - 2.0).max(field.min.x + 8.0);
        }
        crate::kit::mixer_controls::pan_field(painter, field, &style, pan, widgets::hover(ui, &pan_response), color);
        widgets::typed_shows_at(ui.ctx(), pan_response.id, None);
    }
}

/// The labelled fields of the sends the track has, from the left of `row`, as many as fit: dragged up or down for
/// the level (`track.setSend`), double-click for none, right-click for before or after the fader
/// (`track.setSendMode`). Returns the return's letter and the level while one is dragged.
#[allow(clippy::too_many_arguments)]
fn send_knobs(
    ui: &Ui,
    painter: &egui::Painter,
    row: Rect,
    column: &Column,
    ports: &crate::session::mixer_io::Ports<'_>,
    state: &mut SessionViewState,
    id: Id,
    actions: &mut Vec<Action>,
) -> Option<(String, f64)> {
    let track = column.track;
    let stacked = row.height() >= SEND_RACK - 1.0;
    let mut row = row;
    if stacked {
        sends_heading(ui, painter, row, column, ports, id, actions);
        row.min.y += SECTION;
    }
    let clip = row.intersect(painter.clip_rect());
    let painter = painter.with_clip_rect(clip);
    state.scroll_areas.push(row);
    let count = column.sends.len();
    // `send { width; height }` sizes every send, within the row.
    let sheet = {
        let send = crate::kit::element::SEND.enter();
        send.style()
    };
    // The bar that shows how far the sends are scrolled is the row's `scroll-bar`.
    let bar = crate::kit::element::SCROLL_BAR.look().background();
    let width =
        sheet.as_ref().and_then(|s| s.width).map_or((row.width() - SEND_GAP) / 2.0, |w| w.clamp(8.0, row.width()));
    let height = sheet.as_ref().and_then(|s| s.height).map_or(row.height() - 2.0, |h| h.clamp(8.0, row.height()));
    let (width, height, pitch, extent) = if stacked {
        (row.width() - 3.0, SEND_ROW - 2.0, SEND_ROW, row.height())
    } else {
        (width, height, width + SEND_GAP, row.width())
    };
    let most = (count as f32 * pitch - if stacked { 0.0 } else { SEND_GAP } - extent).max(0.0);
    let mut scroll = state.send_scroll.get(&track).copied().unwrap_or(0.0);
    if ui.rect_contains_pointer(clip) && !widgets::wheel_moves_value(ui) {
        let delta = ui.input(|i| i.smooth_scroll_delta());
        scroll -= if delta.x.abs() > delta.y.abs() { delta.x } else { delta.y };
    }
    scroll = scroll.clamp(0.0, most);
    state.send_scroll.insert(track, scroll);
    let mut sending = None;
    if stacked && most > 0.0 {
        let size = extent * extent / (extent + most);
        let y = row.top() + scroll / most * (extent - size);
        painter.rect_filled(Rect::from_min_size(Pos2::new(row.right() - 2.0, y), Vec2::new(2.0, size)), 1.0, bar);
    } else if most > 0.0 {
        let width = (row.width() * row.width() / (row.width() + most)).max(8.0).min(row.width());
        let x = row.left() + (row.width() - width) * scroll / most;
        painter.rect_filled(Rect::from_min_size(Pos2::new(x, row.bottom() - 1.0), Vec2::new(width, 1.0)), 1.0, bar);
    }
    for (index, send) in column.sends.iter().enumerate() {
        let rect = Rect::from_min_size(
            if stacked {
                Pos2::new(row.left(), row.top() + pitch * index as f32 - scroll)
            } else {
                Pos2::new(row.left() + pitch * index as f32 - scroll, row.top())
            },
            Vec2::new(width, height),
        );
        let name = format!("mixer-send-{}", index + 1);
        if !rect.intersects(clip) {
            continue;
        }
        state.value_areas.push(rect.intersect(clip));
        let letter = send.name.chars().next().map(String::from).unwrap_or_default();
        let control = Control::Send(send.target);
        let mode = if send.pre_fader { "pre" } else { "post" };
        let response = widgets::value_area(
            ui,
            rect.intersect(painter.clip_rect()),
            id.with(("send", send.target.0)),
            format!("{} send to {}", column.name, send.name),
            format!("{} {mode}", widgets::format_db(send.level_db)),
        );
        let mut preview = match state.drag {
            Some((t, c, v)) if t == track && c == control => Some(v),
            _ => None,
        };
        let level = if send.level_db.is_finite() { send.level_db } else { widgets::SEND_RANGE.0 };
        let mut committed = None;
        // Heard while it is dragged, every frame of it in one undo step, as the fader is (#705).
        let drag = widgets::drag_value(
            ui,
            &response,
            &mut preview,
            level,
            0.25,
            1.0,
            widgets::SEND_RANGE,
            widgets::SEND_RANGE.0,
        );
        if !matches!(drag, Drag::None) {
            let frame = commands::ChannelControlDrag { track, control: commands::ChannelControl::Send(send.target) }
                .frame(drag);
            state.drag = frame.moving.map(|v| (track, control, v));
            committed = frame.committed;
            actions.extend(frame.action);
        }
        response.context_menu(|ui| {
            for (pre, label) in [(true, "Before the fader (pre)"), (false, "After the fader (post)")] {
                if crate::kit::menu::item(ui, label, send.pre_fader == pre).clicked() {
                    let mode = if pre { "pre" } else { "post" };
                    actions.push(Action::new(
                        "track.setSendMode",
                        json!({ "track": track.0, "return": send.target.0, "mode": mode }),
                    ));
                    ui.close();
                }
            }
            crate::interaction::outputs::remove_send_entry(ui, track, send.target, actions);
        });
        let shown = match state.drag {
            Some((t, c, v)) if t == track && c == control => {
                sending = Some((letter.clone(), v));
                v
            }
            _ => committed.unwrap_or(level),
        };
        let (low, high) = widgets::SEND_RANGE;
        let position = ((shown - low) / (high - low)) as f32;
        // `send` styles every send, `#mixer-send-N` one of them; `appearance: knob` draws it as a
        // knob.
        let el = crate::kit::element::SEND.id(&name).response(&response).enter();
        widgets::value_drag_pointer(ui.ctx(), &response, &el);
        let pointer = el.hover_fade(widgets::hover(ui, &response), crate::kit::element::Look::color);
        if crate::kit::style_class::knob_preference(&el, false) {
            // The value under the knob unless `value-position` says otherwise.
            let text = format!("{letter} {}", widgets::format_db(shown));
            let under = widgets::ValuePosition::Bottom;
            widgets::knob_with_value(
                &painter,
                rect,
                &el,
                position,
                pointer,
                Some(&response),
                &text,
                pointer,
                under,
                7.0,
            );
        } else {
            if stacked {
                let row = crate::kit::mixer_controls::SendRow {
                    name: &send.name,
                    db: shown,
                    position,
                    pre_fader: send.pre_fader,
                    color: egui::Color32::from_rgb(send.color.0, send.color.1, send.color.2),
                };
                crate::kit::mixer_controls::send_row(&painter, rect, &el, &row);
                continue;
            }
            let state = crate::kit::skin::State::response(&response, false);
            el.paint_with(
                &painter,
                rect,
                crate::kit::element::Native { radius: 2.0, fill: egui::Color32::TRANSPARENT },
            );
            crate::kit::skin::paint_as(&el, &painter, rect, "send", state, pointer);
            crate::kit::mixer_controls::send_field(
                &painter,
                rect,
                &el,
                &letter,
                shown,
                send.pre_fader,
                pointer,
                position,
            );
        }
    }
    sending
}

/// The toggle row: track on (showing the track number, or a return's letter), solo, cue, and
/// arm on a track that plays notes or audio.
fn toggles(
    ui: &Ui,
    painter: &egui::Painter,
    parts: &Layout,
    column: &Column,
    track_number: usize,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let track = column.track;
    let label = if column.mute { format!("Turn {} on", column.name) } else { format!("Turn {} off", column.name) };
    // Each where the strip's tree lays it out (`mixer-toggles` and the track-on switch beside it);
    // one the sheet hides is neither drawn nor clicked.
    if let Some(arm) = parts.arm.filter(|_| column.armable)
        && let Some(action) = widgets::arm_button(ui, painter, arm, id.with("arm"), track.0, &column.name, column.armed)
    {
        actions.push(action);
    }
    if let Some(solo) = parts.solo
        && let Some(action) =
            widgets::solo_button(ui, painter, solo, id.with("solo"), &[track.0], &column.name, column.solo)
    {
        actions.push(action);
    }
    if let Some(cue) = parts.cue
        && let Some(action) = widgets::cue_button(ui, painter, cue, id.with("cue"), track.0, &column.name, column.cue)
    {
        actions.push(action);
    }
    let Some(toggle) = parts.track_on else { return };
    let response = widgets::button_area(ui, toggle, id.with("on"), label);
    if response.clicked() {
        actions.push(Action::new("track.setMute", json!({ "tracks": [track.0], "mute": !column.mute })));
    }
    // Lit only by a rule for `[checked]`: one for every `button` does not hide which tracks are on.
    let lit = widgets::lit_toggle(
        ui,
        &response,
        crate::kit::element::BUTTON.id("track-on").attr(Muted, column.mute),
        &[Checked],
        !column.mute,
    );
    let (fill, text) = lit.colors();
    let style = lit.el;
    widgets::toggle_surface(painter, toggle, &style, &response, fill, lit.toggle.image(lit.lit), 0.0);
    let number = if column.kind == ColumnKind::Return {
        column.name.chars().next().map(String::from).unwrap_or_default()
    } else {
        track_number.to_string()
    };
    let state = crate::kit::skin::State::response(&response, !column.mute);
    if !crate::kit::skin::paint(painter, toggle, "track-on", state, text, 0.0) {
        // A solo outranks the track's own mute: it is heard, so nothing says it is silent.
        let silent = column.mute && !column.solo;
        let room = if silent { widgets::mute_mark(painter, toggle, None) } else { toggle };
        let color = egui::Color32::from_rgb(column.color.0, column.color.1, column.color.2);
        widgets::track_number_text(painter, room, &number, (fill, text), color, column.mute);
    }
}

#[cfg(test)]
#[path = "mixer_strip_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mixer_strip_layout_tests.rs"]
mod layout_tests;
