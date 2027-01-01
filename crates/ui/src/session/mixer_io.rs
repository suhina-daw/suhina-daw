// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The mixer strip's I/O section (`docs/spec/ui-session-view.md` › Mixer › I/O): under the
//! track's name, while the I/O button over Main's strip shows it. A track that plays notes shows
//! where its MIDI comes from (port and channel), its monitoring, and where its MIDI goes (MIDI To:
//! no output, a track, a port, and the channel). A track that holds audio shows its audio source,
//! its monitoring and its audio output. Main shows the device it plays out of. Every chooser is a
//! drop-down whose list opens under it when tapped.

use egui::{Align2, Id, Pos2, Rect, Ui, Vec2};
use serde_json::json;
use suhina_engine::model::{InputChannels, MidiPort, MidiTarget, Monitor, TrackId};

use crate::interaction::grid::Column;
use crate::interaction::menus;
use crate::kit::element::Checked;
use crate::kit::menu;
use crate::kit::theme;
use crate::kit::widgets::{self, Action};

/// A caption's height, a field's, the monitor row's and the gap between rows.
const CAPTION: f32 = 11.0;
const FIELD: f32 = 16.0;
const MONITOR: f32 = 16.0;
const GAP: f32 = 2.0;
/// How tall the section is: three captions, four fields, the monitor row and the gaps.
pub const HEIGHT: f32 = 3.0 * CAPTION + 4.0 * FIELD + MONITOR + 7.0 * GAP;

/// Where each row of the section goes in its `rect`, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rows {
    pub from_caption: Rect,
    /// The source (port, or audio input), and under it its channel.
    pub from: Rect,
    pub from_channel: Rect,
    pub monitor_caption: Rect,
    /// In, Auto and Off, side by side.
    pub monitor: [Rect; 3],
    pub to_caption: Rect,
    /// The destination, and under it its channel.
    pub to: Rect,
    pub to_channel: Rect,
}

/// The rows of a section filling `rect`.
pub fn rows(rect: Rect) -> Rows {
    let mut y = rect.top();
    let mut take = |height: f32| {
        let row = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), height));
        y += height + GAP;
        row
    };
    let from_caption = take(CAPTION);
    let from = take(FIELD);
    let from_channel = take(FIELD);
    let monitor_caption = take(CAPTION);
    let monitor_row = take(MONITOR);
    let to_caption = take(CAPTION);
    let to = take(FIELD);
    let to_channel = take(FIELD);
    let third = (monitor_row.width() - 2.0 * GAP) / 3.0;
    let monitor = [0.0_f32, 1.0, 2.0].map(|n| {
        Rect::from_min_size(
            Pos2::new(monitor_row.left() + n * (third + GAP), monitor_row.top()),
            Vec2::new(third.max(0.0), MONITOR),
        )
    });
    Rows { from_caption, from, from_channel, monitor_caption, monitor, to_caption, to, to_channel }
}

/// How a MIDI channel reads in a field: "All channels" or "Ch 3".
pub fn channel_text(channel: Option<u8>) -> String {
    channel.map_or_else(|| "All channels".to_string(), |c| format!("Ch {c}"))
}

/// How a MIDI source port reads in a field.
pub fn port_text(port: &MidiPort) -> String {
    match port {
        MidiPort::All => "All ins".into(),
        MidiPort::Named(name) => name.clone(),
        MidiPort::Nothing => "No input".into(),
    }
}

/// How a MIDI destination reads in a field: "No output", the port, or the track's name.
pub fn target_text(target: &MidiTarget, tracks: &[(TrackId, String, bool)]) -> String {
    match target {
        MidiTarget::Nothing => "No output".into(),
        MidiTarget::Port(name) => name.clone(),
        MidiTarget::Track(id) => {
            tracks.iter().find(|(t, ..)| t == id).map_or_else(|| "Missing track".into(), |(_, n, _)| n.clone())
        }
    }
}

/// What a strip's section is drawn from besides its column.
pub struct Ports<'a> {
    pub midi_in: &'a [String],
    pub midi_out: &'a [String],
    pub input_channels: u16,
    /// The group tracks an audio output can name.
    pub groups: &'a [(TrackId, String)],
}

/// A track's section in `rect`.
#[allow(clippy::too_many_arguments)]
pub fn show_track(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    column: &Column,
    ports: &Ports<'_>,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let rows = rows(rect);
    if column.plays_notes {
        midi(ui, painter, &rows, column, ports, id, actions);
    } else {
        audio(ui, painter, &rows, column, ports, id, actions);
    }
}

/// Main's section in `rect`: the device it plays out of, which Settings › Audio chooses.
pub fn show_main(painter: &egui::Painter, rect: Rect, device: &str) {
    let rows = rows(rect);
    caption(painter, rows.from_caption, "Out");
    let shown = if device.is_empty() { "No device" } else { device };
    read_only(painter, rows.from, shown);
}

#[allow(clippy::too_many_arguments)]
fn midi(
    ui: &Ui,
    painter: &egui::Painter,
    rows: &Rows,
    column: &Column,
    ports: &Ports<'_>,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let track = column.track;
    let input = &column.midi_input;
    let set_input = |params: serde_json::Value| {
        let mut params = params;
        params["track"] = json!(track.0);
        Action::new("track.setMidiInput", params)
    };
    caption(painter, rows.from_caption, "MIDI From");
    let mut picked = None;
    field(ui, painter, rows.from, id.with("io-midi-from"), &column.name, "MIDI from", &port_text(&input.port), |ui| {
        let mut pick = |ui: &mut Ui, label: &str, on: bool, params: serde_json::Value| {
            if menu::item(ui, label, on).clicked() {
                if !on {
                    picked = Some(params);
                }
                ui.close();
            }
        };
        pick(ui, "All ins", input.port == MidiPort::All, json!({ "port": "all" }));
        if !ports.midi_in.is_empty() {
            menu::separator(ui);
            menu::heading(ui, "Ports");
        }
        let chosen = match &input.port {
            MidiPort::Named(name) if !ports.midi_in.contains(name) => Some(name),
            _ => None,
        };
        for name in ports.midi_in.iter().chain(chosen) {
            let label = if Some(name) == chosen { format!("{name} (not connected)") } else { name.clone() };
            pick(ui, &label, input.port == MidiPort::Named(name.clone()), json!({ "port": name }));
        }
        menu::separator(ui);
        pick(ui, "No input", input.port == MidiPort::Nothing, json!({ "port": "none" }));
    });
    let channel =
        channel_field(ui, painter, rows.from_channel, id.with("io-midi-from-ch"), column, "MIDI from", input.channel);
    for params in picked.into_iter().chain(channel) {
        actions.push(set_input(params));
    }
    caption(painter, rows.monitor_caption, "Monitor");
    if let Some(value) = monitor_row(ui, painter, rows.monitor, column, input.monitor, id.with("io-midi-monitor")) {
        actions.push(set_input(json!({ "monitor": value })));
    }

    let output = &column.midi_output;
    let set_output = |params: serde_json::Value| {
        let mut params = params;
        params["track"] = json!(track.0);
        Action::new("track.setMidiOutput", params)
    };
    caption(painter, rows.to_caption, "MIDI To");
    let mut picked = None;
    let current = target_text(&output.target, &column.midi_targets);
    field(ui, painter, rows.to, id.with("io-midi-to"), &column.name, "MIDI to", &current, |ui| {
        let mut pick = |ui: &mut Ui, label: &str, on: bool, params: serde_json::Value| {
            if menu::item(ui, label, on).clicked() {
                if !on {
                    picked = Some(params);
                }
                ui.close();
            }
        };
        pick(ui, "No output", output.target == MidiTarget::Nothing, json!({ "to": "none" }));
        menu::separator(ui);
        menu::heading(ui, "Tracks");
        for (other, name, refused) in &column.midi_targets {
            let on = output.target == MidiTarget::Track(*other);
            ui.add_enabled_ui(!*refused, |ui| {
                pick(ui, name, on, json!({ "to": format!("track:{}", other.0) }));
            })
            .response
            .on_disabled_hover_text("This track sends its notes back to this one");
        }
        // The track itself, grayed: a track cannot send to itself.
        ui.add_enabled_ui(false, |ui| {
            menu::Entry::new(&column.name).value("this track").enabled(false).show(ui);
        });
        menu::separator(ui);
        menu::heading(ui, "Ports");
        let chosen = match &output.target {
            MidiTarget::Port(name) if !ports.midi_out.contains(name) => Some(name),
            _ => None,
        };
        for name in ports.midi_out.iter().chain(chosen) {
            let label = if Some(name) == chosen { format!("{name} (not connected)") } else { name.clone() };
            pick(ui, &label, output.target == MidiTarget::Port(name.clone()), json!({ "to": name }));
        }
        if ports.midi_out.is_empty() && chosen.is_none() {
            menu::hint(ui, "No MIDI output port found");
        }
    });
    let channel =
        channel_field(ui, painter, rows.to_channel, id.with("io-midi-to-ch"), column, "MIDI to", output.channel);
    for params in picked.into_iter().chain(channel) {
        actions.push(set_output(params));
    }
}

#[allow(clippy::too_many_arguments)]
fn audio(
    ui: &Ui,
    painter: &egui::Painter,
    rows: &Rows,
    column: &Column,
    ports: &Ports<'_>,
    id: Id,
    actions: &mut Vec<Action>,
) {
    let track = column.track;
    if column.plays_audio {
        caption(painter, rows.from_caption, "Audio From");
        let input = &column.audio_input;
        let current = match input.channels {
            InputChannels::None => "No input".to_string(),
            InputChannels::Mono(c) => format!("In {c}"),
            InputChannels::Stereo(c) => format!("In {c}/{}", c.saturating_add(1)),
        };
        let mut picked = None;
        field(ui, painter, rows.from, id.with("io-audio-from"), &column.name, "audio from", &current, |ui| {
            for (label, params) in menus::audio_input_picks(input, ports.input_channels) {
                let on = menus::audio_is(input, &params);
                if menu::item(ui, &label, on).clicked() {
                    if !on {
                        picked = Some(params);
                    }
                    ui.close();
                }
            }
            if ports.input_channels == 0 {
                menu::hint(ui, "No input device: choose one in Settings \u{203a} Audio");
            }
        });
        if let Some(mut params) = picked {
            params["track"] = json!(track.0);
            actions.push(Action::new("track.setAudioInput", params));
        }
        // Mono or stereo is part of the source's choice: shown here, chosen above.
        let width = match input.channels {
            InputChannels::None => "\u{2014}",
            InputChannels::Mono(_) => "Mono",
            InputChannels::Stereo(_) => "Stereo",
        };
        read_only(painter, rows.from_channel, width);
        caption(painter, rows.monitor_caption, "Monitor");
        if let Some(value) = monitor_row(ui, painter, rows.monitor, column, input.monitor, id.with("io-audio-monitor"))
        {
            actions.push(Action::new("track.setAudioInput", json!({ "track": track.0, "monitor": value })));
        }
    }
    caption(painter, rows.to_caption, "Audio To");
    let current = column.output_name.as_deref().unwrap_or("Main");
    let mut picked = None;
    field(ui, painter, rows.to, id.with("io-audio-to"), &column.name, "audio to", current, |ui| {
        if menu::item(ui, "Main", column.output_name.is_none()).clicked() {
            if column.output_name.is_some() {
                picked = Some(serde_json::Value::from("main"));
            }
            ui.close();
        }
        for (group, name) in ports.groups.iter().filter(|(g, _)| *g != column.track) {
            let on = column.output == Some(*group);
            if menu::item(ui, name, on).clicked() {
                if !on {
                    picked = Some(serde_json::Value::from(group.0));
                }
                ui.close();
            }
        }
    });
    if let Some(to) = picked {
        actions.push(Action::new("track.setOutput", json!({ "track": track.0, "to": to })));
    }
    read_only(painter, rows.to_channel, "\u{2014}");
}

/// A caption over a row, in the hint ink.
fn caption(painter: &egui::Painter, rect: Rect, text: &str) {
    widgets::text_in(
        painter,
        rect.shrink2(Vec2::new(2.0, 0.0)),
        Align2::LEFT_BOTTOM,
        &text.to_uppercase(),
        theme::ui_font(theme::TEXT_TINY),
        crate::kit::element::hint_ink(),
    );
}

/// A field that shows a value and takes no click: what Suhina sets elsewhere.
fn read_only(painter: &egui::Painter, rect: Rect, text: &str) {
    let ink = crate::kit::element::hint_ink();
    painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.0, ink.gamma_multiply(0.4)), egui::StrokeKind::Inside);
    widgets::text_in(
        painter,
        rect.shrink2(Vec2::new(4.0, 0.0)),
        Align2::LEFT_CENTER,
        text,
        theme::ui_font(theme::TEXT_SMALL),
        ink,
    );
}

/// A drop-down field named `"<track> <what>: <current>"`: a tap opens `list` under it.
#[allow(clippy::too_many_arguments)]
fn field(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: Id,
    track: &str,
    what: &str,
    current: &str,
    list: impl FnOnce(&mut Ui),
) {
    let response =
        widgets::button_area(ui, rect.intersect(painter.clip_rect()), id, format!("{track} {what}: {current}"));
    widgets::dropdown(ui, painter, rect, &response, current);
    egui::Popup::menu(&response).align(egui::RectAlign::BOTTOM_START).show(|ui| {
        ui.set_min_width(rect.width().max(140.0));
        menu::scrolling(ui, list);
    });
}

/// A channel field: every channel, or one of 1 to 16. The choice's `channel` parameter (0 for
/// every channel), when one was picked.
#[allow(clippy::too_many_arguments)]
fn channel_field(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: Id,
    column: &Column,
    what: &str,
    channel: Option<u8>,
) -> Option<serde_json::Value> {
    let mut picked = None;
    let what = format!("{what} channel");
    field(ui, painter, rect, id, &column.name, &what, &channel_text(channel), |ui| {
        for choice in std::iter::once(None).chain((1..=16u8).map(Some)) {
            let on = channel == choice;
            if menu::item(ui, &channel_text(choice), on).clicked() {
                if !on {
                    picked = Some(json!({ "channel": choice.unwrap_or(0) }));
                }
                ui.close();
            }
        }
    });
    picked
}

/// In, Auto and Off: the one lit is `monitor`. The value clicked, when another was.
fn monitor_row(
    ui: &Ui,
    painter: &egui::Painter,
    areas: [Rect; 3],
    column: &Column,
    monitor: Monitor,
    id: Id,
) -> Option<&'static str> {
    let mut clicked = None;
    for ((word, value, state), area) in
        [("In", "in", Monitor::In), ("Auto", "auto", Monitor::Auto), ("Off", "off", Monitor::Off)]
            .into_iter()
            .zip(areas)
    {
        let on = monitor == state;
        let response = widgets::button_area(
            ui,
            area.intersect(painter.clip_rect()),
            id.with(value),
            format!("{} monitor {word}", column.name),
        );
        let name = format!("mixer-monitor-{value}");
        let widgets::Lit { el, toggle, lit } =
            widgets::lit_toggle_words(ui, &response, crate::kit::element::BUTTON.id(&name), &[Checked], on, "monitor");
        let (fill, ink) = toggle.at(lit);
        widgets::toggle_surface(painter, area, &el, &response, fill, toggle.image(lit), 0.0);
        drop(el);
        widgets::text_in(
            painter,
            area.shrink2(Vec2::new(2.0, 0.0)),
            Align2::CENTER_CENTER,
            word,
            theme::ui_font(theme::TEXT_SMALL),
            ink,
        );
        if response.clicked() && !on {
            clicked = Some(value);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_fill_the_section_top_to_bottom_without_overlapping() {
        let rect = Rect::from_min_size(Pos2::new(10.0, 100.0), Vec2::new(110.0, HEIGHT));
        let r = rows(rect);
        let order =
            [r.from_caption, r.from, r.from_channel, r.monitor_caption, r.monitor[0], r.to_caption, r.to, r.to_channel];
        for pair in order.windows(2) {
            assert!(pair[0].bottom() <= pair[1].top(), "{pair:?}");
        }
        assert!((r.to_channel.bottom() - rect.bottom()).abs() < 0.01, "the last row ends at the bottom");
        assert!(r.monitor[2].right() <= rect.right() + 0.01);
        assert!(r.monitor[0].right() < r.monitor[1].left());
    }

    #[test]
    fn the_fields_name_the_choice() {
        assert_eq!(channel_text(None), "All channels");
        assert_eq!(channel_text(Some(3)), "Ch 3");
        assert_eq!(port_text(&MidiPort::All), "All ins");
        assert_eq!(port_text(&MidiPort::Nothing), "No input");
        let tracks = [(TrackId(4), "Snow".to_string(), false)];
        assert_eq!(target_text(&MidiTarget::Track(TrackId(4)), &tracks), "Snow");
        assert_eq!(target_text(&MidiTarget::Port("Synth Port".into()), &tracks), "Synth Port");
        assert_eq!(target_text(&MidiTarget::Nothing, &tracks), "No output");
    }
}
